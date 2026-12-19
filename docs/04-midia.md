# 04 · Implementação da mídia e dos dispositivos

[Índice](../README.md) · [Testes](06-validacao.md)

## Vídeo de ponta a ponta

```text
superfície do jogo → captura → conversão de cor → encoder de hardware
→ fragmentação, proteção e pacing → rede → recuperação e reagrupamento
→ decoder de hardware → superfície de vídeo → escala e composição → tela
```

O objetivo é evitar o percurso GPU → RAM → GPU de pixels brutos. Uma cópia entre texturas na GPU é aceitável quando a interoperabilidade ou o tempo de bloqueio melhorar. Registrar cada caminho e a razão do fallback. O payload comprimido pode passar pela CPU.

### Host

1. Enumerar monitores, GPUs e APIs. Relacionar o adaptador de captura ao do encoder. Medir o custo se a conversão cruzar dispositivos.
2. Reservar uma tela física ou adquirir uma concessão de tela virtual. Persistir modo, topologia e áudio anteriores. Confirmar o modo efetivo com o SO antes de iniciar o jogo.
3. Solicitar textura com timestamp monotônico e metadados de espaço de cor. Tratar cursor, rotação e duplicações. Em área de trabalho estática, reduzir captura e manter sessão viva.
4. Converter para NV12 em SDR e P010 quando o caminho de 10 bits estiver validado. Conservar matriz, faixa, primárias e curva de transferência. Exigir negociação explícita para HDR e 4:4:4. Se o receptor for SDR, selecionar tone mapping testado ou uma origem SDR.
5. Iniciar com H.264 sem B-frames, controle de taxa de baixa latência e lookahead mínimo. Medir VBV, picos de keyframe, qualidade e tempo de codificação. Só reduzir cópias ou alterar presets após comparação pareada.
6. Entregar unidade comprimida com sequência, dependências e prazo. Não reter a superfície de captura enquanto aguarda rede. Em falha de GPU, tentar recriar o dispositivo uma vez e recuar para outro backend validado. Limitar reinícios e informar o usuário.

### Seleção automática por dispositivo

Provar os candidatos do host e cliente com cenas de movimento, texto e gradientes. Excluir os que não sustentam o perfil, erram a cor ou perdem o dispositivo. Comparar P99 captura → pacote, P99 decode → submissão, CPU, VRAM, temperatura, qualidade no mesmo bitrate e custo entre adaptadores. Não executar ensaio pesado em toda conexão. Salvar o resultado com chave de GPU, driver, tela, versão, resolução, FPS e codec. Disponibilizar recalibração e escolha manual.

| Codec | Preferir quando | Verificação |
|---|---|---|
| H.264 | Primeiro contato e maior compatibilidade | Perfil e nível reais, resposta em LAN e custo de banda |
| HEVC | Hardware eficiente ou HDR negociado | Testar especialmente 4K, 10 bits e custo de decode. Não assumir suporte porque consta no driver |
| AV1 | Economia de banda compensa custo do encoder e decoder | Medir qualidade em movimento, consumo no cliente e regularidade em tempo real |

### Cliente

Validar integridade e tamanho antes de entregar ao decoder. Registrar a chegada do primeiro e último pacote, a conclusão da recuperação, a saída do decoder, a seleção para render, a chamada de apresentação e a conclusão observável. Manter referências comprimidas enquanto úteis. Uma perda que invalida a cadeia dispara recuperação controlada. Na renegociação, manter a última imagem adequada com indicação de reconexão e descartar recursos da geração antiga.

Em Windows começar com D3D11VA → processador de vídeo ou shader → DXGI flip discard. Testar apresentação sincronizada, espera explícita e modo de baixa latência sem VSync quando a saída permitir. O tempo de espera antes de iniciar um frame integra a avaliação. Não confundir retorno de Present com pixel visível. Em qualquer SO, verificar a taxa de atualização efetiva, o monitor e a janela ativos durante o teste.

## Som e microfone

| Fluxo | Caminho inicial | Alternativas sob medição |
|---|---|---|
| Som do jogo | Loopback → conversão para 48 kHz → libopus restricted low delay → rede → PLC e jitter buffer → saída | Estéreo 128–192 kbps em 5 ms. Testar 2,5 ms em LAN e 10–20 ms em modo econômico |
| Microfone | Permissão → captura mono → libopus VOIP 32 kbps em 10 ms → canal próprio → endpoint de entrada no host | VAD, DTX, FEC de voz quando compatível, AEC, ganho e supressão de ruído opcionais |
| Surround | Mapa de canais negociado → Opus multistream → mapa da saída | Recuar para estéreo com downmix testado se faltar suporte ou banda |

Para 48 kHz, blocos de 2,5, 5, 10 e 20 ms representam 120, 240, 480 e 960 amostras por canal. Começar testando complexidade 4 e comparar com 0 e 10 em cenas idênticas. Não congelar esse valor sem teste de escuta e temperatura em aparelhos móveis. TailOpus permanece uma referência de eficiência para estéreo de 20 ms.

Manter o relógio de amostras independente do vídeo. Calcular a deriva entre clocks por janela, corrigir gradualmente por reamostragem limitada e aumentar a reserva apenas diante de underruns repetidos. O callback lê um ring buffer pré-alocado. Em perda curta usar concealment do codec, em interrupção longa retornar silêncio e ressincronizar. Não bloquear áudio esperando vídeo perdido. Testar som e flash simultâneos no receptor.

### Requisitos de microfone

- Consentimento no SO e na sessão, botão de mute, indicador persistente e seleção de entrada. Respeitar mute físico. Ao mutar, descartar blocos pendentes e impedir que reapareçam ao reativar.
- Distinguir o endpoint de reprodução que alimenta um cabo virtual do endpoint de gravação visto pelo jogo. Associar por ID estável e direção. Se houver dois candidatos com o mesmo nome, exigir seleção e permitir teste local de nível.
- Não reenviar o microfone no loopback do jogo. Validar com caixa de som, headset, Bluetooth e troca de dispositivo. Usar AEC do sistema quando adequado e não aplicar dois canceladores ao mesmo tempo.
- Começar no Windows com endpoint instalado e escolhido pelo usuário. Planejar driver próprio ou integração redistribuível separada. Sem endpoint, manter o jogo funcionando e exibir o motivo. Não empacotar drivers externos sem verificar permissão e assinatura.
- Teste obrigatório em aplicativo de voz no host. Verificar sinal reconhecível, latência, mute, 1% de perda, reconexão e revogação. Logs não armazenam PCM nem conteúdo de voz.

## Dispositivos e recuperação do host

| Recurso | Concessão | Liberação e contingência |
|---|---|---|
| Tela virtual | ID por cliente, resolução, frequência e cor negociadas | Restaurar tela física antes de remover a última saída. Reconciliar diário na próxima inicialização |
| Privacidade | Ativação local autorizada e confirmação de retorno no cliente | Expirar se o cliente cair. Oferecer atalho de emergência no host |
| Gamepad virtual | Modelo e índice por controle físico, capacidades e mapa | Neutralizar botões, parar vibração e remover apenas o dispositivo criado pela sessão |
| Endpoint de som | Escolha por sessão quando possível | Restaurar somente se ainda for o valor que o aplicativo aplicou |
| Aplicativo | Iniciar por ID de catálogo, acompanhar janela e processo | Distinguir jogo existente do iniciado pela sessão. Não encerrar processos alheios |

A cada etapa de reserva, injetar uma falha em teste e verificar a reversão das etapas anteriores. Também simular encerramento abrupto do agente, reinício do serviço, remoção de monitor, alteração de DPI e suspensão. Recursos de administrador não devem ser necessários para a operação cotidiana quando os drivers já estiverem instalados.
