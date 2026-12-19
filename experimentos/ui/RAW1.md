# Perfil RAW1 experimental para Windows x64

Use ambos os programas desta versão em rede privada de confiança. O launcher segue em GPUI. O teste usa os comandos abaixo. A interface com vídeo embutido é uma bancada separada. Os programas não são assinados.

A pasta native precisa de capture.exe e stream_video.dll do pacote e das DLLs da distribuição FFmpeg 9.1 full shared x64 indicada em GUIA.md, incluindo avfilter, avcodec, avformat e avutil com as respectivas dependências. Copie todas as DLLs do diretório bin do SDK para native. A compilação usa libavfilter e libavcodec diretamente no processo isolado capture.exe. Não há processo ffmpeg.exe nessa rota. Ela ainda depende das bibliotecas do FFmpeg.

No host, abra um PowerShell novo na pasta extraída. Selecione apenas uma janela que você autorizou transmitir.

~~~powershell
$env:STREAM_RAW='1'
$env:STREAM_RELIABLE='1'
$env:STREAM_ENCODER='h264_nvenc'
$env:STREAM_FPS='60'
$env:STREAM_KBPS='6000'
$env:STREAM_HWND=Read-Host 'HWND decimal da janela'
.\stream.exe host window 127.0.0.1:4343
~~~

Em um segundo terminal no mesmo computador, inicie o cliente e cole o convite temporário privado.

~~~powershell
$env:STREAM_NATIVE='1'
.\stream.exe play 127.0.0.1:4343
~~~

A troca para hevc_nvenc ou av1_nvenc exige hardware compatível em ambas as pontas. Use janela SDR de tamanho fixo. O modo de captura não inclui áudio multiplexado. O cliente precisa aceitar RAW1. Não aplique o perfil a uma versão antiga. O receptor limita cada unidade comprimida a 8 MiB e encerra em caso de pacote inválido ou truncado.

Para voltar ao RAU1, defina STREAM_RAW=0 e STREAM_LOW_DELAY=1 no host, mantendo H.264, 60 fps e STREAM_RELIABLE=1. Reinicie a sessão. Sem as variáveis de ativação o comportamento anterior continua disponível.

Os modos de experimento STREAM_TEARING=1 e STREAM_DXGI_WAIT=0 não são requisitos do perfil. O primeiro pode provocar rasgos na imagem. A captura de monitor via desktop captura a saída completa e não foi homologada. Não publique a porta na internet.

