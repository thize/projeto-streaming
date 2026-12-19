# NVENC direto e entrega pelo motor D3D11

[Integração e teste local](../experimentos/ui/ENGINE.md) · [Consolidado](../evidencias/engine-ready/summary.json) · [Sessões](../evidencias/engine-ready/trials.json) · [Tempos estimados](../evidencias/engine-ready/timing.csv)

**Decisão.** Manter o adaptador experimental. O RAW1 foi a melhor opção de latência nesta cena. A rota direta com a API NVIDIA não atingiu menos de 20 ms nem garantiu a mesma ocupação de GPU e o mesmo número de descartes. A recomendação é específica para a nova carga.

## Implementação

[EngineEncoder](../windows/engine_nvenc.h) chama a biblioteca nvEncodeAPI64.dll do driver através da [API 12.0](../windows/sdk/nvEncodeAPI.h). O cabeçalho da NVIDIA foi copiado do pacote de headers já disponível no workspace e conserva a licença. Não há dependência de caminho no Apollo. A sessão registra uma textura D3D11 BGRA8 persistente, codifica com NVENC H.264 P2 ULL, 60 fps, 6 Mbps CBR, sem B-frames nem lookahead. O processo capture.exe recebe as unidades já comprimidas por [pipe local](../windows/engine_pipe.h) e as encaminha ao transporte existente. A codificação direta dispensa libavcodec no motor. A reprodução e o executável de transporte ainda têm dependências FFmpeg.

A [cena D3D11](../windows/scene.cpp) processa mensagens no começo do quadro, desenha no render target, faz Flush e entrega a textura antes de Present no perfil direto. Uma cópia para o backbuffer da exibição local é comum aos três caminhos. O driver recusou o registro do próprio backbuffer. A espera em LockBitstream e a escrita síncrona no pipe bloqueiam a thread de renderização. O adaptador não é um plugin universal para jogos fechados. Não usar sem revisar o tratamento de lentidão, cancelamento, troca de dispositivo e segurança entre processos em um motor de produção.

## Comparação

Windows, RTX 4070 SUPER, driver 621.47, tela 60 Hz, janela 1920×1080, H.264, QUIC confiável em loopback, GPUI integrado. Os três modos renderizam a mesma cena leve. RAU1 e RAW1 usam WGC. No SDK, a entrega pelo motor substitui WGC. A própria mudança de cena e o novo ponto de início no comando impedem comparação direta com os resultados de Tk publicados anteriormente.

A primeira série de 21 sessões revelou tráfego de vídeo muito menor no SDK nessa cena simples. O encoder do motor também enviava quadros antes da criação do dispositivo no cliente. O [piloto](../evidencias/engine/summary.json) ficou separado. A segunda série habilitou inserção de preenchimento H.264 no SDK e confirmação de prontidão por STREAM_WAIT_VIDEO=1. Foram 18 sessões com rodízio da ordem dos três perfis. Por perfil, três diagnósticos de dez segundos mediram mudança de cor e GPU, e três sessões de doze segundos mediram fluidez, CPU e memória. Na série principal RAW1 e SDK enviaram aproximadamente 9 MB por sessão. O encapsulamento MPEG-TS do RAU1 adiciona tráfego. Igualar volume não assegura qualidade visual idêntica.

| Indicador | RAU1 | RAW1 | SDK direto |
|---|---:|---:|---:|
| Mudanças detectadas | 38 | 39 | 39 |
| Comando até pixel por software P50, ms | 70,85 | 40,14 | 53,89 |
| P95, ms | 86,98 | 59,36 | 61,60 |
| Renderização até detecção P50, ms | 62,64 | 29,28 | 45,54 |
| Até primeiro Present, ms | 612 | 408 | 305 |
| Taxa de apresentação mediana, fps | 60,00 | 59,79 | 59,99 |
| Intervalo P99 entre apresentações, ms | 17,36 | 17,39 | 17,15 |
| Descartes no primeiro segundo | 45 | 12 | 3 |
| Descartes após o primeiro segundo | 0 | 0 | 1 |
| Quadros apresentados | 2.101 | 2.152 | 2.159 |
| CPU em % de um núcleo | 11,40 | 11,58 | 7,76 |
| Memória privada, MiB | 532,20 | 502,25 | 425,64 |
| Memória GPU dedicada, MiB | 297,92 | 281,05 | 242,72 |
| Motor 3D, % | 21,49 | 9,18 | 17,89 |
| Motor de codificação, % | 5,82 | 5,98 | 8,15 |
| Motor de decodificação, % | 5,98 | 6,00 | 6,01 |

CPU e memória privada incluem a cena, os processos do host e do cliente e a interface. GPU usa a soma por motor dos contadores PDH disponíveis para a cena, captura, interface e vídeo. Não se mediu energia. Foram zero perdas comunicadas pelo transporte e zero intervalos completos pulados pelo relógio da cena. O número de quadros de origem não é idêntico por causa da captura WGC. O primeiro Present parte da entrega do convite ao cliente, com cena e UI já abertas.

## Onde está a espera

Nos diagnósticos do SDK, as medianas estimadas foram 10,00 ms da postagem do comando à entrega pelo motor, 4,81 ms no trecho síncrono de submissão e pipe, 6,09 ms até o retorno de Present e 34,37 ms até a leitura da cor. As medianas não são aditivas. Os instantes foram associados pela ordem dos quadros após o aquecimento, sem perdas intermediárias nas sessões de cor. A última parcela inclui composição, varredura observável por software e a sonda, sem medir luz emitida. Não há evidência para atribuir toda a parcela ao monitor. A submissão síncrona nas sessões de desempenho teve mediana de 1,88 ms e P95 de 4,29 ms.

A [varredura de fases](../evidencias/engine-ready/phase.csv) foi exploratória, anterior à correção de preenchimento. A melhor mediana com apresentação normal foi 39,74 ms para fase inicial 11 ms antes da atualização, usada nos três perfis. Tearing sem espera também não atingiu 20 ms. A apresentação por blit não forneceu leituras válidas e foi removida. O teste não estabelece um limite físico para outros métodos de apresentação ou jogos.

## Repetir a série principal

Após preparar as dependências da [bancada](../experimentos/ui/README.md), use um ambiente PowerShell 7 novo. O teste cria janelas temporárias e exige uma área visível em 60 Hz. Use diretórios de resultados novos para uma campanha independente. O script retoma registros existentes.

~~~powershell
$env:_CL_='/Z7'
$env:CARGO_INCREMENTAL='0'
cargo build --profile distribution --locked --offline --features ui --bin stream
./experimentos/ui/build.ps1
Copy-Item target/distribution/stream.exe target/ui-ab/target/fast.exe
python -B experimentos/ui/engine_ready.py
$env:READY_TEST='1'
python -B experimentos/ui/engine_report.py
python -B experimentos/ui/engine_timing.py
~~~

Os nomes fast, raw e raw+sdk+ready nas evidências identificam RAU1, RAW1 e SDK direto. A segunda série requer apenas os testes de GPUI. A janela independente foi medida no piloto. Faltam testes com jogo real integrado ao adaptador, dois PCs, carga de GPU alta e sensor físico de entrada até luz.

