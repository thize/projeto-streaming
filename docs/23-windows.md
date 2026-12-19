# M4 · Windows

## Vídeo e tela

Escolha o encoder com STREAM_ENCODER. Use ferramentas/auto-encoder.py --size 1920x1080 --fps 60 --codec h264 --refresh na árvore de desenvolvimento. O teste mede o tempo de codificação em material sintético, armazena a configuração e rejeita o backend que excede o orçamento de P99. O arquivo evidencias/m4/matrix.json contém cada percentil.

| Fonte sintética | H.264 NVENC | HEVC NVENC | AV1 NVENC |
|---|---|---|---|
| 1080p60, 120 e 144 | passou | passou | passou |
| 2160p60 | passou | passou | passou |
| 2160p120 e 144 | reprovado | reprovado | reprovado |

A RTX 4070 SUPER passou em 12 de 18 casos. Não se mediram tela física em alta frequência, precisão de cor, VRR, HDR real, duração de uma partida ou custo no jogo. AMF e QSV aguardam as GPUs correspondentes.

No cliente defina STREAM_ACCEPT=hevc,av1,10bit conforme suporte. No host STREAM_10BIT=1 solicita P010. Converter uma origem SDR de oito bits para P010 não recupera precisão. Para uma origem de fato PQ use STREAM_SOURCE_PQ=1 na captura desktop. A conversão para SDR envolve memória do sistema e CPU.

Liste saídas existentes com stream displays. Para uma sessão real use STREAM_DISPLAY_KEY e STREAM_DISPLAY_MODE (por exemplo 3440x1440@144) somente se o modo estiver disponível. Teste restauração ao sair e mudanças manuais durante a sessão. Após falha abrupta use stream restore-display CHAVE. STREAM_PRIVATE_WINDOW=1 restringe a captura à janela escolhida. A tela física permanece visível. A aplicação não instala driver de monitor virtual.

## Periféricos

dispositivos.ps1 faz inventário e valida assinatura e SHA-256 com -Package e -ExpectedSha256. A instalação e remoção de drivers são externas. Use teclado e mouse se não houver barramento de controle. Com STREAM_PEN=1 nas duas pontas, STREAM_MOUSE=absolute no cliente e autorização de entrada no host, a sessão pode transportar pressão e inclinação. O touchpad comum continua funcionando como mouse. O modo de dois contatos e os sensores de controle são opcionais e dependem do dispositivo.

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

Use STREAM_MOUSE=relative ou absolute no cliente. Para dois contatos independentes habilite STREAM_TOUCH=1 no cliente e no host. O host requer o perfil play ou voice, STREAM_INPUT=1 e STREAM_GAME_PID válido. A sessão transmite posições normalizadas e pressão. Perder o foco envia três estados neutros e o host também aplica um limite de 120 ms para expiração. A caneta mantém seu próprio canal lógico.

O giroscópio e o touchpad de um gamepad usam uma dependência opcional. Instale a biblioteca oficial x64 SDL3.dll em native junto de stream_video.dll. A biblioteca não acompanha o ZIP. STREAM_GYRO=1 transforma a rotação em movimento relativo do mouse. STREAM_TOUCHPAD=1 com toque habilitado usa os dois contatos do primeiro controle SDL em vez da tela de toque. Desative estas opções para não carregar SDL3. A rotação é convertida localmente e os dados brutos de IMU não são enviados. Consulte as interfaces [de sensores](https://wiki.libsdl.org/SDL3/SDL_GetGamepadSensorData) e [de toque](https://wiki.libsdl.org/SDL3/SDL_GetGamepadTouchpadFinger). A validação automatizada simulou o sensor e os contatos sem injetar eventos em aplicativos.

## Permissões do host

Abra Acessos ou pressione P no launcher deste computador. Selecione com as setas e use X para solicitar revogação e Enter para confirmar. Para cancelar, pressione X de novo. No controle use Y para abrir, direcional para selecionar, X para solicitar ou cancelar, A para confirmar e B para voltar. A interface lê somente ID, perfil e revisão pública do certificado. Uma confirmação antiga não remove um novo pareamento com o mesmo nome. A criação de novos convites permanece no agente.
