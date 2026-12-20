# Saída Vulkan opcional no Linux

Para incluir o player no AppImage, use `linux/package.sh` com compilador C, pkg-config e os pacotes de desenvolvimento SDL3 (3.2 ou posterior), libavformat, libavcodec, libswscale, libswresample e libavutil. Mantenha as bibliotecas de execução e um driver Vulkan instalados no Linux de destino. Sem os pacotes de desenvolvimento, o empacotador mantém o player ffplay do sistema.

Use `STREAM_LINUX_PLAYER=vulkan STREAM_HW=0 ./Stream-aarch64.AppImage play IP:4343` ou passe as mesmas variáveis ao iniciar o launcher. O nome do AppImage depende da arquitetura. Pressione **F** para alternar a tela cheia e **Esc** para sair. Use `STREAM_LISTEN=0` para desativar a saída de áudio.

O AppRun seleciona o executável apenas para seus processos filhos. O log `renderer=vulkan display=x11 upload=cpu` identifica a API de apresentação, o sistema de janelas e o caminho de cópia. A decodificação é por software. O player converte cada quadro para RGBA na CPU, atualiza a textura SDL e preserva a proporção da imagem. A reprodução acompanha a chegada do fluxo ao vivo. O áudio passa pelo dispositivo padrão SDL, com fila limitada. Ainda falta medir sincronismo audiovisual em sessões prolongadas.

O ffplay do sistema continua como padrão e atende pedidos de aceleração VA-API ou CUDA. Ele também assume a reprodução se as bibliotecas faltarem ou se a janela ou o renderizador Vulkan não puderem ser criados antes da leitura da entrada. Uma falha posterior requer nova conexão.

## Ensaio em VM descartável

Com os artefatos de `linux/test-on-mac.sh` disponíveis, execute `python3 linux/test-vulkan.py` na raiz em um Mac Apple Silicon com FFmpeg, Zig e as ferramentas usadas no ensaio Linux. O script verifica os pacotes Debian ARM64 pelos SHA-256 em `linux/vulkan-deps.json` e descompacta os arquivos em `target/linux-vk`. A VM usa Xvfb, Vulkan por software via Lavapipe e áudio fictício. O teste lê pixels de uma cena sintética, mede quadros e amostras, verifica a preservação da entrada ao trocar de player e conecta o AppRun ao host de demonstração por loopback. O log fica em `target/linux-vk/vm.log`.

O ensaio não cobre Wayland, GPU física, importação DMA-BUF, saída de áudio física, GPUI ou Steam Deck.
