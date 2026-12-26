# Primeira partida com o Mac e um celular ou tablet

Este roteiro usa a versão local de desenvolvimento 0.2.0. Você precisa do Mac Apple Silicon onde o projeto foi compilado, com FFmpeg e as bibliotecas usadas na compilação, de uma rede local de confiança e de um Android ARM64, iPhone ou iPad. A versão ainda está em teste em aparelhos físicos.

## Instalar as duas cópias

No Mac, encerre o Stream. No Terminal, abra a pasta do projeto que contém `planejamento.json`. Confira os pacotes locais.

```sh
(cd dist/local/stream-0.2.0 && shasum -a 256 -c SHA256SUMS)
```

Prossiga apenas se todos os arquivos indicarem `OK` e você conhecer a origem da cópia. A conferência detecta corrupção. O instalador do Mac usa o aplicativo já compilado em `target/Stream.app`, separado desses pacotes. Se ele estiver ausente, consulte [a preparação do Mac](24-macos.md).

```sh
bash macos/install-local.sh && open "$HOME/Applications/Stream.app"
```

**No iPhone ou iPad**, use uma compilação de desenvolvimento assinada para o aparelho. Siga [os requisitos de assinatura e instalação](27-mobile.md) e permita Rede Local quando o sistema pedir. O pacote do simulador funciona apenas no Mac. O ZIP sem assinatura não pode ser instalado diretamente no aparelho.

**No Android**, copie `dist/local/stream-0.2.0/Stream-Android-arm64-debug.apk` para a pasta Downloads do Android por USB. No gerenciador de arquivos, abra o APK e toque em **Instalar**. Se precisar autorizar essa fonte, retire a autorização após a instalação. Em aparelho administrado com instalação bloqueada, interrompa o teste.

## Conectar e jogar

1. Abra o jogo no Mac. No Stream, escolha **Compartilhar este Mac** e selecione o endereço privado da rede e a tela do jogo. Em **Permissões…**, confira Gravação de Tela e Acessibilidade. Para aceitar comandos, autorize o auxiliar de entrada em **Ajustes do Sistema → Privacidade e Segurança → Acessibilidade**.
2. Selecione o jogo e marque **Mostrar só o aplicativo selecionado**. Essa opção desliga o som do sistema. Ao transmitir a tela inteira, outras janelas e notificações podem aparecer. Deixe câmera, microfone e troca de texto desligados se não precisar deles. Clique em **Compartilhar**.
3. Abra **Computadores** e toque em **Buscar** no iPhone ou iPad, ou **Buscar na rede** no Android. Se o Mac não aparecer, use **Adicionar por IP** com o endereço escolhido no Mac, sem porta. Deixe o convite vazio e toque em **Conectar**. Confira se os códigos coincidem nos dois aparelhos antes de clicar em **Registrar**. Se os 60 segundos expirarem, solicite outro código.
4. Volte ao jogo no Mac e mantenha a janela em primeiro plano. Use o ponteiro do celular para escolher uma opção no menu do jogo. Confira se a mesma ação aparece nas duas telas. Se houver imagem sem controle, confira Acessibilidade e o aplicativo escolhido. Um vínculo criado em **Somente visualizar** exige revogação e novo registro para liberar comandos.

## Encerrar e testar a revogação

**Pausar neste aparelho** no iPhone e iPad e **Pausar** no Android mantêm a transmissão. Para voltar, toque em **Retomar sessão**. Se o app foi para segundo plano, use **Reconectar** no iOS ou **Retomar** no Android para reabrir uma sessão registrada. Convites temporários e senhas não oferecem essa opção. **Sair** encerra a sessão. **Parar** no Mac interrompe o serviço e mantém os registros. Salve a partida e feche o jogo separadamente.

Para retirar a autorização, selecione o aparelho no Mac e clique em **Revogar acesso**. Com o compartilhamento ativo, tente reconectar pelo endereço salvo. O vínculo antigo deve falhar ou exigir novo registro. Não aprove uma nova solicitação durante esse teste. No iPhone ou iPad, em **Computadores**, deslize o registro para a esquerda e confirme **Esquecer computador**. No Android, abra **Perfil → Esquecer** e confirme para remover o registro local.

## Diagnosticar e recuperar

- **Mac ausente na lista.** Confira se os aparelhos estão na mesma rede e se a rede permite comunicação entre eles por UDP 4343 e 4344. O endereço 127.0.0.1 aponta para o próprio aparelho.
- **Certificado alterado.** Confirme a identidade do Mac pessoalmente. Revogue o registro anterior, esqueça o endereço no celular e repita o registro. Se houver outros vínculos, pare o compartilhamento e marque **Registrar outro aparelho** antes de compartilhar novamente.
- **Relatório local.** Na janela principal do Mac, clique em **Diagnóstico…**. Revise a prévia, clique em **Salvar JSON…** e escolha Documentos. Abra `Stream-diagnostico.json` para conferir os resultados. O teste simula 20 condições de rede e inclui dados do sistema e do executável. A conexão da partida não é medida. Nada é enviado automaticamente.
- **Falha após atualização.** Encerre o Stream e execute `ls dist/local/rollback` na pasta do projeto. Escolha uma cópia conhecida com `Stream.zip` e `Stream.sha256`. Substitua `ID_DA_COPIA` pelo nome dessa subpasta em `bash macos/install-local.sh --restore ID_DA_COPIA`. Se não houver cópia, a restauração por ID está indisponível. Depois de restaurar, reabra o aplicativo em `~/Applications`, confira as permissões e teste a conexão. O perfil e as Chaves permanecem.
- **No Windows x64.** Para atualizar com manifesto Ed25519 e backup automático, execute `.\Atualizar.ps1 -InstallDir <pasta> -UpdateDir <pacote> -Channel beta|stable -PublicKey <chave.pub>`. Para reverter uma atualização preservando `%LOCALAPPDATA%\stream`, use `.\Atualizar.ps1 -InstallDir <pasta> -Restore <ID_DA_COPIA>`. Consulte [os resultados Windows](31-validacao-windows.md).

## Usar Windows, Linux ou uma TV

- **Windows.** Siga [a instalação](../windows/setup/CONTINUAR.md) e abra o Stream. Compartilhe pela aba do computador e aprove o aparelho quando o código aparecer.
- **Linux.** Copie `Stream-x86_64.AppImage`, permita a execução e abra. Para receber teclado, mouse e controle, execute uma vez com `--install-input`. No Wayland, o sistema pergunta qual tela mostrar. Detalhes em [Linux](29-linux.md).
- **Android TV, Google TV e Fire TV.** Instale o mesmo APK do Android e siga [o guia da TV](33-android-tv.md). O controle remoto move o ponteiro e **Voltar** abre o painel com **Sair**.
- **Apple TV.** Exige compilar no Xcode com sua conta. Siga [o guia da Apple TV](34-apple-tv.md).
- **Samsung e LG.** Abra o endereço da sala terminado em `/tv` e digite no computador o código mostrado. Exige HTTPS. Siga [o guia das TVs](32-tv-web.md).

Em todos, o acesso aprovado aparece na lista de aparelhos do computador e pode ser revogado ali.

## Desinstalar

No Windows, encerre o Stream e apague a pasta de instalação. No Linux, execute o AppImage com `--remove-input` e `--uninstall` e apague o arquivo. Na TV, desinstale pelo menu de aplicativos dela.


Revogue o acesso e esqueça o perfil antes de remover os aplicativos. No iPhone ou iPad, mantenha o ícone pressionado, escolha **Remover App** e depois **Apagar App**. No Android, pressione o ícone do Stream e escolha **Desinstalar**. Apague o APK de Downloads se desejar. No Mac, pare o serviço e encerre o aplicativo. No Finder, use **Ir → Ir para a Pasta…**, abra `~/Applications` e mova apenas `Stream.app` para o Lixo. Em Privacidade e Segurança, retire as permissões que concedeu ao Stream e ao auxiliar.

A remoção do aplicativo pode deixar dados nas Chaves e no perfil. As cópias de recuperação, os arquivos do projeto e o relatório salvo permanecem separados. Consulte os [resultados e limites desta versão](28-validacao-local.md) antes de usar o sistema em uma partida longa.
