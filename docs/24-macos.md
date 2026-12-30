# M5A · macOS 13 ou posterior

O ícone do Stream fica na barra de menus. O botão vermelho e **⌘W** fecham a janela e mantêm o host e as conexões ativos. Clique no Dock ou escolha **Abrir Stream** para voltar. O menu também dá acesso a **Configurações** (⌘,) e **Sair do Stream** (⌘Q).

**Iniciar com o macOS** vem desmarcado. Ative essa opção para abrir o Stream em segundo plano ao iniciar a sessão. Se o sistema pedir aprovação, clique de novo na opção para abrir os Ajustes do Sistema.

O arquivo stream-0.2.0-macos-source.zip contém o código e os arquivos web já compilados. Após instalar as dependências, na pasta stream execute sh macos/validate.sh para compilar, verificar assinaturas e testar loopback sem captura da tela. Para parear use ./stream agent IP_DO_MAC:4343 e os comandos pair e serve descritos no guia LAN. O serviço por named pipe é exclusivo do Windows.

No Apple Silicon, instale Xcode Command Line Tools, Rust e dependências de compilação (Homebrew ffmpeg, cmake, pkg-config, opus, Node). Na raiz do projeto execute

```sh
npm ci --prefix web --ignore-scripts
npm run build --prefix web
cargo test --locked --all-features
cargo build --locked --release --features ui
sh macos/build.sh
cd target/release
STREAM_SECONDS=5 ./stream check
```

O script verifica seis assinaturas locais. Para usar uma identidade do Mac exporte STREAM_SIGN_IDENTITY antes de executar. O padrão ad hoc serve para desenvolvimento local. Não há notarização ou distribuição de dependências do Homebrew. Recompile após mudar dependências. As credenciais pareadas usam Keychain pelo auxiliar peer-vault.

Use as instruções de pareamento de 21-lan.md. No host selecione desktop, STREAM_ENCODER=h264_videotoolbox, STREAM_MONITOR=0 (índice na ordem do displayID) e opcionalmente STREAM_LOOPBACK=1. Autorize a gravação de tela e áudio. ScreenCaptureKit usa as dimensões físicas do modo e transmite áudio estéreo a 48 kHz em blocos Opus de 5 ms. No cliente use STREAM_NATIVE=1 e STREAM_LISTEN=1. Permita o microfone apenas para voz. F8 alterna o envio e Esc fecha o player. STREAM_PAD=1 mapeia o primeiro controle para teclado e mouse. STREAM_MOUSE=relative ou absolute habilita WASD, espaço, E e F. Coordenadas absolutas se referem à tela principal. No host use o perfil play, STREAM_INPUT=1 e STREAM_GAME_PID do jogo em primeiro plano. Autorize Acessibilidade para game-input.

## Compartilhar este Mac

Em **Compartilhar este Mac**, o perfil **Rede limitada** usa altura máxima de 720p, 30 fps e alvo de vídeo de 1,5 Mbps. Use-o para reduzir o tráfego se a imagem acumular atraso. A troca vale para a próxima transmissão. O perfil automático permanece como primeira opção. Um teto de banda mais baixo pode reduzir a taxa efetiva.

No perfil **Automático**, o Mac solicita 60 fps e começa com uma meta de vídeo de até 12 Mbps. Duas amostras consecutivas com perdas ou fila persistente reduzem a meta em 20%, respeitando o piso. Após seis amostras estáveis, a meta sobe em passos de 10% do teto. O painel mostra o valor anterior, o novo e o motivo. O ajuste vale só para a sessão e preserva o perfil escolhido.

Em sessões individuais compatíveis com vídeo MPEG-TS por transporte confiável, o host pode anunciar a meta ao celular. Esse valor indica o que o host pediu ao codificador. A taxa recebida é medida separadamente no aparelho. O anúncio é opcional e não se aplica às salas.

No painel, abra **Permissões…** para consultar Gravação de Tela e Acessibilidade. O primeiro acesso permite transmitir a tela ou um aplicativo. O segundo é necessário para injetar comandos em primeiro plano. Cada botão leva à seção correspondente nos Ajustes do Sistema. A consulta não pede nem altera permissões. Antes de compartilhar conteúdo real, confira o monitor, o aplicativo e a opção de áudio. A demonstração sintética da sala funciona sem capturar a tela.

Abra `target/Stream.app` e escolha **Compartilhar este Mac**. O painel inicia o serviço somente por ação local. O modo padrão oferece visualização. Para controlar um aplicativo, selecione o processo antes de registrar e confira a permissão de Acessibilidade. O serviço anuncia o IP privado por Bonjour e responde à descoberta UDP. O painel mantém até oito vínculos revogáveis individualmente. Também oferece sessões de visualização por senha e seleção de tela, perfil, codec e saída de voz. A ação Parar preserva o vínculo. Consulte o [guia de uso](27-mobile.md) e os [resultados locais](28-validacao-local.md).

Os auxiliares de captura e controle ficam dentro do pacote. O teste com `STREAM_LIMIT` encerra a captura após o número indicado de segundos. O alvo mínimo declarado é macOS 13, mas as bibliotecas FFmpeg locais foram compiladas para macOS 27. Não há validação desta cópia em versões anteriores.

Durante o compartilhamento individual, o painel consulta o estado das permissões a cada meio segundo. Se a captura autorizada for revogada ou o controle perder Acessibilidade, o painel solicita o encerramento e informa qual autorização mudou. A detecção depende de o macOS refletir a revogação. No modo de visualização, a ausência de Acessibilidade não interrompe a imagem.

## Sala local

Em **Compartilhar este Mac**, use **Criar sala** para selecionar até quatro registros no mesmo endereço. Comece pela demonstração sintética. Há opções de imagem compartilhada e aplicativos independentes, com controle exclusivo apenas no modo compartilhado. Consulte o [guia das salas](27-mobile.md#salas-com-clientes-pareados) para os limites e modos experimentais.

## Cliente Stream.app

O script de compilação também gera `target/Stream.app`. Para a conexão automática, siga o [guia do launcher](23-windows.md#conectar-ao-windows-com-o-mouse). Para usar o agente antigo, marque **Convite manual** e cole o IPv4 do Windows sem porta e o código de pareamento com ⌘V. Pode colar a linha inteira iniciada por `pairing `. O cliente usa UDP 4343 e só tenta salvar o código nas Chaves após a confirmação do PC. Nas próximas conexões, deixe o código em branco para usar o pareamento salvo para aquele IP. Um código novo não substitui automaticamente uma entrada existente.

### Perfis rápidos

O cartão **Perfil rápido**, na aba **Cliente**, troca um grupo de ajustes de uma vez. Os três perfis prontos não podem ser editados:

| Perfil | Texto nítido (4:4:4) | Modo do mouse | Prioridade | Codec |
|---|---|---|---|---|
| Automático | Ligado | Automático | Imagem | Automático |
| Trabalho / Desktop | Ligado | Desktop | Imagem | Automático |
| Jogos | Desligado | Jogo | Menos atraso | O que você escolher |

O V-Sync fica desligado nos três. Esses ajustes aparecem travados em **Configurações**. Resolução, FPS, bitrate, áudio e os demais continuam livres e valem para todos os perfis prontos.

**Criar perfil** copia os ajustes de agora para um perfil seu, com o nome que você der. Nele tudo pode ser mudado e fica salvo só nele: tela, vídeo, áudio e entrada. A aba **Extras** e o overlay de estatísticas valem para todos. Dá para ter até 12 perfis, renomear e excluir. Trocar de perfil com uma sessão aberta vale na próxima conexão.

Na primeira abertura depois da atualização, os ajustes que você já usava viram o perfil pronto equivalente. Se nenhum combinar, eles são guardados em um perfil chamado **Meus ajustes**.

### Mouse no cliente do Mac

Em **Modo do mouse**, **Automático** é o padrão. O ponteiro sobre a imagem é o do próprio macOS, com a velocidade e a aceleração configuradas neste Mac, e o Windows recebe a posição dele. Quando um jogo no Windows esconde e prende o cursor, o Mac passa sozinho a enviar movimento relativo e volta ao ponteiro normal quando o jogo o solta. A troca automática depende de um host Windows que avise quando um programa prende o ponteiro. Com um host anterior, ou com outro Mac, a **Prioridade** do vídeo decide: **Menos atraso** envia movimento relativo, **Imagem** usa o ponteiro e `Ctrl+Alt+Shift+M` alterna.

**Desktop** e **Jogo** fixam um dos dois comportamentos. **Mouse sem aceleração do macOS** vale só enquanto um jogo controla o mouse. Em tela cheia, o macOS 13.2 ou posterior mantém o ponteiro preso à imagem. Em janela, ele entra e sai livre. Em versões anteriores o cliente redesenha o ponteiro, com atraso maior. Para ver qual está em uso, abra as estatísticas com `Ctrl+Alt+Shift+O`: a linha **Modo** mostra **Desktop** ou **Jogo** e se a escolha é automática ou fixa, e a linha **Perfil** mostra o perfil da sessão.

O ponteiro do Windows aparece com o tamanho do ponteiro do Mac, igual em janela e em tela cheia. Pincéis e outros ponteiros grandes continuam na escala da imagem.

Enquanto um jogo prende o ponteiro, o host Windows deixa de lado a velocidade e a "precisão do ponteiro" do Windows, para o movimento chegar 1:1. Os ajustes voltam quando o jogo solta o ponteiro e no fim da sessão. Se o programa cair no meio, voltam na próxima vez que o host ou uma sessão abrir.

### Rolagem e gestos

A rolagem move o conteúdo do Windows na mesma distância dos dedos, conforme a escala da tela e os ajustes de roda que o host informa. Com um host anterior, o cliente deduz a escala pelo tamanho do ponteiro. A Acessibilidade permitida para o Stream tira até 16 ms de atraso da rolagem. Sem ela, a distância é a mesma e só o atraso muda.

A pinça vira Control com a roda, que dá zoom na maioria dos programas. Deslizar com três dedos volta ou avança a página, se **Passar de uma página a outra** estiver com três dedos nos ajustes do trackpad do Mac. Em jogos, a roda anda em entalhes inteiros, sem inércia, e os dois gestos ficam desligados.

### Teclado

Com **Command funciona como Control** ligado, **Atalhos de texto do Mac** faz os gestos do Mac funcionarem no Windows:

| No Mac | No Windows |
|---|---|
| Command com ← ou → | Início ou fim da linha |
| Command com ↑ ou ↓ | Início ou fim do texto |
| Option com as setas | Anda por palavra |
| Option com apagar | Apaga a palavra |
| Command+Tab | Troca de janela |

Shift continua selecionando. Os atalhos saem de cena enquanto um jogo controla o mouse. O Command+Tab só chega ao PC quando **Atalhos do sistema no Host** está valendo.

O Caps Lock do PC segue o estado do Mac, e o teclado numérico sempre digita números. Os dois dependem de um host Windows que entenda a sincronia das travas. Com um host anterior, o Caps manda só o toque, como antes.

### Janela

A janela abre no lugar e no tamanho em que ficou, inclusive em outro monitor, e em tela cheia se a última sessão terminou assim. Ela segue a proporção do vídeo, sem faixas pretas. O ponteiro entra e sai dela livre, e só fica preso em tela cheia ou enquanto um jogo o prende. Um arrasto que começa na imagem continua valendo fora dela, até soltar o botão. Fora da imagem, os cliques são do Mac.

### Copiar e colar

Texto de até 3,9 MB passa inteiro. Quando a origem tem texto e imagem, como o Excel e o Word, os dois vão juntos e o programa de destino escolhe. Um arquivo por vez, de até 3,9 MB. O que não cabe gera um aviso na tela da sessão. Com uma versão anterior no outro computador, valem os limites antigos: texto de até 16 KiB, e um formato por vez.

### Microfone

Se o microfone em uso for desconectado ou parar de responder, o cliente avisa e continua tentando o mesmo aparelho. A voz volta sozinha quando ele volta. O cliente não troca para outro microfone. Se o próprio macOS trocar, o envio para em cerca de um segundo.

Para testar, tente um IPv4 inválido, um código incompleto e um endereço sem serviço com código bem formado. Confira se as mensagens distinguem essas falhas e se o botão volta a ficar disponível. Um tempo de espera esgotado não permite distinguir um PC desligado de um bloqueio de rede.

## Aprovar um aparelho no Mac

Confira o código do pedido no Mac e no aparelho. O painel dá 50 segundos para decidir. Cada pedido começa em modo de visualização. Para liberar comandos, selecione um aplicativo em execução e marque **Registrar este aparelho com controle** antes de aprovar. A escolha vale apenas para aquele registro.

Para mudar a permissão, revogue o registro correspondente, confirme o aparelho na janela de aviso e faça um novo cadastro. Se o iPhone não encontrar a chave salva, use **Remover registro local** e confirme **Esquecer computador** antes de cadastrar o IP de novo. Se as Chaves estiverem bloqueadas, desbloqueie o aparelho e tente novamente.

Quando você retira um participante da sala, o painel bloqueia novas concessões de controle para ele. Se o serviço não confirmar a retirada em cinco segundos, a sala é encerrada para todos. Ao parar o compartilhamento, o painel pede ao serviço que saia e, se continuar ativo após um segundo, envia SIGTERM ao mesmo processo.

## Diagnóstico e acesso

Abra **Diagnóstico** na janela principal. O app simula 20 cenários de rede localmente e exibe uma prévia do JSON. Confira o conteúdo antes de usar **Salvar JSON**. O arquivo contém somente sistema, versões de formato e ABI, hash do executável e resultados das simulações. Não mede a conexão em uso nem inclui endereços, convites ou texto copiado.

Use **Entrar com senha** para visualização ou **Convite manual** para código avulso. Trocar de modo limpa o campo de credencial. No modo com senha, só o áudio recebido pode ficar ativo. O convite manual permite também o microfone mediante autorização. Troca de texto, câmera, seleção de tela e controles virtuais ficam restritos ao modo de computadores próximos.

## Validar o player no Mac

O script `macos/validate.sh` confere a geometria de 18 combinações de vídeo e tela com uma textura Metal real. O teste compara os pixels com a área de toque em pontos nas escalas 1× e 2×. É possível repetir os testes com o aplicativo já compilado.

```sh
target/test-video-layout
python3 macos/test-metal.py --repeat 5
python3 macos/test-player.py
```

O segundo comando abre dez sessões de vídeo sintético e rejeita uma entrada inválida. O último atravessa também a rede local. O contador `completed` mede os comandos finalizados pela GPU. Confira se coincide com `submitted` e se `gpuErrors` é zero. Quadros substituídos antes de desenhar aparecem em `superseded`. A ausência de superfície ou de um buffer de comandos aparece em `unavailable`. Medir a luz do painel ou o atraso físico exige instrumentação externa.

## Aceite pendente

Repita Windows → Windows, Windows → Mac, Mac → Windows e Mac → Mac. Registre versões, escala Retina, CPU, GPU, memória, quedas e atraso. Troque a saída de áudio. Retire o foco com teclas pressionadas, revogue Acessibilidade e gravação de tela, encerre e reabra dez vezes. Confira liberação de teclas e superfícies Metal, interrupção da captura e ausência de processos órfãos. Este código foi preparado no Windows e aguarda compilação e execução no Mac.

### Sensores opcionais

Com STREAM_PAD=1 em modo relativo, STREAM_GYRO=1 converte rotação em movimento do mouse. STREAM_TOUCHPAD=1 habilita o touchpad do DualShock, clique e segundo contato como botão direito. O mapeamento é local e transmite apenas deltas e botões pelo canal de controle. Não transporta os valores brutos de IMU. Confira foco, reconexão e repouso no hardware. Referências da Apple para [GCMotion](https://developer.apple.com/documentation/gamecontroller/gcmotion) e [DualShock](https://developer.apple.com/documentation/gamecontroller/gcdualshockgamepad).

## Atualização local autenticada

O instalador de desenvolvimento aceita os canais `beta` e `stable`. A raiz de confiança é a cópia local do instalador com uma chave pública Ed25519 de 32 bytes em `macos/update-keys/<canal>.pub`. A chave deve vir de uma fonte confiável independente da pasta recebida. O projeto não inclui chaves de distribuição. O teste `python3 macos/test-update.py` usa uma chave descartável e uma pasta pessoal temporária.

Para preparar um pacote em ambiente de assinatura, copie o ZIP verificado para uma pasta de entrega e use `swift macos/Update.swift sign PASTA beta BUILD VALIDADE` com a chave privada Ed25519 de 32 bytes pela entrada padrão. BUILD deve ser o CFBundleVersion inteiro do app e VALIDADE é o instante de expiração em segundos Unix. Mantenha a chave privada fora do projeto. A entrega contém apenas `Stream-Mac.zip`, `Stream.json` e `Stream.sig`.

Com o aplicativo fechado, `bash macos/install-local.sh --update beta /caminho/absoluto/entrega` valida a assinatura do manifesto, o canal, o prazo, o produto, o avanço do número de compilação e o SHA-256 do ZIP antes de extrair a cópia temporária. Também confere a versão interna e a assinatura de código antes de instalar. Uma falha na verificação final restaura o app anterior. Para solicitar uma restauração local explícita, use `bash macos/install-local.sh --restore ID_DA_COPIA`. O bloqueio de repetição compara com a versão atualmente instalada. Uma restauração explícita permite instalar novamente uma versão posterior.

A instalação sem argumentos continua disponível para uma compilação local confiável em `target/Stream.app`. O fluxo de desenvolvimento requer as ferramentas Swift no Mac. A assinatura do manifesto não confere identidade Developer ID nem notarização ao app.

## Conferir os acessos do cliente

Escolha o computador ou preencha o IP antes de ativar microfone, câmera ou texto. Editar o endereço ou o convite, mudar de computador ou trocar o modo de acesso desativa esses recursos. Para desligá-los manualmente, use **Limpar acessos**. O cliente mantém as preferências de som, controle e vibração e a exigência de tela selecionada. Uma resposta tardia à solicitação de câmera ou microfone não autoriza o novo destino.

## Reconectar ao computador

Se uma conexão local já estabelecida falhar, use **Reconectar** para tentar o mesmo computador. O cliente confere o endereço, o certificado anterior e o cadastro salvo. Se o computador mudou de identidade ou perdeu o cadastro, confira o endereço e inicie o pareamento manualmente. Editar o endereço ou mudar de modo descarta a tentativa anterior.

Câmera, microfone e sincronização de texto começam desligados depois da falha. Se a sessão exigia uma tela selecionada, o cliente mantém essa exigência. Uma sala compartilhada que não confirma a seleção fica indisponível nesse modo.

## Foco e troca de controle

Ao alternar para outra janela, pausar ou trocar o controle, solte os botões antes de voltar a usá-los. No player, cada botão e gatilho que estava pressionado precisa ser solto individualmente. O gamepad virtual continua informando a posição atual dos eixos analógicos.

No computador que recebe os comandos, sair do jogo ou ficar mais de 120 ms sem receber uma atualização libera as teclas e os botões. As entradas que estavam pressionadas aguardam a soltura. O auxiliar também sinaliza quando terminou de liberar o controle para que uma nova sessão do mesmo jogo não receba comandos atrasados.

Para conferir as permissões da cópia instalada, execute `bash macos/check-permissions.sh`. A verificação abre uma instância sem janela via LaunchServices, lê a autorização de Gravação de Tela (`screenCapture`) e Acessibilidade (`accessibility`) e encerra. Não pede acesso, não captura a tela e não envia comandos. O valor `false` indica que a autorização não foi confirmada. No app, use **Compartilhar este Mac → Permissões…** para abrir a seção correspondente nos Ajustes do Sistema.

### Diagnóstico de resolução de cor

Com a cópia local instalada, execute os ensaios com cenas sintéticas. Eles abrem janelas do player e dispensam gravação da tela.

```sh
python3 macos/test-metal.py --bundle "$HOME/Applications/Stream.app" --repeat 2
python3 macos/test-chroma.py --bundle "$HOME/Applications/Stream.app"
```

O segundo teste usa H.264 gerado em software, confirma o formato com ffprobe e liga `STREAM_VIDEO_FORMATS=1` apenas no player de teste. O diagnóstico relata dimensões e o código da superfície de vídeo na troca de formato, sem gravar o conteúdo. Para 640 × 360, o plano de cor deve ter 320 × 180 em 4:2:0 e 640 × 360 em 4:4:4. O ensaio mede a saída do decodificador e conta os comandos concluídos pela GPU. Ele não qualifica a captura em 4:4:4, a latência na tela ou o suporte do monitor.

### Troca de texto durante a transmissão

No painel do host, **Trocar texto** só funciona quando o cliente também solicita o recurso e recebe autorização. Confira o conteúdo em **Ver texto** antes de copiar. Abrir a mensagem não altera a área de transferência. Se a sessão mudar enquanto uma confirmação estiver aberta, o painel descarta essa confirmação. O texto que sai daqui tem até 16 KiB em UTF-8. O que chega tem até 3,9 MB. A imagem que vem junto com um texto entra direto, e o texto espera a confirmação. A troca manual do host é independente da opção de sincronização automática do cliente Mac.
