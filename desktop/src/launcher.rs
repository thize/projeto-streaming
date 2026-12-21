#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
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
        vars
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
        self.client_catalog.clear();
        let (tx, rx) = std::sync::mpsc::channel();
        match launch(
            &target,
            &self.settings.client,
            self.client_native_size,
            mode,
            Some(tx),
        ) {
            Ok((result, cmd_tx, cancel_tx)) => {
                self.connecting_addr = Some(addr);
                self.connecting_cert = None;
                self.connecting_name = known_name;
                self.status = format!("Conectando a {}…", addr.ip());
                self.progress = Some(rx);
                self.result = Some(result);
                self.client_cmd = cmd_tx;
                self.cancel_client = Some(cancel_tx);
            }
            Err(_) => self.status = "Não foi possível iniciar o cliente.".into(),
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
            let (list, probes) = cx
                .background_executor()
                .spawn(async move { (quick::scan_info(), quick::probe_hosts(&saved_addrs)) })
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
        self.devices.clear();
        self.listener = None;
        let bind_addr = self.host_bind_addr();
        self.listener = quick::Share::configured(bind_addr, "available", &self.host_options()).ok();
        self.availability = if self.listener.is_some() {
            "Recebendo conexões".into()
        } else {
            "Não foi possível iniciar o servidor (porta 4343/4344)".into()
        };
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
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(address.ip().to_string()));
                self.availability = format!("IP {} copiado.", address.ip());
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

    fn poll(&mut self, cx: &mut Context<Self>) {
        let mut crashed = false;
        let mut refresh_peers = false;
        if let Some(host) = &mut self.listener {
            loop {
                match host.lines.try_recv() {
                    Ok(line) => {
                        if self.devices.event(&line, cx) {
                            continue;
                        }
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        match parts.as_slice() {
                            ["audio-unavailable"] => {
                                self.availability =
                                    "Áudio indisponível. Confira a saída de voz e o som do PC."
                                        .into();
                                cx.notify();
                                continue;
                            }
                            ["screen-unavailable"] => {
                                self.availability =
                                    "Tela escolhida indisponível. Revise em Configurações do Host."
                                        .into();
                                cx.notify();
                                continue;
                            }
                            ["display-unavailable"] => {
                                self.availability =
                                    "Modo de tela ou cortina indisponível. Revise em Configurações do Host."
                                        .into();
                                cx.notify();
                                continue;
                            }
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
            cx.notify();
        }
        if let Some(host) = &mut self.listener {
            self.devices.poll(host, cx);
        }
        if let Some(rx) = &self.progress {
            for line in rx.try_iter() {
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
                        self.status = "Digite este PIN no Host para conectar.".into();
                        cx.notify();
                        continue;
                    }
                    ["compare", code] => {
                        self.pin_code = Some((*code).to_owned());
                        self.last_stage = "compare".into();
                        self.status = "Confirme este código no Host.".into();
                        cx.notify();
                        continue;
                    }
                    ["paired"] => {
                        self.pin_code = None;
                        self.use_password = false;
                        self.last_stage = "paired".into();
                        self.status = "Pareado! Abrindo sessão…".into();
                        cx.notify();
                        continue;
                    }
                    ["revoked"] => {
                        self.last_stage = "revoked".into();
                        self.status = "Acesso revogado no host. Iniciando novo pareamento…".into();
                        cx.notify();
                        continue;
                    }
                    ["pin-wrong"] => {
                        self.pin_code = None;
                        self.last_stage = "pin-wrong".into();
                        self.status =
                            "PIN incorreto. Clique em Conectar para tentar novamente.".into();
                        cx.notify();
                        continue;
                    }
                    ["pin-denied"] => {
                        self.pin_code = None;
                        self.last_stage = "pin-denied".into();
                        self.status = "Pedido recusado no Host.".into();
                        cx.notify();
                        continue;
                    }
                    ["password-wrong"] => {
                        self.last_stage = "password-wrong".into();
                        self.status = "Senha permanente incorreta.".into();
                        cx.notify();
                        continue;
                    }
                    ["password-disabled"] => {
                        self.last_stage = "password-disabled".into();
                        self.status =
                            "O host não tem senha permanente cadastrada. Conecte usando PIN."
                                .into();
                        cx.notify();
                        continue;
                    }
                    ["host-display-unavailable"] => {
                        self.last_stage = "host-display-unavailable".into();
                        self.status =
                            "O Host não encontrou um monitor ativo para transmitir.".into();
                        cx.notify();
                        continue;
                    }
                    ["trusted"] => {
                        self.last_stage = "trusted".into();
                        self.status = "Dispositivo já pareado. Conectando…".into();
                        cx.notify();
                        continue;
                    }
                    ["mic-on"] => {
                        self.status = "Microfone autorizado.".into();
                        cx.notify();
                        continue;
                    }
                    ["mic-denied"] => {
                        self.status = "Microfone recusado pelo host.".into();
                        cx.notify();
                        continue;
                    }
                    ["connected"] => {
                        self.pin_code = None;
                        self.last_stage = "connected".into();
                        if let Some(addr) = self.connecting_addr {
                            let _ = self.saved_devices.remember_named(
                                addr,
                                self.connecting_cert.clone(),
                                self.connecting_name.as_deref(),
                                unix_now(),
                            );
                        }
                        self.status = "Conectado • Ctrl+Alt+Shift+Q encerra o player.".into();
                        cx.notify();
                        continue;
                    }
                    _ => {}
                }
            }
        }
        if let Some(share) = &mut self.sharing {
            let mut end = false;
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
            if self.last_stage != "cancelled" {
                self.status = match self.last_stage.as_str() {
                    "pin-wrong" => "PIN incorreto. Tente novamente.".into(),
                    "pin-denied" => "Pedido recusado no Host.".into(),
                    "password-wrong" => "Senha permanente incorreta.".into(),
                    "password-disabled" => {
                        "O host não tem senha permanente configurada. Conecte usando PIN.".into()
                    }
                    "host-display-unavailable" => {
                        "O Host não encontrou um monitor ativo para transmitir.".into()
                    }
                    _ if ok => "Sessão encerrada.".into(),
                    _ => "Não foi possível conectar. Verifique se o aplicativo do host está aberto e o IP está correto.".into(),
                };
            }
            self.progress = None;
            self.result = None;
            self.client_cmd = None;
            self.cancel_client = None;
            self.pin_code = None;
            self.connecting_addr = None;
            self.connecting_cert = None;
            self.connecting_name = None;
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
                "Alt+Tab, Win e atalhos do sistema permanecem no cliente. Alterne na sessão com Ctrl+Alt+Shift+K."
            }
            "always" => {
                "Passa Alt+Tab, Win, Cmd+Tab, Ctrl+Shift+Esc e PrintScreen ao host em janela e tela cheia (Ctrl+Alt+Shift+K alterna; Ctrl+Alt+Shift+Z pausa)."
            }
            _ => {
                "Passa atalhos do sistema ao host automaticamente em tela cheia (Ctrl+Alt+Shift+K alterna na sessão)."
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
                        "Alterne durante a sessão com Ctrl+Alt+Shift+M.",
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
            // Card 4: Ferramentas (sem "Avançado (legado)")
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_1()
                    .border_color(rgb(theme.line))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .items_center()
                    .gap_2()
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
                            .bg(rgb(theme.accent_soft))
                            .border_1()
                            .border_color(rgb(theme.blue))
                            .text_color(rgb(theme.link))
                            .child("Abrir Benchmark visual")
                            .on_click(cx.listener(|s, _, _, cx| s.act("open-benchmark", cx))),
                    ),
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
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_sm()
                                                            .child(current_name.clone())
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
                                                ),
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
                                                            .text_sm()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(host.name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(rgb(theme.dim))
                                                            .child(subtitle),
                                                    ),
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
        let non_loopback: Vec<String> = self
            .routes
            .iter()
            .filter(|addr| !addr.ip().is_loopback())
            .map(|addr| addr.ip().to_string())
            .collect();
        let all_ips = if non_loopback.is_empty() {
            self.routes
                .iter()
                .map(|addr| addr.ip().to_string())
                .collect::<Vec<_>>()
                .join("  ·  ")
        } else {
            non_loopback.join("  ·  ")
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
                                            .child(format!("Qualquer IP deste PC: {all_ips}  ·  UDP 4343")),
                                    ),
                            )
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
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("address")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_xs()
                                            .bg(rgb(theme.soft))
                                            .border_1()
                                            .border_color(rgb(theme.line))
                                            .child("Copiar IP")
                                            .on_click(
                                                cx.listener(|s, _, _, cx| s.act("address", cx)),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id(if listening { "disable" } else { "enable" })
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_3()
                                    .py_1()
                                    .text_xs()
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
        let _ = tx.send(ok);
    });
    Ok((rx, cmd_tx, cancel_tx))
}

fn main() -> anyhow::Result<()> {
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
                                let (list, probes) = cx
                                    .background_executor()
                                    .spawn(async move {
                                        (quick::scan_info(), quick::probe_hosts(&saved_addrs))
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
}
