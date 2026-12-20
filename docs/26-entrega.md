# Entrega de desenvolvimento · M1 a M5A e M7

Este relatório registra a entrega anterior. Para os builds locais posteriores consulte [validação no Mac](28-validacao-local.md) e [clientes móveis](27-mobile.md).

[Windows x64](../dist/stream-0.2.0-desktop-windows-x64.zip) · [Fontes para Apple Silicon](../dist/stream-0.2.0-macos-source.zip) · [SHA-256](../dist/desktop.sha256) · [Painel](../roadmap.html)

Das 42 tarefas solicitadas, oito têm aceite formal. As 34 abertas incluem testes de campo e tarefas que dependem deles. Com M0 são 15 aceites em 49 tarefas. A próxima verificação na ordem do painel é C03, recuperar a duplicação DXGI durante uma troca real de modo com cursor e cores corretos.

| Marco | Aceites | Implementação disponível | Validação restante |
|---|---:|---|---|
| [M1](20-player.md) | 6/6 | GPUI separado do player D3D11VA, áudio e diagnóstico | Repetir a série longa na versão atual para comparação |
| [M2](21-lan.md) | 2/11 | Serviço por usuário, cofre, captura, transmissão, entrada, voz e processos | DXGI físico, partida em LAN, microfone, reconexão e dispositivos |
| [M3](22-rede.md) | 0/8 | Simulação, reparo, reconexão, orçamento agregado e adaptação | Sensor, carga real, LAN e Wi-Fi por oito horas cada |
| [M4](23-windows.md) | 0/9 | Encoders, modos de tela, cobertura visual, controles, áudio e biblioteca | Intel e AMD, periféricos, 4K, VRR, cor e restauração |
| [M5A](24-macos.md) | 0/2 | Fontes do host e cliente com script de validação | Compilar em Apple Silicon, verificar permissões e as combinações Windows/macOS |
| [M7](25-web.md) | 0/6 | WebRTC, arquivos, sala nativa e controle exclusivo por sala | Safari, redes distintas, TURN externo e comparação com sensor |

## Comparação do player Windows

A versão nova corrige a rajada inicial do FFmpeg na demonstração e aguarda a inicialização da GPU do cliente. O [ensaio](../ferramentas/ab-start.py) alternou duas versões em seis sessões de seis segundos por série, com vídeo sintético 640 × 360 a 60 Hz, áudio e QUIC confiável na mesma máquina. Cada coluna é a mediana de três execuções da [segunda série](../evidencias/desktop/startup.json). O processo do host, o FFmpeg, o cliente e o player foram amostrados juntos entre 0,75 e 5,3 segundos.

| Medida | Antes | Depois |
|---|---:|---:|
| Descartes na abertura | 43 | 2 |
| Descartes após abertura | 0 | 0 |
| Quadros apresentados de 360 | 317 | 358 |
| P95 da superfície pronta até Present | 6,428 ms | 3,385 ms |
| Bilhões de ciclos de CPU por segundo | 0,5538 | 0,5541 |
| Memória privada | 160,67 MiB | 145,30 MiB |
| Memória GPU medida | 22,79 MiB | 22,77 MiB |
| GPU 3D | 0,2621% | 0,2516% |
| GPU Video Decode | 1,8672% | 1,9669% |

Na [primeira série](../evidencias/desktop/startup-initial.json), a mediana de descartes de abertura caiu de 43 para 3. A leitura de tempo de CPU variou até zero em uma execução, por isso a segunda série inclui ciclos por processo. Nas duas séries não houve perda de transporte, falta ou estouro de áudio. A [reprodução avulsa](../evidencias/desktop/audio-summary.log) também apresentou 357 quadros, com P95 de 11,596 ms. A variabilidade e o aumento observado em Video Decode impedem garantir consumo igual ou menor. A espera inicial pode adiar o primeiro quadro. Nenhuma dessas medições inclui o percurso completo do comando até o pixel.

## Verificação local

- Os [54 testes Rust](../evidencias/desktop/input-tests.log), a formatação, o [Clippy](../evidencias/desktop/input-clippy.log) e a compilação TypeScript passaram. O linker avisou sobre DllMain importado de xinput.lib. Foram conferidos os ZIPs, o manifesto Windows e os binários de distribuição. O comparativo de abertura precede a atualização de entrada. A DLL de vídeo permaneceu idêntica.
- O [receptor de entrada](../engine/src/control.rs) passou na simulação de perda, duplicata, reordenação, sequência circular e fontes simultâneas. Foram recuperadas 179190 unidades horizontais e −141570 verticais, com mensagens de atualização para consumir o saldo. O limite por eixo é de 4096 acumuladas e 512 por mensagem. O [teste do Windows](../desktop/src/controls.rs) simulou falhas ao soltar tecla e botão. O teste não injeta entrada no sistema. O aceite C07 depende de C05 e da verificação em jogo.
- [Duas verificações de transporte](../evidencias/desktop/sensor-package.log) entregaram 1250 e 1248 unidades sem perdas. A [cena sintética NVENC](../evidencias/desktop/scene.json) entregou 6652 e a [reabertura GPUI](../evidencias/desktop/reopen-audio.json) entregou 7526, ambas sem perda. O launcher identificou uma sessão ativa e nenhuma após o fim.
- A [captura WGC](../evidencias/m2/resize/capture.json) passou de 1080p para 720p e voltou, com 325 quadros, um reinício e dois IDRs forçados. Na [regressão de abertura](../evidencias/m2/resize/early/capture.json) foram decodificados 335 quadros com um único cabeçalho RAW1, inclusive com o reinício solicitado antes da primeira imagem. O [teste do pacote com campo.ps1](../evidencias/m2/field.json) entregou 4002 unidades sem perdas em loopback.
- Na versão intermediária, nas [seis sessões alternadas](../evidencias/m2/transition/summary.json), o intervalo mediano entre pacotes na troca de bitrate caiu de 282,991 para 25,331 ms e no reinício forçado caiu de 453,920 para 300,021 ms. A mediana de quadros decodificados em seis segundos passou de 325 para 348. O P95 mediano de codificação subiu de 1,7585 para 2,8544 ms. A comparação usou uma janela sintética 1080p60, sem leitura de consumo. Esses tempos descrevem interrupções do host.
- Na versão atual, a troca dinâmica de taxa em H.264 levou 17,245 ms entre pacotes. O [perfil de energia e tempos](../evidencias/m2/profile/summary.json) mostra a subida do P95 também com taxa fixa quando a placa reduz os clocks. Os [ensaios de movimento e barras](../evidencias/m2/profile/cycle/rates.json) incluem todas as janelas que ficaram fora da tolerância. Em movimento foram 20 de 21 dentro da tolerância. Consulte [o método e as limitações](22-rede.md).
- A [prova do player](../evidencias/video/warm/acceptance.json) apresentou 227 de 240 quadros no cenário normal, 182 com amostragem de cor e 93 com sobrecarga induzida de 40 ms.
- Os [quatro testes do analisador](../evidencias/m3/m3-field-test.log) validaram o pareamento por identificador, as margens dos percentis, a rejeição de dados inválidos e os requisitos de tempo e quantidade mesmo com Python otimizado. Foram usados dados sintéticos. A [campanha com sensor](22-rede.md) continua pendente.
- Com teto de 4500 kbps, o [envio agregado](../evidencias/desktop/wire.json) mediu 3833 e 3955 kbps. A [matriz de encoders](../evidencias/m4/matrix.json) ficou dentro do orçamento em 12 de 18 cenários. As seis combinações de 4K a 120 ou 144 Hz continuam fora da meta.
- Foram testados [revogação no painel](../evidencias/m4/access.json), [prévia da cobertura](../evidencias/m4/preview.json) e [dois contatos simulados](../evidencias/m4/contacts.json). A cobertura é visual e depende da saída existente. O SDL3 opcional converte giroscópio e touchpad em movimento de mouse. O perfil de teclado de jogo é limitado a WASD, espaço, E e F.
- A [sala nativa](../evidencias/m7/room.json) compartilhou uma fonte, negou controle ao observador e recuperou o titular após falha em 1616 ms. A sala aceita de dois a quatro participantes com vídeo H.264 em MPEG-TS. O microfone fica na sessão individual. O controle web atua na cena de demonstração. As salas web e nativa são independentes. O [laboratório](25-web.md) comparou TURN local e QUIC com perda induzida.

## Primeiro uso

1. Extraia o Windows em pasta nova. Uma extração reutilizada apresentou acesso negado ao iniciar um processo filho. Os executáveis de desenvolvimento não têm assinatura Windows. Prepare ffmpeg e ffplay no PATH e as DLLs compartilhadas compatíveis na pasta native conforme GUIA.md. Execute .\stream.exe check no PowerShell.
2. Na rede de teste siga [o roteiro LAN](21-lan.md). Use campo.ps1 nas duas pontas e m3-field.py para analisar as medições com referência local opcional. Evite expor portas diretamente à internet.
3. No Mac, instale as dependências do [guia Apple](24-macos.md) e rode sh macos/validate.sh na pasta stream das fontes extraídas.
4. Para a sala local execute .\stream.exe web 127.0.0.1:8080 e abra somente no host o link privado impresso. Compartilhe apenas o convite de convidado.
