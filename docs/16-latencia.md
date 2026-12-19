# Origem do atraso e perfil RAU1 no Windows

[Uso do perfil](../experimentos/ui/USO.md) · [Reprodução](../experimentos/ui/LATENCIA.md) · [Resultados consolidados](../evidencias/latency/summary.json) · [Tempos por quadro](../evidencias/latency/frames.csv)

Manter GPUI. Disponibilizar o perfil de baixa latência por opção, preservando o modo anterior. O ganho em resposta foi mensurável. Os contadores de GPU não permitem garantir a condição estrita de nenhum aumento de uso de recursos.

## Origem dos 65 ms

Na [série de isolamento](../evidencias/latency/ablation.json) de oito segundos por opção, o player isolado teve mediana visual de 65,63 ms no modo original. Liberar a leitura do pipe imediatamente deu 66,94 ms. Apenas explicitar o comprimento do PES deu 65,68 ms. Com as duas alterações, o tempo caiu para 50,14 ms. A entrega direta ao decoder junto com as duas alterações reduziu para 32,64 ms.

O host acumulava blocos de 1.128 bytes mesmo em QUIC confiável. Um pacote parcial podia esperar por novos dados. O MPEG-TS sem tamanho de PES de vídeo podia exigir o início do próximo pacote para delimitar o anterior. O parser também podia aguardar a próxima unidade de acesso. Esses atrasos interagem e não devem ser somados como três quadros.

O [replay instrumentado](../evidencias/latency/stages.csv) manteve os mesmos quadros H.264, remultiplexados sem recodificação. Medianas em ms de 117 quadros por condição, com 180 decodificados por rodada.

| Etapa observada pela CPU | Original | PES delimitado | PES e entrega direta |
|---|---:|---:|---:|
| Início da escrita no pipe até saída do demuxer | 33,365 | 16,610 | 0,036 |
| Envio ao decoder até retorno do AVFrame | 0,160 | 0,155 | 0,153 |
| Espera e preparação da apresentação | 0,048 | 1,377 | 12,409 |
| Duração da chamada Present | 0,078 | 0,067 | 0,070 |

A primeira linha identifica aproximadamente dois intervalos de 60 Hz. A espera posterior depende da fase em relação à tela. Esses números não medem execução assíncrona completa na GPU. A captura WGC, o agendamento da origem, o NVENC, o transporte e a composição não foram cronometrados individualmente de ponta a ponta. Os cerca de 32 ms restantes não podem ser atribuídos a uma única etapa.

## Antes e depois com transmissão ao vivo

RTX 4070 SUPER, monitor 60 Hz, janela 1920×1080, H.264 NVENC a 6 Mbps, QUIC confiável em loopback e D3D11VA. Os perfis foram alternados em 38 sessões. As [12 de diagnóstico](../evidencias/latency/diagnostic.json) produziram 26 mudanças de cor por condição e perfil. As [26 principais](../evidencias/latency/main.json) mediram recursos e apresentação sem leitura de pixels. Latência por software, sem sensor físico.

| Cenário | P50 anterior | P50 novo | P95 anterior | P95 novo |
|---|---:|---:|---:|---:|
| Player independente | 66,14 | 24,59 | 68,82 | 35,97 |
| GPUI integrado | 65,51 | 31,64 | 66,92 | 34,67 |
| Rune integrado | 65,92 | 33,42 | 68,20 | 35,26 |
| Todas as 78 mudanças por perfil | 65,78 | 32,00 | 82,03 | 35,59 |

O P95 agrupado é calculado diretamente das 78 amostras com índice inferior. Os P95 de cada grupo, com 26 amostras, podem excluir picos que entram no percentil agrupado. O conjunto completo está no JSON.

| Indicador no GPUI | Anterior | Novo |
|---|---:|---:|
| CPU dos processos do teste, % de um núcleo | 15,232 | 10,626 |
| Memória privada, MiB | 470,99 | 468,39 |
| VRAM da interface, MiB | 51,09 | 51,09 |
| Motor 3D do processo de captura, % | 17,993 | 17,881 |
| Motor de codificação, % | 5,152 | 5,204 |
| Motor de decodificação, % | 5,385 | 5,425 |
| Taxa mediana apresentada, fps | 55,85 | 55,55 |
| P99 do intervalo de apresentação, ms | 33,931 | 35,670 |
| Quadros apresentados nas cinco sessões | 3.271 | 3.303 |
| Descartados no primeiro segundo | 87 | 76 |
| Descartados depois | 2 | 0 |

Há pequenas altas nos motores de vídeo, na dispersão de apresentação e queda de 0,30 fps na mediana. Os quadros apresentados no total aumentaram. A coleta de processos interfere no ritmo do gerador. A amostra não estabelece equivalência energética ou ausência de regressões em outros PCs. Entre todos os cenários principais, os descartes iniciais passaram de 218 para 187, os posteriores de dois para zero e as perdas comunicadas pelo transporte foram zero em ambos.

## Apresentação e validações complementares

Duas tentativas extras sem espera DXGI tiveram detecção insuficiente do pixel e ficaram fora da comparação. Repetindo com janela visível em primeiro plano e 13 mudanças por condição, o GPUI teve mediana de 32,45 ms com espera e 32,91 ms sem espera, diferença menor que a resolução da sondagem. Mantida a espera. [Dados DXGI](../evidencias/latency/dxgi.json).

Passaram [26 testes Rust](../evidencias/latency/tests.txt), formatação e Clippy com avisos tratados como erro. O ZIP foi extraído e teve hashes verificados, com check em datagramas e stream confiável. A [validação da janela](../evidencias/latency/package-player.txt) confirmou direct_ts=1, 293 quadros decodificados, 276 apresentados e 17 descartes iniciais, sem descartes posteriores. O teste de desempenho usou uma DLL instrumentada. O ZIP usa a ponte normal com registro do modo ativo. Nenhuma versão anterior foi substituída no diretório dist.

O ensaio não cobre Wi-Fi, dois computadores, sessão longa, tela de 120/144 Hz, energia, áudio integrado ao vídeo ou comando físico até a tela. O software que lê o pixel pode alterar o resultado. O perfil fica desativado por padrão.

