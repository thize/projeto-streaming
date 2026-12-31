# Stream • continuar no Windows x64

## Instalar

1. Baixe **Stream-Setup-x64.exe** e abra. O instalador não tem certificado comercial: se o Windows mostrar o aviso do SmartScreen, confira a origem do arquivo, escolha **Mais informações** e **Executar assim mesmo**. O Stream é instalado só para o seu usuário.
2. Na tela **O que instalar neste computador**, marque o que for usar. O que já existe aparece como instalado. O vídeo (FFmpeg) é obrigatório; os outros são opcionais.
3. O instalador baixa apenas o que falta, direto dos fabricantes, e confere o SHA-256 antes de usar. O total com tudo marcado fica perto de 300 MB.
4. Cada componente opcional pede permissão de administrador. No driver da tela extra, escolha **Instalar** se o Windows perguntar. Na janela do VB-CABLE, clique em **Install Driver**. Não inicie a câmera pelo OBS. Se o instalador pedir para reiniciar, reinicie.
5. Abra o **Stream** pelo menu Iniciar. Ele testa o codificador da placa de vídeo; sem um, usa H.264 pela CPU a 30 fps. Se o firewall perguntar, permita o Stream apenas na rede privada. A conexão usa UDP 4343 e a descoberta usa UDP 4344.

Para incluir um componente depois ou atualizar o Stream, abra o instalador de novo. Ele avisa antes de fechar o Stream que estiver aberto.

## Usar a bandeja

Fechar a janela principal mantém o host ativo. Clique no ícone azul perto do relógio para voltar ao painel e use o botão direito para acessar **Configurações**, marcar **Iniciar com o Windows** ou escolher **Sair do Stream**. Se o ícone estiver atrás da seta, arraste-o para a área visível. Antes de atualizar ou mover a pasta, desmarque o início automático se estiver ativo e saia pelo menu.

## Configurar a sessão

No Windows, clique em **Configurar dispositivos**. Abrir o painel interrompe a sessão. Clique em cada linha para alternar e depois em **Aplicar e ativar acesso**. As permissões valem também para reconexões enquanto o launcher estiver aberto. No Mac, use o Stream.app com o modo de computadores próximos. Marque os recursos desejados, conecte e compare o código nos dois aparelhos antes de autorizar. Aceite os pedidos do macOS apenas para os dispositivos que escolheu.

| Recurso | Como testar |
| --- | --- |
| Tela virtual | Em Configurações do Windows → Sistema → Tela, escolha Estender e use Identificar. Selecione o DISPLAY correspondente no launcher. No Mac, marque a opção de exigir a tela escolhida. Ela aceita também telas físicas. Arraste uma janela até a tela virtual e confirme a imagem e o cursor. A tela permanece instalada após desconectar. |
| Voz | Em Reproduzir voz do cliente, escolha CABLE Input. No programa de chamada, escolha CABLE Output como microfone. Ative o microfone no Mac e fale. Verifique o medidor e o silêncio ao desconectar. Mantenha os fones como saída padrão do Windows para evitar realimentação. |
| Webcam para aplicativos | Habilite Webcam em apps via OBS nos dois aparelhos. Depois que aparecer Publicando em OBS Virtual Camera, selecione OBS Virtual Camera no app de chamada. O Stream envia JPEG de 640 × 360, com meta de 15 fps. Outros aplicativos locais autorizados a usar câmera também podem abrir essa imagem. |
| Prévia privada no launcher | Use a opção de prévia nos dois aparelhos em vez da publicação via OBS. A prévia usa 160 × 90. |
| Som e texto | Ative nas duas pontas. Toque um som no Windows. Copie uma frase nova em cada direção. Só texto simples até 16 KiB é sincronizado. Evite copiar credenciais. |
| Controle | Use o perfil de controle completo e um controle conectado ao cliente. Confira os botões em joy.cpl. ViGEmBus é um componente legado e opcional. |

## Se houver uma pendência

- Se um download falhar, confira a internet e tente de novo. Se o SHA-256 divergir, o arquivo não é usado; não insista com outra origem.
- Os detalhes da instalação dos componentes ficam em `%LOCALAPPDATA%\Programs\StreamSetup\componentes.log`.
- Se a tela não aparecer, confira o adaptador no Gerenciador de Dispositivos, estenda a área de trabalho e reabra o painel. A captura requer saída acessível pelo adaptador DXGI padrão. Mantenha o monitor físico disponível.
- Se a câmera estiver ocupada, encerre a câmera virtual no OBS, feche os apps que estavam usando a câmera e reconecte. Se não estiver registrada, repare a instalação do OBS e reabra o painel.
- Se não houver áudio, confira os dois endpoints do VB-CABLE e a saída padrão. Se uma instalação já estiver presente, o assistente tenta preservá-la. No Mac, confira os acessos em Privacidade e Segurança.
- Para desfazer, feche o Stream. Remova apenas os componentes que você instalou para ele. Use Aplicativos instalados para OBS e ViGEmBus, o instalador do VB-CABLE para Remove Driver e o Gerenciador de Dispositivos para desinstalar o adaptador MttVDD após mover as janelas de volta à tela física. A pasta native sai junto quando o Stream é desinstalado em Aplicativos instalados.

Os downloads vêm de [Gyan](https://github.com/GyanD/codexffmpeg/releases/tag/9.1), [VirtualDrivers](https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/tag/26.12.3), [nefcon](https://github.com/nefarius/nefcon/releases/tag/v1.21.1), [VB-Audio](https://vb-audio.com/Cable/), [OBS](https://github.com/obsproject/obs-studio/releases/tag/33.0.3) e [ViGEmBus](https://github.com/nefarius/ViGEmBus/releases/tag/v1.22.0). Aplicam-se as licenças de cada fornecedor. O instalador não altera o PATH global.

## Múltiplos pares e modo convidado

- O host Windows agora suporta até 8 pares registrados (`STREAM_ENROLL=1`), modo convidado somente visualização via SPAKE2 (`STREAM_GUEST=temporary|fixed`, isolado do cofre) e catálogo autorizado `EXT1 LIBRARY` (`STREAM_LIBRARY=1` + `STREAM_CATALOG_FILE`). No launcher GPUI, permissões opcionais da próxima conexão (microfone e texto) são limpas ao trocar destino ou modo.
