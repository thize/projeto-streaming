# 19 · Player Windows, NVENC e estado de entrega

[Índice](../README.md) · [Painel](../roadmap.html) · [Backlog](08-backlog.md) · [Comparação anterior](18-engine.md)

## Decisão

Manter GPUI e NVENC síncrono como padrão da cena cooperativa. O modo assíncrono é experimental. O teste a 60 Hz ainda excede a meta de 20 ms. O marcador é uma mudança de cor comandada por software e detectada na imagem pelo Windows. Não inclui periférico físico ou o tempo até a emissão de luz pelo painel.

| Métrica em 1080p60 local | Síncrono | Assíncrono |
|---|---:|---:|
| Comando até detecção, mediana / p95 em ms | 39,76 / 45,67 | 40,88 / 45,35 |
| Comando até renderização, mediana em ms | 10,80 | 11,99 |
| Início da renderização até detecção, mediana em ms | 29,00 | 29,35 |
| Chamada de envio no render, mediana / p95 em ms | 1,93 / 4,35 | 0,25 / 0,45 |
| CPU em % de um núcleo | 8,64 | 12,66 |
| Memória privada em MiB | 423,03 | 432,68 |
| GPU em MiB, contadores disponíveis | 242,72 | 251,16 |
| FPS do player após aquecimento | 59,80 | 59,88 |
| Descartes do player na abertura / após abertura | 3 / 2 | 3 / 2 |
| Recusas por encoder ocupado | 0 | 2 |
| Intervalos pulados pela cena | 1 | 1 |
| Perdas no transporte | 0 | 0 |

As medianas de etapas não são aditivas. A chamada de envio é o tempo de CPU decorrido em torno de submit, incluindo espera no modo síncrono. No modo assíncrono o trabalho termina em outra thread. A textura privada acrescenta uma cópia na GPU. A fila permite um quadro em voo. O contador de recusas é independente dos descartes do player.

Foram duas rodadas de 10 s por modo com marcador e duas de 12 s por modo para desempenho, em ordem assíncrono, síncrono, síncrono e assíncrono. Houve 26 marcadores detectados por modo. Uma tentativa síncrona teve superfície 0×0, foi rejeitada pela verificação de resolução e repetida. CPU e memória privada abrangem cena, host, cliente e UI. GPU vem das rodadas com marcador. A amostra curta e a variação da carga do desktop limitam a comparação. Não há medição de energia. Os executáveis instrumentados precedem as alterações de presença e áudio do pacote. As séries RAU1 e RAW1 estão no [ensaio anterior](18-engine.md), em condições distintas.

[Resumo](../evidencias/async/summary.json) · [Rodadas](../evidencias/async/trials.json) · [Harness](../experimentos/ui/async_compare.py) · [Análise](../experimentos/ui/async_report.py)

## Aceites de M1

- **B01 e B02** — O teste gera previamente um clipe H.264 com oito barras de referência. O player nativo apresenta texturas NV12 do D3D11VA em DXGI flip discard a 1920×1080. A sonda externa observou erro máximo de 1 em 255 por canal. O player não lê pixels de volta para a CPU.
- **B03** — Na [série de controle](../evidencias/video/acceptance.json), cada cenário decodificou 240 quadros. A sonda interferiu no ritmo de alimentação, com 38 descartes após a abertura. Sem sonda, foram 24 descartes iniciais e zero posteriores. Com atraso forçado de 40 ms houve 90 apresentações e 150 substituições. Com VSync ou sem pré-espera, houve zero descartes após a abertura. Isso verifica a política de fila e não garante ausência de drops em jogos.
- **B05** — [Teste do launcher](../evidencias/async/reopen.json) com fonte sintética. O clique no GPUI iniciou o player, que permaneceu ativo ao fechar a janela. Reabrir o launcher com o mesmo endereço identificou a sessão. Após o fim, a sessão desapareceu. O arquivo de presença usa o hash do endereço e um bloqueio do sistema, sem armazenar convites. A lista ainda vem dos endereços fornecidos na linha de comando.
- **B04 em andamento** — O callback preenche o silêncio restante de uma vez e preserva os pares estéreo. Com reprodução ligada, uma thread verifica a saída padrão por nome a cada segundo e tenta reabrir em caso de erro. O retorno de microfone continua preso à saída configurada. Limitações incluem dispositivos de nome idêntico e saída estéreo Float32 a 48 kHz. Falta medir a sincronia de flash e clique e testar troca física.
- **B06 em andamento** — Depois de B04, executar o ensaio completo de 30 min com telemetria por estágio e motivos de descarte. Não há aceite de duração nesta série.

## Próximas entregas

M0 concluído. M1 tem quatro de seis aceites. M2 precisa de partida entre dois PCs em LAN cabeada com microfone e restauração. M3 depende de comparações sob degradação de rede. M4 exige instalação limpa e recuperação de tela. M5A exige quatro combinações Windows/macOS. M7 permanece antes de M6A para validar Web, acesso remoto e permissões. Depois vêm M6A, M8, M5B e M6B. M9 é opcional.

Para investigar o orçamento restante, correlacionar o identificador do quadro com a entrega do decoder, Present e exibição efetiva no compositor. Medir também um jogo que integre o adaptador e o caminho de entrada até luz com sensor. O intervalo de 29 ms inclui renderização, codificação, transporte, decode, apresentação e detecção. Ainda não há evidência para atribuí-lo inteiro a uma etapa.


## Verificação do pacote Windows

[Binários e SHA-256](../evidencias/async/binarios.json) · [Cena NVENC](../evidencias/async/async-smoke.txt) · [Saída de áudio](../evidencias/async/reopen-audio.json) · [Vídeo](../evidencias/video/release/acceptance.json)

Os dois modos de transporte passaram no teste local. A cena assíncrona entregou 6.663 blocos sem perdas de transporte. O teste de reabertura com saída silenciosa passou sem capturar áudio ou microfone. O clipe no pacote final teve 23 descartes de abertura e zero posteriores no controle, 24 e um com VSync, 23 e zero sem pré-espera. Com 40 ms de atraso foram apresentados 89 e substituídos 151. Com sonda externa houve 45 descartes após abertura e erro máximo de 1/255. Testes Rust passaram em 29 casos. A compilação emitiu aviso do linker sobre DllMain em xinput.lib. O ZIP exige as dependências externas do [guia](../experimentos/ui/ENGINE.md).

