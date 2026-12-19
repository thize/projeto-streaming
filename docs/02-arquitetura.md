# 02 · Arquitetura e fronteiras de implementação

[Índice](../README.md) · [Sessão e rede](03-sessao-rede.md)

## Topologia de execução

```mermaid
flowchart LR
  subgraph H[Host]
    Admin[Painel e CLI] --> S[Serviço e autorização]
    S --> A[Agente da sessão do usuário]
    A --> Cap[Captura e áudio]
    Cap --> Enc[Conversão e encoder]
    A --> Dev[Input e microfone virtual]
  end
  subgraph N[Transporte por sessão]
    Enc --> P[Mídia com prazo]
    C[Controle e comandos] --> Dev
    S <--> C
  end
  subgraph D[Cliente nativo]
    L[Launcher ou menus] --> R[Runtime de sessão Rust]
    P --> Dec[Decoder e relógio de áudio]
    Dec --> Out[Superfície e saída de som]
    In[Input e mic] --> C
    R --> Dec
    R --> In
  end
  P --> W[Adaptador WebRTC opcional]
  W <--> B[Browser ou TV]
  W --> C
```

**Separação de processos.** O serviço gerencia identidade, políticas, descoberta e ciclo de vida. O agente no contexto do usuário captura a tela e aplica input. Um auxiliar com privilégios mínimos só executa operações tipadas de dispositivo quando indispensável. O launcher nunca recebe privilégios de driver. No desktop, o player assume a sessão e confirma a transferência antes que o launcher feche. Em mobile, o núcleo é uma biblioteca do app e segue o ciclo de vida do SO.

## Monorepo a criar em M0

```text
Cargo.toml, Cargo.lock, rust-toolchain.toml
apps/
  host-service/     host-agent/       host-cli/
  desktop-gpui/     player/           web/
  android/          apple/
crates/
  domain/           protocol/         session/
  auth/             discovery/        transport/
  congestion/       recovery/         webrtc-adapter/
  capture/          video/            presentation/
  audio/            microphone/       input/
  library/          display/          transfer/
  metrics/          storage/          ffi/
native/
  windows/          linux/            apple/        android/
drivers/            packaging/        design/
tests/
  contracts/        fixtures/         integration/
  network/          hardware/         endurance/
bench/              ci/               docs/         ferramentas/
```

Começar com os módulos que possuem comportamento testável. Separar em crates quando houver uma fronteira de dependência ou plataforma. Não criar dezenas de pacotes vazios. Manter o plano e o código no novo repositório, com builds fora da árvore dos projetos antigos.

## Responsabilidades e dependências

| Camada | Entrada e saída | Invariante |
|---|---|---|
| domain e protocol | Tipos, limites, mensagens, versões e erros | Sem UI, SO ou sockets. Decodificação rejeita tamanho inválido antes de alocar |
| session e auth | Eventos, credenciais locais e políticas → ações | Um proprietário do estado. Repetir uma mensagem idempotente não duplica efeito |
| transport, recovery e congestion | Datagramas autenticados, feedback e prazos → envio ou descarte | Sem chamadas de UI. Cada cliente tem filas, orçamento e métricas próprios |
| capture e video | Superfície de GPU e metadados → unidades comprimidas e operação inversa | Referência de superfície só volta ao pool após conclusão da GPU |
| presentation e audio | Frame ou PCM com timestamp → saída física | Não aguardar rede no callback de áudio. Descarte observável por causa |
| input e microphone | Eventos e PCM → ações autorizadas do agente | Permissão revalidada na aplicação. Revogar sessão neutraliza dispositivos |
| display e library | Configuração negociada e ID do aplicativo → recursos locais | Registrar restauração antes de mudar tela. Não aceitar linha de comando remota livre |
| metrics e storage | Eventos agregados → overlay, relatórios e configurações | Fora das threads críticas. Sem conteúdo de áudio, tela, teclas ou tokens |
| ffi e apps | Handles, comandos e snapshots → UI | Contratos versionados. A UI nunca transporta um frame bruto por Dart, JNI, JSON ou Swift |

## Contratos internos propostos

| Contrato | Campos mínimos | Ciclo de vida |
|---|---|---|
| SessionSpec | versão, ID, papel, permissões, codecs, FPS, limites e perfil | Imutável por geração, troca atômica na renegociação |
| GpuFrame | ID, geração, timestamp, formato, cor, plano, handle opaco e sincronização | Move entre estágios, liberação condicionada a fence ou semáforo |
| EncodedUnit | ID, referência, PTS, duração, camadas, tamanho e prazo | Buffer do pool, fragmentado sem duplicação desnecessária |
| AudioBlock | stream, primeiro índice de amostra, taxa, canais e duração | Ring buffer pré-alocado com relógio próprio |
| InputEvent | dispositivo, sequência, geração, tipo e estado | Ordem por classe e deduplicação antes da injeção |
| SessionStats | janela de tempo, percentis, perdas por causa, recursos e rota | Agregação local e publicação limitada, inicialmente 2 Hz |
| SessionError | etapa, categoria, código local, possibilidade de recuperação e ação | Mensagem traduzida na UI, contexto técnico redigido no log |

Interfaces a implementar com simuladores antes dos adaptadores físicos: CaptureSource, VideoEncoder, VideoDecoder, Presenter, AudioEndpoint, InputSink, DisplayLease e Transport. Cada uma expõe negociação de capacidades, início, operação, cancelamento e liberação. Um timeout em hardware não bloqueia o encerramento do serviço.

## Concorrência e memória

- Tokio atende descoberta, controle, IPC, configuração e tarefas não críticas. Usar threads dedicadas somente onde o perfil mostrar benefício ou a API exigir afinidade. Cada contexto gráfico tem proprietário explícito.
- Captura, envio, recepção, decoder e apresentação usam filas limitadas por tempo e tamanho. Captura saturada substitui a superfície ainda não codificada. Fila comprimida exige análise de dependências. Fila de apresentação pode descartar frames já decodificados.
- Separar relógios de mídia, aquisição de input, reprodução e telemetria. Nunca manter um mutex de UI durante uma espera de GPU, rede ou áudio. Reutilizar buffers e não gravar logs síncronos por frame.
- Começar com uma superfície pendente entre captura e encoder e uma pronta para apresentar no modo competitivo. Esses limites não incluem referências internas dos codecs. Medir e recalibrar por dispositivo.
- No encerramento, cancelar produtores, interromper input, silenciar endpoints, drenar até o prazo, liberar superfícies, restaurar sistema e só então confirmar o fim. Um supervisor limpa recursos de um agente que caiu.

## IPC, bindings e armazenamento

Desktop usa named pipes no Windows e sockets Unix nos demais sistemas, com autorização por identidade local. Passar credencial de sessão efêmera por IPC autorizado, nunca por argumentos ou logs. O launcher pode reconectar ao player pelo ID da sessão. A perda da interface não derruba o stream.

Em Android, usar JNI para Surface, ciclo de vida e eventos sensíveis. Em Apple, usar ponte C para objetos de mídia. Avaliar UniFFI para modelos e comandos de menor frequência nas duas famílias. A fronteira fornece criação de cliente, descoberta, pareamento, configuração de superfície, conexão, entrada, estatísticas, desconexão e destruição. Testar callback tardio, cancelamento durante conexão, geração antiga, ponteiro inválido e destruição duplicada. Não propagar panic ou exceção entre linguagens.

| Dados | Destino | Regra |
|---|---|---|
| Preferências, limites e perfis exportáveis | TOML + Serde | Versão explícita, validação e gravação atômica |
| Hosts, biblioteca, capacidades, histórico e permissões | SQLite | IDs estáveis, migração transacional, cópia antes de upgrade |
| Chaves privadas e tokens | Cofre do SO | SQLite armazena apenas referência. Apagar na revogação quando aplicável |
| Estado anterior de tela e som | Diário local de recuperação | Persistir antes do efeito. Confirmar restauração e reconciliar após reinício |
| Diagnóstico | Ring buffer local e exportação voluntária | Rotação por espaço e tempo. Exportação sem dados de conteúdo |

Tabelas mínimas: peers, grants, apps, profiles, capability_cache, session_journal e schema_version. Invalidar o cache de benchmark ao mudar driver, adaptador, monitor, codec ou versão do backend. Não sobrescrever uma escolha manual feita pelo usuário durante a sessão ao restaurar o ambiente.
