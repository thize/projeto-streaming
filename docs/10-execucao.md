# 10 · Executar e verificar o protótipo

[Início](../README.md) · [Critérios de aceite](08-backlog.md) · [Código do transporte](../desktop/src/net.rs)

Este diretório é a raiz do workspace Cargo. O protótipo atende uma conexão por execução, em uma rede local de confiança. O host roda na sessão interativa do usuário. Fechar a sessão com Ctrl+C encerra o trabalho. Não configurar encaminhamento de portas, execução elevada, serviço persistente ou acesso sem supervisão.

## Windows

No ZIP, executar `./stream.exe check` na pasta extraída com FFmpeg 8.1 no PATH. Para os outros comandos do ZIP, substituir o prefixo ` .\target\release\` por `.\`. Os scripts e as instruções de compilação destinam-se à árvore de fontes.

Usar PowerShell 7, Rustup com Rust 1.98.1, ferramentas C++ MSVC, SDK do Windows, CMake, Ninja e uma distribuição do FFmpeg com ffplay, libx264 e libopus no PATH. Os executáveis compilados são independentes do Cargo em tempo de execução. O FFmpeg e o ffplay continuam necessários. Não há cópias de bibliotecas dos forks.

~~~powershell
$env:_CL_ = "/Z7"
$env:CARGO_INCREMENTAL = "0"
cargo build --release --locked --features ui
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
.\target\release\stream.exe check
~~~

O parâmetro /Z7 evita a falha C1902 observada no teste de compilador do CMake para Opus. O comando check envia uma cena sintética com tom de áudio por QUIC em loopback. O consumidor decodifica para saída nula e encerra com erro se faltar algum bloco. Para exibir a cena, executar em dois terminais.

~~~powershell
# Terminal do host
$env:STREAM_SECONDS = "30"
.\target\release\stream.exe host demo 127.0.0.1:4343

# Terminal do cliente
.\target\release\stream.exe play 127.0.0.1:4343
~~~

Copiar a linha do convite para a entrada do cliente. A linha contém o certificado efêmero e um segredo aleatório. Compartilhá-la apenas com o destinatário autorizado por canal privado. Ela pode aparecer no histórico visual do terminal. O host aguarda a primeira conexão por 120 segundos. A primeira tentativa consome a instância, inclusive quando falha. Para revogar, encerrar o host. Reiniciar gera outra identidade e outro segredo.

Para usar o launcher, substituir o comando do cliente pelo seguinte. O launcher inicia um processo separado e o convite continua sendo digitado no terminal. Não iniciar duas conexões no mesmo terminal.

~~~powershell
.\target\release\launcher.exe 127.0.0.1:4343
~~~

## Dois computadores

Usar o IP privado da interface do host em ambos os computadores. O exemplo usa 192.168.1.50 e a porta UDP 4343. A captura começa depois de validar o convite. A opção desktop compartilha o monitor inteiro, inclusive notificações.

~~~powershell
# Host
.\target\release\stream.exe probe
$env:STREAM_ENCODER = "h264_nvenc"
$env:STREAM_MONITOR = "0"
$env:STREAM_FPS = "60"
$env:STREAM_KBPS = "12000"
.\target\release\stream.exe host desktop 192.168.1.50:4343

# Cliente
.\target\release\stream.exe play 192.168.1.50:4343
~~~

Para capturar janela no Windows, usar STREAM_EXE com o nome exato do executável, sem diretório ou espaços, e trocar desktop por window. A seleção por executável pode ser ambígua se houver várias janelas. Requer o filtro gfxcapture. Para acordar uma máquina compatível na LAN, usar o subcomando wake com o MAC da máquina autorizada. Não há descoberta automática.

| Opção de ambiente | Efeito |
|---|---|
| STREAM_ENCODER | libx264 por CPU ou h264, hevc, av1 seguidos de _nvenc, _amf ou _qsv. NVENC é o padrão da captura Windows. O caminho alternativo faz download da textura para RAM. O comando probe testa encoders com cena sintética, sem capturar a tela. |
| STREAM_HW=1 | Solicita d3d11va no Windows ou videotoolbox no macOS. O modo gráfico depende da interoperabilidade disponível no ffplay. Desativado por padrão. |
| STREAM_FPS e STREAM_KBPS | De 15 a 144 fps e de 500 a 100000 kbps. Padrões de 60 e 6000. Não implicam homologação desses modos. |
| STREAM_FEC | 0 usa apenas retransmissão. 1 ou 2 adicionam uma ou duas paridades a cada cinco blocos. auto sobe com pelo menos três pedidos em um segundo e desce após cinco segundos sem pedidos. O custo adicional pode atingir 40% dos dados antes dos cabeçalhos. |
| STREAM_LOOPBACK=1 no host Windows e STREAM_LISTEN=1 no cliente | Captura o dispositivo de saída padrão e reproduz por Opus independente. Preferir fones. |
| STREAM_MIC=1 no cliente e STREAM_MIC_RETURN no host | Ativa o microfone padrão e envia áudio mono. A variável do host contém o nome exato de uma saída existente, por exemplo a entrada de um cabo virtual instalado pelo usuário. A transmissão do mic é habilitada pelo cliente mesmo se o host descartar o áudio. Usar Ctrl+C para desligar. |
| STREAM_AUDIO no host Windows | Dispositivo DirectShow nomeado, misturado no contêiner como alternativa ao loopback. Não ativar as duas rotas ao mesmo tempo. |
| STREAM_GAME_PID no host e STREAM_PAD=1 no cliente Windows | PID local do jogo autorizado em primeiro plano. XInput 0 com ffplay em foco. Direcional e analógico esquerdo em WASD, A em espaço, X em E, B em F, analógico direito em movimento do mouse. Sem driver virtual. |
| STREAM_DROP=1 | Omite um bloco em cada 53 na fonte demo para testar perda. Não afeta captura real. |

Só ativar áudio e controle durante a sessão autorizada e em um terminal dedicado. As variáveis permanecem no processo do terminal. O canal Opus nativo usa frames de 5 ms, entrada float mono ou estéreo e saída float estéreo a 48 kHz. O retorno de áudio ainda não inclui cancelamento de eco. O controle usa snapshots e libera teclas em perda de foco, expiração ou encerramento normal. O PID não identifica permanentemente um executável. Conferir o PID a cada sessão. Não usar com aplicativos sensíveis ou privilégios administrativos.

## macOS em desenvolvimento

Compilar no Mac com Xcode e SDK que ofereça ScreenCaptureKit, Rust e FFmpeg. A captura Swift usa a lista de telas ordenada por displayID e exige autorização local. O helper precisa ficar junto do binário Rust. A sessão usa H.264 VideoToolbox em tempo real e remultiplexação pelo FFmpeg. O cliente usa ffplay. Testar permissões, revogação, mudança de tela e encerramento antes de distribuir.

~~~sh
cargo build --release --locked --features ui
swiftc -O -parse-as-library macos/Capture.swift -o target/release/screen-host
target/release/stream check
target/release/stream host desktop 127.0.0.1:4343
~~~

## Evidência

~~~powershell
pwsh -File ferramentas/validar.ps1
pwsh -File ferramentas/processos.ps1
pwsh -File ferramentas/processos.ps1 -Janela
.\target\release\stream.exe lab
~~~

O primeiro script gera dados em runs, compara duas sequências de 120 hashes e exige detectar uma sequência com um quadro removido. Exercita a sessão limpa, retransmissão e paridade. O segundo usa dois processos e uma porta dinâmica. A simulação usa cinco perfis e quatro estratégias com 1.000 slots de 1 ms por combinação. Os slots cobram os bytes de dados, paridade e retransmissão. Não modelam contenção de rádio ou o custo de controle do QUIC.

Os contadores delivered, lost, late e recovered medem blocos, não quadros. late inclui cópias redundantes que chegaram depois da entrega. nacks mede pedidos de retransmissão. RTT mede rede. Para declarar ganho de tempo entre comando e imagem, seguir o [protocolo físico](06-validacao.md).

