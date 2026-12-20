# M7 · WebRTC sob demanda

Execute stream web 127.0.0.1:8080 e abra o link privado do proprietário neste computador. Escolha a cena sintética ou selecione uma fonte no navegador. O QR de convidado vale 120 segundos e só pode ser usado uma vez. Mantenha o link do proprietário em segredo. A sessão nativa não inicia o servidor web.

Para outros dispositivos configure um proxy HTTPS de confiança para o loopback e STREAM_ORIGIN com a origem HTTPS sem caminho. Configure STREAM_STUN para descoberta externa apenas se desejado. NAT restritivo ou bloqueio UDP pode exigir relay. Use STREAM_TURN (turn ou turns), STREAM_TURN_USER e STREAM_TURN_PASSWORD com credenciais temporárias que o provedor autorize compartilhar com os participantes. Nunca use um segredo administrativo. STREAM_RELAY_ONLY=1 exige TURN e restringe o transporte WebRTC ao relay. A aplicação não fornece a infraestrutura TURN.

stream route IP:PORTA ou stream route [IPv6]:PORTA verifica se o SO consegue selecionar uma rota, inclusive por VPN já conectada. Não envia sondas. O painel mostra os tipos ICE, protocolo e RTT sem salvar endereços. A existência da rota local não garante alcance nem identifica uma VPN. Teste em redes distintas antes de publicar.

## Pausa ao trocar de aba

Quando o convidado oculta a aba, o vídeo fica oculto e pausado, o som é silenciado e os comandos por toque ou teclado ficam bloqueados. Na volta, use **Retomar vídeo** e, se quiser ouvir, **Ouvir áudio**. O vínculo e a conexão WebRTC continuam ativos. A troca de aplicativo na máquina que compartilha a tela mantém a captura em andamento.

## Permissões

O host mantém a decisão de controle por geração, invalida a anterior antes de conceder a seguinte e pode devolver o controle após uma desconexão. O controle atua sobre a cena web. Não há injeção de comandos no desktop pelo navegador. Compartilhar uma tela depende do seletor do navegador. Quem criou a sala autoriza a troca de texto e arquivos com um participante por vez, independentemente da permissão de controle.

## H04 · Texto e arquivos

Cada autorização recebe uma nova geração. O canal ordenado `transfer` leva a autorização e os dados na mesma sequência. Ao trocar de participante ou revogar o acesso, a sala invalida a geração anterior, interrompe as transferências e limpa os campos e o link de download. Se a leitura da área de transferência iniciada por **Colar** terminar depois dessa mudança, o navegador descarta o resultado. Arquivos já salvos permanecem no aparelho.

- **Texto** admite até 2.048 unidades UTF-16 por mensagem. Colar preenche o campo. O envio e a cópia do texto recebido exigem ações separadas.
- **Arquivo** aceita de 1 byte a 4 MiB. O nome tem até 120 unidades UTF-16 e aparece como texto simples. A validação recusa separadores de caminho, nomes reservados e nomes terminados em ponto ou espaço.
- **Progresso** aparece separadamente para envio e recebimento. O identificador da transferência e a posição de cada bloco em bytes permitem detectar blocos atrasados, repetidos ou fora de sequência. A transferência só é concluída após o receptor conferir o tamanho e o SHA-256. Em seguida, quem recebe pode escolher **Salvar**.
- **Cancelar** interrompe a transferência sem retirar a autorização. Após 30 segundos sem atividade, a transferência expira. Para tentar novamente, selecione o arquivo e inicie outro envio.

Na rodada 109, a versão de distribuição foi testada no Mac com cena sintética de 960 × 540, por conexão direta e via TURN local. Chrome, Firefox e WebKit rejeitaram o arquivo corrompido, o bloco de uma autorização anterior e a leitura tardia da área de transferência. Nos seis ensaios, entre 34 e 46 quadros foram decodificados enquanto o envio avançava de 1% a 45%. O Chrome também descartou um arquivo sem o último bloco após 30 segundos. Os [relatórios](../evidencias/local-mobile/web-109.json) registram os intervalos e contagens. Falta medir a cadência com jogo em primeiro plano.

As medições históricas abaixo são anteriores a esta revisão de H04.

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

## Consumo do relay

Com TURN configurado, o host pode preencher **Consumo de TURN** com o limite agregado em MB e o valor em reais por GB decimal. A aba soma bytes enviados e recebidos nas rotas por relay. A amostragem ocorre a cada segundo e pode ultrapassar o teto antes de desconectar. O cálculo depende das estatísticas fornecidas pelo navegador e não considera todas as despesas do servidor. Use também limites e credenciais temporárias no serviço TURN. A página não é um sistema de faturamento. A sala nativa com vários observadores aceita `STREAM_ROOM_KBPS` como orçamento de admissão, reservando espaço para áudio e transporte por cliente.

## Regressão local em macOS

O perfil temporário isolado resolveu a falha de inicialização do Firefox no Mac. Com o binário de release e os motores instalados, execute da raiz do projeto.

```sh
PROFILE=release STREAM_STALL_TEST=1 node web/browser-test.mjs chrome
PROFILE=release STREAM_STALL_TEST=1 node web/browser-test.mjs firefox
PROFILE=release STREAM_STALL_TEST=1 node web/browser-test.mjs webkit
PROFILE=release python3 ferramentas/browser-turn.py firefox
PROFILE=release python3 ferramentas/browser-turn.py webkit
PROFILE=release python3 ferramentas/browser-turn.py chrome
```

Chrome, Firefox e WebKit reproduziram diretamente e pelo TURN local. Os três passaram na troca de controle e no corte por cota. O Firefox pode usar indicações Send/Data sem abrir canais TURN e criar uma alocação por interface. O laboratório limita as alocações a 32 e mantém o socket em 127.0.0.1. No perfil temporário do Firefox, o teste de relay habilita loopback e admite como origem os endereços do próprio Mac com rota marcada LOCAL. Os relatórios com relay usam o sufixo `-relay.json`.

A medição usa os incrementos de bytes do transporte. Se o navegador omitir esses contadores, usa o par ICE e depois os dados de mídia e canais. A estimativa considera uma camada por amostra. O valor pode diferir da fatura real e a cota pode ser ultrapassada entre leituras.

A execução do WebKit automatizado não homologa o Safari. A negociação de um convidado tem limite de 20 segundos. Se falhar, o painel mantém as demais sessões e permite emitir outro convite. Os três motores passaram no teste de um convidado que não responde enquanto o primeiro mantém o controle.
