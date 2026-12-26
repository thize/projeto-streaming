# 08 · Backlog executável

[Índice](../README.md) · [Painel](../roadmap.html) · [Roadmap](07-roadmap.md)

Gerado a partir de [planejamento.json](../planejamento.json). Para atualizar, edite o JSON e execute `node ferramentas/gerar.mjs`. O campo status aceita pendente, em andamento, bloqueada ou concluída. Use reason para impedimento e evidence para a evidência de entrega. A conclusão exige pré-requisitos concluídos.

| Escopo | Tarefas | Implementação | Validação local | Homologação real |
| --- | ---: | ---: | ---: | ---: |
| Meta sem TV | 70 | 65 / 70 (92,9%) | 70 / 70 (100%) | 17 / 70 (24,3%) |
| Roadmap completo (com TV) | 74 | 68 / 74 (91,9%) | 73 / 74 (98,6%) | 17 / 74 (23%) |

**Podem avançar agora** — C05.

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

- [x] P0 · Host · concluída
- Dependências — C01, B02
- Aceite — Exibir padrão de teste correto com cursor e recuperar a duplicação após mudança de modo
- Implementação — validada no Windows (DXGI Desktop Duplication + conversão GPU NV12 + NVENC RAW1). O host revalida nome GDI e identidade da saída após reinício, preserva índice DXGI/rota e exibe cursor sem duplicação. Nota: revalidar em monitor físico externo quando disponível.
- Validação local — DXGI A->B->A real no Windows (2880x1800@60 -> 2160x1350@60 -> 2880x1800@60): reinício com route=0 preservado, gap_ms=623,594 e 592,307, erro RGB máx 2/1/2 de 255, cursor único em 7/7 barras nas 3 fases (máscaras 14x18 B=90 W=72 e 17x23 B=128 W=61), encoded=2636 == presented=2630 + superseded=6, lost=0. Nota: \\.\DISPLAY5 é SudoMaker Virtual Display Adapter (única saída ativa no host).
- Validação externa — Revalidar opcionalmente em painel físico dedicado (neste host a única saída ativa foi SudoMaker Virtual Display Adapter).
- Evidência — evidencias/m2/c03-windows-dxgi.json (m2-dxgi.py --visual exit=0, 21/21 faixas RGB, RTX 4070 SUPER driver 621.47, SudoMaker Virtual Display Adapter \\.\DISPLAY5). stream.exe=662a0536..., capture.exe=496bf5a2..., stream_video.dll=9e063a28...

### C04 · Integrar NVENC de baixo atraso, bitrate manual, frame de recuperação e telemetria

- [x] P0 · Vídeo · concluída
- Dependências — C03
- Aceite — Produzir H.264 reproduzível sem B-frames e medir captura até pacote sob carga
- Implementação — validada no Windows com carga D3D11 (NVENC H.264 sem B-frames, IDR forçado, bitrate dinâmico/reopen e telemetria captura->pacote).
- Validação local — 5/5 execuções sob carga D3D11 (motion.exe + capture.exe h264_nvenc 60 fps CBR 8000->4500->8000 kbps + IDR): 0 B-frames via ffprobe, mediana P50=1,613 ms, P95=4,285 ms, P99=4,89 ms. Corrigido throttle WGC (~45 fps -> 59+ fps) com folga max_framerate=2x em media.rs/m2-capture.py e timeBeginPeriod(1) em capture.cpp: TEST_PROFILE=cycle 708 quadros (CBR exato 6000/4500/3000 kbps, encode P50/P95/P99=1,38/2,07/4,47 ms, erro RGB máx 5); m2-profile static 708, reopen 709 e dynamic 709 quadros.
- Validação externa — Medir impacto de FPS em jogo AAA real (1% lows) em comparação ao jogo sem streaming.
- Evidência — evidencias/m2/c04-gpu-load.json (5/5 rodadas + warmup sob carga D3D11 motion.exe, RTX 4070 SUPER P0 2505 MHz ~29 W, total_bframes=0, captura->pacote mediana P50=1,613 ms / P95=4,285 ms / P99=4,89 ms) e evidencias/m2/capture.json. evidencias/m2/profile/cycle/capture.json evidencias/m2/profile/summary.json

### C05 · Transportar vídeo RTP protegido em LAN com MTU, sequência, fragmentação e reagrupar por prazo

- [ ] P0 · Rede · em andamento
- Dependências — A06, C02, C04, B03
- Aceite — Dois PCs mantêm vídeo por 30 min. Reordenação, duplicatas e wrap não corrompem sessão
- Implementação — implementada, aceite pendente
- Validação local — QUIC/RTP1 em loopback Windows validado via validar.ps1, wire-test.py (3911 kbps <= 4500) e m3-repair.py (4/4 modos com lost=0, wrap/reordenação/duplicatas).
- Validação externa — Dois PCs em LAN por 30 min.
- Evidência — evidencias/m2/rtp.json, evidencias/m3/repair-windows.json e docs/31-validacao-windows.md.

### C06 · Adicionar loopback WASAPI, Opus de 5 ms, stream independente e sincronização

- [ ] P0 · Áudio · em andamento
- Dependências — C02, B04, C05
- Aceite — Áudio permanece durante perda temporária de vídeo e troca de dispositivo
- Implementação — implementada, aceite pendente
- Validação local — Windows player-audio.py (audio_frames=297696, underruns=0, overflow=0, silent_frames=0) e m1-av.py (15/15 pulsos, 2 trocas Realtek<->CABLE Input, delta 14,7..29,7 ms).
- Validação externa — Trocar saída durante perda de vídeo em LAN.
- Evidência — evidencias/m1/av/report.json e docs/31-validacao-windows.md.

### C07 · Implementar mouse relativo cumulativo, cursor absoluto, teclado, foco e escape local

- [ ] P0 · Input · em andamento
- Dependências — C02, C05
- Aceite — Simular perda, duplicata e desconexão. Nenhuma tecla presa e deslocamento total correto
- Implementação — implementada, aceite pendente
- Validação local — Testes unitários Rust de perda/duplicatas/reordenação/blur/watchdog (125/125 offline) + m4-input.py (simulated, 2 contatos, soltura independente, 3 snapshots de perda de foco).
- Validação externa — Verificar foco, precisão e soltura no jogo.
- Evidência — evidencias/desktop/input-tests.log, docs/31-validacao-windows.md e testes em engine/desktop.

### C08 · Conectar gamepad físico a dispositivo virtual compatível já disponível no host

- [ ] P0 · Input · em andamento
- Dependências — C07
- Aceite — Partida reconhece botões e analógicos. Remoção e reconexão não deixam dispositivos órfãos
- Implementação — implementada, aceite pendente
- Validação local — ViGEmBus real no Windows (stream.exe pad-test 4): pad=0..3, xinput=0..3, feedback=true nos 4 controles, released=4 e zero dispositivos PnP órfãos. Primeira tentativa registrou erro transitório win error: 483 em ViGEm ready.
- Validação externa — Remover e conectar controles físicos durante partida.
- Evidência — evidencias/m4/vigem-pad-test.json e docs/31-validacao-windows.md.

### C09 · Implementar captura mono, mute, indicador, permissão e endpoint de retorno no host

- [ ] P0 · Áudio · em andamento
- Dependências — C06
- Aceite — App de voz recebe fala e observa silêncio imediato ao mutar ou revogar. Testar endpoint com nome ambíguo
- Implementação — implementada, aceite pendente
- Validação local — VB-Audio Virtual Cable real no Windows: stream.exe audio-test em CABLE Input (5/5 pulsos, underruns=0) + loopback contínuo 440 Hz CABLE Input->Output (RMS 61,93 -> 10.282,06, SNR 44,4 dB -> 32,28 após parada) e detecção de 2 endpoints VB-Audio ambíguos.
- Validação externa — Validar no aplicativo de voz.
- Evidência — evidencias/m2/mic-cable-windows.json e docs/31-validacao-windows.md.

### C10 · Criar catálogo mínimo de jogos e desktop com iniciar, retomar e sair

- [ ] P0 · Produto · em andamento
- Dependências — B05, C02, C07
- Aceite — Iniciar, desconectar, retornar ao mesmo processo e fechar somente com autorização
- Implementação — Catálogo autorizado EXT1 LIBRARY (STREAM_LIBRARY=1 + STREAM_CATALOG_FILE) implementado no host Windows (agent.rs, extras.rs, net.rs, nearby.rs) e agora exposto no launcher GPUI Windows (devices.rs: validação, adição de .exe, toggle e options acoplados; launcher.rs: client_library, correção do pipe de stdin em launch() e tira inline Abrir/Retomar/Encerrar) e em visualização somente leitura owner-only no servidor web (web.rs op="catalog"). Biblioteca do Mac continua validada.
- Validação local — Testes QUIC Rust host_catalog_schema_cap_and_no_path_leak e host_catalog_quic_launch_reconnect_resume_protect_and_close passaram no Windows, mais testes unitários GPUI (catalog_options_require_both_vars_and_valid_file e client_catalog_parses_and_rejects_invalid_frames), web extras-test.mjs (Chrome e Edge sem vazamento de caminhos) e macos/test-library.sh.
- Validação externa — Jogar, desconectar e retomar com o mesmo processo.
- Evidência — macos/test-library.sh, mobile/src/integration.rs, evidencias/m7/clipboard-windows.json e docs/31-validacao-windows.md.

### C11 · Executar partida em dois PCs, interromper rede e serviço e comparar baseline local

- [ ] P0 · QA · em andamento
- Dependências — A05, B06, C08, C09, C10
- Aceite — Anexar vídeo de validação ou traço, relatório por etapa e lista de limitações sem perda de estado
- Implementação — coleta disponível, ensaio físico pendente
- Validação local — m2-field-test.py (campo.ps1 RAW1 loopback com scene.exe) passou no Windows com delivered=3060, lost=0, late=0. Soak local de 180 s (NVENC+FEC) entregou 130.185 blocos com lost=0 e RSS estável (271,92..272,42 MiB).
- Validação externa — Partida em dois PCs com interrupção e comparação local.
- Evidência — evidencias/m2/field.json, evidencias/windows/soak-180s.json e docs/31-validacao-windows.md.

## M3 · Qualidade de rede e estabilidade

Beta LAN e perfil para redes variáveis. Selecionar política de recuperação com medições pareadas. Evitar regressões em LAN ideal.

### D01 · Preparar roteador de teste isolado com perfis repetíveis de RTT, jitter, banda e perda

- [ ] P1 · QA · em andamento
- Dependências — C11
- Aceite — Mesmo perfil e seed reproduzem as condições dentro da tolerância registrada
- Implementação — implementada, aceite pendente
- Validação local — m3-repeatability.py executado no Windows: 2.400 pacotes x 3 repetições em ideal, limitado, interrupcao_curta e saturation com tolerância de 1 ns (relógio virtual).
- Evidência — evidencias/m3/repeatability.json e docs/31-validacao-windows.md.

### D02 · Adicionar feedback de entrega, estimador de banda, pacing e prioridade por classe

- [ ] P1 · Rede · em andamento
- Dependências — D01
- Aceite — Upload limitado não bloqueia teclado, gamepad ou áudio e os bytes totais respeitam o teto
- Implementação — QUIC BBR initial_window=512 KiB, AckFrequency 5 ms, descoberta MTU até 1360 bytes e micro-pacing temporal de 1 ms em quadros grandes (>=32 shards) em desktop/src/net.rs.
- Validação local — wire-test.py revalidado no Windows: teto de 4.500 kbps respeitado em ambos os modos (reliable=3.774 kbps, rtp=3.911 kbps, lost=0).
- Validação externa — Repetir com jogo, voz e controle simultâneos sob congestionamento e medir bytes no roteador.
- Evidência — evidencias/desktop/wire.json e docs/31-validacao-windows.md.

### D03 · Implementar NACK, retransmissão seletiva e atualização de referências

- [ ] P1 · Rede · em andamento
- Dependências — D02
- Aceite — Reenvios vencidos são evitados e pedidos repetidos não provocam rajada de keyframes
- Implementação — RFI (KIND_RFI_REQ + nvEncInvalidateRefFrames) com fallback IDR e Periodic Intra-Refresh no modo Jogo.
- Validação local — m3-repair.py revalidado no Windows (4/4 modos FEC/NACK com lost=0, RTX recuperou 45 quedas via 45 NACKs) + testes Rust de prazo e limite de IDR.
- Evidência — evidencias/m3/repair-windows.json e desktop/src/policy.rs.

### D04 · Adicionar FEC Reed–Solomon adaptativo com limite de tempo e memória

- [ ] P1 · Rede · em andamento
- Dependências — D02
- Aceite — Reconstruir blocos recuperáveis, rejeitar paridade inválida e limitar custo em congestionamento
- Implementação — RS-FEC Cauchy SIMD (AVX2 + SSSE3 + NEON) com interleaving round-robin multi-bloco, FEC base dinâmico (6/8/10/12% por 4:4:4/RTT) e contagem de perda por quadros em janela móvel de ~5 s no HUD.
- Validação local — m3-repair.py no Windows (FEC=1: 42 recuperados + 3 NACKs, lost=0; FEC=2: 42 recuperados + 3 NACKs, lost=0) + 10 testes unitários GF(256)/CRC em engine/src/packet.rs.
- Evidência — evidencias/m3/repair-windows.json e engine/src/packet.rs.

### D05 · Comparar sem reparo, FEC, RTX e híbrido com a mesma banda total

- [ ] P1 · Rede · em andamento
- Dependências — D03, D04
- Aceite — Curvas de qualidade, bytes e frames úteis por prazo justificam o padrão por perfil
- Implementação — implementada, aceite pendente
- Validação local — Matriz de 20 comparações determinísticas de orçamento idêntico (docs/22-rede.md) + validar.ps1 Windows (limpo/rtx/hibrido todos lost=0).
- Evidência — docs/22-rede.md, evidencias/m3/matrix.json e docs/31-validacao-windows.md.

### D06 · Reconectar com nova geração, retomada autenticada e snapshot dos dispositivos

- [ ] P1 · Core · em andamento
- Dependências — D02, C10
- Aceite — Interrupção de 10 s não duplica entrada, jogo ou sessão. Rota nova recalibra o estimador
- Implementação — implementada, aceite pendente QUIC em loopback retomou em uma nova geração após corte total de 10 segundos. O catálogo retomou o mesmo processo sintético. Ainda faltam entradas físicas, disputa, mudança de rota e uma partida real. A retomada manual usa o cadastro salvo. O Mac confere também o certificado anterior. O núcleo móvel sinaliza a queda após autenticação e separa esse evento de cancelamento e convite inválido.
- Validação local — m3-router.py revalidado no Windows com blecaute total de 10 s: retomou em geração 0->1, primeiro datagrama grande em 1,509 s, delivered=3.767, lost=0.
- Validação externa — Repetir com jogo e dispositivos ativos.
- Evidência — evidencias/m3/resume-mac.json, evidencias/local-mobile/bridge-termination.json e docs/31-validacao-windows.md.

### D07 · Ativar perfis, histerese, ajuste dinâmico de qualidade e explicação das mudanças

- [ ] P1 · Produto · em andamento
- Dependências — D05, D06
- Aceite — Rede oscilante não causa troca constante. Configuração temporária não sobrescreve perfil salvo
- Implementação — implementada, aceite pendente. O Mac informa a meta e o motivo do ajuste por sessão. Silêncio acima de três segundos reinicia a medição e a contagem de amostras consecutivas. Testes cobrem oscilação, limites e recuperação.
- Validação local — Testes unitários Rust de histerese/silêncio (adaptive.rs, policy.rs), m2-capture TEST_PROFILE=cycle (708 quadros, 5 trocas dynamic/reopen exatas 6000/4500/3000 kbps, erro RGB máx 5), m2-profile (static 708, reopen 709, dynamic 709 quadros) e testes Mac de meta e motivo.
- Evidência — evidencias/m2/profile/cycle/rates.json, evidencias/local-mobile/validacao-117.json e docs/31-validacao-windows.md. evidencias/m2/profile/summary.json evidencias/m2/profile/cycle/capture.json

### D08 · Medir botão até pixel, áudio e estabilidade em LAN e Wi-Fi

- [ ] P1 · QA · em andamento
- Dependências — D07
- Aceite — Publicar P50, P95, P99, margem de erro e resultados de oito horas por cenário de referência
- Implementação — coleta disponível, ensaio físico pendente
- Validação local — Benchmark real ao vivo Mac M5 <-> Windows RTX 4070 SUPER (Tailscale ~58 ms RTT) publicado em benchmark.html e evidencias/benchmark/live_after.json (2880x1800@60: 2,68 ms host / 3,78 ms cli; 1080@120: 1,27 ms host / 1,67 ms cli).
- Validação externa — Oito horas por cenário LAN e Wi-Fi com sensor externo.
- Evidência — evidencias/m3/m3-field-test.log e docs/31-validacao-windows.md.

## M4 · Desktop Windows completo

Candidato Windows com múltiplos fabricantes e dispositivos virtuais. Validar instalação limpa, perfis avançados e recuperação de tela com hardware físico.

### E01 · Criar captura de janela WGC e backends AMF, oneVPL/QSV e Media Foundation

- [ ] P1 · Host · em andamento
- Dependências — C11, D08
- Aceite — Testar caminhos em NVIDIA, Intel e AMD reais. Fallback informa custo e motivo
- Implementação — implementada, aceite pendente
- Validação local — stream.exe probe no Windows (RTX 4070 SUPER): libx264, h264_nvenc, hevc_nvenc, av1_nvenc e h264_mf OK; AMF/QSV/hevc_mf/av1_mf corretamente reportados indisponíveis neste hardware. WGC (gfxcapture) validado em m2-capture.py.
- Validação externa — Comparar no hardware Intel e AMD.
- Evidência — runs/encoders.json, evidencias/m2/c04-gpu-load.json e docs/31-validacao-windows.md.

### E02 · Negociar HEVC, AV1, 10 bits, SDR e conversão HDR

- [ ] P1 · Vídeo · em andamento
- Dependências — E01, B03
- Aceite — Comparar cor, legibilidade e qualidade com bitrate fixo. Formato não suportado recua corretamente
- Implementação — NVENC 12.2 nativo com HEVC Main/RExt 4:4:4 real, AV1, HDR/Main10 e caminho EDR/HDR10 no MetalPlayer; falta validação E2E ao vivo em monitor HDR10 e AV1.
- Validação local — Sonda Windows RTX 4070 SUPER (4 Mbps SDR 1080p60 + D3D11VA): H.264 8-bit 38,94 dB, HEVC Main 38,63 dB, HEVC Main10 P010 38,64 dB, AV1 8-bit 31,91 dB, AV1 10-bit 31,95 dB; PQ HDR e conversão PQ->SDR (hable) OK. Mac rodada 122: SDR 4 Mbps VideoToolbox H.264 48,85 dB, HEVC Main 50,04 dB, Main10 49,99 dB.
- Validação externa — Cena HDR com monitor compatível.
- Evidência — evidencias/m4/codecs-d3d12va-windows.json, evidencias/local-mobile/fidelidade-sdr.json e docs/31-validacao-windows.md. evidencias/local-mobile/validacao-mac-rodada122.json

### E03 · Implementar benchmark automático e cache por GPU, driver, tela, codec e resolução

- [ ] P1 · Vídeo · em andamento
- Dependências — E02, D07
- Aceite — Reprovar encoder que falha no P99 e invalidar cache ao trocar driver
- Implementação — implementada, aceite pendente
- Validação local — auto-encoder.py revalidado no Windows (1920x1080@60 h264): selecionou h264_nvenc (p99=6,39 ms <= 16,67 ms) e reutilizou exatamente o mesmo hash de cache 652b3c61... na segunda execução.
- Evidência — evidencias/m4/auto-encoder-windows.json e docs/31-validacao-windows.md.

### E04 · Integrar monitor virtual, resolução, refresh, ultrawide e privacidade

- [ ] P1 · Dispositivos · em andamento
- Dependências — C11, D08
- Aceite — Falha induzida em cada etapa restaura saída física e respeita mudança manual do usuário
- Implementação — Monitor virtual Windows dinâmico via SudoVDA (fallback ParsecVDD) com GUID por cliente e encerramento limpo; validado em vdisplay-test e smoke E2E Mac <-> Windows.
- Validação local — E04 display-worker testado em \\.\DISPLAY5 (2880x1800@60 -> 2160x1350@60 -> EOF abrupto -> restauração automática 2880x1800@60, exit=0), m4-cover.py (close_ms=8,6, eof_ms=111,7) e teste unitário GPUI display_mode_autoresolves_key_and_cover_excludes_captured.
- Validação externa — Validar modos e rollback em telas físicas e virtuais.
- Evidência — evidencias/m4/display-rollback-windows.json, evidencias/m4/preview.json e docs/31-validacao-windows.md.

### E05 · Validar pacote de gamepad, microfone virtual, permissões e opção sem driver

- [ ] P1 · Dispositivos · em andamento
- Dependências — C08, C09, D08
- Aceite — Instalar e remover em máquina limpa, testar recusa e manter funções independentes
- Implementação — implementada, aceite pendente
- Validação local — ferramentas/dispositivos.ps1 confirmou ViGEmBus e VB-CABLE. Preparar.ps1 atualizado com Get-Sha256Hex (.NET), guarda de PSModulePath e reconhecimento de SudoMaker Virtual Display Adapter (sem confundir MonitorRegistrado com MttVDD), validado em Windows PowerShell 5.1 e PowerShell 7 (dist/local e ZIP limpo). OBS Virtual Camera validada ponta a ponta real (QUIC EXT1 kind 8 -> OBSVirtualCamVideo -> DirectShow OBS 33.0.3 -> FFmpeg 9.1 dshow: 15 publicados, 5 lidos, max_rgb_error=4/255, trava exclusiva e liberação limpa).
- Validação externa — Instalação, remoção e recusa em máquina limpa.
- Evidência — evidencias/m4/dispositivos-windows.json, evidencias/m4/obs-vcam-windows.json e docs/31-validacao-windows.md. evidencias/m4/obs-vcam-e2e-windows.json

### E06 · Suportar múltiplos gamepads, feedback, touchpad, caneta e sensores negociados

- [ ] P1 · Input · em andamento
- Dependências — E05
- Aceite — Quatro controles mantêm índices e vibração corretos após reconexão
- Implementação — implementada, aceite pendente
- Validação local — ViGEmBus 4 slots reais (pad=0..3, feedback=true, released=4, 0 órfãos após erro transitório 483 na 1ª tentativa), m4-input.py (2 contatos, giroscópio simulado, 3 snapshots de perda de foco), FFI Android (JNI/Kotlin + JUnit), FFI Swift iOS/iPadOS (stream_gamepad, evento 25 GCDeviceHaptics/CoreHaptics limitado a 500 ms, stream_key_scancode e gamepad virtual testados em unitários e XCUITest) e Gamepad API + vibrationActuator validados em Chrome (Windows/macOS) e Edge.
- Validação externa — Validar quatro controles, vibração e caneta físicos.
- Evidência — evidencias/m4/vigem-pad-test.json, evidencias/m4/contacts.json, evidencias/local-mobile/validacao-mac-rodada123.json e docs/31-validacao-windows.md.

### E07 · Implementar surround, canais por saída, AEC, ganho e redução de ruído opcionais

- [ ] P1 · Áudio · em andamento
- Dependências — C09, D05, D08
- Aceite — Verificar mapa por canal, downmix, Bluetooth e ausência de eco duplicado
- Implementação — implementada, aceite pendente
- Validação local — Testes unitários Rust de mapa de canais Opus multistream 5.1/7.1, downmix estéreo e cancelamento adaptativo de eco sintético (desktop/src/mix.rs) + roteamento real VB-CABLE (44,4 dB SNR, underruns=0).
- Validação externa — Testar saídas 5.1, 7.1, Bluetooth e eco acústico.
- Evidência — evidencias/m2/mic-cable-windows.json, desktop/src/mix.rs e docs/31-validacao-windows.md.

### E08 · Finalizar biblioteca, favoritos, overlay, perfis, mDNS, WOL e painel de permissões

- [ ] P1 · Desktop · em andamento
- Dependências — D07, E04
- Aceite — Fluxo completo por controle, teclado e mouse. Diagnóstico exportado sem conteúdo pessoal
- Implementação — Descoberta LAN + Tailscale (UDP 4344), permissões por cliente, tela cheia Ctrl+Alt+Shift+X, overlay de saúde em janela móvel e clipboard rico bidirecional (texto, PNG e arquivos <= 3,9 MB via EXT1 kind 32).
- Validação local — m4-access.py passou no launcher.exe recompilado (metadata_only, cancelamento e revogação). design/ux/validar.cjs (1280/360) e design/visual/check.cjs (0..9) passaram no Chrome Windows. 13/13 testes unitários do launcher (incluindo convidado SPAKE2, catálogo, display/cortina e clear_grants).
- Validação externa — Testar descoberta, despertar e controle em LAN.
- Evidência — evidencias/m4/access.json e docs/31-validacao-windows.md.

### E09 · Executar matriz Windows e ensaios de 120/144 Hz, HDR, VRR e saída 4K nativa

- [ ] P1 · QA · em andamento
- Dependências — D08, E03, E06, E07, E08
- Aceite — Publicar lista exata de combinações aprovadas, limitações, impacto no jogo e rollback testado
- Implementação — coleta disponível, ensaio físico pendente
- Validação local — m4-matrix.py reexecutado em máquina ociosa na RTX 4070 SUPER (9/18 dentro do orçamento: 1080p60/120 todos os codecs, 1080p144 HEVC/AV1 e 4K60 AV1; 1080p144 H.264 p99=7,137 ms, 4K60 H.264/HEVC p99=17,522/19,563 ms e 4K120/144 reprovados). Sem alteração física de HDR/VRR.
- Validação externa — Ensaiar tela 4K, VRR, HDR e restauração.
- Evidência — evidencias/m4/matrix.json e docs/31-validacao-windows.md.

## M5A · macOS

Host e cliente macOS. Validar as quatro combinações entre Windows e macOS.

### F04 · Portar GPUI e player com VideoToolbox, Metal, Core Audio e gamepad

- [ ] P1 · Apple · em andamento
- Dependências — C11, E09
- Aceite — Validar escala Retina, liberação de superfícies e troca de áudio em Apple Silicon
- Implementação — Cliente AppKit, launcher GPUI, player Metal e VideoToolbox compilados em Apple Silicon. Reprodução sintética e controle local exercitados. A geometria do ponteiro e do vídeo foi verificada por leitura de pixels em 18 cenários Metal de 1× e 2×. O player aguarda o último comando da GPU e registra falhas e quadros substituídos. A janela do Mac oferece diagnóstico com prévia e exportação local de 20 cenários simulados. Os modos de acesso restringem os recursos enviados ao cliente. A reconexão local confere o certificado e o cadastro antes de reabrir o vídeo. O teste em IPv6 com fonte sintética e cofre temporário chegou ao Metal. O teclado distingue teclas físicas com o mesmo código remoto. O player libera os controles na pausa e separa uma troca de dispositivo de uma simples reordenação. Cobertura com periféricos simulados. O player VideoToolbox inicia pelo cabeçalho quando o codec já é conhecido. O Metal recebe uma solicitação de desenho ao chegar um quadro, com fila limitada a dois e expiração do anterior após 16,7 ms. O controle continua sendo consultado pelo relógio da tela. Ao mudar o tamanho da janela com a imagem parada, o player redesenha o último quadro e registra o redesenho separadamente. O cliente vincula os acessos temporários ao destino e permite limpar microfone, câmeras e texto antes de conectar.
- Validação local — Cliente nativo macOS Metal/VideoToolbox com AvccBufferPool, memchr Annex-B, MTLLoadActionDontCare, StageStats e assinatura local persistente (Stream Local Signing); validado em test-metal.py, test-reconnect.py e E2E Tailscale.
- Validação externa — Validar input físico, áudio e escala Retina em outra máquina.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-113.json evidencias/local-mobile/validacao-118.json evidencias/local-mobile/validacao-mac-rodada122.json

### F05 · Implementar host ScreenCaptureKit, VideoToolbox, permissões e assinatura

- [ ] P1 · Apple · em andamento
- Dependências — F04, D07
- Aceite — Revogar captura ou input durante sessão é detectado. Rodar com cliente de outro SO. Testar os quatro pares de host e cliente Windows/macOS
- Implementação — Host macOS com ScreenCaptureKit, CGVirtualDisplay nativo, controle de desktop inteiro (STREAM_GAME_PID=0, teclado Set 1 + scroll via CGEvent) e clipboard rico (EXT1 kind 32); falta homologação ao vivo Windows -> macOS.
- Validação local — Rodadas 122–123 no Apple M5: cargo fmt/clippy -D warnings/test (122/122 OK), macos/validate.sh exit 0 (RTP1 3.154 / confiável 3.146 blocos, lost=0), assinatura Apple Development (codesign --verify --deep --strict OK), update.swift 15 falhas injetadas OK, instalar/restaurar/reinstalar em ~/Applications/Stream.app OK e update sandbox Ed25519 OK. Sem Developer ID/notarização e TCC de ~/Applications/Stream.app segue false (aguardando ativação humana e interop Windows <-> Mac).
- Validação externa — Validar Acessibilidade e revogação de permissões macOS, além dos quatro pares Windows e Mac.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-115.json evidencias/local-mobile/validacao-116.json evidencias/local-mobile/validacao-117.json evidencias/local-mobile/validacao-119.json evidencias/local-mobile/validacao-mac-rodada122.json evidencias/local-mobile/validacao-mac-rodada123.json

## M7 · Web, internet e colaboração

Acesso rápido por navegador, rotas externas e produtividade. Validar conexão direta, controle autorizado e proteção das funções de compartilhamento.

### H01 · Implementar sinalização autenticada e gateway WebRTC sob demanda

- [ ] P1 · Web · em andamento
- Dependências — C11, A06, F05
- Aceite — Cliente H.264/Opus abre com QR temporário. Nenhum gateway ocioso na sessão exclusivamente nativa
- Implementação — implementada, aceite pendente
- Validação local — stream.exe web (PROFILE=release) validado em Chrome e Edge no Windows: requisição sem auth 401, QR/link temporário de 2 min, replay recusado e encerramento sem gateway ocioso.
- Validação externa — Conectar por QR de outro dispositivo via HTTPS.
- Evidência — evidencias/m7/ e docs/31-validacao-windows.md.

### H02 · Criar cliente HTML, CSS e TypeScript com DataChannels, gestos e tela cheia

- [ ] P1 · Web · em andamento
- Dependências — H01
- Aceite — Chrome, Firefox e Safari homologados por recurso, incluindo restrições de áudio e teclado
- Implementação — implementada, aceite pendente No convidado, a aba oculta pausa e esconde o vídeo, silencia a saída e bloqueia entradas até retomada explícita. Testado no Chrome, Firefox e WebKit. Cliente Web (web/app.ts) agora inclui Gamepad API + vibrationActuator (neutralização em blur/hidden/revogação/saída), câmera/microfone opt-in (getUserMedia apenas sob clique explícito, com parada imediata dos tracks) e visualização somente leitura de catálogo fora de #peers.
- Validação local — Chrome e Edge (msedge) no Windows passaram 18/18 browser-test.mjs, 7/7 input-test.mjs, 19/19 browser-turn.py e 11/11 extras-test.mjs (zero erros, zero requisições externas); no macOS (rodada 123, PROFILE=release, web/built/app.js determinístico 2c4d2e51...), Chrome passou 11/11 extras-test.mjs, 18/18 browser-test.mjs, 7/7 input-test.mjs e 19/19 browser-turn.py (7.045 datagramas TURN). Safari real 27.2 segue bloqueado (Permitir Automação Remota desativado).
- Validação externa — Validar Safari, gestos, áudio e tela cheia.
- Evidência — evidencias/local-mobile/validacao-mac-rodada123.json e docs/31-validacao-windows.md.

### H03 · Adicionar IPv6, VPN, descoberta de rota direta, ICE/STUN e diagnóstico de NAT

- [ ] P1 · Rede · em andamento
- Dependências — H01, D06
- Aceite — Conexão em redes distintas e VPN, registrar rota sem expor segredos. Explicar quando relay for necessário
- Implementação — IPv4 privado, IPv6 local, salas e pareamento nativos. ICE, STUN e TURN no navegador. Testes locais em evidencias/local-mobile/room-ipv6.json e isolated-ipv6.json.
- Validação local — browser-turn.py (relay TURN local autenticado em loopback) passou 19/19 etapas em Chrome (10.108 datagramas) e Edge (10.048 datagramas) no Windows, além de IPv6 local no Mac.
- Validação externa — Verificar VPN, NAT e relay em redes distintas.
- Evidência — evidencias/m7/lab-webrtc-30.json, evidencias/local-mobile/room-ipv6.json e docs/31-validacao-windows.md.

### H04 · Implementar clipboard e arquivos com limites, integridade, cancelamento e autorização

- [ ] P1 · Produto · em andamento
- Dependências — H02, D02
- Aceite — Negar destino inválido, revogar compartilhamento e manter jogo sob transferência concorrente
- Implementação — implementada, aceite pendente. Na sessão nativa, recusar texto mantém o vídeo ativo. O canal permanece aberto até a confirmação do último quadro. Mensagens consecutivas são entregues em ordem nos dois sentidos.
- Validação local — WebRTC Chrome e Edge no Windows passaram texto, transferência SHA-256 3 MiB, revogação em voo, rejeição de nomes reservados/corrompidos e cancelamento. Testes Rust EXT1 Windows validaram texto UTF-8 até 16 KiB e rejeição de excesso/nulo.
- Validação externa — Verificar cadência com jogo em primeiro plano.
- Evidência — evidencias/m7/clipboard-windows.json, evidencias/local-mobile/web-109.json e docs/31-validacao-windows.md.

### H05 · Adicionar observador e troca de cliente com concessão exclusiva de input

- [ ] P1 · Core · em andamento
- Dependências — D06, E04, F05
- Aceite — Um cliente perde controle antes do outro ganhar. Falha de handoff permite recuperar o anterior
- Implementação — Painel de salas no Mac, dois a quatro vínculos, troca de controle e remoção individual. Teste local de retorno após falha em evidencias/local-mobile/room-lan.json. Durante a retirada, o painel bloqueia o controle para aquele registro. A sala fecha se o serviço não confirmar em cinco segundos. Na simulação com a CLI do Mac, uma falha de transferência devolveu o controle ao participante anterior em 1.662 ms.
- Validação local — m7-room.py revalidado no Windows: concessão exclusiva, recusa do observador, revogação ao vivo e recuperação de falha de handoff em 1.605 ms (lost=0).
- Validação externa — Interromper e devolver a sessão em dois aparelhos.
- Evidência — evidencias/m7/room.json, evidencias/local-mobile/validacao-116.json e docs/31-validacao-windows.md.

### H06 · Comparar WebRTC e via nativa no laboratório de rede e auditar dados expostos

- [ ] P1 · QA · em andamento
- Dependências — H03, H04, H05, D08
- Aceite — Relatório justifica manter ou consolidar transportes. Sem acesso externo não autorizado
- Implementação — QUIC e WebRTC com TURN local comparados no Mac. Chrome, Firefox e WebKit passaram pelo fluxo de colaboração direto e com TURN. ferramentas/latencia.py mede, com a mesma cena e a mesma rede simulada, quanto cada quadro demora da tela de origem à tela do cliente pela via nativa e pelo WebRTC. A decisão é manter os dois transportes.
- Validação local — Comparações locais QUIC vs WebRTC com TURN no Mac e validação direta+TURN em Chrome e Edge no Windows. Tela a tela em rede simulada, mediana: 7,7 ms na via nativa e 46,4 ms no WebRTC sem atraso nem perda, 37,5 e 83,9 ms com 60 ms de ida e volta e 3% de perda. Falta sensor físico e Safari real.
- Validação externa — Comparar por sensor e validar Safari real e redes externas.
- Evidência — docs/28-validacao-local.md, docs/31-validacao-windows.md e evidencias/local-mobile/, docs/25-web.md, ferramentas/latencia.py e evidencias/transportes/tela-a-tela.json.

## M6A · Android e iOS

Clientes móveis Android e iPhone. Homologar autonomia, latência e estabilidade nos dois sistemas.

### G01 · Gerar biblioteca Rust Android e Apple, modelos UniFFI quando úteis e ABI de superfícies

- [ ] P1 · Core · em andamento
- Dependências — A03, C11, F05, H06
- Aceite — Teste de criação e destruição repetida sem callback após liberação nem crash na rotação
- Implementação — Biblioteca Rust ARM64 para Android, iOS e simulador, ABI C e JNI. Testes de cancelamento e transporte. Teste em C no Mac com 500 sessões, cancelamento durante espera na rede, validação dos retornos e observação de chamadas tardias após o encerramento.
- Validação local — No Mac, 18 sessões da interface C cobriram cancelamento antes, durante e depois da conexão, inclusive com uma chamada de vídeo em andamento. Nenhuma chamada chegou após a liberação.
- Validação externa — Validar rotações, pressão de memória e destruição em aparelhos reais.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-118.json

### G02 · Criar app Kotlin, catálogo, Compose, MediaCodec em SurfaceView, Oboe e microfone

- [ ] P1 · Android · em andamento
- Dependências — G01
- Aceite — Conectar em aparelho real, testar decoder com e sem low latency e troca de superfície
- Implementação — Cliente Kotlin com ajustes em Compose, SurfaceView, MediaCodec, Oboe, AudioTrack de reserva, AudioRecord, Keystore, prévia de câmera, texto, catálogo, senha, Wake-on-LAN e opção de importar ajustes. A reprodução preserva a sessão ao recriar a superfície, solicita baixa latência quando disponível e limita a fila pela idade e quantidade de quadros. O acesso manual descarta o convite ao cancelar. Perfis locais por computador registrado com favorito, nome, som e ponteiro. Pausa local, tratamento de foco de áudio, retomada manual depois de desconectar fones e fila de vídeo limitada a 8 MiB. O formulário bloqueia senhas com espaços ou fora do intervalo ASCII aceito pelo host. O emulador retomou uma sessão registrada após segundo plano e descartou a sugestão na saída, na dispensa e após revogação. A lista diferencia aplicativos já abertos daqueles que o Stream pode pedir para fechar. A instrumentação do emulador cobre cancelamento, recusa, fechamento e host antigo. O emulador utilizou o canal QUIC da biblioteca em duas sessões, confirmou abertura e retomada e recusou o segundo aplicativo. O host sem biblioteca gerou indicação de indisponibilidade. O Android sincroniza a revogação de sensores e a liberação da sessão na ponte JNI. O painel mostra duração ativa, FPS e pico térmico. O relatório opcional é exportado pelo seletor de arquivos do Android. O Android oferece aprovação por IP, senha opcional e convite recolhido. A troca de modo limpa as credenciais. O cadastro e a conexão por convite passaram no emulador. O Android preserva um quadro-chave com menos de 250 ms e suas dependências se couberem na fila. O painel discrimina descartes à espera de quadro-chave e resgates. Ao sair para segundo plano, o app limpa o diálogo e as opções temporárias. O diagnóstico separa a taxa recebida da meta de vídeo informada pelo computador e exibe o motivo da mudança. A revisão de texto no Android é vinculada à sessão e à mensagem exibida. Uma nova mensagem exige nova revisão. É possível desativar a troca localmente até reconectar. A tela inicial resume os acessos da próxima conexão. Se houver algum, o cliente pede confirmação com o IP e a lista de recursos. Senha de visualização e retomada descartam esses acessos.
- Validação local — Emulador Mac (rodada 120): 300/300 quadros em quatro sessões estabilizadas. Build Android (arm64-v8a, armeabi-v7a e x86_64) no Windows atualizado com JNI de stream_gamepad/evento 25, stream_key_scancode e stream_camera_virtual: 164/164 testes JUnit debug, 0 erros e 0 avisos de lint em código Kotlin (9 avisos de versão em build.gradle.kts), APKs debug e release sem assinatura comercial gerados.
- Validação externa — Validar aparelho físico, baixa latência ligada e desligada, troca de superfície, áudio e microfone. Repetir a reprodução sob carga.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-112.json evidencias/local-mobile/validacao-113.json evidencias/local-mobile/validacao-115.json evidencias/local-mobile/validacao-116.json evidencias/local-mobile/validacao-117.json evidencias/local-mobile/validacao-118.json evidencias/local-mobile/validacao-119.json docs/31-validacao-windows.md

### G03 · Adicionar toque relativo e absoluto, editor de controles, sensores e gamepad

- [ ] P1 · Android · em andamento
- Dependências — G02, D07
- Aceite — Gesto simultâneo, headset, background, permissão negada e troca de Wi-Fi funcionam
- Implementação — Touchpad, toque direto, editor de ordem, giroscópio, gatilhos de teclado e eixos de controle. Sensores físicos ainda não validados. Teclas físicas e na tela combinam pressões independentes. Desconectar um dispositivo libera as entradas dele. Testes unitários cobrem repetição, aliases e desconexão. Pausar libera botões e teclas e impede envio de comandos até a retomada. Eixos analógicos de controles distintos são combinados com velocidade limitada. Ao perder foco, a sessão limpa toques e comandos. A ponte descarta amostras pendentes de sensores revogados, sem interromper texto e comandos autorizados. APIs FFI aditivas stream_gamepad (envio + evento 25 rumble/vibração), stream_key_scancode (teclado físico Set 1 sem duplicar WASD/Space/E/F) e stream_camera_virtual (JPEG 640x360 sob consentimento/revogação CAMERA além da prévia 160x90) expostas em bridge.c e ligadas em Worker.kt, Preview.kt e MainActivity.kt (incluindo GamepadBridge.kt, ScancodeMap.kt, VirtualCameraFrame.kt e faixa virtual opcional Controle).
- Validação local — 164/164 testes JUnit Android passaram no Windows (incluindo GamepadBridgeTest, ScancodeMapTest e VirtualCameraFrameTest), 0 avisos de lint Kotlin, além dos testes prévios de touchpad/foco no emulador Mac.
- Validação externa — Conferir gestos simultâneos, headset, controle, sensores, segundo plano, permissão negada e troca de Wi-Fi no aparelho.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-112.json evidencias/local-mobile/validacao-118.json docs/31-validacao-windows.md

### G05 · Criar app SwiftUI, ponte, VideoToolbox, Metal, áudio e microfone

- [ ] P1 · Apple · em andamento
- Dependências — G01
- Aceite — Jogar em iPhone real com mudanças de orientação e interrupção de áudio
- Implementação — SwiftUI, Metal, VideoToolbox, Opus em TS e datagramas, interrupção e retomada, câmera (prévia 160×90 BGRA e câmera virtual stream_camera_virtual JPEG 640×360 sob consentimento/revogação CAMERA), texto, catálogo, senha, Chaves e Wake-on-LAN. Testes com áudio real decodificado no simulador e saída silenciada. O cartão de conexão usa o favorito e permite personalizar o nome, o som e o ponteiro por computador. O Metal evita reapresentar o mesmo quadro quando a área de vídeo não mudou. Mac e iOS compartilham a validação de credenciais. XCUITest cobre o bloqueio de uma senha com espaço no fim. A transferência de ajustes tem prévia e opção de desfazer. A ordem personalizada foi verificada durante uma sessão após reiniciar o cliente. A retomada exige o cadastro salvo e exclui convites e senhas. Câmera, microfone, biblioteca e texto ficam desligados ao reconectar. O catálogo diferencia abrir, retomar e solicitar o encerramento. O cliente recusa respostas com índices inválidos e descarta a opção de encerrar após atualização inconsistente. A biblioteca usa autorizações por sessão. O simulador abriu um aplicativo sintético, perdeu acesso na reconexão sem permissão e o retomou após nova autorização. Acesso indisponível, lista vazia e atraso na entrega possuem mensagens distintas. A interrupção de áudio revoga o microfone separadamente da câmera. A sessão ignora aprovações tardias após a revogação. Ajustes de autonomia permitem medir uma sessão e salvar ou descartar o relatório. O monitoramento da bateria e o bloqueio automático são restaurados ao final. O iOS distingue registro ausente de Chaves indisponíveis. Para um computador conhecido sem chave, exige esquecer o registro local antes de fazer novo pedido. Se a gravação nas Chaves terminar antes do cancelamento, o iOS mantém o computador visível para remoção. O menu de contexto agora também oferece Esquecer. O diagnóstico distingue registro ilegível de bloqueio das Chaves. O diagnóstico distingue taxa recebida e meta de vídeo do computador. O teste de controles confere o valor e o motivo no simulador compacto. O iOS exige nova revisão para copiar uma mensagem substituída. Pausa e perda de foco invalidam o editor. É possível desativar a troca localmente até reconectar. A tela inicial resume os acessos da próxima conexão. Se houver algum, o cliente pede confirmação com o IP e a lista de recursos. Senha de visualização e retomada descartam esses acessos.
- Validação local — Rodada 123 no Mac: libs Rust Apple (simulador + device ARM64) recompiladas, builds iOS simulator debug, iphoneos release unsigned e signed Apple Development OK (0 avisos Swift); testes unitários Swift incluindo VirtualCameraFrameTest (encode/decode CoreImage 640×360 JPEG e revogação CAMERA); simuladores iPhone 18 Pro (H.264 480, HEVC IPv6 economia 480, fallback 480) e iPhone SE 3 (10/10 HomeTests + session_ui controls/gamepad/direct/resume/catalog/text OK).
- Validação externa — Jogar no iPhone físico e testar áudio, interrupções, aquecimento e orientação.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-112.json evidencias/local-mobile/validacao-113.json evidencias/local-mobile/validacao-115.json evidencias/local-mobile/validacao-116.json evidencias/local-mobile/validacao-117.json evidencias/local-mobile/validacao-118.json evidencias/local-mobile/validacao-119.json evidencias/local-mobile/validacao-mac-rodada122.json evidencias/local-mobile/validacao-mac-rodada123.json

### G06 · Adicionar teclado, controles virtuais, Game Controller e retomada

- [ ] P1 · Apple · em andamento
- Dependências — G05, D07
- Aceite — Testar multitouch, controle físico, chamada e reconexão sem vazamento de recursos
- Implementação — Controles reordenáveis, altura ajustável, teclado, Game Controller, giroscópio e reconexão manual. Interrupção da captura em segundo plano. Controles independentes com cancelamento, modo de tela cheia e retorno à barra da sessão. XCUITest no iPhone SE cobre orientação, controles e saída com notificação ao host. Pausa local em ambas as orientações, proteção da imagem ao ficar inativo e bloqueio de entradas físicas mantidas até a liberação. Suporte ao direcional do controle. O controle ativo permanece estável ao mudar a ordem dos dispositivos. Teclado e gamepad têm bloqueios independentes. A troca de controle exige soltar os botões que já estavam pressionados. No modo touchpad, um toque clica com o botão esquerdo, dois dedos acionam o direito e uma pressão longa inicia o arraste. XCUITest verificou os eventos locais em sessão sintética no iPhone SE. A pausa revoga ambos os sensores. Reconectar o áudio após a retirada do dispositivo requer ação manual. A retomada no iOS consulta as Chaves antes de iniciar o transporte e encerra as permissões temporárias da sessão anterior. No iOS, a retomada preserva o atalho após nova interrupção de transporte recuperável. Passar ao segundo plano encerra a entrada manual e descarta permissões da próxima sessão. No toque direto, o arraste começa somente dentro do vídeo. Ao sair, o cliente solta o botão e exige um novo toque. APIs FFI aditivas de mobile/Stream.h integradas em Swift (GamepadBridge.swift, RumbleEngine.swift, ScancodeMap.swift, VirtualCameraFrame.swift, Camera.swift, Session.swift, App.swift): stream_gamepad (até 4 slots GCController com latch + faixa virtual opcional Gamepad >= 44×44 pt), evento binário 25 de rumble via GCDeviceHaptics/CoreHaptics (teto 500 ms, cancelado em pausa/blur/desconexão), stream_key_scancode (GCKeyboard HID→Set 1 em sessões DTP1 sem duplicar W/A/S/D/Space/E/F) e stream_camera_virtual (JPEG 640×360 sob consentimento/revogação CAMERA).
- Validação local — Rodada 123 no Mac: testes unitários Swift (GamepadBridgeTest, ScancodeMapTest, VirtualCameraFrameTest, InputStateTest, PlaybackStatsTest, TextMailboxTest e validate.sh), XCUITest testVideoControls (incluindo gamepad virtual >= 44×44 pt e ocultação/neutralização na pausa) + 10/10 HomeTests nos simuladores iPhone SE 3 e iPad Pro 13 M5, além de build iphoneos assinado Apple Development (0 avisos Swift).
- Validação externa — Conferir multitoque, chamadas, acessórios e retorno do segundo plano em aparelho real.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-112.json evidencias/local-mobile/validacao-115.json evidencias/local-mobile/validacao-116.json evidencias/local-mobile/validacao-mac-rodada122.json evidencias/local-mobile/validacao-mac-rodada123.json

### G08 · Executar testes térmicos, de bateria e de input físico em Android e iOS

- [ ] P1 · QA · em andamento
- Dependências — G03, G06, E06
- Aceite — Documentar por aparelho a taxa sustentada, ganho do modo econômico e sessão de oito horas
- Implementação — Indicadores locais de latência, bitrate e estado térmico. No Android também há consulta de bateria. No iOS, limite automático de apresentação de 60, 30 ou 15 fps conforme estado térmico e economia, média de submissões ao Metal, duração e bateria no diagnóstico. Limite de 30 fps verificado no simulador. No Android, apresentação limitada a 30 fps por economia ou alerta térmico severo e 15 fps em estado crítico. A simulação de 60 fps mede separadamente descartes da fila e quadros omitidos pelo limite. Os clientes oferecem medição opcional em memória e exportação CSV com perfil, tempo, quadros, bateria, estado térmico, carga, interrupções e brilho. O analisador local compara os perfis e informa lacunas e dados ausentes. A validação física continua pendente. O Android emulado exportou cinco leituras em 107,593 segundos com 3.104 quadros. Esta amostra curta não comprova autonomia. O resumo do iOS calcula a taxa de quadros distintos concluídos pelo Metal e identifica falhas de amostragem.
- Validação local — Ambos os apps geraram amostras de autonomia em CSV (Android emulado 107,6 s; rodada 122 iPhone 18 Pro simulator 36,452 s, 2.084 quadros, 57,17 fps sem bateria física). Sessões curtas não comprovam autonomia de 8 h em aparelho físico.
- Validação externa — Medir oito horas por aparelho e comparar bateria e temperatura nos perfis automático e econômico.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-113.json evidencias/local-mobile/validacao-115.json evidencias/local-mobile/validacao-118.json evidencias/local-mobile/validacao-mac-rodada122.json

## M8 · Distribuição estável e suporte

Versão 1.0 para Windows, macOS, Android, iOS e web nos perfis homologados. Pacote reproduzível, recuperação testada e matriz de suporte pública por versão.

### I01 · Criar pacotes assinados, canais de teste, manifesto e validação de atualização

- [ ] P1 · Infra · em andamento
- Dependências — C11, A05, H06, G08
- Aceite — Recusar pacote alterado, atualizar versão anterior e voltar após falha sem perder perfis
- Implementação — Pacote Windows unificado (pacote.ps1 e pack.py --native) + manifesto assinado Ed25519 compatível com macOS (desktop/src/update.rs, stream update-keygen/sign/verify) + atualizador/rollback atômico PowerShell 5.1+ (windows/setup/Atualizar.ps1). No Linux, o AppImage atualiza e restaura pelo mesmo manifesto (linux/update.sh). Chaves oficiais/assinatura comercial seguem pendentes.
- Validação local — test-windows-update.py 12/12 cenários no Windows; pacote.ps1 (Get-Sha256Hex .NET, zero DLLs/EXEs FFmpeg no ZIP) extraído em pasta limpa com SHA256SUMS.txt OK e check lost=0; Preparar.ps1 -Acao Verificar OK em Windows PowerShell 5.1 e PowerShell 7. Rodada 122 Mac: distribute.sh + update.swift 15 falhas + rollback real em ~/Applications/Stream.app OK. Linux: linux/test-update.sh com pacote alterado, chave, canal e CPU errados recusados, 14 versões em sequência, três cópias mantidas e retorno por ID.
- Validação externa — Faltam chaves oficiais, assinatura de distribuição e notarização.
- Evidência — evidencias/windows/update-rollback.json, linux/test-update.sh, docs/31-validacao-windows.md e evidencias/local-mobile/validacao-112.json. evidencias/local-mobile/validacao-mac-rodada122.json

### I02 · Revisar identidade, rede, drivers, IPC, permissões, dependências e privacidade

- [ ] P1 · Segurança · em andamento
- Dependências — H06, E05, I01
- Aceite — Sem achado bloqueador aberto e com inventário de redistribuição por artefato
- Implementação — Inventário local das árvores Rust por alvo e bibliotecas nativas, verificação de assinatura e ensaios de recusa e revogação. O Mac exige consentimento separado para controle em cada novo registro. No iOS, cancelar a conexão impede a gravação tardia da chave. As duas plataformas móveis limitam gravações de registro a uma por tentativa e descartam permissões antigas. No Mac, a retirada tem prazo de confirmação e não encerra uma sessão substituta. O AppImage leva a licença de cada parte, a lista de componentes com versões e o endereço do código-fonte, e a montagem para se faltar algum aviso.
- Validação local — ferramentas/inventory.py adaptado e executado no Windows gerando evidencias/windows/inventory.json (Windows-x64: 330 crates, engine: 15, stream-access: 55, mobile-windows: 60, Android: 55, zero caminhos pessoais) + diagnose sem vazamento de segredos + testes de revogação/escopo por destino. Linux: linux/notices.py reuniu 25 pacotes do sistema, FFmpeg, SDL e 475 crates no pacote x86_64.
- Validação externa — Revisar licenças de redistribuição, dependências nativas, credenciais, permissões e drivers antes da publicação.
- Evidência — evidencias/windows/inventory.json, evidencias/windows/update-rollback.json, linux/notices.py e docs/31-validacao-windows.md.

### I03 · Executar matriz final, ensaio de 24 h por candidato e 72 h no desktop de referência

- [ ] P1 · QA · em andamento
- Dependências — F05, E09, G08, H06, I01
- Aceite — Relatório identifica cada versão, configuração, consumo, falha e motivo de exclusão
- Implementação — Ensaios sintéticos de 120 segundos e matriz de testes no Mac, simuladores Apple, emulador Android e navegadores. O ensaio de 24 h anterior expirou aos 6.703 s de transmissão. O coletor passou a registrar intervalos de amostragem e carga, separar falhas e impedir duas execuções no mesmo diretório. O relatório de ensaio distingue resultados parciais e finais, calcula percentis de RTT e aponta lacunas de amostragem.
- Validação local — Soak local Windows de 180 s (NVENC+FEC, demo sintética): 130.185 blocos entregues, lost=0, late=0, nacks=0, RSS P50=271,92 MiB / máx=272,42 MiB. Não conta como aceite de 24 h ou 72 h. Linux: 6.600 s no WSL2 aprovados (4.169.070 blocos, nenhum perdido, memória estável em 144 MiB). Windows: 6.600 s sem aprovação, porque a cena atrasou com o computador saturado por outros programas e passou do prazo, sem perda de blocos até o corte.
- Validação externa — Faltam matriz física e estabilidade de 24 e 72 horas.
- Evidência — evidencias/windows/soak-180s.json, evidencias/windows/soak-6600s.json, evidencias/linux/soak-6600s.json, evidencias/local-mobile/validacao-117.json e docs/31-validacao-windows.md.

### I04 · Preparar guia de instalação, recuperação, privacidade, controle, diagnóstico e notas

- [ ] P1 · Produto · em andamento
- Dependências — I02, I03
- Aceite — Usuário novo instala, joga, revoga, exporta relatório e desinstala sem recorrer ao desenvolvedor
- Implementação — Guia de desenvolvimento, privacidade, permissões e recuperação manual em docs/27-mobile.md. Guia de instalação, primeira partida, revogação, relatório e desinstalação em docs/30-guia-rapido.md, com seções para Windows, Linux e TVs.
- Validação local — Guias atualizados com Atualizar.ps1 (rollback por ID), multi-peer/convidado Windows e roteiro de retomada; validação ponta a ponta por usuário novo em instalação limpa permanece pendente.
- Validação externa — Validar instalação limpa e recuperação por versão em cada sistema.
- Evidência — docs/30-guia-rapido.md, docs/31-validacao-windows.md e windows/setup/CONTINUAR.md.

### I05 · Publicar por lotes após aprovação de release e monitorar regressões

- [ ] P1 · Infra · em andamento
- Dependências — I04
- Aceite — Simulação de rollback aprovada, limites de pausa definidos e canal anterior recuperável
- Implementação — Restauração por ID com verificação de integridade, cópia da versão atual e reversão automática em caso de falha. Critérios de pausa definidos.
- Validação local — Rollback atômico testado localmente no macOS (rodada 122: update.swift 15 falhas + instalar/--restore/reinstalar + Ed25519 sandbox OK) e no Windows (test-windows-update.py 12/12).
- Validação externa — Aguardar aprovação de release, assinatura de distribuição, canal anterior e ensaio por lote.
- Evidência — evidencias/windows/update-rollback.json e macos/test-update.py. evidencias/local-mobile/validacao-mac-rodada122.json

## M5B · Linux e Steam Deck

Completar a cobertura desktop após a versão 1.0. Homologar nove combinações desktop e repetir os testes de lançamento.

### F01 · Portar GPUI, player Vulkan, VA-API/NVDEC, áudio PipeWire e gamepad

- [ ] P1 · Linux · em andamento
- Dependências — C11, I05
- Aceite — Rodar em X11 e Wayland com indicação de cópia ou importação DMA-BUF
- Implementação — Launcher GPUI no Linux com a mesma interface do Windows e do Mac. Player nativo em C com SDL3 em X11, Wayland e direto na tela (KMSDRM). Decodificação por VA-API com importação DMA-BUF, NVDEC, V4L2 ou CPU, com troca automática quando um caminho falha. Som pela saída do sistema com reserva que se ajusta. Teclado, mouse, controles, vibração, painel de medições e atalhos. O registro linux_player informa o decodificador e se a imagem chegou por dmabuf ou cópia.
- Validação local — Ubuntu no WSL2 com RTX 4070 SUPER e Debian 13 em máquina virtual: H.264, HEVC e AV1 por CPU e NVDEC, X11 (Xvfb), Wayland (cage e sway) e KMSDRM a 60 fps, importação DMA-BUF com superfícies sintéticas (vgem), perda de decodificador, controles virtuais e 60 s sem crescimento de memória. 163 testes Rust no Linux.
- Validação externa — Validar VA-API e DMA-BUF em placas AMD e Intel, tela física, som e controles reais.
- Evidência — docs/29-linux.md, linux/test-player.py, linux/test-vulkan.py e evidencias/local-mobile/linux-arm64.json.

### F02 · Implementar host PipeWire, seleção de tela, KMS/X11 opcionais e encode por GPU

- [ ] P1 · Linux · em andamento
- Dependências — F01, D07
- Aceite — Negar portal e reiniciar compositor sem travar. Jogar em cliente Windows
- Implementação — Captura nativa em C por X11 (monitor ou janela), portal do Wayland com PipeWire e KMS/DRM. A tela escolhida no portal fica salva, com opção de perguntar de novo. NVENC, VA-API com DMA-BUF, V4L2 e libx264, escolhidos por teste real. Entrada pelo portal, /dev/uinput ou XTest. Ponteiro enviado à parte, som do sistema, microfone de retorno, texto, imagens e arquivos copiados. O perfil Jogo só aceita comandos com a janela do jogo em foco. Fechar o compartilhamento ou reiniciar o compositor encerra o vídeo sem travar o serviço.
- Validação local — Portal verdadeiro em Debian 13 com aprovação simulada: controle, recusa, fechamento e tela salva e revogação (12 verificações). KMS com imagem igual à do desktop a 60 fps e recorte de um buffer com vários monitores. X11 com NVENC H.264, HEVC e AV1. Foco do jogo com duas janelas. Cliente Windows recebeu H.264 e HEVC do host Linux sem perdas.
- Validação externa — Aprovar o portal do GNOME e do KDE com uma pessoa, usar placas AMD e Intel e jogar em um cliente Windows em outra máquina.
- Evidência — docs/29-linux.md, linux/test-capture.py, linux/test-portal.py, linux/test-kms.py, linux/test-game-focus.py e evidencias/interop/matriz.json.

### F03 · Preparar AppImage, testes de dependências e perfil Steam Deck

- [ ] P1 · Linux · em andamento
- Dependências — F02
- Aceite — Instalar em distribuição limpa. Retomar pelo Gamescope sem teclado e medir consumo
- Implementação — AppImage x86_64 com launcher, captura, player, fonte própria e bibliotecas de reserva, gerado em contêiner com versões fixadas e pela CI em x86_64 e ARM64. Instala e remove o atalho e a regra de entrada, atualiza por manifesto Ed25519 e guarda três cópias para voltar. Abre em tela cheia no Gamescope com 60 fps e 15 Mbps. linux/deck-power.py mede bateria, consumo, temperatura e quadros.
- Validação local — Instalação, abertura da janela, sessão e desinstalação em Debian 13, Ubuntu 24.04 e 26.04, Fedora, openSUSE Tumbleweed e Arch limpos. Atualização, recusa de pacote alterado, de chave, canal e CPU errados e retorno de cópia. Medidor de consumo testado com leituras simuladas.
- Validação externa — Instalar no Steam Deck, retomar pelo Gamescope sem teclado e medir consumo.
- Evidência — docs/29-linux.md, linux/test-clean-distros.sh, linux/test-update.sh e linux/test-deck-power.py.

### F06 · Executar interoperabilidade entre três hosts e três clientes desktop

- [ ] P1 · QA · em andamento
- Dependências — F03, F05, E09
- Aceite — Relatório de nove combinações, fallback de codec, reconexão, instalação e desinstalação
- Implementação — ferramentas/interop.py liga duas pontas de sistemas diferentes, na mesma máquina, no WSL ou por SSH, sem abrir porta na rede. Cada par passa por H.264 confiável, H.264 em RTP, HEVC, recuo de HEVC para H.264 e dez segundos sem rede com retomada.
- Validação local — Quatro dos nove pares aprovados com a versão atual e NVENC nos dois lados: Windows com Windows, Windows com Linux nos dois sentidos e Linux com Linux, cinco casos cada, sem perdas. Os cinco pares com Mac foram exercitados só em versões anteriores, por virtio.
- Validação externa — Rodar os cinco pares com o Mac e repetir a matriz em três computadores físicos, com instalação e desinstalação.
- Evidência — evidencias/interop/matriz.json, docs/29-linux.md e evidencias/local-mobile/linux-arm64.json.

## M6B · TVs e iPadOS

Entregar Android TV, Google TV, tvOS e homologar iPadOS. Validar cada dispositivo e repetir os testes de lançamento.

### G04 · Adaptar Android TV e Google TV com foco, QR e controle remoto

- [ ] P1 · TV · em andamento
- Dependências — G03, F06
- Aceite — Iniciar e sair sem touch, validar gamepad Bluetooth e memória em TV de entrada. Medir temperatura, memória e input durante oito horas
- Implementação — O APK do Android abre na TV uma interface própria, usada só com o controle remoto ou um gamepad: computadores encontrados e salvos, endereço digitado ou enviado pelo celular por QR, código de aprovação, ponteiro pelas setas com clique, botão direito, arraste e rolagem, painel com teclado, qualidade, som, informações e saída. Memória limitada em TVs com menos de 2 GB. mobile/android/tv-soak.py acompanha sessões longas.
- Validação local — Emuladores Android TV 16 e Android 9: navegação só por setas, QR, pareamento com host Linux real, HEVC 1080p, ponteiro exato, painel e dez minutos sem quadro descartado, com 90 MB e crescimento de 0,9 MB. 164 testes JUnit e lint sem erros.
- Validação externa — TV de entrada física: controle remoto, gamepad Bluetooth, decodificador, som, e oito horas de temperatura, memória e entrada.
- Evidência — docs/33-android-tv.md e evidencias/tv/android9-10min.json.

### G07 · Adaptar foco, pareamento e gestos do controle para tvOS

- [ ] P1 · TV · em andamento
- Dependências — G06, F06
- Aceite — Completar sessão na Apple TV com controle físico e saída de áudio correta. Medir temperatura, memória e input durante oito horas
- Implementação — Alvo StreamTV no projeto do iOS: lista de computadores, endereço, aprovação, ponteiro pelo Siri Remote com clique, botão direito, arraste e rolagem, painel, som, controle físico e catálogo de ícones. A biblioteca Rust compila para tvOS pelo próprio alvo e a CI compila para o simulador. A lógica do controle remoto e do painel passa em teste próprio com swiftc no Linux. O aplicativo ainda não foi compilado com o SDK da Apple.
- Validação externa — Compilar no Xcode, instalar em uma Apple TV e validar Siri Remote, controle físico, saída de som e oito horas de temperatura, memória e entrada.
- Evidência — docs/34-apple-tv.md, mobile/ios/TV e mobile/ios/test-tv-logic.sh.

### G09 · Homologar o cliente em iPadOS

- [ ] P1 · Apple · em andamento
- Dependências — G06, F06
- Aceite — Validar orientação, áudio, teclado, multitouch, autonomia e sessão de oito horas em iPad real
- Implementação — Cliente universal no simulador iPad Pro de 13 polegadas com vídeo, áudio, interrupção simulada, troca de rota, retomada e revogação independente. XCUITest cobre inclusão manual, senha, rotação, ajustes e persistência do perfil no simulador. O teste em sala IPv6 também verifica comandos concluídos pelo Metal. O iPad simulado decodificou 480 quadros por sessão em H.264 sobre IPv6 e HEVC sobre IPv4, com pausa e retomada.
- Validação local — Rodada 123 no simulador iPad Pro 13 M5: H.264 (480 quadros, Metal 397/397 0 err), HEVC IPv6 economia (480 quadros, 30 fps, Metal 225/225 0 err), session_ui controls + gamepad virtual (44.869 blocos) e 10/10 HomeTests OK. iPad físico pendente.
- Validação externa — Validar iPad físico, multitarefa e acessórios.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/. evidencias/local-mobile/validacao-112.json evidencias/local-mobile/validacao-mac-rodada122.json evidencias/local-mobile/validacao-mac-rodada123.json

## M9 · Expansões condicionadas

Adicionar combinações especializadas sem comprometer a versão estável. Promover cada extensão por métricas próprias e hardware disponível.

### J01 · Provar WebRTC, HEVC/H.264, controles e instalação em Samsung Tizen e LG webOS

- [ ] P2 · TV · em andamento
- Dependências — H02, G04, G07, G09
- Aceite — Tabela por modelo e firmware decide web, SDK do fabricante ou dispositivo externo
- Implementação — Página própria para TV servida pelo stream web, com código de oito caracteres, controle remoto, ponteiro, gamepad, som e diagnóstico, compatível com motores a partir do Chromium 68. Cascos instaláveis para Tizen (.wgt) e webOS (.ipk) com ícones e manifestos. HEVC opcional no painel do computador. A tabela por modelo e a regra de decisão estão prontas para receber medições.
- Validação local — Fluxo completo no Chrome e no Edge a 1920×1080, com H.264 a 30 fps e HEVC negociado no Chrome. Casco, código, vídeo, som, ponteiro e saída nos motores Chromium 69, 79 e 94. Nenhum aparelho foi medido, então a tabela por modelo está vazia.
- Validação externa — Instalar em TVs Samsung e LG, medir 60 fps por 30 minutos com controle e preencher a tabela por modelo e firmware.
- Evidência — docs/32-tv-web.md, tv/README.md, web/tv-test.mjs e testes de desktop/src/web.rs.

### J02 · Avaliar Fire OS e Raspberry Pi ARM com V4L2/DRM onde disponível

- [ ] P2 · TV · em andamento
- Dependências — G04, F03, G07, G09
- Aceite — Perfil de entrada sustentado em aparelho físico e sem dependência inesperada
- Implementação — Avaliação publicada por versão de Fire OS e por modelo de Raspberry Pi, com o que funciona, o que falta e a decisão para cada um. O Fire OS 7 ou mais novo usa o APK do Android TV e o Vega OS fica de fora. O Raspberry Pi 4 usa V4L2 para H.264 e o Pi 5 decodifica por CPU. O pacote do Linux compila para ARM64.
- Validação local — AppImage ARM64 montado e aberto em Debian 13 e Ubuntu 24.04 emulados pelo QEMU: sessão completa, autotestes do player e da captura, instalação no menu e janela do aplicativo. Android 9, a base do Fire OS 7, passou dez minutos no emulador. Nenhuma placa ou Fire TV foi usada.
- Validação externa — Sustentar o perfil de entrada em um Fire TV e em um Raspberry Pi 4 ou 5.
- Evidência — docs/35-fireos-raspberry.md e evidencias/tv/android9-10min.json.

### J03 · Adicionar relay TURN optativo, cotas e custos por sessão

- [ ] P2 · Rede · em andamento
- Dependências — H06, I02, G04, G07, G09
- Aceite — Fallback sob NAT restritivo com rota visível, sem relay aberto e sem degradação das sessões LAN
- Implementação — Medição de consumo TURN, limite agregado e custo estimado por sessão no navegador. Cota e encerramento automático testados com Chrome, Firefox e WebKit no relay local.
- Validação local — Relay TURN local autenticado com cota e encerramento automático validado em Chrome e Edge no Windows (browser-turn.py) e Chrome/Firefox/WebKit no Mac.
- Validação externa — Validar a troca de rota sob NAT restritivo e comparar com os registros do provedor.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/.

### J04 · Provar 4:4:4, 240 Hz, 8K e backend D3D12VA alternativo

- [ ] P2 · Vídeo · em andamento
- Dependências — E09, G04, G07, G09
- Aceite — Aceitar separadamente apenas com qualidade, estabilidade e ganho reproduzível. Reabrir HEVC 4K
- Implementação — Amostras curtas de HEVC 4K e 8K, 720p a 240 fps e Main 10 no VideoToolbox. O pedido 4:4:4 resultou em 4:2:0. Em H.264 gerado por libx264, o decodificador do Mac entregou o plano de cor 4:4:4 em resolução integral ao Metal. A estabilidade e o ganho físico continuam sem aceite.
- Validação local — Sonda Windows RTX 4070 SUPER (driver 621.47): d3d12va H.264/HEVC 1080p OK; erro -22 em d3d12va HEVC 4K isolado como bug de alinhamento de altura no FFmpeg 8.1 (PATH) para conformance_window_flag=1 (coded_height=2176 vs 2160). No FFmpeg 9.1 (SDK do projeto), todos os 4 modos d3d12va HEVC 4K (Main/Main10, SW e saída d3d12) passaram com rc=0. d3d11va segue padrão estável. Rodada 122 Mac: HEVC 4K/8K Main10 e 720p240 OK (4:4:4 VideoToolbox retornou yuv420p).
- Validação externa — Validar tela e latência reais, codec 4:4:4 e D3D12VA em equipamento compatível.
- Evidência — evidencias/m4/codecs-d3d12va-windows.json, evidencias/local-mobile/validacao-113.json e docs/31-validacao-windows.md.

### J05 · Adicionar streams independentes, isolamento de dispositivos e controle de admissão

- [ ] P2 · Core · em andamento
- Dependências — H05, I03, G04, G07, G09
- Aceite — Sobrecarga de um cliente não prejudica os demais nem cruza áudio ou controle
- Implementação — Sala compartilhada com controle exclusivo e clientes móveis. O painel do Mac oferece sala compartilhada ou fontes independentes por um único endereço, com reserva de banda para até quatro aparelhos. Vídeo e áudio sintéticos distintos validados com um cliente suspenso. A captura simultânea de dois apps foi recusada pelo macOS.
- Validação local — Sala compartilhada e concessão exclusiva revalidadas no Windows (m7-room.py, 4 clientes lógicos, lost=0) + fontes sintéticas isoladas testadas no Mac.
- Validação externa — Validar fontes de vídeo e áudio distintas com dispositivos físicos.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/.

### J06 · Avaliar sincronização opcional, integrações do catálogo e automações locais

- [ ] P2 · Produto · em andamento
- Dependências — I04, G04, G07, G09
- Aceite — Preferências sincronizam sem chaves ou permissões e a sessão offline continua funcionando
- Implementação — Transferência manual de preferências com formato fechado entre clientes móveis, biblioteca autorizada e inicialização local com confirmação. Prévia e desfazer no iOS. O teste cruzou 20.160 códigos nas duas direções entre Swift e Kotlin. O iPhone simulado retomou os controles importados em uma sessão QUIC local. O Android manteve os ajustes após reinício e recusou códigos inválidos sem mudar permissões.
- Validação local — Interoperabilidade cruzada Swift<->Kotlin (20.160 códigos válidos, 20.374 inválidos recusados) e catálogo autorizado EXT1 LIBRARY agora também implementado e testado no host Windows.
- Validação externa — Testar a transferência entre aparelhos físicos e a abertura de aplicativos autorizados.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/.

### J07 · Avaliar adaptador GameStream legado somente se a estratégia de interoperabilidade justificar

- [ ] P2 · Arquitetura · em andamento
- Dependências — H06, G04, G07, G09
- Aceite — Antes de implementar, registrar custo, limitações, licenças e matriz de clientes legados
- Implementação — Decisão de manter o protocolo independente. Avaliação do adaptador e critérios de reabertura no relatório de validação.
- Validação local — Decisão arquitetural registrada em docs/28-validacao-local.md (manter protocolo independente sem importar código legado).
- Validação externa — Reavaliar apenas se surgir um requisito de interoperabilidade legado.
- Evidência — docs/28-validacao-local.md e evidencias/local-mobile/.
