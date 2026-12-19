# GPUI e Rune com vídeo ao vivo no Windows

[Reprodução e código](../experimentos/ui/README.md) · [Resumo](../evidencias/ui-ab/summary.json) · [Tempos por quadro](../evidencias/ui-ab/frames.csv) · [Sessões](../evidencias/ui-ab/ui-full.json)

## Decisão

Manter o launcher GPUI e oferecer o player nativo em janela independente quando a prioridade for latência. Se o produto exigir vídeo embutido, é possível hospedar a mesma superfície nativa em ambos. O teste não justifica substituir GPUI por Rune.

A integração testada evita as duas cópias da rota descrita na [investigação do importador](12-rune.md). O processo de vídeo cria a swap chain de uma janela filha da interface. A textura NV12 permanece em D3D11 e o processador de vídeo faz a conversão para o backbuffer. Não há exportação da textura para D3D12 nem chamada ao importador de mídia do Rune. Isso não implica zero movimentação de memória no sistema inteiro. Não se alterou a biblioteca Rune para importar NV12 diretamente. A composição do Windows permanece relevante.

## Série principal

Windows x64, RTX 4070 SUPER, monitor 2880×1800 a 60 Hz. Cada rodada usa 12 segundos de captura WGC de uma janela animada do próprio teste, H.264 NVENC, QUIC confiável em loopback, D3D11VA e DXGI. Mesma resolução de origem e destino de 1920×1080. A barra de telemetria mede 96 pixels físicos na escala local. O contador acompanha o vídeo real. Não é um arquivo pré-gravado.

| Indicador | Player isolado | GPUI integrado | Rune integrado |
|---|---:|---:|---:|
| Sessões | 3 | 5 | 5 |
| Quadros apresentados | 2.097 | 3.511 | 3.502 |
| Descartes iniciais | 54 | 82 | 85 |
| Descartes posteriores | 0 | 0 | 0 |
| FPS | 59,50 | 59,48 | 59,50 |
| P50 pronto até Present, ms | 0,094 | 6,581 | 0,168 |
| P95 pronto até Present, ms | 0,249 | 13,500 | 13,547 |
| P99 pronto até Present, ms | 0,270 | 13,972 | 14,029 |
| P99 do intervalo entre apresentações, ms | 19,461 | 17,226 | 20,164 |
| Memória privada da interface, MiB | — | 74,26 | 190,10 |

Os tempos e FPS são medianas das estatísticas por sessão, excluindo os dois primeiros segundos. A memória representa a mediana das medianas por processo de interface. A diferença foi 115,84 MiB. A CPU apresentou leituras quantizadas, inclusive 0% no Rune, insuficientes para classificar os frameworks. Os binários de UI usam as configurações otimizadas dos respectivos projetos.

A mediana P50 esconde dois regimes de espera. No Rune uma sessão teve P99 de 0,266 ms e as outras quatro ficaram acima de 13 ms. As cinco do GPUI ficaram acima de 13 ms. As três de controle ficaram abaixo de 0,28 ms. A variação é maior que a diferença entre as interfaces no P99. O teste não separa os efeitos do compositor, da fila DXGI e da fase de chegada do quadro. O P99 até Present não deve ser somado à medição de cor nem tomado como atraso físico adicional.

A soma das três condições foi de 9.110 quadros apresentados. O transporte reportou zero perdas e atrasos. Isso não certifica uma rede externa. Os testes não incluíram microfone, gamepad, jogos comerciais, HDR, VRR ou sessões prolongadas.


## Diagnóstico de cor e GPU

[Interfaces integradas](../evidencias/ui-ab/ui-gpu.json) · [Controle independente](../evidencias/ui-ab/ui-control.json)

Duas sessões adicionais de dez segundos por condição. O teste alternou vermelho e azul na origem e leu um único pixel no destino, verificando a janela sob o ponto. As leituras acrescentam trabalho e não fazem parte da série principal. Cada condição teve 26 mudanças detectadas.

| Indicador | Player isolado | GPUI integrado | Rune integrado |
|---|---:|---:|---:|
| Mudança até detecção P50, ms | 64,85 | 64,97 | 64,88 |
| Mudança até detecção P95, ms | 79,77 | 80,11 | 77,75 |
| Memória dedicada da interface, MiB | — | 51,09 | 96,80 |
| Memória dedicada do player, MiB | 99,97 | 99,97 | 99,97 |
| Ocupação média do motor 3D pela UI | — | 0,053% | 0,619% |
| Ocupação média do motor Copy pelo player | 0,0071% | 0,0079% | 0,0083% |

As medianas de cor diferem em menos de 0,2 ms, abaixo do intervalo de sondagem de aproximadamente 3 ms. Não há ganho demonstrado de ponta a ponta. O marcador é uma aproximação de software, sem sensor de luz. A diferença na espera por Present não se traduziu em uma diferença de mesma magnitude no marcador. Para decisão sobre tempo de resposta físico, faltam duas máquinas, sensor e mais repetições.

A coleta inicial de diagnóstico tentou ler a janela após o encerramento do player e foi descartada. A correção limita a leitura à janela válida e ao período de transmissão. Os resultados incluem apenas séries completas. A utilização de Copy não contabiliza todas as operações de cópia, que podem rodar também em outros motores. O baixo uso observado não é evidência de zero cópias pelo driver.
