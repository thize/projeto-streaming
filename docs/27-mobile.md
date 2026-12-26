# Stream 0.2.0 para Mac, iPhone, iPad e Android

Versão de desenvolvimento para rede local. Use o Mac Apple Silicon onde o projeto foi compilado. O aplicativo depende do FFmpeg instalado pelo Homebrew e das bibliotecas que o player encontrou no build. A assinatura local serve para testes nesta máquina. As versões móveis são clientes.

## Primeira sessão

1. Abra `~/Applications/Stream.app` ou o build em `target/Stream.app` e clique em **Compartilhar este Mac**. Para outro aparelho, selecione o IP privado do Mac. Os endereços `127.0.0.1` e `::1` servem apenas para testes no próprio Mac. No Windows use o launcher atualizado e ative o acesso.
2. No Mac, escolha **Somente visualizar** ou um aplicativo local para controlar. Escolha a tela. Por padrão, toda a tela escolhida será transmitida, inclusive outras janelas e notificações. Para limitar a imagem, selecione um aplicativo e marque **Mostrar só o aplicativo selecionado**. Essa opção desliga o áudio do sistema. A seleção de aplicativo também limita a entrada. O aplicativo deve estar em primeiro plano. Ative áudio ou texto apenas se desejar e clique em **Compartilhar**.
3. No cliente móvel, procure o endereço em **Computadores**. Se a descoberta falhar, use **Adicionar por IP** e informe um IPv4 ou IPv6, local (por exemplo `192.168.1.10` ou `fd12::10`) ou público, sem porta. A rede precisa permitir UDP 4343 e 4344. Para usar o IP público, o roteador do computador precisa encaminhar essas duas portas para ele. Para registrar, toque em **Conectar** com apenas o endereço. No iOS e no Android, deixe **Entrar com senha** desligado e **Já tenho um convite** recolhido. O serviço aceita o primeiro código por até 60 segundos. O painel do Mac encerra o pedido após 50 segundos para evitar uma aprovação atrasada. Compare os números nos dois aparelhos antes de clicar em **Registrar**.
4. O vínculo usa certificado e segredo guardados nas Chaves ou no Android Keystore. O Mac mantém até oito vínculos com credenciais individuais e uma sessão ativa. Para incluir outro aparelho, pare a transmissão, marque **Registrar outro aparelho** e compartilhe novamente. Em uma segunda sessão toque no IP registrado. Se o certificado mudar, confira o computador, revogue o vínculo antigo no host e esqueça o endereço no cliente antes de registrar novamente. O IP não autoriza o acesso.
5. Use **Sair** no celular para encerrar a sessão. **Parar** no Mac interrompe o serviço e preserva o registro. Para remover um aparelho, selecione seu registro e use **Revogar acesso**. A transmissão para e os outros vínculos permanecem. Para ampliar um vínculo somente de visualização, revogue e registre de novo. O aplicativo remoto permanece aberto.

A busca por difusão UDP usa IPv4. No iOS, o Bonjour também aceita IPv6 local quando o endereço anunciado corresponde ao endereço resolvido. Em uma rede só com IPv6, use a entrada manual se o computador não aparecer. A busca automática mostra só endereços locais. Endereços públicos entram pela entrada manual, e os de enlace local (`fe80::`) ficam de fora. Na sala, use o endereço escolhido no Mac para todos os participantes.

No macOS a gravação de tela e o áudio dependem de Privacidade e Segurança. O controle por processo exige Acessibilidade para o auxiliar de entrada. Se estiver desligada, use somente visualização. O projeto não altera permissões do sistema automaticamente.

### Permissões por aparelho no Mac

Cada pedido começa com permissão para visualizar. Para conceder controle, selecione um aplicativo que esteja aberto no Mac e marque **Registrar este aparelho com controle** durante o pedido. A escolha vale para esse registro e não passa para o próximo. Se o aplicativo for encerrado antes da confirmação, o pedido de controle é recusado. Confira o nome e o identificador na lista de aparelhos antes de revogar um registro.

No iPhone e no iPad, um computador salvo que perdeu a credencial local não inicia outro pareamento sozinho. Se o acesso às Chaves estiver indisponível, desbloqueie o aparelho e tente de novo. Se o registro estiver ausente ou ilegível, confirme **Remover registro local** antes de refazer o vínculo. Essa remoção não revoga o acesso no computador.

Se você cancelar quando o iPhone já tiver gravado a chave, o computador continuará na lista. Para removê-lo, mantenha a linha pressionada, escolha **Esquecer** e confirme **Esquecer computador**. No iPhone e no iPad, sair do app para segundo plano fecha a entrada manual, descarta a senha ou convite digitado e desativa as opções de câmera, microfone, biblioteca e troca de texto da próxima sessão.

## Senhas e convidados

No iPhone, no iPad e no Android, a aprovação pelo computador é o caminho inicial. Um registro já salvo é reutilizado. No iPhone e no iPad, **Entrar com senha** aceita a senha permanente definida no Stream do computador (Windows, Mac ou Linux), com 4 a 128 caracteres: o aparelho fica registrado sem ninguém aprovar no computador e entra sem senha nas próximas vezes. Se o computador não tiver essa senha, o app tenta o acesso só de visualização, descrito abaixo. No Android, **Entrar com senha** abre só o acesso de visualização. Para uma sessão avulsa com um convite existente, abra **Já tenho um convite**. Ao recolher essa opção o app apaga o convite. Com a opção aberta, o botão de conexão aguarda o preenchimento para evitar um pedido de registro acidental.

A senha de visualização precisa ter de 12 a 128 caracteres ASCII visíveis, sem espaços. Selecione o modo de senha antes de digitar. Os clientes recusam espaços no começo ou no fim e caracteres acentuados conforme a regra do servidor. A troca de modo apaga o campo.

Em **Compartilhar este Mac**, troque **Aparelhos registrados** por **Senha temporária** ou **Senha permanente**. Defina a permanente nas Chaves com 12 a 128 caracteres ASCII sem espaços. O botão **Definir senha** permite também apagá-la. A temporária aparece no painel e é substituída após uma sessão ou dois minutos de espera. O prazo vale para iniciar a sessão.

No celular abra **Adicionar por IP** e marque o acesso por senha. No Mac cliente marque **Entrar com senha**. O visitante pode ver a tela e ouvir o áudio do sistema se o host o habilitou. Não há controle, registro automático, texto, biblioteca, envio de câmera ou microfone. O modo de senha suspende o acesso pelos vínculos anteriores até o retorno ao modo registrado. Uma senha compartilhada vale para qualquer pessoa que a conheça e alcance esse endereço. Use **Parar** e altere a permanente se precisar retirar esse acesso.

## Imagem e rede

- O perfil automático do Mac começa em até 12 Mbps e 60 fps. A meta diminui após duas amostras consecutivas com perdas ou fila persistente e aumenta após seis amostras estáveis. Essas mudanças preservam o perfil salvo. Para reduzir consumo, escolha 720p a 30 fps. Os limites de altura preservam a proporção original.
- Mac para Mac permite HEVC e HEVC de dez bits conforme a negociação do cliente. O painel mantém H.264 como padrão. As opções de fps indicam a solicitação ao encoder. O desempenho depende do conteúdo, monitor, rede e hardware.
- No iOS e no Android, toque na latência para consultar os detalhes. **Taxa recebida** mede os bytes do fluxo de vídeo que chegaram ao celular durante o intervalo, em kbps. **Meta** mostra a taxa solicitada pelo computador ao codificador e o motivo do último ajuste ou a indicação de meta inicial. Os valores podem diferir conforme a cena e a rede.
- O anúncio da meta é opcional em sessões individuais com MPEG-TS por transporte confiável. O host tenta reenviá-lo a cada segundo. Aparelhos antigos ignoram o aviso. Com hosts antigos ou em salas, a taxa recebida continua disponível sem a meta.
- Wake-on-LAN envia o pedido à rede local mediante endereço MAC válido. O sistema e a rede precisam permitir broadcast. O envio não confirma a inicialização do computador.

### Conferir os acessos antes de conectar

Quando você ativa a câmera, o microfone, a biblioteca ou a troca de texto, a tela **Computadores** mostra os recursos selecionados. No Android, use **Desligar todos os acessos** para limpar a seleção. No iPhone e no iPad, use **Desativar todos**. O som recebido e as preferências do ponteiro permanecem como estavam.

Depois de escolher um computador, confira o IP e os recursos na mensagem de confirmação. **Cancelar** permite voltar e ajustar a seleção. **Confirmar e conectar** vale para uma tentativa. O computador também precisa autorizar os recursos. Ao retomar uma sessão interrompida, os acessos opcionais são descartados. A senha de visualização não dá acesso a eles. Ao ir para segundo plano, a confirmação perde a validade.

### Ajustes no Android

Em **Computadores**, escolha **Buscar na rede** ou **Adicionar por IP**. As opções de som e toque ficam salvas. **Próxima sessão** reúne biblioteca, troca de texto, câmera e microfone. Essas permissões são independentes e exigem autorização do host. A reprodução usa uma fila separada da recepção de vídeo para evitar que uma mudança de rota de áudio interrompa os pacotes. No iPhone, o som da sessão toca mesmo com a chave de silencioso ligada e se mistura ao de outros apps enquanto o microfone está desligado.

Toque no indicador de rede para ver o diagnóstico. Quando a fila de vídeo atrasa, o Android procura um quadro-chave recente e preserva a sequência que ainda pode ser decodificada. **Resgates** conta essas recuperações. Os descartes à espera de um quadro-chave já fazem parte do total de descartes da fila. Não some os dois números. Toque no painel para fechá-lo.

No Android, ir para segundo plano fecha o diálogo de acesso e descarta a senha ou convite. Ao voltar, reative as opções temporárias que quiser usar, inclusive a medição de autonomia.

Ao lado de um computador registrado, abra **Perfil**. Defina o nome e marque **Computador favorito** para colocá-lo no início da lista. Para som e ponteiro, escolha um ajuste específico ou mantenha **Usar ajuste geral**. As preferências valem para a reconexão ao endereço salvo. Convites e sessões por senha usam os ajustes gerais. **Perfil → Esquecer** apaga o vínculo e as opções desse computador depois de confirmar.

Durante a sessão, **Pausar** oculta a imagem, silencia o áudio e solta os controles neste aparelho. O host continua transmitindo. **Retomar sessão** mantém câmera e microfone desligados até uma nova conexão. Se os fones forem desconectados ou outro app tomar o áudio em definitivo, toque em **Retomar áudio** quando quiser ouvir novamente. Uma interrupção temporária permite a volta automática do som quando o sistema devolve o foco.

**Economizar bateria** limita a apresentação a 30 fps. A economia do sistema e o aquecimento severo também ativam esse teto. Em estado crítico, o teto cai para 15 fps. O decodificador continua recebendo os quadros de referência. Toque no indicador de latência para ver o diagnóstico.

Nos aparelhos compatíveis, **Baixa latência** solicita o modo ao MediaCodec. Desative a opção se o vídeo não ficar estável. Quando o sistema recria a superfície de vídeo, o app libera as teclas e suspende as capturas. Se o decodificador rejeitar a nova superfície, o cliente aguarda um quadro completo para reabrir o vídeo.

### Computadores no iPhone e no iPad

No formulário de IP, use o endereço local do computador, por exemplo `192.168.1.10` ou `fd12::10`. Para uma porta personalizada, use `192.168.1.10:4567` ou `[fd12::10]:4567`. O botão de conexão fica indisponível enquanto o endereço estiver incompleto ou fora da rede permitida.

Na primeira vez, toque em **Adicionar por IP** ou procure o computador na rede. Para usar a senha do computador ou o acesso de convidado, selecione **Entrar com senha**. O convite e a senha são descartados ao cancelar. Se você tiver um registro salvo, deslize a linha para a direita e escolha **Favorito** para priorizá-lo. O app mostra cada endereço uma vez. O primeiro registro detectado na rede recebe o botão **Conectar**. Após uma interrupção, o computador da sessão anterior assume o primeiro lugar, com **Reconectar**. O status **Não detectado** indica que a busca local não encontrou o endereço salvo. Ainda é possível tentar a conexão.

Para usar uma senha em vez do vínculo salvo, mantenha pressionada a linha do computador e escolha **Entrar com senha**. Confira o endereço antes de inserir a senha. A senha permanente do computador troca o vínculo salvo por um novo, útil quando o computador removeu este aparelho. O acesso só de visualização preserva o vínculo anterior.

Toque no botão de personalização do computador registrado para mudar o nome, o som ou o ponteiro neste aparelho. **Usar ajustes gerais** remove as duas preferências sem mudar o nome. Apague o nome para voltar a mostrar o endereço. Esquecer o vínculo remove também o perfil local. Os perfis não concedem acesso à câmera, ao microfone, ao texto nem à biblioteca.

Durante a transmissão, toque em **Controles** para abrir as teclas. **Tela cheia** oculta os controles. Use o botão no vídeo para recuperar a barra e toque em **Sair** para avisar o computador e fechar a conexão.

Para ocultar o vídeo sem desconectar, toque no ícone de pausa. O computador continua transmitindo, e a atividade no computador prossegue. O iPhone ou iPad solta os controles, silencia o som e desliga a câmera e o microfone. **Retomar sessão** volta à imagem atual. Se o fone tiver sido desconectado, use **Retomar áudio** quando quiser voltar a ouvir. Para reativar a câmera ou o microfone, inicie outra sessão com uma nova autorização. **Sair** encerra a conexão inclusive durante a pausa.

No iPhone e no iPad, em **Ajustes → Ponteiro → Toque direto**, comece o gesto dentro da imagem. Um toque iniciado nas faixas pretas não gera clique. Se o dedo sair da imagem durante um arraste, o aplicativo solta o botão na última posição válida. Levante o dedo e toque novamente para iniciar outro arraste. Deslize com dois dedos para rolar o que está embaixo deles e toque com dois dedos para o botão direito.

Em **Ajustes → Ponteiro → Touchpad**, deslize um dedo para mover o ponteiro e toque para clicar. Toque com dois dedos para clicar com o botão direito. Deslize com dois dedos para rolar onde está o ponteiro. Um deslize rápido continua rolando depois que você solta, até o próximo toque, que só para a rolagem. A rolagem exige controle completo. Para arrastar, mantenha um dedo parado por cerca de meio segundo e então mova-o. Solte para encerrar o arraste. O modo **Toque direto** usa a posição do toque dentro da imagem.

O direcional e o analógico esquerdo do controle físico correspondem a WASD. Os botões A, X e Y correspondem a espaço, E e F. Os gatilhos acionam os dois botões do mouse. Ao retomar após perder o foco, solte e pressione de novo a tecla ou o gatilho que ficou pressionado. Centralize o analógico direito antes de voltar a mover o ponteiro.

Em **Ajustes**, **Economizar bateria** limita a apresentação do vídeo a 30 fps. O sistema também pode reduzir o limite de 60 para 30 fps em modo de pouca energia ou em estado térmico alto, e para 15 fps em estado crítico. O limite afeta a apresentação no aparelho. O computador continua enviando a mesma sequência e o aparelho mantém a decodificação das referências.

Toque na latência em milissegundos para ver a duração da reprodução, a média de quadros distintos concluídos pelo Metal desde a primeira conclusão e a carga da bateria, se disponível. Se a imagem ficar dois segundos sem avançar, o painel indica há quanto tempo não há quadro novo. A leitura da bateria fica ativa enquanto o painel está aberto ou uma medição de autonomia está em andamento. Para comparar autonomia, repita a mesma cena com brilho, conexão e carga inicial iguais, registrando também a temperatura e as interrupções.

### Áudio e interrupções no iPhone e iPad

Os dois clientes móveis aceitam Opus em datagramas e o áudio integrado à demonstração MPEG-TS. No iOS, uma interrupção pausa a saída e desliga o microfone. Se o sistema permitir, o áudio volta ao terminar a interrupção. Ao desconectar fones, a saída fica pausada até você escolher **Retomar áudio**. Esse botão não reativa o microfone. Para usar o microfone de novo, habilite-o em outra sessão.

## Transferir ajustes entre aparelhos

No iPhone e no iPad, abra **Ajustes → Transferir ajustes**. No Android, use **Ajustes entre aparelhos**. Compartilhe o código do aparelho de origem e cole no destino. No iOS, confira o resumo, toque em **Aplicar ajustes** e use **Desfazer importação** na mesma tela se quiser voltar atrás.

O código funciona sem internet. Contém só o som, o modo do ponteiro e a ordem dos sete botões. As exceções de cada computador continuam locais. A transferência não pareia um aparelho, não muda permissões e não concede acesso à câmera, microfone, biblioteca ou troca de texto.

## Controles e privacidade

- O vídeo usa QUIC confiável. O padrão é H.264 SDR. Se o computador pedir HEVC e o cliente informar suporte ao perfil Main, a sessão usa HEVC de oito bits. Sem esse suporte, o computador volta a H.264. Os clientes móveis não solicitam HDR nem dez bits. Toque direto usa coordenadas da imagem, incluindo a compensação das barras. O touchpad envia deslocamento relativo e funciona com controle completo. O host determina se os comandos são aceitos.
- No iPhone e iPad abra o botão de controle para mostrar WASD, espaço, E e F. O teclado físico e o Game Controller também têm mapeamento básico. No Android há uma barra de teclas e suporte a teclado e botões físicos. O mapeamento móvel ainda não substitui um controle Xbox completo.
- O áudio do sistema chega em Opus estéreo se o host o habilitar. O microfone é opcional por sessão, exige consentimento local e permissão do computador. No Windows configure a saída de retorno. No painel do Mac selecione o aplicativo controlado e a saída para a voz do aparelho. A captura de som do sistema fica desligada nesse caso. A reprodução em uma saída não cria um microfone virtual. A voz física não foi validada.
- No iOS e Android, habilite a troca de texto nos ajustes antes de conectar a um host pareado que também a permita. O envio é manual, limitado a 16 KiB de texto UTF-8, sem caracteres nulos. Se o computador negar a troca, a transmissão de vídeo pode continuar. Confira a prévia antes de copiar. Quando chega outra mensagem, revise o novo conteúdo antes de copiá-lo. Desativar a troca no aparelho impede novos envios e descarta os próximos textos recebidos até o fim da sessão. Isso não desfaz envios anteriores. O aplicativo Mac no papel de cliente tem uma opção diferente de sincronização automática. Pode incluir senhas e sobrescrever a área de transferência.
- Ao sair para segundo plano, o cliente fecha os fluxos. No iOS e Android, uma sessão com cadastro salvo oferece retomada manual ao voltar ao app ou após uma queda de rede confirmada. Use o botão de reconexão para abrir outra sessão ou dispense a sugestão. Câmera, microfone, texto e biblioteca ficam desligados ao retomar. Sair, usar convite temporário ou entrar com senha de visualização não cria essa sugestão. O convite manual é destinado a uma sessão e não é salvo. Para o host por linha de comando use `STREAM_RELIABLE=1`.

Com um vínculo de controle e o aplicativo escolhido no Mac, o painel pode habilitar **Prévia da câmera** e **Escolher apps**. Habilite também cada recurso no celular antes da conexão. A prévia frontal usa 160 × 90 e até três imagens por segundo. Ela não substitui uma câmera virtual para outros programas. O celular recebe nomes e o estado dos aplicativos. O caminho completo fica no Mac, onde cada pedido exige confirmação em até 30 segundos. A autorização de controle permanece no processo original. O catálogo de até 24 aplicativos é limpo ao parar e fica indisponível com imagem restrita a um app.

Na seção de controles reordene as teclas. Em modo touchpad, o giroscópio opcional e o analógico direito podem mover o ponteiro. O controle por movimento requer um sensor físico e é desativado ao perder foco. O código de preferências transfere manualmente áudio de reprodução, modo do ponteiro e ordem dos botões. Não contém endereços, vínculos, senhas nem consentimentos. No iPhone, deslize a linha para a direita para favoritar um computador.

## Build e testes no Mac

O script macOS usa Cargo, Xcode, clang++, swiftc, pkg-config, FFmpeg, CMake e Node. Para o mobile instale também XcodeGen, os SDKs iOS e Android, JDK compatível com o Gradle, Android SDK 36, NDK 28.2.13676358 e CMake 3.22.1. O alvo atual é ARM64.

```sh
npm ci --prefix web
npm run build --prefix web
rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-linux-android
sh macos/validate.sh
python3 macos/test-player.py
python3 macos/test-screen.py --capture
mobile/validate.sh
macos/distribute.sh
```

Os comandos com `--synthetic` e o teste `pair-multiple.py` usam vídeo H.264 gerado localmente e dispensam a gravação de tela. Use um simulador descartável e deixe as portas 4343 e 4344 livres. O teste de dois registros alterna entre duas identidades no mesmo simulador. Ele verifica a remoção de uma delas e o retorno da outra sem nova aprovação. O teste com `--temporary` também tenta reutilizar a senha vencida.

O teste de tela transmite a tela atual apenas dentro do Mac por tempo limitado. Não salva o vídeo. Para os testes de clientes, inicie um simulador ou emulador dedicado e passe o identificador ao script correspondente.

```sh
python3 mobile/ios/smoke.py UDID
python3 mobile/ios/smoke.py UDID hevc --ipv6 --economy
python3 mobile/ios/session-ui.py UDID
python3 mobile/ios/session-ui.py UDID --transfer
python3 mobile/ios/session-ui.py UDID --resume
python3 ferramentas/j06-interop.py
python3 mobile/ios/pair-smoke.py UDID --synthetic
python3 mobile/ios/password-smoke.py UDID
python3 mobile/ios/pair-multiple.py UDID
python3 mobile/ios/guest-smoke.py UDID --synthetic
python3 mobile/ios/guest-smoke.py UDID --synthetic --temporary
python3 mobile/ios/pair-smoke.py UDID --capture
python3 mobile/ios/guest-smoke.py UDID --capture
python3 macos/test-devices.py UDID_IPHONE UDID_IPAD --capture
python3 macos/test-guest.py --synthetic
python3 macos/test-guest.py --capture
python3 macos/test-quality.py --capture
python3 macos/test-codecs.py --capture
python3 macos/test-screen.py --capture --hevc --adaptive
python3 macos/test-update.py
python3 macos/soak.py --seconds 120
M7_DIR=target/release python3 ferramentas/m7-room.py
python3 mobile/android/smoke.py emulator-5554
python3 mobile/android/access-ui.py emulator-5554
python3 mobile/android/profile-ui.py emulator-5554
python3 mobile/android/preferences-ui.py emulator-5554
python3 mobile/android/smoke.py emulator-5554 --installed --no-screenshots --audio-track
python3 mobile/android/pause-ui.py emulator-5554
python3 mobile/android/pause-ui.py emulator-5554 --unplug
python3 mobile/android/smoke.py emulator-5554 --installed --no-screenshots --economy
python3 mobile/android/smoke.py emulator-5554 --installed --replace-surface --hevc --normal-decoder
```

Use um emulador descartável com o APK de depuração. O teste de perfil exige armazenamento de computadores e perfis vazio e cria um registro sintético sem credenciais. A opção `--unplug` simula a retirada dos fones na lógica de áudio durante a pausa. Os testes Android usam um bloqueio local e devem ser executados em sequência.

Para testar a ponte C no Mac, use `bash mobile/bridge-test.sh` com a porta UDP 4344 livre em 127.0.0.1. A ferramenta cria somente sessões de teste locais.

Para incluir os testes de interface e recuperação em `mobile/validate.sh`, use `STREAM_EXTENDED=1` e defina `STREAM_SIMULATOR` ou `STREAM_EMULATOR` com o identificador de um simulador dedicado, já iniciado. O teste de acesso do Android usa somente dados fictícios e cancela antes de conectar.

Os dois scripts de demonstração salvam capturas da cena sintética em `runs/mobile`. O teste de registro usa o serviço de Chaves isolado, uma captura curta da tela real e não salva imagens. As sessões usam a porta 4343, execute uma por vez. O simulador pode exibir o pedido de acesso à rede local.

O projeto Xcode é gerado em `mobile/ios/Stream.xcodeproj`. O pacote Simulator executa no simulador ARM64. O build iphoneos é compilado sem assinatura, a instalação em aparelho real exige equipe e provisionamento Apple. O APK de desenvolvimento está assinado com chave de debug. A instalação em Android físico, latência real, bateria e aquecimento ainda não foram homologados.

### Preparar uma versão local para iPhone ou iPad

Execute `python3 mobile/ios/device_build.py` para contar os perfis de desenvolvimento locais compatíveis. O verificador compara identificador do app, plataforma, tipo, equipe e validade. A validação final da identidade e da assinatura cabe ao Xcode.

Use `python3 mobile/ios/device_build.py --list` para consultar as equipes e os UUIDs locais. Para assinar com uma equipe autorizada, use `python3 mobile/ios/device_build.py --build UUID_DO_PERFIL`. O comando usa o perfil existente e gera `Stream.app` em `target/ios-device`. Não cria perfis no portal, não instala no aparelho e não publica o aplicativo. O pacote assinado contém dados de provisionamento. Mantenha-o privado e separado dos arquivos de distribuição.

## Distribuição e recuperação

Para inspecionar os builds Release, rode `mobile/candidates.sh` no Mac. A pasta `dist/local/stream-0.2.0-unsigned` recebe o app iOS ARM64 compactado e as versões APK e AAB para Android ARM64. Os arquivos não estão assinados para distribuição. O script compara as bibliotecas nativas do APK e do AAB e verifica o alinhamento de 16 KiB. Confira os arquivos com `shasum -a 256 -c SHA256SUMS` dentro da pasta. Para testar localmente, use os pacotes de desenvolvimento no diretório separado `dist/local/stream-0.2.0`.

No painel **Compartilhar este Mac**, abra **Permissões…** para consultar o estado de Gravação de Tela e Acessibilidade. Se quiser apenas testar a conexão sem capturar conteúdo, escolha **Criar sala…** e uma demonstração.

Os arquivos em `dist/local/stream-0.2.0` são de teste local. O arquivo Stream-Sources.zip reúne os fontes para Mac e mobile e os testes locais. O inventário DEPENDENCIES.json lista dependências Rust e bibliotecas externas para revisão. Confira `shasum -a 256 -c SHA256SUMS` nessa pasta. O manifesto detecta corrupção e não autentica uma atualização remota. Para testar outro pacote descompacte em uma pasta nova. Antes de voltar à cópia anterior, encerre as sessões e o serviço do host. Preserve o aplicativo anterior e as credenciais do sistema. Uma mudança de assinatura pode exigir nova autorização. Não há atualização automática, publicação em loja ou notarização nesta entrega.

### Pacotes de terminal

- **Stream-Linux-arm64-cli.tar.gz** contém a CLI Linux ARM64 testada em Debian virtualizado no Mac. Consulte o guia Linux em docs/29-linux.md. A interface gráfica e o AppImage não fazem parte do arquivo e saem de `linux/package.sh`.
- **Stream-Windows-x64-cli.zip** contém somente a CLI Windows x64 compilada no Mac com MinGW. A verificação local cobre formato, integridade e ligação do executável. Ainda falta executá-lo no Windows. Para distribuição Windows completa use o fluxo nativo do projeto, incluindo os auxiliares gráficos e dependências. Não substitua o pacote de desktop por esse ZIP.
- As duas CLIs dependem de FFmpeg instalado para gerar e verificar a cena sintética. Os arquivos são locais e não têm assinatura de distribuição.

### Restaurar a instalação local

Encerre o Stream. Na raiz do projeto, execute `bash macos/install-local.sh --restore ID_DA_COPIA`. Use como ID o nome da subpasta de `dist/local/rollback` que contém Stream.zip e Stream.sha256. Use apenas cópias locais que você reconhece. O instalador confere o resumo SHA-256, o identificador e a assinatura do aplicativo. Ele também arquiva a versão que será substituída. O perfil pessoal e as Chaves permanecem no Mac. Para conferir o processo sem substituir o aplicativo instalado, execute `python3 macos/test-update.py` depois de compilar.

## Limites atuais

Ainda faltam a criação de monitores virtuais no Mac, retorno de câmera como dispositivo virtual no Mac, HDR nativo no celular, mais de uma sessão simultânea de acesso rápido, controle completo de periféricos e homologação em hardware. O Android combina Views e Compose, com SurfaceView e MediaCodec para vídeo. A saída usa Oboe e recorre a AudioTrack quando a rota de baixa latência fica indisponível. A CLI Linux ARM64 passou nos ensaios em máquina virtual, incluindo vídeo e áudio nos dois sentidos com o Mac. O pacote gráfico do Linux está descrito em [29-linux.md](29-linux.md). Os drivers e os pares Windows, Linux e macOS exigem verificação física. Consulte a matriz em `docs/08-backlog.md`.

## Salas com clientes pareados

No Mac, abra **Compartilhar este Mac**, escolha o endereço da rede e o monitor e clique em **Criar sala**. Selecione de dois a quatro aparelhos registrados. A sala não aceita senhas nem novos registros. Para convidar outro aparelho, feche a sala e faça o registro pelo painel principal.

1. Para testar sem mostrar conteúdo pessoal, escolha **Demonstração compartilhada** ou **Demonstrações independentes**. O padrão é a demonstração compartilhada.
2. Para exibir conteúdo real, selecione **Tela ou app compartilhado**. A tela inteira inclui as notificações. Para restringir a imagem, selecione um aplicativo. Ao compartilhar só um aplicativo, o áudio global fica desligado. O controle exige um vínculo de controle, autorização de Acessibilidade e a opção de controle marcada. Em **Apps independentes**, escolha um aplicativo diferente para cada pessoa. Esse último modo é experimental.
3. Confira a qualidade e o consumo de vídeo estimado. Clique em **Abrir sala**. Nos aparelhos, abra o endereço já registrado em até dois minutos. O painel usa o mesmo IP e a porta UDP 4343 para todos. A descoberta usa 4344. O endereço 127.0.0.1 só atende testes no próprio computador.
4. Acompanhe a lista de participantes. **Dar controle** e **Retomar** mudam quem pode enviar comandos. **Retirar** encerra só a vaga daquela pessoa. Para entrar outra vez depois de sair, abra uma sala nova. **Encerrar sala** interrompe a transmissão para todos.

No modo compartilhado, a sessão começa como **Observador**. O computador pode conceder controle a um registro compatível com `grant nome` e retirar com `release`. Ao observar, o cliente oculta os botões de controle e o transporte descarta a entrada. O modo de sala desativa microfone, prévia da câmera, texto e catálogo.

Se a rede atrasar, o aparelho envia só a posição mais recente do ponteiro e dos analógicos. Apertar e soltar teclas e botões nunca é descartado nem reordenado. Se mesmo assim os comandos acumularem, a sessão solta tudo, encerra e informa o motivo. Teclas mantidas continuam apertadas no computador enquanto o app estiver na tela e em foco. Pausar ou sair do foco solta tudo.

Na CLI, cada vaga usa uma porta UDP por padrão. Para usar a mesma porta com registros do mesmo Mac, defina `STREAM_ROOM_LAN=1` e use a porta 4343. Na CLI do Mac, a sala compartilhada e a transmissão independente são comandos separados. Estes exemplos usam apenas o próprio Mac e exigem vínculos chamados `alpha` e `beta`.

```sh
cd "$HOME/Applications/Stream.app/Contents/MacOS"
./stream room demo 127.0.0.1:4343 alpha beta
./stream isolated demo 127.0.0.1:4343 alpha beta
```

Execute um comando por vez. O segundo inicia uma fonte por receptor autenticado. Defina `STREAM_ROOM_KBPS` para limitar a banda total e `STREAM_KBPS` para a taxa de vídeo por receptor. Com orçamento explícito, o modo independente recusa iniciar se não houver capacidade para todas as vagas. Os comandos `revoke nome` e `quit` encerram uma sessão e a sala, respectivamente. A revogação da vaga vale só para a sala atual.

O modo experimental `isolated apps` recebe pares `nome=PID`, um processo diferente por pessoa. Só permite visualização. O áudio do sistema fica desligado e o host verifica se o PID continua associado ao processo inicial. O teste de duas janelas simultâneas encontrou uma recusa do ScreenCaptureKit. Use a demonstração sintética para verificar a separação das fontes.

```sh
python3 ferramentas/m7-room.py --isolated
python3 ferramentas/m7-room.py --lan --panel
python3 ferramentas/m7-room.py --lan --isolated
python3 ferramentas/m7-room.py --mobile ios UDID
python3 ferramentas/m7-room.py --mobile android emulator-5554
```

### Teclado e controles físicos

No iPhone e no iPad, a sessão mantém o mesmo controle enquanto ele estiver conectado. Ao trocar de controle ou retornar à sessão, solte botões e gatilhos e centralize o analógico direito antes de voltar a usá-los. O teclado tem estado independente. No Android, desconectar um controle preserva as teclas de outros dispositivos e os toques ativos na tela. Perder o foco cancela o gesto em andamento.

### Abrir e retomar aplicativos no Mac

1. Antes de compartilhar, selecione o aplicativo que vai receber comandos. Com **Mostrar só o aplicativo selecionado** desligado, use **Escolher apps…** para montar a lista. Lembre que a tela inteira pode mostrar outras janelas.
2. No celular registrado com controle, habilite a biblioteca para a próxima sessão e conecte. Abra **Aplicativos**. Escolha **Abrir** para iniciar ou **Retomar** para trazer ao primeiro plano. Em um host antigo, confira o resultado no próprio Mac.
3. No Mac, confira o caminho e aprove ou recuse. Abrir outro aplicativo não transfere o controle do jogo para ele.
4. Para fechar, salve a partida e escolha **Encerrar…** no iOS ou **Fechar** no Android. Confirme no celular e depois no Mac. A opção aparece somente para uma instância que o Stream iniciou durante esse compartilhamento. Se o aplicativo perguntar sobre alterações não salvas, responda no Mac. O Stream não força a saída.

Reconectar e habilitar a biblioteca novamente permite retomar o mesmo processo enquanto o compartilhamento estiver ativo. **Parar** no Mac descarta a lista e a autorização de fechamento. Os aplicativos continuam abertos. Se um pedido ficar sem resposta, confira o estado no Mac antes de repeti-lo.

### Validação da biblioteca móvel em loopback

O teste local usa mídia sintética, QUIC e duas entradas de catálogo em memória. O processo de teste não inicia aplicativos do usuário. O comando de catálogo fica restrito a endereços de loopback no binário Rust de depuração. O host de produção do Mac continua exigindo aprovação local.

1. Compile a CLI com `cargo build --locked --bin stream`.
2. Execute `python3 mobile/ios/session-ui.py UDID --catalog` no simulador. O teste abre o catálogo, verifica a recusa do segundo item, abre o primeiro, cancela o encerramento e coloca o app em segundo plano. A retomada não reaproveita a autorização. Uma nova conexão com a biblioteca habilitada permite retomar e encerrar o primeiro item.
3. Para verificar a mensagem de acesso indisponível use `python3 mobile/ios/session-ui.py UDID --catalog-denied`. Esse teste também usa o binário de distribuição em `target/release/stream`. Use `--no-build` somente após compilar os mesmos fontes com `build-for-testing`.
4. Com o APK de depuração instalado no emulador descartável e o ADB no PATH, execute `python3 mobile/android/catalog-quic.py emulator-PORTA`. O script usa o endereço do host do emulador e uma porta local reservada para o teste.

Na produção, se o Mac não autorizar a biblioteca, o cliente informa a indisponibilidade. No iPhone e no iPad, uma lista vazia e a demora de mais de oito segundos na entrega têm mensagens próprias. Uma lista válida recebida depois desse prazo ainda pode ser usada na mesma sessão autorizada.

## Revogação durante a sessão

O cliente pode interromper o microfone e a câmera separadamente. A ponte nativa recebe uma máscara por sessão em `stream_revoke_capture` (1 para microfone, 2 para câmera, 3 para ambos). A revogação é definitiva naquela conexão. Para voltar a compartilhar um sensor revogado, inicie uma nova sessão e autorize o acesso. Uma aprovação atrasada do host não reativa o sensor.

A ponte filtra a produção e o envio de dados aguardando na fila. Bytes já enviados ou em transmissão podem chegar ao destino. A conversa por texto e os comandos autorizados permanecem disponíveis. No iOS, interromper o áudio revoga o microfone e pausar a sessão revoga ambos. No Android, o fechamento da sessão e a revogação usam o mesmo bloqueio de curta duração para evitar acesso ao identificador nativo já liberado.

## Medição de autonomia

No iPhone ou iPad, abra **Ajustes → Autonomia** e ative **Medir a próxima sessão**. No Android, abra **Ajustes** e marque **Medir próxima sessão**. Escolha o perfil antes de conectar. A medição é opcional e vale para uma conexão. No iOS a tela permanece ligada durante a medição, e o app restaura a configuração anterior ao sair.

Ao encerrar, volte a **Autonomia** no iOS e toque em **Salvar CSV**. No Android use **Ajustes → Salvar diagnóstico medido (CSV)**. No modo de brilho automático do Android, o campo de brilho fica vazio. Salve antes de encerrar o app e descarte a medição em memória para liberar a próxima. Descartar não remove arquivos já salvos. Sem a exportação, encerrar o processo pode perder os dados.

O resumo do iOS mostra a média da sessão e, a partir de duas amostras aos 30 minutos ou depois, a média sustentada. A queda de bateria só aparece quando todas as leituras estão disponíveis, sem carregamento ou aumento de carga. O resumo avisa quando há mais de 45 segundos entre amostras ou pelo menos 30 segundos sem avanço na contagem de quadros.

A amostragem nominal é de 30 segundos, com leituras adicionais no início e no fim. Campos indisponíveis ficam vazios. No iOS, o contador inclui quadros distintos concluídos pelo Metal. Redesenhar o mesmo quadro durante uma rotação não aumenta a média. No Android, ele conta os envios ao renderizador. Nenhum desses indicadores comprova a apresentação física na tela. O nível térmico é uma categoria do sistema e não uma leitura em graus. Não compare os níveis de plataformas diferentes.

Para comparar os perfis no mesmo aparelho, mantenha a mesma cena, resolução, rede, brilho fixo, modo de energia do sistema e carga inicial. Execute oito horas em cada perfil sem conectar a um carregador. Use nomes locais sem IP, SSID ou número de série.

```sh
python3 ferramentas/g08-field.py auto.csv economy.csv --device modelo --scene demo --network wifi
```

Um CSV sozinho produz um relatório parcial. O código de saída 0 indica que a comparação está disponível, 1 indica dados parciais e 2 indica entrada inválida. A ferramenta sinaliza intervalos maiores que 45 segundos, pausas, ausência de quadros e leituras incompatíveis. A estimativa usa a redução relativa do consumo em pontos percentuais por hora. Os testes de teclado, controle físico e temperatura externa são separados.
