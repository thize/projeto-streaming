# Decisão de interface · Rune e GPUI

**Manter o launcher GPUI em produção de testes. Avaliar Rune primeiro como overlay de estatísticas**, separado do transporte e do relógio de apresentação. O ensaio abaixo mede a execução simultânea de processos separados.

O [OpenCode Desktop em Rune](https://github.com/anomalyco/opencode-rune) confirma a reescrita da interface em Rust. O README descreve builds de desenvolvimento. Isso não demonstra a remoção de todo SolidJS de todos os produtos, nem uma redução de input lag de streaming. O [framework Rune](https://github.com/anomalyco/rune) usa licença MIT e está em pré-lançamento. Fixar uma revisão específica no experimento.

| Parte do produto | Benefício possível | Risco que precisa ser medido |
|---|---|---|
| Launcher e catálogo | Reaproveitar componentes, layout, tipografia e acessibilidade | Já existe um launcher que inicia o player separado. A troca por si só não altera captura ou decodificação. |
| Overlay | Estatísticas e diagnóstico sobre a superfície nativa | Janela transparente pode ativar composição adicional. Testar fullscreen, HDR e VRR. |
| Vídeo Windows | Compartilhar textura D3D por rune-media-surface | A revisão testada usa rune-gpu com D3D12, embora o log ainda mencione wgpu. Nosso decoder usa D3D11VA. Confirmar compartilhamento entre dispositivos, formato NV12/P010, sincronização, cópias GPU e latência de apresentação. |
| macOS | Metal e IOSurface | Medir retenção de CVPixelBuffer, conversão de cor, Retina, HDR e pressão no pool do VideoToolbox. |
| Android e iOS | Interface compartilhada em Rust | As integrações continuam usando Kotlin, SurfaceView e Choreographer no Android e UIKit, CAMetalLayer e CADisplayLink no iOS. Avaliar uma superfície separada para o decoder. |
| Navegador | WebGPU para UI especializada | O cliente WebRTC existente já usa vídeo e DataChannels. Testar compatibilidade antes de trocar o caminho de apresentação. |

Fontes técnicas do Rune em [arquitetura](https://github.com/anomalyco/rune/blob/dev/ARCHITECTURE.md), [Android](https://github.com/anomalyco/rune/blob/dev/ANDROID.md), [iOS](https://github.com/anomalyco/rune/blob/dev/IOS.md) e [superfícies de vídeo](https://github.com/anomalyco/rune/tree/dev/crates/rune-media-surface).

## Ensaio para decidir

Manter o mesmo produtor de frames e duas máquinas idênticas em cada repetição. Alternar a ordem dos testes. Comparar player sozinho, player com GPUI aberto, player com Rune aberto e player com overlay Rune atualizado a 4 Hz. Separar o experimento de importação de textura. Repetir em 1080p60, 1440p120 e 4K60 onde suportado. Registrar GPU, driver, HAGS, escala, taxa efetiva e modo de apresentação.

Medir P50, P95 e P99 de comando até pixel com sensor, latência de apresentação, perdas por etapa, RAM privada, CPU, uso dos mecanismos de GPU e memória de vídeo. Rejeitar a integração ao caminho crítico se houver readback de pixels, retenção de frames ou regressão maior que o erro de medição. Se empatar, decidir pela qualidade do suporte a acessibilidade, navegação por controle e manutenção dos portes.


## Ensaio local no Windows

[Revisão 974a6c1](https://github.com/anomalyco/rune/tree/974a6c17c2a99c0d04e817ebe3fb7d29394bd37b) · [Resultados brutos](../evidencias/rune/rune-ab.json) · [Teste adaptado](../evidencias/rune/nv12.patch)

Windows x64, RTX 4070 SUPER, monitor 2880×1800 a 60 Hz, H.264 1080p60 sintético. Rune release Rust 1.99.1. Três rodadas de 180 quadros por cenário. Medianas dos percentis de quadro pronto até Present por execução, em ms. Descartes somados. Memória privada só do processo de UI, amostrada ao fim da reprodução. CPU por psutil em porcentagem de um núcleo. Os relógios de CPU do exemplo oficial retornam zero no Windows.

| Processo junto ao player | P50 | P95 | P99 | Descartes iniciais / posteriores | MiB privados | CPU |
|---|---:|---:|---:|---:|---:|---:|
| Nenhum | 0,091 | 0,114 | 6,328 | 50 / 1 | — | — |
| Launcher GPUI | 0,091 | 0,129 | 6,785 | 47 / 1 | 67,16 | 1,0% |
| HUD Rune a 60 fps | 0,092 | 0,119 | 6,758 | 44 / 0 | 149,03 | 0,5% |

O HUD é uma animação independente e o launcher está ocioso. Não se pode atribuir a diferença de memória ao framework isoladamente. O P95 chegou a 6,529 ms no player sozinho e 9,978 ms com GPUI. Amostra curta e variável, sem sensor, leitura de VRAM ou medição de consumo de GPU. A interface não recebeu os quadros do player. O ensaio não comprova vantagem de latência.

### Ponte de vídeo

O [descritor observado](../evidencias/rune/rune-probe.txt) foi NV12, array de 23, BindFlags 520, MiscFlags 0. A [ponte D3D11](https://github.com/anomalyco/rune/blob/974a6c17c2a99c0d04e817ebe3fb7d29394bd37b/crates/rune-media-surface/src/native_surface/windows/d3d11.rs) copia uma fatia para textura compartilhável e sinaliza uma fence. O [importador D3D12](https://github.com/anomalyco/rune/blob/974a6c17c2a99c0d04e817ebe3fb7d29394bd37b/crates/rune-media-surface/src/native_surface/windows.rs) copia o frame para armazenamento próprio no primeiro desenho. São duas etapas de cópia GPU previstas pelo código para essa rota. Não houve medição de tempo dessas cópias.

O teste original com marcadores saiu antecipadamente, confirmado pela variante estrita. O backend não anunciou TEXTURE_FORMAT_16BIT_NORM. Isolar NV12 inicialmente resultou em 0x80070057 ao criar o array. A variante com suporte de vídeo no dispositivo e BindFlags 520 passou com o marcador RUNE_NV12_BRIDGE_OK. Ela usa um array sintético de quatro fatias 16×16, seis envios, recorte e sincronização. P010 foi pulado. Não comprova fidelidade de cor, HDR ou integração de um stream real. Manter o vídeo no player nativo e a UI fora do caminho de apresentação.

### Reprodução

Usar checkout limpo da revisão indicada em target/rune-src, dist/local, SDK FFmpeg do projeto, Python com psutil, ffprobe e fixture runs/native/h264-60.ts gerada por ferramentas/native-test.py. O patch modifica somente testes no clone descartável. Aplicá-lo uma vez antes do script de preparação, que também compila a ponte de diagnóstico.

```powershell
git -C target/rune-src apply ../../evidencias/rune/nv12.patch
./ferramentas/rune-preparar.ps1
Push-Location target/rune-src
cargo build --locked --release -p rune --example overlay_hud_cost
cargo test --locked --release -p rune-media-surface --lib d3d11_shared_texture_and_frame_bridge_nv12_p010_slices -- --nocapture
Pop-Location
python ferramentas/rune-ab.py probe
python ferramentas/rune-ab.py
```

Exigir o marcador NV12 na saída. O arquivo runs/rune-ab.json é substituído a cada ensaio.
Veja a [comparação posterior com interfaces equivalentes e transmissão real](15-rune-integrado.md).
