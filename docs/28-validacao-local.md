# Validação local de desenvolvimento

Esta rodada usou o Mac Apple Silicon, Xcode 27.3, simuladores iOS 27.2, emulador Android ARM64 e uma cena sintética. Os resultados medem execuções locais curtas. Nenhuma medição de rede substitui a latência botão até pixel medida por sensor.

| Ensaio | Resultado observado |
|---|---|
| Cargo no workspace com todos os recursos | 70 passaram, 2 ignorados por desenho. O auxiliar de processo é chamado pelo teste pai. O teste quick foi executado separadamente ao lado do binário. |
| Clippy, formato e Windows GNU | Clippy sem avisos, formato válido e compilação da CLI Windows x64 para x86_64-pc-windows-gnu. Sem execução no Windows. |
| ABI e autorização | 1.000 ciclos da ABI do engine, 100 de cancelamento móvel. Revogação da sessão, renovação e recusa de convite antigo. |
| Mac com cena de 5 s | RTP1 entregou 3.163 blocos e o modo confiável entregou 3.160. Zero perdas em ambos. |
| Stream.app e Metal | 300 quadros decodificados, 210 submetidos e 90 substituídos por quadros mais novos. 3.175 blocos de transporte sem perda. Os números variam conforme a carga do Mac. |
| Captura da tela do Mac por 6 s | ScreenCaptureKit e VideoToolbox, verificação local com FFmpeg, 2.911 blocos sem perda. |
| iPhone e iPad | Builds para simulador e iphoneos. Vídeo da demonstração nos dois simuladores. Registro, reconexão e revogação no iPhone com Chaves de teste e captura local. |
| Android | APK debug ARM64 no emulador. Imagem distorcida no primeiro teste corrigida com dimensões SPS e parâmetros do codec. Sessão repetida com a imagem correta. O emulador também apresentou lentidão no boot frio. |
| Orçamento de 4.500 kbps | 3.842 kbps pelo caminho confiável e 3.959 kbps pelo RTP1, sem perda de blocos. |
| Web | Chrome direto e WebKit 26 com TURN local passaram por autenticação, vídeo, áudio, arquivo, texto, controle e revogação. WebKit direto ficou em negociação na primeira rodada e passou na rodada de rede abaixo. O problema inicial de perfil do Firefox foi corrigido na segunda rodada. |
| Laboratório de 12 s | Sem perda induzida, WebRTC decodificou 358 quadros e QUIC entregou 3.350 blocos. Com RTT configurado de 30 ms e perda de 1%, WebRTC decodificou 333 quadros e reportou 5 perdas. QUIC entregou 3.363 blocos sem perda final. As unidades são diferentes. |

A primeira tentativa de teste de tela encerrou o transmissor à força e provocou timeout no receptor. A opção STREAM_LIMIT no auxiliar Mac agora finaliza a captura e esvazia o encoder. O teste atual exige encerramento normal. O teste móvel de áudio e texto usa pacotes de laboratório. Não comprova a saída acústica, a qualidade do microfone ou um cabo virtual.

Os resultados selecionados ficam em `evidencias/local-mobile`. Os scripts de reprodução estão no guia mobile e em `ferramentas`. Para os ensaios de rede configure PROFILE=release, use REPORT_DIR=runs/mac e execute wire-test.py e m7_lab.py. Para WebKit com relay local execute `PROFILE=release python3 ferramentas/browser-turn.py webkit` com o motor do Playwright instalado.

Continuam pendentes a entrada no Mac com Acessibilidade, os ensaios térmicos e de autonomia, os pares entre computadores separados, o funcionamento em redes externas, o ensaio por sensor, a estabilidade de 24 e 72 horas, a revisão de segurança e a distribuição aprovada.

## Segunda rodada no Mac

Os números abaixo são de execuções distintas. O primeiro quadro de resultados permanece como referência da rodada anterior, com a contagem do workspace atualizada. Os arquivos em `evidencias/local-mobile` incluem os resultados brutos selecionados. O ensaio de tela descarta a imagem após a decodificação.

| Recurso | Resultado e alcance |
|---|---|
| Núcleo | 17 testes de engine, 5 do launcher, 33 de desktop, 3 de acesso e 7 de mobile passaram. O teste quick passou separadamente. |
| Captura restrita | Com a janela visível, 95 quadros decodificados na última repetição. Aplicativo e monitor inválidos retornaram erro e zero quadros. Uma janela oculta pode deixar de produzir imagem até voltar à tela. O filtro de aplicativo desativa o áudio global. |
| Imagem | O Mac recebeu 5.526 blocos da captura. O player Metal decodificou 300 quadros, submeteu 208 e substituiu 92 por quadros mais recentes. Recebeu 3.165 blocos sem perda. |
| Qualidade | VideoToolbox confirmou 8.000 → 6.400 → 7.200 → 8.000 kbps e recusou 9.000 acima do limite. H.264, HEVC Main10 e HEVC HDR experimental entregaram respectivamente 5.375, 6.555 e 3.015 blocos sem perda. |
| Limites de imagem | O analisador identificou PQ e BT.2020. O player converte para SDR. Os arquivos sintéticos de 4K, 8K e 240 fps demonstram codificação e leitura. Exibição sustentada e luminância real seguem em aberto. A tentativa de 4:4:4 produziu 4:2:0. |
| Sala | Quatro clientes com fonte única. Observador sem controle, revogação e retorno após falha da troca de controle em 1.615 ms. Dois receptores entregaram 8.787 e 7.539 blocos sem perda. O limite de banda restringe a admissão. Faltam fontes independentes e isolamento de periféricos por sessão. |
| iOS e iPadOS | Vídeo e credenciais distintas nos simuladores iPhone 18 Pro e iPad Pro de 13 polegadas. Após revogar um, o outro reconectou. A senha fixa de laboratório permitiu duas entradas de convidado. |
| Android | Após separar a recepção QUIC da decodificação e limitar a fila a seis quadros, o emulador ARM64 passou no teste de vídeo após reinicialização a frio. Os cinco testes adicionais de H.264 passaram, incluindo recorte, cabeçalhos separados, quadros de recuperação e entradas inválidas. Lint encontrou 35 avisos e zero erros. O teste de saída envia 24.000 quadros PCM silenciosos ao Oboe separadamente da transmissão. Na execução a frio antes da correção do teclado, a fila entregou 23.760. Após ajustar a fila, as escritas parciais e o esvaziamento do teste, o Oboe aceitou os 24.000 quadros. O teste mede aceitação dos dados e não avalia qualidade acústica. Um alerta do System UI do emulador apareceu sobre o vídeo em uma execução. O roteiro agora também verifica o foco da janela durante a reprodução. A repetição após reiniciar o emulador passou com o vídeo visível, sem o alerta, e 24.000 quadros de áudio aceitos. |
| Acesso | Senhas incorretas e expiradas recusadas. Testes de senha fixa e rotativa usaram dados de laboratório. O convidado apenas visualiza. Nenhuma senha permanente foi configurada no perfil pessoal. |
| Preferências e sensores | Transferência manual de preferências e validação local de formato. Indicadores de RTT e estado térmico disponíveis. Giroscópio, controles, consumo e sessão de oito horas precisam de aparelhos físicos. |
| Web | Chrome e Firefox diretos passaram. Com TURN local, Chrome e WebKit passaram e Firefox encerrou antes da reprodução na primeira rodada. O ajuste do laboratório está descrito abaixo. WebKit direto continuou sem vídeo no ensaio inicial. No Chrome, um convidado que não respondeu foi desconectado após 20 s enquanto o primeiro manteve a sessão e o controle. A cota de teste de 1 MB interrompeu a sessão. A amostragem permite ultrapassagem entre leituras. O custo exibido é estimado. |
| Estabilidade | A cena de 120 s a 30 fps entregou 72.643 blocos sem perda, com pico de memória residente conjunto de 77.250.560 bytes. O mesmo executável instalado entregou 5.970 blocos em 10 s sem perda. Após a atualização do cliente web, o novo executável instalado entregou 8.999 blocos em 15 s sem perda. O ensaio de 24 h foi reiniciado para medir essa versão. |

Para repetir o ensaio longo use `python3 macos/soak.py --seconds 86400 --bundle "$HOME/Applications/Stream.app"`. Acompanhe `runs/mac/soak-86400-30/memory.csv` e `verify.log`. O script só grava result.json após o encerramento normal e as verificações finais. A suspensão do Mac pode invalidar o ensaio. Ainda falta validar 72 horas no desktop de referência.

## Áudio móvel de ponta a ponta

O ensaio mais recente substitui a injeção de silêncio como prova principal. A fonte sintética produz áudio Opus em MPEG-TS. O cliente decodifica a trilha, verifica a presença de sinal e silencia a saída do teste. Os caminhos de áudio do desktop em datagramas permanecem separados.

| Cliente | Recebidos | Agendados ou aceitos | Observação |
|---|---:|---:|---|
| iPhone 18 Pro simulado | 384.000 | 376.800 | Retomada automática e manual, sem reativar microfone |
| iPad Pro 13 simulado | 384.000 | 376.800 | Mesmas verificações de interrupção e remoção de fones |
| Android ARM64 emulado | 480.000 | 476.880 | 3.120 descartados pela fila limitada, nenhuma escrita parcial |

Os testes Apple simularam a interrupção na entrada do aplicativo. A diferença de 7.200 quadros corresponde a 150 ms a 48 kHz. Sob carga simultânea de compilação e emulação, uma execução anterior no iPad ficou abaixo do limiar, com 318.240 quadros agendados. O teste repetido isoladamente passou. Os resultados medem entrega ao mecanismo de áudio, sem avaliar alto-falante, ligação real, saída Bluetooth ou autonomia. O ensaio isolado de 24.000 quadros da tabela anterior é histórico.

## Matriz de interoperabilidade F06

| Host e cliente | macOS | Windows | Linux |
|---|---|---|---|
| macOS | Loopback H.264 e HEVC | Pendente | H.264 e Opus, VM ARM64 |
| Windows | Pendente | Pendente nesta rodada | Pendente |
| Linux | H.264 e Opus, VM ARM64 | Pendente | RTP1 e confiável, VM ARM64 |

Esta tabela registra a rodada no Mac. Os pares entre Windows e Linux foram aprovados depois, em x86_64, e estão em `evidencias/interop/matriz.json`. Execute `python ferramentas/interop.py --help` para repetir ou acrescentar o Mac.

No Debian ARM64 virtualizado passaram 63 testes Rust, incluindo transporte, controle, permissões e mídia. O ensaio entre sistemas usou uma porta virtio privada e endereços de loopback. Em Linux, RTP1 entregou 2.976 blocos e o transporte confiável 2.970. O Linux enviou 2.963 ao Mac e recebeu 2.965 dele. As quatro execuções terminaram sem perda final. A ausência do portal gráfico produziu recusa de captura. Consulte [Linux e reprodução no Mac](29-linux.md). A instalação e restauração locais foram testadas no Mac. A compilação cruzada para Windows GNU gerou um executável PE32+ x64. O binário não foi executado no macOS. Para cada par físico ainda é necessário registrar instalação, negociação e retorno a H.264, interrupção da rede, reconexão, entrada e remoção. Os testes móveis de reconexão cobrem outro caminho.

## Decisão de interoperabilidade J07

Manter o protocolo próprio conforme a estratégia de produto. Os clientes Moonlight e Artemis não se conectam diretamente ao host Stream. O cliente Stream não se conecta diretamente aos hosts Sunshine ou Apollo. Nenhum componente desses projetos foi incorporado nesta rodada. Um adaptador teria custo alto porque exigiria outro fluxo de autenticação, transporte, negociação de mídia, mapeamento de controles e testes por versão. Cada dependência e forma de distribuição exigiria revisão de licença. Não há aprovação para redistribuição de código legado. Reabrir se houver requisito concreto de compatibilidade com a base instalada.

## Critérios de entrega I02 e I05

O inventário de dependências por alvo, a assinatura ad hoc e os testes locais de recusa de acesso ajudam na revisão. Ainda faltam auditoria independente, revisão de licenças e assinatura para distribuição. O teste isolado de atualização recusou o aplicativo alterado e o resumo inválido, reverteu uma falha após a troca, preservou o arquivo de perfil e restaurou a versão anterior por ID.

Manter o canal local até aprovação explícita. Antes do primeiro lote, exigir artefato autenticado, cópia recuperável e resultados da matriz e dos ensaios longos. Suspender o lote ao primeiro caso confirmado de acesso indevido, corrupção do perfil, falha de reversão ou perda de controle após revogação. Suspender também se duas tentativas consecutivas de abrir ou reconectar falharem em uma configuração antes aprovada. Restaurar o canal anterior e repetir os testes afetados antes de retomar. Nenhuma publicação foi feita.

## Comparação de codecs e reprodução móvel E02

O teste `python3 macos/test-fidelity.py` gera uma cena SDR de 1280 × 720 com movimento, oito amostras de cor e quatro linhas de texto de 12 a 24 pontos. Usa a mesma referência de oito bits e 90 quadros a 30 fps, com alvo constante de 4.000 kbps. O FFmpeg compara a saída decodificada em 4:2:0 de oito bits com a referência. O Vision lê o recorte do quadro 45, ampliado duas vezes, sem correção de linguagem. Os valores por componente estão em `evidencias/local-mobile/fidelidade-sdr.json`.

| VideoToolbox | kbps medidos | PSNR médio em dB | SSIM | Linhas exatas |
|---|---:|---:|---:|---:|
| H.264 High | 4.026 | 48,847 | 0,998878 | 4/4 |
| HEVC Main | 4.032 | 50,043 | 0,998773 | 4/4 |
| HEVC Main 10 | 4.020 | 49,991 | 0,998582 | 4/4 |

O Main 10 aqui recebe uma conversão de SDR. Esse ensaio não mede a reprodução HDR nem o ganho sobre uma fonte de dez bits. Os indicadores divergem sobre qual codec mantém mais detalhe e o H.264 continua como padrão.

Os testes de `mobile/ios/smoke.py` aceitam o identificador do simulador seguido de `h264`, `hevc` ou `fallback`. O último pede HEVC no Mac e simula um cliente que o recusa. O iPhone 18 Pro e o iPad Pro de 13 polegadas decodificaram 480 de 480 quadros em cada modo, com retorno confirmado a H.264. A capacidade declarada foi controlada no simulador de depuração. O build para iphoneos compilou sem assinatura. Ainda faltam medições em aparelhos reais.

O emulador Android ARM64 anunciou HEVC pelo decodificador Goldfish que não entregou quadros. O cliente exclui esse componente e verifica o formato nos demais. O teste `mobile/android/smoke.py emulator-5554 --hevc` usou o decodificador Android. Após esvaziar a fila no término normal, os dois testes entregaram 300 de 300 quadros ao Surface, sem comprovar tempos de apresentação. O Oboe aceitou 473.760 de 480.000 quadros de áudio com HEVC e todos com H.264. Passaram oito testes de parâmetros de vídeo, com zero erros e 34 avisos no lint. Os contadores desta rodada estão em `evidencias/local-mobile/codecs.json`.

## Salas e isolamento J05

A CLI macOS tem um modo independente que mantém uma conexão, uma fila de vídeo e um encoder por vaga. A sessão começa só após autenticação e nova conferência do vínculo. Em caso de saída, revogação ou falha de um emissor, o outro mantém sua própria fonte.

- O teste de quatro clientes reservou banda, recusou um orçamento insuficiente e negou uma tentativa de controle. Um receptor foi suspenso e outro teve a vaga revogada. Os dois restantes receberam 4.807 e 5.024 blocos, sem perda. As cenas de 640 e 704 pixels de largura chegaram aos respectivos destinos com tons de 440,10 e 550,03 Hz. O resultado está em `evidencias/local-mobile/isolated.json`.
- O teste opcional de dois aplicativos sintéticos com janelas coloridas foi interrompido pelo ScreenCaptureKit, com erro -3801. O ensaio não confirmou o isolamento visual entre aplicativos. As permissões do sistema foram mantidas. O modo independente bloqueia controle e captura de áudio global. Áudio real por aplicativo e periféricos físicos simultâneos continuam pendentes.
- Na sala compartilhada, a retomada após falha na troca de controle levou 1.611 ms. Os dois receptores que ficaram até o fim receberam 8.802 e 7.555 blocos sem perda. Ver `evidencias/local-mobile/room-36.json`.
- O iPhone simulado e o Android emulado entraram como observadores e confirmaram duas concessões de controle por sessão. O host liberou o controle duas vezes. Os receptores decodificaram 480 e 300 quadros de H.264 e receberam 384.000 e 480.000 quadros de áudio, respectivamente. Os testes usam uma fonte sintética e não injetam comandos em aplicativos pessoais. Ver `evidencias/local-mobile/room-mobile.json` e as imagens de observação.

## Instalação e regressão após integrar as salas

O aplicativo instalado foi comparado com o pacote local, com assinatura ad hoc verificada. O ensaio de 60 segundos entregou 36.213 blocos sem perda. A medição de 24 horas que já estava em curso pertence ao binário anterior, inclui suspensão do Mac e não comprova 24 horas de execução contínua da nova versão. Ver `evidencias/local-mobile/installed-60.json`.

A nova suíte local tem 66 testes Rust aprovados, incluindo a verificação da identidade de um processo do Mac. O teste isolado de instalação, rejeição de pacote alterado e recuperação passou. A suíte na VM Linux ARM64 manteve 60 aprovações, com 2.943 blocos de Linux para Mac e 2.974 na direção inversa sem perda. Ver `evidencias/local-mobile/linux-36.json`. O executável Windows x64 foi recompilado e vinculado no Mac. A execução com DXGI e placas físicas continua pendente.

## Painel de salas do Mac e porta compartilhada H05 e J05

O teste de interface `python3 ferramentas/m7-room.py --lan --panel` usou um serviço temporário nas Chaves, dois clientes locais e uma fonte sintética. Verificou a recusa de duplicatas na seleção, o aviso de tela inteira, a ausência de controle para o visualizador, a concessão e a retomada do controle, a retirada de um participante e a reabertura em modo independente. As imagens `sala-configuracao.png` e `sala-ativa.png` em `evidencias/local-mobile` foram geradas pelo próprio painel com dados de teste.

- Quatro clientes usaram 127.0.0.1 na porta 4343. A descoberta respondeu na porta 4344. Uma segunda tentativa com o mesmo registro foi recusada sem ocupar a vaga de outro aparelho. A recuperação do controle demorou 1.619 ms no teste com o cliente suspenso. Ver `room-lan.json`.
- Na sala independente, as duas fontes que ficaram ativas entregaram 4.797 e 5.000 blocos sem perda. O teste verificou as larguras de imagem e frequências distintas. Ver `isolated-lan.json`.
- O iPhone e o Android, em execuções separadas com os mesmos parâmetros de rede, decodificaram 480 e 300 quadros. Ambos confirmaram duas concessões de controle. Ver `room-panel.json`. O teste não cobre aparelhos físicos na rede Wi-Fi.
- O teste de interoperabilidade com Linux registrou uma espera indevida na leitura UDP após a conclusão da VM. A ponte agora volta a consultar a porta virtual quando a notificação UDP não tem dados. A repetição com o novo Mac instalado entregou 2.974 e 2.976 blocos de Mac para Linux e 2.953 de Linux para Mac, sem perda. As verificações do término dos dois processos e do marcador de sucesso continuam obrigatórias.

O novo pacote com **Criar sala** passou na verificação de assinatura, na comparação com a instalação e no teste de recuperação isolada. A execução de 90 segundos do binário instalado entregou 54.353 blocos sem perda e teve pico de memória residente de 76.595.200 bytes. O registro em `installed-90-43.json` identifica a versão medida. A bateria de 24 horas da versão anterior permanece separada.

## IPv6 local, navegadores e atualização autenticada

O app instalado no Mac foi conferido com `codesign --verify --deep --strict` e comparado com a pasta de compilação. A transmissão sintética de 90 segundos entregou 54.318 blocos sem perda. O pico de memória residente foi de 76.808.192 bytes. O arquivo `installed-90.json` identifica o executável. A série anterior de longa duração passou por suspensão do Mac e usa outro executável. Ela não comprova 24 horas contínuas.

- O painel de sala e os dois modos de transmissão passaram em `::1`. Na sala compartilhada, o retorno após uma troca de controle malsucedida levou 1.608 ms. Os dois receptores medidos receberam 8.814 e 7.563 blocos. Nas fontes separadas receberam 4.800 e 5.016 blocos, com imagens e tons distintos. Não houve perda nesses ensaios. Ver `room-ipv6.json` e `isolated-ipv6.json`.
- O iPhone simulado decodificou 480 quadros HEVC. O iPad simulado entrou na sala por IPv6, decodificou 480 quadros H.264 e recebeu duas concessões de controle. A primeira abertura excedeu oito segundos e o teste passou com até 45 segundos para iniciar. O teste do Bonjour rejeitou registros truncados, IPs divergentes, endereços públicos e bytes nulos. A recusa de pareamento não salvou permissões em IPv4 ou IPv6. O emulador Android sob carga decodificou 271 de 300 quadros HEVC por IPv4. Ver `network-45.json`.
- A suíte Rust completa passou em 69 testes no Mac. A máquina virtual Linux ARM64 passou em 63. Na última verificação com Linux como origem foram 2.978 blocos recebidos e com o Mac como origem foram 2.966, sem perdas. A CLI Windows x64 compilou. A execução em Windows ainda depende de outra máquina.
- Chrome, Firefox e WebKit passaram com conexão direta e TURN local. Cada navegador transferiu 3.145.729 bytes com verificação SHA-256 enquanto o vídeo avançava. Na conexão direta, cada um manteve a sessão principal após o prazo de um convidado inativo. No relay, todos passaram no encerramento pela cota. O Firefox usa indicações de dados e pode omitir os contadores de transporte. O laboratório passou a reconhecer esse tráfego e o cliente usa os contadores disponíveis sem somar as mesmas camadas. Ver `*-direct47.json` e `*-relay48.json`.
- O teste do instalador simulou uma atualização beta de 1 para 2 em uma pasta temporária. Recusou chave ausente ou incorreta, canal errado, manifesto expirado, dados adulterados, versão interna divergente e repetição. Restaurou a versão anterior, preservou o arquivo de perfil de teste e confirmou a recuperação após falha induzida. Ver `update50.txt` e o procedimento em [macOS](24-macos.md). Não há chave de produção nem publicação.

Os endereços de loopback exercitam a pilha de rede local. Ainda faltam a passagem por redes distintas e VPN, Safari em aparelho real, permissões do macOS, acessórios físicos e medições prolongadas de energia e latência.

## Repetição com os pacotes atuais

O iPhone simulado voltou a decodificar 480 quadros HEVC em IPv6. O teste decodificou 384.000 quadros PCM e agendou 363.720, com interrupção e retomada manual. No Android o APK final passou em oito testes unitários. O lint caiu de 34 para 12 avisos e registrou zero erros. Restam avisos sobre dependências, ABI, versão alvo, acessibilidade e o uso de commit síncrono ao salvar credenciais.

O Android agora diferencia toque e arrasto, aceita ativação dos controles por clique de acessibilidade e exclui dados locais da transferência entre aparelhos. A fila de vídeo admite até 18 pacotes durante a inicialização do decodificador, por até 600 ms, e volta ao limite de seis. Sob sobrecarga o cliente descarta a sequência incompleta e espera um quadro independente. Em rodadas intermediárias com o emulador instável, a interface do sistema deixou de responder e o vídeo chegou a cair para 134 quadros.

O APK final passou duas vezes com cada codec, com e sem capturas da tela do emulador. O HEVC entregou 300 de 300 quadros nas duas execuções. O H.264 entregou 271 de 300 em ambas e descartou 29 na fila. Todas decodificaram 480.000 quadros PCM por sessão. Ver `final-mobile.json`. A execução anterior de 300 quadros H.264 não garante a mesma cadência em toda execução. O teste de acessibilidade com TalkBack em aparelho físico continua pendente.

## Perfis, reprodução móvel e saída da sessão

A interface do iPhone SE simulado passou pelos testes de acesso manual IPv6, senha, cancelamento, rotação, ajustes, dois computadores e edição de nome após reabrir o app. A mesma sequência passou no iPad. A captura de tela dos testes usa a orientação do dispositivo. No teste com vídeo sintético o iPhone acionou W e espaço, entrou em tela cheia, girou, restaurou os controles e saiu. O Mac confirmou o encerramento normal após 11.830 blocos na repetição. Isso valida os controles na interface e o encerramento no transporte. A injeção em um jogo físico continua pendente.

- [Computadores](../evidencias/local-mobile/ios-computadores.png), [adição](../evidencias/local-mobile/ios-adicionar.png) e [perfis](../evidencias/local-mobile/ios-perfis.png)
- [Paisagem](../evidencias/local-mobile/ios-horizontal.png) e [tela cheia](../evidencias/local-mobile/ios-tela-cheia.png)

A primeira medição de Metal usou o iPhone 18 Pro simulado com HEVC e o iPad com H.264 em sala IPv6. Cada sessão decodificou 480 imagens e 384.000 quadros PCM. No iPhone houve 362 comandos concluídos e 86 redesenhos evitados. No iPad foram 292 e 62. Ambos registraram zero erros do Metal e passaram por interrupção, desconexão de saída e retomada manual. Decodificar, enviar à GPU e exibir no painel físico são medições distintas.

O Mac instalado passou por 120 segundos de demonstração a 30 fps com 72.644 blocos entregues, nenhum atrasado ou perdido e pico conjunto de 77.545.472 bytes. O teste de atualização incluiu assinatura, canal, versão, expiração, alteração do pacote, repetição, recuperação e preservação do perfil. A sessão rápida do launcher passou separadamente ao lado do binário de distribuição.

O teste anterior de 24 horas terminou por expiração do QUIC sob carga alta. A última leitura aos 6.703 segundos de transmissão registrou 4.029.824 blocos entregues e zero perdas até aquele ponto. Este é um ensaio **reprovado**. O coletor agora impede gravações simultâneas no mesmo diretório e inclui carga do sistema e intervalo entre amostras. Uma falha gera `failure.json` sem credenciais. Testes locais cobriram concorrência, executável ausente e fim normal. O ensaio curto não aprova I03.

Na VM Linux ARM64, 64 testes passaram. Uma inicialização sob carga excedeu os 10 segundos para o primeiro datagrama. O laboratório agora distingue a saída prematura do cliente do vencimento do prazo de inicialização de 25 segundos. A repetição completa passou com os dois transportes, 2.954 blocos no sentido Linux para Mac e 2.999 no sentido inverso, sem perda. O ajuste de prazo se restringe ao laboratório. A CLI Windows x64 compilou no Mac, sem validação física de DXGI.

## Repetição no Android com troca de superfície

O APK ARM64 de desenvolvimento passou em 19 testes unitários. O lint registrou 12 avisos e nenhum erro. A automação no emulador verificou IP manual, tamanho mínimo da senha e limpeza após cancelamento. O decodificador recebeu uma tolerância extra de até 300 ms somente durante o início, com progresso recente e idade do pacote inferior a 500 ms. O limite absoluto continua em 18 pacotes.

| Sessão de 10 s no emulador | Vídeo enviado à superfície de 300 quadros | Descartes na fila | Quadros após recriar a superfície |
|---|---:|---:|---:|
| H.264 com troca | 275 | 25 | 215 |
| HEVC com troca | 271 | 29 | 211 |
| H.264 automático | 278 | 22 | — |
| H.264 normal | 300 | 0 | — |
| HEVC automático | 271 | 29 | — |

A troca ocorreu após o 60º quadro sem abrir outra conexão. Todas as sessões decodificaram 480.000 quadros PCM com sinal. O emulador informou que não suporta o modo de baixa latência. O tempo de inicialização e os descartes variaram entre rodadas. Não há evidência de ganho constante nem de reprodução sem descartes em todos os aparelhos. [Medições do APK](../evidencias/local-mobile/android-78.json).

## Economia, diagnóstico e builds de distribuição

O iPhone SE simulado repetiu o teste com HEVC por IPv6 e economia de bateria. O Metal confirmou o limite de 30 fps. Foram 480 quadros decodificados, 229 comandos concluídos sem erro e 15 redesenhos evitados. O áudio recebeu 384.000 quadros PCM e agendou 360.600. A retomada após interrupção passou. Os 16 casos do teste de preferências de exibição cobrem o estado térmico, a preferência do usuário e o modo de pouca energia do sistema. A economia em bateria física ainda não foi medida.

No teste de [controles e diagnóstico](../evidencias/local-mobile/ios-controles.png), o Xcode verificou que a tecla W tem ao menos 44 pontos de largura e altura. A interface apresentou a taxa de envio de vídeo ao Metal e a duração. A saída encerrou normalmente a transmissão após 10.015 blocos. O teste do painel do Mac verificou o tamanho e a posição dos três elementos do cabeçalho, o vínculo do botão e os textos das quatro combinações possíveis de autorização. Os testes não alteraram permissões nem conferiram a abertura manual dos Ajustes do Sistema.

O build Release iOS para aparelho ARM64 não contém os parâmetros de entrada automática dos testes. O APK e o AAB Release têm quatro bibliotecas ARM64 idênticas, com segmentos alinhados a 16 KiB. O lint Release encontrou zero erros e 12 avisos. Os 19 testes unitários Android usam a variante Debug disponível no projeto. Os três pacotes Release são locais, sem assinatura de distribuição. Não houve publicação.

## Pausa local, foco e ciclo de vida no iOS

No simulador de iPhone SE, o teste da sessão acionou controles e diagnóstico, entrou em [pausa em retrato](../evidencias/local-mobile/ios-pausa.png), voltou ao vídeo, passou para tela cheia e saiu pela [pausa em paisagem](../evidencias/local-mobile/ios-pausa-horizontal.png). O host recebeu a saída depois de 13.117 blocos. A interrupção simulada durante a pausa manteve o som desligado. Remover a saída de áudio durante a pausa exigiu retomada manual. O ensaio H.264 decodificou 480 imagens e 384.000 quadros PCM, com 458 comandos concluídos pelo Metal e nenhum erro registrado.

O teste de entrada em Swift cobriu diagonais, zona morta e liberação independente de teclas, gatilhos e analógico. A prova não substitui o controle físico. A ponte C passou por 500 ciclos no Mac, com 250 cancelamentos durante espera por uma resposta na porta de descoberta e 250 endereços inválidos. A cada ciclo, o teste aguardou a thread de trabalho antes de liberar a sessão. O código C foi instrumentado com AddressSanitizer e UndefinedBehaviorSanitizer. A biblioteca Rust foi compilada no perfil de desenvolvimento sem instrumentação interna. Nenhum retorno tardio foi observado.

Na repetição de 120 segundos após instalar o novo painel de permissões, o Mac entregou 72.546 blocos sem atrasos nem perdas e atingiu 78.462.976 bytes de memória residente no conjunto medido. O player extraído do pacote decodificou 300 quadros, enviou 238 ao Metal e substituiu 62 por imagens mais novas. O teste entregou 3.154 blocos sem perda. A sala local em IPv6 e a recusa de pareamento em IPv4 e IPv6 passaram com o binário extraído.

## Android em 20 de dezembro de 2026

O APK de depuração passou em 29 testes unitários e na análise estática com 12 avisos e nenhum erro. O emulador ARM64 API 37 confirmou entrada por IP, limpeza de senha, nome, favorito, som, ponteiro, persistência e remoção do perfil. O teste de perfil usa um endereço sintético sem credenciais. Os contadores por execução estão em `evidencias/local-mobile/android-98.json` e a captura da pausa está em `evidencias/local-mobile/android-pausa.png`.

A primeira tentativa com H.264 a 60 fps descartou 132 quadros antes da decodificação. Uma execução concorrente também interrompeu o teste de pausa, e esses resultados foram descartados. Os scripts agora reservam o emulador. A fila aceita até 36 quadros na partida, 18 em regime e até 8 MiB de dados comprimidos. Nas duas novas sessões de dez segundos a 60 fps com economia, o app apresentou 266 quadros em cada sessão. O limite de 30 fps suprimiu 275 e 276 apresentações. A fila descartou 59 e 58 quadros na partida, respectivamente. As trocas de superfície voltaram a mostrar 218 quadros em H.264 e 225 em HEVC. O emulador não oferece o modo de baixa latência do MediaCodec.

A pausa normal ocultou 96 quadros e silenciou 153.600 quadros PCM. Ao simular a retirada dos fones na pausa, o cliente exigiu a retomada manual de áudio e encaminhou 910.440 quadros PCM depois dela. O teste dedicado de AudioTrack aceitou 461.048 de 480.000 quadros. Os dados foram silenciados antes da saída. Ainda faltam retirada física dos fones, verificação acústica, sensores, controle, temperatura e bateria em aparelhos reais.

## Mac e Metal em 20 de dezembro de 2026

A leitura de pixels na GPU confirmou 18 combinações de imagem, janela e escala de 1× ou 2×. Com o emulador desligado, cinco aberturas em H.264 e cinco em HEVC produziram 900 quadros decodificados. Dos 900, 134 foram substituídos antes de desenhar e 766 foram enviados à GPU. Os 766 comandos terminaram sem erro. O app também recusou uma entrada sem vídeo. A prova de rede com o pacote entregou 3.148 blocos sem perda ou atraso. Dos 300 quadros decodificados nessa prova, 244 chegaram à GPU e 56 foram substituídos. Nenhum comando falhou. Veja `evidencias/local-mobile/metal-100.json`.

O teste valida a geometria do ponteiro e a saída renderizada na textura. Permanecem pendentes a medição física da tela e a troca de dispositivos de áudio. A cópia instalada em `~/Applications/Stream.app` passou na verificação local de assinatura e na comparação com a compilação. Este Mac usa FFmpeg do Homebrew compilado para macOS 27. A compatibilidade dessas bibliotecas em sistemas anteriores continua em aberto.

## Diagnóstico e modos de acesso

Na janela do Mac, o teste com o executável empacotado gerou 20 cenários. O teste de exportação confirmou que campos extras de identificação foram removidos do JSON e que formato, sistema, contagem e hash inválidos eram recusados. O teste do cliente confirmou a limpeza da credencial e os limites de recursos repassados ao processo nos três modos, inclusive quando caixas desabilitadas estavam marcadas.

O iPhone de tela pequena passou nos testes XCUITest de acesso manual e personalização. O teste digitou uma senha com espaço no fim e verificou o botão antes e depois de apagar esse caractere. Em HEVC por IPv6 local com economia de energia, foram decodificados 480 quadros e concluídos 222 comandos no Metal, sem erros. Dos 384.000 quadros PCM decodificados, 362.040 foram agendados. Pausa, interrupção, desconexão de fones simulada e retomada manual passaram.

O painel `roadmap.html` abre no escopo sem TV. A opção de incluir TV altera o denominador. O teste `node web/roadmap-test.mjs` conferiu totais, filtro de etapa, busca exata por ID e largura da página no Chrome a 360 e 1.280 pixels.

## Rede limitada e cliente web

O teste `ferramentas/m3-loopback.py` usou o executável instalado antes da atualização da web. Em duas repetições por perfil e por taxa, as 12 sessões entregaram todos os blocos sob teto de 4.500 kbps. A tabela mostra a duração total para um clipe sintético de 6 segundos com QUIC confiável em loopback.

| Perfil | Alvo de vídeo de 6 Mbps | Alvo de vídeo de 1,5 Mbps |
| --- | --- | --- |
| Ideal | 6,659 a 6,718 s | 6,662 a 6,831 s |
| 5 Mbps, RTT de 30 ms, variação de 8 ms e perda de 1% | 11,726 a 12,071 s | 6,963 a 8,135 s |
| Mesmo perfil com 1 s de interrupção | 12,901 a 15,178 s | 7,309 a 7,800 s |

O perfil de menor taxa enviou menos dados e reduziu o tempo em rede limitada. A comparação não mede equivalência visual, latência até a tela nem reconexão autenticada em nova sessão. As medições estão em `evidencias/m3/loopback-macos-app.json` e `evidencias/m3/loopback-macos-app-1500.json`.

Chrome, Firefox e WebKit passaram no teste do servidor recompilado. A simulação do evento de visibilidade ocultou o vídeo, silenciou a saída e impediu comandos até a retomada. A suíte incluiu vídeo durante transferência, revogação, recuperação do controle e verificação de arquivo. Os testes usaram mídia sintética. A validação em Safari físico continua pendente.

## Repetição final dos testes de acesso

Após alinhar a validação das senhas com o servidor, os 31 testes unitários Android passaram. A primeira tentativa de automação foi interrompida por um aviso do sistema do emulador. O teste de acesso passou ao recuperar o foco. Com outras compilações em andamento, a reprodução apresentou 232 e 257 quadros de 300 e ficou abaixo do limite de 270. Sem as compilações, o mesmo APK passou duas vezes com 275 e 281 quadros, respectivamente. A entrada PCM chegou a 480.000 nas duas execuções. O Oboe aceitou 470.400 e 459.480 quadros silenciados.

O perfil Rede limitada foi testado no painel do Mac sem alterar o padrão automático. O teste com o pacote atualizado entregou 3.145 blocos sem perdas ou atrasos no loopback. Dos 300 quadros decodificados, 85 foram substituídos antes do envio à GPU e 215 comandos terminaram sem erros. A captura de aplicativos reais e uma partida com aparelho físico continuam pendentes.

A CLI Linux ARM64 recompilada passou no teste de mídia da máquina virtual e nas sessões com o pacote final do Mac. Na direção Linux para Mac foram entregues 2.976 blocos e na direção Mac para Linux, 2.980. Nenhum bloco perdido ou atrasado foi registrado nessas duas sessões. A validação se limita ao terminal e à máquina virtual. A CLI Windows x64 foi recompilada no Mac, sem execução no Windows.

## Transferência de ajustes e retomada de conexão

O teste `python3 ferramentas/j06-interop.py` compara cada ordem dos sete botões com as quatro combinações de áudio e ponteiro. Swift e Kotlin produziram e leram os 20.160 códigos em cada direção. Os dois leitores rejeitaram o conjunto de 20.374 entradas inválidas. Os resultados e os hashes das implementações estão em `evidencias/local-mobile/j06-interop.json`.

No iPhone SE simulado, o teste de interface recusou uma ordem com repetições, aplicou uma ordem válida, desfez e reaplicou a alteração. Depois de reiniciar, a sessão de vídeo em loopback começou com F antes de W e encerrou após 3.024 blocos. O teste reabriu os ajustes, conferiu o código e restaurou o original. As capturas da prévia e da sessão são `ios-transferencia.png` e `ios-controles-importados.png` em `evidencias/local-mobile`. A repetição de HEVC em IPv6 decodificou 480 quadros e concluiu 233 comandos Metal sem erros. A importação dispensa servidor de sincronização. O teste não desligou a internet do Mac.

O emulador Android manteve som, ponteiro e ordem dos controles após reiniciar. O teste verificou a preservação de economia de energia, modo do decodificador e permissões, e a ausência de novos registros e perfis. A reprodução separada apresentou 277 de 300 quadros. A suíte Android passou em 36 testes unitários.

O teste `python3 ferramentas/m3-resume.py` bloqueou o tráfego nos dois sentidos por dez segundos com um cofre de teste temporário. O cliente e o host passaram da geração 0 à 1. O primeiro datagrama grande após o corte chegou em 1.443,75 ms e a geração final entregou 3.788 blocos sem perdas. O teste separado de catálogo reutilizou o processo sintético. Não foi uma partida com comandos ativos. A métrica registra a volta do tráfego, sem medir o momento em que a imagem ficou visível. Veja `evidencias/m3/resume-mac.json`.

O teste do painel do Mac simulou a concessão e a revogação de Gravação de Tela e Acessibilidade. As permissões do computador foram preservadas. O verificador local de perfis iOS passou nos testes de escopo do identificador, tipo de perfil, validade e configuração manual. Há mais de uma equipe compatível, sem escolha registrada neste projeto. Não houve assinatura com uma equipe de desenvolvimento nem instalação em aparelho físico.

## Reconexão após interrupção

O comando `python3 macos/test-reconnect.py` abriu uma sessão QUIC em IPv6 com vídeo sintético, descoberta simulada e cadastro em um cofre de teste. O cliente chegou ao Metal sem pedir um novo código. O teste complementar `python3 macos/test-refusal.py --retry-only` recusou a retomada quando o host indicou ausência de cadastro, anunciou outro certificado ou faltou a credencial local. A instalação local correspondeu ao pacote compilado e passou na verificação de assinatura ad hoc.

A ponte móvel passou em 500 ciclos com os sanitizadores de memória e comportamento indefinido. Em `python3 mobile/bridge-termination.py`, o corte total após oito quadros gerou o aviso de retomada após cerca de 30 segundos. Fim normal, convite inválido e cancelamento com ou sem rede não geraram esse aviso. O cancelamento sem rede retornou em 130 ms. O teste observa os callbacks por pelo menos meio segundo após a liberação. O registro está em [bridge-termination.json](../evidencias/local-mobile/bridge-termination.json).

No Android, `mobile/android/resume-ui.py` usou um emulador descartável e um host de demonstração para conferir a sugestão ao voltar do segundo plano, a reconexão manual e o descarte após saída, dispensa e revogação. A verificação posterior de cadastro ausente antes da leitura faz parte dos 43 testes unitários. A queda total de rede foi exercitada pela ponte C no Mac.

No simulador de iPhone, `python3 mobile/ios/session-ui.py UDID --resume` concluiu quatro conexões de demonstração. O teste voltou do segundo plano, reconectou, saiu pelo comando da sessão e dispensou a sugestão de outra sessão. Por fim abriu um convite temporário para o mesmo endereço com cadastro presente nas Chaves de teste. Não houve sugestão de retomada após o convite. A automação aguarda a liberação da porta UDP entre sessões do agente de teste.

## Entrada e perda de foco

Os testes de entrada do iOS simulam a ordem dos acessórios, troca e desconexão, analógicos e uma tecla compartilhada entre teclado e controle. O teste de interface no iPhone SE exercitou os controles, a pausa, a rotação e a tela cheia. A sessão encerrou no host após 13.231 blocos. Os testes do Android incluem eixos por controle, perda de foco e toque. O transporte de comandos até um jogo ainda precisa de ensaio com periféricos físicos.

No Mac, `GameInputGateTest` verifica a perda de foco, a expiração e a liberação independente das teclas e botões. `DesktopInputTest` usa dispositivos simulados para testar pausa, troca, atalhos e teclas com o mesmo código. Os testes Rust em `apple::input_tests` substituem o auxiliar por um processo temporário, inclusive no cancelamento de uma sessão. Não injetam eventos em outro aplicativo.

Para testar o pacote de fontes, rode `python3 ferramentas/mobile-source.py --verify-offline` no Mac com as dependências presentes no cache local. A verificação extrai o pacote, recompõe o roadmap e o ZIP e compara os arquivos byte a byte. A suíte Rust usa um diretório de compilação novo, evitando reaproveitar executáveis de testes antigos.

A instrumentação separada de teste Android observou E por toque ao mesmo tempo que W e D por ADB. O emulador zerou os comandos ao perder o foco e ao pausar. A retomada manteve o estado neutro. O host de demonstração ignora comandos, portanto esse ensaio verifica somente o estado do cliente.

## Ciclo de vida de aplicativos do Mac

O ensaio `sh macos/test-library.sh` cria um aplicativo temporário com identificador exclusivo. O teste usa NSWorkspace e NSRunningApplication reais com decisões de aprovação simuladas. Recusou fechar o processo que já existia, abriu uma instância nova, retomou o mesmo PID depois de uma troca de sessão, respeitou a recusa e pediu encerramento normal. O processo de teste é separado dos aplicativos do usuário.

Os testes do protocolo cobrem os 256 valores de comando, o canal sem permissão e a entrega ordenada da lista e do estado. O cliente pede abertura ou retomada com os valores 0 a 23 e encerramento com 32 a 55. O host confere o processo e a aprovação local. Pedidos antigos perdem a validade ao trocar de sessão. O catálogo só informa nomes e índices ao cliente.

Os testes de interface usaram respostas simuladas no emulador Android e no simulador de iPhone. Cobriram aplicativo preexistente sem botão de fechamento, recusa, cancelamento e confirmação. Os testes da ponte usaram QUIC local e os testes do painel usaram o aplicativo temporário. Falta a partida de ponta a ponta com o Mac autorizado a capturar a tela e controlar o jogo, além de aparelhos físicos.

## Rodada 109 · Encerramento, reprodução e compartilhamento

Em duas tentativas de reconexão IPv6 o transmissor excedeu o prazo. O cliente havia encerrado sem imprimir o resumo do VideoToolbox. Os registros originais não identificam qual espera venceu. A nova versão identifica cada espera e mantém o endpoint QUIC ativo por até 350 ms ao fechar a janela, com a mesma indicação de saída usada no móvel.

O teste `python3 macos/test-reconnect.py` agora distingue duas situações. Na primeira, usa Metal e exige todos os 180 quadros decodificados. Na segunda, uma cópia isolada do player é substituída por um processo que lê 256 KiB e sai normalmente. O cliente deve informar o encerramento e o transmissor deve terminar sem expirar. Quatro repetições de cada cenário passaram. O teste separado do player entregou 3.150 blocos sem perda, decodificou 300 quadros, apresentou 240 à fila Metal e substituiu 60. A recusa de credenciais e as comparações em IPv4 e IPv6 também passaram.

O aplicativo instalado respondeu que a captura de tela e a Acessibilidade estão desativadas. A demonstração usa vídeo sintético. A reprodução web com transferência de arquivos está descrita em [Web](25-web.md) e a validação em máquina virtual consta em [Linux](29-linux.md).

## Rodada 110 · Catálogo, autorização e acesso por IP

No Mac, o teste de biblioteca abriu um aplicativo temporário e acompanhou a identidade do processo. Também verificou que uma conclusão atrasada, recebida depois de revogar o acesso, não atribui o processo à nova sessão. A renovação do acesso preserva um encerramento em curso e impede pedidos duplicados. A suíte usa respostas de aprovação programadas.

No simulador iOS e no emulador Android, os clientes reais trocaram eventos de catálogo pelo canal QUIC com uma demonstração local. O segundo aplicativo já estava em execução e não oferecia encerramento. O primeiro passou por abertura, cancelamento da confirmação, retomada e encerramento. A simulação não executa os aplicativos do catálogo. Os testes separados do painel macOS e do transporte móvel não comprovam uma sessão completa de controle em um Mac físico com permissões ativas.

A lista compacta do iOS prioriza a retomada e mostra cada endereço uma vez. Um teste reproduziu um erro ao abrir um registro por senha. O interruptor estava ligado e o campo mostrava a opção de convite. O formulário passou a ler os dados diretamente por vinculação. Os testes de endereço manual, senha pelo menu, perfil salvo e biblioteca passaram no iPhone simulado. O armazenamento de perfis dos testes de interface usa um identificador independente por caso, preservado ao reiniciar o app dentro daquele teste.

A verificação dos pacotes de distribuição recusou um APK intermediário que ainda incluía o identificador de um atalho de teste. A nova divisão entre variantes mantém a leitura do arquivo privado da demonstração no código de depuração. O novo APK e o AAB passaram na comparação de bibliotecas e na verificação do bytecode. A execução do emulador teve perdas de quadros sob carga. A contagem de quadros confirma reprodução durante os testes funcionais e não mede latência de jogo.

## Rodada 111 · Gestos, permissões e recuperação de vídeo

No iPhone SE simulado, o XCUITest abriu uma sessão QUIC com conteúdo sintético, verificou os eventos locais de clique simples, clique com dois dedos e arraste com soltura. A sessão passou também pela pausa e pela rotação. Uma tentativa anterior excedeu o tempo de espera do transmissor durante a inicialização do simulador. Esses testes não demonstram que um jogo real recebeu os cliques.

O painel de salas do Mac acompanha Gravação de Tela e, para o controle de uma janela, Acessibilidade. A verificação usa as permissões necessárias ao modo escolhido. O teste com um processo local isolado simula a revogação e confere o encerramento, o estado dos participantes e a mensagem exibida.

O erro de leitura da interface Android reproduzido nesta rodada ocorreu no UiAutomator. O processo de automação terminou com código 137 durante a atualização da árvore de acessibilidade. O Stream estava em primeiro plano. O sistema não registrou ANR do aplicativo. Agora o teste confere o processo, o foco e os eventos do Android para repetir apenas leituras interrompidas. As três sessões seguintes registraram 375, 692 e 139 quadros H.264. A origem de todas as falhas anteriores permanece indeterminada.

O teste virtual de rede usa o mesmo roteador de loopback com relógio simulado e datagramas fixos. Três repetições por perfil reproduziram a sequência de entregas. No cenário saturado, a fila descartou 760 dos 2.400 pacotes e manteve o intervalo de 1.964.800 ns entre datagramas de vídeo a 5 Mbps. Essa precisão é do relógio virtual. O receptor passou a compartilhar o prazo de reparo de lacunas observadas juntas e rejeitar reconstruções com preenchimento inconsistente.

O ensaio com perda induzida expôs um problema adicional. O último pacote de um quadro podia expirar no transmissor antes que o receptor observasse a lacuna no quadro seguinte. A 30 fps, o intervalo nominal de 33,3 ms já consome quase todo o prazo de 35 ms. O transmissor passou a considerar o primeiro pacote seguinte, a primeira paridade ou a indicação de fim de fluxo como o momento em que a perda pode ser percebida. As paridades seguintes não prolongam o prazo. No teste de desenvolvimento em loopback, três transmissões descartaram 45 blocos cada uma. Sem redundância, o receptor pediu 45 reenvios. Com uma e duas paridades pediu respectivamente três e cinco. Todos terminaram sem perda. Execute `python3 ferramentas/m3-repair.py target/debug/stream` para repetir o teste com uma nova cena de demonstração.

## Rodada 112 — 20 de dezembro de 2026

O workspace passou em 91 testes Rust com todos os recursos. O teste de sessão rápida passou separadamente junto ao executável instalado. O auxiliar de processo é chamado pelo teste pai. O Android passou em 68 testes e nas verificações de lint de depuração e lançamento. A comparação do APK e do AAB confirmou quatro bibliotecas ARM64 idênticas com alinhamento de 16 KiB.

No iPad simulado, o acesso manual, o uso de senha salva, a personalização e os controles de vídeo passaram no XCUITest. Duas sessões sintéticas de oito segundos decodificaram 480 quadros e 384.000 amostras PCM cada. O Metal concluiu 185 envios em H.264 com o limite econômico de 30 Hz e 343 em HEVC com limite de 60 Hz. Nenhuma sessão registrou erro de GPU. A simulação verificou a revogação independente, a recusa de aprovações atrasadas e a retomada manual. Nenhum sensor físico foi usado.

No Mac, o primeiro teste isolado do reprodutor com o simulador ativo e compilação em paralelo concluiu 53 dos 90 quadros decodificados, abaixo do mínimo de 63. Após desligar o simulador, as duas repetições concluíram 76 e 78 em H.264 e 74 e 75 em HEVC, sem erros de GPU. O reprodutor prioriza o quadro mais recente. A queda sob carga permanece registrada. A reconexão IPv6, a saída antecipada e a recusa IPv4 e IPv6 passaram. O instalador preservou o perfil em 15 falhas injetadas e sobreviveu à interrupção forçada antes e depois da troca. Não houve teste de queda de energia.

O ensaio de rotas de monitor cobriu 1.024 pares de índices e 130 taxas, além de desconexão, troca, ambiguidade e cursor. A compilação cruzada do código de captura não comprova o funcionamento físico de DXGI ou NVENC. A captura de tela e a acessibilidade do Mac continuaram desautorizadas. O aceite formal de C03 permanece aberto.

## Rodada 113 — 20 de dezembro de 2026

O reprodutor do Mac passa a pedir desenho quando chega um quadro. A fila mantém até dois quadros e o anterior expira após 16,7 ms. A leitura de controles permanece no ritmo da tela. Com o simulador e a compilação ativos, quatro execuções concluíram 73, 81, 76 e 83 comandos do Metal em 90 quadros, acima do mínimo de 63. O ensaio na cópia instalada concluiu 79, 72, 84 e 75 em MPEG-TS e 84 em Matroska. O vídeo inválido foi recusado. Na sessão QUIC de cinco segundos, o player decodificou 300 quadros, completou 247 e substituiu 53, sem perda de transporte, indisponibilidade de superfície ou erro da GPU. Esse ensaio não mede latência física da tela.

No iPhone SE simulado, a automação exercitou gestos, pausa, rotação, retomada, abertura do relatório e confirmação de descarte. A verificação do CSV usou o mesmo conteúdo do documento de exportação em uma pasta de teste do simulador. Foram 231 submissões em H.264 sobre IPv6 no perfil econômico e 461 em HEVC sobre IPv4 no automático. Em cada caso, 480 quadros foram decodificados e o Metal completou todos os envios. Os arquivos registraram as interrupções, com bateria e estado de carga vazios. O analisador retornou um relatório parcial, sem estimativa de economia. Os codecs e as durações não permitem uma comparação de autonomia.

Os 73 testes Kotlin passaram. O lint Android indicou 18 avisos e nenhum erro por variante. Os testes de contrato usaram séries geradas, incluindo dois perfis Android com 961 pontos sintéticos cada. A suíte de análise passou nos dez casos. As séries artificiais verificam o cálculo, sem substituir medições em aparelhos ou a confirmação de entrada física.

O teste complementar de J04 usou duas repetições de cada formato. H.264 via libx264 chegou ao Metal como 420v com plano de cor 320 × 180 e 444v com plano de cor 640 × 360. Cada arquivo teve 90 quadros decodificados. A GPU concluiu 74 e 84 comandos no primeiro formato e 84 e 59 no segundo. A variação impede aprovar estabilidade. O encoder HEVC VideoToolbox continuou entregando 4:2:0 ao receber um pedido 4:4:4. Os ensaios curtos com 4K, 8K e 240 fps verificaram os quadros codificados, sem comprovar reprodução em tempo real. Após adicionar o diagnóstico de planos de cor, a nova cópia instalada passou novamente em H.264, HEVC e Matroska com 78, 86 e 76 comandos concluídos em 90 quadros, respectivamente.

Na verificação da cadência de 30 segundos, a primeira execução no iPhone SE simulado com alta carga recebeu 1.728.000 amostras PCM e agendou 1.644.240, abaixo do mínimo exigido de 1.680.000. A repetição com o simulador já inicializado passou com o mesmo critério. Foram 2.160 quadros decodificados, 1.065 comandos concluídos pelo Metal e 1.719.840 amostras agendadas com sinal. O CSV registrou 0, 30,022 e 36,432 segundos. O resultado da primeira execução continua registrado. Para reproduzir, execute `python3 mobile/ios/smoke.py UDID h264 --ipv6 --economy --energy-interval`.

No emulador Android, o seletor de documentos salvou o relatório após a queda do host. Foram quatro leituras em 0, 30,980, 60,098 e 71,655 segundos. O valor de interrupções no Android conta pausas locais. A queda encerra a série. O analisador detectou alimentação externa e duração insuficiente. O descarte liberou a próxima medição e preservou o CSV exportado.

## Rodadas 114 e 115 · Cadastro, retomada e revogação

No iPhone SE simulado, a tela de computadores passou pelos testes de acesso manual, personalização e senha em um computador conhecido. A rodada 115 também passou pelo caso de registro local sem chave. O aplicativo exigiu confirmação para esquecer o registro antes de pedir outro acesso. As capturas de interface da rodada 114 ficam em `evidencias/local-mobile/ios-114/`.

A CLI do Mac recebeu pedidos do app iOS em loopback com serviços temporários das Chaves. O vídeo H.264 de 640 × 360 a 30 fps foi gerado pelo FFmpeg. No primeiro acesso, o iPhone decodificou 120 quadros. A conexão seguinte usou a chave salva e terminou após revogação pelo host. A senha fixa permitiu duas sessões de 150 quadros. O teste de retomada exercitou quatro sessões, saída e permissões temporárias.

No Mac, a decisão de controle foi testada com um aplicativo simulado, incluindo perda do alvo e pedido vencido. A cópia local passou pela verificação de assinatura ad hoc e comparação com o pacote gerado. A gravação de tela e a Acessibilidade estavam desativadas. O teste sintético não mede a captura real nem a entrega de comandos a um aplicativo.

O Android passou em 75 testes Kotlin e no cadastro por IP no emulador API 37. O lint registrou 18 avisos por variante, sem erros. A leitura automática do painel dinâmico excedeu o tempo na primeira tentativa. A exportação e o descarte foram testados em separado. O CSV continha cinco amostras e 3.104 quadros em 107,593 segundos.

Para C03, o verificador de barras de cor e cursor passou por sete testes locais em Python normal e otimizado. As variantes x64 do cliente nativo compilaram como objetos no Mac. Ainda faltam a vinculação com o SDK Windows e a troca de resolução em hardware real.

Duas identidades isoladas usaram o mesmo simulador iOS em sequência. A revogação da primeira durante a reprodução interrompeu a sessão. Ao tentar retornar, ela recebeu zero quadros e não enviou trabalho ao Metal. A segunda voltou sem nova aprovação e decodificou 120 quadros. A última revogação deixou a lista de registros vazia.

A senha temporária já usada também foi recusada com zero quadros no iPhone. Tanto a primeira senha quanto a substituta permitiram 150 quadros cada. No teste exclusivo da CLI do Mac, cada uma das duas sessões autorizadas entregou 944 pacotes sem perda ou atraso contabilizado.

No Android, a segunda tentativa de localizar o painel pelo serviço de acessibilidade também atingiu o limite de tempo. Na execução seguinte o teste deixou a fonte terminar após 42 segundos. Durante o vídeo, toques no emulador abriram e fecharam o painel. Aos 13 segundos havia 95 descartes na fila e 21,4 fps. O seletor salvou o CSV com 765 quadros em 30,073 s e 1.130 em 43,112 s. O teste confirmou o descarte e a desativação da medição. As imagens estão em `evidencias/local-mobile/android-115/`. A amostra inclui a inicialização e carga concorrente no Mac. Não caracteriza um telefone físico.

A recompilação offline em pasta vazia aprovou 91 testes Rust. A sessão rápida passou em separado com a CLI instalada. O outro caso ignorado é o processo auxiliar lançado pelo próprio teste de encerramento. Depois da compilação, apenas a documentação e o teste Android foram ajustados no arquivo de fontes. A comparação entre pacotes verificou os arquivos Rust e manifestos.

## Rodada 116 · Cancelamento de cadastro, controle e fila de vídeo

O teste Swift isolado cobriu cancelamento antes da escrita, cancelamento durante a escrita, falha, duplicata e conteúdo inválido. No iPhone SE simulado, uma chave de teste foi gravada imediatamente antes de cancelar o registro. Um evento tardio de conexão não abriu a sessão. A linha do computador ficou disponível até a confirmação de **Esquecer computador**. As opções de biblioteca e a senha manual foram descartadas ao sair para segundo plano.

O Mac recusou listas malformadas ou desatualizadas e uma confirmação referente ao registro anterior. Nos testes de encerramento, o serviço que ignorou o comando de saída recebeu SIGTERM. O processo que o substituiu permaneceu em execução. Isso cobre o processo auxiliar local que não responde a comandos. Um processo que também ignore o sinal não foi testado.

Com o painel nativo e a CLI da instalação local, a sala de demonstração aceitou dois participantes, concedeu e retirou controle e removeu o observador. Em outra execução na interface de loopback, o serviço recusou uma segunda conexão com a mesma identidade, negou controle ao observador, revogou um participante e restaurou o controlador anterior em 1.662 ms após falha induzida. As duas conexões medidas entregaram 8.874 e 7.609 pacotes, sem perdas registradas.

No Android, a recuperação da fila preservou um quadro-chave de 249 ms e cinco dependências no teste de sete pacotes. A fila manteve o limite de 8 MiB. O painel agora mostra os descartes enquanto o decodificador aguardava o próximo quadro-chave e o total de recuperações. Os 86 testes Kotlin passaram. O lint informou 18 avisos e nenhum erro por variante.

## Rodada 117 · Meta de vídeo e diagnóstico de rede

No iPhone SE simulado, o teste de controles conferiu a meta inicial de 5.600 kbps em uma sessão direta. A tela mostrou 5.251 kbps recebidos naquele instante. Na sala IPv6, o iOS decodificou 480 quadros H.264 e concluiu 367 envios ao Metal sem erro. Com dois cadastros temporários, a primeira identidade revogada recebeu zero quadros e a segunda retomou a sessão com 120 quadros sem nova aprovação.

Os testes do controlador alternaram perda e estabilidade, interromperam os relatórios e verificaram os limites por perfil. Após uma pausa superior a três segundos, a primeira amostra estabelece uma nova referência. Os testes do painel usaram eventos simulados. A confirmação do ajuste durante captura real com rede oscilante continua pendente.

O relatório parcial do ensaio de 24 horas registra lacunas de coleta e percentis de latência. Esse ensaio começou com uma versão anterior. Ele não valida a duração da versão desta rodada.

No emulador Android, antes do ajuste de inicialização, os dois codecs entregaram 272 de 300 quadros e as metas anunciadas foram 5.200 kbps para H.264 e 7.000 kbps para HEVC. A configuração do decodificador levou cerca de 600 ms. A fila agora considera a conclusão dessa configuração durante a recuperação inicial, limitada a 900 ms desde a origem e aos mesmos limites de memória e pacotes.

O teste sintético do codificador do Mac usou o mesmo caminho de envio de quadros do host com buffers NV12 gerados em memória. O VideoToolbox codificou 75 quadros de 640 × 360 em cada formato, H.264 e HEVC. O teste leu de volta a taxa configurada, verificou que meia mensagem preserva a taxa e que um pedido de 9.000 kbps excedendo o limite de 8.000 foi ignorado. A taxa configurada não equivale à vazão medida na rede.

Com compilações concorrentes, o primeiro reteste do Android após o ajuste registrou 264 quadros H.264 e 210 HEVC, abaixo do mínimo de 270 em ambos os casos. O H.264 acumulou fila após cerca de 3,2 s e o HEVC atingiu o limite de 900 ms na inicialização. A reprodução sob carga permanece um risco. O relatório da rodada mantém os resultados de cada tentativa.

## Rodada 118 · Cobertura local e aceite por aparelho

O painel de progresso distingue tarefas com um teste local documentado das que cumpriram todos os critérios de aceite. As seis tarefas de Android e iOS têm evidência local. Nenhuma passou por toda a homologação. A cobertura indica que ao menos uma parte de cada tarefa foi testada, sem estimar a porcentagem de código pronto.

A interface C passou por três séries de seis sessões no Mac com o cliente de teste instrumentado por ASan e UBSan. Os casos incluem cancelamento antes da execução, na negociação, ao receber o papel ou vídeo, durante uma chamada de vídeo bloqueada e encerramento normal. O maior tempo de cancelamento observado foi 222,54 ms. Não houve chamada após o retorno e a liberação. O linker avisou sobre versões diferentes do macOS na biblioteca e no executável de teste.

O player do Mac redesenhou uma imagem parada após três mudanças de tamanho em texturas de teste. A fila liberou 104 de 104 buffers. O player instalado reproduziu três vídeos gerados e rejeitou mídia inválida. A escala foi simulada. A troca física de monitor e de saída de áudio continua pendente.

No iOS, o contador de quadros distintos passou pelos testes de rotação, falha e conclusão fora de ordem. Um teste de relógio simulado percorreu oito horas em 60 fps. A reprodução no simulador durou 36 segundos em H.264 e oito segundos em HEVC econômico. A primeira sessão registrou 1.852 quadros concluídos e três amostras de autonomia. A segunda registrou 197 quadros e duas amostras. O Android passou em 100 testes Kotlin, incluindo seis casos de escrita parcial e cancelamento de áudio. Medições de autonomia exigem os aparelhos físicos.

## Rodada 119 · Troca de texto e encerramento do vídeo

O teste de integração reproduziu duas falhas na sessão direta. Um host sem canal de comandos interrompia a conexão de quem solicitava texto. Em outra execução, encerrar o canal autorizado antes de receber a confirmação do vídeo interrompeu a entrega do último trecho. O host agora recusa a opção indisponível e mantém os canais ativos até a confirmação final.

Com o host de teste, a interface móvel entregou 180 quadros em cada uma das três sessões com texto desligado, recusado e autorizado. Três mensagens consecutivas em cada direção chegaram em ordem, incluindo uma de 16.384 bytes. A interface rejeitou oito entradas inválidas. O comando de teste de troca de texto só está disponível em compilações de depuração e aceita conexões locais pela interface de loopback.

O iPhone simulado verificou os caminhos com e sem autorização. Com autorização, a mensagem de teste foi enviada ao Mac, a resposta apareceu na tela, o descarte removeu a prévia e a desativação local manteve os controles da sessão. No Mac, o teste do painel invalidou uma confirmação após troca de canal e simulou uma cópia autorizada. Os testes usaram mensagens sintéticas e não alteraram a área de transferência real. Estes resultados não substituem a validação de arquivos no cliente web.

Na rodada 119, o Android passou nos 109 testes unitários de depuração. No emulador, a sessão de texto confirmou o descarte da prévia desatualizada, a limpeza do rascunho ao fechar, o envio explícito ao Mac e a desativação local. A primeira tentativa perdeu o campo ao ocultar o teclado. O teste passou após verificar o foco e o conteúdo antes de ocultá-lo e conferir depois o tamanho do rascunho. A automação precisou repetir leituras de tela. Não houve travamento do app.

O emulador entregou 300 de 300 quadros em H.264 com Oboe, 277 em HEVC com Oboe e 276 em H.264 com AudioTrack. Houve descartes na fila nos dois últimos casos. O decodificador não ofereceu o modo de baixa latência. A comparação desse modo ligado e desligado continua pendente em aparelho compatível.

## Rodada 120 · Toque direto, foco e filas de reprodução

O teste de interface do iPhone usou uma sessão local com vídeo sintético. Na primeira tentativa o host expirou enquanto o simulador iniciava. Com o simulador pronto, o teste confirmou que começar um gesto fora do vídeo não gera clique, sair da imagem solta o botão e o toque seguinte funciona. O host terminou normalmente após 6.963 blocos. A compilação de produção para iOS foi verificada sem assinatura.

No Mac, o teste do cliente verificou que a variável de ambiente STREAM_PAD herdada não ativa o controle. O teste do auxiliar de entrada diferenciou perda de foco e revogação de acesso. A entrega de eventos após revogação ainda depende do sistema e não foi verificada em um jogo.

Em WebRTC local, Chrome, Firefox e WebKit passaram nos testes de arraste, segundo toque simulado, perda de captura, perda de foco e revogação. Uma falha de envio retirou somente o convidado afetado. O teste usa vídeo de canvas e não captura a tela. Para repetir após compilar o executável de depuração, execute `node web/input-test.mjs chrome` e troque o argumento por `firefox` ou `webkit` com os respectivos navegadores Playwright instalados.

No Android, o teste com outras cargas no Mac registrou 271, 185 e 163 quadros antes do ajuste de áudio. A fila passou a substituir o pacote mais antigo atomicamente. A reprodução solicita prioridade de áudio e mantém a capacidade de 16 pacotes. Passaram 114 testes de depuração e 109 de produção. Cada variante teve 18 avisos de lint, sem erros.

Na primeira sequência sem outros testes de navegador ou simulador de iOS, as três sessões receberam 480.000 quadros PCM cada. O critério de saída é aceitar mais de 432.000. O emulador não ofereceu decodificação em modo de baixa latência.

| Vídeo e saída | Vídeo decodificado | PCM aceito | Descartes da fila antes / depois da primeira escrita |
| --- | ---: | ---: | ---: |
| H.264 e Oboe | 273/300 | 403.800 | 26.160 / 43.680 |
| HEVC e Oboe | 277/300 | 463.200 | 12.000 / 4.800 |
| H.264 e AudioTrack | 282/300 | 441.256 | 2.400 / 13.920 |

A primeira sessão falhou no áudio. A primeira escrita ocorreu aos 867 ms e a fila seguiu descartando dados depois disso. O teste separa o recebimento da aceitação pela saída de áudio e não mede som audível nem latência física.

Com o mesmo APK, o teste seguinte aguardou 185 segundos após o sistema indicar que concluiu a inicialização, em vez de 60. As quatro sessões entregaram 300/300 quadros de vídeo cada. A saída aceitou 464.880 quadros PCM em H.264 com Oboe, 475.680 em HEVC com Oboe, 478.136 em H.264 com AudioTrack e 480.000 ao repetir H.264 com Oboe. O teste conferiu a soma das duas saídas, descartes, pausas, invalidações e escritas incompletas em cada sessão. Os resultados mostram variação conforme a carga e o tempo de inicialização. Não permitem atribuir toda a diferença à alteração do código.

A cópia instalada no Mac passou na sessão local e em três reproduções de 90 quadros, sem erro de GPU. O player rejeitou a entrada inválida. Chrome, Firefox e WebKit passaram nas 18 etapas da suíte de produção. A AppImage Linux ARM64 registrou 1.791 entregas sem perdas ou atrasos em máquina virtual. A CLI Windows x64 foi compilada e teve o conteúdo web verificado, sem execução no Windows.

## Rodada 121 · Destino dos acessos opcionais

No Mac, a troca de IP, computador, convite ou modo descartou as permissões temporárias do cliente. O teste também simulou uma permissão de dispositivo concedida tarde demais e confirmou que ela não habilitou o novo destino. A cópia instalada foi comparada com a compilação local e teve a assinatura verificada. Acessibilidade e Gravação da Tela continuaram indisponíveis.

No iPhone simulado, os testes cobriram acesso manual, revisão com IP e porta, cancelamento e limpeza dos recursos. O primeiro alerta continuava visível ao retornar do segundo plano, embora a autorização tivesse expirado. A tela de revisão substituiu o alerta. No reteste, sair do app descartou a confirmação e a seleção. O formulário também recusou um endereço incompleto. A validação local de IPv4, IPv6, portas e descoberta Bonjour passou nos testes Swift.

Na sessão QUIC local com biblioteca autorizada, o simulador exibiu o destino e a solicitação antes de conectar. O host de teste registrou a recusa de um aplicativo, a abertura de outro, sua retomada e o encerramento após confirmação. As três conexões entregaram 4.824, 2.257 e 4.953 blocos. Em uma sessão separada, a recusa da biblioteca manteve a transmissão ativa por 1.659 blocos. A automação usou um registro de teste isolado.

No Android, passaram 121 testes unitários de depuração e 116 de produção. O lint apontou 18 avisos em cada variante, sem erros. Os pacotes para iOS e Android foram gerados sem assinatura de distribuição.
