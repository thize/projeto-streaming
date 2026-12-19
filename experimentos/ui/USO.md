# Stream 0.2 · perfil experimental de baixa latência

O launcher continua em GPUI. Para este perfil, atualize host e cliente juntos. O modo normal permanece disponível. A rota rápida utiliza o identificador RAU1 dentro da sessão STR2 e não funciona com clientes antigos. Use somente em rede privada supervisionada. O pacote é de teste e não tem assinatura digital.

Siga GUIA.md para instalar os componentes FFmpeg necessários. O ZIP não inclui bibliotecas de terceiros. O player nativo requer as DLLs da mesma versão do SDK de compilação em native, ao lado de stream_video.dll. Não copie o adaptador antigo por cima do novo.

## Host Windows

O exemplo transmite uma janela autorizada por HWND, obtido na sessão local. Use um terminal PowerShell novo. Com o exemplo, a transmissão fica limitada a esta máquina.

~~~powershell
$env:STREAM_LOW_DELAY='1'
$env:STREAM_RELIABLE='1'
$env:STREAM_ENCODER='h264_nvenc'
$env:STREAM_FPS='60'
$env:STREAM_KBPS='6000'
$env:STREAM_HWND=Read-Host 'HWND decimal da janela de teste'
.\stream.exe host window 127.0.0.1:4343
~~~

## Cliente Windows

~~~powershell
$env:STREAM_NATIVE='1'
.\stream.exe play 127.0.0.1:4343
~~~

Forneça o convite privado quando solicitado. Não publique o convite. A integração de vídeo com barra usada na comparação é uma bancada, não faz parte do launcher distribuído.

## Limites e reversão

RAU1 é optativo. Exige Windows no host, fonte window ou desktop, NVENC H.264, 60 fps, 500 a 10.000 kbps, QUIC confiável e ausência da variável STREAM_AUDIO. A validação de desempenho utilizou window, 6.000 kbps e o player Windows nativo. Outros perfis seguem o caminho anterior. O áudio da interface nativa continua separado. O modo de demonstração não ativa RAU1.

Para reverter, encerre a sessão, configure $env:STREAM_LOW_DELAY='0' no host e reconecte. Para diagnóstico, $env:STREAM_FORCE_PARSER='1' no cliente reativa o parser convencional. Não é necessário trocar o driver ou alterar a configuração do Windows.

