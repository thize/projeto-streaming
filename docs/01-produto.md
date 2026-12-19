# 01 · Produto e funcionalidades

[Índice](../README.md) · [Roadmap](07-roadmap.md)

## Resultado esperado

Uma pessoa instala o host, concede acesso a um dispositivo, escolhe um jogo e recebe imagem, áudio e controles. Pode alternar para o desktop, usar o microfone, reconectar sem perder o jogo e encerrar a sessão com a máquina restaurada. Suporte remoto, transferências e acesso web são opcionais. A experiência principal é jogar.

## Fluxos que precisam funcionar completos

| Fluxo | Sequência | Falha que a interface deve resolver |
|---|---|---|
| Primeiro uso | Instalar → testar GPU, saída de som e permissões → anunciar na LAN → confirmar cliente → transmitir teste | Identificar recurso ausente e oferecer rota compatível sem instalar driver silenciosamente |
| Jogar | Acordar host → biblioteca → perfil → negociar tela e controle → abrir aplicativo → streaming | Aplicativo ausente, display indisponível ou encoder ocupado resultam em diagnóstico e reversão |
| Trabalhar | Desktop → selecionar monitor ou janela → cursor, texto, rolagem e atalhos → clipboard e arquivos autorizados | Perda de foco solta teclas. Transferência interrompida não publica arquivo parcial |
| Conversar | Escolher microfone → permitir no cliente e no host → verificar nível e destino → mutar | Desconectar ou revogar interrompe o envio, silencia o endpoint e remove a indicação |
| Retomar | Queda → sinalização visível → autenticar novamente → recuperar vídeo e estado de input | Se o prazo expirar, encerrar recursos da sessão e preservar o jogo salvo escolha explícita |
| Trocar de aparelho | Novo cliente autorizado pede controle → confirmar transferência → neutralizar controle antigo → negociar nova tela | Se o segundo aparelho falhar, devolver controle ao anterior. Nunca duplicar cliques |
| Sair | Desconectar, encerrar aplicativo ou desligar host são ações distintas | Desligar ou encerrar exige permissão própria. Desconectar nunca mata o jogo por padrão |

## Catálogo de produto

P0 significa necessário para o primeiro ciclo jogável Windows em LAN. P1 integra o produto multiplataforma planejado. P2 amplia a cobertura depois de validar os fundamentos. Uma permissão ou proteção necessária a uma função é obrigatória desde o primeiro teste dessa função.

| Família | P0 | P1 | P2 |
|---|---|---|---|
| Descoberta e acesso | IP manual, LAN, pareamento, revogação e reconexão | mDNS, QR temporário, Wake-on-LAN, IPv6, VPN e acesso externo direto | Relay optativo e diagnóstico de rotas |
| Biblioteca | Desktop, jogo cadastrado, iniciar e retomar | Capas, favoritos, busca, perfis por jogo, dispositivo e host | Catálogos adicionais, ações locais antes e depois da sessão |
| Telas | Monitor físico e resolução atual | Monitor virtual, frequência e resolução por sessão, ultrawide, HDR, seleção de monitor, restauração e privacidade | Sessões com telas independentes conforme GPU e SO |
| Vídeo | H.264 SDR 1080p60 acelerado, bitrate manual | HEVC, AV1, 10 bits, 4K, 120/144 Hz, seleção automática e resolução adaptativa | 4:4:4 para texto, 240 Hz e 8K sob teste. 360 Hz somente experimental |
| Som | Estéreo, volume, mute e retorno de microfone | Seleção de dispositivos, 5.1/7.1, eco, ruído e controle de ganho opcionais | Perfis de processamento específicos por dispositivo |
| Controles | Mouse, teclado, gamepad e liberação segura | Multicontrole, vibração, toque, layout virtual, giroscópio, acelerômetro, caneta, touchpad e gatilhos quando disponíveis | Perfis avançados de remapeamento e troca de jogador |
| Desktop remoto | Tela inteira e janela, mouse relativo e absoluto | Cursor local, teclado virtual, gestos, escala, múltiplos monitores, texto Unicode, clipboard e transferência | Novas integrações de arquivos por plataforma |
| Operação | CLI local, diagnóstico de sessão e logs redigidos | Overlay detalhado, relatórios, atualização assinada com retorno à versão anterior | Sincronização opcional de preferências e administração de vários hosts |
| Concorrência | Um cliente com controle | Transferência de sessão e observador autorizado | Vários streams independentes com limites de recursos |
| Distribuição | Host e cliente Windows x64 | Desktop Linux/macOS, Steam Deck, Android, Android TV, Google TV, iOS, iPadOS, tvOS e navegador | Fire OS, Raspberry Pi e pacotes Tizen/webOS após homologação |

## Perfis propostos

| Perfil | Regra de vídeo | Áudio e rede |
|---|---|---|
| Competitivo | Preferir o frame decodificado mais novo. Provar VSync ligado e desligado por saída | Testar 2,5 ms e 5 ms. Evitar reenviar dados que perderão o prazo |
| Equilibrado, padrão | Orçamento de fila de aproximadamente um intervalo com ajuste por jitter | 5 ms, bitrate adaptativo com teto do usuário |
| Fluido | Admitir uma reserva pequena se reduzir travamentos | 5–10 ms e recuperação enquanto houver tempo |
| Qualidade | Priorizar fidelidade e resolução sem saturar a GPU do jogo | Estéreo de maior bitrate ou surround negociado |
| Econômico | Limitar FPS, resolução e frequência do overlay | 10–20 ms e complexidade menor depois de verificar qualidade |
| Desktop | Priorizar texto, cursor e estabilidade em cena parada | Reduzir trabalho ao ficar ocioso, retomar rapidamente ao mover |
| Personalizado | Ajustes explícitos com botão para restaurar o padrão | Mostrar custo estimado e a configuração realmente aplicada |

Usar precedência de padrão global, host, dispositivo, jogo e ajuste temporário, nessa ordem crescente. Limites físicos e permissões prevalecem. Informar a razão de cada redução na tela de diagnóstico. Não alterar preferências salvas por causa de uma queda temporária de banda.

## Superfícies de interface

- **Host** — estado e endereço, convites, lista de clientes e permissões, dispositivos, biblioteca, sessão atual, privacidade, atualizações e botão local para encerrar acesso.
- **Launcher** — hosts conhecidos, teste da rota, biblioteca, perfis, controle conectado e última sessão. Navegação inteira por teclado ou gamepad.
- **Player** — overlay compacto opcional com FPS, latência por etapa, perda e microfone. Atalho local reservável para sair de tela cheia e liberar captura. Ações de sessão acessíveis sem abrir o launcher.
- **Celular e tablet** — paisagem e retrato, áreas seguras, gestos configuráveis, teclado do sistema, toques simultâneos e layout de controle editável.
- **TV** — foco visível, botão Voltar previsível, pareamento em outro aparelho por QR e fluxo sem tela sensível ao toque. Garantir que o controle remoto consiga sair do streaming.
- **Acessibilidade** — escala, contraste, leitor de tela nos menus, texto independente de cor, redução de movimento e localização PT-BR e inglês. Compartilhar tokens de cor, ícones, textos e estados entre interfaces.

## Limites de escopo

O protocolo nasce independente. Compatibilidade direta com Moonlight, Sunshine, Artemis ou Apollo não está prometida. Se virar requisito, prever adaptador separado com testes de interoperabilidade. Internet, relay e conta central não são dependências de uma sessão LAN. O host não fornece licença de jogos nem contorna proteções do sistema ou restrições de captura.
