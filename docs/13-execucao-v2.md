# Stream 0.2.0 · Windows x64

A versão 0.2 mudou o protocolo para STR2. Atualize os dois lados juntos. Use uma rede privada de confiança com supervisão local. Os binários são de teste e não estão assinados. Não encaminhe portas para a internet.

## Primeiro teste

No diretório do programa, com FFmpeg e ffplay no PATH, execute em PowerShell os seguintes comandos.

~~~powershell
.\stream.exe check
.\stream.exe probe
.\stream.exe diagnose diagnostico.json
~~~

O primeiro faz uma transmissão local sintética sem janela. O segundo testa codificadores. O terceiro cria um relatório de simulação sem gravar endereços, credenciais ou conteúdo de mídia. Escolha um arquivo novo a cada exportação.

## Aplicativo Windows e transmissão

No host, execute o comando a seguir. Troque o IP de loopback pelo IP privado da interface local apenas para usar o segundo computador.

~~~powershell
$env:STREAM_SECONDS="25"
.\stream.exe host demo 127.0.0.1:4343
~~~

Em outro terminal, rode o cliente e cole o convite quando solicitado. Um convite dá acesso à sessão para quem o receber. Guarde-o em privado. Ele vale para uma única tentativa nos primeiros 120 segundos. Para o launcher GPUI, use launcher.exe com o mesmo endereço, mantendo o terminal disponível.

~~~powershell
$env:STREAM_NATIVE="1"
.\stream.exe play 127.0.0.1:4343
~~~

STREAM_NATIVE habilita o novo player SDR D3D11VA. O adaptador de vídeo usa DLLs compartilhadas do FFmpeg. A cópia local em dist/local/native já as contém. O instalador inclui a ponte stream_video.dll e baixa o FFmpeg durante a instalação. Numa cópia sem ele, coloque na subpasta native as DLLs da distribuição **FFmpeg 9.1 full shared x64** do [Gyan](https://www.gyan.dev/ffmpeg/builds/), incluindo avcodec-63.dll, avformat-63.dll e avutil-61.dll. O SHA-256 do arquivo 7z testado foi 6bc6f09cd4379ed914489728044c1e0115861a9d47f7a1c07d71b8bec02708d7. Para usar ffplay no lugar da ponte, deixe STREAM_NATIVE desativado.

O player nativo trabalha apenas com vídeo. Para som ao vivo, use o canal Opus separado. O tom sintético multiplexado só é audível no ffplay. Em modo nativo, Escape fecha a janela. A opção verify mantém o cliente sem janela e usa FFmpeg para verificar a decodificação.

| Opção | Comportamento |
|---|---|
| host window e STREAM_HWND | Identificador decimal da janela selecionada no Windows. O modo por nome STREAM_EXE pode ser ambíguo. |
| host desktop e STREAM_MONITOR | Compartilha o monitor inteiro, incluindo notificações. O índice padrão é 0. |
| STREAM_LIMIT | Limite em segundos para captura real Windows. Sem valor, dura até desconectar. |
| STREAM_ENCODER | h264_nvenc por padrão para captura Windows. Também há hevc_nvenc, av1_nvenc e libx264. AMF e QSV não foram aprovados nesta máquina. |
| STREAM_FPS e STREAM_KBPS | Taxa da fonte e bitrate de vídeo. Padrões de 60 e 6000. |
| STREAM_NVENC_DEFAULTS=1 | Reverte o ajuste de fila de saída do NVENC. |
| STREAM_VSYNC=1 | Present sincronizado no player nativo. STREAM_DXGI_WAIT=0 desativa a espera por vaga antes de escolher o quadro. |
| STREAM_RELIABLE=1 | Vídeo em fluxo QUIC confiável. Pode elevar o atraso sob perdas. O padrão usa datagramas, NACK e prazo de reparo. |
| STREAM_FEC | Nos datagramas, 0, 1 ou 2 paridades a cada cinco blocos, ou auto. O máximo adiciona cerca de 40% de bytes antes dos cabeçalhos. |
| STREAM_MAX_KBPS | Limite opcional do payload de vídeo, paridades e reparos. Não inclui áudio, controle nem cabeçalhos. Deixe folga acima do bitrate do encoder. |
| STREAM_LOOPBACK=1 e STREAM_LISTEN=1 | No host Windows e no cliente, respectivamente. Requer dispositivo padrão compatível com float32, 48 kHz e saída estéreo. Use fones. |
| STREAM_MIC=1 e STREAM_MIC_RETURN | Ativa o envio do microfone no cliente e seleciona por nome exato a saída no host. O cliente envia mesmo que o host descarte. Encerre para interromper. |
| STREAM_VIRTUAL_PAD=1 | Nos dois lados Windows. Exige ViGEmBus disponível no host e STREAM_GAME_PID igual ao PID do jogo em foco. Ative apenas em dois computadores diferentes. |
| STREAM_PAD=1 | No cliente, alternativa sem driver para o controle 0, mapeia para WASD, espaço, E, F e mouse relativo no host. Também requer STREAM_GAME_PID. |

As opções ficam no ambiente do terminal. Abra terminais novos para não herdar opções antigas. Sem configurar controles e microfone eles ficam desligados.

## Agente supervisionado

~~~powershell
.\stream.exe agent 127.0.0.1:4343 catalogo.json
~~~

O catálogo é opcional. Aceita somente programas locais mencionados no arquivo fornecido pelo operador. Não carregue catálogos recebidos de terceiros. Exemplo de formato para substituir pelo caminho do jogo local.

~~~json
{"jogo":{"program":"C:\\Jogos\\Jogo.exe","favorite":true,"allow_stop":false}}
~~~

No terminal do agente, list mostra a lista, start jogo e resume jogo reutilizam o processo que o agente iniciou. stop jogo só encerra um filho com allow_stop habilitado e pode descartar progresso. share demo, share window e share desktop criam uma sessão. revoke encerra o compartilhamento sem matar o jogo. quit encerra o agente. Não é um serviço instalado. A autorização é local, sem execução de programas fornecidos pelo par remoto.

## Sala web sob demanda

~~~powershell
.\stream.exe web 127.0.0.1:8787
~~~

Abra o endereço privado do host impresso no terminal, escolha a cena sintética ou uma fonte pelo seletor do navegador, crie um convite e abra o link de convidado em outra aba. Os segredos ficam no fragmento da URL e são removidos após a leitura. Cada convite vale 120 segundos e só pode ser trocado uma vez. A sala aceita até quatro convidados e a sessão de convidado expira após quatro horas. Feche o servidor para invalidar a sala.

O gateway serve apenas em loopback. Um QR com 127.0.0.1 aponta para o próprio dispositivo. Para outro aparelho é necessária uma origem HTTPS confiável que encaminhe ao gateway, com STREAM_ORIGIN configurada no host, sem barra final. STREAM_STUN é opcional e deve começar com stun:. Nenhum STUN externo é contactado por padrão. O cliente web usa outro navegador como fonte WebRTC e não abre sessões QUIC do host nativo.

O anfitrião pode conceder controle exclusivo da cena de teste e liberar compartilhamento de texto e arquivos com um participante por vez. O cursor da cena não controla o sistema operacional. Texto exige ação de cópia e arquivos exigem download manual após validação SHA-256. Limites de 2.048 caracteres e 4 MiB por arquivo. Não abra arquivos desconhecidos.

## Compilação a partir das fontes

~~~powershell
$env:_CL_="/Z7"
$env:CARGO_INCREMENTAL="0"
npm ci --prefix web --ignore-scripts
npm run build --prefix web
cargo test --locked --all-features -- --include-ignored
cargo clippy --locked --all-features --all-targets -- -D warnings
cargo build --locked --all-features --profile distribution
.\windows\build.cmd
.\ferramentas\validar.ps1 -Bin target/distribution/stream.exe
.\ferramentas\pacote.ps1
~~~

O build exige MSVC x64, Windows SDK, CMake, Rust 1.98.1, Node e o SDK compartilhado em target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared ou em STREAM_SDK. A ponte é opcional. O CI também prepara macOS com Homebrew, Xcode e o script macos/build.sh. Nesse sistema, STREAM_NATIVE=1 seleciona metal-player. O script usa assinatura ad hoc local quando STREAM_SIGN_IDENTITY não foi fornecida. Não há notarização.

