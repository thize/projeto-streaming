# Stream • continuar no Windows x64

## Primeira instalação

1. Extraia o ZIP inteiro em uma pasta nova e gravável. Feche outras cópias do Stream. Use uma rede privada. Os binários do Stream são de teste e não têm certificado comercial.
2. Abra **Preparar.cmd** e digite **1** para preparar tudo. Use as opções individuais se quiser omitir algum driver. O programa baixa cerca de 245 MB dos fornecedores na primeira execução. Confere SHA-256 antes de extrair e exige assinatura válida dos instaladores, utilitário de instalação e catálogos de drivers. A pasta downloads permite repetir a preparação. Se a política do Windows bloquear o script, siga as regras de execução de scripts do seu computador.
3. Acompanhe os avisos de administrador. No VB-CABLE escolha Install Driver. No OBS mantenha o componente de câmera virtual. Não inicie a câmera pelo OBS. Termine os instaladores e reinicie o PC. Nenhuma reinicialização é automática.
4. Abra **Preparar.cmd** de novo e escolha **7**. Confira Video, Monitor, Audio, Camera e Xbox. True indica detecção local. MonitorRegistrado indica apenas a presença do dispositivo. O teste local usa vídeo sintético e não abre câmera nem microfone. A listagem de monitores deve mostrar uma saída DXGI numérica para a tela desejada.
5. Abra **Iniciar.cmd**. Ele inclui o FFmpeg no caminho desta execução e testa o NVENC. Se falhar, o host usa H.264 por CPU a 30 fps. Se solicitado pelo firewall, permita o Stream apenas na rede privada. A conexão usa UDP 4343 e a descoberta usa UDP 4344.

## Usar a bandeja

Fechar a janela principal mantém o host ativo. Clique no ícone azul perto do relógio para voltar ao painel e use o botão direito para acessar **Configurações**, marcar **Iniciar com o Windows** ou escolher **Sair do Stream**. Se o ícone estiver atrás da seta, arraste-o para a área visível. Antes de atualizar ou mover a pasta, desmarque o início automático se estiver ativo e saia pelo menu.

## Configurar a sessão

No Windows, clique em **Configurar dispositivos**. Abrir o painel interrompe a sessão. Clique em cada linha para alternar e depois em **Aplicar e ativar acesso**. As permissões valem também para reconexões enquanto o launcher estiver aberto. No Mac, use o Stream.app deste pacote com o modo de computadores próximos. Marque os recursos desejados, conecte e compare o código nos dois aparelhos antes de autorizar. Aceite os pedidos do macOS apenas para os dispositivos que escolheu.

| Recurso | Como testar |
| --- | --- |
| Tela virtual | Em Configurações do Windows → Sistema → Tela, escolha Estender e use Identificar. Selecione o DISPLAY correspondente no launcher. No Mac, marque a opção de exigir a tela escolhida. Ela aceita também telas físicas. Arraste uma janela até a tela virtual e confirme a imagem e o cursor. A tela permanece instalada após desconectar. |
| Voz | Em Reproduzir voz do cliente, escolha CABLE Input. No programa de chamada, escolha CABLE Output como microfone. Ative o microfone no Mac e fale. Verifique o medidor e o silêncio ao desconectar. Mantenha os fones como saída padrão do Windows para evitar realimentação. |
| Webcam para aplicativos | Habilite Webcam em apps via OBS nos dois aparelhos. Depois que aparecer Publicando em OBS Virtual Camera, selecione OBS Virtual Camera no app de chamada. O Stream envia JPEG de 640 × 360, com meta de 15 fps. Outros aplicativos locais autorizados a usar câmera também podem abrir essa imagem. |
| Prévia privada no launcher | Use a opção de prévia nos dois aparelhos em vez da publicação via OBS. A prévia usa 160 × 90. |
| Som e texto | Ative nas duas pontas. Toque um som no Windows. Copie uma frase nova em cada direção. Só texto simples até 16 KiB é sincronizado. Evite copiar credenciais. |
| Controle | Use o perfil de controle completo e um controle conectado ao cliente. Confira os botões em joy.cpl. ViGEmBus é um componente legado e opcional. |

## Se houver uma pendência

- Se um hash divergir, remova apenas o arquivo indicado em downloads e repita a opção. Se persistir, pare e confira a versão publicada. Não desative a verificação de assinatura.
- Se a tela não aparecer, confira o adaptador no Gerenciador de Dispositivos, estenda a área de trabalho e reabra o painel. A captura requer saída acessível pelo adaptador DXGI padrão. Mantenha o monitor físico disponível.
- Se a câmera estiver ocupada, encerre a câmera virtual no OBS, feche os apps que estavam usando a câmera e reconecte. Se não estiver registrada, repare a instalação do OBS e reabra o painel.
- Se não houver áudio, confira os dois endpoints do VB-CABLE e a saída padrão. Se uma instalação já estiver presente, o assistente tenta preservá-la. No Mac, confira os acessos em Privacidade e Segurança.
- Para desfazer, feche o Stream. Remova apenas os componentes que você instalou para ele. Use Aplicativos instalados para OBS e ViGEmBus, o instalador do VB-CABLE para Remove Driver e o Gerenciador de Dispositivos para desinstalar o adaptador MttVDD após mover as janelas de volta à tela física. A pasta native é local ao Stream.

Os downloads vêm de [Gyan](https://github.com/GyanD/codexffmpeg/releases/tag/9.1), [VirtualDrivers](https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/tag/26.12.3), [nefcon](https://github.com/nefarius/nefcon/releases/tag/v1.21.1), [VB-Audio](https://vb-audio.com/Cable/), [OBS](https://github.com/obsproject/obs-studio/releases/tag/33.0.3) e [ViGEmBus](https://github.com/nefarius/ViGEmBus/releases/tag/v1.22.0). Aplicam-se as licenças de cada fornecedor. O instalador não altera o PATH global.

## Atualização assinada, múltiplos pares e modo convidado

- Para aplicar uma atualização assinada (Ed25519, compatível com o formato do macOS) com cópia de recuperação e reversão automática em falha, use `Atualizar.ps1 -InstallDir <pasta> -UpdateDir <pacote> -Channel beta|stable -PublicKey <chave.pub>`. Para restaurar uma cópia anterior preservando o cofre DPAPI em `%LOCALAPPDATA%\stream`, use `Atualizar.ps1 -InstallDir <pasta> -Restore <ID>`.
- O host Windows agora suporta até 8 pares registrados (`STREAM_ENROLL=1`), modo convidado somente visualização via SPAKE2 (`STREAM_GUEST=temporary|fixed`, isolado do cofre) e catálogo autorizado `EXT1 LIBRARY` (`STREAM_LIBRARY=1` + `STREAM_CATALOG_FILE`). No launcher GPUI, permissões opcionais da próxima conexão (microfone e texto) são limpas ao trocar destino ou modo.
