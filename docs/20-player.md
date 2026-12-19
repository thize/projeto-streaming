# 20 · M1 no Windows

O player usa o adaptador stream_video.dll com FFmpeg, D3D11VA e apresentação DXGI. A interface GPUI permanece em outro processo. A DLL precisa das dependências externas descritas no guia de execução.

## Diagnóstico local

No PowerShell, antes de iniciar o cliente, ative somente os recursos desejados.

~~~powershell
$env:STREAM_NATIVE='1'
$env:STREAM_LISTEN='1'
$env:STREAM_OVERLAY='1'
$env:STREAM_REPORT_DIR=(New-Item -ItemType Directory -Force ./relatorios).FullName
./launcher.exe 127.0.0.1:4343
~~~

A janela de diagnóstico mostra FPS, tempo do último quadro desde a saída do decoder até o retorno de Present, descartes por substituição e timeouts de DXGI. Para receber somente os histogramas no stderr, remova STREAM_OVERLAY e ative STREAM_METRICS=1. Um timeout não implica, por si só, perda de quadro. Ocultação também é contabilizada separadamente.

Os seis histogramas têm limites superiores inclusivos em microssegundos. Medem o envio do pacote até obter uma superfície, espera na fila, espera por uma vaga no DXGI, submissão ao processador de vídeo, chamada de Present e intervalo entre superfície pronta e retorno de Present. A espera por vaga pode se sobrepor ao decode. Esses tempos de CPU não medem o fim da execução na GPU nem o instante de emissão de luz.

STREAM_REPORT_DIR aponta para uma pasta local existente. Cada execução cria um arquivo por componente com fase, versão, duração e estado. Um encerramento abrupto pode deixar o estado incomplete. A saída normal registra ok, e o retorno por erro registra failed. O exportador não inclui convite, IP, conteúdo multimídia, caminho de arquivos ou textos de erro livres.

## Áudio e recuperação

Opus envia blocos de 240 amostras por canal a 48 kHz. A saída usa estéreo Float32. O callback do dispositivo conta as amostras de saída, inclusive silêncio, e consome um anel de seis blocos. Se o produtor ultrapassa a capacidade, substitui o bloco mais antigo. Depois de uma falta, a fila acumula ao menos três blocos antes da retomada. O contador de faltas mede ocorrências, e silent_frames contabiliza amostras estéreo faltantes depois da partida.

A saída padrão é consultada fora do callback. O retorno do microfone permanece no dispositivo explicitamente selecionado. A troca automática por nome não distingue dois dispositivos com o mesmo nome. A identificação de uma saída explícita ambígua falha.

## Ensaios locais

Use Python com psutil e FFmpeg/ffprobe no PATH. Defina M1_DIR para a pasta que contém stream.exe e native com as DLLs. Execute na raiz do projeto.

~~~powershell
$env:M1_DIR='target/m1-av'
python -B ferramentas/m1-failure.py
'quit' | & "$env:M1_DIR/stream.exe" audio-test
$env:M1_OUTPUTS='0,1'
python -B ferramentas/m1-av.py
python -B ferramentas/m1-video.py 1801
~~~

Escolha índices distintos da lista de saídas compatíveis. O teste gera 15 pulsos curtos a baixa amplitude e um quadrado branco na janela sintética. Não altera o volume, não troca a saída global e não captura áudio do computador. Um observador externo lê apenas o centro da janela de teste quando ela está visível. A referência sonora é a estimativa WASAPI fornecida pelo CPAL para o primeiro sinal decodificado, com o deslocamento dentro do buffer. A comparação usa o mesmo relógio QPC. Alto-falantes, Bluetooth e painel podem acrescentar atrasos físicos. O teste faz duas trocas dentro do próprio aplicativo, sem desconectar hardware.

O ensaio de 1.801 segundos é independente do ensaio de áudio. Usa um clipe H.264 pré-gerado de dois segundos repetido a 60 fps, com o player nativo e overlay. A memória é do processo de reprodução. Não há tráfego de rede, encoder externo durante a reprodução ou sessão de jogo neste ensaio.

## Resultado local

O [ensaio contínuo](../evidencias/m1/video-1801/report.json) durou 1.801 s em Windows 11 com RTX 4070 SUPER, D3D11VA NV12 em 1920×1080 e compositor a 60,00024 Hz. O monitor ativo era virtual, 2880×1800. Dos 108.060 quadros decodificados, 108.022 foram apresentados. Houve 2 substituições na abertura e 36 posteriores, ou 0,0352% no total. Nenhum timeout DXGI e nenhuma indicação de oclusão. Pico de memória residente de 82,55 MiB e privada de 173,56 MiB. A média foi 59,979 fps. O intervalo da superfície pronta ao retorno de Present ficou em 14,070 ms de mediana e 14,661 ms de P95 na janela final de até 60 mil apresentações. Os histogramas cobrem todo o processo. Houve compilações e outros testes concorrentes. Esta série usa a DLL instrumentada de M1 e o executável de reprodução anterior às mudanças de áudio. Os hashes identificam os binários efetivamente usados.

[Memória por segundo](../evidencias/m1/video-1801/memory.csv) · [Log](../evidencias/m1/video-1801/video.log) · [Falhas](../evidencias/m1/failures.json)

No [teste de áudio de distribuição](../evidencias/m1/av/report.json), a saída alternou entre VB-Audio Virtual Cable e Realtek, voltando ao primeiro endpoint. Foram 15 pulsos de Opus. Desvio absoluto P50 de 21,552 ms e P95 de 34,017 ms, zero faltas e zero descartes. Ao usar temporizador na [primeira tentativa](../evidencias/m1/av/timer-baseline.json), o P95 foi 41,048 ms com 12 faltas. A [rodada com três blocos](../evidencias/m1/av/prime3.json) ainda teve 21 faltas. A última usou o sinal de consumo do dispositivo e reposição para quatro blocos. Nenhuma dessas tentativas mede latência física ou substitui uma partida em rede.

## Abertura do player

No Windows, o launcher seleciona a via nativa quando o adaptador e as DLLs necessárias estão presentes na pasta native. No Mac verifica a existência de metal-player. A opção explícita STREAM_NATIVE continua tendo prioridade. Na linha de comando use STREAM_NATIVE=1 para o player nativo. O Windows inicializa o dispositivo D3D11VA antes da leitura do fluxo e aguarda sua confirmação antes de iniciar a captura. Use STREAM_WAIT_VIDEO=0 para desligar o sinal e STREAM_FULL_PROBE=1 para restaurar a sondagem longa de MPEG-TS. Atualize stream.exe e stream_video.dll juntos.

Na fonte sintética o valor zero de readrate_initial_burst provocou envio acelerado de cerca de meio segundo de vídeo na versão testada do FFmpeg. O valor explícito de 0,001 s regularizou o envio. Esse ajuste afeta a demo. Não representa ganho medido na captura de um jogo real.
