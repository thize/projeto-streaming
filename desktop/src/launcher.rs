#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use gpui::{
    App, Bounds, Context, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowOptions,
    prelude::*, px, size,
};
use std::{net::SocketAddr, process::Command};
mod access_panel;
mod clipboard;
mod devices;
mod lobby_profiles;
mod notice;
mod quick;
mod session_log;
mod session_state;
mod settings;
#[cfg(windows)]
mod tray;
mod ui;
#[cfg(windows)]
#[allow(dead_code)]
mod vdisplay;
mod virtual_camera;
use lobby_profiles::{Host, Library, SavedDevices};
use settings::AppSettings;

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn local_client_name() -> String {
    if let Ok(name) = std::env::var("STREAM_HOST_NAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .or_else(|_| std::env::var("HOSTNAME"))
        && !name.trim().is_empty()
    {
        return name.trim().chars().take(48).collect();
    }
    if cfg!(target_os = "macos") {
        "Mac".to_owned()
    } else if cfg!(windows) {
        "PC Windows".to_owned()
    } else {
        "Linux".to_owned()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewTab {
    Client,
    Host,
    Session,
    Settings,
    Logs,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ClientField {
    #[default]
    None,
    Ip,
    Password,
    DiscoveredPassword,
    RenameDevice,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum HostField {
    #[default]
    None,
    Pin,
    PermanentPassword,
    CatalogPath,
}

fn filter_ip_chars(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_hexdigit() || matches!(c, '.' | ':' | '[' | ']'))
        .take(64)
        .collect()
}

fn filter_pin_chars(raw: &str) -> String {
    raw.chars().filter(|c| c.is_ascii_digit()).take(4).collect()
}

fn append_password_chars(buf: &mut String, raw: &str) {
    for ch in raw.chars() {
        if !ch.is_control() && buf.len() + ch.len_utf8() <= 128 {
            buf.push(ch);
        }
    }
}

fn sanitize_password_paste(raw: &str) -> String {
    let mut out = String::new();
    append_password_chars(&mut out, raw.trim());
    out
}

fn should_clear_lan_password_prompt(
    target: SocketAddr,
    saved: &[SocketAddr],
    discovered: &[quick::DiscoveredHost],
) -> bool {
    saved.contains(&target)
        || discovered
            .iter()
            .any(|h| h.address == target && !h.has_password)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AlertKind {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AlertAction {
    Retry,
    TryH264,
    OpenLogs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct UiAlert {
    kind: AlertKind,
    code: String,
    title: String,
    message: String,
    detail: Option<String>,
    actions: Vec<AlertAction>,
}

#[derive(Clone, Debug, Default, serde::Deserialize, PartialEq, Eq)]
struct RemoteHostInfo {
    #[serde(default)]
    missing_permissions: Vec<String>,
}

fn connection_stage_for_token(token: &str) -> Option<(u8, &'static str, bool)> {
    match token {
        "looking" => Some((1, "Procurando computador na rede…", false)),
        "trusted" => Some((1, "Dispositivo já pareado. Procurando na rede…", false)),
        "connecting" => Some((2, "Conectando ao host (UDP 4343)…", false)),
        "auth" => Some((3, "Autenticando dispositivo…", false)),
        "authenticated" => Some((3, "Autenticando dispositivo…", false)),
        "pin" | "compare" => Some((3, "Aguardando confirmação de pareamento…", false)),
        "paired" => Some((3, "Pareado! Preparando sessão…", false)),
        "negotiating" | "saving" => Some((4, "Negociando vídeo e captura…", false)),
        "desktop" => Some((4, "Controle remoto autorizado. Negociando vídeo…", false)),
        "mouse-only" => Some((4, "Modo visualização autorizado. Negociando vídeo…", false)),
        "waiting-video" => Some((5, "Aguardando primeiro quadro de vídeo…", false)),
        "video-ready" | "connected" | "reconnected" | "capture-resumed" => {
            Some((5, "Conectado", true))
        }
        "capture-interrupted" => Some((
            5,
            "A captura do PC foi interrompida. O Windows pode estar bloqueado ou pedindo autorização.",
            true,
        )),
        "reconnecting" => Some((5, "A rede caiu. Reconectando…", true)),
        _ => None,
    }
}

/// The encoder moves in steps of 5%, so less than that is not a limit worth showing.
fn rate_label(target: u32, maximum: u32) -> String {
    if u64::from(target) * 100 >= u64::from(maximum) * 95 {
        return "Conectado".to_owned();
    }
    let mbps = |kbps: u32| format!("{:.1}", f64::from(kbps) / 1000.).replace('.', ",");
    format!(
        "Conectado · limitado pela rede: {} de {} Mbps",
        mbps(target),
        mbps(maximum)
    )
}

fn parse_client_stdout_alert(line: &str) -> Option<UiAlert> {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("error ") {
        let (code, raw_msg) = rest
            .split_once(' ')
            .map(|(c, m)| (c.trim(), m.trim()))
            .unwrap_or((rest.trim(), ""));
        let fallback_msg = |default: &str| {
            if raw_msg.is_empty() {
                default.to_owned()
            } else {
                raw_msg.to_owned()
            }
        };
        let (title, message, actions) = match code {
            "host-missing-screen-recording" => (
                "Permissão de Gravação de Tela pendente no Mac Host".to_owned(),
                fallback_msg(
                    "No Mac Host, abra Ajustes do Sistema → Privacidade e Segurança → Gravação de Tela, ative o Stream e reabra o aplicativo.",
                ),
                vec![AlertAction::Retry, AlertAction::OpenLogs],
            ),
            "host-missing-accessibility" => (
                "Permissão de controle pendente no Host".to_owned(),
                fallback_msg(
                    "No Host, permita o controle: no Mac, em Ajustes do Sistema → Privacidade e Segurança → Acessibilidade; no Linux, libere /dev/uinput ou aceite o controle no aviso do sistema. Depois reconecte.",
                ),
                vec![AlertAction::Retry, AlertAction::OpenLogs],
            ),
            "local-network-denied" => (
                "Permissão de Rede Local bloqueada".to_owned(),
                fallback_msg(
                    "Permissão de Rede Local negada pelo sistema. Libere o Stream nas configurações de privacidade e rede.",
                ),
                vec![AlertAction::Retry, AlertAction::OpenLogs],
            ),
            "udp-4343-blocked" | "connect-timeout" => (
                "Tempo esgotado na conexão UDP 4343".to_owned(),
                fallback_msg(
                    "A sessão UDP não foi estabelecida a tempo. Confira os logs dos dois computadores.",
                ),
                vec![AlertAction::Retry, AlertAction::OpenLogs],
            ),
            "video-timeout" | "decoder-failed" => (
                "Tela preta / falha no vídeo".to_owned(),
                fallback_msg(
                    "Conectado ao host, mas nenhum quadro de vídeo foi exibido. Tente em H.264 (4:2:0) ou verifique os logs.",
                ),
                vec![
                    AlertAction::TryH264,
                    AlertAction::Retry,
                    AlertAction::OpenLogs,
                ],
            ),
            "host-busy" => (
                "Host ocupado em outra sessão".to_owned(),
                fallback_msg("O Host já está em uma sessão ativa com outro dispositivo."),
                vec![AlertAction::Retry, AlertAction::OpenLogs],
            ),
            "host-closed" => (
                "Compartilhamento encerrado no outro computador".to_owned(),
                fallback_msg("Para voltar, ative o compartilhamento no Host e conecte de novo."),
                vec![AlertAction::Retry],
            ),
            "session-replaced" => (
                "Sessão aberta em outra janela".to_owned(),
                fallback_msg("Este aparelho abriu uma sessão nova com o mesmo Host."),
                vec![AlertAction::Retry],
            ),
            "host-peer-limit" => (
                "Limite de dispositivos pareados no Host".to_owned(),
                fallback_msg(
                    "O Host atingiu o limite máximo de 16 dispositivos pareados. Remova um dispositivo antigo no Host.",
                ),
                vec![AlertAction::Retry, AlertAction::OpenLogs],
            ),
            "pin-expired" => (
                "PIN de pareamento expirado".to_owned(),
                fallback_msg("O tempo para digitar o PIN no Host expirou. Tente novamente."),
                vec![AlertAction::Retry],
            ),
            "pin-denied" => (
                "Pedido recusado no Host".to_owned(),
                fallback_msg("O pedido de pareamento foi recusado no Host."),
                vec![AlertAction::Retry],
            ),
            "password-disabled" => (
                "Senha permanente desativada no Host".to_owned(),
                fallback_msg("O Host não tem senha permanente cadastrada. Conecte usando o PIN."),
                vec![AlertAction::Retry],
            ),
            "host-capture-failed" => (
                "Falha na captura de vídeo do Host".to_owned(),
                fallback_msg(
                    "O Host falhou ao iniciar a captura ou codificação de vídeo. Verifique os logs no Host.",
                ),
                vec![
                    AlertAction::TryH264,
                    AlertAction::Retry,
                    AlertAction::OpenLogs,
                ],
            ),
            "host-display-unavailable" => (
                "Monitor indisponível no Host".to_owned(),
                fallback_msg(
                    "O monitor selecionado (ou Monitor Virtual) não está disponível no Host.",
                ),
                vec![AlertAction::Retry, AlertAction::OpenLogs],
            ),
            "host-unreachable" | "connect-failed" => (
                "Não foi possível alcançar o Host".to_owned(),
                fallback_msg(
                    "Verifique se o aplicativo Stream está aberto no Host, se ambos estão na mesma rede/Tailscale e se o IP está correto.",
                ),
                vec![AlertAction::Retry, AlertAction::OpenLogs],
            ),
            "certificate" | "certificate-mismatch" => (
                "Certificado do Host não confere".to_owned(),
                fallback_msg(
                    "O certificado do Host mudou desde o pareamento salvo. Esqueça o dispositivo e pareie novamente.",
                ),
                vec![AlertAction::Retry, AlertAction::OpenLogs],
            ),
            "protocol-version-mismatch" => (
                "Versões incompatíveis do protocolo QUIC".to_owned(),
                fallback_msg("Atualize o Stream nos dois computadores."),
                vec![AlertAction::Retry, AlertAction::OpenLogs],
            ),
            other => (
                format!("Erro não catalogado ({other})"),
                fallback_msg("Não foi possível concluir a conexão com o Host."),
                vec![AlertAction::Retry, AlertAction::OpenLogs],
            ),
        };
        return Some(UiAlert {
            kind: AlertKind::Error,
            code: code.to_owned(),
            title,
            message,
            detail: None,
            actions,
        });
    }

    if let Some(rest) = trimmed.strip_prefix("warning ") {
        let (code, raw_msg) = rest
            .split_once(' ')
            .map(|(c, m)| (c.trim(), m.trim()))
            .unwrap_or((rest.trim(), ""));
        let fallback_msg = |default: &str| {
            if raw_msg.is_empty() {
                default.to_owned()
            } else {
                raw_msg.to_owned()
            }
        };
        let (title, message, actions) = match code {
            "host-missing-accessibility" => (
                "Modo somente visualização (controle não liberado no Host)".to_owned(),
                fallback_msg(
                    "O Host está sem permissão para controlar mouse e teclado. No Mac, autorize Acessibilidade; no Linux, libere /dev/uinput ou aceite o controle no aviso do sistema.",
                ),
                vec![AlertAction::OpenLogs],
            ),
            "video-stalled" => (
                "Atraso na chegada do vídeo".to_owned(),
                fallback_msg(
                    "Nenhum quadro de vídeo recebido nos últimos segundos — verificando captura/transporte…",
                ),
                vec![AlertAction::TryH264, AlertAction::OpenLogs],
            ),
            "host-option" => (
                "Uma opção ficou de fora".to_owned(),
                fallback_msg("O outro computador não entende uma das opções pedidas."),
                Vec::new(),
            ),
            other => (
                format!("Aviso da sessão ({other})"),
                fallback_msg("A sessão reportou um aviso."),
                vec![AlertAction::OpenLogs],
            ),
        };
        return Some(UiAlert {
            kind: AlertKind::Warning,
            code: code.to_owned(),
            title,
            message,
            detail: None,
            actions,
        });
    }

    match trimmed {
        "pin-wrong" => Some(UiAlert {
            kind: AlertKind::Error,
            code: "pin-wrong".into(),
            title: "PIN incorreto".into(),
            message: "O PIN informado no Host não confere. Clique em Tentar novamente.".into(),
            detail: None,
            actions: vec![AlertAction::Retry],
        }),
        "pin-denied" => Some(UiAlert {
            kind: AlertKind::Error,
            code: "pin-denied".into(),
            title: "Pedido recusado no Host".into(),
            message: "O pedido de pareamento foi recusado no Host.".into(),
            detail: None,
            actions: vec![AlertAction::Retry],
        }),
        "pin-expired" => Some(UiAlert {
            kind: AlertKind::Error,
            code: "pin-expired".into(),
            title: "PIN de pareamento expirado".into(),
            message: "O tempo para digitar o PIN no Host expirou. Tente novamente.".into(),
            detail: None,
            actions: vec![AlertAction::Retry],
        }),
        "password-wrong" => Some(UiAlert {
            kind: AlertKind::Error,
            code: "password-wrong".into(),
            title: "Senha permanente incorreta".into(),
            message: "A senha permanente informada foi recusada pelo Host.".into(),
            detail: None,
            actions: vec![AlertAction::Retry],
        }),
        "password-disabled" => Some(UiAlert {
            kind: AlertKind::Error,
            code: "password-disabled".into(),
            title: "Senha permanente desativada no Host".into(),
            message: "O Host não tem senha permanente cadastrada. Conecte usando o PIN.".into(),
            detail: None,
            actions: vec![AlertAction::Retry],
        }),
        "revoked" => Some(UiAlert {
            kind: AlertKind::Warning,
            code: "revoked".into(),
            title: "Acesso revogado no Host".into(),
            message: "Este dispositivo foi revogado no Host. Iniciando novo pareamento…".into(),
            detail: None,
            actions: vec![],
        }),
        "certificate" => Some(UiAlert {
            kind: AlertKind::Error,
            code: "certificate".into(),
            title: "Certificado do Host não confere".into(),
            message: "O certificado do Host mudou desde o pareamento salvo. Esqueça o dispositivo e pareie novamente.".into(),
            detail: None,
            actions: vec![AlertAction::Retry, AlertAction::OpenLogs],
        }),
        "mic-denied" => Some(UiAlert {
            kind: AlertKind::Warning,
            code: "mic-denied".into(),
            title: "Microfone recusado pelo Host".into(),
            message: "O Host não autorizou o envio de microfone nesta sessão.".into(),
            detail: None,
            actions: vec![],
        }),
        "video-unavailable" => Some(UiAlert {
            kind: AlertKind::Error,
            code: "video-unavailable".into(),
            title: "Tela preta / vídeo indisponível".into(),
            message: "Não foi possível iniciar o vídeo nesta sessão. Tente em H.264 (4:2:0).".into(),
            detail: None,
            actions: vec![
                AlertAction::TryH264,
                AlertAction::Retry,
                AlertAction::OpenLogs,
            ],
        }),
        "audio-unavailable" => Some(UiAlert {
            kind: AlertKind::Warning,
            code: "audio-unavailable".into(),
            title: "Som indisponível neste computador".into(),
            message: "O vídeo continua sem som. Confira a saída de áudio: ela é tentada de novo sozinha."
                .into(),
            detail: None,
            actions: vec![AlertAction::OpenLogs],
        }),
        "mic-unavailable" => Some(UiAlert {
            kind: AlertKind::Warning,
            code: "mic-unavailable".into(),
            title: "Microfone indisponível".into(),
            message: "O vídeo continua, mas a sua voz não está sendo enviada. Confira o microfone deste computador."
                .into(),
            detail: None,
            actions: vec![AlertAction::OpenLogs],
        }),
        "host-display-unavailable" => Some(UiAlert {
            kind: AlertKind::Error,
            code: "host-display-unavailable".into(),
            title: "Monitor indisponível no Host".into(),
            message: "O Host não encontrou um monitor ativo para transmitir.".into(),
            detail: None,
            actions: vec![AlertAction::Retry, AlertAction::OpenLogs],
        }),
        "host-capture-failed" => Some(UiAlert {
            kind: AlertKind::Error,
            code: "host-capture-failed".into(),
            title: "Falha na captura de vídeo do Host".into(),
            message: "O Host falhou ao iniciar a captura ou codificação de vídeo.".into(),
            detail: None,
            actions: vec![
                AlertAction::TryH264,
                AlertAction::Retry,
                AlertAction::OpenLogs,
            ],
        }),
        _ => None,
    }
}

fn parse_host_stdout_alert(line: &str) -> Option<UiAlert> {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("permission-missing ") {
        let (kind_tok, raw_msg) = rest
            .split_once(' ')
            .map(|(k, m)| (k.trim(), m.trim()))
            .unwrap_or((rest.trim(), ""));
        let (kind, title, default_msg) = match kind_tok {
            "screen_recording" => (
                AlertKind::Error,
                "Permissão de Gravação de Tela pendente neste Host".to_owned(),
                "Ative Gravação de Tela nas permissões do sistema operacional e reabra o aplicativo para transmitir a tela.",
            ),
            "accessibility" if cfg!(target_os = "linux") => (
                AlertKind::Warning,
                "Controle não liberado neste Host".to_owned(),
                "Libere /dev/uinput (regra do udev do Stream) ou aceite o controle no aviso do sistema para permitir mouse e teclado remotos.",
            ),
            "accessibility" => (
                AlertKind::Warning,
                "Permissão de Acessibilidade pendente neste Host".to_owned(),
                "Ative Acessibilidade nas permissões do sistema para permitir controle remoto de mouse e teclado.",
            ),
            other => (
                AlertKind::Warning,
                format!("Permissão pendente neste Host ({other})"),
                "Revise as permissões do sistema operacional para este aplicativo.",
            ),
        };
        return Some(UiAlert {
            kind,
            code: format!("permission-missing:{kind_tok}"),
            title,
            message: if raw_msg.is_empty() {
                default_msg.to_owned()
            } else {
                raw_msg.to_owned()
            },
            detail: None,
            actions: vec![AlertAction::OpenLogs],
        });
    }

    if trimmed == "capture-failed" || trimmed.starts_with("capture-failed ") {
        let reason = trimmed
            .strip_prefix("capture-failed")
            .map(str::trim)
            .unwrap_or("");
        return Some(UiAlert {
            kind: AlertKind::Error,
            code: "capture-failed".into(),
            title: "Falha ao iniciar captura/vídeo".into(),
            message: if reason.is_empty() {
                "Não foi possível iniciar a captura ou codificação de vídeo neste computador. Verifique os logs."
                    .into()
            } else {
                reason.to_owned()
            },
            detail: None,
            actions: vec![AlertAction::OpenLogs],
        });
    }

    if let Some(rest) = trimmed.strip_prefix("host-error ") {
        let (code, raw_msg) = rest
            .split_once(' ')
            .map(|(c, m)| (c.trim(), m.trim()))
            .unwrap_or((rest.trim(), ""));
        let title = match code {
            "host-capture-failed" => "Falha ao iniciar captura/vídeo".to_owned(),
            "host-missing-screen-recording" => {
                "Permissão de Gravação de Tela pendente neste Host".to_owned()
            }
            "host-missing-accessibility" if cfg!(target_os = "linux") => {
                "Controle não liberado neste Host".to_owned()
            }
            "host-missing-accessibility" => {
                "Permissão de Acessibilidade pendente neste Host".to_owned()
            }
            "host-display-unavailable" => "Monitor indisponível neste Host".to_owned(),
            other => format!("Erro no Host ({other})"),
        };
        return Some(UiAlert {
            kind: AlertKind::Error,
            code: code.to_owned(),
            title,
            message: if raw_msg.is_empty() {
                "Ocorreu um erro ao atender a sessão neste Host.".to_owned()
            } else {
                raw_msg.to_owned()
            },
            detail: None,
            actions: vec![AlertAction::OpenLogs],
        });
    }

    if let Some(rest) = trimmed.strip_prefix("host-warning ") {
        let (code, raw_msg) = rest
            .split_once(' ')
            .map(|(c, m)| (c.trim(), m.trim()))
            .unwrap_or((rest.trim(), ""));
        return Some(UiAlert {
            kind: AlertKind::Warning,
            code: code.to_owned(),
            title: format!("Aviso no Host ({code})"),
            message: if raw_msg.is_empty() {
                "O Host reportou um aviso durante a sessão.".to_owned()
            } else {
                raw_msg.to_owned()
            },
            detail: None,
            actions: vec![AlertAction::OpenLogs],
        });
    }

    match trimmed {
        "screen-unavailable" => Some(UiAlert {
            kind: AlertKind::Error,
            code: "screen-unavailable".into(),
            title: "Tela selecionada indisponível".into(),
            message: "Revise o monitor escolhido nas Configurações do Host.".into(),
            detail: None,
            actions: vec![AlertAction::OpenLogs],
        }),
        "display-unavailable" => Some(UiAlert {
            kind: AlertKind::Error,
            code: "display-unavailable".into(),
            title: "Modo de tela indisponível".into(),
            message: "Não foi possível aplicar o modo de tela ou cortina. Revise as Configurações do Host."
                .into(),
            detail: None,
            actions: vec![AlertAction::OpenLogs],
        }),
        "audio-unavailable" => Some(UiAlert {
            kind: AlertKind::Warning,
            code: "audio-unavailable".into(),
            title: "Saída de voz indisponível neste Host".into(),
            message: "A sessão continua, mas a voz de quem está conectado não toca aqui. Confira a saída de voz do computador."
                .into(),
            detail: None,
            actions: vec![AlertAction::OpenLogs],
        }),
        "sound-capture-unavailable" => Some(UiAlert {
            kind: AlertKind::Warning,
            code: "sound-capture-unavailable".into(),
            title: "Som do computador não está sendo enviado".into(),
            message: "A sessão continua sem som. Confira o dispositivo de som deste computador."
                .into(),
            detail: None,
            actions: vec![AlertAction::OpenLogs],
        }),
        _ => None,
    }
}

fn extract_meaningful_stderr_line(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let is_error_like = [
        "error",
        "failed",
        "denied",
        "timeout",
        "falha",
        "recusad",
        "bloquead",
        "indispon",
        "permission",
        "panic",
        "panicked",
        "vt ",
        "decoder",
        "capture",
        "session_error",
        "udp-4343",
        "certificate",
    ]
    .iter()
    .any(|tok| lower.contains(tok));
    if !is_error_like {
        return None;
    }
    let redacted = session_log::redact(trimmed);
    let clipped: String = redacted.chars().take(220).collect();
    (!clipped.is_empty()).then_some(clipped)
}

fn classify_route_ip(ip: std::net::IpAddr) -> &'static str {
    match ip {
        std::net::IpAddr::V6(_) => "IPv6",
        std::net::IpAddr::V4(v4) => {
            if v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]) {
                "Tailscale"
            } else if v4.is_private() {
                "LAN"
            } else if v4.is_loopback() {
                "Local"
            } else {
                "IP público"
            }
        }
    }
}

fn format_missing_permissions_summary(missing: &[String]) -> Option<String> {
    if missing.is_empty() {
        return None;
    }
    let mut names = Vec::with_capacity(missing.len());
    for perm in missing {
        let label = match perm.as_str() {
            "screen_recording" => "Gravação de Tela",
            "accessibility" => "Acessibilidade",
            other => other,
        };
        if !names.contains(&label) {
            names.push(label);
        }
    }
    Some(format!("Permissão pendente no Host: {}", names.join(" e ")))
}

fn probe_host_missing_permissions(
    addrs: &[SocketAddr],
) -> std::collections::HashMap<SocketAddr, Vec<String>> {
    const INFO: &[u8] = b"STREAM-INFO-1";
    let mut out = std::collections::HashMap::new();
    let mut seen = std::collections::HashSet::new();
    for &addr in addrs.iter().take(32) {
        if !seen.insert(addr) {
            continue;
        }
        let bind_addr = if addr.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };
        let Ok(sock) = std::net::UdpSocket::bind(bind_addr) else {
            continue;
        };
        let _ = sock.set_read_timeout(Some(std::time::Duration::from_millis(250)));
        if sock.connect((addr.ip(), 4344)).is_err() {
            continue;
        }
        if sock.send(INFO).is_err() {
            continue;
        }
        let mut buf = [0u8; 1200];
        if let Ok(n) = sock.recv(&mut buf)
            && let Some(payload) = buf[..n].strip_prefix(INFO)
            && let Ok(info) = serde_json::from_slice::<RemoteHostInfo>(payload)
        {
            out.insert(addr, info.missing_permissions);
        }
    }
    out
}

#[derive(Default, Debug, PartialEq, Eq)]
struct ClientCatalog {
    mask: u8,
    nonce: Option<String>,
    names: Vec<String>,
    running: Vec<usize>,
    owned: Vec<usize>,
    last_result: Option<String>,
    last_index: Option<i32>,
}

impl ClientCatalog {
    fn clear(&mut self) {
        *self = Self::default();
    }
    fn set_extras(&mut self, mask: u8, nonce: &str) {
        self.mask = mask;
        self.nonce = Some(nonce.to_owned());
        if mask & 16 == 0 {
            self.names.clear();
            self.running.clear();
            self.owned.clear();
            self.last_result = None;
            self.last_index = None;
        }
    }
    fn apply_frame(&mut self, data: &[u8]) -> bool {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) else {
            return false;
        };
        match value {
            serde_json::Value::Array(items) => {
                if items.len() > 24 {
                    return false;
                }
                let mut names = Vec::with_capacity(items.len());
                for item in items {
                    let Some(s) = item.as_str() else {
                        return false;
                    };
                    if s.is_empty()
                        || s.len() > 64
                        || s.chars().any(|c| c.is_control() || c == '/' || c == '\\')
                    {
                        return false;
                    }
                    names.push(s.to_owned());
                }
                self.names = names;
                self.running.retain(|&i| i < self.names.len());
                self.owned.retain(|&i| i < self.names.len());
                true
            }
            serde_json::Value::Object(map) => {
                if map.get("v").and_then(serde_json::Value::as_u64) != Some(1) {
                    return false;
                }
                let parse_indices = |key: &str| -> Option<Vec<usize>> {
                    let arr = map.get(key)?.as_array()?;
                    let mut out = Vec::with_capacity(arr.len());
                    for v in arr {
                        let raw = v.as_u64()?;
                        let idx = usize::try_from(raw).ok()?;
                        if idx >= 24 || (!self.names.is_empty() && idx >= self.names.len()) {
                            return None;
                        }
                        if !out.contains(&idx) {
                            out.push(idx);
                        }
                    }
                    Some(out)
                };
                let Some(running) = parse_indices("running") else {
                    return false;
                };
                let Some(owned) = parse_indices("owned") else {
                    return false;
                };
                let result = map
                    .get("result")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                let index = match map.get("index").and_then(serde_json::Value::as_i64) {
                    Some(i) if (-1..24).contains(&i) => {
                        if i >= 0 && !self.names.is_empty() && (i as usize) >= self.names.len() {
                            return false;
                        }
                        Some(i as i32)
                    }
                    _ => return false,
                };
                self.running = running;
                self.owned = owned;
                self.last_result = result;
                self.last_index = index;
                true
            }
            _ => false,
        }
    }
    fn command_line(&self, byte: u8) -> Option<String> {
        if self.mask & 16 == 0 || !(byte < 24 || (32..56).contains(&byte)) {
            return None;
        }
        let idx = usize::from(byte % 32);
        if idx >= self.names.len() {
            return None;
        }
        if byte >= 32 && !self.owned.contains(&idx) {
            return None;
        }
        let nonce = self.nonce.as_deref()?;
        Some(format!("{nonce} 16 {}", B64.encode([byte])))
    }
}

fn playing(hosts: &[SocketAddr]) -> Vec<SocketAddr> {
    hosts
        .iter()
        .copied()
        .filter(|a| session_state::active(*a))
        .collect()
}

struct Lobby {
    simple: bool,
    settings: AppSettings,
    devices: devices::Devices,
    active: Vec<SocketAddr>,
    library: Library,
    saved_devices: SavedDevices,
    connecting_addr: Option<SocketAddr>,
    /// Profile the open session was started with.
    session_profile: String,
    connecting_cert: Option<String>,
    connecting_card: Option<String>,
    connecting_name: Option<String>,
    relayed: bool,
    relay_watch: Option<gpui::Task<()>>,
    confirm_forget: Option<SocketAddr>,
    focus: gpui::FocusHandle,
    tab: ViewTab,
    ui: ui::state::State,
    selected: usize,
    client_catalog: ClientCatalog,
    client_cmd: Option<std::sync::mpsc::SyncSender<String>>,
    cancel_client: Option<std::sync::mpsc::SyncSender<()>>,
    client_ip: String,
    use_password: bool,
    client_password: String,
    show_client_password: bool,
    lan_pw_addr: Option<SocketAddr>,
    lan_pw_input: String,
    show_lan_pw: bool,
    lan_pw_error: Option<String>,
    client_native_size: Option<(u16, u16)>,
    device_statuses: std::collections::HashMap<SocketAddr, quick::HostProbeResult>,
    host_missing_permissions: std::collections::HashMap<SocketAddr, Vec<String>>,
    initial_probe_done: bool,
    rename_addr: Option<SocketAddr>,
    rename_input: String,
    focus_field: ClientField,
    host_focus: HostField,
    pin_code: Option<String>,
    pin_request: Option<(String, String)>,
    host_pin_input: String,
    host_pin_perms: u32,
    host_pw_configured: bool,
    host_pw_input: String,
    show_host_pw: bool,
    host_pw_msg: String,
    host_peers: Vec<quick::HostPeer>,
    confirm_revoke_id: Option<String>,
    host_active_session: bool,
    scanning: bool,
    window_visible: bool,
    panel: Option<access_panel::Panel>,
    status: String,
    last_stage: String,
    stage_step: u8,
    stage_label: String,
    stage_connected: bool,
    connecting_started: Option<std::time::Instant>,
    last_elapsed_secs: u64,
    last_retry_addr: Option<SocketAddr>,
    last_client_stderr: Option<String>,
    client_alert: Option<UiAlert>,
    host_alert: Option<UiAlert>,
    host_alert_from_session: bool,
    copied_ip: Option<(String, std::time::Instant)>,
    routes: Vec<SocketAddr>,
    route: usize,
    discovered: Vec<quick::DiscoveredHost>,
    listener: Option<quick::Share>,
    request: Option<String>,
    availability: String,
    progress: Option<std::sync::mpsc::Receiver<String>>,
    sharing: Option<quick::Share>,
    confirm: bool,
    result: Option<std::sync::mpsc::Receiver<bool>>,
}

impl Lobby {
    fn host_bind_addr(&self) -> SocketAddr {
        "0.0.0.0:4343".parse().unwrap()
    }

    fn host_options(&self) -> Vec<(&'static str, String)> {
        let mut vars = self.devices.hardware_options();
        vars.push(("STREAM_PER_CLIENT_PERMS", "1".to_owned()));
        vars.push((
            "STREAM_DEFAULT_GRANT",
            self.settings.host.default_grant.clone(),
        ));
        if self.settings.host.max_bitrate_kbps > 0 {
            vars.push((
                "STREAM_HOST_MAX_KBPS",
                self.settings.host.max_bitrate_kbps.to_string(),
            ));
        }
        if self.settings.host.encoder_backend != "auto" {
            vars.push((
                "STREAM_ENCODER_BACKEND",
                self.settings.host.encoder_backend.clone(),
            ));
        }
        if self.settings.debug_logs {
            vars.push(("STREAM_DEBUG_LOG", "1".to_owned()));
        }
        vars
    }

    fn open_logs_folder(&mut self, for_host: bool) {
        match session_log::ensure_log_dir() {
            Ok(dir) => {
                let opened = {
                    #[cfg(windows)]
                    {
                        Command::new("explorer").arg(&dir).spawn().is_ok()
                    }
                    #[cfg(target_os = "macos")]
                    {
                        Command::new("open").arg(&dir).spawn().is_ok()
                    }
                    #[cfg(not(any(windows, target_os = "macos")))]
                    {
                        Command::new("xdg-open").arg(&dir).spawn().is_ok()
                    }
                };
                if opened {
                    let msg = format!("Pasta de logs aberta: {}", dir.display());
                    if for_host {
                        self.say_host(msg);
                    } else {
                        self.say(msg);
                    }
                } else {
                    let alert = UiAlert {
                        kind: AlertKind::Info,
                        code: "log-dir-path".into(),
                        title: "Pasta de logs de sessão".into(),
                        message: format!(
                            "Não foi possível abrir o gerenciador de arquivos automaticamente. Pasta: {}",
                            dir.display()
                        ),
                        detail: None,
                        actions: vec![],
                    };
                    if for_host {
                        self.say_host(format!("Logs em: {}", dir.display()));
                        self.host_alert = Some(alert);
                    } else {
                        self.say(format!("Logs em: {}", dir.display()));
                        self.client_alert = Some(alert);
                    }
                }
            }
            Err(e) => {
                let alert = UiAlert {
                    kind: AlertKind::Warning,
                    code: "log-dir-error".into(),
                    title: "Pasta de logs indisponível".into(),
                    message: format!("Não foi possível preparar a pasta de logs: {e}"),
                    detail: None,
                    actions: vec![],
                };
                if for_host {
                    self.say_host(alert.message.clone());
                    self.host_alert = Some(alert);
                } else {
                    self.say(alert.message.clone());
                    self.client_alert = Some(alert);
                }
            }
        }
    }

    fn copy_host_ip(&mut self, ip: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(ip.clone()));
        self.copied_ip = Some((ip.clone(), std::time::Instant::now()));
        self.say_host(format!("IP {ip} copiado."));
        cx.notify();
    }

    fn retry_client_connection(&mut self, force_h264: bool, cx: &mut Context<Self>) {
        if force_h264 {
            self.settings.use_h264();
            let _ = self.settings.save();
            session_log::info("launcher", "retry_h264_420 enabled by user");
        }
        if self.result.is_some() {
            self.cancel_active_client();
        }
        let target = self.last_retry_addr.or_else(|| self.resolve_client_addr());
        if let Some(addr) = target {
            self.start_client_connection(
                addr,
                LaunchMode::Artemis {
                    client_name: local_client_name(),
                },
            );
        } else {
            self.status = "Informe ou selecione um computador antes de tentar novamente.".into();
        }
        cx.notify();
    }

    fn persist_and_apply_host_settings(&mut self) {
        self.devices.sync_to_settings(&mut self.settings.host);
        let _ = self.settings.save();
        self.restart_idle_host();
    }

    fn restart_idle_host(&mut self) {
        if !self.host_active_session
            && self.sharing.is_none()
            && self.listener.is_some()
            && self.pin_request.is_none()
            && self.request.is_none()
        {
            self.available();
        }
    }

    /// Fills the device lists after the window is up. Listening at launch waits for them, so
    /// the host starts with everything it can offer.
    fn load_hardware(&mut self, listen: bool, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async { devices::probe_hardware() })
                .await;
            let _ = this.update(cx, move |s, cx| {
                s.devices.apply_hardware(found);
                if s.listener.is_some() {
                    s.restart_idle_host();
                } else if listen && s.sharing.is_none() && s.availability.is_empty() {
                    s.available();
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_host_peers(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let (peers, pw_set) = cx
                .background_executor()
                .spawn(async {
                    (
                        quick::host_permissions().unwrap_or_default(),
                        quick::host_password_status(),
                    )
                })
                .await;
            let _ = this.update(cx, move |s, cx| {
                s.host_peers = peers;
                s.host_pw_configured = pw_set;
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_host_peer_perm(&mut self, peer: quick::HostPeer, bit: u32, cx: &mut Context<Self>) {
        let new_mask = peer.perms_mask() ^ bit;
        let hex = format!("0x{new_mask:x}");
        if let Some(item) = self.host_peers.iter_mut().find(|p| p.id == peer.id) {
            item.perms = hex.clone();
            item.profile = if new_mask & quick::PERM_CONTROL != 0 {
                "Desktop".into()
            } else {
                "View".into()
            };
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(
                    async move { quick::set_host_peer_perms(&peer.id, &peer.revision, new_mask) },
                )
                .await;
            let _ = this.update(cx, move |s, cx| {
                match res {
                    Ok(()) => s.availability = "Permissões do dispositivo atualizadas.".into(),
                    Err(e) => {
                        s.availability = e.to_string();
                        s.refresh_host_peers(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn revoke_host_peer(&mut self, peer: quick::HostPeer, cx: &mut Context<Self>) {
        if self.confirm_revoke_id.as_deref() != Some(peer.id.as_str()) {
            self.confirm_revoke_id = Some(peer.id);
            cx.notify();
            return;
        }
        self.confirm_revoke_id = None;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { quick::revoke_host_peer(&peer.id, &peer.revision) })
                .await;
            let _ = this.update(cx, move |s, cx| {
                match res {
                    Ok(()) => {
                        s.say_host("Dispositivo revogado.");
                        s.refresh_host_peers(cx);
                    }
                    Err(e) => s.say_host(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_host_password(&mut self, cx: &mut Context<Self>) {
        let pw = self.host_pw_input.trim().to_owned();
        if !stream_access::valid_host_password(&pw) {
            self.host_pw_msg = "Use de 4 a 128 caracteres sem espaços nas pontas.".into();
            cx.notify();
            return;
        }
        self.host_pw_msg = "Salvando senha…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { quick::set_host_password(&pw) })
                .await;
            let _ = this.update(cx, move |s, cx| {
                match res {
                    Ok(()) => {
                        s.host_pw_configured = true;
                        s.host_pw_input.clear();
                        s.show_host_pw = false;
                        s.host_focus = HostField::None;
                        s.host_pw_msg =
                            "Senha permanente salva. Já ativa para novas conexões.".into();
                        if matches!(s.ui.modal, Some(ui::state::Modal::HostPassword)) {
                            s.ui.modal = None;
                            s.toast("Senha permanente salva.");
                        }
                    }
                    Err(e) => s.host_pw_msg = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_host_password(&mut self, cx: &mut Context<Self>) {
        self.host_pw_msg = "Removendo senha…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { quick::clear_host_password() })
                .await;
            let _ = this.update(cx, move |s, cx| {
                match res {
                    Ok(()) => {
                        s.host_pw_configured = false;
                        s.host_pw_input.clear();
                        s.host_pw_msg = "Senha permanente removida.".into();
                        s.toast("Senha permanente removida.");
                    }
                    Err(e) => s.host_pw_msg = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_host_pin(&mut self, deny: bool) {
        if self.pin_request.is_none() {
            return;
        }
        let Some(host) = self.listener.as_mut() else {
            self.pin_request = None;
            return;
        };
        if deny {
            let _ = host.reply("pin-deny");
            self.pin_request = None;
            self.host_pin_input.clear();
            self.host_focus = HostField::None;
            self.availability = "Pareamento recusado.".into();
            return;
        }
        let pin = self.host_pin_input.trim().to_owned();
        if !stream_access::valid_pin(&pin) {
            self.availability = "Digite os 4 dígitos exibidos no cliente.".into();
            return;
        }
        let cmd = format!("pin {pin} 0x{:x}", self.host_pin_perms & quick::PERM_ALL);
        let _ = host.reply(&cmd);
        self.pin_request = None;
        self.host_pin_input.clear();
        self.host_focus = HostField::None;
        self.availability = "Verificando PIN…".into();
    }

    fn resolve_client_addr(&self) -> Option<SocketAddr> {
        let raw = self.client_ip.trim();
        if raw.is_empty() {
            self.saved_devices
                .devices
                .iter()
                .find(|d| self.discovered.iter().any(|h| h.address == d.address))
                .map(|d| d.address)
                .or_else(|| self.discovered.first().map(|h| h.address))
                .or_else(|| self.saved_devices.devices.first().map(|d| d.address))
        } else {
            stream_access::lan::destination(raw)
        }
    }

    fn cancel_active_client(&mut self) {
        if let Some(tx) = self.cancel_client.take() {
            let _ = tx.try_send(());
        }
        self.progress = None;
        self.result = None;
        self.client_cmd = None;
        self.pin_code = None;
        self.connecting_addr = None;
        self.connecting_cert = None;
        self.connecting_card = None;
        self.connecting_name = None;
        self.stop_relay_watch();
        self.stage_step = 0;
        self.stage_label.clear();
        self.stage_connected = false;
        self.connecting_started = None;
        self.last_elapsed_secs = 0;
        self.client_catalog.clear();
        self.cancel_lan_password_prompt();
        self.last_stage = "cancelled".into();
        self.status = "Conexão encerrada.".into();
        self.drop_stale_alert();
    }

    /// Asks once on connecting and every 30 s whether the session goes through a relay.
    fn watch_relay(&mut self, cx: &mut Context<Self>) {
        let Some(ip) = self
            .connecting_addr
            .map(|a| a.ip())
            .filter(|ip| quick::tailscale_ip(*ip))
        else {
            return;
        };
        if self.relay_watch.is_some() {
            return;
        }
        self.relay_watch = Some(cx.spawn(async move |this, cx| {
            loop {
                let relayed = cx
                    .background_executor()
                    .spawn(async move { quick::relayed(ip) })
                    .await;
                let alive = this.update(cx, |s, cx| {
                    if s.relayed != relayed {
                        s.relayed = relayed;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(30))
                    .await;
            }
        }));
    }

    // Dropping the task cancels it, so a late answer cannot reach the next session.
    fn stop_relay_watch(&mut self) {
        self.relay_watch = None;
        self.relayed = false;
    }

    fn connect_client(&mut self, cx: &mut Context<Self>) {
        if self.result.is_some() {
            self.cancel_active_client();
            cx.notify();
            return;
        }
        self.focus_field = ClientField::None;
        let Some(addr) = self.resolve_client_addr() else {
            self.ui.ip_error = true;
            self.status =
                "Digite ou escolha um endereço IPv4 ou IPv6 válido (ex.: 192.168.1.50, 100.x.y.z ou IP público)."
                    .into();
            cx.notify();
            return;
        };
        if self.client_ip.trim().is_empty() {
            self.client_ip = addr.ip().to_string();
        }
        if self.use_password {
            let pw = self.client_password.trim().to_owned();
            if !stream_access::valid_host_password(&pw) {
                self.status = "Digite a senha permanente do host (4 a 128 caracteres).".into();
                cx.notify();
                return;
            }
            self.start_client_connection(
                addr,
                LaunchMode::HostPassword {
                    password: pw,
                    client_name: local_client_name(),
                },
            );
            self.client_password.clear();
        } else {
            self.start_client_connection(
                addr,
                LaunchMode::Artemis {
                    client_name: local_client_name(),
                },
            );
        }
        cx.notify();
    }

    fn commit_rename_device(&mut self) {
        if let Some(addr) = self.rename_addr.take() {
            let _ = self.saved_devices.rename(addr, &self.rename_input);
        }
        self.rename_input.clear();
        self.focus_field = ClientField::None;
    }

    fn effective_client_dims(&self) -> (u16, u16) {
        let (base_w, base_h) = match self.settings.client.resolution.as_str() {
            "client_native" | "client_safe" => self.client_native_size.unwrap_or((0, 0)),
            "custom" => (
                self.settings.client.custom_width,
                self.settings.client.custom_height,
            ),
            other => stream_access::profile::resolution_dims(other),
        };
        stream_access::profile::scaled_dims(base_w, base_h, self.settings.client.resolution_scale)
    }

    fn open_benchmark_html(&mut self) {
        let mut candidates = vec![std::path::PathBuf::from("benchmark.html")];
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            candidates.push(dir.join("benchmark.html"));
            if let Some(root) = dir.parent().and_then(|p| p.parent()) {
                candidates.push(root.join("benchmark.html"));
            }
        }
        if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
            #[cfg(target_os = "macos")]
            let _ = Command::new("open").arg(&found).spawn();
            #[cfg(windows)]
            let _ = Command::new("cmd")
                .args(["/C", "start", "", &found.to_string_lossy()])
                .spawn();
            #[cfg(target_os = "linux")]
            let _ = Command::new("xdg-open").arg(&found).spawn();
            self.say(format!("Abrindo {}", found.display()));
        } else {
            self.say("Execute `python3 ferramentas/benchmark.py` para gerar benchmark.html.");
        }
    }

    fn start_client_connection(&mut self, addr: SocketAddr, mode: LaunchMode) {
        if session_state::active(addr) {
            self.status = "Sessão já aberta.".into();
            return;
        }
        self.cancel_lan_password_prompt();
        let mut target = self.library.hosts[0].clone();
        target.address = addr;
        target.paired = None;
        target.listen = self.settings.client.audio;
        target.overlay = self.settings.client.overlay;
        let known_name = self
            .discovered
            .iter()
            .find(|h| h.address == addr)
            .map(|h| h.name.clone());
        self.confirm_forget = None;
        self.client_ip = addr.ip().to_string();
        self.pin_code = None;
        self.last_stage.clear();
        self.ui.alert_stale = self.client_alert.is_some();
        self.ui.ip_error = false;
        self.last_client_stderr = None;
        self.last_retry_addr = Some(addr);
        self.client_catalog.clear();
        let (tx, rx) = std::sync::mpsc::channel();
        match launch(
            &target,
            &self.settings.client,
            &self.settings.profile_title(&self.settings.profile),
            self.client_native_size,
            mode,
            self.settings.debug_logs,
            Some(tx),
        ) {
            Ok((result, cmd_tx, cancel_tx)) => {
                self.connecting_addr = Some(addr);
                self.session_profile = self.settings.profile.clone();
                self.connecting_cert = None;
                self.connecting_card = None;
                self.connecting_name = known_name;
                self.stage_step = 1;
                self.stage_label = "Procurando computador na rede…".into();
                self.stage_connected = false;
                self.connecting_started = Some(std::time::Instant::now());
                self.last_elapsed_secs = 0;
                self.status = format!("Conectando a {}…", addr.ip());
                self.progress = Some(rx);
                self.result = Some(result);
                self.client_cmd = cmd_tx;
                self.cancel_client = Some(cancel_tx);
            }
            Err(err) => {
                let detail = session_log::redact(&err.to_string());
                self.status = "Não foi possível iniciar o cliente.".into();
                self.ui.alert_stale = false;
                self.client_alert = Some(UiAlert {
                    kind: AlertKind::Error,
                    code: "launch-failed".into(),
                    title: "Não foi possível iniciar o cliente".into(),
                    message: "Verifique se o executável stream está presente e tente novamente."
                        .into(),
                    detail: Some(detail),
                    actions: vec![AlertAction::Retry, AlertAction::OpenLogs],
                });
            }
        }
    }

    fn open_lan_password_prompt(&mut self, addr: SocketAddr, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        if self.lan_pw_addr != Some(addr) {
            self.lan_pw_addr = Some(addr);
            self.lan_pw_input.clear();
            self.show_lan_pw = false;
            self.lan_pw_error = None;
        }
        self.focus_field = ClientField::DiscoveredPassword;
        cx.notify();
    }

    fn cancel_lan_password_prompt(&mut self) {
        self.lan_pw_addr = None;
        self.lan_pw_input.clear();
        self.show_lan_pw = false;
        self.lan_pw_error = None;
        if self.focus_field == ClientField::DiscoveredPassword {
            self.focus_field = ClientField::None;
        }
    }

    fn reconcile_lan_password_prompt(&mut self) {
        if let Some(addr) = self.lan_pw_addr {
            let saved: Vec<SocketAddr> = self
                .saved_devices
                .devices
                .iter()
                .map(|d| d.address)
                .collect();
            if should_clear_lan_password_prompt(addr, &saved, &self.discovered) {
                self.cancel_lan_password_prompt();
            }
        }
    }

    fn submit_lan_password(&mut self, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        let Some(addr) = self.lan_pw_addr else {
            return;
        };
        let pw = self.lan_pw_input.trim().to_owned();
        if !stream_access::valid_host_password(&pw) {
            let msg = "Digite a senha permanente do host (4 a 128 caracteres).";
            self.lan_pw_error = Some(msg.into());
            self.status = msg.into();
            cx.notify();
            return;
        }
        self.cancel_lan_password_prompt();
        self.start_client_connection(
            addr,
            LaunchMode::HostPassword {
                password: pw,
                client_name: local_client_name(),
            },
        );
        cx.notify();
    }

    fn join(&mut self, addr: SocketAddr, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        self.start_client_connection(
            addr,
            LaunchMode::Artemis {
                client_name: local_client_name(),
            },
        );
        cx.notify();
    }

    fn run_scan_now(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        let saved_addrs: Vec<SocketAddr> = self
            .saved_devices
            .devices
            .iter()
            .map(|d| d.address)
            .collect();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (list, probes, missing_perms) = cx
                .background_executor()
                .spawn(async move {
                    let list = quick::scan_info(true);
                    let probes = quick::probe_hosts(&saved_addrs);
                    let mut online_addrs: Vec<SocketAddr> =
                        list.iter().map(|h| h.address).collect();
                    for p in &probes {
                        if p.online
                            && let Ok(addr) = p.endpoint.parse::<SocketAddr>()
                        {
                            online_addrs.push(addr);
                        }
                    }
                    let missing_perms = probe_host_missing_permissions(&online_addrs);
                    (list, probes, missing_perms)
                })
                .await;
            let _ = this.update(cx, move |s, cx| {
                s.scanning = false;
                s.initial_probe_done = true;
                if s.client_ip.trim().is_empty() && list.len() == 1 {
                    s.client_ip = list[0].address.ip().to_string();
                }
                for p in probes {
                    if let Ok(addr) = p.endpoint.parse::<SocketAddr>() {
                        if p.online
                            && !p.name.is_empty()
                            && let Some(dev) =
                                s.saved_devices.devices.iter().find(|d| d.address == addr)
                            && dev.name.trim().is_empty()
                        {
                            let _ = s.saved_devices.rename(addr, &p.name);
                        }
                        s.device_statuses.insert(addr, p);
                    }
                }
                for (addr, perms) in missing_perms {
                    if perms.is_empty() {
                        s.host_missing_permissions.remove(&addr);
                    } else {
                        s.host_missing_permissions.insert(addr, perms);
                    }
                }
                s.discovered = list;
                s.reconcile_lan_password_prompt();
                cx.notify();
            });
        })
        .detach();
    }

    fn run_diagnose(&mut self, cx: &mut Context<Self>) {
        if self.ui.logs.diag_running {
            return;
        }
        let exe = std::env::current_exe()
            .ok()
            .map(|p| p.with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX)));
        let Some(exe) = exe else {
            self.say("Não foi possível localizar stream.");
            cx.notify();
            return;
        };
        let stamp = unix_now();
        let out = std::env::temp_dir().join(format!("stream-diagnostic-{stamp}.json"));
        let filename = out
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "diagnostic.json".into());
        self.status = "Gerando diagnóstico…".into();
        self.ui.logs.diag_running = true;
        cx.notify();
        let report = out.clone();
        cx.spawn(async move |this, cx| {
            let ok = cx
                .background_executor()
                .spawn(async move {
                    let mut cmd = Command::new(exe);
                    quick::quiet(&mut cmd);
                    cmd.arg("diagnose")
                        .arg(&out)
                        .status()
                        .is_ok_and(|s| s.success())
                })
                .await;
            let _ = this.update(cx, move |s, cx| {
                s.ui.logs.diag_running = false;
                if ok {
                    if let Ok(json) = std::fs::read_to_string(&report) {
                        s.ui.logs.diag = ui::logs::parse_diag(json, filename.clone());
                    }
                    s.say(format!("Diagnóstico salvo: {filename}"));
                } else {
                    s.say("Falha ao gerar diagnóstico.");
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn forget_saved(&mut self, addr: SocketAddr, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        if self.confirm_forget != Some(addr) {
            self.confirm_forget = Some(addr);
            self.status = format!("Clique novamente para esquecer {}.", addr.ip());
            cx.notify();
            return;
        }
        self.confirm_forget = None;
        match self.saved_devices.forget(addr) {
            Ok(Some(removed)) => {
                if let Some(vault_id) = removed.vault_id()
                    && let Ok(exe) = std::env::current_exe()
                {
                    let mut cmd = Command::new(
                        exe.with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX)),
                    );
                    quick::quiet(&mut cmd);
                    let _ = cmd.args(["pair-delete", &vault_id]).status();
                }
                self.status = format!("Dispositivo {} removido.", removed.address.ip());
            }
            Ok(None) => {}
            Err(_) => self.status = "Não foi possível atualizar os dispositivos salvos.".into(),
        }
        cx.notify();
    }

    fn available(&mut self) {
        self.request = None;
        self.pin_request = None;
        self.host_active_session = false;
        self.host_alert_from_session = false;
        self.devices.clear();
        self.listener = None;
        let bind_addr = self.host_bind_addr();
        self.listener = quick::Share::configured(bind_addr, "available", &self.host_options()).ok();
        if self.listener.is_some() {
            self.availability = "Recebendo conexões".into();
            if self
                .host_alert
                .as_ref()
                .is_some_and(|a| a.code == "host-bind-failed")
            {
                self.host_alert = None;
            }
        } else {
            self.availability = "Não foi possível iniciar o servidor (porta 4343/4344)".into();
            self.host_alert = Some(UiAlert {
                kind: AlertKind::Error,
                code: "host-bind-failed".into(),
                title: "Não foi possível iniciar o servidor Host".into(),
                message: "Verifique se outro aplicativo está usando as portas UDP 4343/4344."
                    .into(),
                detail: None,
                actions: vec![AlertAction::OpenLogs],
            });
        }
    }

    fn send_catalog_cmd(&mut self, byte: u8) {
        if let Some(line) = self.client_catalog.command_line(byte)
            && let Some(tx) = self.client_cmd.as_ref()
            && tx.try_send(line).is_err()
        {
            self.status = "Canal ocupado. Tente novamente.".into();
        }
    }

    fn handle_key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let simple = self.simple;
        if self.panel.is_some() || !simple {
            self.act(key, cx);
            return;
        }
        let cmd_mod = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        if self.overlay_key(event, cx) {
            return;
        }
        // Com um modal na tela, Esc e Enter são dele e nada vaza para a página de trás.
        let modal = self.modal_open();
        if modal {
            match key {
                "escape" => {
                    self.close_modal();
                    cx.notify();
                    return;
                }
                "enter" => {
                    self.submit_modal(cx);
                    return;
                }
                _ => {}
            }
        }
        let host_field = match self.host_focus {
            HostField::Pin => !modal && self.tab == ViewTab::Host,
            HostField::PermanentPassword => modal,
            HostField::CatalogPath => !modal && self.tab == ViewTab::Settings,
            HostField::None => false,
        };
        if host_field {
            match self.host_focus {
                HostField::Pin => {
                    match key {
                        "escape" => {
                            self.host_focus = HostField::None;
                            cx.notify();
                            return;
                        }
                        "enter" => {
                            self.submit_host_pin(false);
                            cx.notify();
                            return;
                        }
                        "backspace" => {
                            if self.host_pin_input.pop().is_some() {
                                cx.notify();
                            }
                            return;
                        }
                        "v" if cmd_mod => {
                            let pasted = cx
                                .read_from_clipboard()
                                .and_then(|i| i.text())
                                .unwrap_or_default();
                            let clean = filter_pin_chars(pasted.trim());
                            if !clean.is_empty() {
                                self.host_pin_input = clean;
                                cx.notify();
                            }
                            return;
                        }
                        _ => {}
                    }
                    if cmd_mod || event.keystroke.modifiers.alt {
                        return;
                    }
                    if let Some(raw) = event
                        .keystroke
                        .key_char
                        .as_deref()
                        .or((key.len() == 1).then_some(key))
                    {
                        let digits = filter_pin_chars(raw);
                        for ch in digits.chars() {
                            if self.host_pin_input.len() < 4 {
                                self.host_pin_input.push(ch);
                            }
                        }
                        cx.notify();
                    }
                    return;
                }
                HostField::PermanentPassword => {
                    match key {
                        "backspace" => {
                            if self.host_pw_input.pop().is_some() {
                                cx.notify();
                            }
                            return;
                        }
                        "v" if cmd_mod => {
                            let pasted = cx
                                .read_from_clipboard()
                                .and_then(|i| i.text())
                                .unwrap_or_default();
                            self.host_pw_input = pasted
                                .trim()
                                .chars()
                                .filter(|c| !c.is_control())
                                .take(128)
                                .collect();
                            cx.notify();
                            return;
                        }
                        _ => {}
                    }
                    if cmd_mod || event.keystroke.modifiers.alt {
                        return;
                    }
                    if let Some(raw) = event
                        .keystroke
                        .key_char
                        .as_deref()
                        .or((key.len() == 1).then_some(key))
                    {
                        for ch in raw.chars() {
                            if !ch.is_control() && self.host_pw_input.len() < 128 {
                                self.host_pw_input.push(ch);
                            }
                        }
                        cx.notify();
                    }
                    return;
                }
                HostField::CatalogPath => {
                    match key {
                        "escape" => self.host_focus = HostField::None,
                        "enter" => self.apply_catalog(false, cx),
                        "backspace" => {
                            self.ui.catalog_path.pop();
                        }
                        "v" if cmd_mod => {
                            if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                                self.ui.catalog_path = text
                                    .trim()
                                    .trim_matches('"')
                                    .chars()
                                    .filter(|c| !c.is_control())
                                    .take(1024)
                                    .collect();
                            }
                        }
                        _ if cmd_mod || event.keystroke.modifiers.alt => {}
                        _ => {
                            if let Some(raw) = event
                                .keystroke
                                .key_char
                                .as_deref()
                                .or((key.len() == 1).then_some(key))
                            {
                                for ch in raw.chars() {
                                    if !ch.is_control() && self.ui.catalog_path.len() < 1024 {
                                        self.ui.catalog_path.push(ch);
                                    }
                                }
                            }
                        }
                    }
                    cx.notify();
                    return;
                }
                HostField::None => {}
            }
        }

        let client_field = match self.focus_field {
            ClientField::Ip | ClientField::Password => !modal && self.tab == ViewTab::Client,
            ClientField::DiscoveredPassword | ClientField::RenameDevice => modal,
            ClientField::None => false,
        };
        if client_field {
            match self.focus_field {
                ClientField::Ip => {
                    match key {
                        "escape" => {
                            self.focus_field = ClientField::None;
                            cx.notify();
                            return;
                        }
                        "enter" => {
                            self.connect_client(cx);
                            return;
                        }
                        "backspace" => {
                            self.ui.ip_error = false;
                            if self.client_ip.pop().is_some() {
                                cx.notify();
                            }
                            return;
                        }
                        "v" if cmd_mod => {
                            let pasted = cx
                                .read_from_clipboard()
                                .and_then(|i| i.text())
                                .unwrap_or_default();
                            let clean = filter_ip_chars(pasted.trim());
                            if !clean.is_empty() {
                                self.ui.ip_error = false;
                                self.client_ip = clean;
                                cx.notify();
                            }
                            return;
                        }
                        _ => {}
                    }
                    if cmd_mod || event.keystroke.modifiers.alt {
                        return;
                    }
                    if let Some(raw) = event
                        .keystroke
                        .key_char
                        .as_deref()
                        .or((key.len() == 1).then_some(key))
                    {
                        let clean = filter_ip_chars(raw);
                        if !clean.is_empty() && self.client_ip.len() < 64 {
                            self.ui.ip_error = false;
                            let avail = 64 - self.client_ip.len();
                            self.client_ip.extend(clean.chars().take(avail));
                            cx.notify();
                        }
                    }
                    return;
                }
                ClientField::Password => {
                    match key {
                        "escape" => {
                            self.focus_field = ClientField::None;
                            cx.notify();
                            return;
                        }
                        "enter" => {
                            self.connect_client(cx);
                            return;
                        }
                        "backspace" => {
                            if self.client_password.pop().is_some() {
                                cx.notify();
                            }
                            return;
                        }
                        "v" if cmd_mod => {
                            let pasted = cx
                                .read_from_clipboard()
                                .and_then(|i| i.text())
                                .unwrap_or_default();
                            self.client_password = pasted
                                .trim()
                                .chars()
                                .filter(|c| !c.is_control())
                                .take(128)
                                .collect();
                            cx.notify();
                            return;
                        }
                        _ => {}
                    }
                    if cmd_mod || event.keystroke.modifiers.alt {
                        return;
                    }
                    if let Some(raw) = event
                        .keystroke
                        .key_char
                        .as_deref()
                        .or((key.len() == 1).then_some(key))
                    {
                        for ch in raw.chars() {
                            if !ch.is_control() && self.client_password.len() < 128 {
                                self.client_password.push(ch);
                            }
                        }
                        cx.notify();
                    }
                    return;
                }
                ClientField::DiscoveredPassword => {
                    match key {
                        "backspace" => {
                            if self.lan_pw_input.pop().is_some() {
                                self.lan_pw_error = None;
                                cx.notify();
                            }
                            return;
                        }
                        "v" if cmd_mod => {
                            let pasted = cx
                                .read_from_clipboard()
                                .and_then(|i| i.text())
                                .unwrap_or_default();
                            self.lan_pw_input = sanitize_password_paste(&pasted);
                            self.lan_pw_error = None;
                            cx.notify();
                            return;
                        }
                        _ => {}
                    }
                    if cmd_mod || event.keystroke.modifiers.alt {
                        return;
                    }
                    if let Some(raw) = event
                        .keystroke
                        .key_char
                        .as_deref()
                        .or((key.len() == 1).then_some(key))
                    {
                        let before = self.lan_pw_input.len();
                        append_password_chars(&mut self.lan_pw_input, raw);
                        if self.lan_pw_input.len() != before {
                            self.lan_pw_error = None;
                            cx.notify();
                        }
                    }
                    return;
                }
                ClientField::RenameDevice => {
                    if key == "backspace" {
                        self.rename_input.pop();
                        cx.notify();
                        return;
                    }
                    if cmd_mod || event.keystroke.modifiers.alt {
                        return;
                    }
                    if let Some(raw) = event
                        .keystroke
                        .key_char
                        .as_deref()
                        .or((key.len() == 1).then_some(key))
                    {
                        for ch in raw.chars() {
                            if !ch.is_control() && self.rename_input.len() < 48 {
                                self.rename_input.push(ch);
                            }
                        }
                        cx.notify();
                    }
                    return;
                }
                ClientField::None => {}
            }
        }
        if modal {
            return;
        }

        if key == "escape" {
            self.focus_field = ClientField::None;
            self.host_focus = HostField::None;
        } else if !cmd_mod
            && !event.keystroke.modifiers.alt
            && (key == "/" || event.keystroke.key_char.as_deref() == Some("/"))
        {
            self.toggle_palette();
            cx.notify();
            return;
        }
        self.act(key, cx);
        cx.notify();
    }

    fn act(&mut self, key: &str, cx: &mut Context<Self>) {
        if key != "screen" {
            self.confirm = false;
        }
        let fixed = match key {
            "client-mode-desktop" | "client-mode-game" => "session",
            "client-toggle-yuv444" => "yuv444",
            "client-toggle-vsync" => "vsync",
            "client-mouse-auto" | "client-mouse-absolute" | "client-mouse-relative" => "mouse",
            _ => "",
        };
        if self.settings.is_fixed(fixed) {
            return;
        }
        let address = self.routes[self.route];
        if key.starts_with("tab-") || key.starts_with("focus-") {
            self.commit_number();
            self.ui.menu = None;
        }
        if key.starts_with("tab-") {
            if !(key == "tab-client" && self.tab == ViewTab::Client) {
                self.ui.order.clear();
            }
            if key != "tab-client" {
                self.cancel_lan_password_prompt();
            }
            self.focus_field = ClientField::None;
            self.host_focus = HostField::None;
        }
        match key {
            "tab-client" => self.tab = ViewTab::Client,
            "tab-host" => {
                if self.pin_request.is_some() {
                    self.host_focus = HostField::Pin;
                }
                self.tab = ViewTab::Host;
                self.refresh_host_peers(cx);
            }
            "tab-session" => self.tab = ViewTab::Session,
            "tab-settings" => {
                self.tab = ViewTab::Settings;
                if self.ui.scope == ui::state::Scope::Host {
                    self.devices.refresh_hardware();
                }
            }
            "tab-logs" => {
                self.tab = ViewTab::Logs;
                self.refresh_logs(cx);
            }
            "escape" if self.panel.is_none() && self.simple => {
                self.ui.palette = None;
                self.ui.menu = None;
                self.close_modal();
            }
            "focus-ip" => self.focus_field = ClientField::Ip,
            "focus-client-pw" => self.focus_field = ClientField::Password,
            "focus-lan-pw" if self.result.is_none() && self.lan_pw_addr.is_some() => {
                self.focus_field = ClientField::DiscoveredPassword;
            }
            "toggle-show-lan-pw" => self.show_lan_pw = !self.show_lan_pw,
            "focus-host-pin" => self.host_focus = HostField::Pin,
            "focus-host-pw" => self.host_focus = HostField::PermanentPassword,
            "open-benchmark" => self.open_benchmark_html(),
            "toggle-use-password" => {
                self.use_password = !self.use_password;
                self.focus_field = if self.use_password {
                    ClientField::Password
                } else {
                    ClientField::None
                };
            }
            "toggle-show-client-pw" => self.show_client_password = !self.show_client_password,
            "toggle-show-host-pw" => self.show_host_pw = !self.show_host_pw,
            "pin-confirm" => self.submit_host_pin(false),
            "pin-deny" => self.submit_host_pin(true),
            "host-pw-remove" => return self.remove_host_password(cx),
            "host-refresh-peers" => return self.refresh_host_peers(cx),
            "host-toggle-auto" => {
                self.settings.host.auto_listen = !self.settings.host.auto_listen;
                let _ = self.settings.save();
            }
            "host-toggle-grant" => {
                self.settings.host.default_grant = if self.settings.host.default_grant_is_desktop()
                {
                    "view".into()
                } else {
                    "desktop".into()
                };
                self.host_pin_perms = if self.settings.host.default_grant_is_desktop() {
                    quick::PERM_ALL
                } else {
                    0
                };
                self.persist_and_apply_host_settings();
            }
            "client-display-host" => {
                self.settings.client.display_target = "host".into();
                self.settings.client.match_host_display = false;
                let _ = self.settings.save();
            }
            "client-display-match" => {
                self.settings.client.display_target = "host_match".into();
                self.settings.client.match_host_display = true;
                let _ = self.settings.save();
            }
            "client-display-virtual" => {
                self.settings.client.display_target = "virtual".into();
                self.settings.client.match_host_display = false;
                let _ = self.settings.save();
            }
            "new-profile" => {
                self.commit_number();
                if self.settings.profiles.len() < settings::AppSettings::MAX_PROFILES {
                    self.open_profile_name(None);
                } else {
                    self.toast("Limite de perfis atingido. Exclua um para criar outro.");
                }
            }
            "client-mode-desktop" => {
                self.settings.client.session_mode = "desktop".into();
                let _ = self.settings.save();
            }
            "client-mode-game" => {
                self.settings.client.session_mode = "game".into();
                let _ = self.settings.save();
            }
            "client-toggle-yuv444" => {
                self.settings.client.yuv444 = !self.settings.client.yuv444;
                let _ = self.settings.save();
            }
            "client-toggle-vsync" => {
                self.settings.client.vsync = !self.settings.client.vsync;
                let _ = self.settings.save();
            }
            "client-toggle-frame-pacing" => {
                self.settings.client.frame_pacing = !self.settings.client.frame_pacing;
                let _ = self.settings.save();
            }
            "client-toggle-fullscreen" => {
                let next = !self.settings.client.fullscreen;
                self.settings.client.fullscreen = next;
                self.settings.client.window_mode =
                    if next { "fullscreen" } else { "windowed" }.into();
                let _ = self.settings.save();
            }
            "client-cycle-audio-channels" => {
                self.settings.client.audio_channels =
                    if self.settings.client.audio_channels == "5.1" {
                        "stereo"
                    } else {
                        "5.1"
                    }
                    .into();
                let _ = self.settings.save();
            }
            "client-toggle-hdr" => {
                self.settings.client.hdr = !self.settings.client.hdr;
                let _ = self.settings.save();
            }
            "client-mouse-auto" => {
                self.settings.client.pointer_mode = "auto".into();
                let _ = self.settings.save();
            }
            "client-mouse-absolute" => {
                self.settings.client.pointer_mode = "absolute".into();
                let _ = self.settings.save();
            }
            "client-mouse-relative" => {
                self.settings.client.pointer_mode = "relative".into();
                let _ = self.settings.save();
            }
            "client-shortcuts-never" => {
                self.settings.client.capture_system_shortcuts = "never".into();
                let _ = self.settings.save();
            }
            "client-shortcuts-fullscreen" => {
                self.settings.client.capture_system_shortcuts = "fullscreen".into();
                let _ = self.settings.save();
            }
            "client-shortcuts-always" => {
                self.settings.client.capture_system_shortcuts = "always".into();
                let _ = self.settings.save();
            }
            "open-client-settings" => {
                self.ui.scope = ui::state::Scope::Client;
                return self.act("tab-settings", cx);
            }
            "client-toggle-mute-host" => {
                self.settings.client.mute_host = !self.settings.client.mute_host;
                let _ = self.settings.save();
            }
            "client-toggle-only-virtual" => {
                self.settings.client.only_virtual = !self.settings.client.only_virtual;
                let _ = self.settings.save();
            }
            "client-toggle-audio" => {
                self.settings.client.audio = !self.settings.client.audio;
                let _ = self.settings.save();
            }
            "client-toggle-overlay" => {
                self.settings.client.overlay = !self.settings.client.overlay;
                let _ = self.settings.save();
            }
            "client-toggle-mic" => {
                self.settings.client.microphone = !self.settings.client.microphone;
                let _ = self.settings.save();
            }
            "client-toggle-clip" => {
                self.settings.client.clipboard = !self.settings.client.clipboard;
                let _ = self.settings.save();
            }
            "client-toggle-lib" => {
                self.settings.client.library = !self.settings.client.library;
                let _ = self.settings.save();
            }
            "scan-now" => return self.run_scan_now(cx),
            "toggle-debug-logs" => {
                self.settings.debug_logs = !self.settings.debug_logs;
                let _ = self.settings.save();
                session_log::init("launcher", self.settings.debug_logs);
                session_log::info(
                    "launcher",
                    &format!("debug_logs={}", self.settings.debug_logs),
                );
                if !self.host_active_session
                    && self.sharing.is_none()
                    && self.listener.is_some()
                    && self.pin_request.is_none()
                    && self.request.is_none()
                {
                    self.available();
                }
            }
            "open-logs" => self.open_logs_folder(false),
            "open-logs-host" => self.open_logs_folder(true),
            "dismiss-client-alert" => {
                self.client_alert = None;
                self.ui.alert_stale = false;
            }
            "dismiss-host-alert" => self.host_alert = None,
            "alert-retry" => return self.retry_client_connection(false, cx),
            "alert-try-h264" => return self.retry_client_connection(true, cx),
            "connect-primary" => return self.connect_client(cx),
            "cancel-client" => self.cancel_active_client(),
            "allow" | "desktop" | "view" | "deny" => {
                if let Some(code) = self.request.take()
                    && let Some(host) = self.listener.as_mut()
                {
                    let _ = host.reply(&format!("{key} {code}"));
                    self.availability = if key != "deny" {
                        "Salvando acesso…".into()
                    } else {
                        "Acesso recusado.".into()
                    };
                }
            }
            "enable" if self.sharing.is_none() => self.available(),
            "disable" => {
                self.devices.clear();
                self.listener = None;
                self.request = None;
                self.pin_request = None;
                self.host_active_session = false;
                self.availability = "Pausado".into();
            }
            "network" if self.sharing.is_none() => {
                self.route = (self.route + 1) % self.routes.len();
                self.status = format!("IP exibido: {}", self.routes[self.route].ip());
            }
            "address" => {
                self.copy_host_ip(address.ip().to_string(), cx);
                return;
            }
            "demo" | "screen" if self.sharing.is_none() => {
                if key == "screen" && !self.confirm {
                    self.confirm = true;
                    self.availability =
                        "A tela inteira ficará visível. Clique novamente para confirmar.".into();
                } else {
                    self.confirm = false;
                    self.devices.clear();
                    self.listener = None;
                    self.request = None;
                    self.pin_request = None;
                    match quick::Share::start(address, key == "screen") {
                        Ok(share) => {
                            self.sharing = Some(share);
                            self.availability = "Preparando convite…".into();
                        }
                        Err(_) => self.availability = "Não foi possível iniciar o host.".into(),
                    }
                }
            }
            "stop" => {
                self.sharing = None;
                self.availability = "Transmissão encerrada.".into();
                if self.settings.host.auto_listen {
                    self.available();
                }
            }
            "copy" => {
                if let Some(text) = self.sharing.as_ref().and_then(|s| s.link.clone()) {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    self.availability = "Convite copiado.".into();
                }
            }
            "enter" if self.simple && self.panel.is_none() && self.tab == ViewTab::Client => {
                return self.connect_client(cx);
            }
            _ => {
                self.normal(key, cx);
                return;
            }
        }
        cx.notify();
    }

    fn apply_client_alert(&mut self, mut alert: UiAlert) {
        if alert.detail.is_none() {
            alert.detail = self.last_client_stderr.clone();
        }
        if alert.code == "host-missing-screen-recording"
            && let Some(addr) = self.connecting_addr.or(self.last_retry_addr)
        {
            let entry = self.host_missing_permissions.entry(addr).or_default();
            if !entry.iter().any(|p| p == "screen_recording") {
                entry.push("screen_recording".to_owned());
            }
        } else if alert.code == "host-missing-accessibility"
            && let Some(addr) = self.connecting_addr.or(self.last_retry_addr)
        {
            let entry = self.host_missing_permissions.entry(addr).or_default();
            if !entry.iter().any(|p| p == "accessibility") {
                entry.push("accessibility".to_owned());
            }
        }
        if alert.kind == AlertKind::Error {
            session_log::error(
                "launcher-client",
                &format!("{}: {}", alert.code, alert.message),
            );
        } else if alert.kind == AlertKind::Warning {
            session_log::warn(
                "launcher-client",
                &format!("{}: {}", alert.code, alert.message),
            );
        }
        self.status = alert.message.clone();
        self.ui.alert_stale = false;
        self.client_alert = Some(alert);
    }

    /// Tira da tela o erro antigo que esperava a resposta de uma nova tentativa.
    fn drop_stale_alert(&mut self) {
        if std::mem::take(&mut self.ui.alert_stale) {
            self.client_alert = None;
        }
    }

    fn apply_host_alert(&mut self, alert: UiAlert) {
        if alert.kind == AlertKind::Error {
            session_log::error(
                "launcher-host",
                &format!("{}: {}", alert.code, alert.message),
            );
        } else if alert.kind == AlertKind::Warning {
            session_log::warn(
                "launcher-host",
                &format!("{}: {}", alert.code, alert.message),
            );
        }
        self.availability = alert.message.clone();
        self.host_alert = Some(alert);
        self.host_alert_from_session = true;
    }

    fn drain_client_progress(&mut self, cx: &mut Context<Self>) {
        let lines: Vec<String> = match &self.progress {
            Some(rx) => rx.try_iter().collect(),
            None => return,
        };
        for line in lines {
            if let Some(detail) = line.strip_prefix("__stderr__ ") {
                let clean = detail.trim().to_owned();
                if !clean.is_empty() {
                    self.last_client_stderr = Some(clean.clone());
                    if !self.ui.alert_stale
                        && let Some(alert) = &mut self.client_alert
                        && alert.detail.is_none()
                    {
                        alert.detail = Some(clean);
                        cx.notify();
                    }
                }
                continue;
            }
            if let Some(alert) = parse_client_stdout_alert(&line) {
                self.last_stage = alert.code.clone();
                if matches!(
                    alert.code.as_str(),
                    "pin-wrong" | "pin-denied" | "pin-expired"
                ) {
                    self.pin_code = None;
                }
                self.apply_client_alert(alert);
                cx.notify();
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            match parts.as_slice() {
                ["peer-cert", fp]
                    if fp.len() == 64 && fp.bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    self.connecting_cert = Some((*fp).to_owned());
                    continue;
                }
                ["host-card", mac] if mac.len() == 17 => {
                    if let Some(addr) = self.connecting_addr {
                        let _ = self.saved_devices.learn_card(addr, mac);
                    }
                    self.connecting_card = Some((*mac).to_owned());
                    continue;
                }
                ["extras", mask, nonce] => {
                    if let Ok(m) = mask.parse::<u8>() {
                        self.client_catalog.set_extras(m, nonce);
                        cx.notify();
                    }
                    continue;
                }
                ["extra", "1", data] if self.client_catalog.mask & 1 != 0 => {
                    if let Ok(bytes) = B64.decode(data)
                        && (1..=16384).contains(&bytes.len())
                        && !bytes.contains(&0)
                        && let Ok(text) = String::from_utf8(bytes)
                    {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    }
                    continue;
                }
                ["extra", "32", data] if self.client_catalog.mask & 1 != 0 => {
                    devices::receive_rich(data, cx);
                    continue;
                }
                ["notice", ..] => {
                    if let Some(notice) = notice::Notice::read(&line) {
                        self.status = notice.text().into();
                        cx.notify();
                    }
                    continue;
                }
                ["extra", "16", data] if self.client_catalog.mask & 16 != 0 => {
                    if let Ok(bytes) = B64.decode(data)
                        && self.client_catalog.apply_frame(&bytes)
                    {
                        cx.notify();
                    }
                    continue;
                }
                ["pin", pin] if stream_access::valid_pin(pin) => {
                    self.pin_code = Some((*pin).to_owned());
                    self.last_stage = "pin".into();
                    self.stage_step = self.stage_step.max(3);
                    self.stage_label = "Aguardando confirmação de PIN no Host…".into();
                    self.status = "Digite este PIN no Host para conectar.".into();
                    cx.notify();
                    continue;
                }
                ["compare", code] => {
                    self.pin_code = Some((*code).to_owned());
                    self.last_stage = "compare".into();
                    self.stage_step = self.stage_step.max(3);
                    self.stage_label = "Confirme o código exibido no Host…".into();
                    self.status = "Confirme este código no Host.".into();
                    cx.notify();
                    continue;
                }
                ["paired"] => {
                    self.pin_code = None;
                    self.use_password = false;
                    self.last_stage = "paired".into();
                    self.stage_step = self.stage_step.max(3);
                    self.stage_label = "Pareado! Abrindo sessão…".into();
                    self.status = "Pareado! Abrindo sessão…".into();
                    cx.notify();
                    continue;
                }
                ["mic-on"] => {
                    self.status = "Microfone autorizado.".into();
                    cx.notify();
                    continue;
                }
                ["mic-back"] => {
                    if self
                        .client_alert
                        .as_ref()
                        .is_some_and(|a| a.code == "mic-unavailable")
                    {
                        self.client_alert = None;
                    }
                    self.status = "Microfone de volta.".into();
                    cx.notify();
                    continue;
                }
                ["sound-received"] => {
                    session_log::info("launcher-client", "sound-received");
                    continue;
                }
                ["rate", target, maximum] => {
                    if let (true, Ok(target), Ok(maximum)) =
                        (self.stage_connected, target.parse(), maximum.parse())
                    {
                        self.stage_label = rate_label(target, maximum);
                        cx.notify();
                    }
                    continue;
                }
                [token] => {
                    if let Some((step, label, ready)) = connection_stage_for_token(token) {
                        self.last_stage = (*token).to_owned();
                        self.stage_step = self.stage_step.max(step);
                        self.stage_label = label.to_owned();
                        if ready {
                            self.pin_code = None;
                            self.stage_connected = true;
                            self.drop_stale_alert();
                            if self.tab == ViewTab::Client {
                                self.tab = ViewTab::Session;
                            }
                            if let Some(addr) = self.connecting_addr {
                                let _ = self.saved_devices.remember_named(
                                    addr,
                                    self.connecting_cert.clone(),
                                    self.connecting_name.as_deref(),
                                    unix_now(),
                                );
                                if let Some(mac) = &self.connecting_card {
                                    let _ = self.saved_devices.learn_card(addr, mac);
                                }
                            }
                            if self
                                .client_alert
                                .as_ref()
                                .is_some_and(|a| a.code == "video-stalled")
                            {
                                self.client_alert = None;
                            }
                            if *token == "reconnecting" {
                                self.stop_relay_watch();
                            } else {
                                self.watch_relay(cx);
                            }
                            self.status = if *token == "reconnecting" {
                                "A rede caiu. Reconectando… · Ctrl+Alt+Shift+Q encerra.".into()
                            } else {
                                "Conectado · Ctrl+Alt+Shift+Z libera/captura o mouse · Ctrl+Alt+Shift+Q encerra."
                                    .into()
                            };
                        } else {
                            self.status = format!("{step}/5 · {label}");
                        }
                        cx.notify();
                    }
                }
                _ => {}
            }
        }
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        if let Some((_, copied_at)) = &self.copied_ip
            && copied_at.elapsed() >= std::time::Duration::from_millis(2500)
        {
            self.copied_ip = None;
            cx.notify();
        }
        if let Some(started) = self.connecting_started
            && !self.stage_connected
            && self.result.is_some()
        {
            let secs = started.elapsed().as_secs();
            if secs != self.last_elapsed_secs {
                self.last_elapsed_secs = secs;
                cx.notify();
            }
        }
        let mut crashed = false;
        let mut refresh_peers = false;
        let mut pending_host_alerts = Vec::new();
        if let Some(host) = &mut self.listener {
            loop {
                match host.lines.try_recv() {
                    Ok(line) => {
                        if self.devices.event(&line, cx) {
                            continue;
                        }
                        if let Some(alert) = parse_host_stdout_alert(&line) {
                            pending_host_alerts.push(alert);
                            continue;
                        }
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        match parts.as_slice() {
                            ["voice-ready"] => {
                                self.availability =
                                    format!("{} • Voz autorizada", self.availability);
                                cx.notify();
                                continue;
                            }
                            ["pin-request", ip, ..] => {
                                let name = line
                                    .strip_prefix("pin-request ")
                                    .and_then(|rest| rest.split_once(' '))
                                    .map(|(_, n)| n.trim().to_owned())
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or_else(|| "Dispositivo".to_owned());
                                self.pin_request = Some(((*ip).to_owned(), name.clone()));
                                self.host_pin_input.clear();
                                self.host_pin_perms =
                                    if self.settings.host.default_grant_is_desktop() {
                                        quick::PERM_ALL
                                    } else {
                                        0
                                    };
                                self.availability =
                                    format!("{name} ({ip}) quer conectar. Digite o PIN.");
                                // Auto-switch only when Client is not currently showing its own PIN.
                                if self.pin_code.is_none() {
                                    self.tab = ViewTab::Host;
                                    self.host_focus = HostField::Pin;
                                }
                                cx.notify();
                                continue;
                            }
                            ["pin-paired", _, ..] | ["password-paired", _, ..] => {
                                self.pin_request = None;
                                self.host_pin_input.clear();
                                self.host_focus = HostField::None;
                                self.availability = "Dispositivo pareado! Conectando…".into();
                                refresh_peers = true;
                                cx.notify();
                                continue;
                            }
                            ["pin-wrong"] => {
                                self.availability =
                                    "PIN incorreto. Tente novamente no cliente.".into();
                                cx.notify();
                                continue;
                            }
                            ["pin-denied"] => {
                                self.pin_request = None;
                                self.host_focus = HostField::None;
                                self.availability = "Pareamento recusado.".into();
                                cx.notify();
                                continue;
                            }
                            ["password-denied", ip] => {
                                self.availability = format!("Senha incorreta informada por {ip}.");
                                cx.notify();
                                continue;
                            }
                            ["request", ip, code] => {
                                self.request = Some((*code).to_owned());
                                if self.pin_code.is_none() {
                                    self.tab = ViewTab::Host;
                                }
                                self.availability = format!("{ip} solicita acesso (legado).");
                                cx.notify();
                                continue;
                            }
                            ["available"] | ["desktop"] | ["view"] | ["trusted"] => {
                                self.request = None;
                                self.host_active_session = false;
                                // Keep any permission/error alert visible across idle reset.
                                self.host_alert_from_session = false;
                                self.availability = "Recebendo conexões".into();
                                cx.notify();
                                continue;
                            }
                            ["pad-unavailable"] => {
                                self.availability =
                                    "Xbox indisponível (ViGEmBus). Tela, teclado e mouse ativos."
                                        .into();
                                cx.notify();
                                continue;
                            }
                            ["streaming-desktop", ip] => {
                                self.host_active_session = true;
                                self.availability = format!("Em sessão com {ip} (controle total)");
                                cx.notify();
                                continue;
                            }
                            ["streaming", ip] => {
                                self.host_active_session = true;
                                self.availability = format!("Em sessão com {ip}");
                                cx.notify();
                                continue;
                            }
                            ["viewing", ip] => {
                                self.host_active_session = true;
                                self.availability = format!("{ip} visualizando tela");
                                cx.notify();
                                continue;
                            }
                            ["session-profile", dims, fps, kbps, enc] => {
                                if !self.host_alert_from_session {
                                    self.host_alert = None;
                                }
                                let res = if *dims == "0x0" { "Nativa" } else { *dims };
                                let rate = kbps
                                    .strip_suffix("kbps")
                                    .and_then(|v| v.parse::<u32>().ok())
                                    .map_or((*kbps).to_owned(), |v| {
                                        format!("{} Mbps", (v + 500) / 1000)
                                    });
                                self.availability =
                                    format!("Em sessão · {res} · {fps} · {rate} · {enc}");
                                cx.notify();
                                continue;
                            }
                            _ => continue,
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        crashed = true;
                        break;
                    }
                }
            }
        }
        // Um pedido de PIN troca de aba sozinho; o número em edição não pode engolir o teclado.
        if self.tab != ViewTab::Settings {
            self.commit_number();
        }
        if !pending_host_alerts.is_empty() {
            for alert in pending_host_alerts {
                self.apply_host_alert(alert);
            }
            cx.notify();
        }
        if refresh_peers {
            self.refresh_host_peers(cx);
        }
        if (crashed
            || self
                .listener
                .as_mut()
                .and_then(quick::Share::exited)
                .is_some())
            && self.availability != "Pausado"
        {
            self.devices.clear();
            self.request = None;
            self.pin_request = None;
            self.host_active_session = false;
            self.listener = None;
            self.availability = "Serviço encerrado. Clique em Retomar.".into();
            if self.host_alert.is_none() {
                self.host_alert = Some(UiAlert {
                    kind: AlertKind::Error,
                    code: "host-exited".into(),
                    title: "Serviço do Host encerrado inesperadamente".into(),
                    message: "Clique em Retomar para reiniciar ou abra os logs para investigar."
                        .into(),
                    detail: None,
                    actions: vec![AlertAction::OpenLogs],
                });
            }
            cx.notify();
        }
        if let Some(host) = &mut self.listener {
            self.devices.poll(host, cx);
        }
        self.drain_client_progress(cx);
        if let Some(share) = &mut self.sharing {
            let mut end = false;
            let mut pending_host_alert = None;
            loop {
                match share.lines.try_recv() {
                    Ok(line) if line == "idle" => {
                        end = true;
                        break;
                    }
                    Ok(line) if line == "connecting" => {
                        share.link = None;
                        self.availability = "Cliente conectado.".into();
                        cx.notify();
                    }
                    Ok(line) => {
                        if let Some(alert) = parse_host_stdout_alert(&line) {
                            pending_host_alert = Some(alert);
                            continue;
                        }
                        let link = format!("stream://{}/{}", self.routes[self.route], line);
                        if quick::split(&link).is_some() {
                            share.link = Some(link);
                            self.availability = "Convite pronto por 2 minutos.".into();
                            cx.notify();
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        end = true;
                        break;
                    }
                }
            }
            if let Some(alert) = pending_host_alert {
                self.apply_host_alert(alert);
                cx.notify();
            }
            if end {
                self.sharing = None;
                self.availability = "Sessão de convite encerrada.".into();
                if self.settings.host.auto_listen {
                    self.available();
                }
                cx.notify();
            }
        }
        if let Some(rx) = &self.result
            && let Ok(ok) = rx.try_recv()
        {
            self.drain_client_progress(cx);
            self.drop_stale_alert();
            if self.last_stage != "cancelled" {
                if !ok {
                    if let Some(alert) = &mut self.client_alert {
                        if alert.detail.is_none() {
                            alert.detail = self.last_client_stderr.clone();
                        }
                    } else {
                        let fallback_msg = match self.last_stage.as_str() {
                            "pin-wrong" => "PIN incorreto. Tente novamente.",
                            "pin-denied" => "Pedido recusado no Host.",
                            "password-wrong" => "Senha permanente incorreta.",
                            "password-disabled" => {
                                "O host não tem senha permanente configurada. Conecte usando PIN."
                            }
                            "host-display-unavailable" => {
                                "O Host não encontrou um monitor ativo para transmitir."
                            }
                            _ => {
                                "Não foi possível conectar. Verifique se o aplicativo do host está aberto e o IP está correto."
                            }
                        };
                        self.apply_client_alert(UiAlert {
                            kind: AlertKind::Error,
                            // Uma etapa de progresso (ex.: "looking") não é um código de erro.
                            code: if self.last_stage.is_empty()
                                || connection_stage_for_token(&self.last_stage).is_some()
                            {
                                "connect-failed".into()
                            } else {
                                self.last_stage.clone()
                            },
                            title: "Não foi possível concluir a conexão".into(),
                            message: fallback_msg.into(),
                            detail: self.last_client_stderr.clone(),
                            actions: vec![AlertAction::Retry, AlertAction::OpenLogs],
                        });
                    }
                } else {
                    self.status = "Sessão encerrada.".into();
                }
            }
            self.progress = None;
            self.result = None;
            self.client_cmd = None;
            self.cancel_client = None;
            self.pin_code = None;
            self.connecting_addr = None;
            self.connecting_cert = None;
            self.connecting_card = None;
            self.connecting_name = None;
            self.stop_relay_watch();
            self.stage_step = 0;
            self.stage_label.clear();
            self.stage_connected = false;
            self.connecting_started = None;
            self.last_elapsed_secs = 0;
            self.client_catalog.clear();
            cx.notify();
        }
    }

    fn normal(&mut self, key: &str, cx: &mut Context<Self>) {
        if key == "p" || self.panel.is_some() {
            self.access_action(key, cx);
            return;
        }
        let count = self.library.hosts.len();
        let host = &mut self.library.hosts[self.selected];
        match key {
            "up" => self.selected = (self.selected + count - 1) % count,
            "down" => self.selected = (self.selected + 1) % count,
            "enter" | "paste" => {
                if self.result.is_some() {
                    return;
                }
                let mut target = host.clone();
                let mut token = None;
                if key == "paste" || (host.paired.is_none() && self.simple) {
                    let text = cx
                        .read_from_clipboard()
                        .and_then(|i| i.text())
                        .unwrap_or_default();
                    if let Some((address, code)) = quick::split(&text) {
                        target.address = address;
                        target.paired = None;
                        target.listen = self.settings.client.audio;
                        token = Some(code.to_owned());
                    } else {
                        self.status = "Copie um convite stream:// para conectar.".into();
                        cx.notify();
                        return;
                    }
                }
                let mode = match token {
                    Some(code) => LaunchMode::Invite(code),
                    None if target.paired.is_some() => LaunchMode::Paired,
                    None => LaunchMode::Play,
                };
                if session_state::active(target.address) {
                    self.status = "Sessão já aberta.".into();
                } else {
                    match launch(
                        &target,
                        &self.settings.client,
                        &self.settings.profile_title(&self.settings.profile),
                        self.client_native_size,
                        mode,
                        self.settings.debug_logs,
                        None,
                    ) {
                        Ok((result, _, cancel_tx)) => {
                            self.result = Some(result);
                            self.cancel_client = Some(cancel_tx);
                            self.status = format!("Abrindo sessão em {}…", target.address);
                        }
                        Err(_) => self.status = "Não foi possível abrir o player.".into(),
                    }
                }
            }
            "m" if self.result.is_none() => {
                self.settings.client.microphone = !self.settings.client.microphone;
                let _ = self.settings.save();
            }
            "w" => {
                if let Some(mac) = host.mac.as_ref() {
                    self.status = match Command::new(
                        std::env::current_exe()
                            .unwrap()
                            .with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX)),
                    )
                    .args(["wake", mac, &host.address.ip().to_string()])
                    .status()
                    {
                        Ok(s) if s.success() => "Sinal de ativação enviado.".into(),
                        _ => "Falha ao enviar sinal.".into(),
                    }
                } else {
                    self.status = "Configure o MAC na biblioteca.".into();
                }
            }
            "f" | "o" | "a" => {
                match key {
                    "f" => host.favorite = !host.favorite,
                    "o" => {
                        host.overlay = !host.overlay;
                        self.settings.client.overlay = host.overlay;
                        let _ = self.settings.save();
                    }
                    _ => {
                        host.listen = !host.listen;
                        self.settings.client.audio = host.listen;
                        let _ = self.settings.save();
                    }
                }
                if let Err(e) = self.library.save() {
                    self.status = e.to_string();
                }
            }
            _ => return,
        }
        cx.notify();
    }

    fn client_profile_summary(&self) -> String {
        let target_label = match self.settings.client.display_target.as_str() {
            "virtual" => "Monitor Virtual",
            "host_match" => "Ajustar monitor",
            _ => "Monitor do Host",
        };
        let (eff_w, eff_h) = self.effective_client_dims();
        let res = if eff_w == 0 || eff_h == 0 {
            "Nativa do Host".to_owned()
        } else {
            let ar = stream_access::profile::aspect_ratio_label(eff_w, eff_h);
            format!("{eff_w}×{eff_h} ({ar})")
        };
        let bitrate = if self.settings.client.bitrate_kbps == 0 && (eff_w == 0 || eff_h == 0) {
            // The host knows its own screen.
            "Auto".to_owned()
        } else if self.settings.client.bitrate_kbps == 0 {
            let auto = stream_access::profile::auto_kbps(eff_w, eff_h, self.settings.client.fps);
            let adj = if self.settings.client.yuv444 {
                ((u64::from(auto) * 150) / 100).min(500_000) as u32
            } else {
                auto
            };
            format!("Auto ({} Mbps)", (adj + 500) / 1000)
        } else if self.settings.client.bitrate_kbps < 1000 {
            format!(
                "{:.1} Mbps",
                f64::from(self.settings.client.bitrate_kbps) / 1000.0
            )
        } else {
            format!("{} Mbps", (self.settings.client.bitrate_kbps + 500) / 1000)
        };
        let codec = match self.settings.client.codec.as_str() {
            "h264" => "H.264",
            "hevc" => "HEVC",
            "av1" => "AV1",
            _ => "Auto",
        };
        let chroma = if self.settings.client.yuv444 {
            "4:4:4"
        } else {
            "4:2:0"
        };
        let hdr = if self.settings.client.hdr {
            " · 10 bits"
        } else {
            ""
        };
        let fs = if self.settings.client.fullscreen {
            " · Tela cheia"
        } else {
            ""
        };
        format!(
            "{target_label} · {res} · {} fps · {bitrate} · {codec} · {chroma}{hdr}{fs}",
            self.settings.client.fps
        )
    }
}

enum LaunchMode {
    Artemis {
        client_name: String,
    },
    HostPassword {
        password: String,
        client_name: String,
    },
    Invite(String),
    Paired,
    Play,
}

type Launched = (
    std::sync::mpsc::Receiver<bool>,
    Option<std::sync::mpsc::SyncSender<String>>,
    std::sync::mpsc::SyncSender<()>,
);

fn apply_client_env(
    cmd: &mut Command,
    prefs: &settings::ClientSettings,
    client_native_size: Option<(u16, u16)>,
    is_nearby: bool,
) {
    if prefs.overlay {
        cmd.env("STREAM_OVERLAY", "1");
    }
    if prefs.audio {
        cmd.env("STREAM_LISTEN", "1");
    }
    let fs_on = prefs.fullscreen || prefs.window_mode == "fullscreen";
    cmd.env("STREAM_MIC", if prefs.microphone { "1" } else { "0" })
        .env("STREAM_VSYNC", if prefs.vsync { "1" } else { "0" })
        .env(
            "STREAM_FRAME_PACING",
            if prefs.frame_pacing { "1" } else { "0" },
        )
        .env(
            "STREAM_SURROUND",
            if prefs.audio_channels == "5.1" {
                "1"
            } else {
                "0"
            },
        )
        .env("STREAM_FULLSCREEN", if fs_on { "1" } else { "0" })
        .env(
            "STREAM_SESSION_MODE",
            if prefs.session_mode == "game" {
                "game"
            } else {
                "desktop"
            },
        );
    cmd.env("STREAM_MOUSE", &prefs.pointer_mode)
        .env("STREAM_CAPTURE_SYS_KEYS", &prefs.capture_system_shortcuts);
    if is_nearby {
        let (base_w, base_h) = match prefs.resolution.as_str() {
            "client_native" | "client_safe" => client_native_size.unwrap_or((0, 0)),
            "custom" => (prefs.custom_width, prefs.custom_height),
            other => stream_access::profile::resolution_dims(other),
        };
        let (w, h) = stream_access::profile::scaled_dims(base_w, base_h, prefs.resolution_scale);
        let mut accept = match prefs.codec.as_str() {
            "h264" => "h264".to_owned(),
            "hevc" => "h264,hevc".to_owned(),
            _ => "h264,hevc,av1".to_owned(),
        };
        if prefs.hdr && prefs.codec != "h264" {
            accept.push_str(",10bit");
        }
        let match_display = prefs.display_target == "host_match" || prefs.match_host_display;
        let virtual_display = prefs.display_target == "virtual";
        cmd.env("STREAM_CLIENT_PROFILE", "1")
            .env("STREAM_CLIENT_WIDTH", w.to_string())
            .env("STREAM_CLIENT_HEIGHT", h.to_string())
            .env("STREAM_CLIENT_FPS", prefs.fps.to_string())
            .env("STREAM_CLIENT_KBPS", prefs.bitrate_kbps.to_string())
            .env("STREAM_CLIENT_CODEC", &prefs.codec)
            .env("STREAM_CLIENT_HDR", if prefs.hdr { "1" } else { "0" })
            .env("STREAM_CLIENT_YUV444", if prefs.yuv444 { "1" } else { "0" })
            .env(
                "STREAM_CLIENT_GAME_MODE",
                if prefs.session_mode == "game" {
                    "1"
                } else {
                    "0"
                },
            )
            .env(
                "STREAM_CLIENT_ADAPT",
                if prefs.bitrate_kbps > 0 && prefs.fixed_bitrate {
                    "0"
                } else {
                    "1"
                },
            )
            .env(
                "STREAM_CLIENT_MATCH_DISPLAY",
                if match_display { "1" } else { "0" },
            )
            .env(
                "STREAM_CLIENT_VIRTUAL_DISPLAY",
                if virtual_display { "1" } else { "0" },
            )
            .env(
                "STREAM_CLIENT_ONLY_VIRTUAL",
                if prefs.only_virtual { "1" } else { "0" },
            )
            .env(
                "STREAM_CLIENT_MUTE_HOST",
                if prefs.mute_host { "1" } else { "0" },
            )
            .env("STREAM_ACCEPT", accept);
    }
    let has_cam = matches!(prefs.webcam_mode.as_str(), "obs" | "preview");
    if is_nearby && (prefs.clipboard || prefs.library || has_cam) {
        cmd.env("STREAM_NEARBY_EXTRAS", "1")
            .env("STREAM_CLIPBOARD", if prefs.clipboard { "1" } else { "0" })
            .env("STREAM_LIBRARY", if prefs.library { "1" } else { "0" })
            .env(
                "STREAM_CAMERA_APPS",
                if prefs.webcam_mode == "obs" { "1" } else { "0" },
            )
            .env(
                "STREAM_PREVIEW",
                if prefs.webcam_mode == "preview" {
                    "1"
                } else {
                    "0"
                },
            );
    } else {
        cmd.env("STREAM_NEARBY_EXTRAS", "0")
            .env("STREAM_CLIPBOARD", "0")
            .env("STREAM_LIBRARY", "0")
            .env("STREAM_CAMERA_APPS", "0")
            .env("STREAM_PREVIEW", "0");
    }
}

fn launch(
    host: &Host,
    prefs: &settings::ClientSettings,
    profile: &str,
    client_native_size: Option<(u16, u16)>,
    mode: LaunchMode,
    debug_logs: bool,
    progress: Option<std::sync::mpsc::Sender<String>>,
) -> std::io::Result<Launched> {
    let exe =
        std::env::current_exe()?.with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = Command::new(&exe);
    if std::env::var_os("STREAM_NATIVE").is_none() {
        let native = exe.with_file_name("native");
        let installed = if cfg!(windows) {
            [
                "stream_video.dll",
                "avcodec-63.dll",
                "avformat-63.dll",
                "avutil-61.dll",
                "swresample-7.dll",
            ]
            .iter()
            .all(|file| native.join(file).is_file())
        } else if cfg!(target_os = "linux") {
            native.join("stream-player").is_file()
        } else {
            cfg!(target_os = "macos") && exe.with_file_name("metal-player").is_file()
        };
        if installed {
            cmd.env("STREAM_NATIVE", "1");
        }
    }
    if debug_logs {
        cmd.env("STREAM_DEBUG_LOG", "1");
    }
    if let Some(log_dir) = std::env::var_os("STREAM_LOG_DIR") {
        cmd.env("STREAM_LOG_DIR", log_dir);
    }
    let is_nearby = matches!(
        mode,
        LaunchMode::Artemis { .. } | LaunchMode::HostPassword { .. }
    );
    apply_client_env(&mut cmd, prefs, client_native_size, is_nearby);
    cmd.env("STREAM_PROFILE", profile);
    let mut initial_stdin = None;
    match mode {
        LaunchMode::Artemis { client_name } => {
            cmd.arg("connect-artemis")
                .arg(host.address.to_string())
                .arg(client_name)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped());
        }
        LaunchMode::HostPassword {
            password,
            client_name,
        } => {
            cmd.arg("connect-password")
                .arg(host.address.to_string())
                .arg(client_name)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped());
            initial_stdin = Some(password);
        }
        LaunchMode::Invite(code) => {
            cmd.arg("play")
                .arg(host.address.to_string())
                .stdin(std::process::Stdio::piped());
            initial_stdin = Some(code);
        }
        LaunchMode::Paired => {
            let id = host.paired.as_deref().unwrap_or_default();
            cmd.arg("paired").arg(host.address.to_string()).arg(id);
        }
        LaunchMode::Play => {
            cmd.arg("play").arg(host.address.to_string());
        }
    }
    cmd.stderr(std::process::Stdio::piped());
    quick::quiet(&mut cmd);
    let mut child = cmd.spawn()?;
    let (cmd_tx, cmd_rx) = if is_nearby {
        let (tx, rx) = std::sync::mpsc::sync_channel::<String>(16);
        (Some(tx), Some(rx))
    } else {
        (None, None)
    };
    if let Some(mut pipe) = child.stdin.take() {
        use std::io::Write;
        if let Some(mut first) = initial_stdin {
            let _ = writeln!(pipe, "{first}");
            first.clear();
            let _ = pipe.flush();
        }
        if let Some(commands) = cmd_rx {
            std::thread::spawn(move || {
                for line in commands {
                    if writeln!(pipe, "{line}").is_err() || pipe.flush().is_err() {
                        break;
                    }
                }
            });
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let (cancel_tx, cancel_rx) = std::sync::mpsc::sync_channel::<()>(1);
    let quit = cmd_tx.clone();
    std::thread::spawn(move || {
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stderr_tx = progress.clone();
        let reader = if let (Some(out), Some(events)) = (stdout, progress) {
            Some(std::thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                    let _ = events.send(line);
                }
            }))
        } else {
            None
        };
        let stderr_reader = stderr.map(|err_pipe| {
            std::thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::BufReader::new(err_pipe)
                    .lines()
                    .map_while(Result::ok)
                {
                    crate::session_log::record_stderr_line("client", &line);
                    if let Some(detail) = extract_meaningful_stderr_line(&line)
                        && let Some(events) = &stderr_tx
                    {
                        let _ = events.send(format!("__stderr__ {detail}"));
                    }
                }
            })
        });
        let ok = loop {
            if cancel_rx.try_recv().is_ok() {
                // Leaving by itself, it tells the host, which is free at once for the next device.
                if quit
                    .as_ref()
                    .is_some_and(|quit| quit.try_send("quit".to_owned()).is_ok())
                {
                    for _ in 0..60 {
                        if matches!(child.try_wait(), Ok(Some(_))) {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(30)),
                Err(_) => break false,
            }
        };
        if let Some(handle) = reader {
            let _ = handle.join();
        }
        if let Some(handle) = stderr_reader {
            let _ = handle.join();
        }
        let _ = tx.send(ok);
    });
    Ok((rx, cmd_tx, cancel_tx))
}

/// GPUI closes the program when it finds none of the fonts it knows. The package brings one of
/// them for systems without any, and it is the last in line everywhere else.
#[cfg(target_os = "linux")]
fn packaged_fonts() -> Vec<std::borrow::Cow<'static, [u8]>> {
    let folder = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("../share/stream/fonts")));
    folder
        .and_then(|folder| std::fs::read_dir(folder).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|file| file.path().extension().is_some_and(|e| e == "ttf"))
        .filter_map(|file| std::fs::read(file.path()).ok())
        .map(std::borrow::Cow::Owned)
        .collect()
}

fn main() -> anyhow::Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let background = cfg!(windows) && args == ["--tray"];
    let simple = args.is_empty() || background;
    // The library / explicit-host launcher is a separate, short-lived window.
    #[cfg(windows)]
    let tray = if simple {
        let Some(instance) = tray::Tray::claim(background)? else {
            return Ok(());
        };
        Some(instance)
    } else {
        None
    };
    let startup_settings = AppSettings::load_default();
    crate::session_log::init("launcher", startup_settings.debug_logs);
    crate::session_log::info("launcher", "launcher started");
    let library = Library::load(if background { &[] } else { &args })?;
    let hosts = library.hosts.iter().map(|h| h.address).collect::<Vec<_>>();
    gpui_platform::application()
        .with_assets(ui::icons::Assets)
        .run(move |cx: &mut App| {
        #[cfg(target_os = "linux")]
        if let Err(e) = cx.text_system().add_fonts(packaged_fonts()) {
            crate::session_log::info("launcher", &format!("packaged font refused: {e:#}"));
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let bounds = Bounds::centered(
            None,
            if simple {
                size(px(1120.), px(740.))
            } else {
                size(px(640.), px(520. + hosts.len() as f32 * 56.))
            },
            cx,
        );
        cx.open_window(
            WindowOptions {
                show: !background,
                focus: !background,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: simple.then(|| size(px(900.), px(620.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Stream".into()),
                    // No Windows a barra é desenhada por nós (ver `ui::shell`).
                    appears_transparent: ui::shell::WIN_CHROME,
                    ..Default::default()
                }),
                window_background: if ui::shell::WIN_CHROME {
                    WindowBackgroundAppearance::Blurred
                } else {
                    WindowBackgroundAppearance::Opaque
                },
                ..Default::default()
            },
            move |window, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                cx.new(|cx: &mut Context<Lobby>| {
                    let active = playing(&hosts);
                    #[cfg(windows)]
                    let tray = tray.map(|instance| instance.attach(window));
                    cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(50))
                                .await;
                            #[cfg(windows)]
                            let settings_requested = tray.as_ref().is_some_and(tray::Tray::poll_settings);
                            if this
                                .update(cx, |s, cx| {
                                    #[cfg(windows)]
                                    if settings_requested {
                                        s.ui.palette = None;
                                        s.close_modal();
                                        s.act("tab-settings", cx);
                                        cx.notify();
                                    }
                                    if s.ui.expire() {
                                        cx.notify()
                                    }
                                    if s.tab == ViewTab::Logs {
                                        s.refresh_logs_if_due(cx)
                                    }
                                    if s.listener.is_some()
                                        || s.sharing.is_some()
                                        || s.result.is_some()
                                        || s.copied_ip.is_some()
                                    {
                                        s.poll(cx)
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    let poll = hosts.clone();
                    cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(2))
                                .await;
                            let next = playing(&poll);
                            if this
                                .update(cx, |s, cx| {
                                    if s.active != next {
                                        s.active = next;
                                        cx.notify()
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    // Steam Deck and other pads move through the launcher.
                    #[cfg(any(windows, target_os = "linux"))]
                    let pad_window = window.window_handle();
                    #[cfg(any(windows, target_os = "linux"))]
                    cx.spawn(async move |this, cx| {
                        let mut previous = 0;
                        loop {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(80))
                                .await;
                            let state = lobby_profiles::gamepad();
                            #[allow(unused_mut)]
                            let mut press = state & !previous;
                            previous = state;
                            // Windows filters by the focused window inside `gamepad`.
                            #[cfg(target_os = "linux")]
                            if press != 0
                                && !pad_window
                                    .update(cx, |_, window, _| window.is_window_active())
                                    .unwrap_or(false)
                            {
                                press = 0;
                            }
                            #[cfg(windows)]
                            let _ = pad_window;
                            if this
                                .update(cx, |s, cx| {
                                    // The pad belongs to the session while one is open.
                                    if cfg!(target_os = "linux")
                                        && (s.result.is_some() || !s.active.is_empty())
                                    {
                                        return;
                                    }
                                    for (mask, key) in [
                                        (1, "up"),
                                        (2, "down"),
                                        (4096, "enter"),
                                        (8192, "escape"),
                                        (32768, "p"),
                                        (16384, if s.panel.is_some() { "x" } else { "f" }),
                                    ] {
                                        if press & mask != 0 {
                                            s.act(key, cx)
                                        }
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    let client_native_size = window
                        .display(cx)
                        .or_else(|| cx.primary_display())
                        .map(|d| {
                            let scale = window.scale_factor();
                            let w = (f32::from(d.bounds().size.width) * scale).round() as u32;
                            let h = (f32::from(d.bounds().size.height) * scale).round() as u32;
                            ((w.clamp(640, 7680) & !1) as u16, (h.clamp(360, 4320) & !1) as u16)
                        });
                    if simple {
                        let lobby = cx.weak_entity();
                        window
                            .observe_window_visibility(move |visibility, _, cx| {
                                let _ = lobby.update(cx, |s: &mut Lobby, _| {
                                    s.window_visible = visibility.is_visible()
                                });
                            })
                            .detach();
                        cx.spawn(async move |this, cx| {
                            let mut clock = quick::ScanClock::default();
                            loop {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(500))
                                    .await;
                                let Ok(due) = this.update(cx, |s, _| {
                                    let saved = s
                                        .saved_devices
                                        .devices
                                        .iter()
                                        .map(|d| d.address)
                                        .collect::<Vec<_>>();
                                    let busy = s.result.is_some()
                                        || !s.active.is_empty()
                                        || !playing(&saved).is_empty();
                                    clock
                                        .due(std::time::Instant::now(), busy, s.window_visible)
                                        .then_some(saved)
                                }) else {
                                    break;
                                };
                                let Some(saved_addrs) = due else {
                                    continue;
                                };
                                let (list, probes, missing_perms) = cx
                                    .background_executor()
                                    .spawn(async move {
                                        let list = quick::scan_info(false);
                                        let probes = quick::probe_hosts(&saved_addrs);
                                        let mut online_addrs: Vec<SocketAddr> =
                                            list.iter().map(|h| h.address).collect();
                                        for p in &probes {
                                            if p.online
                                                && let Ok(addr) = p.endpoint.parse::<SocketAddr>()
                                            {
                                                online_addrs.push(addr);
                                            }
                                        }
                                        let missing_perms =
                                            probe_host_missing_permissions(&online_addrs);
                                        (list, probes, missing_perms)
                                    })
                                    .await;
                                if this
                                    .update(cx, move |s, cx| {
                                        let mut changed = !s.initial_probe_done;
                                        s.initial_probe_done = true;
                                        if s.discovered != list {
                                            if s.client_ip.trim().is_empty() && list.len() == 1 {
                                                s.client_ip = list[0].address.ip().to_string();
                                            }
                                            s.discovered = list;
                                            s.reconcile_lan_password_prompt();
                                            changed = true;
                                        }
                                        for p in probes {
                                            if let Ok(addr) = p.endpoint.parse::<SocketAddr>() {
                                                if p.online
                                                    && !p.name.is_empty()
                                                    && let Some(dev) = s
                                                        .saved_devices
                                                        .devices
                                                        .iter()
                                                        .find(|d| d.address == addr)
                                                    && dev.name.trim().is_empty()
                                                {
                                                    let _ = s.saved_devices.rename(addr, &p.name);
                                                    changed = true;
                                                }
                                                if s.device_statuses.get(&addr) != Some(&p) {
                                                    s.device_statuses.insert(addr, p);
                                                    changed = true;
                                                }
                                            }
                                        }
                                        for (addr, perms) in missing_perms {
                                            if perms.is_empty() {
                                                if s.host_missing_permissions.remove(&addr).is_some()
                                                {
                                                    changed = true;
                                                }
                                            } else if s.host_missing_permissions.get(&addr)
                                                != Some(&perms)
                                            {
                                                s.host_missing_permissions.insert(addr, perms);
                                                changed = true;
                                            }
                                        }
                                        if changed {
                                            cx.notify()
                                        }
                                    })
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        })
                        .detach();
                    }
                    let app_settings = AppSettings::load_default();
                    let devices = devices::Devices::from_settings(&app_settings.host);
                    let saved_devices = SavedDevices::load_default();
                    let initial_ip = saved_devices
                        .devices
                        .first()
                        .map(|d| d.address.ip().to_string())
                        .unwrap_or_default();
                    let host_pin_perms = if app_settings.host.default_grant_is_desktop() {
                        quick::PERM_ALL
                    } else {
                        0
                    };
                    let mut lobby = Lobby {
                        simple,
                        settings: app_settings,
                        devices,
                        listener: None,
                        request: None,
                        discovered: vec![],
                        availability: String::new(),
                        progress: None,
                        active,
                        library,
                        saved_devices,
                        connecting_addr: None,
                        session_profile: String::new(),
                        connecting_cert: None,
                        connecting_card: None,
                        connecting_name: None,
                        relayed: false,
                        relay_watch: None,
                        confirm_forget: None,
                        focus,
                        tab: ViewTab::Client,
                        ui: Default::default(),
                        selected: 0,
                        client_catalog: ClientCatalog::default(),
                        client_cmd: None,
                        cancel_client: None,
                        client_ip: initial_ip,
                        use_password: false,
                        client_password: String::new(),
                        show_client_password: false,
                        lan_pw_addr: None,
                        lan_pw_input: String::new(),
                        show_lan_pw: false,
                        lan_pw_error: None,
                        client_native_size,
                        device_statuses: std::collections::HashMap::new(),
                        host_missing_permissions: std::collections::HashMap::new(),
                        initial_probe_done: false,
                        rename_addr: None,
                        rename_input: String::new(),
                        focus_field: ClientField::None,
                        host_focus: HostField::None,
                        pin_code: None,
                        pin_request: None,
                        host_pin_input: String::new(),
                        host_pin_perms,
                        host_pw_configured: false,
                        host_pw_input: String::new(),
                        show_host_pw: false,
                        host_pw_msg: String::new(),
                        host_peers: vec![],
                        confirm_revoke_id: None,
                        host_active_session: false,
                        scanning: false,
                        window_visible: !background,
                        panel: None,
                        routes: quick::routes(),
                        route: 0,
                        sharing: None,
                        confirm: false,
                        result: None,
                        last_stage: String::new(),
                        stage_step: 0,
                        stage_label: String::new(),
                        stage_connected: false,
                        connecting_started: None,
                        last_elapsed_secs: 0,
                        last_retry_addr: None,
                        last_client_stderr: None,
                        client_alert: None,
                        host_alert: None,
                        host_alert_from_session: false,
                        copied_ip: None,
                        status: "Informe o IP do Host. Na primeira vez, digite o PIN exibido aqui no Host (ou use a senha permanente).".into(),
                    };
                    // On Wayland listening opens the system's sharing dialog, unless it was answered before.
                    let listen = simple
                        && (cfg!(any(windows, target_os = "macos"))
                            || cfg!(target_os = "linux")
                                && (!devices::wayland_session() || devices::portal_remembered()))
                        && lobby.settings.host.auto_listen;
                    lobby.load_hardware(listen, cx);
                    if simple {
                        lobby.refresh_host_peers(cx);
                    }
                    lobby
                })
            },
        )
        .expect("abrir launcher");
        cx.activate(true);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_filtering() {
        assert_eq!(filter_pin_chars("4a8-2 99"), "4829");
    }

    #[test]
    fn password_input_helpers_enforce_utf8_byte_limit_and_strip_controls() {
        let mut buf = String::new();
        append_password_chars(&mut buf, "ab\ncd\t");
        assert_eq!(buf, "abcd");

        // Each 'é' is 2 UTF-8 bytes; 65 * 2 = 130 bytes, so cap at 64 chars (128 bytes).
        let mut utf8_buf = String::new();
        append_password_chars(&mut utf8_buf, &"é".repeat(65));
        assert_eq!(utf8_buf.len(), 128);
        assert_eq!(utf8_buf.chars().count(), 64);

        let pasted = sanitize_password_paste(&format!("  minha\r\nsenha {}  ", "x".repeat(130)));
        assert!(pasted.starts_with("minhasenha "));
        assert!(pasted.len() <= 128);
        assert!(!pasted.chars().any(|c| c.is_control()));
    }

    #[test]
    fn lan_password_prompt_reconciliation_handles_saved_disabled_and_transient_miss() {
        let target: SocketAddr = "100.110.60.42:4343".parse().unwrap();
        let other: SocketAddr = "192.168.1.55:4343".parse().unwrap();
        let host_with_pw = quick::DiscoveredHost {
            address: target,
            name: "DESKTOP-UBL9KTP".into(),
            has_password: true,
            busy: false,
            virtual_display: true,
            via_tailscale: true,
        };
        let host_without_pw = quick::DiscoveredHost {
            has_password: false,
            ..host_with_pw.clone()
        };

        // Transient single-cycle UDP miss should not clear the prompt.
        assert!(!should_clear_lan_password_prompt(target, &[], &[]));
        // Host still advertising password keeps the prompt open.
        assert!(!should_clear_lan_password_prompt(
            target,
            &[other],
            std::slice::from_ref(&host_with_pw)
        ));
        // Becoming saved clears the prompt.
        assert!(should_clear_lan_password_prompt(
            target,
            &[target],
            std::slice::from_ref(&host_with_pw)
        ));
        // Explicitly reporting has_password == false clears the prompt.
        assert!(should_clear_lan_password_prompt(
            target,
            &[],
            &[host_without_pw]
        ));
    }

    #[test]
    fn client_catalog_parses_and_rejects_invalid_frames() {
        let mut cat = ClientCatalog::default();
        cat.set_extras(16, "42");
        assert!(cat.apply_frame(br#"["alpha","beta"]"#));
        assert_eq!(cat.names, vec!["alpha", "beta"]);
        assert!(
            cat.apply_frame(br#"{"v":1,"running":[0],"owned":[0],"result":"opened","index":0}"#)
        );
        assert_eq!(cat.running, vec![0]);
        assert_eq!(cat.owned, vec![0]);
        assert_eq!(cat.last_result.as_deref(), Some("opened"));
        assert_eq!(cat.last_index, Some(0));
        assert_eq!(
            cat.command_line(0),
            Some(format!("42 16 {}", B64.encode([0])))
        );
        assert_eq!(
            cat.command_line(32),
            Some(format!("42 16 {}", B64.encode([32])))
        );
        assert!(cat.command_line(33).is_none());
        assert!(cat.command_line(2).is_none());
        assert!(cat.command_line(24).is_none());
        assert!(!cat.apply_frame(br#"["bad/path"]"#));
        assert!(
            !cat.apply_frame(br#"{"v":2,"running":[],"owned":[],"result":"state","index":-1}"#)
        );
        assert!(
            !cat.apply_frame(br#"{"v":1,"running":[2],"owned":[],"result":"state","index":-1}"#)
        );
        assert!(
            !cat.apply_frame(br#"{"v":1,"running":[],"owned":[99],"result":"state","index":-1}"#)
        );
        assert!(!cat.apply_frame(br#"{"v":1,"running":[],"owned":[],"result":"state","index":2}"#));
        assert!(
            !cat.apply_frame(br#"{"v":1,"running":[],"owned":[],"result":"state","index":-2}"#)
        );
        cat.clear();
        assert!(cat.names.is_empty());
        assert!(cat.nonce.is_none());
        assert_eq!(cat.mask, 0);
    }

    #[test]
    fn ip_filter_and_destination_accept_lan_tailscale_ula_and_public() {
        assert_eq!(filter_ip_chars(" 100.64.10.2!x "), "100.64.10.2");
        assert!(stream_access::lan::destination("192.168.1.50").is_some());
        assert!(stream_access::lan::destination("100.64.10.2").is_some());
        assert!(stream_access::lan::destination("fd7a:115c:a1e0::1").is_some());
        assert!(stream_access::lan::destination("8.8.8.8").is_some());
        assert!(stream_access::lan::destination("2001:4860:4860::8888").is_some());
        assert!(stream_access::lan::destination("0.0.0.0").is_none());
        assert!(stream_access::lan::destination("224.0.0.1").is_none());
        assert!(stream_access::lan::destination("fe80::1").is_none());
    }

    #[test]
    fn apply_client_env_reflects_persistent_settings() {
        let mut cmd = Command::new("true");
        let prefs = settings::ClientSettings {
            session_mode: "game".into(),
            resolution: "custom".into(),
            custom_width: 2560,
            custom_height: 1440,
            resolution_scale: 125,
            fps: 120,
            bitrate_kbps: 35_000,
            fixed_bitrate: true,
            codec: "hevc".into(),
            display_target: "virtual".into(),
            only_virtual: true,
            window_mode: "fullscreen".into(),
            hdr: true,
            yuv444: false,
            vsync: true,
            frame_pacing: true,
            fullscreen: true,
            audio_channels: "5.1".into(),
            webcam_mode: "obs".into(),
            match_host_display: false,
            pointer_mode: "relative".into(),
            capture_system_shortcuts: "always".into(),
            audio: true,
            mute_host: true,
            overlay: true,
            microphone: true,
            clipboard: true,
            library: false,
        };
        apply_client_env(&mut cmd, &prefs, Some((3024, 1964)), true);
        let envs: std::collections::HashMap<_, _> = cmd
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_str()?.to_owned(), v?.to_str()?.to_owned())))
            .collect();
        assert_eq!(envs.get("STREAM_LISTEN").map(String::as_str), Some("1"));
        assert_eq!(envs.get("STREAM_OVERLAY").map(String::as_str), Some("1"));
        assert_eq!(envs.get("STREAM_MIC").map(String::as_str), Some("1"));
        assert_eq!(envs.get("STREAM_VSYNC").map(String::as_str), Some("1"));
        assert_eq!(
            envs.get("STREAM_FRAME_PACING").map(String::as_str),
            Some("1")
        );
        assert_eq!(envs.get("STREAM_SURROUND").map(String::as_str), Some("1"));
        assert_eq!(envs.get("STREAM_FULLSCREEN").map(String::as_str), Some("1"));
        assert_eq!(
            envs.get("STREAM_SESSION_MODE").map(String::as_str),
            Some("game")
        );
        assert_eq!(
            envs.get("STREAM_CLIENT_YUV444").map(String::as_str),
            Some("0")
        );
        assert_eq!(
            envs.get("STREAM_CLIENT_GAME_MODE").map(String::as_str),
            Some("1")
        );
        assert_eq!(
            envs.get("STREAM_MOUSE").map(String::as_str),
            Some("relative")
        );
        assert_eq!(
            envs.get("STREAM_CAPTURE_SYS_KEYS").map(String::as_str),
            Some("always")
        );
        assert_eq!(
            envs.get("STREAM_CLIENT_PROFILE").map(String::as_str),
            Some("1")
        );
        assert_eq!(
            envs.get("STREAM_CLIENT_WIDTH").map(String::as_str),
            Some("3200")
        );
        assert_eq!(
            envs.get("STREAM_CLIENT_HEIGHT").map(String::as_str),
            Some("1800")
        );
        assert_eq!(
            envs.get("STREAM_CLIENT_FPS").map(String::as_str),
            Some("120")
        );
        assert_eq!(
            envs.get("STREAM_CLIENT_KBPS").map(String::as_str),
            Some("35000")
        );
        assert_eq!(
            envs.get("STREAM_CLIENT_CODEC").map(String::as_str),
            Some("hevc")
        );
        assert_eq!(envs.get("STREAM_CLIENT_HDR").map(String::as_str), Some("1"));
        assert_eq!(
            envs.get("STREAM_CLIENT_ADAPT").map(String::as_str),
            Some("0")
        );
        assert_eq!(
            envs.get("STREAM_CLIENT_MATCH_DISPLAY").map(String::as_str),
            Some("0")
        );
        for key in [
            "STREAM_CLIENT_VIRTUAL_DISPLAY",
            "STREAM_CLIENT_ONLY_VIRTUAL",
            "STREAM_CLIENT_MUTE_HOST",
        ] {
            assert_eq!(envs.get(key).map(String::as_str), Some("1"));
        }
        assert_eq!(
            envs.get("STREAM_ACCEPT").map(String::as_str),
            Some("h264,hevc,10bit")
        );
        assert_eq!(
            envs.get("STREAM_NEARBY_EXTRAS").map(String::as_str),
            Some("1")
        );
        assert_eq!(envs.get("STREAM_CLIPBOARD").map(String::as_str), Some("1"));
        assert_eq!(envs.get("STREAM_LIBRARY").map(String::as_str), Some("0"));
        assert_eq!(
            envs.get("STREAM_CAMERA_APPS").map(String::as_str),
            Some("1")
        );
        assert_eq!(envs.get("STREAM_PREVIEW").map(String::as_str), Some("0"));
    }

    #[test]
    fn the_mouse_choice_reaches_the_player_in_every_session_mode() {
        assert_eq!(settings::ClientSettings::default().pointer_mode, "auto");
        for session in ["desktop", "game"] {
            for mouse in ["auto", "absolute", "relative"] {
                let mut cmd = Command::new("true");
                let prefs = settings::ClientSettings {
                    session_mode: session.into(),
                    pointer_mode: mouse.into(),
                    ..Default::default()
                };
                apply_client_env(&mut cmd, &prefs, None, true);
                let sent = |key: &str| {
                    cmd.get_envs()
                        .find(|(k, _)| *k == key)
                        .and_then(|(_, v)| v?.to_str())
                };
                assert_eq!(sent("STREAM_MOUSE"), Some(mouse));
                assert_eq!(sent("STREAM_SESSION_MODE"), Some(session));
            }
        }
    }

    #[test]
    fn connection_stage_mapping_covers_all_five_stages_and_connected() {
        assert_eq!(
            connection_stage_for_token("looking"),
            Some((1, "Procurando computador na rede…", false))
        );
        assert_eq!(
            connection_stage_for_token("connecting"),
            Some((2, "Conectando ao host (UDP 4343)…", false))
        );
        assert_eq!(
            connection_stage_for_token("auth"),
            Some((3, "Autenticando dispositivo…", false))
        );
        assert_eq!(
            connection_stage_for_token("authenticated"),
            Some((3, "Autenticando dispositivo…", false))
        );
        assert_eq!(
            connection_stage_for_token("negotiating"),
            Some((4, "Negociando vídeo e captura…", false))
        );
        assert_eq!(
            connection_stage_for_token("saving"),
            Some((4, "Negociando vídeo e captura…", false))
        );
        assert_eq!(
            connection_stage_for_token("waiting-video"),
            Some((5, "Aguardando primeiro quadro de vídeo…", false))
        );
        assert_eq!(
            connection_stage_for_token("video-ready"),
            Some((5, "Conectado", true))
        );
        assert_eq!(
            connection_stage_for_token("connected"),
            Some((5, "Conectado", true))
        );
        assert_eq!(rate_label(51_000, 53_000), "Conectado");
        assert_eq!(
            rate_label(21_250, 53_000),
            "Conectado · limitado pela rede: 21,2 de 53,0 Mbps"
        );
        assert!(connection_stage_for_token("desktop").is_some());
        assert!(connection_stage_for_token("mouse-only").is_some());
        assert!(connection_stage_for_token("unknown-token").is_none());
    }

    #[test]
    fn parse_client_stdout_alert_handles_structured_errors_warnings_and_legacy_tokens() {
        let sr = parse_client_stdout_alert(
            "error host-missing-screen-recording Ative Gravação de Tela no Mac Host.",
        )
        .expect("screen recording error");
        assert_eq!(sr.kind, AlertKind::Error);
        assert_eq!(sr.code, "host-missing-screen-recording");
        assert!(sr.title.contains("Gravação de Tela"));
        assert_eq!(sr.message, "Ative Gravação de Tela no Mac Host.");
        assert!(sr.actions.contains(&AlertAction::Retry));
        assert!(sr.actions.contains(&AlertAction::OpenLogs));

        let udp = parse_client_stdout_alert("error udp-4343-blocked Firewall bloqueou UDP 4343")
            .expect("udp blocked");
        assert_eq!(udp.kind, AlertKind::Error);
        assert_eq!(udp.code, "udp-4343-blocked");
        assert!(udp.title.contains("UDP 4343"));
        assert!(udp.actions.contains(&AlertAction::Retry));
        assert!(udp.actions.contains(&AlertAction::OpenLogs));

        let vt = parse_client_stdout_alert("error video-timeout Nenhum quadro recebido em 6s")
            .expect("video timeout");
        assert_eq!(vt.kind, AlertKind::Error);
        assert_eq!(vt.code, "video-timeout");
        assert!(vt.title.contains("Tela preta"));
        assert!(vt.actions.contains(&AlertAction::TryH264));
        assert!(vt.actions.contains(&AlertAction::OpenLogs));

        let dec = parse_client_stdout_alert("error decoder-failed NVDEC init error")
            .expect("decoder failed");
        assert_eq!(dec.kind, AlertKind::Error);
        assert!(dec.actions.contains(&AlertAction::TryH264));

        for code in [
            "host-missing-accessibility",
            "local-network-denied",
            "host-busy",
            "host-peer-limit",
            "pin-expired",
            "host-capture-failed",
            "host-display-unavailable",
            "host-unreachable",
            "certificate",
        ] {
            let parsed = parse_client_stdout_alert(&format!("error {code} detalhe {code}"))
                .unwrap_or_else(|| panic!("expected alert for {code}"));
            assert_eq!(parsed.kind, AlertKind::Error);
            assert_eq!(parsed.code, code);
            assert!(!parsed.title.is_empty());
        }

        let warn_acc = parse_client_stdout_alert(
            "warning host-missing-accessibility Conectado em modo visualização.",
        )
        .expect("accessibility warning");
        assert_eq!(warn_acc.kind, AlertKind::Warning);
        assert_eq!(warn_acc.code, "host-missing-accessibility");

        let warn_stall = parse_client_stdout_alert("warning video-stalled Nenhum quadro em 5s")
            .expect("video stalled warning");
        assert_eq!(warn_stall.kind, AlertKind::Warning);
        assert!(warn_stall.actions.contains(&AlertAction::TryH264));

        for legacy in [
            "pin-wrong",
            "pin-denied",
            "password-wrong",
            "password-disabled",
            "revoked",
            "certificate",
            "mic-denied",
            "video-unavailable",
            "audio-unavailable",
            "mic-unavailable",
        ] {
            let alert = parse_client_stdout_alert(legacy)
                .unwrap_or_else(|| panic!("expected alert for legacy token {legacy}"));
            assert_eq!(alert.code, legacy);
        }
        assert!(parse_client_stdout_alert("connected").is_none());
        // Good news takes the warning away instead of becoming one.
        assert!(parse_client_stdout_alert("mic-back").is_none());
    }

    #[test]
    fn parse_host_stdout_alert_handles_permissions_capture_and_host_errors() {
        let pm_sr = parse_host_stdout_alert(
            "permission-missing screen_recording Conceda Gravação de Tela no Mac.",
        )
        .expect("screen recording missing");
        assert_eq!(pm_sr.kind, AlertKind::Error);
        assert_eq!(pm_sr.code, "permission-missing:screen_recording");
        assert!(pm_sr.title.contains("Gravação de Tela"));
        assert!(pm_sr.actions.contains(&AlertAction::OpenLogs));

        let pm_acc =
            parse_host_stdout_alert("permission-missing accessibility Sem controle remoto.")
                .expect("accessibility missing");
        assert_eq!(pm_acc.kind, AlertKind::Warning);
        assert_eq!(pm_acc.code, "permission-missing:accessibility");

        let cap = parse_host_stdout_alert("capture-failed DXGI output lost")
            .expect("capture failed with reason");
        assert_eq!(cap.kind, AlertKind::Error);
        assert_eq!(cap.code, "capture-failed");
        assert_eq!(cap.message, "DXGI output lost");

        let cap_bare = parse_host_stdout_alert("capture-failed").expect("bare capture failed");
        assert_eq!(cap_bare.kind, AlertKind::Error);
        assert!(!cap_bare.message.is_empty());

        let he = parse_host_stdout_alert("host-error host-capture-failed NVENC falhou")
            .expect("host error");
        assert_eq!(he.kind, AlertKind::Error);
        assert_eq!(he.code, "host-capture-failed");
        assert_eq!(he.message, "NVENC falhou");

        let hw = parse_host_stdout_alert("host-warning encoder-fallback Usando CPU libx264")
            .expect("host warning");
        assert_eq!(hw.kind, AlertKind::Warning);
        assert_eq!(hw.code, "encoder-fallback");
        assert_eq!(hw.message, "Usando CPU libx264");

        assert!(parse_host_stdout_alert("available").is_none());
        assert!(parse_host_stdout_alert("desktop").is_none());
    }

    #[test]
    fn route_ip_classification_permission_summary_and_stderr_extraction() {
        assert_eq!(classify_route_ip("192.168.1.50".parse().unwrap()), "LAN");
        assert_eq!(classify_route_ip("10.0.0.12".parse().unwrap()), "LAN");
        assert_eq!(
            classify_route_ip("100.110.60.42".parse().unwrap()),
            "Tailscale"
        );
        assert_eq!(
            classify_route_ip("fd7a:115c:a1e0::1".parse().unwrap()),
            "IPv6"
        );
        assert_eq!(classify_route_ip("127.0.0.1".parse().unwrap()), "Local");

        assert_eq!(format_missing_permissions_summary(&[]), None);
        assert_eq!(
            format_missing_permissions_summary(&[
                "screen_recording".into(),
                "accessibility".into()
            ]),
            Some("Permissão pendente no Host: Gravação de Tela e Acessibilidade".into())
        );

        let info_with: RemoteHostInfo = serde_json::from_str(
            r#"{"name":"MacMini","has_password":false,"v":4,"missing_permissions":["screen_recording"]}"#,
        )
        .unwrap();
        assert_eq!(info_with.missing_permissions, vec!["screen_recording"]);
        let info_legacy: RemoteHostInfo =
            serde_json::from_str(r#"{"name":"PC","has_password":false,"v":3}"#).unwrap();
        assert!(info_legacy.missing_permissions.is_empty());

        assert!(extract_meaningful_stderr_line("   ").is_none());
        assert!(extract_meaningful_stderr_line("frame 42 ok").is_none());
        let extracted =
            extract_meaningful_stderr_line("session_error: connect failed password=supersecret")
                .expect("meaningful error line");
        assert!(extracted.contains("session_error"));
        assert!(!extracted.contains("supersecret"));
        assert!(extracted.contains("[REDACTED]"));
    }
}
