# 06 · Laboratório, metas e critérios de aceite

[Índice](../README.md) · [Backlog](08-backlog.md)

## Evidência de partida

Ensaios anteriores na máquina Windows com Ryzen 7 5700X3D, RTX 4070 SUPER e tela virtual de 60 Hz. Não são métricas do produto futuro.

| Observação da PoC | Decisão apoiada | Limite |
|---|---|---|
| GPUI em janela estática usou 79,06 MiB privados e 43,63 MiB de VRAM. Flutter usou 391,18 e 282,88 MiB | Experimentar GPUI com launcher independente | Três execuções com uma linha de texto. Houve ajuste local de compatibilidade no GPUI 0.3.0 para Rust 1.98.1 |
| D3D11VA teve maior vazão em cinco de seis combinações, e apresentou 12 de 12 cenários | Começar pelo caminho D3D11VA e DXGI | Superfície final 960 × 540. HEVC registrou aviso de unidade auxiliar ignorada. Não prova resposta física em 4K |
| D3D12VA falhou em HEVC 4K em três tentativas isoladas e dois modos de apresentação | Manter experimental e reproduzir com outros drivers | Causa raiz ainda desconhecida. Não generalizar a toda API |
| O teste com textura Flutter de pixels pela CPU mostrou leitura de cerca de 52 IDs distintos/s para 60 envios/s | Evitar esse caminho em partida | Não representa textura GPU nem celulares |
| libopus em 5 ms, complexidade 4, levou 4,415 ms por segundo de áudio. TailOpus em 20 ms, 2,715 ms | Preferir flexibilidade de libopus | Sinal sintético. Ainda falta teste de escuta, potência e perda |

Referências locais para consulta na pasta irmã win-latency-poc: validation/STACK.md, validation/COMPARACAO.md, validation/audio_levels.csv, validation/decoders.csv e results/comparacao.md. Não linkar binários de nenhum projeto antigo no build de produção.

## Como medir

1. Criar cena de referência com texto rolando, movimento rápido, gradientes, marcador de frame, flash acionado por botão e clique sonoro sincronizado. Usar material próprio. Salvar seed e hash.
2. Registrar cliente, host, revisão, nível de otimização, driver, monitor ativo, refresh real, escala, energia, VSync/VRR, resolução recebida e de apresentação, carga de fundo e rota. Verificar visualmente que não há tela preta nem decoder de software inesperado.
3. Fazer aquecimento de 30 segundos e pelo menos cinco execuções de três minutos por variante crítica, alternando a ordem. Congelar fonte e bitrate ou manter qualidade comparável, conforme a pergunta. Repetir quando a variação entre rodadas for maior que a diferença.
4. Comparar o novo produto com o fork Artemis/Apollo, Moonlight/Sunshine e TailRemote em perfis comuns. Publicar separadamente testes com recursos exclusivos. Não usar resultados promocionais como baseline.
5. Medir botão → pixel com acionador e sensor óptico ou câmera rápida, baseline local idêntica e mesma posição de leitura do painel. A 240 quadros/s a resolução temporal é cerca de 4,17 ms. Não declarar precisão submilissegundo com essa câmera. Coletar ao menos 200 acionamentos para mediana e 1.000 ao publicar P99.
6. Para medições internas, usar relógio monotônico por máquina e IDs de evento/frame. Nunca subtrair clocks de hosts diferentes sem sincronização e erro estimado. RTT/2 não é atraso unidirecional medido. Distinguir espera por apresentação, retorno da API, composição e emissão de luz.
7. Guardar dados brutos, versão do esquema e sumário em bench/results/<run-id>. Incluir séries temporais e contagens de eventos descartados. Falhas, fallback e amostras excluídas ficam explícitos.

## Metas iniciais para calibrar em M0–M3

Cenário de referência: dois computadores com aceleração, LAN cabeada, RTT até 2 ms, sem perda induzida, H.264 SDR e áudio estéreo. Separar números de notebooks, TVs e celulares. As metas abaixo são hipóteses de engenharia. Registrar exceções por perfil com justificativa, sem reduzir metas silenciosamente.

| Indicador | Meta inicial | Método |
|---|---|---|
| Atraso adicional de streaming | Mediana abaixo de 15 ms a 1080p60, 10 ms a 1080p120, 18 ms a 4K60 e 15 ms a 4K120 | Mediana física remota menos baseline local pareada. Publicar também P95/P99 e incerteza |
| Resposta irregular | P99 adicional menor que a meta mediana mais dois períodos da tela | Comparar distribuições e picos com a referência |
| Perda visual em LAN estável | Menos de 0,1% de frames ausentes na apresentação e nenhum congelamento acima de 100 ms em 30 min de movimento | ID visível, instrumentação do compositor e câmera. Separar substituições, perda real e cena estática |
| Fila de apresentação | Mediana abaixo de 1 ms no perfil competitivo em saída compatível | Tempo após decoder até seleção, registrando separadamente espera anterior |
| CPU em 1080p60 | Menos de 3% da capacidade total da CPU por ponta | Somar processos do produto incluindo auxiliares e codecs. Informar também equivalentes de núcleo |
| Memória | Host ocioso abaixo de 50 MiB. Host e cliente em jogo abaixo de 150 MiB privados cada em 1080p60 | Somar processos ativos por máquina. Medir residente e VRAM separadamente, informar se launcher fechado |
| Áudio | Sem underrun em 30 min na LAN de referência. Desvio A/V absoluto P95 até 40 ms | Flash mais clique, sinal de retorno e contador do dispositivo |
| Retomada | Voltar em até 5 s depois que a rota local estiver de novo disponível | Interromper 10 s, preservar o processo do jogo e impedir duplicidade de input |
| Estabilidade | Zero crash e recursos órfãos. Sem tendência de crescimento contínuo após aquecimento | Sessões de 8 h por família, 24 h em candidatos desktop e 72 h antes de ampliar o canal estável |
| Custo no jogo local | Queda mediana de FPS até 5% e reportar 1% lows | Mesma cena com serviço desligado, ocioso e transmitindo |
| Mobile | Definir orçamento por aparelho após baseline | Wh/h, temperatura, FPS sustentado e P99 após 30 min. Repetir ligado à bateria com brilho e rede fixos |

## Matriz de cenários

| Cenário | Variações | O que verificar |
|---|---|---|
| Vídeo | 720p, 1080p, 1440p, ultrawide e 4K. 30, 60, 90, 120, 144, 165 e 240 FPS nas telas disponíveis | Decodificação real, qualidade, cor, HDR, VRR e cadência |
| Rede | RTT 1, 10, 30, 60, 120 e 240 ms. Jitter 0, 5, 20 e 50 ms. Perda 0, 0,1, 1, 3, 5 e 10% | Banda de 5 a 1.000 Mbps, perdas em rajadas, reordenação, duplicação e troca de rota |
| Recuperação | Sem reparo, só FEC, só RTX e híbrido, com mesma banda total | Frames úteis antes do prazo, paridade, bytes atrasados, travamentos e qualidade |
| Input | Mouse 125–1.000 Hz ou mais conforme disponível, teclado, gamepad, toque e quatro controles | Ordem, delta final, neutralização e perda de foco |
| Áudio | PCM de referência, som real, mic ligado/desligado, Bluetooth, surround e troca de endpoint | Escuta cega com volumes iguais, eco, drift e falhas após suspensão |
| Falha | Remover monitor, derrubar agente, trocar GPU, negar permissão, suspender e reiniciar serviço | Recriação limitada, reversão e mensagem acionável |
| Carga | Host saturado, upload concorrente e dois clientes | Impedir starvation de comandos e degradação injusta de sessões |
| Distribuição | Instalação limpa, upgrade anterior, pacote inválido, rollback e desinstalação | Preservação de dados, restauração de drivers e identidade do cliente |

Não executar o produto cartesiano a cada alteração. CI usa testes unitários e fixtures determinísticos. A rotina noturna cobre as combinações prioritárias e amostragem por pares. Antes de uma release, executar toda a matriz declarada como suportada, mais as regressões já encontradas.

## Critério de regressão

Falha funcional, vazamento de acesso, crash, corrupção ou input preso bloqueiam a promoção. Para latência e consumo, investigar piora repetível superior a 5% ou à margem de medição, o que for maior. Relatar qualidade e FPS junto da latência para impedir ganhos artificiais por reduzir resolução ou descartar frames. Se o equipamento necessário faltar, marcar pendente e limitar a declaração de suporte.
