# Stream CLI para Linux ARM64

O arquivo `Stream-Linux-arm64-cli.tar.gz` contém o programa de terminal para Linux AArch64, compilado no Apple Silicon e testado com Debian 13 virtualizado. O pacote foi preparado para glibc 2.38 ou posterior. Mantenha ALSA, FFmpeg com x264 e Opus e ffplay disponíveis. Instale o Secret Service e secret-tool para guardar vínculos. A interface GPUI, o AppImage e o Steam Deck exigem validação adicional.

## Testar o transporte local

Em um diretório vazio, extraia o arquivo e execute uma cena sintética de cinco segundos. Os comandos não capturam o desktop.

```sh
tar -xzf Stream-Linux-arm64-cli.tar.gz
STREAM_SECONDS=5 STREAM_RTP=1 ./stream check
STREAM_SECONDS=5 STREAM_RELIABLE=1 ./stream check
```

Para conexão entre computadores use somente uma rede de confiança e o IP local da máquina que hospeda a sessão. Execute `STREAM_RELIABLE=1 ./stream host demo IP_LOCAL:4343`. No receptor execute `./stream play IP_LOCAL:4343` e forneça o convite pelo terminal quando solicitado. O convite é privado, expira em 120 segundos e tem uso único.

## Selecionar monitor ou janela no Linux

O modo experimental `STREAM_RELIABLE=1 ./stream host portal IP_LOCAL:4343` requer uma sessão gráfica com XDG Desktop Portal, um provedor de ScreenCast, PipeWire e GStreamer. Verifique os elementos com `gst-inspect-1.0`, em particular pipewiresrc, videoconvert, videorate, y4menc e fdsink. O seletor abre antes da emissão do convite. Escolha uma única janela ou monitor. A autorização não persiste. O modo permite visualização sem áudio global, câmera, texto, controle ou microfone.

O processo usa o descritor concedido pelo portal e o identificador do nó escolhido. A cadeia de vídeo passa por I420 e FFmpeg. O encoder padrão é libx264. Para testar uma GPU compatível use STREAM_ENCODER=h264_vaapi ou h264_nvenc. Encerrar a autorização do portal encerra o fluxo. Sem portal a captura falha, sem tentar outra fonte. O modo X11 legado exige a escolha explícita de host desktop e DISPLAY local. A transmissão de uma tela real por PipeWire, o desempenho da GPU e a revogação no compositor continuam pendentes.

## Reproduzir no Mac Apple Silicon

Use Xcode, Rust com rustup, Zig, LLVM 22, Python 3, CMake, make, pkg-config e o Stream local no diretório de aplicativos do usuário. O script `bash linux/test-on-mac.sh` baixa pacotes Debian e o código do FFmpeg para `target/linux-deb`, confere os resumos SHA-256 e prepara o kernel e o sistema de arquivos em memória. O laboratório usa uma compilação de FFmpeg com x264 e Opus exclusivamente nos testes. O arquivo da CLI não inclui esse FFmpeg, o kernel ou bibliotecas do Debian.

O teste inicia uma máquina temporária com dois processadores virtuais, 1,5 GiB de memória e sem disco, interface de rede ou pastas compartilhadas. O sistema executa os testes Rust, verifica rotas IPv4 e IPv6 locais e verifica a recusa de captura quando o portal está ausente. Uma segunda inicialização valida os dois transportes de vídeo. Nas duas execuções seguintes, o transmissor Linux conversa com o receptor macOS e depois os papéis se invertem.

Uma porta virtio privada transporta os datagramas entre dois endereços de loopback. As duas instâncias usam os binários reais com H.264, áudio Opus e decodificação sem janela. O teste exige saída normal das duas pontas e contadores positivos de entrega sem perda final. Esse arranjo não mede latência de uma LAN física, taxa de atualização de um monitor ou perda de pacotes na internet. Os relatórios ficam em `runs/mac/linux-guest.log`, `linux-media.log`, `linux-linux-host.log` e `linux-mac-host.log`.

## Player Vulkan e AppImage de terminal

O [player opcional](../linux/VULKAN.md) usa SDL3 e Vulkan. A VM Debian ARM64 reproduziu uma sessão QUIC no X11 com Xvfb e Lavapipe. A leitura de pixels confirmou que a imagem renderizada variava. O teste também verificou a saída para ffplay antes de consumir a entrada quando o renderizador falhou. O caminho usa cópia pela CPU e saída de áudio simulada. Wayland, DMA-BUF, sincronismo prolongado, áudio real e GPU física ainda exigem ensaio.

Após preparar o laboratório com `bash linux/test-on-mac.sh`, execute `python3 linux/test-vulkan.py` e `python3 linux/test-appimage-cli.py --download`. O segundo comando guarda ferramentas com SHA-256 conferido em `runs/linux/appimage-cache`. Nas repetições locais, omita `--download`. A distribuição local incorpora `Stream-CLI-aarch64.AppImage` quando a imagem testada corresponde ao binário Linux atual. A VM extrai e executa a CLI sem FUSE. Esse pacote requer FFmpeg, ALSA e glibc e não inclui o launcher GPUI nem o player opcional. Faltam instalação em distribuição limpa e validação no Steam Deck.
