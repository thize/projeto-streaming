# Streaming cooperativo D3D11 e NVENC

Esta é uma prova de conceito Windows x64. Ela inclui uma cena D3D11 com um loop de renderização a 60 Hz. O motor envia a textura final por meio da API de codificação da NVIDIA antes de apresentar a imagem local. Nenhuma injeção em jogos. Funciona em aplicações que adotam explicitamente o ponto de integração.

## Executar a cena

Instale o driver NVIDIA com suporte ao NVENC H.264 e à API 12.0. Na pasta native coloque também as DLLs de FFmpeg 9.1 full shared x64 conforme GUIA.md. Elas continuam necessárias ao player e ao processo de transporte. Este pacote não redistribui esses binários. Use PowerShell 7 na pasta extraída.

~~~powershell
./scene-test.ps1
~~~

O script inicia uma cena, um servidor restrito a loopback e um player. As janelas são visíveis por cerca de dez segundos. As chaves e o convite são temporários. O teste usa stream.exe play com janela nativa independente. O resultado inclui contadores de transporte. As medições publicadas de GPUI usam a bancada integrada à parte. O executável launcher.exe continua sendo o launcher GPUI.

Para a rota WGC existente, veja RAW1.md. O novo caminho só deve ser usado com um produtor que tenha o adaptador e compartilhe a chave de sessão por um canal privado. Não use este protótipo em ambientes de produção.

## Adaptação de um motor próprio

- Integre windows/engine_nvenc.h, windows/engine_pipe.h e windows/sdk/nvEncodeAPI.h. A licença da NVIDIA está no cabeçalho. Esses arquivos estão nos fontes do projeto. Use windows/scene.cpp como exemplo.
- O inicializador gera um identificador aleatório de 128 bits em hexadecimal minúsculo, diferente por sessão. Passe STREAM_ENGINE_KEY ao produtor e ao host somente. Ele nomeia um pipe local. O host verifica o PID proprietário do HWND. Isso não substitui uma fronteira de segurança entre programas locais que compartilhem credenciais.
- Use D3D11 em SDR e uma textura BGRA8 UNORM persistente de um nível, uma camada, sem MSAA. O motor precisa manter dispositivo e textura vivos até depois do destrutor de EngineEncoder. A amostra usa um render target com bind de shader resource. O backbuffer direto foi recusado pelo driver testado.
- Na inicialização, chame encoder.open(device, target, 60, 6000). No host selecione STREAM_RELIABLE=1, STREAM_RAW=1, STREAM_ENCODER=h264_nvenc, STREAM_HWND da janela desse processo, sem áudio multiplexado. Os parâmetros do encoder são definidos no motor. Use stream.exe host window com o endereço privado apropriado. O cliente deve usar STREAM_NATIVE=1. Para confirmar a criação do dispositivo antes da transmissão use STREAM_WAIT_VIDEO=1 com a DLL atualizada.
- A cada quadro, tente encoder.connect() se ainda não conectado. Depois do último passe de renderização e antes de Present, execute Flush no contexto imediato e encoder.submit() se conectado. O exemplo copia o render target para o backbuffer de exibição local nos três perfis. Não há leitura dos pixels pela CPU. O transporte recebe apenas dados H.264 comprimidos, com o enquadramento RAW1.
- A submissão é síncrona. LockBitstream e a escrita no pipe podem bloquear a thread de renderização em sobrecarga. Não usar em um jogo sensível a travamentos sem implementar fila limitada e cancelamento no próprio motor. Em troca de resolução ou perda do dispositivo, encerre e recrie a sessão. A amostra não faz recuperação automática. O esforço de renderização é leve e não representa uma GPU saturada por um jogo comercial.

## Temporização

SCENE_LEAD na cena define a antecedência inicial em milissegundos em relação à informação de composição do DWM. O exemplo usa o QPC e um temporizador de alta resolução sem espera ocupada. Essa fase inicial não trava o relógio do cliente ao da tela do servidor. Monitores distintos e VRR exigem medição independente.


## Teste opcional do encoder assíncrono

Execute ./scene-test.ps1 -AsyncEncoder no PowerShell 7 com os mesmos pré-requisitos. A cena recebe STREAM_ASYNC_NVENC=1 e usa uma textura privada e um evento NVENC. Se a vaga estiver ocupada o quadro é recusado e o contador encoder_busy aumenta no stderr da cena. A opção fica desligada por padrão. Nos testes locais ela liberou a thread de renderização mais cedo, mas aumentou CPU e não reduziu a latência mediana até o marcador visível. A opção requer suporte do driver ao modo assíncrono.
