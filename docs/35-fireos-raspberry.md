# J02 · Fire OS e Raspberry Pi

Avaliação de quais aparelhos podem ser cliente do Stream, com o que já foi provado sem o aparelho e o que falta medir nele.

## Decisão

| Aparelho | Caminho | Situação |
|---|---|---|
| Fire TV com Fire OS 7, 8, 14 ou 16 | O mesmo APK do Android TV | Pronto para ensaio no aparelho |
| Fire TV com Fire OS 6 ou anterior | Nenhum. O app exige Android 8 e o Fire OS 6 é Android 7.1 | Não atendido |
| Fire TV com Vega OS | Nenhum. O Vega não executa APK | Não atendido. Use outro aparelho |
| Raspberry Pi 4, 400 e CM4 | AppImage ARM64, H.264 pela placa (V4L2) | Pronto para ensaio no aparelho |
| Raspberry Pi 5, 500 e CM5 | AppImage ARM64, H.264 pela CPU | Pronto para ensaio no aparelho |
| Raspberry Pi 3 e anteriores | Nenhum | Não atendido |

## Fire OS

O Fire OS é Android com outra loja. O app não usa os serviços do Google Play, leva a biblioteca de 32 bits (`armeabi-v7a`) que muitos aparelhos pedem e trata os botões Menu, Play/Pause, Retroceder e Avançar do controle.

| Fire OS | Base | Atende |
|---|---|---|
| 5 e 6 | Android 5.1 e 7.1 | Não |
| 7 | Android 9 | Sim |
| 8 | Android 10 e 11 | Sim |
| 14 | Android 12 a 14 | Sim |
| 16 | Android 15 e 16 | Sim |

Confira a versão em Configurações, Meu Fire TV, Sobre. Se aparecer **OS** com um número, sem "Fire", o aparelho usa o Vega. São três modelos até a data desta avaliação: Fire TV Stick 4K Select (2025), Fire TV Stick HD (2026) e Fire TV Stick 4K de 3ª geração (2026). Os apps do Vega são escritos em React Native e instalados pela loja da Amazon. Portar o cliente exigiria refazer a tela, a decodificação e a ligação com o núcleo Rust, sem ganho sobre um Android TV do mesmo preço. Fica fora do projeto.

### Ensaio no Android 9

Não existe emulador de Fire OS. O ensaio usou o Android 9 puro, que é a base do Fire OS 7, sem Google Play, só com teclas de controle remoto, e um computador Linux de verdade do outro lado.

| Verificação | Resultado |
|---|---|
| Abrir, navegar e digitar o endereço | Aprovado |
| Código de 6 dígitos e autorização no computador | Aprovado |
| Vídeo HEVC 1080p com NVENC no computador | Aprovado, sem quadros descartados |
| Ponteiro pelas setas | Aprovado depois de corrigir o primeiro toque, que se perdia |
| Painel, informações e volta ao vídeo | Aprovado |
| Sessão de 10 minutos | Aprovado: 20.270 quadros, nenhum descartado, memória estável em 90 MB ([dados](../evidencias/tv/android9-10min.json)) |

O emulador decodifica pela CPU, então os quadros por segundo dele não dizem nada sobre uma TV.

## Raspberry Pi

O pacote ARM64 usa os mesmos programas do Linux x64. O player tenta VA-API, NVDEC, V4L2 e CPU, nessa ordem, e passa ao próximo quando um falha. Com V4L2, o quadro vai da memória da placa para a tela sem cópia (DRM PRIME). Sem desktop, a imagem sai direto na tela por KMSDRM.

| Placa | H.264 | HEVC |
|---|---|---|
| Raspberry Pi 4 | Decodificador V4L2, até 1080p60 | Existe na placa, mas pela interface V4L2 Request |
| Raspberry Pi 5 | Sem decodificador. A CPU faz | Existe na placa, mas pela interface V4L2 Request |

A interface V4L2 Request ainda não entrou no FFmpeg oficial. O [pedido de inclusão](https://code.ffmpeg.org/FFmpeg/FFmpeg/pulls/20847) segue como rascunho. O pacote usa o FFmpeg oficial fixado, sem remendos, por isso o HEVC em um Raspberry Pi cai na CPU. **Use H.264 nesses aparelhos.** Quando o FFmpeg aceitar a interface, basta atualizar a versão fixada e acrescentar um caminho ao player.

O sistema precisa ter glibc 2.39 ou mais nova. O Raspberry Pi OS baseado no Debian 13 atende. O baseado no Debian 12 não.

### Ensaio em ARM64 emulado

Em 24 de dezembro de 2026, o pacote foi montado e aberto sem uma placa real: os programas em Rust, o SDL e o FFmpeg foram compilados em um PC x64 com as ferramentas de ARM64, e o player, a captura, o empacotamento e os testes rodaram em contêineres ARM64 emulados pelo QEMU.

| Verificação | Debian 13 | Ubuntu 24.04 |
|---|---|---|
| Sessão completa com a cena de teste, sem perdas | Passou | Passou |
| Autotestes do player e da captura | Passou | Passou |
| Instalar e remover do menu | Passou | Passou |
| Abrir a janela do aplicativo | Passou | Passou |

O arquivo tem 23,8 MB. O QEMU recusa a marca que todo AppImage traz no cabeçalho, então o teste usou uma cópia sem esses três bytes. O ensaio prova que o pacote abre e que as bibliotecas estão certas. Ele não mede velocidade nem toca o decodificador V4L2, a saída KMSDRM ou o som de uma placa.

## Como testar no aparelho

**Fire TV.** Instale por `adb` conforme [Android TV, Google TV e Fire TV](33-android-tv.md), abra uma sessão e rode `python3 mobile/android/tv-soak.py <serial> --hours 8`.

**Raspberry Pi.** Copie o `Stream-aarch64.AppImage` e abra uma sessão em H.264, 1080p60. O registro `linux_player` deve mostrar `decoder=v4l2m2m transfer=dmabuf` no Raspberry Pi 4 e `decoder=software` no 5.

Aprovar cada modelo exige 1080p60 por 30 minutos sem perda de quadros e sem redução de velocidade por calor, controle por Bluetooth, som pela HDMI e uma sessão de 8 horas com memória estável.

## Fontes

- [Versões do Fire OS](https://developer.amazon.com/docs/fire-tv/fire-os-overview) e [identificação dos aparelhos](https://developer.amazon.com/docs/device-specs/identify-fire-tv-devices), Amazon
- [Quais Fire TV usam Vega OS](https://www.marketcast.co/blog-fire-tv-vega-os-or-fire-os.html), Marketcast
- [Processadores do Raspberry Pi](https://www.raspberrypi.com/documentation/computers/processors.html), Raspberry Pi
