# Stream · UX de host e cliente

Abra [index.html](index.html) diretamente no navegador. **Cliente** e **Host** alternam o ponto de vista dentro de uma janela. Registros, permissões e configurações de senha ficam neste navegador até revogação, limpeza dos dados locais ou reinício explícito da demonstração. Recarregar encerra a sessão e descarta a senha rotativa. Use apenas senhas fictícias. Nenhuma captura, solicitação de permissão do sistema, alteração de monitor, leitura de clipboard ou conexão é real. Os gráficos e indicadores são exemplos.

A proposta adota a navegação por computador e aplicativo como referência de Moonlight e a personalização por dispositivo como referência de Artemis. A base do fluxo é o [launcher do projeto](../../README.md). O acesso rápido documentado hoje cobre tela e mouse. Biblioteca integrada, sensores, ajustes avançados e permissões por sessão representam o produto desejado. Consulte [escopo](../../docs/01-produto.md) e [arquitetura](../../docs/02-arquitetura.md).

## Percursos para avaliação

1. **Registrar** — Escolha Atlas ou adicione um IPv4 como 192.168.1.99. Um IP novo representa um PC fictício disponível. O mesmo IP recupera a ficha existente. Compare os números em Ver pedido no host e marque as permissões. Aceitar e registrar abre a biblioteca. O prazo de 60 segundos vale só para o pedido.
2. **Voltar** — Recarregue e clique em Conectar. A tela é a permissão mínima. Mouse, teclado, controle, microfone, webcam e cada sentido do clipboard são independentes. O host pode alterá-los a qualquer momento em Acessos. Permitir sensores ainda exige ativação local. Experimente retirar o microfone durante uma sessão.
3. **Entrar por senha** — Em Host → Este PC, selecione o computador. Em Acessos, defina uma senha permanente fictícia ou ative a temporária. No cliente, use Entrar com senha no cartão correspondente. Ambas liberam tela e mouse na sessão sem criar registro. A temporária muda após uso, renovação manual ou cinco minutos. Revogar um aparelho e desativar as senhas compartilhadas são ações independentes.
4. **Trabalho remoto** — Com permissão de texto, abra Desktop e escolha Enviar texto. Revise a prévia e confirme. Em Ajustes → Telas, experimente o virtual temporário e a privacidade.
5. **Falhas** — Experimente Orion offline, IP inválido, pedido expirado, senha usada ou monitor virtual desabilitado em Sistema. Simular falha oferece cenários adicionais.

## Arquitetura de informação

| Superfície | Conteúdo e decisão principal |
|---|---|
| Cliente · Computadores | Descobrir na LAN sem conta, incluir IPv4 manual, comparar o código ou entrar por senha |
| Cliente · Biblioteca | Ver aplicativos publicados, iniciar Desktop ou jogo, retornar à sessão, ajustar perfil antes de abrir |
| Cliente · Sessão | Assistir, controlar, liberar periféricos, conferir métricas e desconectar preservando o aplicativo |
| Cliente · Preferências | Vídeo, telas, entrada, áudio e câmera, transferência manual de texto |
| Host · Este PC | Conferir endereço e estado, aprovar pedidos, selecionar host simulado, pausar ou interromper |
| Host · Aplicativos | Definir visibilidade dos jogos. Ocultar um atalho não impede acesso pelo desktop |
| Host · Acessos | Inspecionar vínculo e permissões persistentes, retirar um recurso ou revogar o aparelho |
| Host · Sistema | Verificar captura, encoder, áudio e dispositivos virtuais, executar teste sintético |

## Contrato proposto para implementação

O serviço do host mantém vínculos, políticas e um único controlador. O agente de sessão aplica captura, dispositivos e restauração. O cliente guarda a identidade no cofre do sistema e apresenta somente recursos negociados. O player informa o primeiro quadro, foco e estatísticas. O launcher acompanha eventos do serviço mesmo quando o player está separado. A maquete usa estado em memória compartilhado entre os dois papéis.

- **Descoberta e confiança** — Se houver um único PC, destaque-o. Com vários, exiba nome, IP e último uso. Nunca aprove automaticamente uma identidade nova no mesmo IP. Sem descoberta, ofereça nova busca e IP manual. O número comparado vence em 60 segundos. O registro deve ser associado à identidade do aparelho. O IP serve apenas à descoberta. As senhas opcionais exigem validação no host e limitação de tentativas na implementação real.
- **Início** — Resolver perfil do aplicativo sobre preferências do dispositivo e limites do host. Negociar codec, resolução, frequência e áudio antes de abrir o app. Mostrar a configuração efetiva e a razão de qualquer redução. Em caso de falha, restaurar o estado anterior antes de tentar outra saída.
- **Telas** — Registrar topologia, escala, HDR e saída de áudio. Criar monitor temporário somente com suporte instalado. Apagar a tela física após confirmar imagem no cliente. Na perda do agente, revogação, saída ou falha de negociação, reativar a tela local antes de remover a virtual. Repetir a restauração deve ser seguro.
- **Entrada** — Desktop usa posição absoluta e jogo pode usar movimento relativo. Ao perder foco, soltar teclas, botões e eixos, liberar cursor e suspender atalhos remotos. Reservar uma saída local visível. Na TV, foco direcional, confirmar e voltar. No celular, oferecer toque direto, touchpad e botões virtuais. Trocar de controlador exige nova aprovação e neutralização do anterior.
- **Voz e câmera** — Mostrar fonte, destino virtual e indicador persistente. Na versão nativa, oferecer teste local de nível e prévia antes de transmitir. Se faltar driver, explicar a instalação e permitir seguir sem o recurso. Mudar fonte interrompe a anterior. Desligar, retirar permissão ou perder conexão deve fechar o fluxo imediatamente.
- **Clipboard** — Permissões independentes por direção. Revisar cada substituição, aceitar apenas texto e descartar a prévia ao cancelar. Nunca incluir conteúdo, convites ou códigos nos logs. Arquivos exigem fluxo separado.
- **Retomada** — Em queda, liberar comandos e sensores, manter aplicativo e reautenticar. Se o prazo de reconexão expirar, restaurar dispositivos e voltar à biblioteca. Pausar bloqueia novos pedidos. Revogar elimina o vínculo. Encerrar aplicativo e desligar host exigem ações e permissões próprias, fora desta maquete.

## Validação

Execute `node validar.cjs` com Playwright disponível no caminho de módulos do Node e Google Chrome instalado. O teste usa arquivo local e percorre as duas superfícies em 1280 × 800 e 360 × 800. O HTML funciona sem dependências. Os testes cobrem navegação, permissões, erros, revogação, senhas e largura das telas principais. Testes nativos de áudio, latência, foco, leitores de tela, controle físico e recuperação após falha do processo ficam para a integração.
