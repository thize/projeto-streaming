# M5A · macOS 13 ou posterior

O arquivo stream-0.2.0-macos-source.zip contém o código e os arquivos web já compilados. Após instalar as dependências, na pasta stream execute sh macos/validate.sh para compilar, verificar assinaturas e testar loopback sem captura da tela. Para parear use ./stream agent IP_DO_MAC:4343 e os comandos pair e serve descritos no guia LAN. O serviço por named pipe é exclusivo do Windows.

No Apple Silicon, instale Xcode Command Line Tools, Rust e dependências de compilação (Homebrew ffmpeg, cmake, pkg-config, opus, Node). Na raiz do projeto execute

```sh
npm ci --prefix web --ignore-scripts
npm run build --prefix web
cargo test --locked --all-features
cargo build --locked --release --features ui
sh macos/build.sh
cd target/release
STREAM_SECONDS=5 ./stream check
```

O script verifica seis assinaturas locais. Para usar uma identidade do Mac exporte STREAM_SIGN_IDENTITY antes de executar. O padrão ad hoc serve para desenvolvimento local. Não há notarização ou distribuição de dependências do Homebrew. Recompile após mudar dependências. As credenciais pareadas usam Keychain pelo auxiliar peer-vault.

Use as instruções de pareamento de 21-lan.md. No host selecione desktop, STREAM_ENCODER=h264_videotoolbox, STREAM_MONITOR=0 (índice na ordem do displayID) e opcionalmente STREAM_LOOPBACK=1. Autorize a gravação de tela e áudio. ScreenCaptureKit usa as dimensões físicas do modo e transmite áudio estéreo a 48 kHz em blocos Opus de 5 ms. No cliente use STREAM_NATIVE=1 e STREAM_LISTEN=1. Permita o microfone apenas para voz. F8 alterna o envio e Esc fecha o player. STREAM_PAD=1 mapeia o primeiro controle para teclado e mouse. STREAM_MOUSE=relative ou absolute habilita WASD, espaço, E e F. Coordenadas absolutas se referem à tela principal. No host use o perfil play, STREAM_INPUT=1 e STREAM_GAME_PID do jogo em primeiro plano. Autorize Acessibilidade para game-input.

## Aceite pendente

Repita Windows → Windows, Windows → Mac, Mac → Windows e Mac → Mac. Registre versões, escala Retina, CPU, GPU, memória, quedas e atraso. Troque a saída de áudio. Retire o foco com teclas pressionadas, revogue Acessibilidade e gravação de tela, encerre e reabra dez vezes. Confira liberação de teclas e superfícies Metal, interrupção da captura e ausência de processos órfãos. Este código foi preparado no Windows e aguarda compilação e execução no Mac.

### Sensores opcionais

Com STREAM_PAD=1 em modo relativo, STREAM_GYRO=1 converte rotação em movimento do mouse. STREAM_TOUCHPAD=1 habilita o touchpad do DualShock, clique e segundo contato como botão direito. O mapeamento é local e transmite apenas deltas e botões pelo canal de controle. Não transporta os valores brutos de IMU. Confira foco, reconexão e repouso no hardware. Referências da Apple para [GCMotion](https://developer.apple.com/documentation/gamecontroller/gcmotion) e [DualShock](https://developer.apple.com/documentation/gamecontroller/gcdualshockgamepad).
