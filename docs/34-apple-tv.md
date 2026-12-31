# Stream para Apple TV (tvOS 17)

Cliente de desenvolvimento para rede local, no mesmo projeto do iPhone (`mobile/ios`, alvo `StreamTV`). Vídeo, som, registro e controle físico usam o código do iOS. A Apple TV não envia câmera nem microfone.

## Gerar e compilar

Precisa de um Mac com Xcode e o SDK do tvOS, XcodeGen, CMake, Python 3 e Rust.

```sh
rustup target add aarch64-apple-tvos aarch64-apple-tvos-sim
cd mobile/ios
xcodegen generate
xcodebuild -project Stream.xcodeproj -scheme StreamTV -sdk appletvsimulator \
  -derivedDataPath ../../target/tvos ARCHS=arm64 build
```

A biblioteca Rust é compilada pela fase `Rust` do próprio alvo. A lógica do Siri Remote e do painel tem um teste que só precisa do `swiftc`, no Mac ou no Linux:

```sh
bash mobile/ios/test-tv-logic.sh
```

## Instalar na Apple TV

1. Na Apple TV, abra **Ajustes → Controles Remotos e Dispositivos → App e Dispositivos Remotos** e deixe a tela aberta.
2. No Xcode, use **Window → Devices and Simulators** e pareie a Apple TV com o código mostrado.
3. Abra `Stream.xcodeproj`, escolha o esquema `StreamTV`, selecione sua equipe em **Signing & Capabilities** e execute na Apple TV. Se o identificador `local.stream.mobile.tv` já estiver em uso, troque-o.

Com uma conta gratuita a assinatura vale por poucos dias e o app precisa ser instalado de novo. Na primeira abertura, permita o acesso à rede local.

## Primeira sessão

Ligue o compartilhamento no computador. Na Apple TV, escolha o computador achado na rede ou **Adicionar por endereço** (o teclado do sistema aceita digitação pelo iPhone). Compare os seis dígitos nas duas telas e autorize no computador. Segure o clique sobre um computador salvo para favoritar, acordar ou esquecer.

## Controle durante a sessão

| Ação no Siri Remote | Efeito no computador |
| --- | --- |
| Deslizar | Move o ponteiro, mais longe quando o gesto é rápido |
| Clicar | Botão esquerdo |
| Clicar e segurar | Botão direito |
| Pressionar e deslizar | Arrasta |
| Play/Pause ou Voltar/Menu | Abre o painel |

No painel: **Continuar**, **Qualidade** (vale na próxima sessão), **Silenciar**, **Informações** (fps, latência, memória e estado térmico), **Rolagem** e **Sair**. Voltar/Menu retorna um nível ou fecha o painel. Durante a sessão ele não fecha o app.

Com **Rolagem** ligada, deslizar gira a roda do mouse no eixo principal do gesto. Clicar, segurar e arrastar continuam iguais.

Um controle de jogo físico vai direto para o computador. Para abrir o painel com ele, segure **Menu + Options** por um segundo. Com o painel aberto, o controle navega na Apple TV. Teclados pareados seguem as regras do iPhone.

## O que falta validar em aparelho

O alvo compila com o SDK do tvOS 27.3, para simulador e aparelho, com o ícone em camadas e o Top Shelf no catálogo. Ainda não foi executado em simulador nem em uma Apple TV.

- Assinatura e instalação no aparelho, e a aparência do ícone e do Top Shelf na tela inicial.
- Siri Remote: sensibilidade do ponteiro, clique, arraste, Menu e Play/Pause com o painel aberto e fechado, e o foco ao alternar.
- Controle físico: entrega ao computador, Menu + Options e a volta depois do painel.
- Troca de modo da televisão para a taxa de quadros (depende de **Correspondência de Conteúdo** nos ajustes).
- Som, troca de saída (HDMI, AirPods, HomePod) e retomada após interrupção.
- Busca na rede. O Bonjour é o caminho esperado. A difusão UDP pode exigir a autorização de multicast da Apple.
- Registro nas Chaves, consumo de memória e aquecimento em sessões longas.
