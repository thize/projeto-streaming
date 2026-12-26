# 05 · Entregas por plataforma

[Índice](../README.md) · [Validação](06-validacao.md)

O contrato de mídia é comum, mas captura, apresentação, input e empacotamento são adaptadores independentes. Cada build declara em runtime as capacidades disponíveis. A matriz abaixo é alvo de implementação. O mínimo de versão de SO será fixado usando os aparelhos de teste e a cadeia de build de cada plataforma.

## Computadores

| Alvo | Host | Player | Aceite adicional |
|---|---|---|---|
| Windows x64 | Serviço, agente, DXGI Desktop Duplication por monitor, WGC por janela, NVENC/AMF/QSV e fallback Media Foundation | GPUI, D3D11VA, DXGI, WASAPI e input de baixa latência | RTX, Radeon e Intel, máquina híbrida, DPI misto, mudança de monitor, UAC e perda de GPU. Não contornar telas protegidas |
| Linux | Portal PipeWire em Wayland, DMA-BUF quando negociado, X11 ou KMS quando disponíveis, VA-API e NVENC | GPUI, Vulkan, VA-API/NVDEC, PipeWire e entrada por APIs compatíveis com a sessão | Wayland e X11, permissão negada no portal, modificadores incompatíveis, fallback sem tela preta, reinstalação limpa |
| Steam Deck | Recursos de host Linux habilitados só onde permitidos | GPUI com foco por controle, Vulkan e perfil térmico | Modo desktop e Gamescope, suspensão e retomada, controles integrados, escala e autonomia |
| macOS | ScreenCaptureKit, VideoToolbox e permissões de captura e acessibilidade | GPUI, VideoToolbox, Metal e Core Audio | Apple Silicon, Retina, troca de display, concessão e revogação de permissões, pacote assinado. Intel somente após teste específico |

**Windows.** Começar sem driver personalizado e com um único monitor. Introduzir o adaptador de tela virtual e o controle virtual como componentes instaláveis e reversíveis. Priorizar a mesma GPU para captura e encode. GPU ocupada pelo jogo exige medir impacto no FPS local. D3D12VA permanece experimental até resolver falha HEVC 4K.

**Linux.** Gerar build de referência com dependências fixadas e testar AppImage em ambiente limpo. Não depender de bibliotecas encontradas apenas na máquina de desenvolvimento. Em sandbox e Wayland, solicitar acesso pelos mecanismos do ambiente gráfico. Sem permissão de input, oferecer visualização com diagnóstico. DRM/KMS fica condicionado a disponibilidade e autorização.

**macOS.** Criar pipeline Xcode em macOS. Isolar a ponte Swift ou Objective-C++ com retenção explícita das superfícies. Verificar que rotação de buffers e liberação ocorrem depois do trabalho da GPU. Revalidar permissões após atualização e retomada.

## Android, Android TV, Google TV e Fire OS

1. Criar módulos Kotlin compartilhados para sessão, catálogo, preferências e diagnóstico. Usar Compose para celular e UI de TV com foco e navegação próprios. Incluir manifesto, ícones e banner adequados para TV.
2. Gerar biblioteca Rust via NDK para arm64 e arquiteturas adicionais conforme necessidade verificada. Testar ABI e cancelamento em emulador. Reservar validação de desempenho para hardware real.
3. Ligar MediaCodec à SurfaceView. Consultar suporte de baixa latência e configurações reais do decoder. Tratar criação, redimensionamento e destruição da superfície separadamente do ciclo da conexão. Validar modo imersivo, orientação e retorno do background.
4. Ligar Oboe/AAudio, foco de áudio, mudança para fones e permissões do mic. Encerrar a captura em perda de permissão. Não manter microfone em background sem escolha e suporte explícitos.
5. Implementar toque relativo e absoluto, teclado, gamepads Bluetooth e USB, sensores e controles virtuais. No Android TV, garantir pareamento, início, overlay e saída sem mouse ou touchscreen.
6. Homologar celular de entrada e topo, tablet e TV com pouca RAM. Medir pelo menos 30 minutos por perfil térmico e uma sessão de oito horas por família. Testar Fire OS separadamente onde houver compatibilidade Android.

## iOS, iPadOS e tvOS

1. Compilar biblioteca Rust para dispositivos e simuladores. Empacotar com XCFramework ou equivalente, com testes de alinhamento, propriedade e cancelamento dos callbacks.
2. Compartilhar SwiftUI para catálogo e configurações. Rotas de foco, navegação por controle remoto e teclado têm comportamento específico em tvOS. Não depender de tela sensível ao toque.
3. Receber frames com VideoToolbox, manter superfícies nativas e usar Metal quando a composição exigir. Comparar caminho direto e composição com overlay. Tratar rotação e mudança de taxa.
4. Usar Core Audio, sessão de áudio, Game Controller, permissões de rede local e microfone quando suportado. Cobrir interrupções por chamada, AirPods, suspensão, mudança de rota e retomada.
5. Distribuir primeiro por canal de teste. Aceitar iPhone, iPad e Apple TV separadamente. Validar com gamepad físico, memória sob pressão, temperatura e suporte real de HDR.

## Navegador e Smart TVs

- Cliente HTML/CSS/TypeScript com WebRTC, sem framework pesado no caminho de vídeo. Sinalização autenticada por HTTPS. Começar com H.264 e Opus e negociar os demais codecs. Pedir ação do usuário para áudio ou tela cheia quando necessário.
- Testar navegador desktop e móvel, WebRTC stats, entrada por teclado, cursor local, compatibilidade com gamepad e comportamento de abas suspensas. Dados do navegador não são comparáveis diretamente a tempos de Present.
- Em Tizen e webOS, preparar uma página de diagnóstico da versão do motor, codecs negociados, resolução efetiva, acesso ao controle e buffer. O suporte de uma UI Flutter no fabricante não garante acesso a decodificação de baixa latência.
- Critério de decisão por modelo: se o cliente web sustenta o perfil e o controle, publicar o caminho web validado. Caso contrário, provar SDK específico e regras da loja. Se nenhum caminho atender, registrar incompatibilidade e recomendar cliente externo homologado.
- Em Raspberry Pi, tratar como alvo Linux ARM opcional. Provar decoder local, DRM/KMS e gamepad antes de oferecer pacote.

## Situação por plataforma

| Plataforma | Situação | Guia |
|---|---|---|
| Linux | Host e cliente em AppImage, testados em laboratório. Faltam placas AMD e Intel, telas físicas e Steam Deck | [29](29-linux.md) |
| Android TV, Google TV e Fire TV | Interface de controle remoto no APK do Android, testada em emulador | [33](33-android-tv.md) |
| Apple TV | Código no projeto do iOS, ainda sem compilação com o SDK da Apple | [34](34-apple-tv.md) |
| Samsung e LG | Página própria e cascos instaláveis, testados em navegadores e motores antigos | [32](32-tv-web.md) |
| Fire OS e Raspberry Pi | Avaliação por modelo | [35](35-fireos-raspberry.md) |

## Artefato de homologação

Uma linha por combinação de host, cliente, SO, driver, GPU, tela, API, codec, resolução, taxa, cor e rede. Estados permitidos: planejado, em ensaio, aprovado com limites, aprovado e reprovado. Anexar build, log sanitizado, duração, métricas, motivo e data. Emulador valida lógica e integração, nunca latência física, consumo ou HDR.
