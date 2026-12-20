# Retomada no Windows

Posição em 20 de dezembro de 2026, após a rodada 121 no Mac. A meta foi pausada pelo usuário. O repositório de trabalho é `thize/projeto-streaming`, branch `main`. Use o código deste checkout como referência. Os ZIPs em `dist/perifericos` e os pacotes 0.2.0 anteriores foram gerados em outras etapas e não comprovam a versão atual.

## O que está pronto e o que falta

- O [roadmap](roadmap.html) é gerado a partir de [planejamento.json](planejamento.json). Sem as quatro tarefas de TV, 15 de 70 tarefas têm aceite formal. Os seis itens Android/iOS têm testes locais documentados e nenhum tem homologação completa. iPadOS continua no escopo. Preserve as condições dos itens opcionais.
- A prioridade liberada é **C03**, captura DXGI no Windows. Verifique troca de resolução na mesma saída, cursor e cores. Em seguida avance C04 a C11 e reavalie as dependências no painel. O [guia de campo](docs/21-lan.md) e o [verificador de C03](ferramentas/m2-dxgi.md) descrevem a coleta e a diferença entre evidência parcial e física.
- As conversas de UX, visual e recursos estão refletidas em [fluxos](design/ux/README.md), [comparador](design/visual/index.html), [periféricos](windows/setup/CONTINUAR.md) e [mobile](docs/27-mobile.md). A direção é uma ferramenta compacta com computadores na primeira tela, IP manual, registro duradouro, senha de visualização, confirmação de acessos e controles de sessão. Não adicionar registro automático de visitantes.
- Na rodada 121, Mac, iOS e Android passaram a evitar o reaproveitamento involuntário dos acessos opcionais. O iPhone simulado passou em revisão, cancelamento, segundo plano, biblioteca autorizada e recusada. O emulador Android passou no fluxo manual de senha, convite, permissões e descarte ao sair. Foram 121 testes Android de depuração e 116 de produção. Há 18 avisos de lint por variante. Os testes de autorização do Mac foram simulados.
- Na rodada 120, os 95 testes Rust em compilação limpa offline passaram. Chrome, Firefox e WebKit passaram em 18 etapas cada. A AppImage Linux ARM64 foi executada em VM. A CLI Windows x64 foi compilada no Mac, sem execução em Windows. O aplicativo Windows completo ainda precisa ser compilado e testado no destino.
- Android entregou 300/300 quadros em quatro sessões após estabilização do emulador. Houve falhas de áudio e descartes em outras execuções sob carga. O emulador não ofereceu baixa latência. Faltam aparelhos reais para medir bateria, aquecimento, áudio, controles, câmera, orientação e rede. Os pacotes móveis de produção não têm assinatura de distribuição.
- No Mac, a instalação local foi verificada. Acessibilidade e Gravação da Tela estavam desativadas. O teste sintético de 24 horas de um binário anterior foi encerrado a pedido do usuário com 19.817 s, 11.694.443 entregas, zero perdas e zero atrasos registrados. Não conta como aceite de 24 horas. Os ensaios longos de 24 e 72 horas continuam pendentes.
- Consulte [resultados locais](docs/28-validacao-local.md), [rodada 120](evidencias/local-mobile/validacao-120.json) e [rodada 121](evidencias/local-mobile/validacao-121.json). Os caminhos em `runs/`, `target/` e `dist/local/` são locais e devem ser regenerados na máquina de destino.

## Primeira execução

Na raiz, abra PowerShell 7 com as ferramentas x64 do Visual Studio. Confira o estado do Git antes de atualizar. Use Rust do arquivo rust-toolchain.toml, Node 22, Python 3 e FFmpeg. Para compilar o player nativo, também são necessários o SDK compartilhado com headers e bibliotecas de importação e as DLLs correspondentes. Confira STREAM_SDK em [windows/build.cmd](windows/build.cmd). O executável ffmpeg no PATH sozinho não basta para o C++.

~~~powershell
git status -sb
git log -1 --oneline
rustc -V
node --version
python --version
ffmpeg -version
npm ci --prefix web --ignore-scripts
npm run build --prefix web
git diff --exit-code -- web/built
cargo fmt --check
cargo clippy --locked --all-features --all-targets -- -D warnings
cargo test --locked --all-features
cargo build --locked --release --features ui
.\windows\build.cmd
.\ferramentas\validar.ps1
.\ferramentas\processos.ps1
.\target\release\stream.exe diagnose runs/diagnostic.json
python ferramentas/m2-dxgi-test.py -v
~~~

Confira cada código de saída e resolva falhas antes de depender dos artefatos. O teste Python valida o verificador. O aceite de C03 exige a execução física descrita no guia. Confira a [CI](.github/workflows/desktop.yml), o [guia Windows](docs/23-windows.md) e o [guia de instalação de periféricos](windows/setup/CONTINUAR.md). O assistente de drivers é separado da compilação. Não publique credenciais, convites, imagens pessoais ou registros brutos de campo.

## Prompt para o Codex no Windows

> Retome o projeto de streaming neste checkout. Leia CONTINUAR-WINDOWS.md, planejamento.json, docs/07-roadmap.md, docs/08-backlog.md, docs/21-lan.md, docs/23-windows.md, docs/27-mobile.md, docs/28-validacao-local.md e ferramentas/m2-dxgi.md. Confirme o commit, o hardware e as dependências disponíveis. Compile a versão atual do Windows, incluindo launcher, CLI, captura e player nativo. Execute os testes locais e corrija as falhas. Priorize C03 em DXGI real, depois C04–C11 e o restante do roadmap conforme as dependências. Exclua televisão e mantenha iPhone, iPad, Android, Mac, web e Linux no escopo. Preserve a interface compacta e a autorização por destino. Use agentes em paralelo com esforço baixo quando disponíveis, separando compilações pesadas de medições de desempenho. Registre evidências reproduzíveis e atualize planejamento.json e o painel com node ferramentas/gerar.mjs. Separe implementação, testes locais e aceite físico nos percentuais. Avance sem perguntas de rotina enquanto houver trabalho possível, sem inventar resultados para aparelhos ausentes. Não publique versões ou dados privados.
