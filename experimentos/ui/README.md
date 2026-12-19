# Comparação integrada no Windows

Este experimento usa uma cópia do player local 0.2, sem atualizar o pacote. O host captura somente o HWND da cena de teste gerada pelo processo Python. Nada é publicado fora de 127.0.0.1. Não há captura de microfone nem de desktop.

## Preparação

Requer o SDK FFmpeg e dist/local do [guia](../../docs/13-execucao-v2.md), ferramentas C++ do Visual Studio, Python com Tk e psutil, cache Cargo dos dois projetos e o [Rune 974a6c1](https://github.com/anomalyco/rune/tree/974a6c17c2a99c0d04e817ebe3fb7d29394bd37b) em target/rune-src. O build coloca o exemplo no clone descartável. As alterações do teste NV12 anterior não são necessárias. O script prepare.ps1 instrumenta uma cópia de windows/native.cpp e recompila apenas a DLL da bancada.

Execute na raiz do projeto, com o monitor em 60 Hz, espaço de tela suficiente para 1920×1080 mais a barra, FFmpeg no PATH e o desktop desbloqueado. Durante os ensaios, deixe as janelas de teste visíveis. Use PowerShell 7.

```powershell
./experimentos/ui/build.ps1
$env:UI_DIAG='0'
python experimentos/ui/live.py ui-full 12 solo rune gpui gpui solo rune rune gpui solo gpui rune rune gpui
$env:UI_DIAG='1'
python experimentos/ui/live.py ui-gpu 10 rune gpui gpui rune
python experimentos/ui/live.py ui-control 10 solo solo
$env:UI_DIAG='0'
python experimentos/ui/report.py
```

Os diretórios em runs recebem logs por execução. O relatório sobrescreve evidencias/ui-ab. A ordem dos modos é intencional. Para explorar outros cenários, use nomes de pastas diferentes. Evite compartilhar logs brutos de sessões.

## O que a integração faz

O launcher de teste é uma janela Win32 criada pelo framework. Cada implementação desenha fundo preto e barra de 48 unidades lógicas com o contador de quadros apresentados, atualizado aproximadamente quatro vezes por segundo via stdin. As duas recebem os mesmos campos de telemetria. Os dois programas usam seus próprios mecanismos de eventos e a fonte padrão. gpui_ab.rs fica em desktop/examples e rune.rs nesta pasta.

Uma janela filha WS_CHILD pertence ao processo de vídeo e recebe uma swap chain DXGI independente. A DLL verifica o PID do pai e confirma GetParent. O coordenador confirma que encontra a janela filha visível e que a UI recebeu atualizações do vídeo. A barra fica fora do retângulo do vídeo. Nenhum frame é enviado para o renderizador da UI. A arquitetura não implementa sobreposição translúcida, redimensionamento dinâmico ou encaminhamento de entrada. O caminho é específico para Windows e não equivale a integrar uma textura como elemento do Rune.

O player mantém a conversão via VideoProcessorBlt e chama Present. As cópias do importador de mídia do Rune desaparecem por construção. A composição do Windows, o driver e o hardware podem realizar outras transferências. O uso de motores de GPU não é uma contagem de cópias. Um traço de GPU seria necessário para atribuir trabalho ao driver.

## Leituras

A série principal mede desde a publicação do AVFrame decodificado na caixa de entrada até o retorno de Present. Inclui espera por vaga na fila. A análise descarta dois segundos de aquecimento para tempos e taxa. Os descartes e contadores de rede cobrem a sessão toda. A taxa calculada usa intervalos entre apresentações. A mediana dos percentis por sessão não corresponde ao percentil de todas as amostras agrupadas.

Na série diagnóstica, o processo muda a cor de um retângulo na origem e consulta um pixel da janela filha com GetPixel apenas se WindowFromPoint confirmar o destino. Isso acrescenta leitura e sincronização. O intervalo inclui Tk, captura, codificação, transporte local, decodificação e detecção por software. Não mede a emissão de luz do monitor ou o caminho de um botão físico. A série principal não lê pixels.

Os contadores PDH de GPU são filtrados pelo PID da interface e do processo que possui a janela filha. Para cada motor, o relatório calcula a média das amostras disponíveis e usa a mediana para memória dedicada. Memória privada e CPU na tabela principal são somente da interface. Uma unidade de 100% de CPU corresponde a um núcleo. Não somar memória privada e dedicada como medida de uso total.

