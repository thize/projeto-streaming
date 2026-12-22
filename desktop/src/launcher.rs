#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// quick.rs privately loads session_log.rs via #[path = "session_log.rs"].
#![allow(clippy::duplicate_mod)]
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use gpui::{
    App, Bounds, Context, FontWeight, Window, WindowAppearance, WindowBounds, WindowOptions, div,
    prelude::*, px, rgb, size,
};
use std::{net::SocketAddr, process::Command};
mod access_panel;
mod clipboard;
mod devices;
mod lobby_profiles;
mod quick;
mod session_log;
mod session_state;
mod settings;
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
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ClientField {
    #[default]
    None,
    Ip,
    Password,
    DiscoveredPassword,
    CustomWidth,
    CustomHeight,
    CustomFps,
    RenameDevice,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum HostField {
    #[default]
    None,
    Pin,
    PermanentPassword,
}

#[derive(Clone, Copy)]
pub(crate) struct Theme {
    pub canvas: u32,
    pub card: u32,
    pub soft: u32,
    pub accent_soft: u32,
    pub line: u32,
    pub text: u32,
    pub dim: u32,
    pub blue: u32,
    #[allow(dead_code)]
    pub blue_hover: u32,
    pub link: u32,
    pub ok: u32,
    pub ok_soft: u32,
    pub danger: u32,
    pub danger_soft: u32,
    pub warn: u32,
    pub warn_soft: u32,
    pub tab_active: u32,
    pub tab_text: u32,
    pub hover: u32,
    pub on_blue: u32,
}

impl Theme {
    pub(crate) fn from_window(window: &Window) -> Self {
        match window.appearance() {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self {
                canvas: 0x12171e,
                card: 0x1a2029,
                soft: 0x242d39,
                accent_soft: 0x213248,
                line: 0x39424e,
                text: 0xedf3fb,
                dim: 0xb1bfce,
                blue: 0x2875d7,
                blue_hover: 0x3582e6,
                link: 0xaacfff,
                ok: 0x6ee6ac,
                ok_soft: 0x1c352d,
                danger: 0xff9999,
                danger_soft: 0x3a2126,
                warn: 0xffd08a,
                warn_soft: 0x382e1d,
                tab_active: 0x2875d7,
                tab_text: 0xffffff,
                hover: 0x2f3a4a,
                on_blue: 0xffffff,
            },
            _ => Self {
                canvas: 0xe9edf2,
                card: 0xffffff,
                soft: 0xf5f7fa,
                accent_soft: 0xecf4ff,
                line: 0xdce1e7,
                text: 0x202731,
                dim: 0x55616f,
                blue: 0x0965c9,
                blue_hover: 0x0857b0,
                link: 0x0965c9,
                ok: 0x147047,
                ok_soft: 0xe7f6ee,
                danger: 0xbb2525,
                danger_soft: 0xfdecec,
                warn: 0x8a5400,
                warn_soft: 0xfff4db,
                tab_active: 0x263044,
                tab_text: 0xffffff,
                hover: 0xe4e9f0,
                on_blue: 0xffffff,
            },
        }
    }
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

fn format_pin(pin: &str) -> String {
    pin.chars()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join(" ")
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
        "video-ready" | "connected" => Some((5, "Conectado", true)),
        _ => None,
    }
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
                "Permissão de Acessibilidade pendente no Mac Host".to_owned(),
                fallback_msg(
                    "No Mac Host, abra Ajustes do Sistema → Privacidade e Segurança → Acessibilidade, ative o Stream e reconecte.",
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
            "udp-4343-blocked" => (
                "Porta UDP 4343 bloqueada (Firewall)".to_owned(),
                fallback_msg(
                    "O Host foi encontrado na rede (UDP 4344), mas a porta de transmissão UDP 4343 está bloqueada pelo firewall.",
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
            "host-unreachable" | "connect-timeout" | "connect-failed" => (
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
            other => (
                format!("Erro na conexão ({other})"),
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
                "Modo somente visualização (Acessibilidade pendente no Mac Host)".to_owned(),
                fallback_msg(
                    "O Mac Host está sem permissão de Acessibilidade. Autorize Acessibilidade no Mac Host para controlar mouse e teclado.",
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
            title: "Áudio indisponível".into(),
            message: "Não foi possível reproduzir o áudio desta sessão.".into(),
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
            title: "Áudio indisponível neste Host".into(),
            message: "Confira o dispositivo de som e saída de voz do computador.".into(),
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
                "Rede"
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
    settings: AppSettings,
    devices: devices::Devices,
    active: Vec<SocketAddr>,
    library: Library,
    saved_devices: SavedDevices,
    connecting_addr: Option<SocketAddr>,
    connecting_cert: Option<String>,
    connecting_name: Option<String>,
    confirm_forget: Option<SocketAddr>,
    focus: gpui::FocusHandle,
    tab: ViewTab,
    settings_open: bool,
    settings_tab: ViewTab,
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
    custom_width_input: String,
    custom_height_input: String,
    custom_fps_input: String,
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
                        self.availability = msg;
                    } else {
                        self.status = msg;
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
                        self.availability = format!("Logs em: {}", dir.display());
                        self.host_alert = Some(alert);
                    } else {
                        self.status = format!("Logs em: {}", dir.display());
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
                    self.availability = alert.message.clone();
                    self.host_alert = Some(alert);
                } else {
                    self.status = alert.message.clone();
                    self.client_alert = Some(alert);
                }
            }
        }
    }

    fn copy_host_ip(&mut self, ip: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(ip.clone()));
        self.copied_ip = Some((ip.clone(), std::time::Instant::now()));
        self.availability = format!("IP {ip} copiado.");
        cx.notify();
    }

    fn retry_client_connection(&mut self, force_h264: bool, cx: &mut Context<Self>) {
        if force_h264 {
            self.settings.client.codec = "h264".into();
            self.settings.client.yuv444 = false;
            let _ = self.settings.save();
            session_log::info("launcher", "retry_h264_420 enabled by user");
        }
        if self.result.is_some() {
            self.cancel_active_client();
        }
        self.client_alert = None;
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
        if !self.host_active_session
            && self.sharing.is_none()
            && self.listener.is_some()
            && self.pin_request.is_none()
            && self.request.is_none()
        {
            self.available();
        }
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
                        s.availability = "Dispositivo revogado.".into();
                        s.refresh_host_peers(cx);
                    }
                    Err(e) => s.availability = e.to_string(),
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
        self.connecting_name = None;
        self.stage_step = 0;
        self.stage_label.clear();
        self.stage_connected = false;
        self.connecting_started = None;
        self.last_elapsed_secs = 0;
        self.client_catalog.clear();
        self.cancel_lan_password_prompt();
        self.last_stage = "cancelled".into();
        self.status = "Conexão encerrada.".into();
    }

    fn connect_client(&mut self, cx: &mut Context<Self>) {
        if self.result.is_some() {
            self.cancel_active_client();
            cx.notify();
            return;
        }
        self.focus_field = ClientField::None;
        let Some(addr) = self.resolve_client_addr() else {
            self.status =
                "Digite ou escolha um IP local/Tailscale válido (ex.: 192.168.1.50 ou 100.x.y.z)."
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

    fn commit_custom_resolution(&mut self) {
        if let Ok(w) = self.custom_width_input.trim().parse::<u16>()
            && (640..=7680).contains(&w)
        {
            self.settings.client.custom_width = w & !1;
        }
        if let Ok(h) = self.custom_height_input.trim().parse::<u16>()
            && (360..=4320).contains(&h)
        {
            self.settings.client.custom_height = h & !1;
        }
        self.custom_width_input = self.settings.client.custom_width.to_string();
        self.custom_height_input = self.settings.client.custom_height.to_string();
        let _ = self.settings.save();
    }

    fn commit_custom_fps(&mut self) {
        if let Ok(fps) = self.custom_fps_input.trim().parse::<u16>() {
            self.settings.client.fps = fps.clamp(10, 500);
        }
        self.custom_fps_input = self.settings.client.fps.to_string();
        let _ = self.settings.save();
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
            self.status = format!("Abrindo {}", found.display());
        } else {
            self.status =
                "Execute `python3 ferramentas/benchmark.py` para gerar benchmark.html.".into();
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
        self.client_alert = None;
        self.last_client_stderr = None;
        self.last_retry_addr = Some(addr);
        self.client_catalog.clear();
        let (tx, rx) = std::sync::mpsc::channel();
        match launch(
            &target,
            &self.settings.client,
            self.client_native_size,
            mode,
            self.settings.debug_logs,
            Some(tx),
        ) {
            Ok((result, cmd_tx, cancel_tx)) => {
                self.connecting_addr = Some(addr);
                self.connecting_cert = None;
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
                    let list = quick::scan_info();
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
        let exe = std::env::current_exe()
            .ok()
            .map(|p| p.with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX)));
        let Some(exe) = exe else {
            self.status = "Não foi possível localizar stream.".into();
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
        cx.notify();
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
                s.status = if ok {
                    format!("Diagnóstico salvo: {filename}")
                } else {
                    "Falha ao gerar diagnóstico.".into()
                };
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
        let simple = std::env::args_os().len() == 1;
        if self.panel.is_some() || !simple {
            self.act(key, cx);
            return;
        }
        let cmd_mod = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;

        if self.tab == ViewTab::Host && !self.settings_open {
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
                        "escape" => {
                            self.host_focus = HostField::None;
                            cx.notify();
                            return;
                        }
                        "enter" => {
                            self.save_host_password(cx);
                            return;
                        }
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
                HostField::None => {}
            }
        }

        if self.tab == ViewTab::Client || self.settings_open {
            match self.focus_field {
                ClientField::Ip if !self.settings_open => {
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
                            let avail = 64 - self.client_ip.len();
                            self.client_ip.extend(clean.chars().take(avail));
                            cx.notify();
                        }
                    }
                    return;
                }
                ClientField::Password if !self.settings_open => {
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
                ClientField::DiscoveredPassword if !self.settings_open => {
                    match key {
                        "escape" => {
                            self.cancel_lan_password_prompt();
                            cx.notify();
                            return;
                        }
                        "enter" => {
                            self.submit_lan_password(cx);
                            return;
                        }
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
                ClientField::CustomWidth | ClientField::CustomHeight | ClientField::CustomFps
                    if self.settings_open =>
                {
                    let is_w = self.focus_field == ClientField::CustomWidth;
                    let is_h = self.focus_field == ClientField::CustomHeight;
                    match key {
                        "escape" | "enter" => {
                            if is_w || is_h {
                                self.commit_custom_resolution();
                            } else {
                                self.commit_custom_fps();
                            }
                            self.focus_field = ClientField::None;
                            cx.notify();
                            return;
                        }
                        "backspace" => {
                            if is_w {
                                self.custom_width_input.pop();
                            } else if is_h {
                                self.custom_height_input.pop();
                            } else {
                                self.custom_fps_input.pop();
                            }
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
                        let buf = if is_w {
                            &mut self.custom_width_input
                        } else if is_h {
                            &mut self.custom_height_input
                        } else {
                            &mut self.custom_fps_input
                        };
                        let max_len = if is_w || is_h { 4 } else { 3 };
                        for ch in raw.chars() {
                            if ch.is_ascii_digit() && buf.len() < max_len {
                                buf.push(ch);
                            }
                        }
                        cx.notify();
                    }
                    return;
                }
                ClientField::RenameDevice if !self.settings_open => {
                    match key {
                        "escape" => {
                            self.rename_addr = None;
                            self.rename_input.clear();
                            self.focus_field = ClientField::None;
                            cx.notify();
                            return;
                        }
                        "enter" => {
                            self.commit_rename_device();
                            cx.notify();
                            return;
                        }
                        "backspace" => {
                            self.rename_input.pop();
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
                            if !ch.is_control() && self.rename_input.len() < 48 {
                                self.rename_input.push(ch);
                            }
                        }
                        cx.notify();
                    }
                    return;
                }
                _ => {}
            }
        }

        self.act(key, cx);
    }

    fn act(&mut self, key: &str, cx: &mut Context<Self>) {
        if key != "screen" {
            self.confirm = false;
        }
        let address = self.routes[self.route];
        match key {
            "tab-client" => {
                self.settings_open = false;
                self.focus_field = ClientField::None;
                self.host_focus = HostField::None;
                self.tab = ViewTab::Client;
            }
            "tab-host" => {
                self.cancel_lan_password_prompt();
                self.settings_open = false;
                self.focus_field = ClientField::None;
                self.host_focus = if self.pin_request.is_some() {
                    HostField::Pin
                } else {
                    HostField::None
                };
                self.tab = ViewTab::Host;
                self.refresh_host_peers(cx);
            }
            "toggle-settings" => {
                self.cancel_lan_password_prompt();
                if !self.settings_open {
                    self.settings_tab = self.tab;
                }
                self.settings_open = !self.settings_open;
                self.focus_field = ClientField::None;
                self.host_focus = HostField::None;
                if self.settings_open && self.settings_tab == ViewTab::Host {
                    self.devices.refresh_hardware();
                }
            }
            "settings-tab-client" => {
                self.settings_tab = ViewTab::Client;
                self.focus_field = ClientField::None;
            }
            "settings-tab-host" => {
                self.settings_tab = ViewTab::Host;
                self.focus_field = ClientField::None;
                self.devices.refresh_hardware();
            }
            "focus-ip" => self.focus_field = ClientField::Ip,
            "focus-client-pw" => self.focus_field = ClientField::Password,
            "focus-lan-pw" if self.result.is_none() && self.lan_pw_addr.is_some() => {
                self.focus_field = ClientField::DiscoveredPassword;
            }
            "paste-lan-pw" if self.result.is_none() && self.lan_pw_addr.is_some() => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .unwrap_or_default();
                self.lan_pw_input = sanitize_password_paste(&text);
                self.lan_pw_error = None;
                self.focus_field = ClientField::DiscoveredPassword;
            }
            "toggle-show-lan-pw" => self.show_lan_pw = !self.show_lan_pw,
            "submit-lan-pw" => return self.submit_lan_password(cx),
            "cancel-lan-pw" => self.cancel_lan_password_prompt(),
            "focus-custom-w" => self.focus_field = ClientField::CustomWidth,
            "focus-custom-h" => self.focus_field = ClientField::CustomHeight,
            "focus-custom-fps" => self.focus_field = ClientField::CustomFps,
            "commit-custom-res" => {
                self.commit_custom_resolution();
                self.focus_field = ClientField::None;
            }
            "commit-custom-fps" => {
                self.commit_custom_fps();
                self.focus_field = ClientField::None;
            }
            "commit-rename" => self.commit_rename_device(),
            "cancel-rename" => {
                self.rename_addr = None;
                self.rename_input.clear();
                self.focus_field = ClientField::None;
            }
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
            "toggle-host-pin-view" => {
                self.host_pin_perms = if self.host_pin_perms & quick::PERM_CONTROL != 0 {
                    0
                } else {
                    quick::PERM_ALL
                };
            }
            "pin-confirm" => self.submit_host_pin(false),
            "pin-deny" => self.submit_host_pin(true),
            "host-pw-save" => return self.save_host_password(cx),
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
            "host-toggle-display-mode" => {
                self.settings.host.allow_client_display_mode =
                    !self.settings.host.allow_client_display_mode;
                self.persist_and_apply_host_settings();
            }
            "host-toggle-virtual-display" => {
                self.settings.host.allow_virtual_display =
                    !self.settings.host.allow_virtual_display;
                self.persist_and_apply_host_settings();
            }
            "host-cycle-max-bitrate" => {
                let choices = [0u32, 150_000, 50_000, 25_000, 12_000];
                let idx = choices
                    .iter()
                    .position(|&v| v == self.settings.host.max_bitrate_kbps)
                    .map_or(0, |i| (i + 1) % choices.len());
                self.settings.host.max_bitrate_kbps = choices[idx];
                self.persist_and_apply_host_settings();
            }
            "host-cycle-encoder" => {
                let choices = ["auto", "nvenc", "amf", "qsv", "cpu"];
                let idx = choices
                    .iter()
                    .position(|&v| v == self.settings.host.encoder_backend.as_str())
                    .map_or(0, |i| (i + 1) % choices.len());
                self.settings.host.encoder_backend = choices[idx].to_owned();
                self.persist_and_apply_host_settings();
            }
            "client-cycle-resolution" => {
                let choices: Vec<&str> = if self.client_native_size.is_some() {
                    vec![
                        "client_native",
                        "host_native",
                        "720p",
                        "1080p",
                        "1440p",
                        "2560x1080",
                        "3440x1440",
                        "4k",
                        "custom",
                    ]
                } else {
                    vec![
                        "host_native",
                        "720p",
                        "1080p",
                        "1440p",
                        "2560x1080",
                        "3440x1440",
                        "4k",
                        "custom",
                    ]
                };
                let idx = choices
                    .iter()
                    .position(|&v| v == self.settings.client.resolution.as_str())
                    .map_or(0, |i| (i + 1) % choices.len());
                self.settings.client.resolution = choices[idx].to_owned();
                let _ = self.settings.save();
            }
            "client-cycle-scale" => {
                let choices = [100u16, 125, 150, 175, 200, 50, 75, 85];
                let idx = choices
                    .iter()
                    .position(|&v| v == self.settings.client.resolution_scale)
                    .map_or(0, |i| (i + 1) % choices.len());
                self.settings.client.resolution_scale = choices[idx];
                let _ = self.settings.save();
            }
            "client-cycle-fps" => {
                let choices = [30u16, 60, 90, 120, 144, 165, 240, 360];
                let idx = choices
                    .iter()
                    .position(|&v| v == self.settings.client.fps)
                    .map_or(1, |i| (i + 1) % choices.len());
                self.settings.client.fps = choices[idx];
                self.custom_fps_input = self.settings.client.fps.to_string();
                let _ = self.settings.save();
            }
            "client-cycle-bitrate" => {
                let choices = [
                    0u32, 500, 1_000, 4_000, 8_000, 12_000, 20_000, 35_000, 50_000, 80_000,
                    100_000, 150_000, 250_000, 500_000,
                ];
                let idx = choices
                    .iter()
                    .position(|&v| v == self.settings.client.bitrate_kbps)
                    .map_or(0, |i| (i + 1) % choices.len());
                self.settings.client.bitrate_kbps = choices[idx];
                let _ = self.settings.save();
            }
            "client-cycle-codec" => {
                let choices = ["auto", "h264", "hevc", "av1"];
                let idx = choices
                    .iter()
                    .position(|&v| v == self.settings.client.codec.as_str())
                    .map_or(0, |i| (i + 1) % choices.len());
                self.settings.client.codec = choices[idx].to_owned();
                let _ = self.settings.save();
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
            "client-mode-desktop" => {
                self.settings.client.session_mode = "desktop".into();
                self.settings.client.yuv444 = true;
                self.settings.client.mouse_mode = "absolute".into();
                self.settings.client.vsync = false;
                self.settings.client.audio_fec = true;
                let _ = self.settings.save();
            }
            "client-mode-game" => {
                self.settings.client.session_mode = "game".into();
                self.settings.client.yuv444 = false;
                self.settings.client.mouse_mode = "relative".into();
                self.settings.client.vsync = false;
                self.settings.client.audio_fec = true;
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
            "client-toggle-audio-fec" => {
                self.settings.client.audio_fec = !self.settings.client.audio_fec;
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
            "client-cycle-webcam" => {
                self.settings.client.webcam_mode =
                    match self.settings.client.webcam_mode.as_str() {
                        "off" => "obs",
                        "obs" => "preview",
                        _ => "off",
                    }
                    .into();
                let _ = self.settings.save();
            }
            "client-toggle-hdr" => {
                self.settings.client.hdr = !self.settings.client.hdr;
                let _ = self.settings.save();
            }
            "client-toggle-match-display" => {
                let next = !self.settings.client.match_host_display;
                self.settings.client.match_host_display = next;
                self.settings.client.display_target =
                    if next { "host_match" } else { "host" }.into();
                let _ = self.settings.save();
            }
            "client-toggle-mouse" => {
                self.settings.client.mouse_mode = if self.settings.client.mouse_mode == "relative" {
                    "absolute".into()
                } else {
                    "relative".into()
                };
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
                self.settings_tab = ViewTab::Client;
                self.settings_open = true;
                self.focus_field = ClientField::None;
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
            "diagnose" => return self.run_diagnose(cx),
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
            "dismiss-client-alert" => self.client_alert = None,
            "dismiss-host-alert" => self.host_alert = None,
            "alert-retry" => return self.retry_client_connection(false, cx),
            "alert-try-h264" => return self.retry_client_connection(true, cx),
            "connect-primary" => return self.connect_client(cx),
            "cancel-client" => self.cancel_active_client(),
            "paste-ip" if self.result.is_none() => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .unwrap_or_default();
                let clean = filter_ip_chars(text.trim());
                if !clean.is_empty() {
                    self.client_ip = clean;
                    self.focus_field = ClientField::None;
                }
            }
            "paste-client-pw" => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .unwrap_or_default();
                self.client_password = text
                    .trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(128)
                    .collect();
            }
            "allow" | "desktop" | "deny" => {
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
            "enter"
                if std::env::args_os().len() == 1
                    && self.panel.is_none()
                    && self.tab == ViewTab::Client
                    && !self.settings_open =>
            {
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
        self.client_alert = Some(alert);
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
                    if let Some(alert) = &mut self.client_alert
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
                ["sound-received"] => {
                    session_log::info("launcher-client", "sound-received");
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
                            if let Some(addr) = self.connecting_addr {
                                let _ = self.saved_devices.remember_named(
                                    addr,
                                    self.connecting_cert.clone(),
                                    self.connecting_name.as_deref(),
                                    unix_now(),
                                );
                            }
                            if self
                                .client_alert
                                .as_ref()
                                .is_some_and(|a| a.code == "video-stalled")
                            {
                                self.client_alert = None;
                            }
                            self.status =
                                "Conectado · Ctrl+Alt+Shift+Z libera/captura o mouse · Ctrl+Alt+Shift+Q encerra."
                                    .into();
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
                                    self.settings_open = false;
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
                                    self.settings_open = false;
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
                            code: if self.last_stage.is_empty() {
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
            self.connecting_name = None;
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
                if key == "paste" || (host.paired.is_none() && std::env::args_os().len() == 1) {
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
                    .args(["wake", mac])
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

    fn render_setting_row(
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        on: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        div()
            .border_t_1()
            .border_color(rgb(theme.line))
            .pt_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_xs().text_color(rgb(theme.dim)).child(subtitle)),
            )
            .child(
                div()
                    .id(id)
                    .cursor_pointer()
                    .rounded_md()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .border_1()
                    .border_color(rgb(if on { theme.blue } else { theme.line }))
                    .bg(rgb(if on { theme.blue } else { theme.soft }))
                    .text_color(rgb(if on { theme.on_blue } else { theme.dim }))
                    .child(if on { "Ativo" } else { "Desligado" })
                    .on_click(cx.listener(move |s, _, _, cx| s.act(id, cx))),
            )
            .into_any_element()
    }

    fn render_cycle_row(
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        value: String,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        div()
            .border_t_1()
            .border_color(rgb(theme.line))
            .pt_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_xs().text_color(rgb(theme.dim)).child(subtitle)),
            )
            .child(
                div()
                    .id(id)
                    .cursor_pointer()
                    .rounded_md()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .border_1()
                    .border_color(rgb(theme.line))
                    .bg(rgb(theme.soft))
                    .text_color(rgb(theme.link))
                    .child(value)
                    .on_click(cx.listener(move |s, _, _, cx| s.act(id, cx))),
            )
            .into_any_element()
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
        let bitrate = if self.settings.client.bitrate_kbps == 0 {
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
            " · HDR"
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

    fn render_client_settings(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let (eff_w, eff_h) = self.effective_client_dims();
        let res_label = match self.settings.client.resolution.as_str() {
            "client_native" | "client_safe" => {
                if let Some((cw, ch)) = self.client_native_size {
                    let ar = stream_access::profile::aspect_ratio_label(cw, ch);
                    format!("Tela do Cliente · {cw}×{ch} ({ar})")
                } else {
                    "Nativa do Host".to_owned()
                }
            }
            "720p" => "720p · 1280×720 (16:9)".to_owned(),
            "1080p" => "1080p · 1920×1080 (16:9)".to_owned(),
            "1440p" => "1440p · 2560×1440 (16:9)".to_owned(),
            "2560x1080" => "Ultrawide · 2560×1080 (21:9)".to_owned(),
            "3440x1440" => "Ultrawide QHD · 3440×1440 (21:9)".to_owned(),
            "4k" => "4K UHD · 3840×2160 (16:9)".to_owned(),
            "custom" => {
                let ar = stream_access::profile::aspect_ratio_label(
                    self.settings.client.custom_width,
                    self.settings.client.custom_height,
                );
                format!(
                    "Personalizada · {}×{} ({ar})",
                    self.settings.client.custom_width, self.settings.client.custom_height
                )
            }
            _ => "Nativa do Host".to_owned(),
        };
        let scale_label = if eff_w == 0 || eff_h == 0 {
            format!("{}% · segue o Host", self.settings.client.resolution_scale)
        } else {
            let ar = stream_access::profile::aspect_ratio_label(eff_w, eff_h);
            format!(
                "{}% · saída {eff_w}×{eff_h} ({ar})",
                self.settings.client.resolution_scale
            )
        };
        let auto_kbps_est = {
            let auto = stream_access::profile::auto_kbps(eff_w, eff_h, self.settings.client.fps);
            if self.settings.client.yuv444 {
                ((u64::from(auto) * 150) / 100).min(500_000) as u32
            } else {
                auto
            }
        };
        let bitrate_label = if self.settings.client.bitrate_kbps == 0 {
            format!("Automático ({} Mbps)", (auto_kbps_est + 500) / 1000)
        } else if self.settings.client.bitrate_kbps < 1000 {
            format!(
                "{:.1} Mbps",
                f64::from(self.settings.client.bitrate_kbps) / 1000.0
            )
        } else {
            format!("{} Mbps", (self.settings.client.bitrate_kbps + 500) / 1000)
        };
        let codec_label = match self.settings.client.codec.as_str() {
            "h264" => "H.264 (Compatibilidade)",
            "hevc" => "HEVC / H.265 (Nitidez)",
            "av1" => "AV1 (Experimental)",
            _ => "Automático (Recomendado)",
        }
        .to_owned();
        let mouse_label = if self.settings.client.mouse_mode == "relative" {
            "Mouse de jogo (Relativo)"
        } else {
            "Cursor normal (Desktop)"
        }
        .to_owned();
        let shortcuts_hint = match self.settings.client.capture_system_shortcuts.as_str() {
            "never" => {
                "Alt+Tab, Win e atalhos do sistema permanecem no cliente. Ctrl+Alt+Shift+Z libera/captura o mouse na janela; Ctrl+Alt+Shift+K alterna atalhos."
            }
            "always" => {
                "Passa Alt+Tab, Win, Cmd+Tab, Ctrl+Shift+Esc e PrintScreen ao host em janela e tela cheia. Ctrl+Alt+Shift+Z libera/captura o mouse na janela; Ctrl+Alt+Shift+K alterna."
            }
            _ => {
                "Passa atalhos do sistema ao host automaticamente em tela cheia. Ctrl+Alt+Shift+Z libera/captura o mouse na janela; Ctrl+Alt+Shift+K alterna."
            }
        };
        let webcam_label = match self.settings.client.webcam_mode.as_str() {
            "obs" => "Apps (OBS Virtual Camera · 640×360)",
            "preview" => "Prévia na janela do Host (160×90)",
            _ => "Desativada",
        }
        .to_owned();
        let display_hint = match self.settings.client.display_target.as_str() {
            "virtual" => {
                "Cria um monitor virtual isolado no Host com a resolução acima (não altera a tela física)."
            }
            "host_match" => {
                "Ajusta temporariamente o monitor físico do Host (Windows) e restaura ao sair."
            }
            _ => "Usa o monitor físico atual do Host com escala automática.",
        };
        let custom_ar = match (
            self.custom_width_input.trim().parse::<u16>(),
            self.custom_height_input.trim().parse::<u16>(),
        ) {
            (Ok(w), Ok(h)) if (640..=7680).contains(&w) && (360..=4320).contains(&h) => {
                format!("→ {}", stream_access::profile::aspect_ratio_label(w, h))
            }
            _ => "640–7680 × 360–4320".to_owned(),
        };

        div()
            .flex()
            .flex_col()
            .gap_3()
            // Card 1: Tela e Monitor no Host
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_1()
                    .border_color(rgb(theme.line))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Tela e Monitor no Host"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div().flex().gap_1().children(
                                    [
                                        ("client-display-host", "Monitor do Host", "host"),
                                        ("client-display-match", "Ajustar monitor", "host_match"),
                                        ("client-display-virtual", "Monitor Virtual", "virtual"),
                                    ]
                                    .into_iter()
                                    .map(|(id, label, key)| {
                                        let active = self.settings.client.display_target == key;
                                        div()
                                            .id(id)
                                            .flex_1()
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .flex()
                                            .justify_center()
                                            .border_1()
                                            .border_color(rgb(if active {
                                                theme.blue
                                            } else {
                                                theme.line
                                            }))
                                            .bg(rgb(if active {
                                                theme.accent_soft
                                            } else {
                                                theme.soft
                                            }))
                                            .text_color(rgb(if active {
                                                theme.link
                                            } else {
                                                theme.dim
                                            }))
                                            .child(label)
                                            .on_click(cx.listener(move |s, _, _, cx| s.act(id, cx)))
                                    }),
                                ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme.dim))
                                    .child(display_hint),
                            ),
                    )
                    .child(Self::render_cycle_row(
                        "client-cycle-resolution",
                        "Resolução",
                        "Inclui tela do Cliente, ultrawide, aspect ratio e personalizada.",
                        res_label,
                        theme,
                        cx,
                    ))
                    .when(self.settings.client.resolution == "custom", |card| {
                        card.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("custom-w")
                                        .w(px(84.))
                                        .cursor_text()
                                        .rounded_md()
                                        .bg(rgb(theme.soft))
                                        .border_1()
                                        .border_color(rgb(
                                            if self.focus_field == ClientField::CustomWidth {
                                                theme.blue
                                            } else {
                                                theme.line
                                            },
                                        ))
                                        .px_2()
                                        .py_1()
                                        .text_xs()
                                        .child(if self.focus_field == ClientField::CustomWidth {
                                            format!("{}|", self.custom_width_input)
                                        } else {
                                            self.custom_width_input.clone()
                                        })
                                        .on_click(
                                            cx.listener(|s, _, _, cx| s.act("focus-custom-w", cx)),
                                        ),
                                )
                                .child(div().text_xs().text_color(rgb(theme.dim)).child("×"))
                                .child(
                                    div()
                                        .id("custom-h")
                                        .w(px(84.))
                                        .cursor_text()
                                        .rounded_md()
                                        .bg(rgb(theme.soft))
                                        .border_1()
                                        .border_color(rgb(
                                            if self.focus_field == ClientField::CustomHeight {
                                                theme.blue
                                            } else {
                                                theme.line
                                            },
                                        ))
                                        .px_2()
                                        .py_1()
                                        .text_xs()
                                        .child(if self.focus_field == ClientField::CustomHeight {
                                            format!("{}|", self.custom_height_input)
                                        } else {
                                            self.custom_height_input.clone()
                                        })
                                        .on_click(
                                            cx.listener(|s, _, _, cx| s.act("focus-custom-h", cx)),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.ok))
                                        .child(custom_ar),
                                )
                                .child(
                                    div()
                                        .id("commit-custom-res")
                                        .cursor_pointer()
                                        .rounded_md()
                                        .px_2()
                                        .py_1()
                                        .text_xs()
                                        .bg(rgb(theme.accent_soft))
                                        .border_1()
                                        .border_color(rgb(theme.blue))
                                        .text_color(rgb(theme.link))
                                        .child("Aplicar")
                                        .on_click(cx.listener(|s, _, _, cx| {
                                            s.act("commit-custom-res", cx)
                                        })),
                                ),
                        )
                    })
                    .child(Self::render_cycle_row(
                        "client-cycle-scale",
                        "Escala de resolução (Artemis)",
                        "Multiplica a resolução base de 50% a 200%.",
                        scale_label,
                        theme,
                        cx,
                    ))
                    .child(
                        div()
                            .border_t_1()
                            .border_color(rgb(theme.line))
                            .pt_2()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Taxa de quadros (FPS)"),
                                    )
                                    .child(div().text_xs().text_color(rgb(theme.dim)).child(
                                        "Clique para alternar ou digite um valor (10–500 Hz).",
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("client-cycle-fps")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .border_1()
                                            .border_color(rgb(theme.line))
                                            .bg(rgb(theme.soft))
                                            .text_color(rgb(theme.link))
                                            .child(format!("{} fps", self.settings.client.fps))
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                s.act("client-cycle-fps", cx)
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("custom-fps")
                                            .w(px(52.))
                                            .cursor_text()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .bg(rgb(theme.soft))
                                            .border_1()
                                            .border_color(rgb(
                                                if self.focus_field == ClientField::CustomFps {
                                                    theme.blue
                                                } else {
                                                    theme.line
                                                },
                                            ))
                                            .child(if self.focus_field == ClientField::CustomFps {
                                                format!("{}|", self.custom_fps_input)
                                            } else {
                                                self.custom_fps_input.clone()
                                            })
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                s.act("focus-custom-fps", cx)
                                            })),
                                    ),
                            ),
                    )
                    .child(Self::render_setting_row(
                        "client-toggle-fullscreen",
                        "Tela cheia sem bordas",
                        "Abre em tela cheia (atalho durante sessão: Ctrl+Alt+Shift+X).",
                        self.settings.client.fullscreen,
                        theme,
                        cx,
                    )),
            )
            // Card 2: Qualidade, Codec e Fluidez
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_1()
                    .border_color(rgb(theme.line))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Qualidade, Codec e Fluidez"),
                    )
                    .child(Self::render_cycle_row(
                        "client-cycle-bitrate",
                        "Bitrate",
                        "Automático usa a fórmula de área + FPS do Artemis.",
                        bitrate_label,
                        theme,
                        cx,
                    ))
                    .child(Self::render_cycle_row(
                        "client-cycle-codec",
                        "Codec de vídeo",
                        "Automático prioriza HEVC por hardware quando disponível.",
                        codec_label,
                        theme,
                        cx,
                    ))
                    .child(Self::render_setting_row(
                        "client-toggle-yuv444",
                        "Texto nítido (YUV 4:4:4)",
                        "Máxima nitidez em texto na GPU (H.264/HEVC).",
                        self.settings.client.yuv444,
                        theme,
                        cx,
                    ))
                    .child(Self::render_setting_row(
                        "client-toggle-hdr",
                        "HDR / 10 bits",
                        "Usa 10 bits quando cliente e host suportam.",
                        self.settings.client.hdr,
                        theme,
                        cx,
                    ))
                    .child(Self::render_setting_row(
                        "client-toggle-vsync",
                        "V-Sync (evita tearing)",
                        "Sincroniza com o monitor (desligado reduz latência).",
                        self.settings.client.vsync,
                        theme,
                        cx,
                    ))
                    .child(Self::render_setting_row(
                        "client-toggle-frame-pacing",
                        "Suavização de quadros (Frame Pacing)",
                        "Reduz engasgos em conexões com jitter.",
                        self.settings.client.frame_pacing,
                        theme,
                        cx,
                    ))
                    .child(Self::render_setting_row(
                        "client-toggle-overlay",
                        "Overlay de estatísticas",
                        "Mostrar métricas ao vivo (Ctrl+Alt+Shift+O).",
                        self.settings.client.overlay,
                        theme,
                        cx,
                    )),
            )
            // Card 3: Áudio, Mouse e Periféricos
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_1()
                    .border_color(rgb(theme.line))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Áudio, Mouse e Periféricos"),
                    )
                    .child(Self::render_setting_row(
                        "client-toggle-audio",
                        "Ouvir som do computador",
                        "Reproduzir o áudio enviado pelo host.",
                        self.settings.client.audio,
                        theme,
                        cx,
                    ))
                    .child(Self::render_cycle_row(
                        "client-cycle-audio-channels",
                        "Canais de áudio",
                        "Estéreo (2.0) ou Surround 5.1 quando suportado.",
                        if self.settings.client.audio_channels == "5.1" {
                            "5.1 Surround".into()
                        } else {
                            "Estéreo (2.0)".into()
                        },
                        theme,
                        cx,
                    ))
                    .child(Self::render_setting_row(
                        "client-toggle-audio-fec",
                        "Proteção de áudio (Opus FEC)",
                        "Recupera pacotes Opus perdidos automaticamente.",
                        self.settings.client.audio_fec,
                        theme,
                        cx,
                    ))
                    .when(cfg!(windows), |d| {
                        d.child(Self::render_setting_row(
                            "client-toggle-mic",
                            "Enviar microfone",
                            "Compartilhar voz com o host se permitido lá.",
                            self.settings.client.microphone,
                            theme,
                            cx,
                        ))
                    })
                    .child(Self::render_cycle_row(
                        "client-toggle-mouse",
                        "Modo do mouse",
                        "Ctrl+Alt+Shift+Z libera/captura o mouse na janela · Ctrl+Alt+Shift+M alterna relativo/absoluto.",
                        mouse_label,
                        theme,
                        cx,
                    ))
                    .child(
                        div()
                            .border_t_1()
                            .border_color(rgb(theme.line))
                            .pt_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Capturar atalhos do sistema (Artemis)"),
                            )
                            .child(
                                div().flex().gap_1().children(
                                    [
                                        ("client-shortcuts-never", "Nunca", "never"),
                                        ("client-shortcuts-fullscreen", "Tela cheia", "fullscreen"),
                                        ("client-shortcuts-always", "Sempre", "always"),
                                    ]
                                    .into_iter()
                                    .map(|(id, label, key)| {
                                        let active =
                                            self.settings.client.capture_system_shortcuts == key;
                                        div()
                                            .id(id)
                                            .flex_1()
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .flex()
                                            .justify_center()
                                            .border_1()
                                            .border_color(rgb(if active {
                                                theme.blue
                                            } else {
                                                theme.line
                                            }))
                                            .bg(rgb(if active {
                                                theme.accent_soft
                                            } else {
                                                theme.soft
                                            }))
                                            .text_color(rgb(if active {
                                                theme.link
                                            } else {
                                                theme.dim
                                            }))
                                            .child(label)
                                            .on_click(cx.listener(move |s, _, _, cx| s.act(id, cx)))
                                    }),
                                ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme.dim))
                                    .child(shortcuts_hint),
                            ),
                    )
                    .child(Self::render_setting_row(
                        "client-toggle-clip",
                        "Sincronizar clipboard (texto, imagens, arquivos)",
                        "Trocar texto copiado em ambos os sentidos.",
                        self.settings.client.clipboard,
                        theme,
                        cx,
                    ))
                    .child(Self::render_setting_row(
                        "client-toggle-lib",
                        "Biblioteca de aplicativos",
                        "Mostrar apps autorizados pelo host durante a sessão.",
                        self.settings.client.library,
                        theme,
                        cx,
                    ))
                    .child(Self::render_cycle_row(
                        "client-cycle-webcam",
                        "Webcam",
                        "Um único controle: desativada, OBS Virtual Camera ou prévia.",
                        webcam_label,
                        theme,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_diagnostics_settings_card(
        &self,
        is_host: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let open_logs_id = if is_host {
            "open-logs-host"
        } else {
            "open-logs"
        };
        div()
            .bg(rgb(theme.card))
            .border_1()
            .border_color(rgb(theme.line))
            .rounded_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Diagnóstico e Logs de Sessão"),
            )
            .child(Self::render_setting_row(
                "toggle-debug-logs",
                "Modo Debug (logs detalhados de sessão)",
                "Grava eventos detalhados de vídeo, rede e captura (com redação automática de senhas/PINs) nos processos Cliente e Host.",
                self.settings.debug_logs,
                theme,
                cx,
            ))
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(theme.line))
                    .pt_3()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id(open_logs_id)
                            .cursor_pointer()
                            .rounded_md()
                            .px_3()
                            .py_2()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(rgb(theme.accent_soft))
                            .border_1()
                            .border_color(rgb(theme.blue))
                            .text_color(rgb(theme.link))
                            .hover(move |s| s.bg(rgb(theme.hover)))
                            .child("📂 Abrir pasta de logs")
                            .on_click(cx.listener(move |s, _, _, cx| s.act(open_logs_id, cx))),
                    )
                    .child(
                        div()
                            .id("diagnose")
                            .cursor_pointer()
                            .rounded_md()
                            .px_3()
                            .py_2()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(rgb(theme.soft))
                            .border_1()
                            .border_color(rgb(theme.line))
                            .hover(move |s| s.bg(rgb(theme.hover)))
                            .child("Exportar diagnóstico")
                            .on_click(cx.listener(|s, _, _, cx| s.act("diagnose", cx))),
                    )
                    .child(
                        div()
                            .id("open-benchmark")
                            .cursor_pointer()
                            .rounded_md()
                            .px_3()
                            .py_2()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(rgb(theme.soft))
                            .border_1()
                            .border_color(rgb(theme.line))
                            .text_color(rgb(theme.link))
                            .hover(move |s| s.bg(rgb(theme.hover)))
                            .child("Abrir Benchmark visual")
                            .on_click(cx.listener(|s, _, _, cx| s.act("open-benchmark", cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_alert_banner(
        &self,
        alert: &UiAlert,
        is_host: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let (bg, border, fg, icon) = match alert.kind {
            AlertKind::Error => (theme.danger_soft, theme.danger, theme.danger, "⛔"),
            AlertKind::Warning => (theme.warn_soft, theme.warn, theme.warn, "⚠"),
            AlertKind::Info => (theme.accent_soft, theme.blue, theme.link, "ℹ"),
        };
        let dismiss_id = if is_host {
            "dismiss-host-alert"
        } else {
            "dismiss-client-alert"
        };
        let open_logs_id = if is_host {
            "open-logs-host"
        } else {
            "open-logs"
        };
        let detail = alert.detail.clone();
        let actions = alert.actions.clone();
        div()
            .rounded_lg()
            .bg(rgb(bg))
            .border_1()
            .border_color(rgb(border))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(fg))
                            .child(format!("{icon} {}", alert.title)),
                    )
                    .child(
                        div()
                            .id(dismiss_id)
                            .cursor_pointer()
                            .rounded_sm()
                            .px_2()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(fg))
                            .child("×")
                            .on_click(cx.listener(move |s, _, _, cx| s.act(dismiss_id, cx))),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme.text))
                    .child(alert.message.clone()),
            )
            .when_some(detail, |d, det| {
                d.child(
                    div()
                        .rounded_sm()
                        .bg(rgb(theme.card))
                        .border_1()
                        .border_color(rgb(theme.line))
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(rgb(theme.dim))
                        .child(format!("Detalhe: {det}")),
                )
            })
            .when(!actions.is_empty(), |d| {
                d.child(div().flex().flex_wrap().items_center().gap_2().children(
                    actions.into_iter().map(|act| {
                        match act {
                            AlertAction::TryH264 => div()
                                .id("alert-try-h264")
                                .cursor_pointer()
                                .rounded_md()
                                .px_3()
                                .py_1()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .bg(rgb(theme.blue))
                                .text_color(rgb(theme.on_blue))
                                .child("Tentar em H.264 (4:2:0)")
                                .on_click(cx.listener(|s, _, _, cx| s.act("alert-try-h264", cx)))
                                .into_any_element(),
                            AlertAction::Retry => div()
                                .id("alert-retry")
                                .cursor_pointer()
                                .rounded_md()
                                .px_3()
                                .py_1()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .bg(rgb(theme.card))
                                .border_1()
                                .border_color(rgb(border))
                                .text_color(rgb(theme.text))
                                .child("Tentar novamente")
                                .on_click(cx.listener(|s, _, _, cx| s.act("alert-retry", cx)))
                                .into_any_element(),
                            AlertAction::OpenLogs => div()
                                .id(if is_host {
                                    "host-alert-open-logs"
                                } else {
                                    "client-alert-open-logs"
                                })
                                .cursor_pointer()
                                .rounded_md()
                                .px_3()
                                .py_1()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .bg(rgb(theme.card))
                                .border_1()
                                .border_color(rgb(theme.line))
                                .text_color(rgb(theme.link))
                                .child("Abrir logs")
                                .on_click(cx.listener(move |s, _, _, cx| s.act(open_logs_id, cx)))
                                .into_any_element(),
                        }
                    }),
                ))
            })
            .into_any_element()
    }

    fn render_connection_progress_banner(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let step = self.stage_step.clamp(1, 5);
        let ready = self.stage_connected;
        let elapsed = self
            .connecting_started
            .map(|t| t.elapsed().as_secs())
            .unwrap_or(0);
        let target_label = match (self.connecting_name.as_deref(), self.connecting_addr) {
            (Some(name), Some(addr)) if !name.trim().is_empty() => {
                format!("{name} ({})", addr.ip())
            }
            (_, Some(addr)) => addr.ip().to_string(),
            _ => self.client_ip.clone(),
        };
        let headline = if ready {
            format!("● Conectado a {target_label}")
        } else {
            format!("Conectando a {target_label}")
        };
        let stage_text = if ready {
            "Conectado · Ctrl+Alt+Shift+Z libera/captura o mouse · Ctrl+Alt+Shift+Q encerra"
                .to_owned()
        } else {
            let label = if self.stage_label.is_empty() {
                "Preparando conexão…"
            } else {
                self.stage_label.as_str()
            };
            format!("{step}/5 · {label}")
        };
        let accent_bg = if ready {
            theme.ok_soft
        } else {
            theme.accent_soft
        };
        let accent_border = if ready { theme.ok } else { theme.blue };
        let accent_fg = if ready { theme.ok } else { theme.link };

        div()
            .rounded_lg()
            .bg(rgb(accent_bg))
            .border_1()
            .border_color(rgb(accent_border))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(accent_fg))
                                            .child(headline),
                                    )
                                    .when(!ready, |d| {
                                        d.child(
                                            div()
                                                .rounded_sm()
                                                .px_2()
                                                .bg(rgb(theme.card))
                                                .border_1()
                                                .border_color(rgb(theme.line))
                                                .text_xs()
                                                .text_color(rgb(theme.dim))
                                                .child(format!("{elapsed}s")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text))
                                    .child(stage_text),
                            ),
                    )
                    .child(
                        div()
                            .id("progress-cancel-client")
                            .cursor_pointer()
                            .rounded_md()
                            .px_3()
                            .py_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(rgb(theme.danger_soft))
                            .border_1()
                            .border_color(rgb(theme.danger))
                            .text_color(rgb(theme.danger))
                            .child(if ready { "Desconectar" } else { "Cancelar" })
                            .on_click(cx.listener(|s, _, _, cx| s.act("cancel-client", cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children((1u8..=5).map(|idx| {
                        let filled = ready || idx <= step;
                        div().flex_1().h(px(6.)).rounded_sm().bg(rgb(if filled {
                            if ready { theme.ok } else { theme.blue }
                        } else {
                            theme.line
                        }))
                    })),
            )
            .into_any_element()
    }

    fn render_client_tab(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let ip_display = if self.client_ip.is_empty() {
            "Ex.: 192.168.1.50 ou 100.x.y.z".to_owned()
        } else if self.focus_field == ClientField::Ip {
            format!("{}|", self.client_ip)
        } else {
            self.client_ip.clone()
        };
        let pw_display = if self.client_password.is_empty() {
            "Senha permanente do host".to_owned()
        } else {
            let shown = if self.show_client_password {
                self.client_password.clone()
            } else {
                "•".repeat(self.client_password.len())
            };
            if self.focus_field == ClientField::Password {
                format!("{shown}|")
            } else {
                shown
            }
        };
        let unseen_nearby: Vec<&quick::DiscoveredHost> = self
            .discovered
            .iter()
            .filter(|h| !self.saved_devices.contains_address(h.address))
            .collect();
        let active_pin = self.pin_code.clone();
        let busy = self.result.is_some();
        let online_count = self
            .saved_devices
            .devices
            .iter()
            .filter(|d| {
                self.device_statuses
                    .get(&d.address)
                    .is_some_and(|p| p.online)
                    || self.discovered.iter().any(|h| h.address == d.address)
            })
            .count();

        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(busy, |d| {
                d.child(self.render_connection_progress_banner(theme, cx))
            })
            .when_some(self.client_alert.as_ref(), |d, alert| {
                d.child(self.render_alert_banner(alert, false, theme, cx))
            })
            .when_some(self.pin_request.clone(), |d, (ip, name)| {
                d.child(
                    div()
                        .rounded_lg()
                        .bg(rgb(theme.accent_soft))
                        .border_1()
                        .border_color(rgb(theme.blue))
                        .px_4()
                        .py_3()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.link))
                                .child(format!("Pedido recebido de {name} ({ip})")),
                        )
                        .child(
                            div()
                                .id("jump-host-pin")
                                .cursor_pointer()
                                .rounded_md()
                                .px_3()
                                .py_1()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .bg(rgb(theme.blue))
                                .text_color(rgb(theme.on_blue))
                                .child("Digitar PIN →")
                                .on_click(cx.listener(|s, _, _, cx| s.act("tab-host", cx))),
                        ),
                )
            })
            .when_some(active_pin, |d, pin| {
                let target_ip = self
                    .connecting_addr
                    .map(|a| a.ip().to_string())
                    .unwrap_or_else(|| self.client_ip.clone());
                d.child(
                    div()
                        .rounded_lg()
                        .bg(rgb(theme.accent_soft))
                        .border_1()
                        .border_color(rgb(theme.blue))
                        .p_4()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.link))
                                .child(format!("PAREANDO COM {target_ip}")),
                        )
                        .child(
                            div()
                                .text_3xl()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.blue))
                                .child(format_pin(&pin)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme.dim))
                                .child("Digite este PIN no aplicativo do Host para conectar."),
                        )
                        .child(
                            div()
                                .id("cancel-pin")
                                .cursor_pointer()
                                .rounded_md()
                                .px_4()
                                .py_1()
                                .text_xs()
                                .bg(rgb(theme.danger_soft))
                                .text_color(rgb(theme.danger))
                                .child("Cancelar")
                                .on_click(cx.listener(|s, _, _, cx| s.act("cancel-client", cx))),
                        ),
                )
            })
            // Hero Card: Meus Computadores (topo da tela, com estado ao vivo + Conectar em cada card)
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_1()
                    .border_color(rgb(theme.line))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Meus Computadores"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(if online_count > 0 {
                                                theme.ok
                                            } else {
                                                theme.dim
                                            }))
                                            .child(format!(
                                                "{online_count} online · {} salvos",
                                                self.saved_devices.devices.len()
                                            )),
                                    )
                                    .child(
                                        div()
                                            .id("scan-now")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .bg(rgb(theme.soft))
                                            .border_1()
                                            .border_color(rgb(theme.line))
                                            .hover(move |s| s.bg(rgb(theme.hover)))
                                            .child(if self.scanning {
                                                "Verificando…"
                                            } else {
                                                "↻ Atualizar"
                                            })
                                            .on_click(cx.listener(|s, _, _, cx| s.act("scan-now", cx))),
                                    ),
                            ),
                    )
                    .when(self.saved_devices.devices.is_empty(), |card| {
                        card.child(div().text_xs().text_color(rgb(theme.dim)).child(
                            "Nenhum computador salvo ainda. Pareie abaixo ou conecte pelo IP para acompanhar o estado aqui.",
                        ))
                    })
                    .children(self.saved_devices.devices.iter().take(12).enumerate().map(
                        |(i, dev)| {
                            let addr = dev.address;
                            let probe = self.device_statuses.get(&addr);
                            let disc_online = self.discovered.iter().any(|h| h.address == addr);
                            let is_active_here = busy && self.connecting_addr == Some(addr);
                            let (status_label, status_color, bg_color) = if is_active_here {
                                ("● Conectando/Ativo".to_owned(), theme.ok, theme.ok_soft)
                            } else if let Some(p) = probe {
                                if p.online && p.busy {
                                    ("● Em sessão".to_owned(), theme.warn, theme.warn_soft)
                                } else if p.online {
                                    let rtt = p.rtt_ms.map_or_else(String::new, |ms| format!(" · {ms} ms"));
                                    (format!("● Online{rtt}"), theme.ok, theme.ok_soft)
                                } else {
                                    ("● Offline".to_owned(), theme.dim, theme.soft)
                                }
                            } else if disc_online {
                                ("● Online".to_owned(), theme.ok, theme.ok_soft)
                            } else if self.initial_probe_done {
                                ("● Offline".to_owned(), theme.dim, theme.soft)
                            } else {
                                ("○ Verificando…".to_owned(), theme.dim, theme.soft)
                            };
                            let mut meta = vec![addr.ip().to_string()];
                            if let Some(p) = probe {
                                if p.virtual_display {
                                    meta.push("Virtual".into());
                                }
                                if p.has_password {
                                    meta.push("Senha".into());
                                }
                            }
                            let confirming = self.confirm_forget == Some(addr);
                            let renaming = self.rename_addr == Some(addr);
                            let fav = dev.favorite;
                            let current_name = dev.display_name();
                            let missing_perms_note = self
                                .host_missing_permissions
                                .get(&addr)
                                .and_then(|v| format_missing_permissions_summary(v));
                            div()
                                .id(("saved-pc", i))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .rounded_md()
                                .px_3()
                                .py_2()
                                .bg(rgb(bg_color))
                                .border_1()
                                .border_color(rgb(if is_active_here {
                                    theme.blue
                                } else if missing_perms_note.is_some() {
                                    theme.warn
                                } else {
                                    theme.line
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .id(("saved-fav", i))
                                                .cursor_pointer()
                                                .text_sm()
                                                .text_color(rgb(if fav {
                                                    theme.warn
                                                } else {
                                                    theme.dim
                                                }))
                                                .child(if fav { "★" } else { "☆" })
                                                .on_click(cx.listener(move |s, _, _, cx| {
                                                    let _ = s.saved_devices.toggle_favorite(addr);
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .child(
                                                    if renaming {
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap_1()
                                                            .child(
                                                                div()
                                                                    .rounded_sm()
                                                                    .bg(rgb(theme.card))
                                                                    .border_1()
                                                                    .border_color(rgb(theme.blue))
                                                                    .px_2()
                                                                    .py_1()
                                                                    .text_xs()
                                                                    .child(format!("{}|", self.rename_input)),
                                                            )
                                                            .child(
                                                                div()
                                                                    .id(("saved-rename-ok", i))
                                                                    .cursor_pointer()
                                                                    .text_xs()
                                                                    .text_color(rgb(theme.link))
                                                                    .child("Salvar")
                                                                    .on_click(cx.listener(|s, _, _, cx| s.act("commit-rename", cx))),
                                                            )
                                                            .into_any_element()
                                                    } else {
                                                        div()
                                                            .flex()
                                                            .flex_wrap()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .text_sm()
                                                                    .child(current_name.clone()),
                                                            )
                                                            .when(missing_perms_note.is_some(), |r| {
                                                                r.child(
                                                                    div()
                                                                        .rounded_sm()
                                                                        .px_2()
                                                                        .bg(rgb(theme.warn_soft))
                                                                        .border_1()
                                                                        .border_color(rgb(theme.warn))
                                                                        .text_xs()
                                                                        .font_weight(FontWeight::SEMIBOLD)
                                                                        .text_color(rgb(theme.warn))
                                                                        .child("⚠ Permissão pendente"),
                                                                )
                                                            })
                                                            .into_any_element()
                                                    },
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(status_color))
                                                        .child(status_label),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(theme.dim))
                                                        .child(meta.join(" · ")),
                                                )
                                                .when_some(missing_perms_note, |c, note| {
                                                    c.child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(rgb(theme.warn))
                                                            .child(note),
                                                    )
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .id(("saved-rename", i))
                                                .cursor_pointer()
                                                .rounded_md()
                                                .px_2()
                                                .py_1()
                                                .text_xs()
                                                .bg(rgb(theme.card))
                                                .border_1()
                                                .border_color(rgb(theme.line))
                                                .child("✎")
                                                .on_click(cx.listener(move |s, _, _, cx| {
                                                    s.rename_addr = Some(addr);
                                                    s.rename_input = s
                                                        .saved_devices
                                                        .devices
                                                        .iter()
                                                        .find(|d| d.address == addr)
                                                        .map(|d| d.name.clone())
                                                        .unwrap_or_default();
                                                    s.focus_field = ClientField::RenameDevice;
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            div()
                                                .id(("saved-forget", i))
                                                .cursor_pointer()
                                                .rounded_md()
                                                .px_2()
                                                .py_1()
                                                .text_xs()
                                                .bg(rgb(theme.danger_soft))
                                                .text_color(rgb(theme.danger))
                                                .child(if confirming {
                                                    "Confirmar?"
                                                } else {
                                                    "×"
                                                })
                                                .on_click(cx.listener(move |s, _, _, cx| {
                                                    s.forget_saved(addr, cx);
                                                })),
                                        )
                                        .child(
                                            div()
                                                .id(("saved-connect", i))
                                                .cursor_pointer()
                                                .rounded_md()
                                                .px_3()
                                                .py_1()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .bg(rgb(if is_active_here {
                                                    theme.danger_soft
                                                } else {
                                                    theme.blue
                                                }))
                                                .text_color(rgb(if is_active_here {
                                                    theme.danger
                                                } else {
                                                    theme.on_blue
                                                }))
                                                .child(if is_active_here {
                                                    "Desconectar"
                                                } else {
                                                    "Conectar →"
                                                })
                                                .on_click(cx.listener(move |s, _, _, cx| {
                                                    if s.result.is_some()
                                                        && s.connecting_addr == Some(addr)
                                                    {
                                                        s.act("cancel-client", cx);
                                                    } else {
                                                        s.join(addr, cx);
                                                    }
                                                })),
                                        ),
                                )
                        },
                    )),
            )
            // Card 2: Conectar por IP (com botão Conectar inline)
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_1()
                    .border_color(rgb(theme.line))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Conectar por IP"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("ip-input")
                                    .flex_1()
                                    .cursor_text()
                                    .rounded_md()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(if self.focus_field == ClientField::Ip {
                                        theme.blue
                                    } else {
                                        theme.line
                                    }))
                                    .px_3()
                                    .py_2()
                                    .text_sm()
                                    .text_color(rgb(if self.client_ip.is_empty() {
                                        theme.dim
                                    } else {
                                        theme.text
                                    }))
                                    .child(ip_display)
                                    .on_click(cx.listener(|s, _, _, cx| s.act("focus-ip", cx))),
                            )
                            .child(
                                div()
                                    .id("paste-ip")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_2()
                                    .py_2()
                                    .text_xs()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(theme.line))
                                    .hover(move |s| s.bg(rgb(theme.hover)))
                                    .child("Colar")
                                    .on_click(cx.listener(|s, _, _, cx| s.act("paste-ip", cx))),
                            )
                            .child(
                                div()
                                    .id("connect-primary")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_4()
                                    .py_2()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .bg(rgb(if busy { theme.danger_soft } else { theme.blue }))
                                    .text_color(rgb(if busy {
                                        theme.danger
                                    } else {
                                        theme.on_blue
                                    }))
                                    .child(if busy { "Desconectar" } else { "Conectar" })
                                    .on_click(
                                        cx.listener(|s, _, _, cx| s.act("connect-primary", cx)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("toggle-use-password")
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(rgb(theme.dim))
                            .child(
                                div()
                                    .w(px(14.))
                                    .h(px(14.))
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(if self.use_password {
                                        theme.blue
                                    } else {
                                        theme.line
                                    }))
                                    .bg(rgb(if self.use_password {
                                        theme.blue
                                    } else {
                                        theme.soft
                                    }))
                                    .text_xs()
                                    .text_color(rgb(theme.on_blue))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(if self.use_password { "✓" } else { "" }),
                            )
                            .child("Usar senha permanente do host")
                            .on_click(cx.listener(|s, _, _, cx| s.act("toggle-use-password", cx))),
                    )
                    .when(self.use_password, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("client-pw-input")
                                        .flex_1()
                                        .cursor_text()
                                        .rounded_md()
                                        .bg(rgb(theme.soft))
                                        .border_1()
                                        .border_color(rgb(
                                            if self.focus_field == ClientField::Password {
                                                theme.blue
                                            } else {
                                                theme.line
                                            },
                                        ))
                                        .px_3()
                                        .py_2()
                                        .text_sm()
                                        .text_color(rgb(if self.client_password.is_empty() {
                                            theme.dim
                                        } else {
                                            theme.text
                                        }))
                                        .child(pw_display)
                                        .on_click(
                                            cx.listener(|s, _, _, cx| s.act("focus-client-pw", cx)),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("paste-client-pw")
                                        .cursor_pointer()
                                        .rounded_md()
                                        .px_2()
                                        .py_2()
                                        .text_xs()
                                        .bg(rgb(theme.soft))
                                        .border_1()
                                        .border_color(rgb(theme.line))
                                        .child("Colar")
                                        .on_click(
                                            cx.listener(|s, _, _, cx| s.act("paste-client-pw", cx)),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("toggle-show-client-pw")
                                        .cursor_pointer()
                                        .rounded_md()
                                        .px_2()
                                        .py_2()
                                        .text_xs()
                                        .bg(rgb(theme.soft))
                                        .border_1()
                                        .border_color(rgb(theme.line))
                                        .child(if self.show_client_password {
                                            "Ocultar"
                                        } else {
                                            "Mostrar"
                                        })
                                        .on_click(cx.listener(|s, _, _, cx| {
                                            s.act("toggle-show-client-pw", cx)
                                        })),
                                ),
                        )
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme.dim))
                            .child(self.status.clone()),
                    ),
            )
            // Card 3: Faixa rápida de perfil (sem fullscreen duplicado)
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_1()
                    .border_color(rgb(theme.line))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("client-mode-desktop")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .border_1()
                                            .border_color(rgb(
                                                if self.settings.client.session_mode != "game" {
                                                    theme.blue
                                                } else {
                                                    theme.line
                                                },
                                            ))
                                            .bg(rgb(
                                                if self.settings.client.session_mode != "game" {
                                                    theme.accent_soft
                                                } else {
                                                    theme.soft
                                                },
                                            ))
                                            .text_color(rgb(
                                                if self.settings.client.session_mode != "game" {
                                                    theme.link
                                                } else {
                                                    theme.dim
                                                },
                                            ))
                                            .child("🖥 Trabalho / Desktop")
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                s.act("client-mode-desktop", cx)
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("client-mode-game")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .border_1()
                                            .border_color(rgb(
                                                if self.settings.client.session_mode == "game" {
                                                    theme.blue
                                                } else {
                                                    theme.line
                                                },
                                            ))
                                            .bg(rgb(
                                                if self.settings.client.session_mode == "game" {
                                                    theme.accent_soft
                                                } else {
                                                    theme.soft
                                                },
                                            ))
                                            .text_color(rgb(
                                                if self.settings.client.session_mode == "game" {
                                                    theme.link
                                                } else {
                                                    theme.dim
                                                },
                                            ))
                                            .child("🎮 Jogos")
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                s.act("client-mode-game", cx)
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .id("open-client-settings")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_3()
                                    .py_1()
                                    .text_xs()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(theme.line))
                                    .text_color(rgb(theme.link))
                                    .child("Ajustar ⚙")
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.act("open-client-settings", cx)
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme.dim))
                            .child(self.client_profile_summary()),
                    ),
            )
            .when(!unseen_nearby.is_empty(), |root| {
                root.child(
                    div()
                        .bg(rgb(theme.card))
                        .border_1()
                        .border_color(rgb(theme.line))
                        .rounded_lg()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Encontrados na rede"),
                        )
                        .children(unseen_nearby.into_iter().take(6).enumerate().map(
                            |(i, host)| {
                                let addr = host.address;
                                let mut meta = vec![addr.ip().to_string()];
                                if host.via_tailscale {
                                    meta.push("Tailscale".into());
                                }
                                if host.has_password {
                                    meta.push("senha disponível".into());
                                }
                                let subtitle = meta.join(" · ");
                                let prompt_open =
                                    self.lan_pw_addr == Some(addr) && host.has_password;
                                let lan_pw_display = if prompt_open {
                                    if self.lan_pw_input.is_empty() {
                                        "Senha permanente do host".to_owned()
                                    } else {
                                        let shown = if self.show_lan_pw {
                                            self.lan_pw_input.clone()
                                        } else {
                                            "•".repeat(self.lan_pw_input.chars().count())
                                        };
                                        if self.focus_field == ClientField::DiscoveredPassword {
                                            format!("{shown}|")
                                        } else {
                                            shown
                                        }
                                    }
                                } else {
                                    String::new()
                                };
                                let lan_pw_error = if prompt_open {
                                    self.lan_pw_error.clone()
                                } else {
                                    None
                                };
                                let missing_perms_note = self
                                    .host_missing_permissions
                                    .get(&addr)
                                    .and_then(|v| format_missing_permissions_summary(v));
                                div()
                                    .id(("lan-host", i))
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .rounded_md()
                                    .px_3()
                                    .py_2()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(if prompt_open {
                                        theme.blue
                                    } else if missing_perms_note.is_some() {
                                        theme.warn
                                    } else {
                                        theme.line
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .flex_wrap()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .child(host.name.clone()),
                                                            )
                                                            .when(
                                                                missing_perms_note.is_some(),
                                                                |r| {
                                                                    r.child(
                                                                        div()
                                                                            .rounded_sm()
                                                                            .px_2()
                                                                            .bg(rgb(theme.warn_soft))
                                                                            .border_1()
                                                                            .border_color(rgb(
                                                                                theme.warn,
                                                                            ))
                                                                            .text_xs()
                                                                            .font_weight(
                                                                                FontWeight::SEMIBOLD,
                                                                            )
                                                                            .text_color(rgb(
                                                                                theme.warn,
                                                                            ))
                                                                            .child(
                                                                                "⚠ Permissão pendente",
                                                                            ),
                                                                    )
                                                                },
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(rgb(theme.dim))
                                                            .child(subtitle),
                                                    )
                                                    .when_some(missing_perms_note, |c, note| {
                                                        c.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(rgb(theme.warn))
                                                                .child(note),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .when(host.has_password, |d| {
                                                        d.child(
                                                            div()
                                                                .id(("lan-pw", i))
                                                                .cursor_pointer()
                                                                .rounded_md()
                                                                .px_3()
                                                                .py_1()
                                                                .text_xs()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .bg(rgb(theme.accent_soft))
                                                                .border_1()
                                                                .border_color(rgb(theme.blue))
                                                                .text_color(rgb(theme.link))
                                                                .child("Entrar com senha")
                                                                .on_click(cx.listener(
                                                                    move |s, _, _, cx| {
                                                                        s.open_lan_password_prompt(
                                                                            addr, cx,
                                                                        );
                                                                    },
                                                                )),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .id(("lan-pair", i))
                                                            .cursor_pointer()
                                                            .rounded_md()
                                                            .px_3()
                                                            .py_1()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .bg(rgb(theme.blue))
                                                            .text_color(rgb(theme.on_blue))
                                                            .child("Parear →")
                                                            .on_click(cx.listener(
                                                                move |s, _, _, cx| {
                                                                    s.join(addr, cx);
                                                                },
                                                            )),
                                                    ),
                                            ),
                                    )
                                    .when(prompt_open && !busy, |card| {
                                        card.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .id(("lan-pw-input", i))
                                                        .flex_1()
                                                        .cursor_text()
                                                        .rounded_md()
                                                        .bg(rgb(theme.card))
                                                        .border_1()
                                                        .border_color(rgb(
                                                            if self.focus_field
                                                                == ClientField::DiscoveredPassword
                                                            {
                                                                theme.blue
                                                            } else {
                                                                theme.line
                                                            },
                                                        ))
                                                        .px_3()
                                                        .py_1()
                                                        .text_xs()
                                                        .text_color(rgb(
                                                            if self.lan_pw_input.is_empty() {
                                                                theme.dim
                                                            } else {
                                                                theme.text
                                                            },
                                                        ))
                                                        .child(lan_pw_display)
                                                        .on_click(cx.listener(|s, _, _, cx| {
                                                            s.act("focus-lan-pw", cx)
                                                        })),
                                                )
                                                .child(
                                                    div()
                                                        .id(("lan-pw-paste", i))
                                                        .cursor_pointer()
                                                        .rounded_md()
                                                        .px_2()
                                                        .py_1()
                                                        .text_xs()
                                                        .bg(rgb(theme.card))
                                                        .border_1()
                                                        .border_color(rgb(theme.line))
                                                        .child("Colar")
                                                        .on_click(cx.listener(|s, _, _, cx| {
                                                            s.act("paste-lan-pw", cx)
                                                        })),
                                                )
                                                .child(
                                                    div()
                                                        .id(("lan-pw-show", i))
                                                        .cursor_pointer()
                                                        .rounded_md()
                                                        .px_2()
                                                        .py_1()
                                                        .text_xs()
                                                        .bg(rgb(theme.card))
                                                        .border_1()
                                                        .border_color(rgb(theme.line))
                                                        .child(if self.show_lan_pw {
                                                            "Ocultar"
                                                        } else {
                                                            "Mostrar"
                                                        })
                                                        .on_click(cx.listener(|s, _, _, cx| {
                                                            s.act("toggle-show-lan-pw", cx)
                                                        })),
                                                )
                                                .child(
                                                    div()
                                                        .id(("lan-pw-submit", i))
                                                        .cursor_pointer()
                                                        .rounded_md()
                                                        .px_3()
                                                        .py_1()
                                                        .text_xs()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .bg(rgb(theme.blue))
                                                        .text_color(rgb(theme.on_blue))
                                                        .child("Conectar")
                                                        .on_click(cx.listener(|s, _, _, cx| {
                                                            s.act("submit-lan-pw", cx)
                                                        })),
                                                )
                                                .child(
                                                    div()
                                                        .id(("lan-pw-cancel", i))
                                                        .cursor_pointer()
                                                        .rounded_md()
                                                        .px_2()
                                                        .py_1()
                                                        .text_xs()
                                                        .bg(rgb(theme.card))
                                                        .border_1()
                                                        .border_color(rgb(theme.line))
                                                        .child("×")
                                                        .on_click(cx.listener(|s, _, _, cx| {
                                                            s.act("cancel-lan-pw", cx)
                                                        })),
                                                ),
                                        )
                                        .when_some(lan_pw_error, |d, err| {
                                            d.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme.danger))
                                                    .child(err),
                                            )
                                        })
                                    })
                            },
                        )),
                )
            })
            .when(
                self.result.is_some() && !self.client_catalog.names.is_empty(),
                |d| {
                    d.child(
                        div()
                            .bg(rgb(theme.card))
                            .border_1()
                            .border_color(rgb(theme.line))
                            .rounded_lg()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Biblioteca do host"),
                            )
                            .child(
                                div().flex().flex_wrap().gap_2().children(
                                    self.client_catalog.names.iter().enumerate().map(
                                        |(idx, name)| {
                                            let running =
                                                self.client_catalog.running.contains(&idx);
                                            let owned = self.client_catalog.owned.contains(&idx);
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .rounded_md()
                                                .bg(rgb(theme.soft))
                                                .border_1()
                                                .border_color(rgb(theme.line))
                                                .px_2()
                                                .py_1()
                                                .text_xs()
                                                .child(name.clone())
                                                .child(
                                                    div()
                                                        .id(("cat-open", idx))
                                                        .cursor_pointer()
                                                        .rounded_md()
                                                        .px_2()
                                                        .py_1()
                                                        .bg(rgb(theme.blue))
                                                        .text_color(rgb(theme.on_blue))
                                                        .child(if running {
                                                            "Retomar"
                                                        } else {
                                                            "Abrir"
                                                        })
                                                        .on_click(cx.listener(
                                                            move |s, _, _, cx| {
                                                                s.send_catalog_cmd(idx as u8);
                                                                cx.notify();
                                                            },
                                                        )),
                                                )
                                                .when(owned, |item| {
                                                    item.child(
                                                        div()
                                                            .id(("cat-stop", idx))
                                                            .cursor_pointer()
                                                            .rounded_md()
                                                            .px_2()
                                                            .py_1()
                                                            .bg(rgb(theme.danger_soft))
                                                            .text_color(rgb(theme.danger))
                                                            .child("Encerrar")
                                                            .on_click(cx.listener(
                                                                move |s, _, _, cx| {
                                                                    s.send_catalog_cmd(
                                                                        32 + idx as u8,
                                                                    );
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    )
                                                })
                                        },
                                    ),
                                ),
                            ),
                    )
                },
            )
            .into_any_element()
    }

    fn render_host_tab(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let listening = self.listener.is_some();
        let display_routes: Vec<SocketAddr> = {
            let non_loopback: Vec<SocketAddr> = self
                .routes
                .iter()
                .copied()
                .filter(|addr| !addr.ip().is_loopback())
                .collect();
            if non_loopback.is_empty() {
                self.routes.clone()
            } else {
                non_loopback
            }
        };
        let badge = if self.pin_request.is_some() || self.request.is_some() {
            ("● PIN pendente", theme.blue, theme.accent_soft)
        } else if self.host_active_session {
            ("● Em sessão", theme.ok, theme.ok_soft)
        } else if listening {
            ("● Recebendo conexões", theme.ok, theme.ok_soft)
        } else {
            ("● Pausado", theme.dim, theme.soft)
        };
        let pin_display = if self.host_pin_input.is_empty() {
            "4 dígitos".to_owned()
        } else if self.host_focus == HostField::Pin {
            format!("{}|", self.host_pin_input)
        } else {
            self.host_pin_input.clone()
        };
        let host_pw_display = if self.host_pw_input.is_empty() {
            if self.host_pw_configured {
                "Digite para alterar a senha…".to_owned()
            } else {
                "Defina uma senha permanente (4–128 chars)".to_owned()
            }
        } else {
            let shown = if self.show_host_pw {
                self.host_pw_input.clone()
            } else {
                "•".repeat(self.host_pw_input.len())
            };
            if self.host_focus == HostField::PermanentPassword {
                format!("{shown}|")
            } else {
                shown
            }
        };

        div()
            .flex()
            .flex_col()
            .gap_3()
            .when_some(self.host_alert.as_ref(), |d, alert| {
                d.child(self.render_alert_banner(alert, true, theme, cx))
            })
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_1()
                    .border_color(rgb(theme.line))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Este computador"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme.dim))
                                            .child("Endereços disponíveis para conexão · Porta UDP 4343"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .bg(rgb(badge.2))
                                            .text_color(rgb(badge.1))
                                            .child(badge.0),
                                    )
                                    .child(
                                        div()
                                            .id(if listening { "disable" } else { "enable" })
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .bg(rgb(if listening {
                                                theme.soft
                                            } else {
                                                theme.blue
                                            }))
                                            .text_color(rgb(if listening {
                                                theme.dim
                                            } else {
                                                theme.on_blue
                                            }))
                                            .border_1()
                                            .border_color(rgb(if listening {
                                                theme.line
                                            } else {
                                                theme.blue
                                            }))
                                            .child(if listening { "Pausar" } else { "Retomar" })
                                            .on_click(cx.listener(move |s, _, _, cx| {
                                                s.act(if listening { "disable" } else { "enable" }, cx)
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div().flex().flex_wrap().gap_2().children(
                            display_routes.into_iter().enumerate().map(|(i, route_addr)| {
                                let ip_str = route_addr.ip().to_string();
                                let kind = classify_route_ip(route_addr.ip());
                                let (tag_bg, tag_fg) = match kind {
                                    "Tailscale" => (theme.ok_soft, theme.ok),
                                    "LAN" => (theme.accent_soft, theme.link),
                                    _ => (theme.card, theme.dim),
                                };
                                let copied = self
                                    .copied_ip
                                    .as_ref()
                                    .is_some_and(|(last, _)| last == &ip_str);
                                let ip_for_click = ip_str.clone();
                                div()
                                    .id(("host-ip-chip", i))
                                    .cursor_pointer()
                                    .rounded_md()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(if copied {
                                        theme.ok
                                    } else {
                                        theme.line
                                    }))
                                    .px_2()
                                    .py_1()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .hover(move |s| s.bg(rgb(theme.hover)))
                                    .child(
                                        div()
                                            .rounded_sm()
                                            .px_2()
                                            .bg(rgb(tag_bg))
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(tag_fg))
                                            .child(kind),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme.text))
                                            .child(ip_str),
                                    )
                                    .child(
                                        div()
                                            .rounded_sm()
                                            .px_2()
                                            .bg(rgb(if copied {
                                                theme.ok_soft
                                            } else {
                                                theme.card
                                            }))
                                            .border_1()
                                            .border_color(rgb(if copied {
                                                theme.ok
                                            } else {
                                                theme.line
                                            }))
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(if copied {
                                                theme.ok
                                            } else {
                                                theme.link
                                            }))
                                            .child(if copied { "✓ Copiado!" } else { "Copiar" }),
                                    )
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.copy_host_ip(ip_for_click.clone(), cx);
                                    }))
                            }),
                        ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme.dim))
                            .child(self.availability.clone()),
                    ),
            )
            .when_some(self.pin_request.clone(), |d, (req_ip, req_name)| {
                d.child(
                    div()
                        .rounded_lg()
                        .bg(rgb(theme.accent_soft))
                        .border_1()
                        .border_color(rgb(theme.blue))
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.link))
                                        .child(format!("Parear com {req_name} ({req_ip})")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(theme.dim))
                                        .child("Digite o PIN de 4 dígitos exibido na tela do cliente."),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("host-pin-input")
                                        .w(px(140.))
                                        .cursor_text()
                                        .rounded_md()
                                        .bg(rgb(theme.card))
                                        .border_1()
                                        .border_color(rgb(
                                            if self.host_focus == HostField::Pin {
                                                theme.blue
                                            } else {
                                                theme.line
                                            },
                                        ))
                                        .px_3()
                                        .py_2()
                                        .text_base()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(if self.host_pin_input.is_empty() {
                                            theme.dim
                                        } else {
                                            theme.text
                                        }))
                                        .child(pin_display)
                                        .on_click(cx.listener(|s, _, _, cx| {
                                            s.act("focus-host-pin", cx)
                                        })),
                                )
                                .child(
                                    div()
                                        .id("pin-confirm")
                                        .cursor_pointer()
                                        .rounded_md()
                                        .px_4()
                                        .py_2()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .bg(rgb(theme.blue))
                                        .text_color(rgb(theme.on_blue))
                                        .child("Conectar")
                                        .on_click(
                                            cx.listener(|s, _, _, cx| s.act("pin-confirm", cx)),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("pin-deny")
                                        .cursor_pointer()
                                        .rounded_md()
                                        .px_3()
                                        .py_2()
                                        .text_sm()
                                        .bg(rgb(theme.danger_soft))
                                        .text_color(rgb(theme.danger))
                                        .child("Recusar")
                                        .on_click(
                                            cx.listener(|s, _, _, cx| s.act("pin-deny", cx)),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                .children(
                                    [
                                        ("Controle", quick::PERM_CONTROL),
                                        ("Mic", quick::PERM_MICROPHONE),
                                        ("Webcam", quick::PERM_WEBCAM),
                                        ("Clipboard", quick::PERM_CLIPBOARD),
                                        ("Monitor Virtual", quick::PERM_DISPLAY),
                                        ("Apps", quick::PERM_APPS),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(pi, (plabel, bit))| {
                                        let on = self.host_pin_perms & bit != 0;
                                        div()
                                            .id(("pin-perm", pi))
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .border_1()
                                            .border_color(rgb(if on {
                                                theme.blue
                                            } else {
                                                theme.line
                                            }))
                                            .bg(rgb(if on {
                                                theme.blue
                                            } else {
                                                theme.card
                                            }))
                                            .text_color(rgb(if on {
                                                theme.on_blue
                                            } else {
                                                theme.dim
                                            }))
                                            .child(format!("{} {plabel}", if on { "✓" } else { "○" }))
                                            .on_click(cx.listener(move |s, _, _, cx| {
                                                s.host_pin_perms ^= bit;
                                                cx.notify();
                                            }))
                                    }),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_1()
                    .border_color(rgb(theme.line))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Senha permanente do host"),
                            )
                            .child(
                                div()
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .bg(rgb(if self.host_pw_configured {
                                        theme.ok_soft
                                    } else {
                                        theme.soft
                                    }))
                                    .text_color(rgb(if self.host_pw_configured {
                                        theme.ok
                                    } else {
                                        theme.dim
                                    }))
                                    .child(if self.host_pw_configured {
                                        "● Ativa"
                                    } else {
                                        "Desativada"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme.dim))
                            .child("Permite que novos clientes pareiem sozinhos na primeira conexão, sem digitar PIN."),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("host-pw-input")
                                    .flex_1()
                                    .cursor_text()
                                    .rounded_md()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(
                                        if self.host_focus == HostField::PermanentPassword {
                                            theme.blue
                                        } else {
                                            theme.line
                                        },
                                    ))
                                    .px_3()
                                    .py_2()
                                    .text_xs()
                                    .text_color(rgb(if self.host_pw_input.is_empty() {
                                        theme.dim
                                    } else {
                                        theme.text
                                    }))
                                    .child(host_pw_display)
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.act("focus-host-pw", cx)
                                    })),
                            )
                            .child(
                                div()
                                    .id("toggle-show-host-pw")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_2()
                                    .py_2()
                                    .text_xs()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(theme.line))
                                    .child(if self.show_host_pw {
                                        "Ocultar"
                                    } else {
                                        "Mostrar"
                                    })
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.act("toggle-show-host-pw", cx)
                                    })),
                            )
                            .child(
                                div()
                                    .id("host-pw-save")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_3()
                                    .py_2()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .bg(rgb(theme.blue))
                                    .text_color(rgb(theme.on_blue))
                                    .child("Salvar")
                                    .on_click(
                                        cx.listener(|s, _, _, cx| s.act("host-pw-save", cx)),
                                    ),
                            )
                            .when(self.host_pw_configured, |r| {
                                r.child(
                                    div()
                                        .id("host-pw-remove")
                                        .cursor_pointer()
                                        .rounded_md()
                                        .px_2()
                                        .py_2()
                                        .text_xs()
                                        .bg(rgb(theme.danger_soft))
                                        .text_color(rgb(theme.danger))
                                        .child("Remover")
                                        .on_click(cx.listener(|s, _, _, cx| {
                                            s.act("host-pw-remove", cx)
                                        })),
                                )
                            }),
                    )
                    .when(!self.host_pw_msg.is_empty(), |r| {
                        r.child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme.dim))
                                .child(self.host_pw_msg.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_1()
                    .border_color(rgb(theme.line))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Dispositivos pareados"),
                            )
                            .child(
                                div()
                                    .id("host-refresh-peers")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(theme.line))
                                    .child("Atualizar")
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.act("host-refresh-peers", cx)
                                    })),
                            ),
                    )
                    .when(self.host_peers.is_empty(), |c| {
                        c.child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme.dim))
                                .child("Nenhum dispositivo pareado ainda."),
                        )
                    })
                    .children(self.host_peers.iter().enumerate().map(|(i, peer)| {
                        let p_clone = peer.clone();
                        let mask = peer.perms_mask();
                        let confirming = self.confirm_revoke_id.as_deref() == Some(peer.id.as_str());
                        let label = if peer.name.is_empty() {
                            peer.id.clone()
                        } else {
                            peer.name.clone()
                        };
                        let role = if mask & quick::PERM_CONTROL != 0 {
                            "Permissões personalizadas".to_owned()
                        } else if mask == 0 {
                            "Só visualizar".to_owned()
                        } else {
                            "Sem controle (extras ativos)".to_owned()
                        };
                        div()
                            .id(("peer-row", i))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .rounded_md()
                            .px_3()
                            .py_2()
                            .bg(rgb(theme.soft))
                            .border_1()
                            .border_color(rgb(theme.line))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(label),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme.dim))
                                                    .child(role),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(("peer-revoke", i))
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .bg(rgb(theme.danger_soft))
                                            .text_color(rgb(theme.danger))
                                            .child(if confirming { "Confirmar?" } else { "Revogar" })
                                            .on_click(cx.listener(move |s, _, _, cx| {
                                                s.revoke_host_peer(p_clone.clone(), cx);
                                            })),
                                    ),
                            )
                            .child(
                                div().flex().flex_wrap().gap_1().children(
                                    [
                                        ("Controle", quick::PERM_CONTROL),
                                        ("Mic", quick::PERM_MICROPHONE),
                                        ("Webcam", quick::PERM_WEBCAM),
                                        ("Clipboard", quick::PERM_CLIPBOARD),
                                        ("Monitor Virtual", quick::PERM_DISPLAY),
                                        ("Apps", quick::PERM_APPS),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(bi, (blabel, bit))| {
                                        let on = mask & bit != 0;
                                        let peer_btn = peer.clone();
                                        div()
                                            .id(("peer-perm", i * 16 + bi))
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .border_1()
                                            .border_color(rgb(if on {
                                                theme.blue
                                            } else {
                                                theme.line
                                            }))
                                            .bg(rgb(if on {
                                                theme.accent_soft
                                            } else {
                                                theme.card
                                            }))
                                            .text_color(rgb(if on {
                                                theme.link
                                            } else {
                                                theme.dim
                                            }))
                                            .child(format!("{} {blabel}", if on { "✓" } else { "○" }))
                                            .on_click(cx.listener(move |s, _, _, cx| {
                                                s.toggle_host_peer_perm(
                                                    peer_btn.clone(),
                                                    bit,
                                                    cx,
                                                );
                                            }))
                                    }),
                                ),
                            )
                    })),
            )
            .when_some(self.devices.preview.clone(), |d, img| {
                d.child(gpui::img(img).w(px(160.)).h(px(90.)))
            })
            .into_any_element()
    }
}

impl Render for Lobby {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::from_window(window);
        self.devices.release(window);
        if let Some(panel) = &self.panel {
            return panel.render(self, theme, cx);
        }
        let simple = std::env::args_os().len() == 1;
        let host_label = if self.pin_request.is_some() || self.request.is_some() {
            "● PIN"
        } else if self.listener.is_some() || self.sharing.is_some() {
            "● Host"
        } else {
            "Host"
        };

        let body = if simple {
            if self.settings_open {
                let inner = if self.settings_tab == ViewTab::Host {
                    self.devices.render_settings(&self.settings.host, theme, cx)
                } else {
                    self.render_client_settings(theme, cx)
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .bg(rgb(theme.card))
                            .border_1()
                            .border_color(rgb(theme.line))
                            .rounded_lg()
                            .p_2()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .pl_2()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Configurações"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_1()
                                    .p_1()
                                    .rounded_md()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(theme.line))
                                    .children(
                                        [
                                            ("settings-tab-client", "🖥 Cliente", ViewTab::Client),
                                            ("settings-tab-host", "📡 Host", ViewTab::Host),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(id, label, kind)| {
                                                let active = self.settings_tab == kind;
                                                div()
                                                    .id(id)
                                                    .cursor_pointer()
                                                    .rounded_md()
                                                    .px_3()
                                                    .py_1()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .bg(rgb(if active {
                                                        theme.tab_active
                                                    } else {
                                                        theme.soft
                                                    }))
                                                    .text_color(rgb(if active {
                                                        theme.tab_text
                                                    } else {
                                                        theme.dim
                                                    }))
                                                    .child(label)
                                                    .on_click(
                                                        cx.listener(move |s, _, _, cx| {
                                                            s.act(id, cx)
                                                        }),
                                                    )
                                            },
                                        ),
                                    ),
                            ),
                    )
                    .child(inner)
                    .child(self.render_diagnostics_settings_card(
                        self.settings_tab == ViewTab::Host,
                        theme,
                        cx,
                    ))
                    .into_any_element()
            } else {
                match self.tab {
                    ViewTab::Client => self.render_client_tab(theme, cx),
                    ViewTab::Host => self.render_host_tab(theme, cx),
                }
            }
        } else {
            let picked = &self.library.hosts[self.selected];
            div()
                .bg(rgb(theme.card))
                .border_1()
                .border_color(rgb(theme.line))
                .rounded_lg()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Computadores"),
                )
                .children(self.library.hosts.iter().enumerate().map(|(i, host)| {
                    let addr = host.address;
                    let selected = self.selected == i;
                    div()
                        .id(i)
                        .cursor_pointer()
                        .flex()
                        .justify_between()
                        .items_center()
                        .px_3()
                        .py_3()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if selected { theme.blue } else { theme.line }))
                        .bg(rgb(if selected {
                            theme.accent_soft
                        } else {
                            theme.soft
                        }))
                        .hover(move |s| s.bg(rgb(theme.hover)))
                        .child(format!(
                            "{}{}",
                            if host.favorite { "★  " } else { "" },
                            if host.name.is_empty() {
                                addr.to_string()
                            } else {
                                host.name.clone()
                            }
                        ))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(if self.active.contains(&addr) {
                                    theme.ok
                                } else {
                                    theme.link
                                }))
                                .child(if self.active.contains(&addr) {
                                    "● Em reprodução"
                                } else {
                                    "Conectar →"
                                }),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected = i;
                            this.act("enter", cx)
                        }))
                }))
                .child(
                    div().flex().flex_wrap().gap_2().children(
                        [
                            ("f", "Favorito", picked.favorite),
                            ("o", "Overlay", picked.overlay),
                            ("a", "Áudio", picked.listen),
                            ("m", "Microfone", self.settings.client.microphone),
                            ("w", "Acordar", false),
                            ("p", "Acessos", false),
                        ]
                        .into_iter()
                        .map(|(key, label, on)| {
                            div()
                                .id(key)
                                .cursor_pointer()
                                .border_1()
                                .border_color(rgb(if on { theme.blue } else { theme.line }))
                                .bg(rgb(if on { theme.blue } else { theme.soft }))
                                .text_color(rgb(if on { theme.on_blue } else { theme.text }))
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .text_sm()
                                .child(label)
                                .on_click(cx.listener(move |s, _, _, cx| s.act(key, cx)))
                        }),
                    ),
                )
                .child(
                    div()
                        .rounded_md()
                        .bg(rgb(theme.soft))
                        .border_1()
                        .border_color(rgb(theme.line))
                        .px_3()
                        .py_2()
                        .text_xs()
                        .text_color(rgb(theme.dim))
                        .child(self.status.clone()),
                )
                .into_any_element()
        };

        div()
            .track_focus(&self.focus)
            .on_key_down(
                cx.listener(|s, event: &gpui::KeyDownEvent, _, cx| s.handle_key(event, cx)),
            )
            .size_full()
            .bg(rgb(theme.canvas))
            .text_color(rgb(theme.text))
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(54.))
                    .bg(rgb(theme.card))
                    .border_b_1()
                    .border_color(rgb(theme.line))
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div().flex().items_center().gap_2().child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Stream"),
                        ),
                    )
                    .when(simple, |h| {
                        h.child(
                            div()
                                .flex()
                                .gap_1()
                                .p_1()
                                .rounded_md()
                                .bg(rgb(theme.soft))
                                .border_1()
                                .border_color(rgb(theme.line))
                                .children(
                                    [
                                        ("tab-client", "Cliente", ViewTab::Client),
                                        ("tab-host", host_label, ViewTab::Host),
                                    ]
                                    .into_iter()
                                    .map(
                                        |(id, label, tab_kind)| {
                                            let active =
                                                !self.settings_open && self.tab == tab_kind;
                                            div()
                                                .id(id)
                                                .cursor_pointer()
                                                .rounded_md()
                                                .px_4()
                                                .py_1()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .bg(rgb(if active {
                                                    theme.tab_active
                                                } else {
                                                    theme.soft
                                                }))
                                                .text_color(rgb(if active {
                                                    theme.tab_text
                                                } else {
                                                    theme.dim
                                                }))
                                                .child(label)
                                                .on_click(
                                                    cx.listener(move |s, _, _, cx| s.act(id, cx)),
                                                )
                                        },
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .id("toggle-settings")
                                .cursor_pointer()
                                .rounded_md()
                                .px_3()
                                .py_1()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .border_1()
                                .border_color(rgb(if self.settings_open {
                                    theme.blue
                                } else {
                                    theme.line
                                }))
                                .bg(rgb(if self.settings_open {
                                    theme.accent_soft
                                } else {
                                    theme.soft
                                }))
                                .text_color(rgb(if self.settings_open {
                                    theme.link
                                } else {
                                    theme.text
                                }))
                                .child(if self.settings_open {
                                    "← Voltar"
                                } else {
                                    "⚙ Config."
                                })
                                .on_click(cx.listener(|s, _, _, cx| s.act("toggle-settings", cx))),
                        )
                    }),
            )
            .child(
                div()
                    .id("body-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .child(body),
            )
            .into_any_element()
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
    cmd.env(
        "STREAM_MOUSE",
        if prefs.mouse_mode == "relative" {
            "relative"
        } else {
            "absolute"
        },
    )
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
                "STREAM_CLIENT_AUDIO_FEC",
                if prefs.audio_fec { "1" } else { "0" },
            )
            .env(
                "STREAM_CLIENT_ADAPT",
                if prefs.bitrate_kbps == 0 { "1" } else { "0" },
            )
            .env(
                "STREAM_CLIENT_MATCH_DISPLAY",
                if match_display { "1" } else { "0" },
            )
            .env(
                "STREAM_CLIENT_VIRTUAL_DISPLAY",
                if virtual_display { "1" } else { "0" },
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
    let mut initial_stdin = None;
    match mode {
        LaunchMode::Artemis { client_name } => {
            cmd.arg("connect-artemis")
                .arg(host.address.to_string())
                .arg(client_name)
                .env("STREAM_NATIVE", "1")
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
                .env("STREAM_NATIVE", "1")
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

fn main() -> anyhow::Result<()> {
    let startup_settings = AppSettings::load_default();
    crate::session_log::init("launcher", startup_settings.debug_logs);
    crate::session_log::info("launcher", "launcher started");
    let library = Library::load(&std::env::args().skip(1).collect::<Vec<_>>())?;
    let hosts = library.hosts.iter().map(|h| h.address).collect::<Vec<_>>();
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let simple_win = std::env::args_os().len() == 1;
        let bounds = Bounds::centered(
            None,
            if simple_win {
                size(px(600.), px(680.))
            } else {
                size(px(640.), px(520. + hosts.len() as f32 * 56.))
            },
            cx,
        );
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                cx.new(|cx: &mut Context<Lobby>| {
                    let active = playing(&hosts);
                    cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(50))
                                .await;
                            if this
                                .update(cx, |s, cx| {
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
                    #[cfg(windows)]
                    cx.spawn(async move |this, cx| {
                        let mut previous = 0;
                        loop {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(80))
                                .await;
                            let state = lobby_profiles::gamepad();
                            let press = state & !previous;
                            previous = state;
                            if this
                                .update(cx, |s, cx| {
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
                    let simple = std::env::args_os().len() == 1;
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
                        cx.spawn(async move |this, cx| {
                            loop {
                                let saved_addrs = this
                                    .update(cx, |s, _| {
                                        s.saved_devices
                                            .devices
                                            .iter()
                                            .map(|d| d.address)
                                            .collect::<Vec<_>>()
                                    })
                                    .unwrap_or_default();
                                let (list, probes, missing_perms) = cx
                                    .background_executor()
                                    .spawn(async move {
                                        let list = quick::scan_info();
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
                                cx.background_executor()
                                    .timer(std::time::Duration::from_secs(4))
                                    .await;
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
                    let custom_width_input = app_settings.client.custom_width.to_string();
                    let custom_height_input = app_settings.client.custom_height.to_string();
                    let custom_fps_input = app_settings.client.fps.to_string();
                    let host_pin_perms = if app_settings.host.default_grant_is_desktop() {
                        quick::PERM_ALL
                    } else {
                        0
                    };
                    let mut lobby = Lobby {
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
                        connecting_cert: None,
                        connecting_name: None,
                        confirm_forget: None,
                        focus,
                        tab: ViewTab::Client,
                        settings_open: false,
                        settings_tab: ViewTab::Client,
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
                        custom_width_input,
                        custom_height_input,
                        custom_fps_input,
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
                    if simple {
                        if cfg!(any(windows, target_os = "macos"))
                            && lobby.settings.host.auto_listen
                        {
                            lobby.available();
                        }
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
    fn pin_formatting_and_filtering() {
        assert_eq!(filter_pin_chars("4a8-2 99"), "4829");
        assert_eq!(format_pin("4829"), "4 8 2 9");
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
    fn ip_filter_and_destination_accept_lan_tailscale_and_ula() {
        assert_eq!(filter_ip_chars(" 100.64.10.2!x "), "100.64.10.2");
        assert!(stream_access::lan::destination("192.168.1.50").is_some());
        assert!(stream_access::lan::destination("100.64.10.2").is_some());
        assert!(stream_access::lan::destination("fd7a:115c:a1e0::1").is_some());
        assert!(stream_access::lan::destination("8.8.8.8").is_none());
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
            codec: "hevc".into(),
            display_target: "virtual".into(),
            window_mode: "fullscreen".into(),
            hdr: true,
            yuv444: false,
            vsync: true,
            frame_pacing: true,
            fullscreen: true,
            audio_fec: true,
            audio_channels: "5.1".into(),
            webcam_mode: "obs".into(),
            match_host_display: false,
            mouse_mode: "relative".into(),
            capture_system_shortcuts: "always".into(),
            audio: true,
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
            envs.get("STREAM_CLIENT_AUDIO_FEC").map(String::as_str),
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
        assert_eq!(
            envs.get("STREAM_CLIENT_VIRTUAL_DISPLAY")
                .map(String::as_str),
            Some("1")
        );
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
        ] {
            let alert = parse_client_stdout_alert(legacy)
                .unwrap_or_else(|| panic!("expected alert for legacy token {legacy}"));
            assert_eq!(alert.code, legacy);
        }
        assert!(parse_client_stdout_alert("connected").is_none());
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
