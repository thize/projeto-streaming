# 11 · Estado da implementação 0.1.0

[Como executar](10-execucao.md) · [Critérios originais](08-backlog.md) · [Resultados Windows](../evidencias/windows/loopback.csv)

O plano de M0 a M5A contém 43 tarefas. Há um protótipo executável com trabalho nos seis marcos. O aceite de cada marco continua dependendo de todos os critérios do backlog. A existência de um adaptador, uma flag ou um teste sintético não comprova a homologação da plataforma.

## Verificação local

| Ensaio | Resultado observado |
|---|---|
| Rust Windows | Release do host, cliente CLI e launcher GPUI. Rustfmt, Clippy com avisos tratados como erro e 11 testes passaram. |
| Vídeo e áudio sintéticos | FFmpeg 8.1, testsrc2 e seno de 440 Hz, H.264 e Opus. Decodificação para saída nula. |
| Dois processos no mesmo PC | 1.249 blocos entregues, zero perdidos. [Resultado](../evidencias/windows/processos.json) |
| Fluxo limpo de 3 s | 1.886 blocos, zero perdas e zero pedidos. |
| Um descarte por 53 blocos, retransmissão | 1.883 blocos, 36 pedidos, zero perdas residuais. |
| Mesmo padrão, paridade e retransmissão | 1.885 blocos, 29 recuperações por paridade, 7 pedidos, zero perdas residuais. A paridade também aumenta a banda. O encoder produz volumes ligeiramente diferentes por execução. |
| Player com janela | O launcher GPUI abriu. O teste separado com ffplay e áudio simulado durou 4 s e entregou [2.518 blocos](../evidencias/windows/janela.json) sem perda após separar a escrita no player da recepção. A fila de 1.024 blocos pode acumular atraso sob carga. |
| GPU em loopback | [H.264, HEVC e AV1](../evidencias/windows/gpu.json) via NVENC, D3D11VA solicitado. Sem evidência sobre apresentação DXGI ou zero cópia. [AMF e QSV falharam na sondagem local](../evidencias/windows/encoders.json). |
| Transporte simulado | [20 cenários](../evidencias/windows/simulacao.json) com tempo virtual. A coluna nacks conta pedidos gerados mesmo nos cenários que não os atendem. |

O teste de compilação limpa usou uma revisão anterior à mudança de fila. O hash dos [binários finais](../evidencias/windows/binarios.json) acompanha os testes de execução. Os testes usam uma única máquina. Não há medição física de botão até pixel, de uso sustentado, de consumo por frame ou comparação controlada com Artemis/Apollo e TailRemote. Não se pode inferir uma vantagem de desempenho. Nenhum ensaio abriu a tela do usuário para streaming, capturou microfone ou injetou controles no sistema.

## Cobertura e lacunas

| Marco | Implementação disponível | Critérios em aberto |
|---|---|---|
| M0 | Workspace, lock, CI declarada, contratos Rust, simulação de falha de reserva, geração e callback tardio, cena determinística e diagnóstico. | CI remota, ponte FFI completa, persistência do diário, validação de segredos no pacote e comparação com DataChannels. |
| M1 | Launcher GPUI com lista por argumentos e spawn local. FFmpeg para decodificação de teste e ffplay para exibição. CPAL, Opus e fila de seis blocos. | Validar interação e apresentação, integrar libav no processo, processador D3D11, swap chain DXGI, VSync, overlay e histogramas por etapa. |
| M2 | Host em CLI, convite efêmero, captura ddagrab, NVENC, canais de loopback e microfone, mapeamento limitado XInput para jogo em foco. | Serviço, agente, identidade persistente, revogação por dispositivo, catálogo, teclado e mouse completos, gamepad virtual, A/V sincronizado, captura e áudio reais, partida entre PCs e recuperação. |
| M3 | QUIC, NACK, cache de 1.024 blocos, até três pedidos por lacuna, prazo de 35 ms por lacuna, duas paridades em GF(256), histerese e simulador. | Pacing por classe, estimador e bitrate adaptativo, retomada autenticada, IDR sob demanda, perdas em rajadas, comparação física e ensaio longo. |
| M4 | Seleção de janela via gfxcapture, perfis manuais de codec, sonda de GPU e Wake-on-LAN. | Validar janela, AMF, QSV, Media Foundation, 10 bits, HDR, VRR, múltiplas GPUs, cache por driver, monitor virtual, dispositivos avançados, biblioteca, mDNS, áudio multicanal e ensaios 4K/144 Hz. |
| M5A | Fonte Swift com ScreenCaptureKit e VideoToolbox, caminho de cliente compartilhado, configuração CI macOS. | Compilar e validar no Mac, Metal nativo, Core Audio físico, gamepad, permissões, assinatura e quatro pares Windows/macOS. |

## Decisões de engenharia e revisão

| Responsável funcional | Decisão provisória | Custo e condição de revisão |
|---|---|---|
| Produto | Nome interno stream. Licença do produto em análise. Nenhum binário FFmpeg redistribuído. Código independente das referências. | Antes de distribuição pública, aprovar nome, licença, avisos de terceiros e inventário de dependências por plataforma. |
| Transporte | Quinn e rustls em vez de fechar agora o protocolo definitivo. Um fluxo confiável para autenticação e término, datagramas para os demais dados. MPEG-TS para H.264 e HEVC, Matroska live para AV1. | O compartilhamento da conexão pode atrasar áudio e comandos sob carga. Comparar RTP protegido e WebRTC com a mesma carga antes de congelar o protocolo. |
| Desktop | gpui-pre 0.3.14 sem patch local. gpui 0.3.0 usou trim_prefix instável nos toolchains testados. | Revalidar o pacote estável ao atualizar o Rust. O player continua em processo separado. |
| Mídia | FFmpeg e ffplay externos permitem testar a sessão com codecs reais. | Há cópias de dados comprimidos, buffers do player e dependência do PATH. Substituir o adaptador ao homologar D3D11 e Metal. |
| Segurança | Convite de uso único e sessão supervisionada, sem alterações de driver, serviço ou firewall. | Quem obtiver o convite pode usar a sessão. O primeiro contato pode consumir o convite. Não publicar como produto de acesso remoto antes da revisão de identidade, permissões e isolamento. |

