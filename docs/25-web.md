# M7 · WebRTC sob demanda

Execute stream web 127.0.0.1:8080 e abra o link privado do proprietário neste computador. Escolha a cena sintética ou selecione uma fonte no navegador. O QR de convidado vale 120 segundos e só pode ser usado uma vez. Mantenha o link do proprietário em segredo. A sessão nativa não inicia o servidor web.

Para outros dispositivos configure um proxy HTTPS de confiança para o loopback e STREAM_ORIGIN com a origem HTTPS sem caminho. Configure STREAM_STUN para descoberta externa apenas se desejado. NAT restritivo ou bloqueio UDP pode exigir relay. Use STREAM_TURN (turn ou turns), STREAM_TURN_USER e STREAM_TURN_PASSWORD com credenciais temporárias que o provedor autorize compartilhar com os participantes. Nunca use um segredo administrativo. STREAM_RELAY_ONLY=1 exige TURN e restringe o transporte WebRTC ao relay. A aplicação não fornece a infraestrutura TURN.

stream route IP:PORTA ou stream route [IPv6]:PORTA verifica se o SO consegue selecionar uma rota, inclusive por VPN já conectada. Não envia sondas. O painel mostra os tipos ICE, protocolo e RTT sem salvar endereços. A existência da rota local não garante alcance nem identifica uma VPN. Teste em redes distintas antes de publicar.

## Permissões

O host mantém a decisão de controle por geração, invalida a anterior antes de conceder a seguinte e pode devolver o controle após uma desconexão. O controle atua sobre a cena web. Não há injeção de comandos no desktop pelo navegador. Compartilhar uma tela depende do seletor do navegador. O host precisa liberar separadamente texto e arquivos. Cada troca usa até 2048 caracteres ou 4 MiB, limite de fila, verificação SHA-256 e ação explícita para salvar. Revogar limpa a transferência. Arquivos já salvos permanecem com o usuário.

## Comparação local

Playwright, duas páginas na mesma máquina, cena 960×540 solicitando 30 fps. A janela de medição inclui seleção e verificação de 3.145.729 bytes. Veja evidencias/m7.

| Navegador Windows | Codec | Quadros decodificados no intervalo | Intervalo |
|---|---|---:|---:|
| Chrome 159 | H.264 + Opus | 8 | 3,851 s |
| Edge 159 | H.264 + Opus | 10 | 4,410 s |
| Firefox 144 | VP8 + Opus | 113 | 5,695 s |
| WebKit 26 | WebRTC indisponível nesse ambiente | — | — |

Os três primeiros passaram por convite, autenticação, reprodução, integridade, limite, revogação, troca e devolução de controle. A baixa cadência no Chromium sem janela exige novo teste em primeiro plano. A contagem de descartes do receptor não inclui quadros que o emissor deixou de gerar. Safari, VPN e TURN em redes externas permanecem pendentes.

Manter ambos os transportes. O cliente nativo integra entrada no jogo, controle da fila de apresentação e NVENC. O WebRTC permite convidados sem instalar software e usa o compartilhamento do navegador como origem. O teste nativo de 30 minutos e este ensaio curto têm cargas e resoluções diferentes. Não permitem atribuir uma diferença de latência ao transporte. Para essa comparação repetir a mesma cena, duração, bitrate, rota e medição por sensor nos dois clientes.

## Laboratório de rede comparável

Execute python ferramentas/m7_lab.py após instalar as dependências web e compilar o perfil distribution. O laboratório restringe os sockets a 127.0.0.1. O teste WebRTC usa duas páginas limpas no Chrome e um subconjunto de TURN com credenciais temporárias. A entrega só ocorre entre alocações internas autenticadas. O laboratório não encaminha tráfego para endereços fornecidos pelos clientes. Referências de protocolo [TURN](https://www.rfc-editor.org/rfc/rfc8656.html) e [STUN](https://www.rfc-editor.org/rfc/rfc8489.html).

Ambas as rotas usaram testsrc2, 640×360 a 30 fps, áudio senoidal de 440 Hz, H.264, Opus, teto de vídeo de 2500 kbps e limite simulado de 20 Mbps por direção. O WebRTC recodificou a fonte MP4 gerada localmente enquanto o host nativo gerou a cena diretamente. O ensaio web mediu 12 segundos após iniciar a reprodução. A duração nativa também inclui abertura e encerramento. Sem rede física e sem medição óptica.

| RTT configurado e perda | WebRTC via TURN local | QUIC confiável |
|---|---|---|
| 0 ms e 0% | 358 decodificados, 0 descartados, RTT observado de 4 ms | 3341 blocos entregues, 0 faltantes em 12,275 s |
| 30 ms e 1% | 359 decodificados, 0 descartados, 23 pacotes de vídeo perdidos, RTT observado de 48 ms | 3339 blocos entregues, 0 faltantes em 12,868 s |

O laboratório descartou 39 datagramas na segunda rodada web e 43 na nativa. A entrega completa pelo QUIC confiável pode envolver espera por retransmissões. Os blocos recebidos no modo nativo e os quadros decodificados no navegador não são métricas intercambiáveis. A espera média no jitter buffer do navegador foi 32,6 e 32,0 ms, respectivamente. O teste não isolou o efeito do relay sobre esse tempo. Os resultados justificam preservar os dois caminhos e medir botão até pixel em campo antes de decidir sobre consolidação.

Ambas as páginas usaram pares ICE relay/relay. O interceptador do contexto registrou zero tentativas de HTTP externo. A política recusava qualquer origem diferente da sala e o teste não abriu microfone ou monitor. As métricas não guardam o SDP, credenciais, convites, endereços ICE nem nomes de usuários. O teste de HTTP cobre as páginas do aplicativo, sem auditar comunicações internas do navegador ou de todo o sistema. Arquivos em evidencias/m7/lab-*.json.
