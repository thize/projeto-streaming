# J01 · TVs Samsung e LG pelo navegador

## Como usar

1. No computador, rode `stream web 127.0.0.1:8080` atrás de um proxy HTTPS, com `STREAM_ORIGIN` igual ao endereço público (ver [25-web.md](25-web.md)). Abra o link do proprietário e escolha a fonte.
2. Na TV, abra o aplicativo Stream (ver [tv/README.md](../tv/README.md)), digite o endereço e escolha **Abrir**. Sem instalar nada, o navegador da TV também pode abrir `<endereço>/tv`.
3. A TV mostra um código de 8 caracteres. No painel, em **Conectar uma TV**, digite o código. Maiúsculas, espaço e hífen são indiferentes.
4. Na TV, **OK** abre a barra (Som, Controle, Diagnóstico, Sair) e liga o som. **Voltar** fecha o que está aberto e, no vídeo, pergunta antes de sair.

Com o controle concedido, **Controle: ligar ponteiro** faz as setas e o OK moverem o ponteiro; **Voltar** desliga. Controles de jogo usam as mesmas máscaras, eixos, neutralização e vibração do cliente de navegador. Vermelho sai, verde liga ou desliga o som, amarelo abre o diagnóstico; azul não tem função.

## Pareamento

A TV não recebe link nem digita segredo.

- `POST /tv/start`: cria um pedido com código (alfabeto sem `0 O 1 I L`) e um segredo de 256 bits que só a TV conhece. Vale 120 s; no máximo 8 pendentes (429).
- Operação `tv` em `/api`, só do proprietário: cria um convite pelas regras de sempre (4 no máximo, 120 s, uso único) e o prende ao pedido. Código errado ou vencido 404, já usado 409, sala cheia 429.
- `POST /tv/poll` com o segredo: entrega o convite uma única vez.

As três rotas exigem a origem da sala. Dali em diante a TV é um convidado comum: `join`, `poll`, `answer` e os canais `control` e `transfer` (texto e arquivos são ignorados). O servidor continua só sinalizando; quem captura é a aba do proprietário.

Limite conhecido: `/tv/start` não pede credencial. Quem alcança o servidor pode ocupar os 8 pedidos por até 120 s. O código sozinho não dá acesso: quem aprova é o proprietário, e ele deve digitar apenas o código que vê na própria TV.

## Compatibilidade

`web/tv.ts` compila em ES2017 (`tsconfig.tv.json`), não usa APIs posteriores ao Chromium 68 e é independente de `app.ts`. Três ajustes vieram dos testes em motores antigos:

- o M69 envia `Origin: null` em POST numa página com `Referrer-Policy: no-referrer`; a TV define a política por requisição;
- o M69 não entrega `remoteDescription` vazio como nulo antes da oferta;
- o M69 recusa `a=extmap-allow-mixed`; a TV repete sem essa linha.

O cliente de navegador (`app.ts`) não recebeu esses ajustes e não foi testado como convidado em motores antigos.

No painel, **Codec** permite pedir HEVC: H.265 vai primeiro, depois H.264. Vale para conexões novas. A opção fica desativada se o navegador do proprietário não envia H.265.

## O que foi verificado

Windows 11, servidor em loopback, cena de teste, perfil release. `node web/tv-test.mjs <motor>`; relatórios em `runs/web/tv-*.json` (não versionados).

| TV simulada | Resultado | Vídeo observado |
|---|---|---|
| Chrome 159, 1920×1080 | fluxo completo | H.264, 30 fps, 0 descartados; com HEVC pedido, H.265 negociado |
| Edge 159, 1920×1080 | fluxo completo (não envia H.265) | H.264, 30 fps, 0 descartados |
| Chromium 69, 79 e 94 (snapshots, headless) | casco, código, pareamento, vídeo, som, ponteiro e saída | VP8, 320×180, 18–30 fps na amostra, 0 descartados |

O fluxo completo cobre origem recusada, código errado, uso do teclado e dos códigos 10009, 461 e 403–405, controle de jogo simulado com vibração, pausa ao ocultar, renovação do código vencido (relógio do navegador adiantado), saída, o casco por `file://`, zero requisições externas e zero erros de console. A validade no servidor, o uso único e os limites estão nos testes de `desktop/src/web.rs`.

Os snapshots antigos não têm codecs proprietários, por isso VP8; o loopback usou a cena pequena e não mede desempenho. Nos motores antigos a ocultação de IP por mDNS foi desligada no computador. Firefox não foi executado.

Para os testes em motores antigos: `node web/tv-test.mjs old <caminho>/chrome.exe`.

## O que só um aparelho físico comprova

- instalação do `.wgt` assinado e do `.ipk`, e a navegação do casco para o endereço remoto;
- decodificação H.264/HEVC por hardware, 60 fps por 30 minutos, calor e memória;
- teclas reais do controle remoto. As cores e as de mídia na Samsung dependem de `tizen.tvinputdevice`, que pode não existir na página remota;
- teclado do sistema no campo de endereço;
- controles USB/Bluetooth, mapeamento e vibração; alguns navegadores de TV também convertem botões em teclas;
- descoberta de candidatos ICE na rede local (mDNS) e certificado HTTPS aceito pela TV.

A tabela de resultados e a regra de decisão estão em [tv/README.md](../tv/README.md).
