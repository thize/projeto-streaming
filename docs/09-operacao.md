# 09 · Operação, segurança e distribuição

[Índice](../README.md) · [Validação](06-validacao.md)

## Build e integração contínua

1. Fixar a versão do Rust e ferramentas, Cargo.lock dos executáveis, compiladores nativos, versão de FFmpeg e opções de build. Documentar dependências, origens, checksums e artefatos de terceiros. A nova árvore não depende de um checkout das referências.
2. Na primeira CI, rodar formato, Clippy, testes unitários, integração de contratos, controle de dependências e verificação dos bindings. Usar dados sintéticos e adaptadores falsos para simular GPU, áudio, rede e falhas sem hardware.
3. Habilitar agentes Windows x64, Linux x64, macOS com Xcode, Android SDK/NDK e web. Compilar por recurso e aplicar testes para o conjunto mínimo e o padrão completo. Fixar também Gradle, versões de SDK e lockfiles web.
4. Rodar ensaios de desempenho apenas em hardware identificado e livre de compilação simultânea. A CI em máquina virtual não certifica latência de apresentação ou gasto de bateria.
5. Em release, gerar inventário de componentes por pacote, licenças, símbolos privados, hashes e manifesto assinado. Separar chaves e ambientes de desenvolvimento, teste e produção. Nunca armazenar chaves de distribuição no repositório.

## Modelo de permissões

A confirmação local concede somente as ações selecionadas. Controle do host, administração, acesso remoto e distribuição de arquivos têm autorizações distintas. O usuário local pode revogar todas as sessões por um comando ou atalho de emergência.

| Capacidade | Padrão de projeto | Ao revogar ou perder conexão |
|---|---|---|
| Visualizar tela e som | Solicitar no pareamento e indicar sessão ativa | Parar captura e invalidar a geração |
| Teclado, mouse e controle | Concessão separada. Observador não controla | Neutralizar dispositivos e limpar eventos pendentes |
| Microfone | Desligado até consentimento explícito | Fechar entrada e silenciar saída virtual imediatamente |
| Biblioteca e execução | IDs cadastrados pelo host | Bloquear novos inícios. Não finalizar jogo preexistente |
| Clipboard e arquivos | Desativados inicialmente, direção e destino delimitados | Cancelar transferência, invalidar acesso e tratar fragmentos |
| Monitor virtual e privacidade | Autorizar por cliente e preservar saída de emergência | Restaurar estado salvo mesmo se agente não responder |
| Encerrar aplicativo, reiniciar e desligar | Negado por padrão, confirmação diferenciada | Invalidar ação pendente |
| Administração e atualização | Local no primeiro lançamento | Encerrar sessão administrativa e manter streaming separado |

Verificar formato, ordem, comprimento, quotas e autenticação de todas as mensagens recebidas. Limitar pressão de convites, recursos simultâneos e dados pendentes. Negar execução de caminhos remotos arbitrários e impedir gravação de arquivos fora da pasta permitida. Revisar a cadeia de autenticação e distribuição antes de abrir acesso externo. O produto não precisa de acesso privilegiado contínuo para toda a UI.

## Recuperação e suporte

| Incidente | Comportamento imediato | Evidência para diagnóstico |
|---|---|---|
| Tela preta ou decoder travado | Solicitar recuperação de vídeo, depois recriar uma vez e recuar de perfil | Último frame por estágio, formato, GPU e motivo |
| Áudio atrasado | Medir ocupação, corrigir deriva, ressincronizar sem acumular minutos de atraso | Relógio, underruns, dispositivo e taxa |
| Microfone no endpoint errado | Silenciar e abrir seleção local com teste de nível | Direção e identificador anonimizado |
| GPU removida ou SO suspenso | Interromper produtores, invalidar handles e recriar recursos | Geração, código do driver, estado e duração |
| Queda do agente ou serviço | Desativar input, restaurar dispositivos pelo diário local | Recursos reservados, alterações revertidas e pendências |
| Instalação ou update incompleto | Voltar à versão válida anterior e recuperar dados compatíveis | Hash, canal, versão, etapa e erro de instalação |
| Comprometimento de dispositivo pareado | Revogação local, invalidar convites e interromper acesso | Evento com hora, resultado e ID pseudônimo |

O pacote de suporte deve permitir pré-visualização antes de exportar. Incluir versão e perfil, tempos por estágio, erros, tipos de rota e uso de recursos. Não registrar credenciais, conteúdo da tela, áudio, texto digitado, clipboard, dados de jogos ou caminhos pessoais completos. Relatórios externos apenas com consentimento.

### Medidas de cada sessão

Cada sessão grava um CSV por lado, `metrics-host-*.csv` e `metrics-client-*.csv`, com uma linha por segundo. Fica na pasta de logs (`~/Library/Logs/Stream` no macOS, `%LOCALAPPDATA%\Stream\logs` no Windows). São mantidos os 20 mais recentes. `STREAM_SESSION_METRICS=0` desliga.

- Nos dois: atraso da rede, janela de envio, tráfego e perdas do QUIC.
- No host: tamanho e tempo de envio dos quadros, fila livre, quadros descartados, pedidos de recuperação e tempos da captura.
- No cliente: quadros entregues, perdidos e recuperados, fila do player e pacotes de som recebidos, perdidos e fora de hora.
- No log do cliente, `player_stats` traz a cada minuto os tempos de decodificação, espera e apresentação.

No celular, a perda de som aparece nas estatísticas da sessão.

## Entrega por canal

| Canal | Pacote pretendido | Testes mínimos |
|---|---|---|
| Windows | Instalador assinado para host/cliente e player portátil sem driver quando possível | Instalação por usuário, serviço com elevação explícita, reparo, upgrade e remoção |
| Linux | AppImage de cliente e pacote de serviço adequado ao ambiente, avaliar Flatpak | Dependências em distro limpa, portal, permissões, Wayland e X11 |
| macOS | Aplicativo assinado e notarizado | Instalação, autorização de tela, atualização e desinstalação |
| Android e TV | APK de laboratório e pacote para loja | ABI, permissões mínimas, foco, instalação limpa e retomada |
| iOS e tvOS | Canal interno, teste em aparelhos e distribuição pela loja | Assinatura, ciclo de vida, permissões e revisão de capacidades |
| Web | Bundle estático versionado e sinalização autenticada | Expiração de convite, cache de versão, browser compatível e CSP |
| Tizen e webOS | Web e pacote específico se necessário | Versão do firmware, loja, gamepad, decoder e restrições do SDK |

Canais interno, prévia e estável. Atualizar fora de partidas ativas. Testar migração com cópia de dados anterior e recuperação quando a versão nova não inicia. Em lojas, usar os mecanismos do fabricante. Drivers têm ciclo e rollback próprios. Não distribuir instaladores de terceiros sem verificar os termos e a origem. Revisar também codecs, flags da distribuição FFmpeg, licenças das referências, bibliotecas, arte, fontes e dependências do GPUI antes de publicar.

## Registro de risco

| Risco | Sinal observável | Mitigação e responsável |
|---|---|---|
| Crescimento de escopo | Muitos portes sem uma sessão estável | Produto prioriza M2 e usa contratos falsos para desbloquear UI |
| Incompatibilidade de driver | Erro de textura, cores ou reset | Vídeo limita por combinação, recua de perfil e mantém reprodutor mínimo |
| Deriva do framework | Compilação depende de patch local | Desktop fixa revisão e testa atualização em ramo isolado |
| Latência escondida | Tempos internos bons e resposta física ruim | QA mede painel, compositor, rede e backlog no encoder |
| Custo de dois transportes | Bugs corrigidos só em uma via | Rede compartilha adaptação e testes e revê decisão em M7 |
| SDK ou loja impede integração | Falta de decoder, input, permissões ou driver | Plataforma publica suporte por modelo e prepara alternativa limitada |
| Persistência indesejada de acesso | Sessão continua após revogação | Segurança trata como bloqueador e interrompe a distribuição |
| Regressão térmica | FPS cai após alguns minutos | Mobile reduz custo da composição e negocia perfil sustentado |

## Checklist para promover uma versão

- [ ] Matriz de builds e dispositivos publicada com limitações e bugs conhecidos.
- [ ] Critérios de latência, estabilidade e qualidade confrontados com a baseline da versão anterior.
- [ ] Instalação limpa, upgrade, reversão e desinstalação testados com e sem drivers.
- [ ] Revogação, cancelamento e encerramento abrupto não deixam acesso, microfone ou dispositivo ativo.
- [ ] Pacotes assinados, integridade validada e inventário de dependências revisado.
- [ ] Guia de entrada, solução de problemas e procedimento de recuperação disponíveis em PT-BR e inglês.
- [ ] Aprovação de release registrada e canal de retorno ensaiado. Pausar expansão ao detectar crash, acesso indevido, perda de configuração ou regressão confirmada.
