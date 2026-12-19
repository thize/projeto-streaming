# Validação local do protótipo 0.2

[Guia de execução](13-execucao-v2.md) · [Evidências](../evidencias/v2/) · [Backlog](08-backlog.md)

O escopo inclui 43 tarefas até M5A e seis de M7. Sete têm critérios atendidos, 38 estão em andamento e quatro permanecem pendentes. Um teste parcial não libera o marco. Os registros de builds diferentes devem ser identificados pelo hash em cada ensaio. binarios.json identifica os artefatos de distribuição.

## M0 · contratos e transporte

A01, A02 e A04 mantêm as evidências anteriores. A03 inclui versão da ABI, cancelamento, callback tardio e exercício de 1.000 ciclos de handles com engine.dll. A05 inclui contrato inválido e segredo fictício nos diagnósticos, inventário e workflow desktop. A execução foi local, sem CI remota. A07 exercita falha na reserva, reconciliação e encerramento repetido com diário persistente e recursos simulados.

Matriz de A06

| Implementação | Licença e ambiente exercitado | Proteção e filas |
|---|---|---|
| Quinn 0.11.12 e rustls 0.23.48 | MIT ou Apache-2.0 para Quinn, Apache-2.0, ISC ou MIT para rustls. Windows x64 | QUIC com TLS 1.3. Datagramas e streams compartilham congestionamento. O modo confiável pode reter dados posteriores durante retransmissão. |
| WebRTC integrado ao Chrome 159.0.8154.108, Edge 159.0.4402.55 e Firefox 144.0.2 | Termos do navegador instalado, sem redistribuição. Windows | DTLS-SRTP para mídia, SCTP sobre DTLS para dados. Controle e arquivo em canais distintos ainda disputam o enlace. |
| WebKit de teste 26.0 | Windows, sem redistribuição | RTC indisponível. Safari continua sem validação. |
| axum 0.8.9 e qrcode 0.14.1 | MIT e MIT ou Apache-2.0 respectivamente, Windows | Sinalização local e convite temporário. QR contém credencial. HTTP local não oferece proteção para publicação externa. |

Manter QUIC nativo e WebRTC no navegador enquanto não houver equivalência medida de controle de filas e acesso ao decoder. Não há necessidade de iniciar o gateway para a sessão nativa.

## M1 e M2 · Windows

B01–B03. O player opcional usa libav via ponte C++ com D3D11VA e textura NV12 (103), flip discard e fila de um quadro. Falta validar cores por pixels e retirar o processo FFmpeg do host. Com espera DXGI antes da apresentação, P95 de quadro pronto até Present caiu de 33,436 para 8,447 ms a 120 fps e de 33,431 para 7,026 ms a 144 fps. O monitor opera a 60 Hz e houve mais descartes intermediários. Atraso induzido de 40 ms deixou 68 de 180 quadros apresentados. Ver initial.txt e waitable.txt.

B04–B06. Faltam dispositivos físicos, restauração completa do launcher e 30 minutos com apresentação gráfica. O player nativo é de vídeo. O áudio CPAL é separado.

C01–C11. Captura de janela WGC com build otimizada, 3.378 entregas, 292 quadros decodificados, 271 apresentados, 21 descartes iniciais e zero posteriores. P99 até Present de 0,731 ms, sem medir varredura da tela. Agente supervisionado por stdio, revogação, snapshots cumulativos e ciclo de processo autorizado foram exercitados localmente. Faltam duplicação de desktop em sessão completa, dois PCs, microfone físico, mute durante sessão e relatório de retomada de jogo real.

| Ensaio local sintético 640×360 a 60 fps | Entregas | Perdas informadas |
|---|---:|---:|
| reliable-1800, build anterior a STR2, stream confiável, 30 min | 1.301.926 | 0 |
| v2-0-300, debug STR2, datagramas com FEC, 5 min | 216.987 | 0 |

Ambos terminaram com código zero e saída de vídeo nula. O primeiro ensaio por datagramas teve corrupção de pacote. O teste confiável usou outra modalidade e a repetição STR2 foi mais curta. O pico de memória residente somada dos quatro processos no teste longo foi 288,13 MiB, com possível contagem dupla de páginas compartilhadas. Os ensaios não certificam o ZIP por 30 minutos, ausência de vazamento ou perda física da rede.

## M3 · recuperação de perdas

D01–D05. Simulação determinística de 20 combinações com orçamento igual de 1.139.000 bytes de payload e reparo, grupos de dez blocos e prazo RTT/2 + 35 ms. Grupos úteis por modo em simulacao.json.

| RTT e perda | Sem reparo | RTX | FEC | Híbrido |
|---|---:|---:|---:|---:|
| 2 ms e 0% | 100 | 100 | 83 | 83 |
| 10 ms e 1% | 90 | 98 | 83 | 83 |
| 30 ms e 3% | 4 | 4 | 74 | 71 |
| 80 ms e 5% | 1 | 1 | 50 | 51 |
| 120 ms e 10% | 1 | 1 | 2 | 2 |

Manter FEC opcional. Há duas paridades GF256, CRC, pacing de vídeo e expiração e deduplicação de NACK. Grupos simulados não equivalem a frames exibidos. D06–D08 ainda exigem retomada transparente, estimador de banda, adaptação de bitrate, solicitação de IDR e oito horas por cenário com margem de erro.

## M4 e M5A · hardware

E01–E03. Na RTX 4070 SUPER, em quatro pares alternados H.264 1080p60, P99 do envio de frame bruto por pipe até pacote framecrc passou de 35,663–36,307 ms para 5,399–5,667 ms com NVENC e parâmetros de baixa latência. Ver alternado.json. Cache por GPU, driver, tela, codec e resolução. Faltam AMF, QSV, Media Foundation e HDR com tone mapping.

E04–E09. Rollback de tela simulado e recusa de driver, sem instalar ou remover drivers. Quatro controles ViGEm com índices XInput 0–3, retorno de vibração e liberação em duas rodadas. Falta reconexão em jogo, caneta, surround, Bluetooth, AEC, restauração física e homologação em 120/144 Hz. Diagnósticos, catálogo e Wake-on-LAN exigem validação entre máquinas.

F01–F05. Código Apple inclui ScreenCaptureKit, VideoToolbox, Metal e script de assinatura. Sem compilação ou teste em Mac neste ambiente.

## M7 · navegador

H01–H06. Em localhost, Chrome e Edge negociaram H.264, Firefox usou VP8. Ver web/*.json. Os testes cobrem vídeo, faixa de áudio, QR, rejeição de acesso sem credencial e de reuso, controle da demonstração, transferência de 50.001 bytes com SHA-256, cancelamento, limites, revogação e recuperação da posse. A taxa observada em abas automatizadas foi de 2 a 20 fps. O compartilhamento é entre navegadores. Faltam integração ao host nativo, controle do sistema, Safari, VPN, redes distintas, relay, disputa com jogo sob carga e auditoria externa.

## Verificação reproduzível

Rodar na raiz do projeto com dependências disponíveis.

```powershell
cargo fmt --check
cargo test --locked --offline --all-features -- --include-ignored
cargo clippy --locked --offline --all-targets --all-features -- -D warnings
node ferramentas/gerar.mjs
```

25 testes Rust passaram, 12 do motor e 13 do aplicativo. Formatação e Clippy passaram. O linker avisou sobre DllMain importado em xinput.lib. O teste de controles passou. O pacote extraído passou no check com FFmpeg externo disponível.
