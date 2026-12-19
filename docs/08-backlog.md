# 08 · Backlog executável

[Índice](../README.md) · [Painel](../roadmap.html) · [Roadmap](07-roadmap.md)

Gerado a partir de [planejamento.json](../planejamento.json). Para atualizar, edite o JSON e execute `node ferramentas/gerar.mjs`. O campo status aceita pendente, em andamento, bloqueada ou concluída. Use reason para impedimento e evidence para a evidência de entrega. A conclusão exige pré-requisitos concluídos.

**Podem avançar agora** — C03.

## M0 · Fundação e contratos

Repositório independente, build reproduzível e laboratório pronto. Uma máquina limpa compila o núcleo sem os forks antigos e rejeita uma negociação incompatível.

### A01 · Criar monorepo Cargo, fixar toolchain, lockfiles, Rustfmt, Clippy e perfis de release

- [x] P0 · Base · concluída
- Dependências — nenhuma
- Aceite — Clone limpo gera artefato Windows com hash e versão, sem dependências locais externas
- Implementação — validada
- Evidência — evidencias/windows/clean.json e Cargo.lock

### A02 · Registrar decisões de protocolo, suporte, nome provisório, licença e isolamento das referências

- [x] P0 · Produto · concluída
- Dependências — A01
- Aceite — Registro aponta responsáveis, alternativas, custo de manutenção e condições de revisão
- Implementação — validada
- Evidência — docs/11-estado.md, decisões de engenharia e revisão

### A03 · Definir SessionSpec, capacidades, relógio simulado, gerações, erros e contratos FFI

- [x] P0 · Core · concluída
- Dependências — A01
- Aceite — Testes de versão, cancelamento e callback tardio passam em memória
- Implementação — validada
- Evidência — engine.dll, ABI e ciclo de vida, docs/14-validacao-v2.md

### A04 · Criar cena, fixture audiovisual, coletor CSV/JSON e roteiro de baseline local e remoto

- [x] P0 · QA · concluída
- Dependências — A01
- Aceite — Reproduzir a mesma cena em duas execuções e detectar um frame ausente induzido
- Implementação — validada
- Evidência — ferramentas/validar.ps1, evidencias/windows/scene.txt e loopback.csv

### A05 · Configurar CI, testes de contrato, inventário de dependências e pacote de diagnóstico

- [x] P0 · Infra · concluída
- Dependências — A01
- Aceite — Uma quebra de contrato e um segredo fictício no log falham no teste
- Implementação — validada
- Evidência — CI desktop, validação de contrato e de diagnósticos, docs/14-validacao-v2.md

### A06 · Prototipar controle confiável e datagramas, comparar QUIC e DataChannels e selecionar bibliotecas mantidas

- [x] P0 · Rede · concluída
- Dependências — A02, A03
- Aceite — Registrar matriz de versões, licença, plataformas, criptografia e isolamento de filas antes de adotar
- Implementação — validada
- Evidência — docs/14-validacao-v2.md, matriz de transporte

### A07 · Validar o modelo host, agente e player com transportes e dispositivos simulados

- [x] P0 · Arquitetura · concluída
- Dependências — A03, A04, A06, A05
- Aceite — Início, falha no meio da reserva e encerramento repetido deixam o diário reconciliado
- Implementação — validada
- Evidência — engine/src/journal.rs e testes de reconciliação

## M1 · Player Windows e diagnóstico

Primeiro executável de reprodução local e primeiro launcher. Renderizar fonte de referência sincronizada e produzir relatório com o backend realmente usado.

### B01 · Integrar FFmpeg ao processo Rust via adaptador nativo e decodificar fixture H.264

- [x] P0 · Vídeo · concluída
- Dependências — A03, A04, A07
- Aceite — Nenhum FFmpeg externo na sessão e formato de superfície verificado no log
- Implementação — validada
- Evidência — FFmpeg no player Rust, H.264 por D3D11VA e textura NV12 confirmados em 240 quadros por cenário. Ver docs/19-estado.md e evidencias/video/acceptance.json

### B02 · Ligar D3D11VA ao processador de vídeo e DXGI flip model

- [x] P0 · Vídeo · concluída
- Dependências — B01
- Aceite — 1080p60 exibido na resolução efetiva com cores corretas e sem readback de pixels
- Implementação — validada
- Evidência — 1920×1080, DXGI flip discard e oito barras de cor com erro máximo de 1/255. Sonda externa ao player. Ver docs/19-estado.md e evidencias/video/acceptance.json

### B03 · Implementar filas limitadas, VSync e espera opcional do DXGI

- [x] P0 · Vídeo · concluída
- Dependências — B02
- Aceite — Atraso artificial no render descarta frames antigos e não aumenta indefinidamente a fila
- Implementação — validada
- Evidência — Fila limitada a um quadro. Com atraso de 40 ms, 90 apresentados e 150 substituídos. Controles de espera e VSync exercitados. Ver docs/19-estado.md e evidencias/video/acceptance.json

### B04 · Implementar libopus, relógio de amostras, ring buffer e WASAPI

- [x] P0 · Áudio · concluída
- Dependências — A03, A04, A07
- Aceite — Flash e clique sincronizados, áudio retoma após troca de saída
- Implementação — validada
- Evidência — Opus 48 kHz, ring de 30 ms, relógio WASAPI e duas trocas. P95 de 34,017 ms em 15 pulsos por estimativa do dispositivo, zero faltas e descartes. Ver docs/20-player.md e evidencias/m1/av/report.json.

### B05 · Compilar GPUI sem patch, criar lista de hosts e iniciar player por IPC local

- [x] P0 · Desktop · concluída
- Dependências — A01, A03, A07
- Aceite — Fechar launcher preserva reprodução e reabrir recupera estado. Se GPUI falhar, registrar decisão de fallback
- Implementação — validada
- Evidência — GPUI abriu a sessão, fechou sem interromper o player e recuperou o estado ao reabrir. Após o término detectou zero sessões. Ver docs/19-estado.md e evidencias/async/reopen.json

### B06 · Instrumentar overlay, histograma por etapa e exportação de falhas

- [x] P0 · QA · concluída
- Dependências — B03, B04, B05
- Aceite — Ensaio de 30 min inclui hardware, refresh real, memória total e contagem por tipo de descarte
- Implementação — validada
- Evidência — 1.801 s, 108.060 decodificados, 38 substituições, 6 histogramas, falhas e memória em docs/20-player.md e evidencias/m1/video-1801/report.json.

## M2 · Primeira partida Windows em LAN

Host e cliente em PCs distintos com vídeo, áudio e controle. Completar uma partida em rede cabeada com autorização, retorno de microfone e restauração após desconectar.

### C01 · Implementar serviço sem UI, agente interativo, CLI e diário de concessões

- [x] P0 · Host · concluída
- Dependências — A07, B06
- Aceite — Reiniciar o serviço não altera telas nem dispositivos alheios
- Implementação — validada
- Evidência — Serviço sem UI por usuário, operador com pipe autenticado, agente e diário condicional. Reinício em evidencias/m2/service.json e testes engine/src/journal.rs.

### C02 · Criar pareamento local, identidade no cofre do SO, permissões e revogação

- [x] P0 · Segurança · concluída
- Dependências — C01, A06
- Aceite — Cliente desconhecido não captura nem controla. Revogar encerra o acesso ativo
- Implementação — validada
- Evidência — Pareamento por identidade DPAPI, concessões, revogação ativa e rejeição de segredo antigo. Ver evidencias/m2/service.json.

### C03 · Capturar monitor via DXGI e converter na GPU para NV12

- [ ] P0 · Host · em andamento
- Dependências — C01, B02
- Aceite — Exibir padrão de teste correto com cursor e recuperar a duplicação após mudança de modo
- Implementação — implementada, aceite pendente
- Validação externa — Trocar modo físico durante duplicação DXGI e conferir cursor e cores.
- Evidência — DXGI por identidade. WGC sintética com reinício antes do primeiro quadro, verificação de sete cores e redimensionamento em evidencias/m2/resize/early/capture.json. Relatório de gerações via campo.ps1.

### C04 · Integrar NVENC de baixo atraso, bitrate manual, frame de recuperação e telemetria

- [ ] P0 · Vídeo · em andamento
- Dependências — C03
- Aceite — Produzir H.264 reproduzível sem B-frames e medir captura até pacote sob carga
- Implementação — implementada, aceite pendente
- Validação externa — Medir com carga de jogo.
- Evidência — NVENC, ajuste dinâmico e reabertura de contingência. Comando fragmentado, IDR e 335 quadros sem B em evidencias/m2/resize/early/capture.json.

### C05 · Transportar vídeo RTP protegido em LAN com MTU, sequência, fragmentação e reagrupar por prazo

- [ ] P0 · Rede · em andamento
- Dependências — A06, C02, C04, B03
- Aceite — Dois PCs mantêm vídeo por 30 min. Reordenação, duplicatas e wrap não corrompem sessão
- Implementação — implementada, aceite pendente
- Validação externa — Dois PCs em LAN por 30 min.
- Evidência — RTP1 sobre QUIC, prazo, reordenação e wrap testados. Ver evidencias/m2/rtp.json.

### C06 · Adicionar loopback WASAPI, Opus de 5 ms, stream independente e sincronização

- [ ] P0 · Áudio · em andamento
- Dependências — C02, B04, C05
- Aceite — Áudio permanece durante perda temporária de vídeo e troca de dispositivo
- Implementação — implementada, aceite pendente
- Validação externa — Trocar saída durante perda de vídeo em LAN.
- Evidência — Captura independente com reabertura e sequência contínua. Ocultação de perdas curtas pelo Opus. Conversão de taxa Float32 de 16 a 192 kHz em desktop/src/rate.rs.

### C07 · Implementar mouse relativo cumulativo, cursor absoluto, teclado, foco e escape local

- [ ] P0 · Input · em andamento
- Dependências — C02, C05
- Aceite — Simular perda, duplicata e desconexão. Nenhuma tecla presa e deslocamento total correto
- Implementação — implementada, aceite pendente
- Validação externa — Verificar foco, precisão e soltura no jogo.
- Evidência — Mouse relativo acumulado e absoluto, sequências independentes, foco e soltura. Simulação de perda, duplicatas, expiração, reordenação e nova tentativa após falha em evidencias/desktop/input-tests.log.

### C08 · Conectar gamepad físico a dispositivo virtual compatível já disponível no host

- [ ] P0 · Input · em andamento
- Dependências — C07
- Aceite — Partida reconhece botões e analógicos. Remoção e reconexão não deixam dispositivos órfãos
- Implementação — implementada, aceite pendente
- Validação externa — Remover e conectar controles físicos durante partida.
- Evidência — XInput, quatro slots ViGEm e rumble.

### C09 · Implementar captura mono, mute, indicador, permissão e endpoint de retorno no host

- [ ] P0 · Áudio · em andamento
- Dependências — C06
- Aceite — App de voz recebe fala e observa silêncio imediato ao mutar ou revogar. Testar endpoint com nome ambíguo
- Implementação — implementada, aceite pendente
- Validação externa — Validar no aplicativo de voz.
- Evidência — Microfone mono negociado, F8, destino explícito e descarte de áudio pendente.

### C10 · Criar catálogo mínimo de jogos e desktop com iniciar, retomar e sair

- [ ] P0 · Produto · em andamento
- Dependências — B05, C02, C07
- Aceite — Iniciar, desconectar, retornar ao mesmo processo e fechar somente com autorização
- Implementação — implementada, aceite pendente
- Validação externa — Jogar, desconectar e retomar com o mesmo processo.
- Evidência — Catálogo por agente e testes de retomada e encerramento de processo próprio.

### C11 · Executar partida em dois PCs, interromper rede e serviço e comparar baseline local

- [ ] P0 · QA · em andamento
- Dependências — A05, B06, C08, C09, C10
- Aceite — Anexar vídeo de validação ou traço, relatório por etapa e lista de limitações sem perda de estado
- Implementação — coleta disponível, ensaio físico pendente
- Validação externa — Partida em dois PCs com interrupção e comparação local.
- Evidência — Roteiro campo.ps1 executado em loopback em ambos os lados, ver evidencias/m2/field.json. Referência local opcional via m3-field.py.

## M3 · Qualidade de rede e estabilidade

Beta LAN e perfil para redes variáveis. Selecionar política de recuperação com medições pareadas. Evitar regressões em LAN ideal.

### D01 · Preparar roteador de teste isolado com perfis repetíveis de RTT, jitter, banda e perda

- [ ] P1 · QA · em andamento
- Dependências — C11
- Aceite — Mesmo perfil e seed reproduzem as condições dentro da tolerância registrada
- Implementação — implementada, aceite pendente
- Evidência — Roteador virtual determinístico e UDP loopback sob seed. Ver evidencias/m3/resume.json.

### D02 · Adicionar feedback de entrega, estimador de banda, pacing e prioridade por classe

- [ ] P1 · Rede · em andamento
- Dependências — D01
- Aceite — Upload limitado não bloqueia teclado, gamepad ou áudio e os bytes totais respeitam o teto
- Implementação — implementada, aceite pendente
- Validação externa — Repetir com jogo, voz e controle simultâneos sob congestionamento e medir bytes no roteador.
- Evidência — Regulação pelo total UDP de QUIC e cabeçalhos IP, com prioridade e reserva de áudio. Com teto de 4500 kbps, 3833 e 3955 kbps em evidencias/desktop/wire.json.

### D03 · Implementar NACK, retransmissão seletiva e atualização de referências

- [ ] P1 · Rede · em andamento
- Dependências — D02
- Aceite — Reenvios vencidos são evitados e pedidos repetidos não provocam rajada de keyframes
- Implementação — implementada, aceite pendente
- Evidência — Reenvio seletivo com prazo e IDR limitado. Testes desktop/src/policy.rs.

### D04 · Adicionar FEC Reed–Solomon adaptativo com limite de tempo e memória

- [ ] P1 · Rede · em andamento
- Dependências — D02
- Aceite — Reconstruir blocos recuperáveis, rejeitar paridade inválida e limitar custo em congestionamento
- Implementação — implementada, aceite pendente
- Evidência — Código GF(256) com até duas paridades e CRC. Testes de pares de apagamentos.

### D05 · Comparar sem reparo, FEC, RTX e híbrido com a mesma banda total

- [ ] P1 · Rede · em andamento
- Dependências — D03, D04
- Aceite — Curvas de qualidade, bytes e frames úteis por prazo justificam o padrão por perfil
- Implementação — implementada, aceite pendente
- Evidência — Matriz de 20 comparações com orçamento idêntico em docs/22-rede.md.

### D06 · Reconectar com nova geração, retomada autenticada e snapshot dos dispositivos

- [ ] P1 · Core · em andamento
- Dependências — D02, C10
- Aceite — Interrupção de 10 s não duplica entrada, jogo ou sessão. Rota nova recalibra o estimador
- Implementação — implementada, aceite pendente
- Validação externa — Repetir com jogo e dispositivos ativos.
- Evidência — Duas gerações autenticadas após interrupção de 10 s em evidencias/m3/resume.json.

### D07 · Ativar perfis, histerese, ajuste dinâmico de qualidade e explicação das mudanças

- [ ] P1 · Produto · em andamento
- Dependências — D05, D06
- Aceite — Rede oscilante não causa troca constante. Configuração temporária não sobrescreve perfil salvo
- Implementação — implementada, aceite pendente
- Evidência — Histerese e atualização dinâmica de bitrate RAW1. Troca H.264 a 17,245 ms entre pacotes. Medições de três codecs e desvios em evidencias/m2/profile/cycle/rates.json.

### D08 · Medir botão até pixel, áudio e estabilidade em LAN e Wi-Fi

- [ ] P1 · QA · em andamento
- Dependências — D07
- Aceite — Publicar P50, P95, P99, margem de erro e resultados de oito horas por cenário de referência
- Implementação — coleta disponível, ensaio físico pendente
- Validação externa — Oito horas por cenário LAN e Wi-Fi com sensor externo.
- Evidência — Análise por ID, P50/P95/P99 com margens empíricas e limiares de amostragem. Quatro testes sintéticos em evidencias/m3/m3-field-test.log. Aguardando dados físicos.

## M4 · Desktop Windows completo

Candidato Windows com múltiplos fabricantes e dispositivos virtuais. Validar instalação limpa, perfis avançados e recuperação de tela com hardware físico.

### E01 · Criar captura de janela WGC e backends AMF, oneVPL/QSV e Media Foundation

- [ ] P1 · Host · em andamento
- Dependências — C11, D08
- Aceite — Testar caminhos em NVIDIA, Intel e AMD reais. Fallback informa custo e motivo
- Implementação — implementada, aceite pendente
- Validação externa — Comparar no hardware Intel e AMD.
- Evidência — Backend Media Foundation e diagnóstico de cópias e conversão, além de NVENC, AMF e QSV.

### E02 · Negociar HEVC, AV1, 10 bits, SDR e conversão HDR

- [ ] P1 · Vídeo · em andamento
- Dependências — E01, B03
- Aceite — Comparar cor, legibilidade e qualidade com bitrate fixo. Formato não suportado recua corretamente
- Implementação — implementada, aceite pendente
- Validação externa — Cena HDR com monitor compatível.
- Evidência — Negociação de formato, fallback H.264, HEVC 10 bits e conversão PQ para SDR.

### E03 · Implementar benchmark automático e cache por GPU, driver, tela, codec e resolução

- [ ] P1 · Vídeo · em andamento
- Dependências — E02, D07
- Aceite — Reprovar encoder que falha no P99 e invalidar cache ao trocar driver
- Implementação — implementada, aceite pendente
- Evidência — Seletor por P99 e cache por driver, tela e configuração em ferramentas/auto-encoder.py.

### E04 · Integrar monitor virtual, resolução, refresh, ultrawide e privacidade

- [ ] P1 · Dispositivos · em andamento
- Dependências — C11, D08
- Aceite — Falha induzida em cada etapa restaura saída física e respeita mudança manual do usuário
- Implementação — implementada, aceite pendente
- Validação externa — Validar modos e rollback em telas físicas e virtuais.
- Evidência — Reserva de saída por identidade, diário, restauração por processo auxiliar e cobertura visual opcional. Prévia em evidencias/m4/preview.json.

### E05 · Validar pacote de gamepad, microfone virtual, permissões e opção sem driver

- [ ] P1 · Dispositivos · em andamento
- Dependências — C08, C09, D08
- Aceite — Instalar e remover em máquina limpa, testar recusa e manter funções independentes
- Implementação — implementada, aceite pendente
- Validação externa — Instalação, remoção e recusa em máquina limpa.
- Evidência — Inventário e verificação de assinatura e hash em ferramentas/dispositivos.ps1.

### E06 · Suportar múltiplos gamepads, feedback, touchpad, caneta e sensores negociados

- [ ] P1 · Input · em andamento
- Dependências — E05
- Aceite — Quatro controles mantêm índices e vibração corretos após reconexão
- Implementação — implementada, aceite pendente
- Validação externa — Validar quatro controles, vibração e caneta físicos.
- Evidência — Quatro slots XInput, vibração, caneta e dois contatos no Windows. SDL3 opcional converte movimento e touchpad em mouse. Simulação em evidencias/m4/contacts.json.

### E07 · Implementar surround, canais por saída, AEC, ganho e redução de ruído opcionais

- [ ] P1 · Áudio · em andamento
- Dependências — C09, D05, D08
- Aceite — Verificar mapa por canal, downmix, Bluetooth e ausência de eco duplicado
- Implementação — implementada, aceite pendente
- Validação externa — Testar saídas 5.1, 7.1, Bluetooth e eco acústico.
- Evidência — Opus multistream, mapa de canais, redução estéreo, cancelamento adaptativo de eco, ganho e porta de ruído em desktop/src/mix.rs.

### E08 · Finalizar biblioteca, favoritos, overlay, perfis, mDNS, WOL e painel de permissões

- [ ] P1 · Desktop · em andamento
- Dependências — D07, E04
- Aceite — Fluxo completo por controle, teclado e mouse. Diagnóstico exportado sem conteúdo pessoal
- Implementação — implementada, aceite pendente
- Validação externa — Testar descoberta, despertar e controle em LAN.
- Evidência — GPUI com biblioteca, favoritos, voz, atalhos, WOL, DNS-SD e painel de permissões com revogação confirmada. Ver evidencias/m4/access.json.

### E09 · Executar matriz Windows e ensaios de 120/144 Hz, HDR, VRR e saída 4K nativa

- [ ] P1 · QA · em andamento
- Dependências — D08, E03, E06, E07, E08
- Aceite — Publicar lista exata de combinações aprovadas, limitações, impacto no jogo e rollback testado
- Implementação — coleta disponível, ensaio físico pendente
- Validação externa — Ensaiar tela 4K, VRR, HDR e restauração.
- Evidência — 12 de 18 combinações de encoder dentro do orçamento em evidencias/m4/matrix.json. A tela física não foi alterada.

## M5A · macOS

Host e cliente macOS. Validar as quatro combinações entre Windows e macOS.

### F04 · Portar GPUI e player com VideoToolbox, Metal, Core Audio e gamepad

- [ ] P1 · Apple · em andamento
- Dependências — C11, E09
- Aceite — Validar escala Retina, liberação de superfícies e troca de áudio em Apple Silicon
- Implementação — código preparado, compilação no Mac pendente
- Validação externa — Compilar em Apple Silicon e medir Retina, áudio e superfícies.
- Evidência — Player Metal, VideoToolbox, Core Audio, teclado e GameController em macos/MetalPlayer.mm e desktop/src/apple.rs. O ZIP de fontes inclui macos/validate.sh.

### F05 · Implementar host ScreenCaptureKit, VideoToolbox, permissões e assinatura

- [ ] P1 · Apple · em andamento
- Dependências — F04, D07
- Aceite — Revogar captura ou input durante sessão é detectado. Rodar com cliente de outro SO. Testar os quatro pares de host e cliente Windows/macOS
- Implementação — código preparado, compilação no Mac pendente
- Validação externa — Revogar permissões e combinar hosts e clientes nos dois sistemas.
- Evidência — ScreenCaptureKit, captura estéreo, Keychain, controle por PID, verificação de assinatura e roteiro em docs/24-macos.md.

## M7 · Web, internet e colaboração

Acesso rápido por navegador, rotas externas e produtividade. Validar conexão direta, controle autorizado e proteção das funções de compartilhamento.

### H01 · Implementar sinalização autenticada e gateway WebRTC sob demanda

- [ ] P1 · Web · em andamento
- Dependências — C11, A06, F05
- Aceite — Cliente H.264/Opus abre com QR temporário. Nenhum gateway ocioso na sessão exclusivamente nativa
- Implementação — implementada, aceite pendente
- Validação externa — Conectar por QR de outro dispositivo via HTTPS.
- Evidência — Servidor sob demanda com QR temporário. H.264 e Opus em Chrome e Edge. Ver evidencias/m7.

### H02 · Criar cliente HTML, CSS e TypeScript com DataChannels, gestos e tela cheia

- [ ] P1 · Web · em andamento
- Dependências — H01
- Aceite — Chrome, Firefox e Safari homologados por recurso, incluindo restrições de áudio e teclado
- Implementação — implementada, aceite pendente
- Validação externa — Validar Safari, gestos, áudio e tela cheia.
- Evidência — Chrome, Edge e Firefox passaram no cenário local. O WebKit disponível não ofereceu WebRTC.

### H03 · Adicionar IPv6, VPN, descoberta de rota direta, ICE/STUN e diagnóstico de NAT

- [ ] P1 · Rede · em andamento
- Dependências — H01, D06
- Aceite — Conexão em redes distintas e VPN, registrar rota sem expor segredos. Explicar quando relay for necessário
- Implementação — implementada, aceite pendente
- Validação externa — Verificar VPN, NAT e relay em redes distintas.
- Evidência — Consulta de rota IPv4 e IPv6, diagnóstico ICE, STUN, TURN opcional e política de relay. Ver docs/25-web.md. Relay TURN autenticado em loopback em evidencias/m7/lab-webrtc-30.json.

### H04 · Implementar clipboard e arquivos com limites, integridade, cancelamento e autorização

- [ ] P1 · Produto · em andamento
- Dependências — H02, D02
- Aceite — Negar destino inválido, revogar compartilhamento e manter jogo sob transferência concorrente
- Implementação — implementada, aceite pendente
- Validação externa — Verificar cadência com jogo em primeiro plano.
- Evidência — Envio de 3 MiB com SHA-256, revogação, cancelamento e reprodução simultânea em três navegadores.

### H05 · Adicionar observador e troca de cliente com concessão exclusiva de input

- [ ] P1 · Core · em andamento
- Dependências — D06, E04, F05
- Aceite — Um cliente perde controle antes do outro ganhar. Falha de handoff permite recuperar o anterior
- Implementação — implementada, aceite pendente
- Validação externa — Interromper e devolver a sessão em dois aparelhos.
- Evidência — Concessão exclusiva por sala web ou nativa. Recusa do observador, revogação e recuperação após falha em 1616 ms em evidencias/m7/room.json.

### H06 · Comparar WebRTC e via nativa no laboratório de rede e auditar dados expostos

- [ ] P1 · QA · em andamento
- Dependências — H03, H04, H05, D08
- Aceite — Relatório justifica manter ou consolidar transportes. Sem acesso externo não autorizado
- Implementação — comparação local executada, aceite pendente
- Validação externa — Repetir cena idêntica com sensor e rede controlada.
- Evidência — Cenários locais QUIC e WebRTC via TURN com e sem perda, ver docs/25-web.md. Medição física de entrada até fóton pendente.

## M6A · Android e iOS

Clientes móveis Android e iPhone. Homologar autonomia, latência e estabilidade nos dois sistemas.

### G01 · Gerar biblioteca Rust Android e Apple, modelos UniFFI quando úteis e ABI de superfícies

- [ ] P1 · Core · pendente
- Dependências — A03, C11, F05, H06
- Aceite — Teste de criação e destruição repetida sem callback após liberação nem crash na rotação

### G02 · Criar app Kotlin, catálogo, Compose, MediaCodec em SurfaceView, Oboe e microfone

- [ ] P1 · Android · pendente
- Dependências — G01
- Aceite — Conectar em aparelho real, testar decoder com e sem low latency e troca de superfície

### G03 · Adicionar toque relativo e absoluto, editor de controles, sensores e gamepad

- [ ] P1 · Android · pendente
- Dependências — G02, D07
- Aceite — Gesto simultâneo, headset, background, permissão negada e troca de Wi-Fi funcionam

### G05 · Criar app SwiftUI, ponte, VideoToolbox, Metal, áudio e microfone

- [ ] P1 · Apple · pendente
- Dependências — G01
- Aceite — Jogar em iPhone real com mudanças de orientação e interrupção de áudio

### G06 · Adicionar teclado, controles virtuais, Game Controller e retomada

- [ ] P1 · Apple · pendente
- Dependências — G05, D07
- Aceite — Testar multitouch, controle físico, chamada e reconexão sem vazamento de recursos

### G08 · Executar testes térmicos, de bateria e de input físico em Android e iOS

- [ ] P1 · QA · pendente
- Dependências — G03, G06, E06
- Aceite — Documentar por aparelho a taxa sustentada, ganho do modo econômico e sessão de oito horas

## M8 · Distribuição estável e suporte

Versão 1.0 para Windows, macOS, Android, iOS e web nos perfis homologados. Pacote reproduzível, recuperação testada e matriz de suporte pública por versão.

### I01 · Criar pacotes assinados, canais de teste, manifesto e validação de atualização

- [ ] P1 · Infra · pendente
- Dependências — C11, A05, H06, G08
- Aceite — Recusar pacote alterado, atualizar versão anterior e voltar após falha sem perder perfis

### I02 · Revisar identidade, rede, drivers, IPC, permissões, dependências e privacidade

- [ ] P1 · Segurança · pendente
- Dependências — H06, E05, I01
- Aceite — Sem achado bloqueador aberto e com inventário de redistribuição por artefato

### I03 · Executar matriz final, ensaio de 24 h por candidato e 72 h no desktop de referência

- [ ] P1 · QA · pendente
- Dependências — F05, E09, G08, H06, I01
- Aceite — Relatório identifica cada versão, configuração, consumo, falha e motivo de exclusão

### I04 · Preparar guia de instalação, recuperação, privacidade, controle, diagnóstico e notas

- [ ] P1 · Produto · pendente
- Dependências — I02, I03
- Aceite — Usuário novo instala, joga, revoga, exporta relatório e desinstala sem recorrer ao desenvolvedor

### I05 · Publicar por lotes após aprovação de release e monitorar regressões

- [ ] P1 · Infra · pendente
- Dependências — I04
- Aceite — Simulação de rollback aprovada, limites de pausa definidos e canal anterior recuperável

## M5B · Linux e Steam Deck

Completar a cobertura desktop após a versão 1.0. Homologar nove combinações desktop e repetir os testes de lançamento.

### F01 · Portar GPUI, player Vulkan, VA-API/NVDEC, áudio PipeWire e gamepad

- [ ] P1 · Linux · pendente
- Dependências — C11, I05
- Aceite — Rodar em X11 e Wayland com indicação de cópia ou importação DMA-BUF

### F02 · Implementar host PipeWire, seleção de tela, KMS/X11 opcionais e encode por GPU

- [ ] P1 · Linux · pendente
- Dependências — F01, D07
- Aceite — Negar portal e reiniciar compositor sem travar. Jogar em cliente Windows

### F03 · Preparar AppImage, testes de dependências e perfil Steam Deck

- [ ] P1 · Linux · pendente
- Dependências — F02
- Aceite — Instalar em distribuição limpa. Retomar pelo Gamescope sem teclado e medir consumo

### F06 · Executar interoperabilidade entre três hosts e três clientes desktop

- [ ] P1 · QA · pendente
- Dependências — F03, F05, E09
- Aceite — Relatório de nove combinações, fallback de codec, reconexão, instalação e desinstalação

## M6B · TVs e iPadOS

Entregar Android TV, Google TV, tvOS e homologar iPadOS. Validar cada dispositivo e repetir os testes de lançamento.

### G04 · Adaptar Android TV e Google TV com foco, QR e controle remoto

- [ ] P1 · TV · pendente
- Dependências — G03, F06
- Aceite — Iniciar e sair sem touch, validar gamepad Bluetooth e memória em TV de entrada. Medir temperatura, memória e input durante oito horas

### G07 · Adaptar foco, pareamento e gestos do controle para tvOS

- [ ] P1 · TV · pendente
- Dependências — G06, F06
- Aceite — Completar sessão na Apple TV com controle físico e saída de áudio correta. Medir temperatura, memória e input durante oito horas

### G09 · Homologar o cliente em iPadOS

- [ ] P1 · Apple · pendente
- Dependências — G06, F06
- Aceite — Validar orientação, áudio, teclado, multitouch, autonomia e sessão de oito horas em iPad real

## M9 · Expansões condicionadas

Adicionar combinações especializadas sem comprometer a versão estável. Promover cada extensão por métricas próprias e hardware disponível.

### J01 · Provar WebRTC, HEVC/H.264, controles e instalação em Samsung Tizen e LG webOS

- [ ] P2 · TV · pendente
- Dependências — H02, G04, G07, G09
- Aceite — Tabela por modelo e firmware decide web, SDK do fabricante ou dispositivo externo

### J02 · Avaliar Fire OS e Raspberry Pi ARM com V4L2/DRM onde disponível

- [ ] P2 · TV · pendente
- Dependências — G04, F03, G07, G09
- Aceite — Perfil de entrada sustentado em aparelho físico e sem dependência inesperada

### J03 · Adicionar relay TURN optativo, cotas e custos por sessão

- [ ] P2 · Rede · pendente
- Dependências — H06, I02, G04, G07, G09
- Aceite — Fallback sob NAT restritivo com rota visível, sem relay aberto e sem degradação das sessões LAN

### J04 · Provar 4:4:4, 240 Hz, 8K e backend D3D12VA alternativo

- [ ] P2 · Vídeo · pendente
- Dependências — E09, G04, G07, G09
- Aceite — Aceitar separadamente apenas com qualidade, estabilidade e ganho reproduzível. Reabrir HEVC 4K

### J05 · Adicionar streams independentes, isolamento de dispositivos e controle de admissão

- [ ] P2 · Core · pendente
- Dependências — H05, I03, G04, G07, G09
- Aceite — Sobrecarga de um cliente não prejudica os demais nem cruza áudio ou controle

### J06 · Avaliar sincronização opcional, integrações do catálogo e automações locais

- [ ] P2 · Produto · pendente
- Dependências — I04, G04, G07, G09
- Aceite — Preferências sincronizam sem chaves ou permissões e a sessão offline continua funcionando

### J07 · Avaliar adaptador GameStream legado somente se a estratégia de interoperabilidade justificar

- [ ] P2 · Arquitetura · pendente
- Dependências — H06, G04, G07, G09
- Aceite — Antes de implementar, registrar custo, limitações, licenças e matriz de clientes legados
