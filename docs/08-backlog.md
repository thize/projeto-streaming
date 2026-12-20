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
- Implementação — implementada, aceite pendente. O host confere o nome GDI e a identidade do monitor ao reabrir a captura, solicita o cursor e limita as tentativas após falhas. A rota passou no teste isolado do Mac. Falta validar DXGI e NVENC no Windows físico. O laboratório Windows opcional exporta uma faixa RGB do vídeo com PTS. O verificador compara as barras e a máscara do cursor antes e depois da mudança. Ensaios sintéticos e compilação cruzada passaram no Mac.
- Validação externa — Trocar modo físico durante duplicação DXGI e conferir cursor e cores.
- Evidência — DXGI por identidade. WGC sintética com reinício antes do primeiro quadro, verificação de sete cores e redimensionamento em evidencias/m2/resize/early/capture.json. Relatório de gerações via campo.ps1. evidencias/m2/capture-route-mac.json evidencias/local-mobile/validacao-115.json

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
- Implementação — A biblioteca do Mac envia o estado de até 24 aplicativos aos celulares. Abrir, retomar e encerrar exigem confirmação no Mac. Um aplicativo temporário real retomou o mesmo PID e encerrou normalmente. Um processo preexistente permaneceu protegido.
- Validação externa — Jogar, desconectar e retomar com o mesmo processo.
- Evidência — macos/test-library.sh, mobile/src/integration.rs e docs/28-validacao-local.md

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
- Evidência — Roteador virtual determinístico e UDP loopback. Três repetições por perfil com 2.400 pacotes, inclusive sob saturação. evidencias/m3/repeatability.json e evidencias/m3/resume-mac.json.

### D02 · Adicionar feedback de entrega, estimador de banda, pacing e prioridade por classe

- [ ] P1 · Rede · em andamento
- Dependências — D01
- Aceite — Upload limitado não bloqueia teclado, gamepad ou áudio e os bytes totais respeitam o teto
- Implementação — implementada, aceite pendente Em 12 sessões QUIC locais o teto de 4.500 kbps foi respeitado. Reduzir o alvo para 1.500 kbps melhorou o tempo sob restrição. Medições em docs/28-validacao-local.md.
- Validação externa — Repetir com jogo, voz e controle simultâneos sob congestionamento e medir bytes no roteador.
- Evidência — Regulação pelo total UDP de QUIC e cabeçalhos IP, com prioridade e reserva de áudio. Com teto de 4500 kbps, 3833 e 3955 kbps em evidencias/desktop/wire.json.

### D03 · Implementar NACK, retransmissão seletiva e atualização de referências

- [ ] P1 · Rede · em andamento
- Dependências — D02
- Aceite — Reenvios vencidos são evitados e pedidos repetidos não provocam rajada de keyframes
- Implementação — O receptor conta 35 ms desde a primeira evidência da lacuna e solicita até três reparos com intervalo mínimo de 10 ms. O transmissor descarta dados expirados e limita pedidos de quadro-chave. Falta medir sob condições físicas. Cada codificador direto recebe seus próprios pedidos de quadro-chave. Rajadas são agrupadas e o intervalo mínimo é de 500 ms.
- Evidência — Reenvio seletivo com prazo e IDR limitado. Testes desktop/src/policy.rs. evidencias/local-mobile/validacao-112.json

### D04 · Adicionar FEC Reed–Solomon adaptativo com limite de tempo e memória

- [ ] P1 · Rede · em andamento
- Dependências — D02
- Aceite — Reconstruir blocos recuperáveis, rejeitar paridade inválida e limitar custo em congestionamento
- Implementação — Até duas paridades por grupo, com nível mantido até completar o grupo. A recuperação rejeita preenchimento inválido e cruza as duas paridades quando resta uma lacuna. Duplicatas não reiniciam o trabalho de reparo.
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
- Implementação — implementada, aceite pendente QUIC em loopback retomou em uma nova geração após corte total de 10 segundos. O catálogo retomou o mesmo processo sintético. Ainda faltam entradas físicas, disputa, mudança de rota e uma partida real. A retomada manual usa o cadastro salvo. O Mac confere também o certificado anterior. O núcleo móvel sinaliza a queda após autenticação e separa esse evento de cancelamento e convite inválido.
- Validação externa — Repetir com jogo e dispositivos ativos.
- Evidência — evidencias/m3/resume-mac.json, evidencias/local-mobile/bridge-termination.json e docs/28-validacao-local.md

### D07 · Ativar perfis, histerese, ajuste dinâmico de qualidade e explicação das mudanças

- [ ] P1 · Produto · em andamento
- Dependências — D05, D06
- Aceite — Rede oscilante não causa troca constante. Configuração temporária não sobrescreve perfil salvo
- Implementação — implementada, aceite pendente. O Mac informa a meta e o motivo do ajuste por sessão. Silêncio acima de três segundos reinicia a medição e a contagem de amostras consecutivas. Testes cobrem oscilação, limites e recuperação.
- Evidência — Histerese e atualização dinâmica de bitrate RAW1. Troca H.264 a 17,245 ms entre pacotes. Medições de três codecs e desvios em evidencias/m2/profile/cycle/rates.json. evidencias/local-mobile/validacao-117.json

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
- Implementação — HEVC Main no iOS, iPadOS e Android. Comparação SDR a 4 Mbps em VideoToolbox. Faltam validações de AV1 e HDR físico.
- Validação externa — Cena HDR com monitor compatível.
- Evidência — Negociação de formato, retorno a H.264, HEVC 10 bits e conversão PQ para SDR. Comparação SDR e reprodução móvel em evidencias/local-mobile/fidelidade-sdr.json e codecs.json.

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
- Implementação — Biblioteca móvel com estado de execução, retorno de aprovação ou recusa e confirmação de encerramento. A sessão usa o mesmo alvo de controle ao abrir outro aplicativo.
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
- Implementação — Cliente AppKit, launcher GPUI, player Metal e VideoToolbox compilados em Apple Silicon. Reprodução sintética e controle local exercitados. A geometria do ponteiro e do vídeo foi verificada por leitura de pixels em 18 cenários Metal de 1× e 2×. O player aguarda o último comando da GPU e registra falhas e quadros substituídos. A janela do Mac oferece diagnóstico com prévia e exportação local de 20 cenários simulados. Os modos de acesso restringem os recursos enviados ao cliente. A reconexão local confere o certificado e o cadastro antes de reabrir o vídeo. O teste em IPv6 com fonte sintética e cofre temporário chegou ao Metal. O teclado distingue teclas físicas com o mesmo código remoto. O player libera os controles na pausa e separa uma troca de dispositivo de uma simples reordenação. Cobertura com periféricos simulados. O player VideoToolbox inicia pelo cabeçalho quando o codec já é conhecido. O Metal recebe uma solicitação de desenho ao chegar um quadro, com fila limitada a dois e expiração do anterior após 16,7 ms. O controle continua sendo consultado pelo relógio da tela. Ao mudar o tamanho da janela com a imagem parada, o player redesenha o último quadro e registra o redesenho separadamente. O cliente vincula os acessos temporários ao destino e permite limpar microfone, câmeras e texto antes de conectar.
- Validação externa — Validar input físico, áudio e escala Retina em outra máquina.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-113.json evidencias/local-mobile/validacao-118.json

### F05 · Implementar host ScreenCaptureKit, VideoToolbox, permissões e assinatura

- [ ] P1 · Apple · em andamento
- Dependências — F04, D07
- Aceite — Revogar captura ou input durante sessão é detectado. Rodar com cliente de outro SO. Testar os quatro pares de host e cliente Windows/macOS
- Implementação — Painel por monitor e aplicativo, até oito registros, senhas, câmera, biblioteca e voz. H.264 e HEVC de 8 e 10 bits com ajuste de taxa durante captura. O painel consulta permissões de tela e controle separadamente e orienta a recuperação pelo usuário. O perfil Rede limitada configura até 720p, 30 fps e alvo de 1,5 Mbps no painel. O painel detecta perda de captura e, no modo de controle, de Acessibilidade. As transições foram testadas com sinais simulados. O auxiliar libera comandos ao perder foco e impede que uma tecla mantida seja reativada até a soltura. Sessões para o mesmo processo aguardam o encerramento do auxiliar anterior. A biblioteca rejeita respostas atrasadas após renovação e preserva a identidade dos processos confirmados ao reconectar, inclusive com encerramento em andamento. O painel de salas verifica permissões a cada meio segundo e antes de transferir o controle. Revogação simulada interrompe o serviço e limpa a sala. O painel do Mac pede autorização por aparelho, começa em visualização e limita o controle ao aplicativo em execução. Pedidos vencem em 50 segundos e a revogação pede confirmação. O Mac invalida a lista de aparelhos quando falha a atualização. Uma alteração entre a seleção e a revogação exige nova confirmação. Se o serviço local não atender ao pedido de saída, o painel envia SIGTERM ao processo original após um segundo. O painel identifica a mudança de meta automática, o valor anterior e o motivo. A sessão direta anuncia a meta aos clientes compatíveis. O host verifica permissão, processo e canal ao confirmar o envio ou a cópia de texto. Uma confirmação antiga perde a validade quando a sessão muda.
- Validação externa — Validar Acessibilidade e revogação de permissões macOS, além dos quatro pares Windows e Mac.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-115.json evidencias/local-mobile/validacao-116.json evidencias/local-mobile/validacao-117.json evidencias/local-mobile/validacao-119.json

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
- Implementação — implementada, aceite pendente No convidado, a aba oculta pausa e esconde o vídeo, silencia a saída e bloqueia entradas até retomada explícita. Testado no Chrome, Firefox e WebKit.
- Validação externa — Validar Safari, gestos, áudio e tela cheia.
- Evidência — Chrome, Firefox e WebKit passaram diretamente e com TURN no Mac. Evidências em evidencias/local-mobile/*-direct47.json e *-relay48.json.

### H03 · Adicionar IPv6, VPN, descoberta de rota direta, ICE/STUN e diagnóstico de NAT

- [ ] P1 · Rede · em andamento
- Dependências — H01, D06
- Aceite — Conexão em redes distintas e VPN, registrar rota sem expor segredos. Explicar quando relay for necessário
- Implementação — IPv4 privado, IPv6 local, salas e pareamento nativos. ICE, STUN e TURN no navegador. Testes locais em evidencias/local-mobile/room-ipv6.json e isolated-ipv6.json.
- Validação externa — Verificar VPN, NAT e relay em redes distintas.
- Evidência — Consulta de rota IPv4 e IPv6, diagnóstico ICE, STUN, TURN opcional e política de relay. Ver docs/25-web.md. Relay TURN autenticado em loopback em evidencias/m7/lab-webrtc-30.json.

### H04 · Implementar clipboard e arquivos com limites, integridade, cancelamento e autorização

- [ ] P1 · Produto · em andamento
- Dependências — H02, D02
- Aceite — Negar destino inválido, revogar compartilhamento e manter jogo sob transferência concorrente
- Implementação — implementada, aceite pendente. Na sessão nativa, recusar texto mantém o vídeo ativo. O canal permanece aberto até a confirmação do último quadro. Mensagens consecutivas são entregues em ordem nos dois sentidos.
- Validação externa — Verificar cadência com jogo em primeiro plano.
- Evidência — Chrome, Firefox e WebKit em conexões diretas e via TURN local. Envio em ambos os sentidos, revogação durante envio, rejeição de blocos antigos e corrompidos, descarte de colagem tardia e cancelamento com vídeo simultâneo. Chrome também expirou um arquivo incompleto. Ver evidencias/local-mobile/web-109.json. evidencias/local-mobile/validacao-119.json

### H05 · Adicionar observador e troca de cliente com concessão exclusiva de input

- [ ] P1 · Core · em andamento
- Dependências — D06, E04, F05
- Aceite — Um cliente perde controle antes do outro ganhar. Falha de handoff permite recuperar o anterior
- Implementação — Painel de salas no Mac, dois a quatro vínculos, troca de controle e remoção individual. Teste local de retorno após falha em evidencias/local-mobile/room-lan.json. Durante a retirada, o painel bloqueia o controle para aquele registro. A sala fecha se o serviço não confirmar em cinco segundos. Na simulação com a CLI do Mac, uma falha de transferência devolveu o controle ao participante anterior em 1.662 ms.
- Validação externa — Interromper e devolver a sessão em dois aparelhos.
- Evidência — Concessão exclusiva por sala web ou nativa. Recusa do observador, revogação e recuperação após falha em 1616 ms em evidencias/m7/room.json. evidencias/local-mobile/validacao-116.json

### H06 · Comparar WebRTC e via nativa no laboratório de rede e auditar dados expostos

- [ ] P1 · QA · em andamento
- Dependências — H03, H04, H05, D08
- Aceite — Relatório justifica manter ou consolidar transportes. Sem acesso externo não autorizado
- Implementação — QUIC e WebRTC com TURN local comparados no Mac. Chrome, Firefox e WebKit passaram pelo fluxo de colaboração direto e com TURN.
- Validação externa — Comparar por sensor e validar Safari real e redes externas.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/.

## M6A · Android e iOS

Clientes móveis Android e iPhone. Homologar autonomia, latência e estabilidade nos dois sistemas.

### G01 · Gerar biblioteca Rust Android e Apple, modelos UniFFI quando úteis e ABI de superfícies

- [ ] P1 · Core · em andamento
- Dependências — A03, C11, F05, H06
- Aceite — Teste de criação e destruição repetida sem callback após liberação nem crash na rotação
- Implementação — Biblioteca Rust ARM64 para Android, iOS e simulador, ABI C e JNI. Testes de cancelamento e transporte. Teste em C no Mac com 500 sessões, cancelamento durante espera na rede, validação dos retornos e observação de chamadas tardias após o encerramento.
- Validação externa — Validar rotações, pressão de memória e destruição em aparelhos reais.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-118.json

### G02 · Criar app Kotlin, catálogo, Compose, MediaCodec em SurfaceView, Oboe e microfone

- [ ] P1 · Android · em andamento
- Dependências — G01
- Aceite — Conectar em aparelho real, testar decoder com e sem low latency e troca de superfície
- Implementação — Cliente Kotlin com ajustes em Compose, SurfaceView, MediaCodec, Oboe, AudioTrack de reserva, AudioRecord, Keystore, prévia de câmera, texto, catálogo, senha, Wake-on-LAN e opção de importar ajustes. A reprodução preserva a sessão ao recriar a superfície, solicita baixa latência quando disponível e limita a fila pela idade e quantidade de quadros. O acesso manual descarta o convite ao cancelar. Perfis locais por computador registrado com favorito, nome, som e ponteiro. Pausa local, tratamento de foco de áudio, retomada manual depois de desconectar fones e fila de vídeo limitada a 8 MiB. O formulário bloqueia senhas com espaços ou fora do intervalo ASCII aceito pelo host. O emulador retomou uma sessão registrada após segundo plano e descartou a sugestão na saída, na dispensa e após revogação. A lista diferencia aplicativos já abertos daqueles que o Stream pode pedir para fechar. A instrumentação do emulador cobre cancelamento, recusa, fechamento e host antigo. O emulador utilizou o canal QUIC da biblioteca em duas sessões, confirmou abertura e retomada e recusou o segundo aplicativo. O host sem biblioteca gerou indicação de indisponibilidade. O Android sincroniza a revogação de sensores e a liberação da sessão na ponte JNI. O painel mostra duração ativa, FPS e pico térmico. O relatório opcional é exportado pelo seletor de arquivos do Android. O Android oferece aprovação por IP, senha opcional e convite recolhido. A troca de modo limpa as credenciais. O cadastro e a conexão por convite passaram no emulador. O Android preserva um quadro-chave com menos de 250 ms e suas dependências se couberem na fila. O painel discrimina descartes à espera de quadro-chave e resgates. Ao sair para segundo plano, o app limpa o diálogo e as opções temporárias. O diagnóstico separa a taxa recebida da meta de vídeo informada pelo computador e exibe o motivo da mudança. A revisão de texto no Android é vinculada à sessão e à mensagem exibida. Uma nova mensagem exige nova revisão. É possível desativar a troca localmente até reconectar. A tela inicial resume os acessos da próxima conexão. Se houver algum, o cliente pede confirmação com o IP e a lista de recursos. Senha de visualização e retomada descartam esses acessos.
- Validação externa — Validar aparelho físico, baixa latência ligada e desligada, troca de superfície, áudio e microfone. Repetir a reprodução sob carga.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-112.json evidencias/local-mobile/validacao-113.json evidencias/local-mobile/validacao-115.json evidencias/local-mobile/validacao-116.json evidencias/local-mobile/validacao-117.json evidencias/local-mobile/validacao-118.json evidencias/local-mobile/validacao-119.json

### G03 · Adicionar toque relativo e absoluto, editor de controles, sensores e gamepad

- [ ] P1 · Android · em andamento
- Dependências — G02, D07
- Aceite — Gesto simultâneo, headset, background, permissão negada e troca de Wi-Fi funcionam
- Implementação — Touchpad, toque direto, editor de ordem, giroscópio, gatilhos de teclado e eixos de controle. Sensores físicos ainda não validados. Teclas físicas e na tela combinam pressões independentes. Desconectar um dispositivo libera as entradas dele. Testes unitários cobrem repetição, aliases e desconexão. Pausar libera botões e teclas e impede envio de comandos até a retomada. Eixos analógicos de controles distintos são combinados com velocidade limitada. Ao perder foco, a sessão limpa toques e comandos. A ponte descarta amostras pendentes de sensores revogados, sem interromper texto e comandos autorizados.
- Validação externa — Conferir gestos simultâneos, headset, controle, sensores, segundo plano, permissão negada e troca de Wi-Fi no aparelho.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-112.json evidencias/local-mobile/validacao-118.json

### G05 · Criar app SwiftUI, ponte, VideoToolbox, Metal, áudio e microfone

- [ ] P1 · Apple · em andamento
- Dependências — G01
- Aceite — Jogar em iPhone real com mudanças de orientação e interrupção de áudio
- Implementação — SwiftUI, Metal, VideoToolbox, Opus em TS e datagramas, interrupção e retomada, câmera, texto, catálogo, senha, Chaves e Wake-on-LAN. Testes com áudio real decodificado no simulador e saída silenciada. O cartão de conexão usa o favorito e permite personalizar o nome, o som e o ponteiro por computador. O Metal evita reapresentar o mesmo quadro quando a área de vídeo não mudou. Mac e iOS compartilham a validação de credenciais. XCUITest cobre o bloqueio de uma senha com espaço no fim. A transferência de ajustes tem prévia e opção de desfazer. A ordem personalizada foi verificada durante uma sessão após reiniciar o cliente. A retomada exige o cadastro salvo e exclui convites e senhas. Câmera, microfone, biblioteca e texto ficam desligados ao reconectar. O catálogo diferencia abrir, retomar e solicitar o encerramento. O cliente recusa respostas com índices inválidos e descarta a opção de encerrar após atualização inconsistente. A biblioteca usa autorizações por sessão. O simulador abriu um aplicativo sintético, perdeu acesso na reconexão sem permissão e o retomou após nova autorização. Acesso indisponível, lista vazia e atraso na entrega possuem mensagens distintas. A interrupção de áudio revoga o microfone separadamente da câmera. A sessão ignora aprovações tardias após a revogação. Ajustes de autonomia permitem medir uma sessão e salvar ou descartar o relatório. O monitoramento da bateria e o bloqueio automático são restaurados ao final. O iOS distingue registro ausente de Chaves indisponíveis. Para um computador conhecido sem chave, exige esquecer o registro local antes de fazer novo pedido. Se a gravação nas Chaves terminar antes do cancelamento, o iOS mantém o computador visível para remoção. O menu de contexto agora também oferece Esquecer. O diagnóstico distingue registro ilegível de bloqueio das Chaves. O diagnóstico distingue taxa recebida e meta de vídeo do computador. O teste de controles confere o valor e o motivo no simulador compacto. O iOS exige nova revisão para copiar uma mensagem substituída. Pausa e perda de foco invalidam o editor. É possível desativar a troca localmente até reconectar. A tela inicial resume os acessos da próxima conexão. Se houver algum, o cliente pede confirmação com o IP e a lista de recursos. Senha de visualização e retomada descartam esses acessos.
- Validação externa — Jogar no iPhone físico e testar áudio, interrupções, aquecimento e orientação.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-112.json evidencias/local-mobile/validacao-113.json evidencias/local-mobile/validacao-115.json evidencias/local-mobile/validacao-116.json evidencias/local-mobile/validacao-117.json evidencias/local-mobile/validacao-118.json evidencias/local-mobile/validacao-119.json

### G06 · Adicionar teclado, controles virtuais, Game Controller e retomada

- [ ] P1 · Apple · em andamento
- Dependências — G05, D07
- Aceite — Testar multitouch, controle físico, chamada e reconexão sem vazamento de recursos
- Implementação — Controles reordenáveis, altura ajustável, teclado, Game Controller, giroscópio e reconexão manual. Interrupção da captura em segundo plano. Controles independentes com cancelamento, modo de tela cheia e retorno à barra da sessão. XCUITest no iPhone SE cobre orientação, controles e saída com notificação ao host. Pausa local em ambas as orientações, proteção da imagem ao ficar inativo e bloqueio de entradas físicas mantidas até a liberação. Suporte ao direcional do controle. O controle ativo permanece estável ao mudar a ordem dos dispositivos. Teclado e gamepad têm bloqueios independentes. A troca de controle exige soltar os botões que já estavam pressionados. No modo touchpad, um toque clica com o botão esquerdo, dois dedos acionam o direito e uma pressão longa inicia o arraste. XCUITest verificou os eventos locais em sessão sintética no iPhone SE. A pausa revoga ambos os sensores. Reconectar o áudio após a retirada do dispositivo requer ação manual. A retomada no iOS consulta as Chaves antes de iniciar o transporte e encerra as permissões temporárias da sessão anterior. No iOS, a retomada preserva o atalho após nova interrupção de transporte recuperável. Passar ao segundo plano encerra a entrada manual e descarta permissões da próxima sessão. No toque direto, o arraste começa somente dentro do vídeo. Ao sair, o cliente solta o botão e exige um novo toque.
- Validação externa — Conferir multitoque, chamadas, acessórios e retorno do segundo plano em aparelho real.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-112.json evidencias/local-mobile/validacao-115.json evidencias/local-mobile/validacao-116.json

### G08 · Executar testes térmicos, de bateria e de input físico em Android e iOS

- [ ] P1 · QA · em andamento
- Dependências — G03, G06, E06
- Aceite — Documentar por aparelho a taxa sustentada, ganho do modo econômico e sessão de oito horas
- Implementação — Indicadores locais de latência, bitrate e estado térmico. No Android também há consulta de bateria. No iOS, limite automático de apresentação de 60, 30 ou 15 fps conforme estado térmico e economia, média de submissões ao Metal, duração e bateria no diagnóstico. Limite de 30 fps verificado no simulador. No Android, apresentação limitada a 30 fps por economia ou alerta térmico severo e 15 fps em estado crítico. A simulação de 60 fps mede separadamente descartes da fila e quadros omitidos pelo limite. Os clientes oferecem medição opcional em memória e exportação CSV com perfil, tempo, quadros, bateria, estado térmico, carga, interrupções e brilho. O analisador local compara os perfis e informa lacunas e dados ausentes. A validação física continua pendente. O Android emulado exportou cinco leituras em 107,593 segundos com 3.104 quadros. Esta amostra curta não comprova autonomia. O resumo do iOS calcula a taxa de quadros distintos concluídos pelo Metal e identifica falhas de amostragem.
- Validação externa — Medir oito horas por aparelho e comparar bateria e temperatura nos perfis automático e econômico.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-113.json evidencias/local-mobile/validacao-115.json evidencias/local-mobile/validacao-118.json

## M8 · Distribuição estável e suporte

Versão 1.0 para Windows, macOS, Android, iOS e web nos perfis homologados. Pacote reproduzível, recuperação testada e matriz de suporte pública por versão.

### I01 · Criar pacotes assinados, canais de teste, manifesto e validação de atualização

- [ ] P1 · Infra · em andamento
- Dependências — C11, A05, H06, G08
- Aceite — Recusar pacote alterado, atualizar versão anterior e voltar após falha sem perder perfis
- Implementação — Pacotes locais com manifesto e inventário. Atualização local do Mac com manifesto Ed25519 por canal, validação de versão e recuperação testada em pasta isolada. Builds Release ARM64 sem assinatura para iOS e Android, com verificação de integridade e alinhamento das bibliotecas do APK e AAB. O instalador local do Mac troca as versões de forma atômica. Interrupções forçadas antes e depois da troca mantiveram uma versão válida e o perfil.
- Validação externa — Faltam chaves oficiais, assinatura de distribuição, notarização e validação das atualizações nos outros sistemas.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-112.json

### I02 · Revisar identidade, rede, drivers, IPC, permissões, dependências e privacidade

- [ ] P1 · Segurança · em andamento
- Dependências — H06, E05, I01
- Aceite — Sem achado bloqueador aberto e com inventário de redistribuição por artefato
- Implementação — Inventário local das árvores Rust por alvo e bibliotecas nativas, verificação de assinatura e ensaios de recusa e revogação. O Mac exige consentimento separado para controle em cada novo registro. No iOS, cancelar a conexão impede a gravação tardia da chave. As duas plataformas móveis limitam gravações de registro a uma por tentativa e descartam permissões antigas. No Mac, a retirada tem prazo de confirmação e não encerra uma sessão substituta.
- Validação externa — Revisar licenças de redistribuição, dependências nativas, credenciais, permissões e drivers antes da publicação.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-115.json evidencias/local-mobile/validacao-116.json

### I03 · Executar matriz final, ensaio de 24 h por candidato e 72 h no desktop de referência

- [ ] P1 · QA · em andamento
- Dependências — F05, E09, G08, H06, I01
- Aceite — Relatório identifica cada versão, configuração, consumo, falha e motivo de exclusão
- Implementação — Ensaios sintéticos de 120 segundos e matriz de testes no Mac, simuladores Apple, emulador Android e navegadores. O ensaio de 24 h anterior expirou aos 6.703 s de transmissão. O coletor passou a registrar intervalos de amostragem e carga, separar falhas e impedir duas execuções no mesmo diretório. O relatório de ensaio distingue resultados parciais e finais, calcula percentis de RTT e aponta lacunas de amostragem.
- Validação externa — Faltam matriz física e estabilidade de 24 e 72 horas.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-117.json

### I04 · Preparar guia de instalação, recuperação, privacidade, controle, diagnóstico e notas

- [ ] P1 · Produto · em andamento
- Dependências — I02, I03
- Aceite — Usuário novo instala, joga, revoga, exporta relatório e desinstala sem recorrer ao desenvolvedor
- Implementação — Guia de desenvolvimento, privacidade, permissões e recuperação manual em docs/27-mobile.md. Guia de instalação, primeira partida, revogação, relatório e desinstalação em docs/30-guia-rapido.md.
- Validação externa — Validar instalação limpa e recuperação por versão em cada sistema.
- Evidência — macos/distribute.sh, docs/27-mobile.md e docs/28-validacao-local.md.

### I05 · Publicar por lotes após aprovação de release e monitorar regressões

- [ ] P1 · Infra · em andamento
- Dependências — I04
- Aceite — Simulação de rollback aprovada, limites de pausa definidos e canal anterior recuperável
- Implementação — Restauração por ID com verificação de integridade, cópia da versão atual e reversão automática em caso de falha. Critérios de pausa definidos.
- Validação externa — Aguardar aprovação de release, assinatura de distribuição, canal anterior e ensaio por lote.
- Evidência — macos/test-update.py e docs/28-validacao-local.md.

## M5B · Linux e Steam Deck

Completar a cobertura desktop após a versão 1.0. Homologar nove combinações desktop e repetir os testes de lançamento.

### F01 · Portar GPUI, player Vulkan, VA-API/NVDEC, áudio PipeWire e gamepad

- [ ] P1 · Linux · em andamento
- Dependências — C11, I05
- Aceite — Rodar em X11 e Wayland com indicação de cópia ou importação DMA-BUF
- Implementação — CLI Linux ARM64 compilada e executada na máquina virtual. Decodificação H.264 e Opus via FFmpeg. Seleção VA-API e CUDA e integração com Secret Service implementadas. Player opcional SDL3/Vulkan com cópia pela CPU, leitura de pixels e reprodução QUIC em X11 com Lavapipe.
- Validação externa — Validar GPUI, áudio, controles, Wayland e GPU física. Falta importação DMA-BUF.
- Evidência — docs/29-linux.md, linux/test-on-mac.sh e evidencias/local-mobile/linux-arm64.json.

### F02 · Implementar host PipeWire, seleção de tela, KMS/X11 opcionais e encode por GPU

- [ ] P1 · Linux · em andamento
- Dependências — F01, D07
- Aceite — Negar portal e reiniciar compositor sem travar. Jogar em cliente Windows
- Implementação — Seletor de monitor ou janela via XDG Desktop Portal e PipeWire, sem persistência. Modo X11 local e opções VA-API e NVENC. Falha sem portal verificada em Linux.
- Validação externa — Validar seleção e revogação no compositor, reconexão e aceleração por GPU.
- Evidência — docs/29-linux.md, linux/test-on-mac.sh e evidencias/local-mobile/linux-arm64.json.

### F03 · Preparar AppImage, testes de dependências e perfil Steam Deck

- [ ] P1 · Linux · em andamento
- Dependências — F02
- Aceite — Instalar em distribuição limpa. Retomar pelo Gamescope sem teclado e medir consumo
- Implementação — AppImage da CLI ARM64 montado e executado em Debian virtualizado, sem FUSE. Receita gráfica, verificação de dependências e perfil SteamOS.
- Validação externa — Validar o pacote gráfico em distribuição limpa e no Steam Deck.
- Evidência — docs/29-linux.md, linux/test-on-mac.sh e evidencias/local-mobile/linux-arm64.json.

### F06 · Executar interoperabilidade entre três hosts e três clientes desktop

- [ ] P1 · QA · em andamento
- Dependências — F03, F05, E09
- Aceite — Relatório de nove combinações, fallback de codec, reconexão, instalação e desinstalação
- Implementação — Mac para Mac em loopback. Linux ARM64 em loopback e comunicação Mac para Linux e Linux para Mac por virtio, com H.264 e Opus. Compilação cruzada do núcleo para Windows GNU.
- Validação externa — Executar a matriz em três sistemas físicos com conexões entre máquinas.
- Evidência — docs/29-linux.md, linux/test-on-mac.sh e evidencias/local-mobile/linux-arm64.json.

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

- [ ] P1 · Apple · em andamento
- Dependências — G06, F06
- Aceite — Validar orientação, áudio, teclado, multitouch, autonomia e sessão de oito horas em iPad real
- Implementação — Cliente universal no simulador iPad Pro de 13 polegadas com vídeo, áudio, interrupção simulada, troca de rota, retomada e revogação independente. XCUITest cobre inclusão manual, senha, rotação, ajustes e persistência do perfil no simulador. O teste em sala IPv6 também verifica comandos concluídos pelo Metal. O iPad simulado decodificou 480 quadros por sessão em H.264 sobre IPv6 e HEVC sobre IPv4, com pausa e retomada.
- Validação externa — Validar iPad físico, multitarefa e acessórios.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-112.json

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

- [ ] P2 · Rede · em andamento
- Dependências — H06, I02, G04, G07, G09
- Aceite — Fallback sob NAT restritivo com rota visível, sem relay aberto e sem degradação das sessões LAN
- Implementação — Medição de consumo TURN, limite agregado e custo estimado por sessão no navegador. Cota e encerramento automático testados com Chrome, Firefox e WebKit no relay local.
- Validação externa — Validar a troca de rota sob NAT restritivo e comparar com os registros do provedor.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/.

### J04 · Provar 4:4:4, 240 Hz, 8K e backend D3D12VA alternativo

- [ ] P2 · Vídeo · em andamento
- Dependências — E09, G04, G07, G09
- Aceite — Aceitar separadamente apenas com qualidade, estabilidade e ganho reproduzível. Reabrir HEVC 4K
- Implementação — Amostras curtas de HEVC 4K e 8K, 720p a 240 fps e Main 10 no VideoToolbox. O pedido 4:4:4 resultou em 4:2:0. Em H.264 gerado por libx264, o decodificador do Mac entregou o plano de cor 4:4:4 em resolução integral ao Metal. A estabilidade e o ganho físico continuam sem aceite.
- Validação externa — Validar tela e latência reais, codec 4:4:4 e D3D12VA em equipamento compatível.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. macos/test-chroma.py e evidencias/local-mobile/validacao-113.json

### J05 · Adicionar streams independentes, isolamento de dispositivos e controle de admissão

- [ ] P2 · Core · em andamento
- Dependências — H05, I03, G04, G07, G09
- Aceite — Sobrecarga de um cliente não prejudica os demais nem cruza áudio ou controle
- Implementação — Sala compartilhada com controle exclusivo e clientes móveis. O painel do Mac oferece sala compartilhada ou fontes independentes por um único endereço, com reserva de banda para até quatro aparelhos. Vídeo e áudio sintéticos distintos validados com um cliente suspenso. A captura simultânea de dois apps foi recusada pelo macOS.
- Validação externa — Validar fontes de vídeo e áudio distintas com dispositivos físicos.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/.

### J06 · Avaliar sincronização opcional, integrações do catálogo e automações locais

- [ ] P2 · Produto · em andamento
- Dependências — I04, G04, G07, G09
- Aceite — Preferências sincronizam sem chaves ou permissões e a sessão offline continua funcionando
- Implementação — Transferência manual de preferências com formato fechado entre clientes móveis, biblioteca autorizada e inicialização local com confirmação. Prévia e desfazer no iOS. O teste cruzou 20.160 códigos nas duas direções entre Swift e Kotlin. O iPhone simulado retomou os controles importados em uma sessão QUIC local. O Android manteve os ajustes após reinício e recusou códigos inválidos sem mudar permissões.
- Validação externa — Testar a transferência entre aparelhos físicos e a abertura de aplicativos autorizados.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/.

### J07 · Avaliar adaptador GameStream legado somente se a estratégia de interoperabilidade justificar

- [ ] P2 · Arquitetura · em andamento
- Dependências — H06, G04, G07, G09
- Aceite — Antes de implementar, registrar custo, limitações, licenças e matriz de clientes legados
- Implementação — Decisão de manter o protocolo independente. Avaliação do adaptador e critérios de reabertura no relatório de validação.
- Validação externa — Reavaliar apenas se surgir um requisito de interoperabilidade legado.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/.
