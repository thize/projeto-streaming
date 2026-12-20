# C03 · Conferência offline de troca de resolução

O verificador lê artefatos locais já produzidos. Ele não altera o modo da tela, acessa dispositivos ou grava vídeo.

Use os diretórios de uma mesma sessão de campo do Windows, conforme [21-lan](../docs/21-lan.md), com `-Source desktop -Transport raw` nas duas pontas e saída identificada no host. Os dois executáveis devem ter o mesmo SHA-256. A sequência deve incluir a resolução inicial, uma resolução diferente e a volta à inicial, com tamanho de vídeo constante. Uma alteração exclusiva de frequência não é detectável por esses registros.

```sh
python3 ferramentas/m2-dxgi.py HOST CLIENT
python3 ferramentas/m2-dxgi.py HOST CLIENT --visual FAIXAS
python3 -O ferramentas/m2-dxgi-test.py -v
```

A primeira execução retorna 1 para resultado parcial e imprime os hashes em `records_sha256` e as etapas em `modes`. O código 2 indica evidência rejeitada. Com as faixas, 0 indica consistência das verificações, inclusive para dados sintéticos. Confira sempre `origin`. A procedência, a identidade física e a associação dos arquivos à sessão dependem do operador. O maior intervalo informado mede a emissão no host. Não comprova latência até o monitor.

## Evidência visual opcional

O pacote de campo padrão não exporta pixels. Para a segunda execução, use apenas faixas de um padrão de teste previamente obtidas do vídeo decodificado, sem interface, ponteiro local, dados pessoais ou convites. O padrão deve ocupar a largura toda, com sete barras verticais iguais, na ordem branco, amarelo, ciano, verde, magenta, vermelho e azul, em RGB de amplitude completa. Para cada etapa listada em `modes`, são necessárias sete faixas distintas, uma para cada posição do cursor remoto, da esquerda para a direita.

Cada arquivo `g<generation>-b<barra>.rgb` contém 64 linhas de largura igual à saída codificada, em RGB24 sem cabeçalho ou padding. A numeração das barras começa em zero. Em cada barra, os nove pixels centrais das linhas 2 a 4 admitem erro máximo de 12 por canal. As coordenadas começam em zero na esquerda superior da faixa.

Crie `FAIXAS/observations.json` com os seguintes campos.

- `records_sha256` contém o objeto completo da primeira execução.
- `origin` aceita `physical` para observações físicas ou `synthetic` para testes.
- `same_output` exige confirmação booleana de que a saída permaneceu a mesma, mesmo que seu índice tenha mudado.
- `phases` contém um objeto por etapa, na ordem de `modes`. Copie `generation` e `input` e acrescente `mask` e `samples`.
- `mask` é uma lista de linhas de 3 a 48 caracteres, retangular e com 3 a 48 linhas, baseada numa referência do cursor esperado naquela escala. Use B para canais até 80, W para canais a partir de 175 e ponto para ignorar bordas. Exigem-se ao menos quatro pixels de cada classe.
- `samples` contém sete objetos como `{"x":20,"y":10,"sha256":"..."}` com o hash hexadecimal do arquivo e a posição superior esquerda da máscara, inteiramente dentro da barra a partir da linha 6.

O teste contém um exemplo sintético completo e temporário. A verificação busca duplicação do cursor nas outras seis posições declaradas. Outros defeitos visuais e a fluidez entre amostras exigem revisão de campo.

## DLL de laboratório para produzir as faixas no Windows

Em um Developer Command Prompt x64 com o SDK FFmpeg de `windows/build.cmd`, execute na raiz do projeto. Use uma cópia separada do pacote para o cliente. Substitua apenas nessa cópia a DLL pela gerada em `target\m2-lab`. A compilação padrão exclui o exportador.

```bat
if not defined STREAM_SDK set "STREAM_SDK=%CD%\target\ffmpeg-sdk\ffmpeg-9.1-full_build-shared"
if not exist target\m2-lab mkdir target\m2-lab
cl /nologo /O2 /EHsc /std:c++17 /MT /utf-8 /LD /DSTREAM_DXGI_LAB /I"%STREAM_SDK%\include" windows\native.cpp /Fotarget\m2-lab\native.obj /link /IMPLIB:target\m2-lab\native.lib /OUT:target\m2-lab\stream_video.dll /LIBPATH:"%STREAM_SDK%\lib" avcodec.lib avformat.lib avutil.lib user32.lib d3d11.lib dxgi.lib
```

No PowerShell 7, com o diretório da cópia aberto, use o endereço e a duração do ensaio RAW1. Substitua o endereço de exemplo. A opção não modifica as permissões do host.

```powershell
$env:M2_DXGI_BARS='1'
try {
    ./campo.ps1 -Side client -Source desktop -Transport raw -Endpoint 192.0.2.1:56821 -Seconds 180
} finally {
    Remove-Item Env:M2_DXGI_BARS
}
```

Mantenha somente as sete barras de teste na origem. A verificação de padrão é uma precaução e não anonimiza conteúdo. Com a janela do player em primeiro plano, pressione F8 uma vez por posição, da esquerda para a direita, após estabilizar o cursor remoto em cada barra. Repita nas três resoluções da sequência A → B → A. Use o cursor da origem, sem sobrepor o cursor do cliente. A faixa começa em `floor(altura_da_saida/8)` e inclui as 64 linhas seguintes. Posicione o cursor inteiro nessa faixa, abaixo das seis primeiras linhas. A leitura síncrona afeta as medições de desempenho. Não use o ensaio para aferir latência.

O player só lê essa região da textura do vídeo antes da apresentação. Rejeita desvios grandes do padrão de barras e salva no máximo 70 faixas em uma pasta nova `CLIENT/dxgi`. O registro `m2_strip=rejected` indica descarte. Em caso de sucesso, o número em `m2_strip` é o quadro RAW1 correspondente ao arquivo `frame-<n>.rgb`. Esses nomes substituem os nomes por geração da coleta manual.

```sh
python3 ferramentas/m2-dxgi.py HOST CLIENT --prepare
python3 ferramentas/m2-dxgi.py HOST CLIENT --visual CLIENT/dxgi
```

Entre os comandos, complete `CLIENT/dxgi/observations.json` com origem, confirmação de saída, máscara e coordenadas conforme acima. A preparação exige sete quadros por etapa, registra hashes e números de quadro, preserva qualquer manifesto existente e retorna 1 enquanto faltar a inspeção visual. O verificador cruza esses números com o log do player e os intervalos de geração do host. Mantenha os arquivos locais e remova a cópia de laboratório após a análise.

## Padrão offline no host

Abra `m2-dxgi-bars.html` localmente no Edge ou Chrome do Windows, mova a janela para a saída autorizada, restaure o zoom com Ctrl+0 e pressione F11. Aguarde o aviso de tela cheia desaparecer. A página usa somente HTML e CSS. As sete barras acompanham a área disponível e um marcador preto no rodapé mantém o vídeo em movimento, longe da faixa avaliada. A página não altera a resolução nem lê a tela.

Use o ponteiro padrão do Windows em contraste preto e branco. Para uma saída de vídeo de 1080 linhas, a faixa começa em y=135. Posicione a ponta do cursor perto de y=150 no centro horizontal de cada barra. Se a entrada mudar de resolução, mantenha a posição proporcional à altura da tela. Aguarde o padrão preencher a saída inteira após cada troca antes de pressionar F8 no cliente. Ao terminar, F11 sai da tela cheia.

O teste `python3 -O m2-dxgi-test.py -v` confere a paleta local e simula a divisão em sete colunas a quatro larguras. Não abre o navegador nem certifica o resultado do compositor de vídeo.
