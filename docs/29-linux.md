# Linux

O Stream para Linux compartilha a tela, recebe sessões e abre a mesma interface do Windows e do Mac. Ele é distribuído em um único arquivo AppImage, que precisa de glibc 2.39 ou mais nova. Foi testado em máquinas virtuais e em contêineres. Placas AMD e Intel, Steam Deck e telas físicas ainda precisam de ensaio.

## Instalar

1. Copie `Stream-x86_64.AppImage` para uma pasta sua e permita a execução com `chmod +x Stream-x86_64.AppImage`.
2. Abra o arquivo. Para colocá-lo no menu de aplicativos, execute `./Stream-x86_64.AppImage --install`.
3. Para controlar este computador à distância, execute uma vez `./Stream-x86_64.AppImage --install-input`. O sistema pede a senha de administrador e passa a permitir teclado, mouse e controle virtuais a quem estiver usando o computador.

Sem FUSE, defina `APPIMAGE_EXTRACT_AND_RUN=1`. Para desfazer, use `--remove-input` e `--uninstall` e apague o arquivo.

| Programa do sistema | Para quê | Sem ele |
|---|---|---|
| `secret-tool` e um cofre de senhas (GNOME Keyring, KWallet) | Guardar os aparelhos autorizados | Não é possível registrar aparelhos |
| `parec` e `pactl`, ou `pw-record` | Enviar o som do computador | A sessão segue sem som |
| Plugin do ALSA para PipeWire ou PulseAudio | Ouvir o outro computador | Usa a saída direta do ALSA |
| `wl-copy` e `wl-paste` no KDE e no sway. `xclip` no X11 e no GNOME | Texto, imagem e arquivo copiados | A troca fica desligada |

Os drivers de vídeo, o VA-API, o PipeWire, o X11 e o Wayland são sempre os do sistema. O pacote leva cópias de reserva das bibliotecas que podem faltar e só as usa quando o sistema não tem a dele.

## Compartilhar a tela

| Sessão | Captura | Controle |
|---|---|---|
| X11 | Direta, com escolha do monitor | `/dev/uinput`. Sem ele, XTest |
| Wayland com GNOME ou KDE | Aviso do sistema e PipeWire | O mesmo aviso pede o controle. Sem ele, `/dev/uinput` |
| Wayland com sway e outros wlroots | Aviso do sistema e PipeWire | `/dev/uinput` |
| Sem desktop, com `STREAM_LINUX_CAPTURE=kms` | KMS, como administrador | `/dev/uinput` |

No Wayland, a tela escolhida fica salva para os próximos inícios. Escolha **Perguntar a cada início** na lista de telas para esquecer. Se o controle for recusado, a sessão vira só visualização. Fechar o compartilhamento no sistema encerra o vídeo.

O codificador é escolhido por teste real, nesta ordem: NVENC, VA-API, V4L2 e libx264. No VA-API, a imagem vai da tela ao codificador sem passar pela memória principal (DMA-BUF) enquanto o ponteiro é desenhado pelo cliente. O KMS também lê o ponteiro da placa. Fora de máquinas virtuais, o ponto exato do clique não é informado pela placa, e o canto da imagem do ponteiro é usado no lugar.

O perfil **Jogo** aceita teclado, mouse e controle apenas com a janela do jogo em primeiro plano. Ele funciona com janelas X11, inclusive pelo XWayland, que é o caso da Steam e do Proton. O Wayland não informa a janela ativa, então um jogo nativo de Wayland não recebe comandos nesse perfil.

## Assistir

O player abre em X11, em Wayland e direto na tela, sem desktop (KMSDRM). Ele decodifica por VA-API com DMA-BUF, NVDEC, V4L2 ou CPU, e troca sozinho para o próximo caminho quando um falha. O registro `linux_player` mostra o caminho em uso em `decoder` e `transfer`: `dmabuf` é sem cópia e `cpu` é com cópia. **Ctrl+Alt+Shift+O** mostra as medições. **Ctrl+Alt+Shift+X** alterna a tela cheia.

O som abre com 10 ms de reserva. Quando o servidor de som trabalha em passos maiores, o Stream percebe a perda em poucos segundos e dobra a reserva, até 80 ms.

No Gamescope, o app abre em tela cheia, com 60 fps e 15 Mbps. `linux/deck-power.py` mede bateria, consumo, temperatura e quadros durante uma sessão no Steam Deck.

## Atualizar e voltar

```sh
./Stream-x86_64.AppImage --update stable PASTA_DO_PACOTE CHAVE.pub
./Stream-x86_64.AppImage --restore ID_DA_COPIA
```

A atualização confere a assinatura Ed25519, a arquitetura, o canal e o resumo do arquivo, e abre a versão nova antes de trocar. As três últimas cópias ficam em `~/.local/share/stream/appimage/rollback`. O segundo comando traz uma delas de volta e, sem o ID, mostra quais existem.

## Ajustes para diagnóstico

| Variável | Valores |
|---|---|
| `STREAM_LINUX_CAPTURE` | `auto`, `x11`, `portal`, `kms`, `test` |
| `STREAM_LINUX_KMS_CARD` | Número da placa. Sem ele, a primeira que mostra imagem |
| `STREAM_LINUX_INPUT` | `uinput`, `portal`, `xtest`, `none` |
| `STREAM_LINUX_DECODER` | `vaapi`, `cuda` (NVDEC), `v4l2m2m`, `software` |
| `STREAM_ENCODER` | Por exemplo `h264_nvenc`, `hevc_vaapi`, `libx264` |

## Limites

- 4:4:4 e 10 bits são recusados na captura do Linux. A sessão segue em 4:2:0 de 8 bits.
- Toque e caneta enviados por um cliente não são repetidos no Linux.
- Não há tela virtual nem tela de privacidade.
- Trocar a taxa em NVENC, VA-API ou V4L2 custa um quadro-chave e ocorre no máximo uma vez a cada dois segundos.

## O que foi testado

Laboratório em um PC com Windows 11: Ubuntu no WSL2, com a RTX 4070 SUPER, e uma máquina virtual Debian 13 com placa gráfica virtual, sessão real no sway, PipeWire e `/dev/uinput`.

| Ensaio | Comando | Resultado |
|---|---|---|
| Captura X11, portal, erros e memória | `python3 linux/test-capture.py` | Aprovado, com NVENC H.264, HEVC e AV1 |
| Captura por KMS em placa real do sistema | `python3 linux/test-kms.py ARQUIVO` | Imagem igual à do desktop, ponteiro separado ou desenhado |
| KMS com vários monitores no mesmo buffer | `python3 linux/test-kms-part.py ARQUIVO`, sem desktop aberto | Só a parte do monitor é enviada |
| Player em X11, perdas, troca de decodificador | `python3 linux/test-player.py` | Aprovado, 60 s sem crescimento de memória |
| Portal do sistema com aprovação simulada | `python3 linux/test-portal.py ARQUIVO` | Controle, recusa, fechamento, revogação e tela salva |
| Perfil Jogo com duas janelas | `python3 linux/test-game-focus.py ARQUIVO` | Teclas só na janela do jogo, com foco |
| Atualização assinada e retorno | `bash linux/test-update.sh ARQUIVO` | Pacote alterado, chave, canal e CPU errados recusados |
| Distribuições limpas | `bash linux/test-clean-distros.sh ARQUIVO` | Debian 13, Ubuntu 24.04 e 26.04, Fedora, openSUSE Tumbleweed e Arch: instala, abre a janela, transmite e desinstala |

O portal foi exercitado com o serviço `xdg-desktop-portal` verdadeiro. A resposta que caberia à pessoa no GNOME ou no KDE foi dada por um programa de teste.

## Compilar

O pacote sai de um contêiner com as versões fixadas:

```sh
podman build -t stream-linux-build -f linux/Containerfile linux
podman run --rm -v "$PWD:/src" -w /src stream-linux-build bash linux/package.sh
```

O resultado fica em `dist/local`, com o resumo SHA-256. O pacote sai para a mesma arquitetura do computador que o gera: um ARM64 produz `Stream-aarch64.AppImage`. A CI gera os dois.

O pacote leva em `usr/share/stream/licenses` a licença de cada parte, a lista de componentes com versões (`components.json`) e o endereço do código-fonte de cada uma (`SOURCES.txt`). A montagem para se faltar algum aviso.

## Laboratório ARM64 no Mac Apple Silicon

Use Xcode, Rust com rustup, Zig, LLVM 22, Python 3, CMake, make, pkg-config e o Stream local no diretório de aplicativos do usuário. O script `bash linux/test-on-mac.sh` baixa pacotes Debian e o código do FFmpeg para `target/linux-deb`, confere os resumos SHA-256 e prepara o kernel e o sistema de arquivos em memória. O laboratório usa uma compilação de FFmpeg com x264 e Opus exclusivamente nos testes. O arquivo da CLI não inclui esse FFmpeg, o kernel ou bibliotecas do Debian.

O teste inicia uma máquina temporária com dois processadores virtuais, 1,5 GiB de memória e sem disco, interface de rede ou pastas compartilhadas. O sistema executa os testes Rust, verifica rotas IPv4 e IPv6 locais e verifica a recusa de captura quando o portal está ausente. Uma segunda inicialização valida os dois transportes de vídeo. Nas duas execuções seguintes, o transmissor Linux conversa com o receptor macOS e depois os papéis se invertem.

Uma porta virtio privada transporta os datagramas entre dois endereços de loopback. As duas instâncias usam os binários reais com H.264, áudio Opus e decodificação sem janela. O teste exige saída normal das duas pontas e contadores positivos de entrega sem perda final. Esse arranjo não mede latência de uma LAN física, taxa de atualização de um monitor ou perda de pacotes na internet. Os relatórios ficam em `runs/mac/linux-guest.log`, `linux-media.log`, `linux-linux-host.log` e `linux-mac-host.log`.

## Player Vulkan anterior e AppImage de terminal

O [player opcional](../linux/VULKAN.md) usa SDL3 e Vulkan. A VM Debian ARM64 reproduziu uma sessão QUIC no X11 com Xvfb e Lavapipe. A leitura de pixels confirmou que a imagem renderizada variava. O teste também verificou a saída para ffplay antes de consumir a entrada quando o renderizador falhou. O caminho usa cópia pela CPU e saída de áudio simulada. Wayland, DMA-BUF, sincronismo prolongado, áudio real e GPU física ainda exigem ensaio.

Após preparar o laboratório com `bash linux/test-on-mac.sh`, execute `python3 linux/test-vulkan.py` e `python3 linux/test-appimage-cli.py --download`. O segundo comando guarda ferramentas com SHA-256 conferido em `runs/linux/appimage-cache`. Nas repetições locais, omita `--download`. A distribuição local incorpora `Stream-CLI-aarch64.AppImage` quando a imagem testada corresponde ao binário Linux atual. A VM extrai e executa a CLI sem FUSE. Esse pacote requer FFmpeg, ALSA e glibc e não inclui o launcher GPUI nem o player opcional. Faltam instalação em distribuição limpa e validação no Steam Deck.
