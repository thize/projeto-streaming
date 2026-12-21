# Projeto de streaming de jogos e desktop remoto

[Continuar no Windows · contexto, comandos e prompt](CONTINUAR-WINDOWS.md)

**Protótipo 0.2.0 · Windows, macOS, CLI Linux ARM64 e clientes móveis · homologação pendente**

[Guia de uso no Mac, iPhone, iPad e Android](docs/27-mobile.md) · [Resultados no Mac](docs/28-validacao-local.md) · [Resultados no Windows](docs/31-validacao-windows.md) · [Evidências](evidencias/local-mobile)

No Mac abra `target/Stream.app` após compilar. Para receber a tela no celular, clique em **Compartilhar este Mac**, selecione o endereço privado e confirme o pedido após comparar o código. A transmissão começa desativada. O perfil padrão permite apenas ver a tela.

[Painel de tarefas](roadmap.html) · [Player](docs/20-player.md) · [LAN](docs/21-lan.md) · [Rede](docs/22-rede.md) · [Windows](docs/23-windows.md) · [macOS](docs/24-macos.md) · [WebRTC](docs/25-web.md)

[Linux ARM64 e testes no Mac](docs/29-linux.md) · [Entrega e limitações](docs/26-entrega.md) · [Fontes para macOS](dist/stream-0.2.0-macos-source.zip) · [Pacote Windows x64](dist/stream-0.2.0-desktop-windows-x64.zip) · [Medições anteriores de 60 Hz](docs/19-estado.md)

O pacote contém os binários próprios, os guias e os scripts de campo. Para o player nativo e a captura instale as dependências do FFmpeg descritas no guia. Confira binarios.json na pasta extraída. A coluna de implementação no painel distingue o código entregue dos ensaios de campo pendentes.

[Ordem de implementação](docs/07-roadmap.md) — M0 → M1 → M2 → M3 → M4 → M5A → M7 → M6A → M8 → M5B → M6B. M9 permanece opcional.

O produto conecta um computador que executa jogos ou aplicativos a um cliente desktop, celular, tablet, TV ou navegador. A prioridade é preservar a resposta aos comandos durante uma sessão longa, com poucos travamentos e baixo consumo de CPU, GPU, memória e energia. Uma sessão local deve funcionar sem conta central e sem acesso à internet.

Esta pasta é o ponto de partida de um monorepo independente. O nome é provisório. A implementação começa do zero, sem dependências de caminho para Artemis, Apollo ou a PoC. Os marcos organizam a verificação de uma arquitetura completa. Não são etapas de migração dos forks antigos.

## Conectar ao Windows com o mouse

Use o launcher e o cliente atualizados juntos. O ZIP 0.2.0 original usa convites de visualização.

1. Abra `launcher.exe` no Windows e deixe-o aberto. No Mac, abra `Stream.app`. Se o PC não aparecer na rede local, digite o IPv4 do Windows no Mac. No Windows, **Trocar rede** alterna o endereço anunciado.
2. Clique em **Conectar**. Na primeira conexão, confira os seis números nas duas telas e, se coincidirem, escolha **Autorizar controle completo** no PC. **Tela e mouse** limita o acesso ao ponteiro e aos botões esquerdo e direito. **Só visualizar** gera um convite temporário separado.
3. Se já tinha pareado para usar só o mouse, abra **Gerenciar acessos** no Windows, revogue `desktop-mouse` e conecte outra vez para escolher a nova permissão. O acesso salvo continua válido nas próximas conexões. O launcher aceita um cliente pareado por vez. **Pausar acesso** encerra a sessão e bloqueia a conexão até reativar ou reabrir o launcher.

### Controle completo

Com a janela do player em foco, use o teclado físico, as setas, as teclas de função, o teclado numérico e modificadores. O Windows aplica o layout configurado nele. No Mac, Option equivale a Alt e Command equivale à tecla Windows. Para copiar e colar no PC, use Ctrl+C e Ctrl+V. Esc vai para a aplicação remota. No perfil restrito, Esc continua fechando o player.

| Ação | Atalho local |
| --- | --- |
| Encerrar o player | Ctrl+Alt+Shift+Q |
| Alternar entre ponteiro absoluto e movimento relativo para jogos | Ctrl+Alt+Shift+M |
| Minimizar | Ctrl+Alt+Shift+D |
| Silenciar ou reativar o microfone autorizado | Ctrl+Alt+Shift+F8 |
| Tela cheia no Mac | Ctrl+Alt+Shift+F |
| Pausar ou retomar teclado, mouse e controles no Mac | Ctrl+Alt+Shift+Z |

No Mac, o menu **Enviar ao Windows** inclui Iniciar, Alt+Tab, Win+Tab, Win+D, Win+R, Gerenciador de Tarefas e outros atalhos. No cliente Windows, use Ctrl+Alt+Shift com 1 a 6 para essas primeiras seis ações na mesma ordem. Alguns atalhos ficam reservados pelo sistema local. Ctrl+Alt+Del, a área de trabalho segura e janelas elevadas não têm suporte garantido.

O mouse inclui arrasto, botão central, dois botões laterais e rolagem vertical e horizontal. O player solta os comandos ao perder o foco. No Mac, clique dentro da imagem, fora das faixas pretas.

Para até quatro controles do tipo Xbox, conecte-os ao cliente e use um host com ViGEmBus já instalado. No pacote de periféricos, use Preparar.cmd para instalar o barramento opcional. O cliente Mac oferece controles e vibração nas opções de conexão. Os botões, direcionais, gatilhos e analógicos são enviados como controle Xbox 360 virtual. A vibração depende do hardware. No Mac, os motores são aproximados por intensidade e textura tátil.

A descoberta usa broadcast IPv4 e UDP 4344. A sessão usa UDP 4343. Confira a permissão de rede local. No Windows, mantenha o FFmpeg no PATH e os auxiliares na pasta native. O host rápido usa H.264 NVENC. O cliente Windows exige as DLLs do FFmpeg indicadas no GUIA.md.

### Configurar dispositivos

Para preparar o Windows x64, siga [o guia de instalação e testes](windows/setup/CONTINUAR.md).

No Windows, abra **Configurar dispositivos** antes de conectar. Isso pausa o acesso. Use **Aplicar e ativar acesso** depois de escolher as permissões. No Mac, habilite somente as opções que pretende usar na próxima conexão.

| Opção | Comportamento |
| --- | --- |
| Texto | Copia novas alterações de texto simples em ambos os sentidos, até 16 KiB por vez. O conteúdo substitui o texto local e pode incluir senhas. |
| Som do PC | Ative o envio no Windows e a reprodução no Mac. |
| Microfone | Escolha a saída de reprodução no Windows. Para receber a voz em outro aplicativo como entrada, use um cabo de áudio virtual já configurado. |
| Webcam | Escolha a prévia no launcher (160 × 90) ou a publicação via OBS Virtual Camera (640 × 360). Autorize o mesmo modo no Windows e no Mac. |
| Tela | Selecione uma saída física ou virtual já instalada e ativa. No Mac, a opção de exigir seleção evita conectar sem uma escolha explícita no PC. |

## Convite temporário para visualização

1. Abra o launcher nas duas máquinas. No Windows use launcher.exe na pasta extraída. No Mac compile como descrito no [guia macOS](docs/24-macos.md) e abra target/release/launcher.
2. No host confira o endereço em Este PC. Use Trocar rede para alternar entre endereços privados detectados, inclusive Tailscale quando disponível. 127.0.0.1 funciona apenas no próprio computador. Feche antes uma demonstração antiga na porta UDP 4343.
3. Escolha Demo para vídeo e áudio sintéticos ou Só visualizar e confirme para transmitir a tela inteira em modo de visualização. Mantenha a janela do host aberta.
4. Clique em Copiar convite e transfira o texto completo por um canal privado ao outro dispositivo. Quem tiver esse convite poderá assistir. A validade é de dois minutos e ele permite uma conexão. Copiar ID copia apenas o endereço.
5. No cliente copie o convite recebido e clique em Colar convite. Pare na janela do host com Parar transmissão. Uma nova sessão rápida precisa de um novo convite.

O convite reúne endereço e credencial e não é um PIN. O fluxo de pareamento permanente por agente continua disponível no [guia LAN](docs/21-lan.md).

## Executar o protótipo

[Guia de execução](docs/13-execucao-v2.md) · [Validação até M5A e M7](docs/14-validacao-v2.md) · [Rune e GPUI](docs/12-rune.md)

Após extrair o pacote Windows em uma pasta nova, com FFmpeg instalado, execute `.\stream.exe check` nessa pasta no PowerShell para o teste local sem captura de tela.

## Por onde começar

1. Abra o [painel local](roadmap.html) para filtrar entregas por marco, área ou prioridade. O [backlog em Markdown](docs/08-backlog.md) tem os mesmos itens, dependências e critérios de aceite.
2. Consulte o [escopo](docs/01-produto.md) e a [arquitetura planejada](docs/02-arquitetura.md). O protótipo usa QUIC e processos externos para mídia.
3. Use o [roadmap](docs/07-roadmap.md) para ordenar o trabalho. Antes de investir nos demais clientes, prove a sessão Windows entre **dois PCs** com comando de volta ao host, vídeo, som e medição.
4. Promova uma versão somente para os dispositivos que passaram nos [ensaios](docs/06-validacao.md) e na [lista de lançamento](docs/09-operacao.md).

## Arquitetura planejada

| Área | Escolha | Consequência prática |
|---|---|---|
| Núcleo | Rust, Cargo, Tokio no controle, threads dedicadas na mídia | Cliente e host compartilham contratos, telemetria e lógica de rede |
| Host | Serviço independente e agente de sessão | Encerrar a interface não interrompe o jogo |
| Desktop | GPUI para menus, player independente | Launcher pode sair durante o streaming |
| Mobile e TV | Kotlin e Compose em Android, Swift e SwiftUI em Apple | Compartilhar estado no Rust e usar superfícies nativas para vídeo |
| Navegador e TVs de fabricantes | HTML, CSS, TypeScript e WebRTC | Acesso por link e QR condicionado às capacidades do aparelho |
| Vídeo | FFmpeg e APIs nativas, H.264, HEVC e AV1 | D3D11VA e DXGI são a referência inicial no Windows |
| Som | libopus, 48 kHz, 5 ms para jogo, mono de 10 ms para voz | Microfone bidirecional com permissão e indicação de uso |
| Transporte | RTP/UDP protegido e WebRTC | Medir o custo de manter duas implementações antes de congelar o protocolo |

## Especificações

| Documento | Pergunta respondida |
|---|---|
| [01 · Produto](docs/01-produto.md) | O que uma pessoa consegue fazer e em qual edição? |
| [02 · Arquitetura](docs/02-arquitetura.md) | Quais processos, módulos, contratos e dados implementar? |
| [03 · Sessão, rede e comandos](docs/03-sessao-rede.md) | Como parear, negociar, transmitir, adaptar e reconectar? |
| [04 · Vídeo, áudio e dispositivos](docs/04-midia.md) | Onde ficam os buffers e como recuperar falhas? |
| [05 · Plataformas](docs/05-plataformas.md) | O que cada sistema exige e como aceitar cada porte? |
| [06 · Validação](docs/06-validacao.md) | Como demonstrar desempenho, qualidade e estabilidade? |
| [07 · Roadmap](docs/07-roadmap.md) | Qual é a sequência, o esforço e o caminho crítico? |
| [08 · Backlog](docs/08-backlog.md) | Qual tarefa pode começar e que evidência encerra cada item? |
| [09 · Operação e riscos](docs/09-operacao.md) | Como compilar, distribuir, atualizar, reverter e dar suporte? |

## Limite das evidências

Os protótipos anteriores foram executados no Windows, em Ryzen 7 5700X3D e RTX 4070 SUPER, com saída virtual de 60 Hz. São evidências para escolher tecnologias. Ainda não há teste físico de comando até pixel, ensaio em WAN, comparação ponta a ponta entre os produtos ou homologação mobile. Toda meta numérica aqui é inicial, salvo quando indicada como medição.

O painel é local e não envia dados. A versão de referência das tarefas fica em [planejamento.json](planejamento.json). Para atualizar as tarefas e reconstruir o painel e o backlog, execute `node ferramentas/gerar.mjs` nesta pasta. O script valida IDs, dependências e ciclos antes de gravar os dois arquivos derivados.

[Perfil de baixa latência do Windows e resultados A/B](docs/16-latencia.md)

[Comparação RAU1 e RAW1 e rastreamento por quadro](docs/17-raw1.md)

[Integração do motor D3D11 com NVIDIA NVENC e comparação com RAU1/RAW1](docs/18-engine.md)

