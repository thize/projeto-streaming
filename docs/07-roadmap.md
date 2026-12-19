# 07 · Roadmap de implementação

[Índice](../README.md) · [Painel filtrável](../roadmap.html) · [Tarefas](08-backlog.md) · [Entrega e medições](26-entrega.md)

## Como ler as estimativas

As faixas são hipóteses de calendário para uma equipe dedicada de quatro a seis pessoas com experiência em Rust, GPU, mídia, aplicações nativas e testes. Pressupõem acesso a equipamentos, builds macOS e especialistas em drivers quando necessário. Cada faixa estima o tempo do marco com capacidade dedicada. Não é prazo contratado nem estimativa para uma pessoa trabalhando sozinha. A espera por hardware, assinatura de drivers e aprovação de lojas pode ampliar o calendário. Reestimar ao fim de M0, M2 e M3 com a execução observada. M9 não entra no escopo estimado da versão 1.0.

| Marco | Entrega verificável | Faixa em semanas | Decisão na saída |
|---|---|---:|---|
| M0 | Contratos, CI, simuladores e baseline | 2–4 | Fixar MVP técnico, bibliotecas candidatas e riscos |
| M1 | Player Windows local e launcher desacoplado | 4–7 | Aceitar apresentação, cor, áudio e custo do launcher |
| M2 | Primeira partida em LAN com mic | 6–10 | Confirmar o ciclo host → cliente → host em duas máquinas |
| M3 | Adaptação de rede, recuperação e benchmark físico | 5–9 | Escolher política de perda e perfil padrão |
| M4 | Windows avançado, drivers, HDR e múltiplas GPUs | 6–11 | Liberar candidato Windows para usuários de teste |
| M5A | macOS | 4–7 | Validar as quatro combinações entre Windows e macOS. |
| M7 | Web, internet e colaboração | 7–13 | Validar conexão direta, controle autorizado e proteção das funções de compartilhamento. |
| M6A | Android e iOS | 7–12 | Homologar autonomia, latência e estabilidade nos dois sistemas. |
| M8 | Distribuição estável e suporte | 4–8 | Pacote reproduzível, recuperação testada e matriz de suporte pública por versão. |
| M5B | Linux e Steam Deck | 5–9 | Homologar nove combinações desktop e repetir os testes de lançamento. |
| M6B | TVs e iPadOS | 3–6 | Validar cada dispositivo e repetir os testes de lançamento. |
| M9 | Expansões condicionadas | Separado | Promover cada extensão por métricas próprias e hardware disponível. |

## Ordem de execução

**M0 → M1 → M2 → M3 → M4 → M5A → M7 → M6A → M8 → M5B → M6B**

A e B identificam as duas entregas de M5 e M6. Cada etapa começa após a aprovação da anterior. M9 continua opcional após M6B.

- **Até M8** — a versão 1.0 cobre Windows, macOS, Android móvel, iOS e web. A matriz de I03 inclui apenas esses alvos. M5A testa Windows e macOS nos dois sentidos e entre máquinas do mesmo sistema. M6A testa os dois clientes com ambos os hosts.
- **Depois de M8** — M5B completa os nove pares desktop. M6B cobre Android TV, Google TV, tvOS e os testes específicos de iPadOS. Repetir os critérios de I01 a I05 para cada novo alvo, incluindo atualização, estabilidade, documentação e reversão. Samsung e LG permanecem em M9.
- **Estimativa sequencial** — 12 a 21 semanas até M2, 45 a 81 até M8 e mais 8 a 15 para M5B e M6B. A divisão é preliminar e preserva o total de 53 a 96 semanas até M6B.

## Primeiros dez dias úteis propostos

| Dias | Trabalho | Evidência esperada |
|---|---|---|
| 1–2 | A01 e início de A02. Criar manifesto, README de build, licença em análise, versões e revisão das fronteiras. Reservar duas máquinas | Clone local independente e executável mínimo iniciando |
| 3–4 | A03 e A04. Criar tipos de mídia, relógio virtual, fonte de teste, IDs e consumidor simulado | Fixture determinística e traço reproduzível com falha induzida |
| 5 | A05. Configurar testes, formato, relatório de dependências e redação de logs | CI rejeita mudança incompatível de protocolo e vazamento de segredo fictício |
| 6–7 | A06. Montar duas variantes de controle local e transporte de pacotes sintéticos | Latência, bytes, bloqueio entre classes e custo de dependências registrados |
| 8–9 | A07. Rodar máquina de estados com permissões e falhas de dispositivo simuladas | Cancelar, revogar e reconectar sem recurso duplicado |
| 10 | Revisar o que foi observado, fechar riscos abertos, iniciar B01 ou completar pré-requisitos | Ata de decisão, baseline e previsão revisada. Não marcar M0 como concluído sem evidência |

## Divisão de responsabilidade sugerida

| Frente | Responsabilidade primária | Alinhamento obrigatório |
|---|---|---|
| Core e rede | Contratos, clocks, transporte, segurança e retomada | Fixtures compartilhadas com todos os clientes |
| Vídeo e sistemas | Captura, encode, decode, render e drivers | Relatórios por GPU com QA e limites de fila com core |
| Produto e clientes | GPUI, Kotlin, SwiftUI, web, perfis e acessibilidade | Estado único vindo do Rust e regras comuns de input |
| Áudio e dispositivos | Loopback, mic, sincronização, controles e permissões | Diagramas de rota e liberação com o agente do host |
| QA e distribuição | Automação, laboratório, pacotes, métricas e incidentes | Aprovação independente de cada alvo anunciado |

## Portões de decisão

- **M0** — se GPUI exigir uma alteração permanente na biblioteca externa, comparar o custo com Slint usando o launcher funcional. Manter a fronteira IPC para que essa troca não afete o player.
- **M2** — se a transmissão local consumir CPU excessiva, inspecionar readback, cópias, fila, conversão de cor e timers antes de trocar a linguagem. Não ampliar os backends enquanto a primeira sessão perder estado.
- **M3** — não promover o híbrido FEC/RTX se ele aumentar congelamentos ou custo total sem benefício no prazo. Publicar os resultados por rota.
- **M4** — separar suporte demonstrado de modo experimental. Uma GPU que anuncia HEVC 4K e falha no teste deve receber fallback persistido.
- **M7** — se WebRTC satisfizer os mesmos critérios de latência e estabilidade, revisar o custo do protocolo adicional com dados antes de congelar a versão 1. Acesso pela internet só após revisão de segurança.
- **M6A** — manter interface nativa. Se o celular aquecer, investigar decoder, cópias, composição, taxa da tela e rádio com o mesmo perfil. O desktop não fornece evidência térmica para celular.
- **M8** — versão estável requer evidência identificável, pacote anterior recuperável e lista pública de limitações.

## Conclusão de uma tarefa

Cada tarefa pede código ou decisão revisável, testes de sucesso e falha, atualização de documentação e evidência do critério específico. Registrar o identificador do build e o caminho do resultado em planejamento.json ao concluir. Registrar causa, impacto e alternativa para tarefas bloqueadas. Corrigir a origem de um bloqueio quando possível. Nenhuma etapa já foi marcada como entregue com base apenas na PoC.
