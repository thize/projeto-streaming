<p align="center"><img src="desktop/assets/stream-96.png" width="84" alt="Stream logo" /></p>

<h1 align="center">Stream</h1>

<p align="center">
  Low-latency, self-hosted game streaming and remote desktop built from scratch in Rust, C++ (DXGI/D3D11/NVENC), Swift/Metal, Kotlin, and TypeScript/WebRTC — no cloud accounts, no telemetry, built for LAN and Tailscale/VPN.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-blue.svg" alt="License: GPL-3.0" /></a>
  <img src="https://img.shields.io/badge/Rust-1.98.1%20(2024)-orange.svg" alt="Rust: 1.98.1 (2024)" />
  <img src="https://img.shields.io/badge/Platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20iOS%20%7C%20iPadOS%20%7C%20Android%20%7C%20Web-4c1.svg" alt="Platforms" />
  <img src="https://img.shields.io/badge/Version-0.2.1-lightgrey.svg" alt="Version: 0.2.1" />
</p>

<p align="center">
  <strong>English</strong> · <a href="README.pt-BR.md">Português (Brasil)</a>
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#live-benchmarks">Benchmarks</a> ·
  <a href="#platform-support">Platforms</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#roadmap--status">Roadmap</a> ·
  <a href="#license">License</a>
</p>

> **Note:** *Stream* is the current working name and may be renamed before the first tagged public release. The transport and pairing protocol are designed from scratch in this monorepo — it is not a fork of Moonlight, Sunshine, Artemis, or Apollo.

---

## Features

### Always-On Host & Artemis/Apollo-Inspired Pairing

- **Compact 2-tab desktop app (`Client` | `Host`)** on Windows (GPUI) and macOS (native AppKit/SwiftUI).
- **Zero-config dual-stack listening:** Host starts listening automatically on UDP `4343` (session) and `4344` (discovery/info) across `0.0.0.0` and `[::]` (`IPV6_V6ONLY`), reachable over any LAN or Tailscale interface without manually picking an IP.
- **Flexible pairing & access control:** 4-digit PIN pairing (`PIN1`/SPAKE2), permanent host password (`PWP1`/SPAKE2), view-only guest mode, one-time expiring invites (2 min), granular per-client permissions, instant revocation (`REV0`), and automatic re-pairing.
- **Saved devices & Wake-on-LAN:** Persistent device list with automatic LAN + Tailscale online status detection and Wake-on-LAN support.

### Ultra-Low-Latency Video Pipeline

- **Client-driven `CP2` negotiation:** Clients negotiate resolution, framerate (`10–500 fps`), bitrate (`Auto` or `0.5–500 Mbps`), codec (`Auto`, `H.264`, `HEVC`, `AV1`), `10-bit` (HEVC Main10), `YUV 4:4:4`, host display match, Game vs. Normal/Desktop mode, and mouse mode.
- **Windows Host (`windows/capture.cpp`, `windows/nvenc_native.h`):** Direct zero-copy DXGI Desktop Duplication → 2-pass HLSL NV12 / native AYUV 4:4:4 pixel shaders → **NVENC SDK 12.2** with async encode completion events, single-frame VBV CBR low-delay rate control, split-frame auto-forced, `refs=5` DPB for Reference Frame Invalidation (**RFI**) + Periodic Intra-Refresh in Game mode, and real **HEVC RExt YUV 4:4:4** for razor-sharp desktop text.
- **macOS Host & Client (`macos/Capture.swift`, `macos/MetalPlayer.mm`):** ScreenCaptureKit + VideoToolbox host; native **Metal + VideoToolbox** client with `AvccBufferPool`, pre-warmed pipelines, real YUV 4:4:4 rendering, EDR/HDR10 path, rolling ~5 s frame-loss HUD, and persistent local code signing (`macos/ensure-signing-identity.sh`) so macOS TCC permissions survive rebuilds.

### Custom Transport (`RFD1` over QUIC + SIMD RS-FEC)

- **Frame-aligned QUIC datagrams** (`engine/src/fec.rs`, `desktop/src/net.rs`) powered by **QUIC BBR** (`512 KiB` initial window, `5 ms` AckFrequency, adaptive MTU up to `1360 B`).
- **SIMD Cauchy Reed-Solomon FEC** over GF(256) accelerated with **AVX2 / SSSE3 / ARM NEON** and **multi-block round-robin interleaving** to absorb UDP burst drops without triggering keyframes.
- **Dynamic base FEC & micro-pacing:** Automatically scales base parity (`6%` LAN 4:2:0 → `8%` LAN 4:4:4 → `10%` WAN/Tailscale 4:2:0 → `12%` WAN/Tailscale 4:4:4) and applies gentle temporal spacing on large frames/IDRs (`1 ms` every 16 packets for frames ≥ 32 shards).
- **Quick recovery (`desktop/src/flow.rs`):** After a brief network hiccup the picture gets its quality back in one to three seconds. If the link really became slower, the host notices and climbs back with care.
- **Hardware cursor sync (`CUR1`):** Near-zero-latency remote cursor movement with single-cursor rendering. On a Mac the Windows pointer has the size of the Mac's own pointer, in a window or in full screen.

### Native Virtual Displays & Privacy

- **Windows (`desktop/src/vdisplay.rs`, `desktop/src/display.rs`):** Dynamic per-client virtual display via **SudoVDA** (primary) or **ParsecVDD** (fallback), headless display power wake, static DXGI frame GDI seeding, display-mode lease with automatic crash-safe rollback (`display-worker`), and optional visual privacy curtain (`Ctrl+Alt+Shift+F10`).
- **macOS (`macos/VirtualDisplay.m`):** Built-in native **`CGVirtualDisplay`** support.
- **Adaptive sizing:** Client native resolution matching (including notch-safe area), custom resolutions (`640–7680` with live aspect ratio), and `50–200%` resolution scaling.

### Input, Audio, Peripherals & Productivity

- **Full desktop control on Windows & macOS:** Absolute and relative mouse modes, full PC Set 1 keyboard scancode mapping (including macOS `Desktop inteiro` via `CGEvent` or single-app scoping), smooth vertical/horizontal scrolling, and automatic neutral input release on focus loss or `120 ms` timeout.
- **The Mac's own feel on a Windows PC:** The pointer keeps the speed and acceleration of the Mac and switches to relative movement by itself while a game holds it. Scrolling moves the content as far as your fingers, a pinch zooms and a three-finger swipe goes back or forward. With **Command works as Control** on, `⌘`/`⌥` with the arrows, `⌥⌫` and `⌘Tab` act as on the Mac. Caps Lock follows the Mac. The window opens where you left it, without black bars.
- **1:1 mouse in games (Windows host):** While a game holds the pointer, the Windows pointer speed and "Enhance pointer precision" are set aside. Your settings come back afterwards, even after a crash. The Windows client offers the same automatic mouse as the Mac.
- **Gamepads, touch & pen:** Up to **4 virtual Xbox 360 controllers** via ViGEmBus with rumble/haptics, multi-touch, pen pressure/tilt, and optional gyroscope / DualShock touchpad mapping.
- **Audio & bidirectional microphone:** 48 kHz **Opus** stereo & **5.1 Surround** with loss concealment; client microphone streaming with mute hotkey (`Ctrl+Alt+Shift+F8`), optional AEC/noise gate/gain, and VB-Audio Virtual Cable routing on Windows. If the microphone is unplugged, the client says so, waits for that same one and resumes when it returns.
- **Bidirectional rich clipboard (`EXT1` kind `32`, `desktop/src/clipboard.rs`):** **Text up to 3.9 MB**, **PNG images** (`NSPasteboard` ↔ Win32 `"PNG"`/`CF_DIBV5`), text and image together (Excel, Word), and **single files up to 3.9 MB** (path-traversal validation, non-overwriting save in `Downloads/Stream Clipboard/`, placed directly on the OS clipboard for immediate `Ctrl+V`/`Cmd+V`).
- **Virtual webcam:** Private launcher preview (`160×90`) or live **OBS Virtual Camera** (`640×360` JPEG → DirectShow `OBSVirtualCamVideo`).
- **Multi-user rooms, authorized library & zero-install web client:** Shared room with transferable exclusive control, isolated multi-source rooms, authorized app library (`EXT1 LIBRARY`), and built-in **WebRTC** server (`stream web`) with Gamepad API + rumble, opt-in camera/mic, SHA-256 verified file transfer (up to 4 MiB), TURN quota/cost meter, and tab-visibility auto-pause.

---

## Live Benchmarks

Measured live between two physical machines over **Tailscale WireGuard direct** (`~56–59 ms` RTT):

- **Host:** Windows x64 — AMD Ryzen 7 5700X3D, NVIDIA GeForce RTX 4070 SUPER (Driver 621.47), SudoVDA virtual display (`2880×1800@60`)
- **Client:** macOS (Apple Silicon M5, 24 GB RAM)
- **Workload:** `windows/scene.cpp` (D3D11 `1920×1080` 60 Hz animated color bars + moving square)

| Scenario (Live Mac ↔ Windows via Tailscale) | **Stream** | **Artemis + Apollo** | **TailRemote v2.2** |
| :--- | :--- | :--- | :--- |
| **2880×1800 @ 60 HEVC 4:2:0** (Client decode+queue+render) | **3.78 ms** (`1.87` dec / `0.10` q / `1.81` rnd) · `60.22 fps` · `0` lost | `3.88 ms` warm (`4.21 ms` cold) · `59.96 fps` | `20.0 fps` (GDI + CPU BT.709) |
| **2880×1800 @ 60 HEVC 4:2:0** (Host encode) | **2.66 ms p50** (`2.71 ms` mean tuned / `3.37 ms` defaults, max `6.0–6.3 ms`) | `2.1 ms` avg warm (`4.8 ms` cold, max `20.8 ms`) | `6.53–9.18 ms` avg |
| **2880×1800 @ 60 HEVC 4:4:4** (Crisp text / desktop) | **Real HEVC RExt 4:4:4** · **5.15 ms** client (`4.31 ms` p50 host) · `62.88 fps` · `0` lost | Falls back to `4:2:0` on macOS | Not supported (`4:2:0` only) |
| **1920×1080 @ 120 profile (60 Hz scene) HEVC 4:2:0** | **1.67 ms** client (`1.16` dec / `0.46` rnd) · `1.27 ms` p50 host · `0` lost (`4` RS-FEC rec.) | `3.20 ms` client (`2.07` dec / `1.12` rnd) · `1.8 ms` avg host | — |
| **macOS App Footprint** (`arm64`) | **8.0 MB** (Host + Client native Metal) | `159.2 MB` (Client only; needs Sunshine/Apollo host) | `1.5 MB` (Host menu bar; browser client) |

A follow-up live verification on `184eaf3` (`2880×1800@60 HEVC 4:4:4` over Tailscale with interleaved RS-FEC and dynamic `12%` FEC base) confirmed `cursor_sync=1`, `yuv444=1`, `0` lost frames, `0` late frames, `0` NACKs, and `0` GPU errors.

Explore the full interactive report in [benchmark.html](benchmark.html) and raw measurements in [evidencias/benchmark/results.json](evidencias/benchmark/results.json) and [evidencias/benchmark/live_after.json](evidencias/benchmark/live_after.json).

> *Scope of measurements:* These numbers report host encode and client decode/queue/render telemetry between physical machines over Tailscale. Optical button-to-pixel latency tests (photodiode / high-speed camera) and continuous 24h/72h soak certifications remain pending.

---

## Platform Support

| Platform | Role | Stack | Current Status |
| :--- | :--- | :--- | :--- |
| **Windows x64** | Host & Client | Rust + GPUI launcher, C++ DXGI/D3D11/NVENC 12.2, SudoVDA/ParsecVDD, ViGEmBus, OBS Virtual Camera | **Active & live-tested** (NVIDIA NVENC verified; AMD AMF & Intel QSV pending real hardware) |
| **macOS 13+ (Apple Silicon)** | Host & Client | Swift/AppKit (`Stream.app`), Metal + VideoToolbox, ScreenCaptureKit, `CGVirtualDisplay`, `CGEvent` | **Active & live-tested** (Mac ↔ Windows E2E verified; Apple Developer ID notarization pending) |
| **Linux (x64, ARM64)** | Host & Client | Rust + GPUI launcher, native C capture and player (X11, Wayland portal + PipeWire, KMS/DRM), SDL3, VA-API/NVENC/NVDEC/V4L2, `uinput`, AppImage | **Lab-validated** (WSL2 with an RTX 4070 SUPER, Debian 13 VM, six clean distributions, Windows ↔ Linux; ARM64 package opened only under emulation; AMD/Intel GPUs, physical displays & Steam Deck pending) |
| **iOS & iPadOS** | Client | Native Swift/SwiftUI + Metal + Rust FFI (`libstream_mobile.a`) | **Simulator-validated** (XCUITest, H.264/HEVC, Opus, gamepad, touch/touchpad; physical device signing & thermal tests pending) |
| **Android (ARM64, ARMv7, x64)** | Client | Native Kotlin/Compose + MediaCodec + Oboe + Rust JNI FFI | **Emulator-validated** (164 JUnit tests, 0 Kotlin lint warnings, H.264/HEVC/Opus/gamepad/virtual cam; physical device field tests pending) |
| **Web Browser** | Client (+ browser-source host) | TypeScript + WebRTC + Gamepad API + SHA-256 file transfer | **Locally validated** (Chrome, Edge, Firefox, WebKit direct + local TURN; external WAN/Safari device pending) |
| **Android TV, Google TV & Fire TV** | Client | Same APK as Android, with its own remote-control interface | **Emulator-validated** (Android TV 16 and Android 9, 10-minute session against a Linux host; physical TV pending) |
| **Apple TV (tvOS 17+)** | Client | SwiftUI + the iOS video, audio and controller code | **Code complete, not yet compiled** with the Apple SDK |
| **Samsung Tizen & LG webOS** | Client | WebRTC page plus installable shells (`.wgt` / `.ipk`) | **Browser-validated** (current Chrome/Edge and Chromium 69–94 engines; physical TV pending) |

---

## Architecture

```mermaid
flowchart LR
  subgraph Host["Host (Windows / macOS / Linux)"]
    CAP["Capture (DXGI / ScreenCaptureKit / PipeWire)"]
    ENC["Hardware Encode (NVENC 12.2 / VideoToolbox / FFmpeg)"]
    INJ["Input, Virtual Display & Peripherals"]
  end

  subgraph Net["Transport (LAN / Tailscale / VPN)"]
    QUIC["RFD1 over QUIC BBR + SIMD RS-FEC + CUR1 + Opus + EXT1"]
  end

  subgraph Client["Client (macOS / Windows / Mobile / Web)"]
    DEC["Native Decode & Render (Metal / D3D11VA / MediaCodec / Vulkan / WebRTC)"]
  end

  CAP --> ENC --> QUIC --> DEC
  DEC -->|"Input, Mic, Gamepad, Rich Clipboard, RFI/IDR"| QUIC --> INJ
```

### Monorepo Layout

| Directory | Purpose |
| :--- | :--- |
| `engine/` | Shared Rust core: protocol framing, `RFD1` Cauchy RS-FEC (AVX2/SSSE3/NEON), session state, journal, and C ABI |
| `access/` | Pairing protocol (`PIN1`/`PWP1` SPAKE2), `CP2` `StreamProfile` negotiation, LAN/policy contracts |
| `desktop/` | `stream` CLI and `launcher` GPUI desktop app (networking, audio/Opus, rich clipboard, rooms, virtual display, WebRTC server) |
| `windows/` | Native C++ DXGI capture, HLSL NV12 / AYUV 4:4:4 shaders, NVENC 12.2 backend, D3D11VA player, and setup scripts (`windows/setup/`) |
| `macos/` | Swift/Objective-C++ `Stream.app`, Metal/VideoToolbox player, ScreenCaptureKit host, `CGVirtualDisplay`, global `CGEvent` input, signing scripts |
| `linux/` | XDG Desktop Portal / PipeWire helpers, optional SDL3/Vulkan player, AppImage packaging, and VM interop harness |
| `mobile/` | Shared Rust FFI (`libstream_mobile`), native iOS/iPadOS (SwiftUI/Metal) and Android (Kotlin/Compose/MediaCodec/Oboe) clients |
| `web/` | TypeScript WebRTC browser client, Gamepad API, file/text transfer, and Playwright automated test suites |
| `ferramentas/` | Cross-platform validation, roadmap generator (`gerar.mjs`), packaging, DXGI/capture analyzers, and benchmark runner (`benchmark.py`) |
| `docs/` | Architecture specs, platform guides, and validation reports (currently in Portuguese) |
| `evidencias/` | Reproducible benchmark JSONs, screenshots, and validation logs |
| `design/` | UX flow prototypes and visual comparison sheets |

---

## Quick Start

### Prerequisites

- **Common:** Rust `1.98.1` (pinned in [rust-toolchain.toml](rust-toolchain.toml)), Node.js `22+`, Python `3`.
- **Windows x64:** Visual Studio Build Tools / MSVC x64 (`vcvars64.bat`), FFmpeg `9.1` shared SDK (`STREAM_SDK`, defaults to `target\ffmpeg-sdk\ffmpeg-9.1-full_build-shared` — see [windows/build.cmd](windows/build.cmd)), and FFmpeg in `PATH`. Optional drivers (SudoVDA/ParsecVDD/MttVDD, VB-Audio Virtual Cable, OBS Studio, ViGEmBus) can be prepared via [windows/setup/Preparar.cmd](windows/setup/Preparar.cmd) (see [windows/setup/CONTINUAR.md](windows/setup/CONTINUAR.md)).
- **macOS (Apple Silicon):** Xcode Command Line Tools and Homebrew (`brew install ffmpeg pkgconf cmake opus`).

### Build & Run on Windows x64

```powershell
npm ci --prefix web --ignore-scripts
npm run build --prefix web
cargo build --locked --release --features ui
.\windows\build.cmd

# Local loopback self-check (no screen capture):
.\target\release\stream.exe check

# Launch the desktop Host + Client UI:
.\target\release\launcher.exe
```

### Build & Run on macOS (Apple Silicon)

```sh
brew install ffmpeg pkgconf cmake opus
npm ci --prefix web --ignore-scripts
npm run build --prefix web
cargo build --locked --release --features ui

# Build target/Stream.app:
sh macos/build.sh

# Or build, sign with a persistent local identity (preserves TCC permissions),
# and install to /Applications/Stream.app:
sh macos/install-mac-local.sh
```

### On-Demand Web Client

```sh
stream web 127.0.0.1:8080
```

Open the private owner URL printed in the terminal to share a browser source or issue a single-use guest invite/QR (valid for 2 minutes).

### First Connection (LAN or Tailscale)

1. Open `launcher.exe` on Windows or `Stream.app` on macOS — the host starts listening immediately on dual-stack UDP `4343/4344`.
2. On the client, select the discovered machine in the **Client** tab (or type its LAN / Tailscale IP).
3. Pair once using the 4-digit PIN (confirmed on the host) or the host's permanent password.
4. Choose a quick profile (**Automatic**, **Work / Desktop**, **Games** or one of your own), adjust the resolution, FPS, codec, `YUV 4:4:4`, virtual display, and optional peripherals, then click **Connect**.

### Running Tests & Quality Checks

```sh
cargo fmt --check
cargo clippy --locked --all-features --all-targets -- -D warnings
cargo test --locked --all-features
```

Verified local test suites include **180** Rust tests on Windows / **163** on Linux / **151** on macOS, **164** Android JUnit tests, plus Swift/Metal/Playwright/Python harnesses (`.\ferramentas\validar.ps1` on Windows, `sh macos/validate.sh` on macOS, the `linux/test-*` scripts on Linux, and `python3 ferramentas/benchmark.py` for benchmarks).

---

## Keyboard Shortcuts

| Action | Shortcut |
| :--- | :--- |
| Toggle borderless fullscreen | `Ctrl+Alt+Shift+X` (or `Ctrl+Alt+Shift+F`) |
| Switch between the automatic mouse and a fixed absolute or relative one | `Ctrl+Alt+Shift+M` |
| Toggle live stats HUD overlay | `Ctrl+Alt+Shift+O` |
| Quit player | `Ctrl+Alt+Shift+Q` |
| Minimize player | `Ctrl+Alt+Shift+D` |
| Mute / unmute client microphone | `Ctrl+Alt+Shift+F8` (or `F8`) |
| Toggle system shortcut passthrough (Artemis-style: `Never` / `Fullscreen` / `Always`) | `Ctrl+Alt+Shift+K` |
| Pause / resume input & shortcut capture (Windows and macOS) | `Ctrl+Alt+Shift+Z` |
| Forward Windows system shortcuts | `Ctrl+Alt+Shift+1..6` (Windows) / **Send to Windows** menu (macOS) |
| Close privacy curtain & stop session (Windows) | `Ctrl+Alt+Shift+F10` |

---

## Security & Privacy

- **Local-first by design:** No central accounts, no cloud relay required for LAN or Tailscale, and no telemetry.
- **Authenticated encryption & pinning:** SPAKE2 pairing (`PIN1`/`PWP1`), TLS 1.3 over QUIC (`rustls`), certificate fingerprint pinning on reconnect, and OS-native credential vaults (Windows DPAPI, macOS Keychain, Linux Secret Service, iOS Keychain, Android Keystore).
- **Least privilege & fail-safe controls:** Per-client permissions, instant revocation (`REV0`), automatic key/button release on focus loss or `120 ms` watchdog timeout, redacted diagnostics, and Ed25519-signed local updates with atomic rollback.
- **Pre-release notice:** Development builds are locally signed (not yet Authenticode or Apple Developer ID notarized). Use on trusted LANs or private encrypted tunnels (such as Tailscale/WireGuard) rather than exposing UDP `4343/4344` directly to the public internet.

---

## Roadmap & Status

Track every milestone interactively in [roadmap.html](roadmap.html) or in [docs/07-roadmap.md](docs/07-roadmap.md) and [docs/08-backlog.md](docs/08-backlog.md).

From [planejamento.json](planejamento.json) (excluding TV scope, 70 core tasks):

- **Implemented:** `92.9%` (`65 / 70` tasks)
- **Locally validated (automated suites):** `100%` (`70 / 70` tasks)
- **Formally certified on physical hardware:** `17 / 70` tasks

Key milestones remaining toward `1.0`:

- AMD AMF and Intel QSV host qualification on real GPUs
- Optical button-to-pixel latency measurements (photodiode / high-speed camera)
- Continuous 24h / 72h soak stability certification
- Physical field validation on iOS, iPadOS, Android, TVs, bare-metal Linux, and Steam Deck
- Commercial Windows Authenticode signing and Apple Developer ID notarization

---

## Documentation

> Detailed internal design specs and validation logs in `docs/` are currently written in Portuguese.

| Topic | Documents |
| :--- | :--- |
| **Product & Architecture** | [01 · Product](docs/01-produto.md) · [02 · Architecture](docs/02-arquitetura.md) · [03 · Session & Network](docs/03-sessao-rede.md) · [04 · Media](docs/04-midia.md) |
| **Platform Guides** | [23 · Windows](docs/23-windows.md) · [Windows Setup](windows/setup/CONTINUAR.md) · [24 · macOS](docs/24-macos.md) · [29 · Linux](docs/29-linux.md) · [27 · Mobile](docs/27-mobile.md) · [25 · Web](docs/25-web.md) |
| **TV & Boards** | [33 · Android TV, Google TV & Fire TV](docs/33-android-tv.md) · [34 · Apple TV](docs/34-apple-tv.md) · [32 · Samsung & LG](docs/32-tv-web.md) · [35 · Fire OS & Raspberry Pi](docs/35-fireos-raspberry.md) |
| **Validation & Benchmarks** | [Interactive Benchmark](benchmark.html) · [28 · macOS/Mobile Validation](docs/28-validacao-local.md) · [31 · Windows Validation](docs/31-validacao-windows.md) · [06 · Validation Strategy](docs/06-validacao.md) |
| **Roadmap & Operations** | [Interactive Roadmap](roadmap.html) · [07 · Roadmap](docs/07-roadmap.md) · [08 · Backlog](docs/08-backlog.md) · [09 · Operations](docs/09-operacao.md) |

---

## License

This project is licensed under the **GNU General Public License v3.0 (GPL-3.0)** — see [LICENSE](LICENSE) for full terms (matching the licensing of Artemis, Moonlight, and Apollo).

### Third-Party Notices

External FFmpeg binaries/DLLs and optional Windows third-party drivers (**SudoVDA**, **ParsecVDD**, **MttVDD**, **VB-Audio Virtual Cable**, **OBS Studio**, and **ViGEmBus**) are **not bundled** in this repository and remain subject to their respective upstream licenses.
