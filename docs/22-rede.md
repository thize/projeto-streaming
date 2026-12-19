# 22 · Rede e retomada

A recepção de datagramas de controle e áudio e o temporizador que libera teclas são atendidos mesmo enquanto o envio de vídeo aguarda o orçamento. Os pedidos de reparo entram numa fila limitada. STREAM_MAX_KBPS regula o envio do host por crédito de bytes. Reserva vídeo, paridade e reenvios antes de enviar. A cada 4 ms de atividade reconcilia a reserva com os bytes UDP enviados por QUIC, acrescentando 28 bytes por datagrama IPv4 ou 48 em IPv6. A diferença inclui áudio, controle e retransmissões do transporte. Créditos insuficientes adiam vídeo. Áudio e controle permanecem prioritários, então rajadas curtas e demanda prioritária acima do orçamento podem exceder a meta. Não cobre encapsulamento VPN, Ethernet ou tráfego de outros processos. Na saída, wire_kbps inclui os bytes iniciais de autenticação. O limite zero desliga a regulação. A taxa de entrega é a variação dos bytes recebidos dividida pelo intervalo dos relatórios. O estimador aplica média móvel e descarta sequências antigas.

STREAM_ADAPT=1 habilita ajuste de bitrate para o processo de captura RAW1, exceto a integração direta no motor. Duas observações ruins reduzem a taxa em 20%, seis estáveis restauram 10% do máximo. A redução tem piso de um quarto da taxa inicial ou 500 kbps. O motivo é registrado na sessão. O processo solicita reconfiguração dinâmica de NVENC e verifica o quadro-chave resultante. Isso pode interromper brevemente a imagem. O comando local keyframe no agente solicita recuperação com intervalo mínimo de 500 ms.

Em pareamentos persistentes, use STREAM_RESUME=1 no host e no cliente para tentar até três novas conexões após interrupção. Cada tentativa usa outro transporte QUIC, exige autenticação e recria filas, estimador e estado de entrada. A biblioteca permanece no agente. Revogação explícita não habilita outra sessão. O modo de convite único continua descartável.

## Resultados

O [laboratório determinístico](../evidencias/m3/matrix.json) usa seed 42 e 1.139.000 bytes por cenário. Os valores são grupos completos recebidos no prazo, não uma medida perceptual de qualidade. Dez blocos formam um grupo. Mais redundância reduz a quantidade de grupos originais enviada.

| RTT, jitter e perda simulados | Sem reparo | RTX | FEC | Híbrido |
|---|---:|---:|---:|---:|
| 2 ms, 0 ms, 0% | 100 | 100 | 83 | 83 |
| 10 ms, 3 ms, 1% | 90 | 98 | 83 | 83 |
| 30 ms, 8 ms, 3% | 4 | 4 | 74 | 71 |
| 80 ms, 15 ms, 5% | 1 | 1 | 50 | 51 |
| 120 ms, 20 ms, 10% | 1 | 1 | 2 | 2 |

Com RTT curto, o reenvio preservou a maior quantidade de grupos. Com RTT de 30 ms a paridade foi superior. No cenário mais adverso nenhuma política sustentou a sessão dentro do prazo.

O [roteador de loopback](../ferramentas/m3-router.py) encaminha apenas tráfego local. Aceita RTT, jitter, limite em kbps e perda em porcentagem como argumentos. Os tempos efetivos incluem o agendador do Windows. O RTT configurado não equivale ao observado. A [retomada](../evidencias/m3/resume.json) foi verificada com dois processos, bloqueio bidirecional de dez segundos e nova autenticação. A primeira resposta grande não equivale à primeira imagem apresentada.

A [captura](../evidencias/m3/capture.json) foi decodificada após o comando de mudança de bitrate. Falta validar a qualidade da adaptação em rede real. Para o ensaio físico, ferramentas/m3-field.py lê dois CSVs, primeiro LAN e depois Wi-Fi, com elapsed_s, button_to_pixel_ms e av_delta_ms. Retorna percentis e intervalos empíricos por bootstrap em blocos. Exige ao menos oito horas por cenário.

## Orçamento agregado

O encoder reserva 12% para cabeçalhos e controle, espaço para o áudio e uma margem correspondente à paridade configurada. No Windows a sessão com orçamento solicita temporização de 1 ms enquanto o controle de banda estiver habilitado e libera o pedido ao sair. Verificar consumo de energia no notebook. Com teto de 4500 kbps e alvo original de 6000 kbps, a versão anterior entregou 2414 kbps no modo confiável e 1977 no RTP. Após ajustar o encoder e o temporizador, as médias foram 3833 e 3955 kbps em 5,115 e 5,124 segundos de execução, respectivamente. Não houve perdas nos dois cenários. O bitrate de vídeo resultante foi reduzido para caber no orçamento. O teste não mede equivalência visual. Resultados em evidencias/desktop/wire-before.json e wire.json.

## Análise física de oito horas

Use campo.ps1 nas duas pontas com uma fonte de janela ou desktop. O parâmetro -Seconds aceita até 86400 nessas fontes. Para a campanha de oito horas, use por exemplo 29400 e inicie a medição após 30 segundos de aquecimento. O relógio monotônico de run.json inclui a espera pela conexão. A duração da amostra é medida entre o primeiro e o último acionamento do sensor em cada cenário.

Execute python m3-field.py lan.csv wifi.csv local.csv no pacote extraído. O arquivo local é opcional para descrever as distribuições. Registre elapsed_s, button_to_pixel_ms e av_delta_ms com ponto decimal e tempo estritamente crescente. Use um relógio comum para medir comando e luz. Não subtraia os horários dos dois computadores. Confira max_gap_s e compare com os registros de transporte, travamentos e recursos. O intervalo de oito horas entre os extremos não prova continuidade.

Para reproduzir o mesmo roteiro em três execuções, atribua a cada estímulo um sample_id único e estável. As três tabelas devem conter o mesmo conjunto de identificadores. Só habilite --paired quando a fonte permitir esse pareamento. O exemplo usa uma câmera de 240 quadros/s.

~~~powershell
python m3-field.py lan.csv wifi.csv local.csv --paired --profile 1080p60 --resolution-ms 4.17
~~~

Os perfis disponíveis são 1080p60, 1080p120, 4k60 e 4k120. A comparação usa a diferença das medianas em added_p50_ms e os percentis das diferenças por evento em paired_delta_ms. O limite de cauda usa o P99 pareado. A meta física absoluta de P95 abaixo de 20 ms aparece em under_20ms_p95. O P95 absoluto do desvio de áudio e vídeo aparece em av_p95.

São necessários pelo menos 200 acionamentos para publicar a mediana e 1000 para o P99. Cada percentil inclui um intervalo empírico de 95% e a maior distância até seus extremos em ms. O cálculo usa 500 reamostragens de blocos consecutivos com largura igual à raiz quadrada inteira do total de eventos. A resolução do instrumento fica separada da incerteza estatística. Informe apenas casas decimais compatíveis com o instrumento na publicação.

O código de saída 2 indica dados ou argumentos inválidos. O código 1 acompanha um relatório parcial quando faltam horas ou amostras para o P99 em LAN ou Wi-Fi. O código 0 indica suficiência de duração e quantidade de eventos. O resultado exige conferir as metas, a calibração e o histórico de estabilidade antes do aceite.

Na versão intermediária do RAW1 a troca de bitrate passou a manter o dispositivo D3D, o conversor e a sessão de captura. Seis execuções alternadas com WGC, NV12, H.264 a 1080p60 e duração de seis segundos mediram a troca de 6000 para 4500 kbps após o quadro 205. A mediana do intervalo entre os pacotes na mudança caiu de 282,991 para 25,331 ms. No reinício solicitado após o quadro 110 caiu de 453,920 para 300,021 ms. A primeira tentativa é imediata, com espera de 150 ms se houver nova falha em menos de um segundo. O P95 mediano de captura disponível até pacote subiu de 1,7585 para 2,8544 ms. São intervalos no host, sem medição da tela do cliente ou do consumo. Os registros com hashes ficam em evidencias/m2/transition, na ordem anterior, atual, atual, anterior, anterior, atual.

## Ajuste dinâmico do NVENC

A versão atual reaproveita também o encoder. O [código de reconfiguração do FFmpeg](https://ffmpeg.org/doxygen/trunk/nvenc_8c_source.html) solicita um IDR ao mudar a taxa em dispositivos compatíveis. O host evita confundir essa resposta com um IDR programado ou solicitado. Nesses dois casos reabre apenas o encoder. Se a tentativa falhar ou não produzir quadro-chave, repete a imagem no encoder reaberto e desativa o ajuste dinâmico nessa execução. STREAM_DYNAMIC_NVENC=0 força a reabertura. O quadro-chave é um indício. Para verificar a taxa efetiva, o teste soma os bytes dos últimos 60 quadros de cada geração a 60 fps.

Em três sessões de 12 segundos a 1080p60, o intervalo na troca de 6000 para 4500 kbps foi 25,006 ms reabrindo o encoder e 17,245 ms com o ajuste dinâmico. O cenário de controle manteve 6000 kbps. A partir do quadro 401 os P95 de captura disponível até pacote foram 6,331 ms com taxa fixa, 6,002 ms reabrindo e 5,966 ms com ajuste dinâmico. O ensaio curto anterior misturou estados de energia diferentes. No caminho dinâmico, a mediana foi 1,500 ms em P0 e 5,347 ms em P8. As potências medianas da placa inteira foram 28,02 e 6,37 W. As amostras de nvidia-smi foram associadas pelo horário mais próximo. Não houve fixação de clock. O tempo de conversão registrado na CPU mede o envio do trabalho, e a espera seguinte pode incluir trabalho pendente da GPU.

Com movimento sintético e sete gerações por codec, H.264 e AV1 passaram nas sete janelas de medição da taxa. HEVC passou em seis, com 2791 kbps na janela de 3000 kbps em que um IDR explícito coincidiu com a troca. Em barras quase estáticas, HEVC e AV1 ficaram muito abaixo dos alvos. O teste estrito de proximidade de 5% falhou nesses casos. Uma taxa baixa por si só não mede a fidelidade visual. A verificação de cor cobre sete pontos fixos. Para reproduzir, execute windows/test-motion.cmd, defina TEST_PROFILE=cycle, TEST_MOTION=1 e TEST_CODEC=h264, hevc ou av1, e rode python ferramentas/m2-capture.py. O teste de clocks usa python ferramentas/m2-profile.py sem essas variáveis. Evidências em evidencias/m2/profile.
