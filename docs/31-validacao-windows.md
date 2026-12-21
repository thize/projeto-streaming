# 31 · Validação e paridade Windows x64

Posição em 20 de dezembro de 2026, a partir de `75ea06b` (rodada 122 do Mac integrada) + alterações locais Windows.

## Resumo do roadmap (3 métricas separadas)

| Escopo | Tarefas | Implementação | Validação local | Homologação real |
| --- | ---: | ---: | ---: | ---: |
| Meta sem TV | 70 | 63 / 70 (`90%`) | 70 / 70 (`100%`) | 17 / 70 (`24,3%`) |
| Roadmap completo (com TV) | 74 | 63 / 74 (`85,1%`) | 70 / 74 (`94,6%`) | 17 / 74 (`23%`) |

Concluídas formalmente (`concluída`): `A01–A07`, `B01–B06`, `C01–C04`. Nenhuma tarefa dependente de hardware externo, 2º PC, aparelhos móveis reais, assinatura comercial, soak de 24 h / 72 h ou TV (`G04`, `G07`, `J01`, `J02`) foi marcada como concluída.

## Ambiente e hardware testados

- **Sistema:** Windows x64 (Windows PowerShell 5.1 e PowerShell 7.x).
- **GPU:** `NVIDIA GeForce RTX 4070 SUPER`, driver `621.47` (`32.0.16.2147`), `P0`, `2505 MHz` / `10501 MHz`, ~`28–29 W`.
- **Saída de vídeo ativa:** `\\.\DISPLAY5` — `SudoMaker Virtual Display Adapter` (`2880×1800@60`, `dxgi=0`, chave `80256a5964834bc34de472a3c338c0c90c35d57462c6d037ca396896b5243cc1`). Não há monitor físico externo dedicado conectado neste host.
- **Drivers virtuais presentes:** `Nefarius Virtual Gamepad Emulation Bus` (ViGEmBus), `VB-Audio Virtual Cable` (`CABLE Input`/`CABLE Output`), `Voicemeeter VAIO`, `OBS Studio 33.0.3` + `OBS Virtual Camera`.
- **Toolchains:** `rustc 1.98.1`, MSVC VS 18 Community (`vcvars64.bat`), Node `v24.22.3`, Python `3.13.12`, FFmpeg `8.1` (PATH) + SDK compartilhado FFmpeg `9.1` em `target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared`, Android SDK/NDK `28.2.13676358`.

## Hashes SHA-256 dos artefatos compilados

| Artefato | SHA-256 |
| --- | --- |
| `target/release/stream.exe` | `173eea2ecb735772c7a62ee5208508adde8efc7b831ec48d68db7190add45ca6` |
| `target/release/launcher.exe` | `95c06a3535bdd153472a9d6dd5aef984fc5ae0c3e0daea0ee60a8476acb31a10` |
| `target/release/engine.dll` | `2c4eff094a22cb9fd31ad21f824c4825806d944df4c50db13f9bd95fa84e3aa4` |
| `target/distribution/stream.exe` | `4501a65d0357848bc54a2280da16a6740080106f64c9c14d24243cbcfa2db250` |
| `target/distribution/launcher.exe` | `571be4bbf25d8813e23ec964cb68559551a631cdcba90b3c95249cee9750a8b2` |
| `target/distribution/engine.dll` | `b06f433fc11227f7b29a2e7401d6ca13315da6cefa32e6e0abc2605ca211c51d` |
| `target/debug/stream.exe` | `f01ac2fcfec9ff4006ebb091d8ee449c16a1023326a8295c606707cf65f71a1d` |
| `target/native/stream_video.dll` | `c7b91816875ae0434ab0b52f5528de0bf0064126745602302125ea7fe1daeb49` |
| `target/native/capture.exe` | `0a6ef6c2e0159716de499b5facd34d190c4eb21a6954711e4dee33bb0b2aaeff` |
| `target/native/scene.exe` | `08bef0cc12cb8e971fea27ce7c63e50fcf77ca9a286a1339d2c94a7be4ebf40f` |
| `dist/stream-0.2.0-windows-x64.zip` | `82a2ee8c3728f44d54c2f8ae63ecedc0c9bd813d7ee65539d4b8714967c7d327` |
| `target/aarch64-linux-android/release/libstream_mobile.a` | `0cc4313c5c13ce2245c8f2e7832ed0c275bc1f5017df5c22cc5753276a4d9837` |
| `mobile/android/app/build/outputs/apk/debug/app-debug.apk` | `7bf469f7fd6db897be7472a74a58a6ca5f7b35b2585a6beb035154d487076e75` |
| `mobile/android/app/build/outputs/apk/release/app-release-unsigned.apk` | `e6fc8b82d83185bf5ed01153fcfcef1f71b6f2f18ea572c313b1817d397e9d9a` |

## Evoluções implementadas nesta rodada

1. **App Android (`mobile/android/`):** exposição JNI em `bridge.c` e ligação em `Worker.kt`, `Preview.kt` e `MainActivity.kt` das 3 APIs FFI aditivas de `mobile/Stream.h` (`stream_gamepad` + evento binário `25` de rumble/vibração, `stream_key_scancode` Set 1 excluindo as 7 teclas legadas `W/A/S/D/Space/E/F` e `stream_camera_virtual` JPEG `640×360` sob consentimento/revogação `CAMERA` além da prévia `160×90`). Novos módulos Kotlin puros (`GamepadBridge.kt`, `ScancodeMap.kt`, `VirtualCameraFrame.kt`) + 3 novas suítes JUnit (**137/137 testes em 24 suítes**). Todos os avisos de lint em código Kotlin corrigidos (**0 erros, 0 avisos `.kt`, 9 avisos de versão em `build.gradle.kts`** em `lintDebug` e `lintRelease`).
2. **Launcher GPUI Windows (`desktop/src/launcher.rs`, `devices.rs`, `display.rs`, `net.rs`):** preservado layout compacto Theme 0 (`680×648`) e todos os atalhos de `m4-access.py`. Adicionados:
   - modo convidado SPAKE2 sem cofre nem vínculo persistente (host: senha temporária gerada com CSPRNG e rotação automática / senha fixa colada; cliente: "Entrar com senha" via `stream play`, somente visualização);
   - biblioteca autorizada `EXT1 LIBRARY` (host: validação de catálogo, adição de `.exe`, emissão acoplada `STREAM_LIBRARY=1` + `STREAM_CATALOG_FILE`; cliente: toggle `client_library`, correção do pipe de `stdin` em `launch()` para evitar EOF imediato em `extras::exchange()`, tira inline Abrir/Retomar/Encerrar);
   - lease de modo de tela (`display-worker`) com auto-resolução de `STREAM_DISPLAY_KEY`, cortina de privacidade excluindo a tela capturada (`CREATE_NO_WINDOW` em `display.rs`), aviso `display-unavailable` e ação `Restaurar tela`;
   - rótulo neutro `"Webcam do cliente na janela"` em `devices.rs` (substituindo `"Webcam do Mac na janela"`) e limpeza completa de acessos/senhas temporárias em `clear_grants()`.
3. **Instalador e empacotamento Windows (`windows/setup/Preparar.ps1`, `Preparar.cmd`, `ferramentas/pacote.ps1`):** `Get-Sha256Hex` via .NET substituindo todos os `Get-FileHash`, inicialização segura de `$Cache` compatível com PowerShell 5.1, guarda de `PSModulePath` para `Get-AuthenticodeSignature`, reconhecimento de `SudoMaker Virtual Display Adapter` em `Get-Inventory` sem misturar `MonitorRegistrado` (estrito para `MttVDD`), cópia de `ffmpeg.exe`/`ffprobe.exe`/`ffplay.exe` apenas para `dist/local/native` e asserção contra FFmpeg DLL/EXE no ZIP redistribuível.
4. **Cliente Web (`web/index.html`, `web/app.ts`, `web/built/app.js`, `desktop/src/web.rs`):** Gamepad API (`navigator.getGamepads()` + `vibrationActuator`) com neutralização em `blur`/`hidden`/revogação/saída, câmera/microfone opt-in (`getUserMedia` apenas sob clique explícito com parada imediata dos tracks e prévia `blob:` compatível com CSP), visualização somente leitura de catálogo (`op: "catalog"` owner-only em `web.rs`, sem caminhos) fora de `#peers` (preservando os 3 botões de `#peers` e as tracks de `#screen`). Build `web/built/app.js` determinístico (`2C4D2E513E0A33C45CE50E3440BA28D5CCA25B4B8AF7F2DED05F3C02642866E7`).
5. **Captura WGC 60 fps e `d3d12va` HEVC 4K (`desktop/src/media.rs`, `windows/capture.cpp`, `ferramentas/m2-capture.py`):** eliminada a queda para ~45 fps causada pela falta de margem de `max_framerate=60` frente ao jitter de VBlank de 60 Hz do DWM (passado a `2×`, ex.: `120`, mantendo `scene.exe`/`motion.exe` em 60 fps) e adicionado RAII `timeBeginPeriod(1)` + `winmm.lib` em `capture.cpp` para evitar pausas de ~15,5 ms em `Sleep(1)`.
6. **Sanitização e sincronização de roadmap:** removido caminho pessoal `/Users/<user>/...` da linha 605 de `evidencias/local-mobile/validacao-mac-rodada122.json`, integradas as evidências da rodada 122 do Mac e desta rodada Windows em `planejamento.json` e regenerados `roadmap.html` e `docs/08-backlog.md`.

## Resultados verificados no Windows

| Verificação | Resultado | Evidência |
| --- | --- | --- |
| `cargo fmt --check`, `clippy -D warnings`, `cargo test --offline --locked --all-features` | OK — **133/133 testes** (`23 engine`, `13 launcher`, `72 stream`, `6 stream_access`, `19 stream_mobile`, 3 ignorados incluindo `obs_vcam_e2e_quic_ext1_to_directshow`) | Saída Cargo |
| `windows/build.cmd` + builds Rust `debug`, `release`, `distribution` (`--features ui`) | OK (`exit 0`) | `target/` |
| Android `build-core.py` + Gradle (`testDebugUnitTest`, `lintDebug`, `lintRelease`, `assembleDebug`, `assembleRelease`) | OK — **137/137 testes JUnit** (24 suítes), **0 erros / 0 avisos Kotlin** (9 avisos de versão em `build.gradle.kts`) | Relatório Gradle |
| `Preparar.ps1 -Acao Verificar` (PS 5.1 e PS 7) + `pacote.ps1` + extração limpa do ZIP | OK — `dist/local`: `Video/Monitor/Audio/Camera/Xbox = True`, `MonitorRegistrado = False`; ZIP limpo: zero FFmpeg DLL/EXE, `SHA256SUMS.txt OK`, `check lost=0`, `Monitor/Audio/Camera/Xbox = True` | Saída PowerShell |
| **WGC `m2-capture.py` (`TEST_PROFILE=cycle`) e `m2-profile.py`** | **APROVADO (59+ fps)** — `cycle`: **708 quadros**, CBR exato (`6000 / 4499,968 / 3000 kbps`), `encode_ms` P50/P95/P99 `1,38 / 2,07 / 4,47 ms`, erro RGB máx `5`; `m2-profile`: `static 708` (P50 `1,39 ms`), `reopen 709` (P50 `1,37 ms`), `dynamic 709` (P50 `1,53 ms`) | [capture.json](../evidencias/m2/profile/cycle/capture.json), [summary.json](../evidencias/m2/profile/summary.json) |
| **OBS Virtual Camera E2E real (OBS 33.0.3 DirectShow)** | **APROVADO** — QUIC `EXT1` kind `8` (`7.735 B` JPEG `640×360`) → `extras::exchange` → `virtual_camera::decode` → `OBSVirtualCamVideo` → FFmpeg 9.1 `dshow`: `15` enviados / `15` publicados / `5` lidos (`3.456.000 B`, stderr vazio), **`max_rgb_error = 4/255`** (vermelho `4`, verde `1`, azul `2`, branco `2`), trava exclusiva e liberação limpa | [obs-vcam-e2e-windows.json](../evidencias/m4/obs-vcam-e2e-windows.json) |
| **Diagnóstico `d3d12va` HEVC 4K (FFmpeg 8.1 vs 9.1)** | **Isolado e confirmado** — FFmpeg 8.1 (PATH) falha (`rc=69`, `get_buffer() failed`) quando `hevc_nvenc` usa `conformance_window_flag=1` (`coded_height=2176` vs `2160`); `3840×2176` sem crop e `libx265` passam. **No FFmpeg 9.1 (SDK do projeto), todos os 4 modos `d3d12va` HEVC 4K (`Main`/`Main10`, SW e saída `d3d12`) passam com `rc=0`**. `d3d11va` segue padrão estável | [codecs-d3d12va-windows.json](../evidencias/m4/codecs-d3d12va-windows.json) |
| `m4-matrix.py` (RTX 4070 SUPER ociosa) | **9/18 combinações dentro do orçamento** (`1080p60/120` todos, `1080p144` HEVC/AV1, `4K60` AV1; `1080p144 H.264` p99 `7,137 ms`; `4K60 H.264/HEVC` p99 `17,522 / 19,563 ms`; `4K120/144` reprovados) | [matrix.json](../evidencias/m4/matrix.json) |
| **C03 DXGI A→B→A** (`2880×1800 → 2160×1350 → 2880×1800` em `\\.\DISPLAY5`) | **APROVADO** — 21/21 faixas, `route=0`, `gap_ms=623,594 / 592,307`, erro RGB máx `2/1/2`, cursor único em 7/7 barras, `lost=0` | [c03-windows-dxgi.json](../evidencias/m2/c03-windows-dxgi.json) |
| **C04 carga D3D11 + NVENC H.264** | **APROVADO** — `total_bframes=0`, mediana P50 `1,613 ms` / P95 `4,285 ms` / P99 `4,89 ms` | [c04-gpu-load.json](../evidencias/m2/c04-gpu-load.json) |
| WebRTC Chrome e Edge (`msedge`, `PROFILE=release`) | **OK** — 18/18 `browser-test.mjs`, 7/7 `input-test.mjs`, 19/19 `browser-turn.py` (Chrome `10.575` / Edge `10.748` datagramas TURN) e 11/11 `extras-test.mjs` em ambos os navegadores | Saída Playwright |
| UX & Visual + Roadmap | OK — `design/ux/validar.cjs` (`1280/360`), `design/visual/check.cjs` (`0..9`, sem alterar PNGs rastreados) e `web/roadmap-test.mjs` | Saída Playwright |
| `validar.ps1`, `processos.ps1`, `m2-dxgi-test.py -v`, `m4-access.py`, `test-windows-update.py`, `stream.exe diagnose` | OK (portão final) | Saída CLI |
| Resultados prévios mantidos: `m1-av.py`, ViGEmBus 4 slots, VB-Audio 440 Hz, `display-worker` rollback, `m4-cover.py`, `m2-service.py`, `m2-field-test.py`, `m3-*`, `m7-room.py`, soak 180 s | OK (`evidencias/m1/av/report.json`, `vigem-pad-test.json`, `mic-cable-windows.json`, `display-rollback-windows.json`, `soak-180s.json`). Soak de 180 s **não conta como aceite de 24 h / 72 h**. | `evidencias/` |

## Achados conhecidos e o que ainda exige hardware externo

- **`m4-matrix.py` via `stdin` bruto:** `ferramentas/encoder.py` envia `rawvideo` NV12 pela pipe de `stdin` (`~1,49 GB/s` em `4K120`, `~1,79 GB/s` em `4K144`) + upload CPU→GPU, limitando `4K60 H.264/HEVC` e `4K120/144`.
- **FFmpeg 8.1 vs 9.1 em `d3d12va` HEVC 4K:** quem rodar o FFmpeg 8.1 do PATH ainda verá `-22`/`rc=69` em HEVC `hevc_nvenc` com crop de conformidade; o SDK FFmpeg 9.1 do projeto decodifica corretamente (`rc=0`). `d3d11va` permanece padrão estável.
- **ViGEmBus:** erro transitório `win error: 483` observado uma vez na criação rápida de 4 slots em rodada anterior; reexecução passou 4/4 com zero órfãos.
- **Exige hardware/infraestrutura ausente nesta máquina:** 2º PC físico em LAN (C05/C06/C11/D02/D06/F05/F06/H01/H05), sensor óptico/câmera ≥240 fps + 8 h LAN/Wi-Fi (D08/H06), GPUs Intel e AMD reais (E01), monitor físico 4K/HDR/VRR (E02/E09), VM limpa para instalação/recusa de drivers (E05), 4 gamepads/caneta/5.1/Bluetooth físicos (E06/E07), macOS com permissões TCC reais + Safari real + iPhone/iPad/Android físicos (F04/F05/G01–G09/H02), redes distintas/VPN/TURN externo (H03/J03), Linux físico/Steam Deck (F01–F03), chaves comerciais de assinatura/notarização (I01/I05) e ensaios contínuos de 24 h e 72 h (I03).
