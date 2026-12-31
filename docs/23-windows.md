# M4 · Windows

## Bandeja do sistema

Ao abrir o Stream, o ícone aparece na área de notificação. O **X** e **Alt+F4** da janela principal ocultam o painel e mantêm o host e as conexões ativos. Clique no ícone ou abra o mesmo atalho para voltar. Se o ícone ficar atrás da seta, arraste-o para perto do relógio.

Clique com o botão direito para abrir **Configurações**, alterar **Iniciar com o Windows** ou escolher **Sair do Stream** antes de atualizar. Com o início automático ativo, o Stream abre direto na bandeja ao entrar no Windows. Para uma cópia portátil, ative essa opção na pasta definitiva e desmarque antes de mover ou apagar a pasta.

## Instalação por usuário

A entrega para Windows é um único arquivo, `Stream-Setup-x64.exe`. Ele registra o Stream em **Aplicativos instalados** e no menu Iniciar, mostra o que falta no computador e instala o que for marcado, como descrito no [guia de instalação](../windows/setup/CONTINUAR.md). A opção **Abrir o Stream ao entrar no Windows** vem marcada na primeira instalação. O instalador e a bandeja usam o mesmo atalho de inicialização. Ele executa `Iniciar.cmd --tray` com a detecção do codificador de vídeo.

O destino é `%LOCALAPPDATA%\Programs\Stream`. Para trocar de versão, abra o instalador novo. A desinstalação remove os arquivos do programa, o FFmpeg baixado e os atalhos, preservando configurações e backups pessoais. Os drivers e o OBS continuam instalados.

Para automatizar, use `/VERYSILENT /NORESTART` e `/DEPS=monitor,audio,camera,xbox`. O VB-CABLE abre a janela própria, mesmo assim.

### Gerar o instalador

O workflow [windows-installer](../.github/workflows/windows-installer.yml) compila, instala num Windows limpo e publica o instalador como artefato. Numa tag `v<versão>` ele anexa o arquivo a uma release em rascunho.

Para gerar no seu computador, com Visual Studio, Inno Setup 6 e o SDK do FFmpeg, execute num Developer PowerShell x64 a partir da raiz do projeto.

~~~powershell
cmd /c windows\build.cmd
cargo build --locked --profile distribution --features ui
./ferramentas/pacote.ps1
~~~

O resultado fica em `dist/local/Stream-Setup-x64.exe`. A lista de arquivos está em [Stream.iss](../windows/setup/Stream.iss). Os endereços e os SHA-256 dos downloads estão em [pacotes.txt](../windows/setup/pacotes.txt). Mantenha a lista de DLLs do FFmpeg alinhada entre o `Stream.iss` e o `Preparar.ps1`.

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
| Mostrar ou esconder as estatísticas, com o modo do mouse em uso (Desktop ou Jogo) e o perfil | Ctrl+Alt+Shift+O |
| Minimizar | Ctrl+Alt+Shift+D |
| Silenciar ou reativar o microfone autorizado | Ctrl+Alt+Shift+F8 |
| Tela cheia | Ctrl+Alt+Shift+X (ou Ctrl+Alt+Shift+F) |
| Alternar passagem de atalhos do sistema ao host (estilo Artemis: Nunca / Tela cheia / Sempre) | Ctrl+Alt+Shift+K |
| Pausar ou retomar teclado, mouse, controles e captura de atalhos (Windows e macOS) | Ctrl+Alt+Shift+Z |

Configure o modo inicial em **Config. → Cliente → Capturar atalhos do sistema (Artemis)** (**Nunca**, **Tela cheia** ou **Sempre**; padrão: **Tela cheia**, ou variável `STREAM_CAPTURE_SYS_KEYS=never|fullscreen|always`). No Windows, a captura usa um hook dedicado `WH_KEYBOARD_LL` (com filtro de AltGr ABNT2 e teclas ABNT2 `0x73`/`0x7e`). No macOS, usa `CGEventTap` (requer permissão de **Acessibilidade** para interceptar `Cmd+Tab`, Spotlight e outros atalhos globais).

No Mac, o menu **Enviar ao Windows** inclui Iniciar, Alt+Tab, Win+Tab, Win+D, Win+R, Gerenciador de Tarefas e outros atalhos, além do toggle **Passar atalhos do sistema ao host**. No cliente Windows, use Ctrl+Alt+Shift com 1 a 6 para essas primeiras seis ações na mesma ordem. Ctrl+Alt+Del, a área de trabalho segura e janelas elevadas não têm suporte garantido pelo sistema operacional.

O mouse inclui arrasto, botão central, dois botões laterais e rolagem vertical e horizontal. O player solta os comandos ao perder o foco. No Mac, clique dentro da imagem, fora das faixas pretas.

Para até quatro controles do tipo Xbox, conecte-os ao cliente e use um host com ViGEmBus já instalado. Para instalar o barramento opcional, abra o instalador e marque **Controle de videogame**. O cliente Mac oferece controles e vibração nas opções de conexão. Os botões, direcionais, gatilhos e analógicos são enviados como controle Xbox 360 virtual. A vibração depende do hardware. No Mac, os motores são aproximados por intensidade e textura tátil.

A descoberta usa broadcast IPv4 e UDP 4344. A sessão usa UDP 4343. Confira a permissão de rede local. No Windows, mantenha o FFmpeg no PATH e os auxiliares na pasta native. O host rápido usa H.264 NVENC. O cliente Windows exige as DLLs do FFmpeg indicadas no GUIA.md.

### Perfis rápidos

O launcher tem os mesmos perfis do [cliente do Mac](24-macos.md#perfis-rápidos): **Automático**, **Trabalho / Desktop** e **Jogos**, que não podem ser editados, e os que você criar. A única diferença é o **Automático**, que no Windows deixa o texto nítido desligado, porque o player pode precisar decodificar 4:4:4 pelo processador.

### Configurar dispositivos

Para preparar o Windows x64, siga [o guia de instalação e testes](../windows/setup/CONTINUAR.md).

No Windows, abra **Configurar dispositivos** antes de conectar. Isso pausa o acesso. Use **Aplicar e ativar acesso** depois de escolher as permissões. No Mac, habilite somente as opções que pretende usar na próxima conexão.

| Opção | Comportamento |
| --- | --- |
| Texto | Copia texto, imagens e um arquivo por vez em ambos os sentidos, até 3,9 MB. O conteúdo substitui o que estava copiado e pode incluir senhas. |
| Som do PC | Ative o envio no Windows e a reprodução no Mac. |
| Microfone | Escolha a saída de reprodução no Windows. Para receber a voz em outro aplicativo como entrada, use um cabo de áudio virtual já configurado. |
| Webcam | Escolha a prévia no launcher (160 × 90) ou a publicação via OBS Virtual Camera (640 × 360). Autorize o mesmo modo no Windows e no Mac. |
| Tela | Selecione uma saída física ou virtual já instalada e ativa. No Mac, a opção de exigir seleção evita conectar sem uma escolha explícita no PC. |

## Vídeo e tela

Escolha o encoder com STREAM_ENCODER. Use ferramentas/auto-encoder.py --size 1920x1080 --fps 60 --codec h264 --refresh na árvore de desenvolvimento. O teste mede o tempo de codificação em material sintético, armazena a configuração e rejeita o backend que excede o orçamento de P99. O arquivo evidencias/m4/matrix.json contém cada percentil.

| Fonte sintética | H.264 NVENC | HEVC NVENC | AV1 NVENC |
|---|---|---|---|
| 1080p60, 120 e 144 | passou | passou | passou |
| 2160p60 | passou | passou | passou |
| 2160p120 e 144 | reprovado | reprovado | reprovado |

A RTX 4070 SUPER passou em 12 de 18 casos. Não se mediram tela física em alta frequência, precisão de cor, VRR, HDR real, duração de uma partida ou custo no jogo. AMF e QSV aguardam as GPUs correspondentes.

No cliente defina STREAM_ACCEPT=hevc,av1,10bit conforme suporte. No host STREAM_10BIT=1 solicita P010. Converter uma origem SDR de oito bits para P010 não recupera precisão. Para uma origem de fato PQ use STREAM_SOURCE_PQ=1 na captura desktop. A conversão para SDR envolve memória do sistema e CPU.

Liste saídas existentes com stream displays. Para uma sessão real use STREAM_DISPLAY_KEY e STREAM_DISPLAY_MODE (por exemplo 3440x1440@144) somente se o modo estiver disponível. Teste restauração ao sair e mudanças manuais durante a sessão. Após falha abrupta use stream restore-display CHAVE. STREAM_PRIVATE_WINDOW=1 restringe a captura à janela escolhida. A tela física permanece visível. O assistente Preparar.cmd oferece a instalação do monitor virtual MttVDD.

## Periféricos

dispositivos.ps1 faz inventário e valida assinatura e SHA-256 com -Package e -ExpectedSha256. Para instalação e remoção consulte [o guia de periféricos](../windows/setup/CONTINUAR.md). Use teclado e mouse se não houver barramento de controle. Com STREAM_PEN=1 nas duas pontas, STREAM_MOUSE=absolute no cliente e autorização de entrada no host, a sessão pode transportar pressão e inclinação. O touchpad comum continua funcionando como mouse. O modo de dois contatos e os sensores de controle são opcionais e dependem do dispositivo.

Entradas e saídas Float32 de 16 a 192 kHz usam conversão linear quando necessário. A via de 48 kHz com canais idênticos evita a conversão. Para uso de alta fidelidade prefira 48 kHz. STREAM_SURROUND=1 solicita áudio multicanal. Confira 5.1 e 7.1 por canal, saída estéreo, Bluetooth e troca de dispositivo. No cliente há opções STREAM_AEC=1, STREAM_ECHO_DELAY_MS, STREAM_MIC_GAIN e STREAM_NOISE_GATE. Ajuste eco no ambiente real antes de habilitar por padrão.

## Biblioteca GPUI

Execute launcher.exe --library profiles.json. Exemplo de arquivo local

~~~json
[{"address":"127.0.0.1:4343","name":"Sala","favorite":true,"overlay":true,"listen":true}]
~~~

Os campos opcionais paired e mac guardam o identificador pareado e o endereço para Wake-on-LAN. Não coloque convites no perfil. Para descoberta local use STREAM_MDNS=1 no agente e stream discover IP_LOCAL no cliente. Teste navegação com teclado, mouse e controle e revogue a permissão de voz entre sessões.

## Seleção e privacidade

O campo dxgi de stream displays indica o índice de captura no adaptador padrão. O host cruza esse índice com a chave do monitor. Uma combinação divergente de STREAM_MONITOR e STREAM_DISPLAY_KEY impede a sessão. Se o modo RAW1 reencontrar outro monitor ao reiniciar, a captura termina. Selecionar outro adaptador ainda exige configurar o sistema. A saída em modo janela permanece na resolução negociada quando a janela muda de tamanho.

Para cobertura visual opcional, indique em STREAM_COVER_KEY a chave da tela física a cobrir. Na captura desktop use uma segunda saída previamente instalada para o vídeo. Na captura por janela ative STREAM_PRIVATE_WINDOW=1 e informe STREAM_HWND. Clique na cobertura ou pressione Ctrl+Alt+Shift+F10 para fechar e interromper a sessão. Falha no registro do atalho impede a cobertura. O processo fecha ao perder a conexão com o host ou ao detectar mudança de topologia. A cobertura é uma janela visual e pode ser sobreposta por avisos do sistema. Não protege uma estação desbloqueada contra acesso local.

O processo auxiliar detém a reserva de modo. A perda do pipe de controle inicia a restauração mesmo se o processo de streaming for encerrado abruptamente. Se ambos morrerem, use o diário com restore-display. O ensaio da prévia de 520×100 cobriu fechamento local e perda do pipe. O ensaio WGC redimensionou só a janela de teste, alternando 1080p e 720p, com duas solicitações de IDR e uma reconfiguração de bitrate fragmentada. O teste de restauração em monitor real continua pendente.

## Toque e movimento no Windows

Use STREAM_MOUSE=auto, relative ou absolute no cliente. Com auto, o mouse fica absoluto e só passa a relativo enquanto um programa no host prende o ponteiro. Para dois contatos independentes habilite STREAM_TOUCH=1 no cliente e no host. O host requer o perfil play ou voice, STREAM_INPUT=1 e STREAM_GAME_PID válido. A sessão transmite posições normalizadas e pressão. Perder o foco envia três estados neutros e o host também aplica um limite de 120 ms para expiração. A caneta mantém seu próprio canal lógico.

O giroscópio e o touchpad de um gamepad usam uma dependência opcional. Instale a biblioteca oficial x64 SDL3.dll em native junto de stream_video.dll. A biblioteca não acompanha o ZIP. STREAM_GYRO=1 transforma a rotação em movimento relativo do mouse. STREAM_TOUCHPAD=1 com toque habilitado usa os dois contatos do primeiro controle SDL em vez da tela de toque. Desative estas opções para não carregar SDL3. A rotação é convertida localmente e os dados brutos de IMU não são enviados. Consulte as interfaces [de sensores](https://wiki.libsdl.org/SDL3/SDL_GetGamepadSensorData) e [de toque](https://wiki.libsdl.org/SDL3/SDL_GetGamepadTouchpadFinger). A validação automatizada simulou o sensor e os contatos sem injetar eventos em aplicativos.

## Permissões do host

Abra Acessos ou pressione P no launcher deste computador. Selecione com as setas e use X para solicitar revogação e Enter para confirmar. Para cancelar, pressione X de novo. No controle use Y para abrir, direcional para selecionar, X para solicitar ou cancelar, A para confirmar e B para voltar. A interface lê somente ID, perfil e revisão pública do certificado. Uma confirmação antiga não remove um novo pareamento com o mesmo nome. A criação de novos convites permanece no agente.
