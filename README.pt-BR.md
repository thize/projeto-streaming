<p align="center"><img src="desktop/assets/stream-96.png" width="84" alt="Logo do Stream" /></p>

<h1 align="center">Stream</h1>

<p align="center">
  Streaming de jogos e desktop remoto de baixa latência, auto-hospedado e construído do zero em Rust, C++ (DXGI/D3D11/NVENC), Swift/Metal, Kotlin e TypeScript/WebRTC — sem contas em nuvem, sem telemetria, feito para LAN e Tailscale/VPN.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-blue.svg" alt="Licença: GPL-3.0" /></a>
  <img src="https://img.shields.io/badge/Rust-1.98.1%20(2024)-orange.svg" alt="Rust: 1.98.1 (2024)" />
  <img src="https://img.shields.io/badge/Platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20iOS%20%7C%20iPadOS%20%7C%20Android%20%7C%20Web-4c1.svg" alt="Plataformas" />
  <img src="https://img.shields.io/badge/Version-0.2.1-lightgrey.svg" alt="Versão: 0.2.1" />
</p>

<p align="center">
  <a href="README.md">English</a> · <strong>Português (Brasil)</strong>
</p>

<p align="center">
  <a href="#recursos">Recursos</a> ·
  <a href="#benchmarks-ao-vivo">Benchmarks</a> ·
  <a href="#plataformas-suportadas">Plataformas</a> ·
  <a href="#arquitetura">Arquitetura</a> ·
  <a href="#início-rápido">Início rápido</a> ·
  <a href="#atalhos-de-teclado">Atalhos</a> ·
  <a href="#roadmap-e-status">Roadmap</a> ·
  <a href="#licença">Licença</a>
</p>

> **Nota:** *Stream* é o nome provisório atual e pode ser alterado antes do primeiro lançamento público marcado (*tag*). O transporte e o protocolo de pareamento foram projetados do zero neste monorepo — não é um fork do Moonlight, Sunshine, Artemis ou Apollo.

---

## Recursos

### Host sempre ativo e pareamento inspirado no Artemis/Apollo

- **App desktop compacto em 2 abas (`Cliente` | `Host`)** no Windows (GPUI) e no macOS (AppKit/SwiftUI nativo).
- **Escuta dual-stack automática:** O host já inicia escutando em UDP `4343` (sessão) e `4344` (descoberta/info) em `0.0.0.0` e `[::]` (`IPV6_V6ONLY`), funcionando em qualquer interface LAN ou Tailscale sem precisar escolher um IP manualmente.
- **Pareamento flexível e controle de acesso:** Pareamento por PIN de 4 dígitos (`PIN1`/SPAKE2), senha permanente do host (`PWP1`/SPAKE2), modo convidado somente visualização, convites temporários de uso único (2 min), permissões granulares por cliente, revogação imediata (`REV0`) e re-pareamento automático.
- **Dispositivos salvos e Wake-on-LAN:** Lista persistente de dispositivos com detecção automática de status online na LAN e no Tailscale e suporte a Wake-on-LAN.

### Pipeline de vídeo de baixíssima latência

- **Negociação `CP2` controlada pelo cliente:** Resolução, taxa de quadros (`10–500 fps`), bitrate (`Auto` ou `0,5–500 Mbps`), codec (`Auto`, `H.264`, `HEVC`, `AV1`), `10 bits` (HEVC Main10), `YUV 4:4:4`, ajuste à tela do host, modo Jogo vs. Normal/Desktop e modo do mouse.
- **Host Windows (`windows/capture.cpp`, `windows/nvenc_native.h`):** DXGI Desktop Duplication zero-copy → shaders HLSL NV12 de 2 passes / AYUV 4:4:4 nativo → **NVENC SDK 12.2** com conclusão assíncrona, CBR low-delay com VBV de 1 quadro, split-frame forçado automaticamente, DPB `refs=5` para *Reference Frame Invalidation* (**RFI**) + *Periodic Intra-Refresh* no modo Jogo e **HEVC RExt YUV 4:4:4** real para texto nítido no desktop.
- **Host e Cliente macOS (`macos/Capture.swift`, `macos/MetalPlayer.mm`):** Host com ScreenCaptureKit + VideoToolbox; cliente nativo **Metal + VideoToolbox** com `AvccBufferPool`, pipelines pré-aquecidos, renderização YUV 4:4:4 real, caminho EDR/HDR10, HUD de perda de quadros em janela móvel (~5 s) e assinatura local persistente (`macos/ensure-signing-identity.sh`) para preservar permissões TCC entre recompilações.

### Transporte próprio (`RFD1` sobre QUIC + RS-FEC SIMD)

- **Datagramas QUIC alinhados a quadro** (`engine/src/fec.rs`, `desktop/src/net.rs`) com **QUIC BBR** (janela inicial de `512 KiB`, `AckFrequency` de `5 ms` e MTU adaptativo até `1360 B`).
- **Reed-Solomon FEC de Cauchy com SIMD** sobre GF(256) acelerado com **AVX2 / SSSE3 / ARM NEON** e **interleaving round-robin multi-bloco** para absorver rajadas de perda UDP sem disparar keyframes.
- **FEC base dinâmico e micro-pacing:** Ajusta automaticamente a paridade base (`6%` LAN 4:2:0 → `8%` LAN 4:4:4 → `10%` WAN/Tailscale 4:2:0 → `12%` WAN/Tailscale 4:4:4) e aplica micro-espaçamento temporal em quadros grandes/IDRs (`1 ms` a cada 16 pacotes em quadros ≥ 32 shards).
- **Volta rápida da qualidade (`desktop/src/flow.rs`):** Depois de um soluço rápido da rede, a imagem recupera a qualidade em um a três segundos. Se a rede ficou mesmo mais lenta, o host percebe e volta a subir com cuidado.
- **Cursor de hardware sincronizado (`CUR1`):** Movimento de cursor remoto com latência quase zero e renderização de cursor único. No Mac, o ponteiro do Windows tem o tamanho do ponteiro do próprio Mac, em janela ou em tela cheia.

### Monitores virtuais nativos e privacidade

- **Windows (`desktop/src/vdisplay.rs`, `desktop/src/display.rs`):** Criação dinâmica de monitor virtual por cliente via **SudoVDA** (principal) ou **ParsecVDD** (fallback), despertar de energia em modo headless, quadro inicial estático do DXGI via GDI, reserva de modo de exibição com rollback automático em caso de falha (`display-worker`) e cortina visual de privacidade opcional (`Ctrl+Alt+Shift+F10`).
- **macOS (`macos/VirtualDisplay.m`):** Suporte nativo embutido via **`CGVirtualDisplay`**.
- **Ajuste adaptativo:** Resolução nativa do cliente (incluindo área segura do notch), resoluções personalizadas (`640–7680` com proporção ao vivo) e escala de resolução de `50–200%`.

### Entrada, áudio, periféricos e produtividade

- **Controle completo do desktop no Windows e macOS:** Mouse absoluto e relativo, mapeamento completo de teclado PC Set 1 (incluindo modo `Desktop inteiro` no macOS via `CGEvent` ou escopo por aplicativo), rolagem vertical/horizontal suave e liberação automática das teclas ao perder foco ou após `120 ms` sem atualização.
- **O PC Windows com o jeito do Mac:** O ponteiro mantém a velocidade e a aceleração do Mac e passa sozinho para movimento relativo enquanto um jogo o prende. A rolagem anda a mesma distância dos dedos, a pinça dá zoom e deslizar com três dedos volta ou avança. Com **Command funciona como Control** ligado, `⌘`/`⌥` com as setas, `⌥⌫` e `⌘Tab` agem como no Mac. O Caps Lock segue o do Mac. A janela abre onde você a deixou, sem faixas pretas.
- **Mouse 1:1 em jogos (host Windows):** Enquanto um jogo prende o ponteiro, a velocidade e a "precisão do ponteiro" do Windows ficam de lado. Os seus ajustes voltam depois, mesmo se o programa cair. O cliente Windows tem o mesmo mouse automático do Mac.
- **Controles, toque e caneta:** Até **4 controles Xbox 360 virtuais** via ViGEmBus com vibração, multitoque, pressão/inclinação de caneta e mapeamento opcional de giroscópio / touchpad DualShock.
- **Áudio e microfone bidirecional:** **Opus** 48 kHz estéreo e **5.1 Surround** com ocultação de perdas; envio do microfone do cliente com atalho de mudo (`Ctrl+Alt+Shift+F8`), AEC/noise gate/ganho opcionais e roteamento via VB-Audio Virtual Cable no Windows. Se o microfone for desconectado, o cliente avisa, espera por ele mesmo e retoma quando ele volta.
- **Clipboard rico bidirecional (`EXT1` kind `32`, `desktop/src/clipboard.rs`):** **Texto de até 3,9 MB**, **imagens PNG** (`NSPasteboard` ↔ Win32 `"PNG"`/`CF_DIBV5`), texto e imagem juntos (Excel, Word) e **arquivos únicos até 3,9 MB** (bloqueio de *path traversal*, salvamento sem sobrescrita em `Downloads/Stream Clipboard/` e envio direto para a área de transferência do SO pronto para `Ctrl+V`/`Cmd+V`).
- **Webcam virtual:** Prévia privada no launcher (`160×90`) ou transmissão ao vivo para a **OBS Virtual Camera** (`640×360` JPEG → DirectShow `OBSVirtualCamVideo`).
- **Salas multiusuário, biblioteca autorizada e cliente web sem instalação:** Sala compartilhada com controle exclusivo transferível, salas isoladas com múltiplas fontes, catálogo autorizado de apps (`EXT1 LIBRARY`) e servidor **WebRTC** embutido (`stream web`) com Gamepad API + vibração, câmera/microfone opt-in, transferência de arquivos verificada por SHA-256 (até 4 MiB), medidor de cota/custo TURN e pausa automática ao ocultar a aba.

---

## Benchmarks ao vivo

Medições reais entre duas máquinas físicas via **Tailscale WireGuard direto** (`~56–59 ms` RTT):

- **Host:** Windows x64 — AMD Ryzen 7 5700X3D, NVIDIA GeForce RTX 4070 SUPER (Driver 621.47), monitor virtual SudoVDA (`2880×1800@60`)
- **Cliente:** macOS (Apple Silicon M5, 24 GB RAM)
- **Carga:** `windows/scene.cpp` (D3D11 `1920×1080` 60 Hz com barras coloridas animadas e quadrado em movimento)

| Cenário (Mac ↔ Windows ao vivo via Tailscale) | **Stream** | **Artemis + Apollo** | **TailRemote v2.2** |
| :--- | :--- | :--- | :--- |
| **2880×1800 @ 60 HEVC 4:2:0** (Cliente decode+queue+render) | **3,78 ms** (`1,87` dec / `0,10` fila / `1,81` rnd) · `60,22 fps` · `0` perdas | `3,88 ms` quente (`4,21 ms` frio) · `59,96 fps` | `20,0 fps` (GDI + BT.709 CPU) |
| **2880×1800 @ 60 HEVC 4:2:0** (Encode no host) | **2,66 ms p50** (`2,71 ms` média otimizado / `3,37 ms` padrão, máx `6,0–6,3 ms`) | `2,1 ms` média quente (`4,8 ms` frio, máx `20,8 ms`) | `6,53–9,18 ms` média |
| **2880×1800 @ 60 HEVC 4:4:4** (Texto nítido / desktop) | **HEVC RExt 4:4:4 real** · **5,15 ms** cliente (`4,31 ms` p50 host) · `62,88 fps` · `0` perdas | Fallback para `4:2:0` no macOS | Não suportado (só `4:2:0`) |
| **1920×1080 @ 120 perfil (cena 60 Hz) HEVC 4:2:0** | **1,67 ms** cliente (`1,16` dec / `0,46` rnd) · `1,27 ms` p50 host · `0` perdas (`4` rec. RS-FEC) | `3,20 ms` cliente (`2,07` dec / `1,12` rnd) · `1,8 ms` média host | — |
| **Tamanho do app macOS** (`arm64`) | **8,0 MB** (Host + Cliente Metal nativo) | `159,2 MB` (só Cliente; exige Sunshine/Apollo) | `1,5 MB` (Host na barra; cliente no navegador) |

Uma verificação adicional ao vivo em `184eaf3` (`2880×1800@60 HEVC 4:4:4` via Tailscale com RS-FEC intercalado e piso dinâmico de `12%`) confirmou `cursor_sync=1`, `yuv444=1`, `0` quadros perdidos, `0` atrasados, `0` NACKs e `0` erros de GPU.

Explore o relatório interativo em [benchmark.html](benchmark.html) e os dados brutos em [evidencias/benchmark/results.json](evidencias/benchmark/results.json) e [evidencias/benchmark/live_after.json](evidencias/benchmark/live_after.json).

> *Alcance das medições:* Os números acima registram telemetria real de encode no host e decode/queue/render no cliente entre máquinas físicas via Tailscale. Medições ópticas de botão até pixel (fotodiodo / câmera de alta velocidade) e certificações contínuas de 24 h / 72 h ainda estão pendentes.

---

## Plataformas suportadas

| Plataforma | Papel | Stack | Status atual |
| :--- | :--- | :--- | :--- |
| **Windows x64** | Host e Cliente | Rust + launcher GPUI, C++ DXGI/D3D11/NVENC 12.2, SudoVDA/ParsecVDD, ViGEmBus, OBS Virtual Camera | **Ativo e testado ao vivo** (NVIDIA NVENC verificado; AMD AMF e Intel QSV aguardam hardware real) |
| **macOS 13+ (Apple Silicon)** | Host e Cliente | Swift/AppKit (`Stream.app`), Metal + VideoToolbox, ScreenCaptureKit, `CGVirtualDisplay`, `CGEvent` | **Ativo e testado ao vivo** (Mac ↔ Windows E2E verificado; notarização Apple Developer ID pendente) |
| **Linux (x64, ARM64)** | Host e Cliente | Rust + launcher GPUI, captura e player nativos em C (X11, portal do Wayland + PipeWire, KMS/DRM), SDL3, VA-API/NVENC/NVDEC/V4L2, `uinput`, AppImage | **Validado em laboratório** (WSL2 com RTX 4070 SUPER, VM Debian 13, seis distribuições limpas, Windows ↔ Linux; pacote ARM64 aberto só sob emulação; placas AMD/Intel, telas físicas e Steam Deck pendentes) |
| **iOS e iPadOS** | Cliente | Swift/SwiftUI nativo + Metal + FFI Rust (`libstream_mobile.a`) | **Validado em simulador** (XCUITest, H.264/HEVC, Opus, controle, toque/touchpad; assinatura e testes térmicos em aparelho físico pendentes) |
| **Android (ARM64, ARMv7, x64)** | Cliente | Kotlin/Compose nativo + MediaCodec + Oboe + FFI JNI Rust | **Validado em emulador** (164 testes JUnit, 0 avisos de lint Kotlin, H.264/HEVC/Opus/controle/câmera virtual; testes de campo em aparelho real pendentes) |
| **Navegador Web** | Cliente (+ host via navegador) | TypeScript + WebRTC + Gamepad API + transferência SHA-256 | **Validado localmente** (Chrome, Edge, Firefox e WebKit direto + TURN local; WAN externa e Safari físico pendentes) |
| **Android TV, Google TV e Fire TV** | Cliente | O mesmo APK do Android, com interface própria para controle remoto | **Validado em emulador** (Android TV 16 e Android 9, sessão de 10 minutos com host Linux; TV física pendente) |
| **Apple TV (tvOS 17+)** | Cliente | SwiftUI + o código de vídeo, som e controle do iOS | **Código pronto, ainda não compilado** com o SDK da Apple |
| **Samsung Tizen e LG webOS** | Cliente | Página WebRTC e cascos instaláveis (`.wgt` / `.ipk`) | **Validado em navegador** (Chrome e Edge atuais e motores Chromium 69–94; TV física pendente) |

---

## Arquitetura

```mermaid
flowchart LR
  subgraph Host["Host (Windows / macOS / Linux)"]
    CAP["Captura (DXGI / ScreenCaptureKit / PipeWire)"]
    ENC["Encode por hardware (NVENC 12.2 / VideoToolbox / FFmpeg)"]
    INJ["Entrada, monitor virtual e periféricos"]
  end

  subgraph Net["Transporte (LAN / Tailscale / VPN)"]
    QUIC["RFD1 sobre QUIC BBR + RS-FEC SIMD + CUR1 + Opus + EXT1"]
  end

  subgraph Client["Cliente (macOS / Windows / Mobile / Web)"]
    DEC["Decode e render nativos (Metal / D3D11VA / MediaCodec / Vulkan / WebRTC)"]
  end

  CAP --> ENC --> QUIC --> DEC
  DEC -->|"Entrada, microfone, controle, clipboard rico, RFI/IDR"| QUIC --> INJ
```

### Estrutura do monorepo

| Pasta | Função |
| :--- | :--- |
| `engine/` | Núcleo Rust compartilhado: enquadramento de protocolo, RS-FEC de Cauchy `RFD1` (AVX2/SSSE3/NEON), estado de sessão, diário e ABI C |
| `access/` | Protocolo de pareamento (`PIN1`/`PWP1` SPAKE2), negociação `CP2` (`StreamProfile`) e contratos de LAN/política |
| `desktop/` | CLI `stream` e launcher desktop `launcher` em GPUI (rede, áudio/Opus, clipboard rico, salas, display virtual e servidor WebRTC) |
| `windows/` | Captura C++ DXGI nativa, shaders HLSL NV12 / AYUV 4:4:4, backend NVENC 12.2, player D3D11VA e scripts de instalação (`windows/setup/`) |
| `macos/` | `Stream.app` em Swift/Objective-C++, player Metal/VideoToolbox, host ScreenCaptureKit, `CGVirtualDisplay`, entrada global `CGEvent` e scripts de assinatura |
| `linux/` | Auxiliares XDG Desktop Portal / PipeWire, player SDL3/Vulkan opcional, empacotamento AppImage e laboratório em VM |
| `mobile/` | FFI Rust compartilhada (`libstream_mobile`), clientes nativos iOS/iPadOS (SwiftUI/Metal) e Android (Kotlin/Compose/MediaCodec/Oboe) |
| `web/` | Cliente web WebRTC em TypeScript, Gamepad API, transferência de texto/arquivos e suítes Playwright |
| `ferramentas/` | Validação multiplataforma, gerador do roadmap (`gerar.mjs`), empacotamento, analisadores DXGI/captura e script de benchmark (`benchmark.py`) |
| `docs/` | Especificações de arquitetura, guias por plataforma e relatórios de validação |
| `evidencias/` | JSONs reproduzíveis de benchmark, capturas de tela e logs de validação |
| `design/` | Protótipos de fluxo UX e comparadores visuais |

---

## Início rápido

### Pré-requisitos

- **Comum:** Rust `1.98.1` (fixado em [rust-toolchain.toml](rust-toolchain.toml)), Node.js `22+`, Python `3`.
- **Windows x64:** Visual Studio Build Tools / MSVC x64 (`vcvars64.bat`), SDK compartilhado do FFmpeg `9.1` (`STREAM_SDK`, padrão `target\ffmpeg-sdk\ffmpeg-9.1-full_build-shared` — veja [windows/build.cmd](windows/build.cmd)) e FFmpeg no `PATH`. Drivers opcionais (SudoVDA/ParsecVDD/MttVDD, VB-Audio Virtual Cable, OBS Studio, ViGEmBus) podem ser preparados com [windows/setup/Preparar.cmd](windows/setup/Preparar.cmd) (veja [windows/setup/CONTINUAR.md](windows/setup/CONTINUAR.md)).
- **macOS (Apple Silicon):** Xcode Command Line Tools e Homebrew (`brew install ffmpeg pkgconf cmake opus`).

### Compilar e executar no Windows x64

```powershell
npm ci --prefix web --ignore-scripts
npm run build --prefix web
cargo build --locked --release --features ui
.\windows\build.cmd

# Autoteste local em loopback (sem captura de tela):
.\target\release\stream.exe check

# Abrir a interface desktop Host + Cliente:
.\target\release\launcher.exe
```

### Compilar e executar no macOS (Apple Silicon)

```sh
brew install ffmpeg pkgconf cmake opus
npm ci --prefix web --ignore-scripts
npm run build --prefix web
cargo build --locked --release --features ui

# Compilar target/Stream.app:
sh macos/build.sh

# Ou compilar, assinar com identidade local persistente (preserva permissões TCC)
# e instalar em /Applications/Stream.app:
sh macos/install-mac-local.sh
```

### Cliente web sob demanda

```sh
stream web 127.0.0.1:8080
```

Abra o link privado do proprietário impresso no terminal para compartilhar uma fonte pelo navegador ou emitir um convite/QR de uso único para convidado (válido por 2 minutos).

### Primeira conexão (LAN ou Tailscale)

1. Abra `launcher.exe` no Windows ou `Stream.app` no macOS — o host passa a escutar imediatamente em UDP `4343/4344` (dual-stack).
2. No cliente, escolha a máquina descoberta na aba **Cliente** (ou digite o IP da LAN ou Tailscale).
3. Pareie uma vez usando o PIN de 4 dígitos (confirmado no host) ou a senha permanente do host.
4. Escolha um perfil rápido (**Automático**, **Trabalho / Desktop**, **Jogos** ou um seu), ajuste resolução, FPS, codec, `YUV 4:4:4`, monitor virtual e periféricos opcionais, e clique em **Conectar**.

### Rodando testes e verificações

```sh
cargo fmt --check
cargo clippy --locked --all-features --all-targets -- -D warnings
cargo test --locked --all-features
```

As suítes locais verificadas somam **180** testes Rust no Windows / **163** no Linux / **151** no macOS, **164** testes JUnit no Android, além de scripts Swift/Metal/Playwright/Python (`.\ferramentas\validar.ps1` no Windows, `sh macos/validate.sh` no macOS, os scripts `linux/test-*` no Linux e `python3 ferramentas/benchmark.py` para benchmarks).

---

### Permissões no macOS

O assistente só aparece quando falta algum dos dois acessos do Host e fecha
ao confirmar ambos. **Agora não** permite usar o cliente. Para revisar as permissões,
abra **Stream → Permissões deste Mac…**. Para transmitir, permita Gravação de Tela.
Arraste a linha do Stream para a lista nos Ajustes se ele ainda não aparecer.
Se o macOS pedir, reabra o aplicativo. Use **Retomar Host** para voltar a receber conexões.
Acessibilidade habilita o controle remoto. Sem ela, o Host permite apenas visualização.
Para conectar a outro computador, você pode fechar o assistente.

O Stream solicita câmera e microfone ao ativar cada recurso. Se o acesso for negado,
abra os Ajustes pelo aviso e ative o recurso novamente. Para revisar a descoberta
na rede, use **⌘K → Rede Local**.

Na sessão do Mac, **Ctrl+Alt+Shift+O** mostra as permissões locais no início da
conexão e os recursos negociados com o Host. Uma recusa do microfone mantém o
vídeo conectado. A conexão por senha não solicita envio de voz. O painel distingue
recusa, recurso não solicitado e ausência de confirmação.

## Atalhos de teclado

| Ação | Atalho |
| :--- | :--- |
| Alternar tela cheia sem bordas | `Ctrl+Alt+Shift+X` (ou `Ctrl+Alt+Shift+F`) |
| Alternar entre o mouse automático e um modo fixo, absoluto ou relativo | `Ctrl+Alt+Shift+M` |
| Alternar overlay de estatísticas ao vivo (HUD) | `Ctrl+Alt+Shift+O` |
| Encerrar o player | `Ctrl+Alt+Shift+Q` |
| Minimizar o player | `Ctrl+Alt+Shift+D` |
| Silenciar / reativar microfone do cliente | `Ctrl+Alt+Shift+F8` (ou `F8`) |
| Alternar passagem de atalhos do sistema ao host (estilo Artemis: `Nunca` / `Tela cheia` / `Sempre`) | `Ctrl+Alt+Shift+K` |
| Pausar / retomar captura de entrada e atalhos (Windows e macOS) | `Ctrl+Alt+Shift+Z` |
| Enviar atalhos do sistema ao Windows | `Ctrl+Alt+Shift+1..6` (Windows) / menu **Enviar ao Windows** (macOS) |
| Fechar cortina de privacidade e encerrar sessão (Windows) | `Ctrl+Alt+Shift+F10` |

---

## Segurança e privacidade

- **Local-first por padrão:** Sem contas centrais, sem relay em nuvem obrigatório para LAN ou Tailscale e sem telemetria.
- **Criptografia autenticada e pinning:** Pareamento SPAKE2 (`PIN1`/`PWP1`), TLS 1.3 sobre QUIC (`rustls`), fixação da impressão digital do certificado na reconexão e cofres nativos de credenciais (Windows DPAPI, macOS Keychain, Linux Secret Service, iOS Keychain e Android Keystore).
- **Menor privilégio e liberação segura:** Permissões por cliente, revogação imediata (`REV0`), liberação automática de teclas/botões ao perder foco ou após timeout de `120 ms`, diagnósticos sem dados sensíveis e atualizações locais assinadas com Ed25519 e rollback atômico.
- **Aviso de pré-lançamento:** Os binários de desenvolvimento são assinados localmente (ainda sem Authenticode comercial nem notarização Apple Developer ID). Use em LAN confiável ou túneis privados criptografados (como Tailscale/WireGuard), sem expor UDP `4343/4344` diretamente à internet pública.

---

## Roadmap e status

Acompanhe cada marco de forma interativa em [roadmap.html](roadmap.html) ou em [docs/07-roadmap.md](docs/07-roadmap.md) e [docs/08-backlog.md](docs/08-backlog.md).

A partir de [planejamento.json](planejamento.json) (fora o escopo de TV, 70 tarefas centrais):

- **Implementadas:** `92,9%` (`65 / 70` tarefas)
- **Validadas localmente (suítes automatizadas):** `100%` (`70 / 70` tarefas)
- **Homologadas formalmente em hardware físico:** `17 / 70` tarefas

Principais marcos restantes rumo à `1.0`:

- Homologação de host AMD AMF e Intel QSV em GPUs reais
- Medições ópticas de latência botão até pixel (fotodiodo / câmera de alta velocidade)
- Certificação contínua de estabilidade por 24 h / 72 h
- Validação física em iOS, iPadOS, Android, TVs, Linux bare-metal e Steam Deck
- Assinatura comercial Windows Authenticode e notarização Apple Developer ID

---

## Documentação

| Tema | Documentos |
| :--- | :--- |
| **Produto e arquitetura** | [01 · Produto](docs/01-produto.md) · [02 · Arquitetura](docs/02-arquitetura.md) · [03 · Sessão e rede](docs/03-sessao-rede.md) · [04 · Mídia](docs/04-midia.md) |
| **Guias por plataforma** | [23 · Windows](docs/23-windows.md) · [Instalação Windows](windows/setup/CONTINUAR.md) · [24 · macOS](docs/24-macos.md) · [29 · Linux](docs/29-linux.md) · [27 · Mobile](docs/27-mobile.md) · [25 · Web](docs/25-web.md) |
| **TVs e placas** | [33 · Android TV, Google TV e Fire TV](docs/33-android-tv.md) · [34 · Apple TV](docs/34-apple-tv.md) · [32 · Samsung e LG](docs/32-tv-web.md) · [35 · Fire OS e Raspberry Pi](docs/35-fireos-raspberry.md) |
| **Validação e benchmarks** | [Benchmark interativo](benchmark.html) · [28 · Validação macOS/Mobile](docs/28-validacao-local.md) · [31 · Validação Windows](docs/31-validacao-windows.md) · [06 · Estratégia de validação](docs/06-validacao.md) |
| **Roadmap e operação** | [Roadmap interativo](roadmap.html) · [07 · Roadmap](docs/07-roadmap.md) · [08 · Backlog](docs/08-backlog.md) · [09 · Operação](docs/09-operacao.md) |

---

## Licença

Este projeto é licenciado sob a **GNU General Public License v3.0 (GPL-3.0)** — consulte [LICENSE](LICENSE) para os termos completos (mesma licença adotada por Artemis, Moonlight e Apollo).

### Avisos de terceiros

Binários/DLLs externos do FFmpeg e drivers opcionais de terceiros no Windows (**SudoVDA**, **ParsecVDD**, **MttVDD**, **VB-Audio Virtual Cable**, **OBS Studio** e **ViGEmBus**) **não são distribuídos** neste repositório e permanecem sujeitos às respectivas licenças originais.
