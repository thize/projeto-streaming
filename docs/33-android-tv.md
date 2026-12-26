# Android TV, Google TV e Fire TV

O APK é o mesmo do celular. Na TV ele abre uma interface própria, usada só com o controle remoto ou um gamepad. Exige Android TV 8 (API 26) ou mais novo, ou Fire OS 7 ou mais novo. Os Fire TV com Vega OS não executam APK (ver [Fire OS e Raspberry Pi](35-fireos-raspberry.md)). Não usa os serviços do Google Play.

## Compilar

Com o SDK, o NDK e o Rust instalados, na pasta `mobile/android`:

```sh
./gradlew assembleDebug                      # arm64-v8a, armeabi-v7a e x86_64
./gradlew assembleDebug -PstreamAbis=x86_64  # só o emulador, mais rápido
```

O APK fica em `app/build/outputs/apk/debug/app-debug.apk`. O de `assembleRelease` sai sem assinatura e precisa ser assinado antes de instalar.

## Instalar

**Android TV ou Google TV, por adb:** em Configurações, Sobre, pressione OK sete vezes em "Versão do SO Android TV" (ou "Build"). Ative a depuração nas opções do desenvolvedor. No computador, na mesma rede:

```sh
adb connect <ip-da-tv>:5555
adb install -r app-debug.apk
```

Aceite a autorização na tela da TV. Alguns modelos usam a depuração sem fio, com pareamento por código (`adb pair`).

**Fire TV:** em Configurações, My Fire TV, ative "Depuração ADB" e "Apps de fontes desconhecidas". Use os mesmos comandos `adb`. Sem computador, instale o aplicativo Downloader pela loja da Amazon, informe o endereço onde você hospedou o APK na sua rede e autorize o Downloader a instalar apps.

Depois de instalar, desligue a depuração.

## Adicionar um computador

1. No computador, ative o compartilhamento. A TV lista os computadores encontrados na rede.
2. Se ele não aparecer, escolha **Adicionar computador** e digite o endereço IP com o teclado da TV, ou leia o QR code com o celular e digite o endereço lá.
3. A TV mostra um código de 6 dígitos. Confira se o computador mostra o mesmo e autorize lá.

A página aberta pelo QR code é servida pela própria TV, em HTTP, só na rede local, por no máximo 2 minutos e para um único envio. Ela transporta apenas o endereço IP. Código, senha e credencial não passam por ela. Confira o endereço na TV antes de conectar.

## Controle remoto na sessão

| Botão | Ação |
| --- | --- |
| Setas | Movem o ponteiro, acelerando enquanto seguradas |
| OK | Clique esquerdo |
| OK segurado | Clique direito |
| OK duas vezes, segurando a segunda | Arrastar; solte o botão, mova com as setas e aperte OK para largar |
| Canal + e Canal − | Roda do mouse para cima e para baixo, 5 passos |
| Retroceder e Avançar | Roda do mouse para cima e para baixo, 1 passo |
| Menu, Play/Pause ou Voltar | Abrem o painel; Voltar também fecha |

O painel tem Continuar, Teclado, Controle remoto, Qualidade, Som, Informações e Sair. Em **Controle remoto**, o modo "setas do teclado" envia as setas e Enter ao computador, para jogos e menus.

Um gamepad é repassado ao computador como no celular. **Start + Select** por 1 segundo abre o painel. Um teclado físico é enviado como teclado.

## Limites

- O modo de setas só envia as setas na sessão de área de trabalho completa; em outras sessões, as setas viram W, A, S, D e OK vira espaço.
- **Teclado** envia texto pela troca de texto, como no celular. O computador precisa permitir a troca de texto para esta TV.
- A TV não oferece câmera, microfone, biblioteca de aplicativos, senha de visualização nem convite.
- Aparelhos com menos de 2 GB de memória ficam em no máximo 1080p a 60 quadros, com 10 Mbps quando a taxa é automática.
- O controle Home sai do app e encerra a sessão. Ao voltar, a tela inicial oferece **Retomar**.

## Teste longo

Com a sessão na tela e o `adb` conectado:

```sh
python3 mobile/android/tv-soak.py <serial> --hours 8
python3 mobile/android/tv-soak.py <serial> --minutes 10
```

A cada minuto o script registra memória (PSS), estado térmico, temperatura da bateria (quando existe), quadros e quedas. Ao fim grava `tv-soak.csv` e `tv-soak.json` em `runs/tv-soak` e dá o veredito: falha se o app morrer ou reiniciar, se os quadros pararem ou se a memória crescer mais que 50 MB (ou 20%).

## Falta validar em aparelho físico

Testado nos emuladores Android TV (API 36, x86_64) com fonte de demonstração e Android 9 (base do Fire OS 7) com um computador Linux real: pareamento, vídeo HEVC, ponteiro, painel e sessão de 10 minutos. Ainda precisam de um aparelho:

- controle remoto real, inclusive o do Fire TV, e Fire OS;
- gamepad e controle por Bluetooth, vibração;
- decodificação de H.264 e HEVC no hardware, 1080p60 e taxa de atualização pela HDMI, saída de som;
- sessão de 8 horas, temperatura e memória;
- efeito da rolagem e do modo de setas num computador real;
- teclado pela troca de texto.
