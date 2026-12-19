# Medição de latência com GPUI e controles

Use o ambiente da [bancada de interfaces](README.md) no Windows com uma sessão interativa desbloqueada. A execução abre janelas visíveis de teste e lê apenas um pixel da cena de ensaio após conferir qual janela está no ponto. Não use o computador durante a série. O teste não compartilha o desktop, não injeta entrada e não grava credenciais no relatório.

## Alterações do pipeline

O controle e a variante usam o mesmo executável. O perfil base mantém o agrupamento anterior de blocos de 6 × 188 bytes, o MPEG-TS sem indicação explícita do tamanho do PES de vídeo e o parser normal da libav. A variante fast usa o perfil RAU1 descrito em [USO.md](USO.md).

1. O FFmpeg produz H.264 NVENC sem B-frames ou lookahead como antes. A opção de multiplexação omit_video_pes_length=0 fornece ao demuxer o limite de cada PES quando o tamanho cabe no campo do protocolo.
2. A transmissão confiável encaminha cada leitura disponível do pipe sem aguardar completar 1.128 bytes. A capacidade de leitura é 16 KiB se não há limite de banda. Com limite, preserva-se o tamanho anterior para respeitar o pacer. A confirmação usa o total de bytes arredondado em blocos lógicos, pois as fronteiras de leitura de um stream QUIC não são preservadas.
3. O identificador RAU1 indica vídeo H.264 com unidades de acesso completas por PES. O cliente Windows nativo desse perfil usa AVFMT_FLAG_NOPARSE e AVFMT_FLAG_NOFILLIN. O início reduz probesize de 65536 para 4096 e analyzeduration de 100000 para 1. O FFmpeg pode avisar que houve poucos quadros para estimar a taxa. O player não agenda apresentação por essa estimativa.
4. A saída continua em D3D11VA com conversão pelo processador de vídeo e DXGI. Não há cópia de pixels para a UI. GPUI segue como launcher. Mantiveram-se preset, resolução, taxa nominal de quadros e bitrate. Não foram ativados polling contínuo, espera ocupada, overclock ou prioridade elevada.

O uso de NOPARSE pressupõe o contrato RAU1. Não aplique a arquivos MPEG-TS arbitrários ou a datagramas sujeitos a perda. Se um PES ultrapassar o campo de comprimento, a delimitação pode voltar a depender de dados posteriores. A bancada não representa todos os jogos, bitrates ou versões de driver.

## Reprodução da comparação

O programa compare.py retoma sessões que já têm result.json. Para uma nova campanha, preserve a anterior usando uma nova pasta de trabalho sem runs/latency. Use os fontes e o SDK documentados em README.md.

~~~powershell
$env:_CL_='/Z7'
$env:CARGO_INCREMENTAL='0'
cargo build --locked --offline --profile distribution --features ui --bin stream
./experimentos/ui/build.ps1
Copy-Item target/distribution/stream.exe target/ui-ab/target/fast.exe
$env:UI_DIAG='1'
foreach($v in 'base','push','push+pes','push+pes+direct','pes'){
    $env:UI_VARIANT=$v
    python -B experimentos/ui/live.py "lat-$v" 8 solo
}
python -B experimentos/ui/compare.py
python -B experimentos/ui/latency_report.py
./experimentos/ui/stages.ps1
~~~

O ensaio de isolamento usa STREAM_PUSH e STREAM_PES para separar envio imediato e tamanho do PES. A variante direct injeta apenas na DLL da bancada a supressão do parser, sem mudar a sondagem. A campanha principal usa STREAM_LOW_DELAY e o sinal RAU1 efetivamente implementado. Os cenários solo, gpui e rune cobrem o player independente e os dois modos de vídeo integrado. A sequência principal reproduz as 13 sessões anteriores duas vezes. Cada par alterna a ordem. Os diagnósticos repetem as seis sessões anteriores com os dois perfis.

O ensaio stages.ps1 requer runs/native/h264-60.ts, gerado por ferramentas/native-test.py. Ele remultiplexa sem recodificar, envia pelo pipe a 60 Hz e cruza PTS com o relógio QPC do processo nativo. Cada rodada contém 180 quadros. Descarta os 60 primeiros e os três últimos no cálculo de tempo para evitar sondagem e drenagem. O tempo de chamada do decoder inclui trabalho de submissão e não mede a conclusão assíncrona da GPU. O teste ignora rede e captura para isolar o receptor.

## Interpretação

- A latência de cor vai da mudança de um retângulo no Tk à detecção da cor na saída, por software. Ela inclui o ciclo de atualização da origem e a frequência de sondagem. Não mede latência física de mouse, monitor ou controle.
- O P95 de cor usa o índice inferior de 0,95 × (n − 1). A série principal exclui a leitura de pixels e os contadores PDH para evitar incluir esse trabalho na comparação de CPU e FPS.
- CPU é a soma da árvore de processos do host, cliente e interface, incluindo FFmpeg e o player nativo. Uma CPU lógica cheia equivale a 100%. O coletor e o produtor de cena em Python ficam de fora. O levantamento de processos consome tempo no produtor da cena e pode reduzir a taxa observada em relação ao ensaio sem coleta. Compare apenas pares desta campanha.
- A memória privada é a mediana das medianas por sessão da soma das mesmas árvores. GPU é medida por processo e motor com PDH. Não se somam motores diferentes. Diferenças pequenas não demonstram equivalência estatística.
- O log de vídeo e os diagnósticos QUIC compartilham stderr. O consolidado recupera registros mesmo quando o prefixo de rede aparece na mesma linha. Valida números consecutivos e confronta os totais com os contadores nativos.
- Os descartes são os da caixa de entrada do player após decodificação. Os iniciais cobrem o primeiro segundo. Não indicam quantos quadros o sistema operacional pode ter repetido ou omitido. O controle usa loopback confiável e não mede perdas reais em Wi-Fi.

## Verificação do pacote

~~~powershell
./experimentos/ui/package.ps1
Copy-Item target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared/bin/*.dll target/latency-extract/native
$env:CHECK_RAU1='1'
python -B ferramentas/window-test.py
~~~

A DLL do pacote é recompilada sem os registros por quadro. A verificação utiliza o executável extraído, confirma o perfil ativo e verifica a transmissão local de uma janela dedicada.

