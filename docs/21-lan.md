# 21 · Sessões Windows, concessões e ensaio em LAN

## Operação

O serviço é um processo do usuário sem interface gráfica. Não há instalação permanente nem alteração do registro. Execute no contexto de quem compartilhará o jogo. A instância por usuário recebe comandos de um operador local pelo named pipe. O canal recusa clientes remotos, autentica os dois lados com nonces e HMAC e usa uma chave de instância protegida por DPAPI. O agente interativo é filho separado. A perda do operador encerra esse agente. Fechar o launcher GPUI do cliente preserva o player.

~~~powershell
./stream.exe service IP_DO_HOST:4343
# Em outro terminal local
./stream.exe operator
~~~

No operador, use `pair tablet view` para conceder apenas visualização, `pair tablet play` para também permitir entrada ou `pair tablet voice` para também permitir retorno de voz. Cada ID é único. Mantenha o código de pareamento em sigilo. Quem o possui pode autenticar-se como esse cliente até a revogação. No cliente execute `./stream.exe pair-import pc` e cole apenas o código, sem o prefixo pairing. A identidade do host e o pareamento do cliente ficam protegidos por DPAPI nos respectivos perfis. A importação não é necessária no modo de convite descartável.

Para testar a transmissão local, execute `serve tablet demo` no operador e `./stream.exe paired IP_DO_HOST:4343 pc` no cliente. O host escolhe a fonte em cada sessão. Use `revoke` para encerrar a sessão, `forget tablet` para revogar a credencial e encerrar o acesso ativo e `./stream.exe pair-delete pc` para remover a credencial do cliente. O encerramento de uma sessão não concede autorização para fechar um jogo. Para a biblioteca, forneça o catálogo local como argumento após o endereço e use list, start, resume e stop. A retomada identifica o processo que o agente iniciou.

## Opções antes de abrir os processos

| Lado | Configuração | Efeito |
|---|---|---|
| Host | STREAM_RTP=1 e STREAM_RELIABLE=0 | RTP1 em datagramas QUIC. Tipo dinâmico 96 com blocos próprios, CRC, numeração estendida e relógio de 90 kHz. Não é um emissor RTP genérico. |
| Host | STREAM_FEC=auto | Ajuste da paridade com base nas perdas e nos pedidos recebidos. |
| Host | STREAM_RAW=1 e STREAM_RELIABLE=1 | Caminho direto de NVENC. Desktop por duplicação DXGI com conversão em GPU para NV12. Janela por WGC com STREAM_HWND numérico. |
| Host | STREAM_NV12=1 | Também aplica o processador D3D11 na captura de janela RAW1. |
| Host | STREAM_KBPS=6000 e STREAM_FPS=60 | Taxa de vídeo e FPS iniciais. |
| Host | STREAM_GAME_PID e STREAM_INPUT=1 | Limita a entrada de teclado e mouse ao PID do jogo enquanto está em primeiro plano. |
| Cliente | STREAM_NATIVE=1 e STREAM_MOUSE=relative, absolute ou auto | Captura eventos da própria janela, inclusive botões, WASD, espaço, E e F. Escape encerra localmente. |
| Ambos | STREAM_VIRTUAL_PAD=1 | Caminho XInput e ViGEm. Exige driver já disponível no host, PID do jogo e permissão de entrada. |
| Host e cliente | STREAM_LOOPBACK=1 no host e STREAM_LISTEN=1 no cliente | Áudio de sistema por datagramas independentes do vídeo. A captura acompanha a troca de saída padrão. |
| Cliente e host | STREAM_MIC=1 no cliente e STREAM_MIC_RETURN com nome exato no host | Microfone mono mediante autorização do host. No player Windows, F8 silencia e a barra de título exibe o estado. O teste demo não solicita o microfone. |

Não ative captura, voz ou controle em sessões que não os exijam. O perfil de controle é deliberadamente restrito. O agente não instala drivers. O diário de concessões em engine/src/journal.rs registra estado anterior e atribuído para restauração condicional. O serviço não altera a tela ou o dispositivo de áudio padrão ao iniciar.

## Validação em outro computador

Na pasta do pacote extraído com FFmpeg e dependências, execute em cada máquina o comando correspondente a seu lado. Use o mesmo IP e porta do host na LAN. O ensaio demo usa somente vídeo sintético. O script limpa temporariamente as opções STREAM_* do processo e as restaura ao sair.

~~~powershell
./campo.ps1 -Side host -Endpoint IP_DO_HOST:4343 -Transport rtp -Seconds 1800
./campo.ps1 -Side client -Endpoint IP_DO_HOST:4343 -Transport rtp -Seconds 1800 -Overlay
~~~

Para testar uma janela real, use -Source window -Transport raw e forneça -WindowId no host. Os diretórios field-* contêm as métricas por lado, sem redirecionar o convite do host. A homologação requer comparar jogo local e transmitido, interromper a rota, encerrar o serviço durante a partida, confirmar recuperação e registrar qualquer mudança de dispositivo. Testes locais de loopback não comprovam essa etapa.

## Evidência desta máquina

A operação do serviço com perfil temporário cobriu reinício, conexão com identidade salva, revogação ativa e recusa da identidade antiga. A captura WGC de cena gerada converteu a textura para NV12 e produziu 339 quadros H.264 sem B-frames. A reinicialização foi induzida no grafo de captura. Ainda é preciso testar a duplicação DXGI durante alteração física de modo, dispositivos de voz externos e um controle físico em partida.

No roteiro campo.ps1, acrescente -Audio nos dois lados para transmitir a saída do host em uma sessão de janela ou desktop e reproduzir no cliente. O som pode incluir outros aplicativos. A demo usa áudio gerado. Para testar o orçamento use -MaxKbps 8000 no host. A demo admite até uma hora. Para oito horas use uma fonte real. EXTRAIA o ZIP em pasta nova antes de atualizar e copie as DLLs de FFmpeg compatíveis para native.

## Sala nativa com observadores

Com dois a quatro clientes previamente pareados no host, execute por exemplo

~~~powershell
./stream.exe room demo 127.0.0.1:4343 alpha beta espectador
~~~

Para LAN substitua o loopback pelo IP privado do host. O host mostra uma porta UDP por cliente, começando em 4343. No cliente use ./stream.exe paired IP_DO_HOST:PORTA ID_LOCAL. Inicie com demo antes de usar window ou desktop. Todos entram como observadores. Em uma sala local digite grant alpha e depois grant beta. O perfil view recebe apenas vídeo e áudio. O comando release retira o controle. revoke beta encerra a participação de beta nesta sala. Para remover o pareamento de forma permanente use Acessos. O comando quit encerra a sala.

OBS1 usa um único encoder H.264 e fluxos MPEG-TS confiáveis com filas limitadas por cliente. O host inicia a captura após a primeira autenticação, espera tabelas de programa e uma unidade de acesso aleatório ao conectar um novo observador e desconecta consumidores lentos. A taxa de upload cresce com o número de clientes. Ajuste STREAM_KBPS por cliente e deixe STREAM_MAX_KBPS desativado nesta modalidade. A sessão compartilhada não habilita microfone, HDR ou RAW1. Para áudio de sistema use STREAM_LOOPBACK=1 no host e STREAM_LISTEN=1 nos clientes. A modalidade individual continua disponível para menor atraso.

O host solta a entrada anterior, gera uma concessão aleatória nova e espera a confirmação no canal ordenado. Datagramas com a geração anterior são rejeitados. Se o novo cliente não confirmar em 1,6 segundo, o anterior pode receber uma nova concessão. No ensaio com quatro clientes, um usuário view foi recusado, um controlador foi revogado e o anterior recuperou o controle após a suspensão de um cliente de teste. A cena demo não injeta comandos físicos. A sala web e a nativa são separadas.
## Recuperação do RAW1

Para ensaiar C03, use stream.exe displays no host, escolha uma saída com índice DXGI e informe a chave de 64 caracteres. Teste apenas em uma tela destinada ao ensaio, com uma cena de barras de cor. O compartilhamento de desktop transmite toda a saída selecionada.

~~~powershell
./campo.ps1 -Side host -Endpoint IP_DO_HOST:4343 -Source desktop -Transport raw -DisplayKey CHAVE -Seconds 1800
./campo.ps1 -Side client -Endpoint IP_DO_HOST:4343 -Source desktop -Transport raw -Seconds 1800
~~~

Durante a sessão, mova o cursor sobre cada barra, altere a resolução pelo Windows e volte ao modo original. Confira no cliente a posição do cursor, as cores, a continuidade e a ausência de outra tela. O script não troca o modo automaticamente. O host RAW1 usa NV12 e adaptação. Em field-host-*/capture.json cada geração registra o primeiro quadro-chave, o tamanho de entrada e saída e o intervalo desde o pacote anterior em ms. O zero na primeira entrada indica ausência de referência. O arquivo sem eventos não comprova recuperação. O registro não comprova a exibição no cliente.

O teste automático com janela sintética reproduziu um comando de reinício antes do primeiro quadro, dois redimensionamentos e um ajuste de bitrate fragmentado. A sessão recebeu um único cabeçalho, preservou a saída 1080p e decodificou sete barras com erro máximo de 5 em 255 nas retomadas. A duplicação de uma saída física continua pendente.

## Entrada simultânea e recuperação

O host rastreia separadamente os números de sequência do mouse com teclado e do controle mapeado em teclas. Se ambos pressionarem a mesma tecla, ela continua pressionada até a última fonte soltar ou expirar. Perder o foco do jogo no Windows cancela as duas fontes. O prazo de cada fonte é de 120 ms, com verificação periódica a cada 20 ms no Windows. O host tenta novamente as solturas de tecla que o sistema recusou enquanto a sessão permanece ativa.

No modo relativo cada atualização de uma fonte entrega no máximo 512 unidades por eixo. O receptor recupera o excedente acumulado nas mensagens seguintes até o limite de 4096 unidades por eixo. Um salto acima desse limite é truncado. A perda de foco, o vencimento da fonte e a troca para posição absoluta cancelam o saldo para evitar movimentos atrasados. O primeiro pacote focado estabelece a referência. Duplicatas ou pacotes antigos não prolongam o prazo.

Os testes de simulação usam sequências que atravessam o limite de 32 bits, perdas, reordenação e injeção simulada de falha na soltura. No teste físico, mantenha uma tecla no teclado do cliente e no controle mapeado ao mesmo tempo. Solte uma fonte de cada vez, tire o foco do jogo e interrompa a conexão. Confira se nenhuma tecla ou botão continua pressionado. A simulação não valida a entrega pelo sistema operacional ao jogo.
