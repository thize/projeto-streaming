# 03 · Sessão, transporte e comandos

[Índice](../README.md) · [Motor de mídia](04-midia.md)

## Estados e falhas

| Estado | Evento de saída | Ação em falha |
|---|---|---|
| Desconectado | Selecionar host ou introduzir IP | Diagnosticar anúncio, interface e rota. Permitir cancelar |
| Pareando | Confirmação local e identidade verificada | Expirar convite, limitar tentativas e invalidar código reutilizado |
| Autenticando | Identidade aceita e permissões carregadas | Recusar sem iniciar captura. Exibir causa local sem expor segredos |
| Negociando | Capacidades compatíveis e perfil confirmado | Oferecer alternativa SDR/H.264 ou explicar incompatibilidade |
| Preparando | Tela, áudio, encoder e dispositivos prontos | Desfazer em ordem inversa e salvar motivo |
| Transmitindo | Encerrar, revogar, trocar perfil ou perder rota | Parar injeção de comandos se o vínculo não for válido |
| Reconectando | Nova autenticação, nova geração de mídia e frame de recuperação | Encerrar ao vencer a concessão e restaurar estado |
| Encerrando | Limpeza confirmada e diário reconciliado | Manter recuperação pendente e oferecer reparo local |

Qualquer estado aceita cancelamento. Cada sessão tem identificador opaco e uma geração crescente por reinicialização. Pacotes de gerações anteriores não podem reativar permissões nem injetar eventos.

## Negociação inicial

```mermaid
sequenceDiagram
  participant C as Cliente
  participant S as Serviço
  participant A as Agente do host
  C->>S: Descoberta, versão e autenticação
  S-->>C: Identidade, autorização e capacidades
  C->>S: Solicitação de app, vídeo, som e input
  S->>A: Reservar recursos permitidos
  A-->>S: Configuração efetiva ou alternativas
  S-->>C: Perfil proposto e parâmetros de transporte
  C->>S: Confirmar e sinalizar decoder pronto
  S->>A: Ativar geração
  A-->>C: Configuração do codec, frame de recuperação e áudio
  C-->>A: Feedback de recepção e apresentação
  C->>A: Input e microfone permitidos
  C->>S: Encerrar ou transferir
  S->>A: Revogar geração e restaurar dispositivos
  S-->>C: Resultado da limpeza
```

Descoberta anuncia somente identificador público mínimo e endereço. Convite por QR ou código curto tem validade curta, uso único, confirmação visível e limite de tentativas. Vincular a identidade verificada ao dispositivo. Tratar reconexão como retomada autenticada. Desconfiar de qualquer rede, inclusive local. Não implementar primitivas criptográficas próprias.

## Contrato de protocolo v0 a especificar em M0

Usar esquemas Serde limitados no controle e mensagens binárias de tamanho conhecido para eventos frequentes. Documentar tipos, endianness, tamanhos máximos e comportamento de campos desconhecidos. Versionar major e minor. Major incompatível falha antes da reserva. Minor negocia a interseção. Manter fixtures de duas versões consecutivas na CI. Não duplicar cabeçalhos e sequências já oferecidos pelo transporte.

| Grupo | Conteúdo indispensável | Condição de aceite |
|---|---|---|
| Hello e capacidades | Versão, identidade, resolução, taxas, codec, perfil, profundidade, HDR, canais, input e transporte | Recusar combinações impossíveis antes de alterar a tela |
| Oferta e aceitação | ID da solicitação, ID da sessão, geração, permissões, parâmetros efetivos, motivo de fallback | Repetir confirmação não inicia segundo processo |
| Mídia RTP | SSRC por stream, sequência, timestamp, marcador, identificador de frame e metadados negociados | Reagrupar fragmentos válidos, lidar com wrap e limitar frames incompletos |
| Controle | Pausar, mudar qualidade, solicitar sincronização, permissão, heartbeat e encerrar | Confirmação idempotente com prazo e motivo de recusa |
| Feedback | RTT, variação de chegada, perda antes e depois de recuperação, atraso de filas, tempo de decode e apresentação | Amostras antigas não alteram perfil atual |
| Input e retorno | ID e geração do dispositivo, sequência, evento, posição, botões e vibração | Descartar duplicatas e neutralizar após timeout |
| Transferência | ID, tamanho, nome saneado, blocos, progresso, verificação final e cancelamento | Sem escrita fora do destino, sem arquivo final parcial |

**Transporte nativo proposto.** RTP sobre UDP para vídeo, áudio e microfone. Usar implementação mantida de SRTP com estabelecimento autenticado de chaves. Controle confiável e datagramas de input precisam de biblioteca com canais independentes e controle de congestionamento. Em M0 comparar QUIC com streams e datagramas contra DataChannels de uma implementação WebRTC. Só fixar dependência após testar interoperabilidade, suporte mobile, licença, manutenção, latência e competição com a mídia. Se houver controladores de congestionamento separados, compartilhar orçamento total e priorizar áudio e comandos.

**Web.** Usar WebRTC com sinalização autenticada e negociação ICE. Preservar DTLS-SRTP, feedback e DataChannels da biblioteca. Começar em LAN/VPN. Em acesso externo testar STUN, NAT restritivo, IPv6 e relay TURN opcional. Exibir se a conexão é direta ou por relay. Não expor o painel administrativo como parte da página pública. Não assumir que o TailRTC, voltado ao host, implementa um receptor nativo completo.

## Algoritmo de adaptação

1. Estimar a banda útil e o atraso de fila por retorno de tempo de chegada, perda, RTT mínimo recente e ocupação local. Separar perda de rede de descarte por atraso, decoder saturado e limitação da tela.
2. Reservar banda para controle, áudio e microfone. Contabilizar cabeçalhos, criptografia, paridade e retransmissões antes de escolher bitrate de vídeo. Reduzir primeiro transferências em segundo plano.
3. Distribuir pacotes por orçamento de tempo e tamanho, com limite de rajada. Derivar o payload da MTU efetiva, descontar os cabeçalhos e verificar a rota novamente após troca de interface.
4. Para cada lacuna, estimar o tempo restante até apresentação menos decode, render e margem. Reenviar se houver chance de chegar no prazo ou se recuperar uma referência ainda útil. Limitar tentativas por bloco.
5. Calibrar paridade Reed–Solomon em blocos pequenos para perdas observadas. Paridade é preventiva. Não aumentar FEC indiscriminadamente quando a fila de rede estiver crescendo.
6. Reduzir o bitrate rapidamente em congestão persistente. Só subir após estabilidade. Como hipótese inicial, avaliar janelas de 250 ms e exigir 3 s de estabilidade para subir. Alterar uma dimensão de cada vez, registrar motivo e evitar ciclos.
7. Se o gargalo for GPU do host ou decoder, reduzir resolução ou FPS ou trocar backend com nova geração. Se a rede estiver estável e distante, não transformar automaticamente RTT alto em buffer alto.

Exemplo de orçamento: restam 12 ms até a exibição e o cliente reservou 3 ms para decode e apresentação. O pedido, resposta e processamento devem caber em 9 ms. RTT de 35 ms inviabiliza recuperar esse frame para sua apresentação original.

## Política de input

| Classe | Semântica | Teste obrigatório |
|---|---|---|
| Mouse absoluto | Posição mais nova com sequência. Clique confiável carrega a posição associada | Clique não aterrissa no destino anterior após reordenação |
| Mouse relativo e roda | Contadores cumulativos por eixo, diferenças modulares, baseline no início e confirmação final de repouso | Perder um pacote e duplicar outro preserva deslocamento total |
| Teclas, botões e toque inicial/final | Eventos confiáveis ordenados por dispositivo, IDs únicos e snapshot periódico | Sem tecla presa depois de perda de foco, suspensão ou troca de rota |
| Analógicos, giroscópio e toque em movimento | Estado recente, sem reaplicar amostra velha. Estado neutro ao remover dispositivo | Girar e desconectar termina em neutro mesmo com perda |
| Caneta e touchpad | Coordenadas normalizadas por orientação, região ativa e escala. Pressão se anunciada | Sem deslocamento em ultrawide, letterbox ou rotação |
| Vibração e gatilhos | Retorno por controle, intensidade com limites e duração | Parar na liberação da concessão e ignorar feedback atrasado |
| Clipboard e arquivos | Confiáveis, opcionais, fila de fundo e autorização independente | Nenhum evento de tecla ou áudio espera o término de arquivo |

No host, conceder um único proprietário de controle por sessão até ativar explicitamente o modo multijogador. Observadores não recebem tokens de controle. Na troca de cliente, neutralizar o antigo antes de aceitar o novo. Reconexão deve solicitar snapshot do teclado, gamepad e cursor e uma atualização de imagem.

## Recuperação

Ponto de partida para testes: heartbeat de 1 s, perda de três sinais inicia recuperação se a mídia também parou, e janela de retomada de 30 s. A segurança de input tem temporizador independente e mais curto, com liberação imediata em desconexão detectada. Não derrubar a sessão apenas porque o desktop está estático. Em mudança Wi-Fi/celular, validar a rota, reautenticar, zerar estimativas de banda, reduzir temporariamente a taxa e renegociar. O operador local pode encerrar o acesso sem esperar o timeout.
