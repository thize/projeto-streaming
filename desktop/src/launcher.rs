#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use gpui::{
    App, Bounds, Context, FontWeight, Window, WindowAppearance, WindowBounds, WindowOptions, div,
    prelude::*, px, rgb, size,
};
use std::{net::SocketAddr, process::Command};
mod access_panel;
mod devices;
mod lobby_profiles;
mod quick;
mod session_state;
mod virtual_camera;
use lobby_profiles::{Host, Library, SavedDevices};

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GuestMode {
    Temporary,
    Fixed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewTab {
    Client,
    Host,
    Preferences,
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

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ClientMode {
    #[default]
    Direct,
    ManualInvite,
    GuestPassword,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ClientField {
    #[default]
    None,
    Ip,
    Secret,
}

fn filter_ip_chars(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_hexdigit() || matches!(c, '.' | ':' | '[' | ']'))
        .take(64)
        .collect()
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

fn generate_guest_password() -> Option<String> {
    use ring::rand::{SecureRandom, SystemRandom};
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let rng = SystemRandom::new();
    let mut bytes = [0u8; 12];
    rng.fill(&mut bytes).ok()?;
    let pass: String = bytes
        .into_iter()
        .map(|b| ALPHABET[(b as usize) & 31] as char)
        .collect();
    stream_access::valid(&pass).then_some(pass)
}

fn playing(hosts: &[SocketAddr]) -> Vec<SocketAddr> {
    hosts
        .iter()
        .copied()
        .filter(|a| session_state::active(*a))
        .collect()
}
struct Lobby {
    devices: devices::Devices,
    active: Vec<SocketAddr>,
    library: Library,
    saved_devices: SavedDevices,
    connecting_addr: Option<SocketAddr>,
    connecting_cert: Option<String>,
    confirm_forget: Option<SocketAddr>,
    focus: gpui::FocusHandle,
    tab: ViewTab,
    selected: usize,
    mic: bool,
    client_clip: bool,
    client_library: bool,
    client_catalog: ClientCatalog,
    client_cmd: Option<std::sync::mpsc::SyncSender<String>>,
    guest_mode: Option<GuestMode>,
    guest_password: Option<String>,
    client_ip: String,
    client_mode: ClientMode,
    client_secret: String,
    show_secret: bool,
    focus_field: ClientField,
    compare_code: Option<String>,
    scanning: bool,
    panel: Option<access_panel::Panel>,
    status: String,
    routes: Vec<SocketAddr>,
    route: usize,
    confirm: bool,
    nearby: Vec<SocketAddr>,
    listener: Option<quick::Share>,
    request: Option<String>,
    availability: String,
    progress: Option<std::sync::mpsc::Receiver<String>>,
    sharing: Option<quick::Share>,
    result: Option<std::sync::mpsc::Receiver<bool>>,
}
impl Lobby {
    fn clear_grants_fields(
        mic: &mut bool,
        client_clip: &mut bool,
        client_library: &mut bool,
        client_catalog: &mut ClientCatalog,
        client_secret: &mut String,
        show_secret: &mut bool,
        compare_code: &mut Option<String>,
    ) {
        *mic = false;
        *client_clip = false;
        *client_library = false;
        client_catalog.clear();
        client_secret.clear();
        *show_secret = false;
        *compare_code = None;
    }
    fn clear_grants(&mut self) {
        Self::clear_grants_fields(
            &mut self.mic,
            &mut self.client_clip,
            &mut self.client_library,
            &mut self.client_catalog,
            &mut self.client_secret,
            &mut self.show_secret,
            &mut self.compare_code,
        );
    }
    fn clear_guest_host(&mut self) {
        if let Some(pw) = self.guest_password.as_mut() {
            pw.clear();
        }
        self.guest_password = None;
        self.guest_mode = None;
    }
    fn set_client_mode(&mut self, next: ClientMode) {
        let target = if self.client_mode == next {
            ClientMode::Direct
        } else {
            next
        };
        self.clear_grants();
        self.focus_field = ClientField::None;
        self.client_mode = target;
        self.status = match target {
            ClientMode::Direct => {
                "Ative o compartilhamento no computador. Na primeira vez, autorize no host."
            }
            ClientMode::ManualInvite => {
                "Cole o convite stream:// gerado pelo host e clique em Conectar."
            }
            ClientMode::GuestPassword => {
                "Informe o IP e a senha de visualização (12–128 ASCII sem espaços)."
            }
        }
        .into();
    }
    fn resolve_client_addr(&self) -> Option<SocketAddr> {
        let raw = self.client_ip.trim();
        if raw.is_empty() {
            self.saved_devices
                .devices
                .iter()
                .find(|d| self.nearby.contains(&d.address))
                .map(|d| d.address)
                .or_else(|| self.nearby.first().copied())
                .or_else(|| self.saved_devices.devices.first().map(|d| d.address))
        } else {
            stream_access::lan::destination(raw)
        }
    }
    fn connect_client(&mut self, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        self.focus_field = ClientField::None;
        match self.client_mode {
            ClientMode::Direct => {
                let Some(addr) = self.resolve_client_addr() else {
                    self.clear_grants();
                    self.status = "Digite ou escolha um IP local/Tailscale válido (ex.: 192.168.1.50 ou 100.x.y.z).".into();
                    cx.notify();
                    return;
                };
                if self.client_ip.trim().is_empty() {
                    self.client_ip = addr.ip().to_string();
                }
                self.join(addr, cx);
            }
            ClientMode::ManualInvite => {
                let raw = if self.client_secret.trim().is_empty() {
                    cx.read_from_clipboard()
                        .and_then(|i| i.text())
                        .unwrap_or_default()
                } else {
                    self.client_secret.clone()
                };
                let Some((addr, code)) = quick::split(&raw) else {
                    self.clear_grants();
                    self.status = "Cole um convite completo (stream://…) para conectar.".into();
                    cx.notify();
                    return;
                };
                let code = code.to_owned();
                self.connecting_addr = None;
                self.connecting_cert = None;
                self.confirm_forget = None;
                self.clear_grants();
                let mut target = self.library.hosts[0].clone();
                target.address = addr;
                target.paired = None;
                target.listen = self.library.hosts[0].listen;
                let mic = false;
                let clip = false;
                let lib = false;
                if session_state::active(target.address) {
                    self.status = "Sessão já aberta.".into();
                } else {
                    match launch(&target, mic, clip, lib, LaunchMode::Invite(code), None) {
                        Ok((result, _)) => {
                            self.result = Some(result);
                            self.client_cmd = None;
                            self.status = format!("Abrindo sessão em {}…", target.address);
                        }
                        Err(_) => self.status = "Não foi possível abrir o player.".into(),
                    }
                }
                cx.notify();
            }
            ClientMode::GuestPassword => {
                let Some(addr) = self.resolve_client_addr() else {
                    self.status = "Digite ou escolha um IP local/Tailscale válido (ex.: 192.168.1.50 ou 100.x.y.z).".into();
                    cx.notify();
                    return;
                };
                if !stream_access::valid(&self.client_secret) {
                    self.status = "Use de 12 a 128 caracteres ASCII sem espaços.".into();
                    cx.notify();
                    return;
                }
                let mut password = std::mem::take(&mut self.client_secret);
                self.connecting_addr = None;
                self.connecting_cert = None;
                self.confirm_forget = None;
                self.clear_grants();
                let mut target = self.library.hosts[0].clone();
                target.address = addr;
                target.paired = None;
                target.listen = self.library.hosts[0].listen;
                let (tx, rx) = std::sync::mpsc::channel();
                let launched = launch(
                    &target,
                    false,
                    false,
                    false,
                    LaunchMode::Guest(password.clone()),
                    Some(tx),
                );
                password.clear();
                match launched {
                    Ok((result, _)) => {
                        self.status = format!("Conectando como convidado a {}…", addr.ip());
                        self.progress = Some(rx);
                        self.result = Some(result);
                        self.client_cmd = None;
                    }
                    Err(_) => self.status = "Falha ao iniciar o cliente convidado.".into(),
                }
                cx.notify();
            }
        }
    }
    fn run_scan_now(&mut self, cx: &mut Context<Self>) {
        if self.scanning || self.result.is_some() {
            return;
        }
        self.scanning = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async { quick::scan() })
                .await;
            let _ = this.update(cx, move |s, cx| {
                s.scanning = false;
                if s.client_ip.trim().is_empty() && list.len() == 1 {
                    s.client_ip = list[0].ip().to_string();
                }
                if s.nearby != list {
                    if s.result.is_none()
                        && !s.nearby.is_empty()
                        && s.nearby.first() != list.first()
                    {
                        s.clear_grants();
                    }
                    s.nearby = list;
                }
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
            self.status = "Não foi possível localizar stream.exe.".into();
            cx.notify();
            return;
        };
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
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
                    format!("Diagnóstico salvo na pasta temporária: {filename}")
                } else {
                    "Falha ao gerar diagnóstico.".into()
                };
                cx.notify();
            });
        })
        .detach();
    }
    fn handle_key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) {
        if self.devices.editing {
            return;
        }
        let key = event.keystroke.key.as_str();
        let simple = std::env::args_os().len() == 1;
        if self.panel.is_some() || !simple || self.tab != ViewTab::Client {
            self.act(key, cx);
            return;
        }
        let cmd_mod = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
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
                        if self.client_ip.pop().is_some() {
                            self.clear_grants();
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
                            self.clear_grants();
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
                let text = event
                    .keystroke
                    .key_char
                    .as_deref()
                    .or((key.len() == 1).then_some(key));
                if let Some(raw) = text {
                    let clean = filter_ip_chars(raw);
                    if !clean.is_empty() && self.client_ip.len() < 64 {
                        let avail = 64 - self.client_ip.len();
                        let add: String = clean.chars().take(avail).collect();
                        if !add.is_empty() {
                            self.clear_grants();
                            self.client_ip.push_str(&add);
                            cx.notify();
                        }
                    }
                }
            }
            ClientField::Secret => {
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
                        if self.client_secret.pop().is_some() {
                            cx.notify();
                        }
                        return;
                    }
                    "v" if cmd_mod => {
                        let pasted = cx
                            .read_from_clipboard()
                            .and_then(|i| i.text())
                            .unwrap_or_default();
                        let trimmed = pasted.trim();
                        let limit = if self.client_mode == ClientMode::GuestPassword {
                            128
                        } else {
                            4096
                        };
                        self.client_secret.clear();
                        for b in trimmed.bytes() {
                            let ok = if self.client_mode == ClientMode::GuestPassword {
                                b.is_ascii_graphic()
                            } else {
                                b >= 0x20 && b != 0x7f
                            };
                            if ok && self.client_secret.len() < limit {
                                self.client_secret.push(b as char);
                            }
                        }
                        cx.notify();
                        return;
                    }
                    _ => {}
                }
                if cmd_mod || event.keystroke.modifiers.alt {
                    return;
                }
                let text = event
                    .keystroke
                    .key_char
                    .as_deref()
                    .or((key.len() == 1).then_some(key));
                if let Some(raw) = text {
                    let limit = if self.client_mode == ClientMode::GuestPassword {
                        128
                    } else {
                        4096
                    };
                    let mut changed = false;
                    for b in raw.bytes() {
                        let ok = if self.client_mode == ClientMode::GuestPassword {
                            b.is_ascii_graphic()
                        } else {
                            b >= 0x20 && b != 0x7f
                        };
                        if ok && self.client_secret.len() < limit {
                            self.client_secret.push(b as char);
                            changed = true;
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                }
            }
            ClientField::None => {
                if !cmd_mod
                    && !event.keystroke.modifiers.alt
                    && key.len() == 1
                    && key.as_bytes()[0].is_ascii_digit()
                {
                    self.clear_grants();
                    self.focus_field = ClientField::Ip;
                    if self.client_ip.len() < 64 {
                        self.client_ip.push_str(key);
                    }
                    cx.notify();
                    return;
                }
                self.act(key, cx);
            }
        }
    }
    fn start_guest(&mut self, mode: GuestMode, password: String) {
        if !stream_access::valid(&password) {
            self.status = "Use de 12 a 128 caracteres ASCII sem espaços.".into();
            return;
        }
        self.clear_grants();
        self.clear_guest_host();
        self.request = None;
        self.devices.clear();
        self.listener = None;
        let addr = self.routes[self.route];
        let flag = match mode {
            GuestMode::Temporary => "temporary",
            GuestMode::Fixed => "fixed",
        };
        match quick::Share::configured(addr, "available", &[("STREAM_GUEST", flag.to_owned())]) {
            Ok(mut host) => {
                if host.reply(&password).is_ok() {
                    self.guest_mode = Some(mode);
                    self.guest_password = Some(password);
                    self.listener = Some(host);
                    self.availability = match mode {
                        GuestMode::Temporary => "Convidado (senha temporária) • só visualizar",
                        GuestMode::Fixed => "Convidado (senha fixa) • só visualizar",
                    }
                    .into();
                    self.status = "Modo convidado ativo (somente visualização, sem cofre).".into();
                } else {
                    self.availability = "Falha ao enviar senha de convidado".into();
                }
            }
            Err(_) => {
                self.availability = "Não foi possível abrir stream.exe".into();
            }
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
    fn available(&mut self) {
        self.clear_grants();
        self.clear_guest_host();
        self.request = None;
        self.devices.clear();
        self.listener = None;
        let addr = self.routes[self.route];
        self.listener = quick::Share::configured(addr, "available", &self.devices.options()).ok();
        self.availability = if self.listener.is_some() {
            "Iniciando…"
        } else {
            "Não foi possível abrir stream.exe"
        }
        .into();
    }
    fn join(&mut self, addr: SocketAddr, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        let mut target = self.library.hosts[0].clone();
        target.address = addr;
        target.paired = None;
        if let Some(saved) = self.saved_devices.find(addr) {
            target.overlay = saved.overlay;
            target.listen = saved.listen;
        } else {
            target.listen = true;
            target.overlay = self.library.hosts[0].overlay;
        }
        let mic = self.mic;
        let clip = self.client_clip;
        let library = self.client_library;
        self.confirm_forget = None;
        self.client_ip = addr.ip().to_string();
        self.clear_grants();
        let (tx, rx) = std::sync::mpsc::channel();
        match launch(&target, mic, clip, library, LaunchMode::Connect, Some(tx)) {
            Ok((result, cmd_tx)) => {
                self.connecting_addr = Some(addr);
                self.connecting_cert = None;
                self.status = format!("Conectando a {}…", addr.ip());
                self.progress = Some(rx);
                self.result = Some(result);
                self.client_cmd = cmd_tx;
            }
            Err(_) => self.status = "Falha ao iniciar o cliente.".into(),
        }
        cx.notify();
    }
    fn forget_saved(&mut self, addr: SocketAddr, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        if self.confirm_forget != Some(addr) {
            self.confirm_forget = Some(addr);
            self.status = format!("Clique novamente em Confirmar para esquecer {}.", addr.ip());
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
    fn act(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.devices.editing {
            return;
        }
        if key != "screen" {
            self.confirm = false;
        }
        let address = self.routes[self.route];
        match key {
            "tab-client" => {
                self.focus_field = ClientField::None;
                self.tab = ViewTab::Client;
            }
            "tab-host" => {
                self.focus_field = ClientField::None;
                self.tab = ViewTab::Host;
            }
            "tab-prefs" => {
                self.focus_field = ClientField::None;
                self.tab = ViewTab::Preferences;
            }
            "focus-ip" => self.focus_field = ClientField::Ip,
            "focus-secret" => self.focus_field = ClientField::Secret,
            "mode-manual" if self.result.is_none() => {
                self.set_client_mode(ClientMode::ManualInvite);
            }
            "mode-guest" if self.result.is_none() => {
                self.set_client_mode(ClientMode::GuestPassword);
            }
            "scan-now" => return self.run_scan_now(cx),
            "diagnose" => return self.run_diagnose(cx),
            "clear-grants" if self.result.is_none() => {
                self.clear_grants();
                self.status = "Recursos temporários desativados.".into();
            }
            "connect-primary" => return self.connect_client(cx),
            "paste-ip" if self.result.is_none() => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .unwrap_or_default();
                let clean = filter_ip_chars(text.trim());
                if !clean.is_empty() {
                    self.clear_grants();
                    self.client_ip = clean;
                    self.focus_field = ClientField::None;
                }
            }
            "secret-paste" if self.result.is_none() => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .unwrap_or_default();
                let trimmed = text.trim();
                if self.client_mode == ClientMode::GuestPassword {
                    if stream_access::valid(trimmed) {
                        self.client_secret.clear();
                        self.client_secret.push_str(trimmed);
                    } else {
                        self.status = "Senha inválida (12 a 128 ASCII sem espaços).".into();
                    }
                } else if trimmed.len() <= 4096 {
                    self.client_secret = trimmed.to_owned();
                }
            }
            "secret-toggle" => self.show_secret = !self.show_secret,
            "secret-clear" => self.client_secret.clear(),
            "allow" | "desktop" | "deny" => {
                if let Some(code) = self.request.take()
                    && let Some(host) = self.listener.as_mut()
                {
                    let _ = host.reply(&format!("{key} {code}"));
                    self.availability = if key != "deny" {
                        "Salvando acesso…"
                    } else {
                        "Acesso recusado"
                    }
                    .into();
                }
            }
            "enable" if self.sharing.is_none() => self.available(),
            "disable" => {
                self.clear_grants();
                self.clear_guest_host();
                self.devices.clear();
                self.listener = None;
                self.request = None;
                self.availability = "Acesso pausado".into();
            }
            "guest-temp"
                if std::env::args_os().len() == 1
                    && cfg!(windows)
                    && self.request.is_none()
                    && self.sharing.is_none() =>
            {
                if let Some(pass) = generate_guest_password() {
                    self.start_guest(GuestMode::Temporary, pass);
                } else {
                    self.status = "Falha ao gerar senha de convidado.".into();
                }
            }
            "guest-fixed"
                if std::env::args_os().len() == 1
                    && cfg!(windows)
                    && self.request.is_none()
                    && self.sharing.is_none() =>
            {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .unwrap_or_default();
                let pass = text.trim();
                if stream_access::valid(pass) {
                    self.start_guest(GuestMode::Fixed, pass.to_owned());
                } else {
                    self.status =
                        "Copie uma senha fixa válida (12 a 128 ASCII sem espaços).".into();
                }
            }
            "guest-copy" => {
                if let Some(pass) = self.guest_password.clone() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(pass));
                    self.status = "Senha de convidado copiada.".into();
                }
            }
            "guest-rotate" => {
                if self.guest_mode == Some(GuestMode::Temporary)
                    && let Some(host) = self.listener.as_mut()
                    && let Some(next) = generate_guest_password()
                    && host.reply(&next).is_ok()
                {
                    if let Some(old) = self.guest_password.as_mut() {
                        old.clear();
                    }
                    self.guest_password = Some(next);
                    self.availability = "Convidado • nova senha pronta".into();
                }
            }
            "enter"
                if std::env::args_os().len() == 1
                    && self.panel.is_none()
                    && self.request.is_none()
                    && self.tab == ViewTab::Client =>
            {
                return self.connect_client(cx);
            }
            "enter" if self.request.is_some() && self.panel.is_none() => return,
            "clip" if self.result.is_none() && std::env::args_os().len() == 1 => {
                self.client_clip = !self.client_clip;
            }
            "library" if self.result.is_none() && std::env::args_os().len() == 1 => {
                self.client_library = !self.client_library;
            }
            "ip" if std::env::args_os().len() == 1
                && self.request.is_none()
                && self.sharing.is_none() =>
            {
                if self.result.is_some() {
                    return;
                }
                let text = cx
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .unwrap_or_default();
                if let Some(addr) = quick::parse_lan_ip(text.trim()) {
                    return self.join(addr, cx);
                }
                self.clear_grants();
                self.status =
                    "Copie um IPv4 privado válido (ex.: 192.168.1.50) e tente novamente.".into();
            }
            "network" if self.sharing.is_none() => {
                self.clear_grants();
                self.clear_guest_host();
                self.route = (self.route + 1) % self.routes.len();
                if self.listener.is_some() {
                    self.available()
                }
                self.status = "Endereço alterado.".into();
            }
            "demo" | "screen" if self.sharing.is_none() => {
                self.clear_grants();
                if key == "screen" && !self.confirm {
                    self.confirm = true;
                    self.status =
                        "A tela inteira ficará visível. Clique novamente para confirmar.".into();
                } else {
                    self.confirm = false;
                    self.clear_guest_host();
                    self.devices.clear();
                    self.listener = None;
                    self.request = None;
                    self.availability = "Acesso pausado".into();
                    match quick::Share::start(address, key == "screen") {
                        Ok(share) => {
                            self.sharing = Some(share);
                            self.status = "Preparando transmissão…".into();
                        }
                        Err(_) => self.status = "Não foi possível iniciar o host.".into(),
                    }
                }
            }
            "stop" => {
                self.sharing = None;
                self.status = "Transmissão encerrada.".into();
            }
            "copy" | "address" => {
                let item = if key == "address" {
                    Some(address.to_string())
                } else {
                    self.sharing.as_ref().and_then(|s| s.link.clone())
                };
                if let Some(text) = item {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    self.status = if key == "address" {
                        "ID copiado."
                    } else {
                        "Convite copiado. Envie em privado ao outro dispositivo."
                    }
                    .into();
                } else {
                    self.status = "Não há convite disponível.".into();
                }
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
        if let Some(host) = &mut self.listener {
            loop {
                match host.lines.try_recv() {
                    Ok(line) => {
                        if self.devices.event(&line, cx) {
                            continue;
                        }
                        self.request = None;
                        self.availability =
                            match line.split_whitespace().collect::<Vec<_>>().as_slice() {
                                ["audio-unavailable"] => {
                                    self.status = "Áudio indisponível. Confira a saída de voz e o som do PC.".into();
                                    cx.notify();
                                    continue;
                                }
                                ["screen-unavailable"] => {
                                    self.status = "Tela escolhida indisponível. Revise as saídas em Dispositivos.".into();
                                    cx.notify();
                                    continue;
                                }
                                ["display-unavailable"] => {
                                    self.status = "Modo de tela ou cortina indisponível. Revise em Dispositivos.".into();
                                    cx.notify();
                                    continue;
                                }
                                ["voice-ready"] => format!("{} • Voz autorizada", self.availability),
                                ["available"] => "Disponível para solicitações".into(),
                                ["guest"] => "Convidado pronto • só visualizar".into(),
                                ["guest-active"] => "Convidado conectado • só visualizar".into(),
                                ["guest-denied"] => "Tentativa de convidado recusada".into(),
                                ["expired"] => {
                                    if self.guest_mode == Some(GuestMode::Temporary)
                                        && let Some(next) = generate_guest_password()
                                    {
                                        if let Some(old) = self.guest_password.as_mut() {
                                            old.clear();
                                        }
                                        let _ = host.reply(&next);
                                        self.guest_password = Some(next);
                                        "Senha expirada • nova senha pronta".into()
                                    } else {
                                        "Sessão de convidado expirada".into()
                                    }
                                }
                                ["pad-unavailable"]=>"Xbox indisponível • Confira o ViGEmBus. Tela, teclado e mouse ativos.".into(),
                                ["desktop"]=>"Autorizado • Tela, teclado, mouse e controles".into(),
                                ["streaming-desktop",ip]=>format!("Controle completo em uso por {ip}"),
                                ["trusted"] => "Controle por mouse • Para ampliar, revogue e pareie de novo".into(),
                                ["streaming", ip] => format!("Tela e mouse em uso por {ip}"),
                                ["request", ip, code] => {
                                    self.request = Some(code.to_string());
                                    self.tab = ViewTab::Host;
                                    format!("{ip} solicita acesso")
                                }
                                _ => continue,
                            };
                        cx.notify();
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        crashed = true;
                        break;
                    }
                }
            }
        }
        if (crashed
            || self
                .listener
                .as_mut()
                .and_then(quick::Share::exited)
                .is_some())
            && self.availability != "Acesso pausado"
        {
            self.clear_guest_host();
            self.devices.clear();
            self.request = None;
            self.listener = None;
            self.availability = "Acesso pausado".into();
            self.status =
                "Serviço encerrado inesperadamente. Clique em Ativar acesso para retomar.".into();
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
                    _ => {}
                }
                self.status = match line.strip_prefix("compare ") {
                    Some(code) => {
                        self.compare_code = Some(code.to_owned());
                        "Compare os números. Se coincidirem, confirme o acesso no computador."
                            .into()
                    }
                    None if line == "mic-on" => "Microfone autorizado".into(),
                    None if line == "mic-denied" => "Microfone recusado".into(),
                    None if line == "connected" => {
                        self.compare_code = None;
                        if let Some(addr) = self.connecting_addr {
                            let _ = self.saved_devices.remember(
                                addr,
                                self.connecting_cert.clone(),
                                unix_now(),
                            );
                        }
                        if self.status.starts_with("Microfone") {
                            format!(
                                "Conectado • {} • Ctrl+Alt+Shift+Q ou Esc para sair.",
                                self.status
                            )
                        } else {
                            "Conectado • Ctrl+Alt+Shift+Q sai do controle completo. Esc sai do modo mouse.".into()
                        }
                    }
                    _ => continue,
                };
                cx.notify()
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
                        self.status = "Cliente conectado ao host.".into();
                        cx.notify();
                    }
                    Ok(line) => {
                        let link = format!("stream://{}/{}", self.routes[self.route], line);
                        if quick::split(&link).is_some() {
                            share.link = Some(link);
                            self.status =
                                "Convite pronto por 2 minutos. Copie e envie em privado.".into();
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
                self.status = if self.status.starts_with("Preparando") {
                    "Host indisponível. Confira a rede e a porta 4343."
                } else {
                    "Sessão encerrada ou convite expirado."
                }
                .into();
                self.sharing = None;
                cx.notify();
            }
        }
        if let Some(rx) = &self.result
            && let Ok(ok) = rx.try_recv()
        {
            self.status = if !ok && self.progress.is_some() {
                "Não foi possível conectar. Confira Acessos no Windows e o player nativo."
            } else if ok {
                "Reprodução encerrada."
            } else {
                "Falha na sessão. Verifique o convite, a rede e o player."
            }
            .into();
            self.progress = None;
            self.result = None;
            self.client_cmd = None;
            self.connecting_addr = None;
            self.connecting_cert = None;
            self.clear_grants();
            cx.notify();
        }
    }
    fn normal(&mut self, key: &str, cx: &mut Context<Self>) {
        if key == "p" || self.panel.is_some() {
            self.clear_grants();
            if self.guest_mode.is_some() {
                self.clear_guest_host();
                self.listener = None;
                self.availability = "Acesso pausado".into();
            }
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
                        target.listen = true;
                        token = Some(code.to_owned());
                    } else {
                        self.clear_grants();
                        self.status =
                            "Copie um convite do host e clique em Colar e conectar.".into();
                        cx.notify();
                        return;
                    }
                }
                let mic = self.mic;
                let clip = self.client_clip;
                let library = self.client_library;
                self.clear_grants();
                if session_state::active(target.address) {
                    self.status = "Sessão já aberta.".into();
                } else {
                    let mode = match token {
                        Some(code) => LaunchMode::Invite(code),
                        None if target.paired.is_some() => LaunchMode::Paired,
                        None => LaunchMode::Play,
                    };
                    match launch(&target, mic, clip, library, mode, None) {
                        Ok((result, _)) => {
                            self.result = Some(result);
                            self.client_cmd = None;
                            self.status = format!("Abrindo sessão em {}…", target.address);
                        }
                        Err(_) => self.status = "Não foi possível abrir o player.".into(),
                    }
                }
            }
            "m" if self.result.is_none() && (cfg!(windows) || std::env::args_os().len() != 1) => {
                self.mic = !self.mic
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
                    self.status = "Configure o MAC na biblioteca.".into()
                }
            }
            "f" | "o" | "a" => {
                match key {
                    "f" => host.favorite = !host.favorite,
                    "o" => host.overlay = !host.overlay,
                    _ => host.listen = !host.listen,
                }
                if let Err(e) = self.library.save() {
                    self.status = e.to_string()
                }
            }
            _ => return,
        }
        if matches!(key, "up" | "down") {
            self.clear_grants();
        }
        cx.notify();
    }
    fn render_unified_bottom(
        &self,
        active_tab: ViewTab,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if active_tab == ViewTab::Host {
            let primary = if self.sharing.is_some() {
                ("stop", "Parar transmissão", true)
            } else if self.listener.is_some() {
                ("disable", "Pausar acesso", true)
            } else {
                ("enable", "Ativar acesso", false)
            };
            let route = self.routes[self.route];
            return div()
                .h(px(56.))
                .bg(rgb(theme.card))
                .border_t_1()
                .border_color(rgb(theme.line))
                .px_4()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme.dim))
                        .child(format!("{route}  ·  UDP 4343")),
                )
                .child(
                    div()
                        .id(primary.0)
                        .cursor_pointer()
                        .rounded_md()
                        .px_4()
                        .py_2()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .bg(rgb(if primary.2 {
                            theme.danger_soft
                        } else {
                            theme.blue
                        }))
                        .text_color(rgb(if primary.2 {
                            theme.danger
                        } else {
                            theme.on_blue
                        }))
                        .hover(move |s| {
                            s.bg(rgb(if primary.2 {
                                theme.hover
                            } else {
                                theme.blue_hover
                            }))
                        })
                        .child(primary.1)
                        .on_click(cx.listener(move |s, _, _, cx| s.act(primary.0, cx))),
                )
                .into_any_element();
        }
        let connecting = self.result.is_some();
        div()
            .h(px(56.))
            .bg(rgb(theme.card))
            .border_t_1()
            .border_color(rgb(theme.line))
            .px_4()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .id("diagnose")
                            .cursor_pointer()
                            .rounded_md()
                            .px_3()
                            .py_2()
                            .text_sm()
                            .bg(rgb(theme.soft))
                            .border_1()
                            .border_color(rgb(theme.line))
                            .hover(move |s| s.bg(rgb(theme.hover)))
                            .child("Diagnóstico")
                            .on_click(cx.listener(|s, _, _, cx| s.act("diagnose", cx))),
                    )
                    .child(
                        div()
                            .id("footer-access")
                            .cursor_pointer()
                            .rounded_md()
                            .px_3()
                            .py_2()
                            .text_sm()
                            .bg(rgb(theme.soft))
                            .border_1()
                            .border_color(rgb(theme.line))
                            .hover(move |s| s.bg(rgb(theme.hover)))
                            .child("Acessos")
                            .on_click(cx.listener(|s, _, _, cx| s.act("p", cx))),
                    ),
            )
            .child(
                div()
                    .id("connect-primary")
                    .cursor_pointer()
                    .rounded_md()
                    .px_5()
                    .py_2()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(rgb(if connecting { theme.soft } else { theme.blue }))
                    .text_color(rgb(if connecting { theme.dim } else { theme.on_blue }))
                    .hover(move |s| {
                        s.bg(rgb(if connecting {
                            theme.soft
                        } else {
                            theme.blue_hover
                        }))
                    })
                    .child(if connecting {
                        "Conectando…"
                    } else {
                        "Conectar"
                    })
                    .on_click(cx.listener(|s, _, _, cx| s.act("connect-primary", cx))),
            )
            .into_any_element()
    }
}
impl Render for Lobby {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::from_window(window);
        self.devices.release(window);
        if self.devices.editing {
            return self.devices.render(theme, cx);
        }
        if let Some(panel) = &self.panel {
            return panel.render(self, theme, cx);
        }
        let picked = &self.library.hosts[self.selected];
        let simple = std::env::args_os().len() == 1;
        let active_tab = if self.request.is_some() {
            ViewTab::Host
        } else {
            self.tab
        };
        let temp_count = usize::from(self.mic && cfg!(windows))
            + usize::from(self.client_clip)
            + usize::from(self.client_library);
        let prefs_label = if temp_count > 0 {
            format!("Preferências ({temp_count})")
        } else {
            "Preferências".into()
        };
        let host_label = if self.request.is_some() {
            "● Pedido"
        } else if self.listener.is_some() || self.sharing.is_some() {
            "● Host"
        } else {
            "Host"
        };
        let actions = if self.sharing.is_some() {
            vec![("copy", "Copiar convite")]
        } else if self.request.is_some() {
            vec![
                ("deny", "Recusar"),
                ("allow", "Tela e mouse"),
                ("desktop", "Autorizar controle completo"),
            ]
        } else {
            vec![
                (
                    "screen",
                    if self.confirm {
                        "Confirmar tela inteira"
                    } else {
                        "Só visualizar"
                    },
                ),
                ("demo", "Demo"),
            ]
        };
        let catalog_note = match self.client_catalog.last_result.as_deref() {
            Some("opened") => Some("Aberto"),
            Some("resumed") => Some("Retomado"),
            Some("closed") => Some("Encerrado"),
            Some("denied") => Some("Recusado"),
            Some("unavailable") => Some("Indisponível"),
            Some("failed") => Some("Falhou"),
            _ => None,
        };
        let scope_summary = match self.client_mode {
            ClientMode::GuestPassword => {
                if self.library.hosts[0].listen {
                    "Somente visualização · som do PC (sem registro)".to_owned()
                } else {
                    "Somente visualização (sem som e sem registro)".to_owned()
                }
            }
            ClientMode::ManualInvite => {
                let mut parts = vec!["Convite manual", "Tela e mouse"];
                if self.library.hosts[0].listen {
                    parts.push("Som");
                }
                if self.library.hosts[0].overlay {
                    parts.push("Overlay");
                }
                parts.join(" · ")
            }
            ClientMode::Direct => {
                let mut parts = vec!["Tela e mouse"];
                if self.library.hosts[0].listen {
                    parts.push("Som");
                }
                if self.library.hosts[0].overlay {
                    parts.push("Overlay");
                }
                let mut temps = Vec::new();
                if cfg!(windows) && self.mic {
                    temps.push("Mic");
                }
                if self.client_clip {
                    temps.push("Texto");
                }
                if self.client_library {
                    temps.push("Biblioteca");
                }
                let mut line = parts.join(" · ");
                if !temps.is_empty() {
                    line.push_str(" · Temporários: ");
                    line.push_str(&temps.join(", "));
                }
                line
            }
        };
        let client_badge = if self.compare_code.is_some() {
            ("● Aguardando código".to_owned(), true)
        } else if self.result.is_some() {
            ("● Em sessão".to_owned(), true)
        } else if self.scanning {
            ("● Buscando…".to_owned(), false)
        } else if !self.nearby.is_empty() {
            (format!("● {} disponível", self.nearby.len()), true)
        } else {
            ("● Pronto".to_owned(), false)
        };
        let host_badge_text = if self.request.is_some() {
            "● Aguardando autorização"
        } else if self.sharing.is_some() {
            "● Compartilhando"
        } else if self.listener.is_some() {
            "● Aceitando conexões"
        } else {
            "● Desligado"
        };
        let host_badge_ok = self.listener.is_some() || self.sharing.is_some();
        let ip_display = if self.client_ip.is_empty() {
            "Escolha um PC ou digite o IP".to_owned()
        } else if self.focus_field == ClientField::Ip {
            format!("{}|", self.client_ip)
        } else {
            self.client_ip.clone()
        };
        let secret_display = if self.client_secret.is_empty() {
            if self.client_mode == ClientMode::GuestPassword {
                "Senha de visualização (12–128 ASCII sem espaços)".to_owned()
            } else {
                "Cole o convite stream://…".to_owned()
            }
        } else {
            let shown = if self.client_mode == ClientMode::GuestPassword && !self.show_secret {
                "•".repeat(self.client_secret.len())
            } else {
                self.client_secret.clone()
            };
            if self.focus_field == ClientField::Secret {
                format!("{shown}|")
            } else {
                shown
            }
        };
        let mode_detail = match self.client_mode {
            ClientMode::GuestPassword => {
                "A senha permite somente visualização. O aparelho não será registrado."
            }
            ClientMode::ManualInvite => {
                "Convite manual não cria vínculo persistente e desativa extras temporários."
            }
            ClientMode::Direct => {
                "Texto copiado pode incluir senhas. O PC host também precisa autorizar cada recurso."
            }
        };
        let is_pairing = self.compare_code.is_some();
        let unseen_nearby: Vec<SocketAddr> = self
            .nearby
            .iter()
            .copied()
            .filter(|a| !self.saved_devices.contains_address(*a))
            .collect();
        let saved_count_label = if self.saved_devices.devices.len() == 1 {
            "1 salvo".to_owned()
        } else {
            format!("{} salvos", self.saved_devices.devices.len())
        };
        let body = if simple {
            match active_tab {
                ViewTab::Client => div()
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
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Meus dispositivos salvos"),
                                    )
                                    .child(
                                        div()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .bg(rgb(theme.soft))
                                            .text_color(rgb(theme.dim))
                                            .child(saved_count_label.clone()),
                                    ),
                            )
                            .when(self.saved_devices.devices.is_empty(), |card| {
                                card.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(theme.dim))
                                        .child("Conecte-se a um computador uma vez para salvá-lo aqui permanentemente (inclusive via Tailscale ou IP manual)."),
                                )
                            })
                            .children(self.saved_devices.devices.iter().take(6).enumerate().map(
                                |(i, dev)| {
                                    let addr = dev.address;
                                    let online = self.nearby.contains(&addr);
                                    let confirming = self.confirm_forget == Some(addr);
                                    let fav = dev.favorite;
                                    let hud = dev.overlay;
                                    div()
                                        .id(("saved-pc", i))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .rounded_md()
                                        .px_3()
                                        .py_2()
                                        .bg(rgb(if online {
                                            theme.accent_soft
                                        } else {
                                            theme.soft
                                        }))
                                        .border_1()
                                        .border_color(rgb(theme.line))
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
                                                        .on_click(cx.listener(
                                                            move |s, _, _, cx| {
                                                                let _ = s
                                                                    .saved_devices
                                                                    .toggle_favorite(addr);
                                                                cx.notify();
                                                            },
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .child(
                                                            div()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_sm()
                                                                .child(dev.display_name()),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(rgb(if online {
                                                                    theme.ok
                                                                } else {
                                                                    theme.dim
                                                                }))
                                                                .child(format!(
                                                                    "{}  ·  {}",
                                                                    if online {
                                                                        "● Online"
                                                                    } else {
                                                                        "● Salvo"
                                                                    },
                                                                    addr.ip()
                                                                )),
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
                                                        .id(("saved-hud", i))
                                                        .cursor_pointer()
                                                        .rounded_md()
                                                        .px_2()
                                                        .py_1()
                                                        .text_xs()
                                                        .bg(rgb(if hud {
                                                            theme.ok_soft
                                                        } else {
                                                            theme.card
                                                        }))
                                                        .text_color(rgb(if hud {
                                                            theme.ok
                                                        } else {
                                                            theme.dim
                                                        }))
                                                        .border_1()
                                                        .border_color(rgb(theme.line))
                                                        .child("HUD")
                                                        .on_click(cx.listener(
                                                            move |s, _, _, cx| {
                                                                let _ = s
                                                                    .saved_devices
                                                                    .toggle_overlay(addr);
                                                                cx.notify();
                                                            },
                                                        )),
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
                                                            "Esquecer"
                                                        })
                                                        .on_click(cx.listener(
                                                            move |s, _, _, cx| {
                                                                s.forget_saved(addr, cx);
                                                            },
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .id(("saved-connect", i))
                                                        .cursor_pointer()
                                                        .rounded_md()
                                                        .px_3()
                                                        .py_1()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .bg(rgb(theme.blue))
                                                        .text_color(rgb(theme.on_blue))
                                                        .child("Conectar →")
                                                        .on_click(cx.listener(
                                                            move |s, _, _, cx| {
                                                                s.join(addr, cx);
                                                            },
                                                        )),
                                                ),
                                        )
                                },
                            )),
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
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .pb_2()
                                    .border_b_1()
                                    .border_color(rgb(theme.line))
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Conectar ou parear"),
                                    )
                                    .child(
                                        div()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .bg(rgb(if client_badge.1 {
                                                theme.ok_soft
                                            } else {
                                                theme.soft
                                            }))
                                            .text_color(rgb(if self.compare_code.is_some() {
                                                theme.link
                                            } else if client_badge.1 {
                                                theme.ok
                                            } else {
                                                theme.dim
                                            }))
                                            .child(client_badge.0),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme.dim))
                                            .child("Endereço do PC (rede local, IP ou Tailscale)"),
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
                                                    .border_color(rgb(
                                                        if self.focus_field == ClientField::Ip {
                                                            theme.blue
                                                        } else {
                                                            theme.line
                                                        },
                                                    ))
                                                    .px_3()
                                                    .py_2()
                                                    .text_sm()
                                                    .text_color(rgb(if self.client_ip.is_empty() {
                                                        theme.dim
                                                    } else {
                                                        theme.text
                                                    }))
                                                    .child(ip_display)
                                                    .on_click(cx.listener(|s, _, _, cx| {
                                                        s.act("focus-ip", cx)
                                                    })),
                                            )
                                            .child(
                                                div()
                                                    .id("paste-ip")
                                                    .cursor_pointer()
                                                    .rounded_md()
                                                    .px_3()
                                                    .py_2()
                                                    .text_xs()
                                                    .bg(rgb(theme.soft))
                                                    .border_1()
                                                    .border_color(rgb(theme.line))
                                                    .hover(move |s| s.bg(rgb(theme.hover)))
                                                    .child("Colar")
                                                    .on_click(cx.listener(|s, _, _, cx| {
                                                        s.act("paste-ip", cx)
                                                    })),
                                            )
                                            .child(
                                                div()
                                                    .id("scan-now")
                                                    .cursor_pointer()
                                                    .rounded_md()
                                                    .px_3()
                                                    .py_2()
                                                    .text_xs()
                                                    .bg(rgb(theme.soft))
                                                    .border_1()
                                                    .border_color(rgb(theme.line))
                                                    .hover(move |s| s.bg(rgb(theme.hover)))
                                                    .child(if self.scanning {
                                                        "Buscando…"
                                                    } else {
                                                        "Buscar na rede"
                                                    })
                                                    .on_click(cx.listener(|s, _, _, cx| {
                                                        s.act("scan-now", cx)
                                                    })),
                                            ),
                                    ),
                            )
                            .when(unseen_nearby.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(theme.dim))
                                        .child(if self.saved_devices.devices.is_empty() {
                                            "Buscando PCs… Você também pode digitar o IP LAN ou Tailscale."
                                        } else {
                                            "Nenhum PC novo na LAN. Use seus dispositivos salvos acima ou digite um IP."
                                        }),
                                )
                            })
                            .when(!unseen_nearby.is_empty(), |d| {
                                d.child(div().flex().flex_wrap().gap_2().children(
                                    unseen_nearby.iter().take(3).enumerate().map(|(i, &addr)| {
                                        let label = addr.ip().to_string();
                                        let selected = self.client_ip.trim() == label;
                                        div()
                                            .id(("pc", i))
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_xs()
                                            .border_1()
                                            .border_color(rgb(if selected {
                                                theme.blue
                                            } else {
                                                theme.line
                                            }))
                                            .bg(rgb(if selected {
                                                theme.accent_soft
                                            } else {
                                                theme.soft
                                            }))
                                            .text_color(rgb(if selected {
                                                theme.link
                                            } else {
                                                theme.text
                                            }))
                                            .hover(move |s| s.bg(rgb(theme.hover)))
                                            .child(format!("{}  ·  Usar", label))
                                            .on_click(cx.listener(move |s, _, _, cx| {
                                                if s.client_ip.trim() != label {
                                                    s.clear_grants();
                                                }
                                                s.client_ip = label.clone();
                                                s.focus_field = ClientField::None;
                                                cx.notify();
                                            }))
                                    }),
                                ))
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_5()
                                    .child({
                                        let checked = self.client_mode == ClientMode::ManualInvite;
                                        div()
                                            .id("mode-manual")
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .text_sm()
                                            .child(
                                                div()
                                                    .w(px(15.))
                                                    .h(px(15.))
                                                    .rounded_sm()
                                                    .border_1()
                                                    .border_color(rgb(if checked {
                                                        theme.blue
                                                    } else {
                                                        theme.line
                                                    }))
                                                    .bg(rgb(if checked {
                                                        theme.blue
                                                    } else {
                                                        theme.soft
                                                    }))
                                                    .text_xs()
                                                    .text_color(rgb(theme.on_blue))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(if checked { "✓" } else { "" }),
                                            )
                                            .child("Convite manual")
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                s.act("mode-manual", cx)
                                            }))
                                    })
                                    .child({
                                        let checked = self.client_mode == ClientMode::GuestPassword;
                                        div()
                                            .id("mode-guest")
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .text_sm()
                                            .child(
                                                div()
                                                    .w(px(15.))
                                                    .h(px(15.))
                                                    .rounded_sm()
                                                    .border_1()
                                                    .border_color(rgb(if checked {
                                                        theme.blue
                                                    } else {
                                                        theme.line
                                                    }))
                                                    .bg(rgb(if checked {
                                                        theme.blue
                                                    } else {
                                                        theme.soft
                                                    }))
                                                    .text_xs()
                                                    .text_color(rgb(theme.on_blue))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(if checked { "✓" } else { "" }),
                                            )
                                            .child("Entrar com senha")
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                s.act("mode-guest", cx)
                                            }))
                                    }),
                            )
                            .when(self.client_mode != ClientMode::Direct, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .id("secret-input")
                                                .flex_1()
                                                .cursor_text()
                                                .rounded_md()
                                                .bg(rgb(theme.soft))
                                                .border_1()
                                                .border_color(rgb(
                                                    if self.focus_field == ClientField::Secret {
                                                        theme.blue
                                                    } else {
                                                        theme.line
                                                    },
                                                ))
                                                .px_3()
                                                .py_2()
                                                .text_sm()
                                                .text_color(rgb(if self.client_secret.is_empty() {
                                                    theme.dim
                                                } else {
                                                    theme.text
                                                }))
                                                .child(secret_display)
                                                .on_click(cx.listener(|s, _, _, cx| {
                                                    s.act("focus-secret", cx)
                                                })),
                                        )
                                        .child(
                                            div()
                                                .id("secret-paste")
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
                                                .on_click(cx.listener(|s, _, _, cx| {
                                                    s.act("secret-paste", cx)
                                                })),
                                        )
                                        .when(self.client_mode == ClientMode::GuestPassword, |r| {
                                            r.child(
                                                div()
                                                    .id("secret-toggle")
                                                    .cursor_pointer()
                                                    .rounded_md()
                                                    .px_2()
                                                    .py_2()
                                                    .text_xs()
                                                    .bg(rgb(theme.soft))
                                                    .border_1()
                                                    .border_color(rgb(theme.line))
                                                    .hover(move |s| s.bg(rgb(theme.hover)))
                                                    .child(if self.show_secret {
                                                        "Ocultar"
                                                    } else {
                                                        "Mostrar"
                                                    })
                                                    .on_click(cx.listener(|s, _, _, cx| {
                                                        s.act("secret-toggle", cx)
                                                    })),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id("secret-clear")
                                                .cursor_pointer()
                                                .rounded_md()
                                                .px_2()
                                                .py_2()
                                                .text_xs()
                                                .bg(rgb(theme.soft))
                                                .border_1()
                                                .border_color(rgb(theme.line))
                                                .hover(move |s| s.bg(rgb(theme.hover)))
                                                .child("Limpar")
                                                .on_click(cx.listener(|s, _, _, cx| {
                                                    s.act("secret-clear", cx)
                                                })),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .bg(rgb(theme.card))
                            .border_1()
                            .border_color(rgb(theme.line))
                            .rounded_lg()
                            .px_4()
                            .py_3()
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
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Recursos da sessão"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme.dim))
                                            .child(scope_summary),
                                    ),
                            )
                            .child(
                                div()
                                    .id("open-prefs-link")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_3()
                                    .py_1()
                                    .text_sm()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(theme.line))
                                    .text_color(rgb(theme.link))
                                    .hover(move |s| s.bg(rgb(theme.hover)))
                                    .child("Preferências →")
                                    .on_click(cx.listener(|s, _, _, cx| s.act("tab-prefs", cx))),
                            ),
                    )
                    .child(
                        div()
                            .rounded_lg()
                            .bg(rgb(if is_pairing {
                                theme.accent_soft
                            } else {
                                theme.soft
                            }))
                            .border_1()
                            .border_color(rgb(if is_pairing {
                                theme.blue
                            } else {
                                theme.line
                            }))
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .when_some(self.compare_code.clone(), |c, code| {
                                c.child(
                                    div()
                                        .text_3xl()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.blue))
                                        .child(code),
                                )
                            })
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(theme.text))
                                    .child(self.status.clone()),
                            )
                            .when(!is_pairing, |c| {
                                c.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(theme.dim))
                                        .child(mode_detail),
                                )
                            })
                            .when(
                                self.result.is_some() && !self.client_catalog.names.is_empty(),
                                |d| {
                                    d.child(
                                        div()
                                            .border_t_1()
                                            .border_color(rgb(theme.line))
                                            .pt_2()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_between()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child("Biblioteca do host"),
                                                    )
                                                    .when_some(catalog_note, |r, note| {
                                                        r.child(
                                                            div()
                                                                .rounded_md()
                                                                .bg(rgb(theme.warn_soft))
                                                                .px_2()
                                                                .py_1()
                                                                .text_xs()
                                                                .text_color(rgb(theme.warn))
                                                                .child(note),
                                                        )
                                                    }),
                                            )
                                            .child(div().flex().flex_wrap().gap_2().children(
                                                self.client_catalog.names.iter().enumerate().map(
                                                    |(idx, name)| {
                                                        let running = self
                                                            .client_catalog
                                                            .running
                                                            .contains(&idx);
                                                        let owned = self
                                                            .client_catalog
                                                            .owned
                                                            .contains(&idx);
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .rounded_md()
                                                            .bg(rgb(theme.card))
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
                                                                            s.send_catalog_cmd(
                                                                                idx as u8,
                                                                            );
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
                                                                        .text_color(rgb(
                                                                            theme.danger,
                                                                        ))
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
                                            )),
                                    )
                                },
                            ),
                    ),
                ViewTab::Host => div()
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
                                                    .text_lg()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child("Este computador"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme.dim))
                                                    .child(format!(
                                                        "Endereço local  ·  {}",
                                                        self.routes[self.route]
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .bg(rgb(if host_badge_ok {
                                                theme.ok_soft
                                            } else {
                                                theme.soft
                                            }))
                                            .text_color(rgb(if self.request.is_some() {
                                                theme.link
                                            } else if host_badge_ok {
                                                theme.ok
                                            } else {
                                                theme.dim
                                            }))
                                            .child(host_badge_text),
                                    ),
                            )
                            .child(
                                div().flex().flex_wrap().gap_2().children(
                                    [("address", "Copiar IP"), ("network", "Trocar rede")]
                                        .into_iter()
                                        .map(|(k, label)| {
                                            div()
                                                .id(k)
                                                .cursor_pointer()
                                                .rounded_md()
                                                .px_3()
                                                .py_1()
                                                .bg(rgb(theme.soft))
                                                .border_1()
                                                .border_color(rgb(theme.line))
                                                .hover(move |s| s.bg(rgb(theme.hover)))
                                                .text_sm()
                                                .child(label)
                                                .on_click(
                                                    cx.listener(move |s, _, _, cx| s.act(k, cx)),
                                                )
                                        }),
                                ),
                            )
                            .when(cfg!(windows) && !self.availability.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(theme.dim))
                                        .child(self.availability.clone()),
                                )
                            })
                            .when_some(self.request.clone(), |d, code| {
                                d.child(
                                    div()
                                        .rounded_md()
                                        .bg(rgb(theme.accent_soft))
                                        .border_1()
                                        .border_color(rgb(theme.blue))
                                        .p_3()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(theme.link))
                                                .child("CONFIRMAR CÓDIGO NO OUTRO APARELHO"),
                                        )
                                        .child(
                                            div()
                                                .text_3xl()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(theme.blue))
                                                .child(code),
                                        )
                                        .when(!self.devices.options().is_empty(), |box_div| {
                                            box_div.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme.text))
                                                    .child(self.devices.summary()),
                                            )
                                        })
                                        .child(div().text_xs().text_color(rgb(theme.dim)).child(
                                            "Controle completo inclui tela, mouse, teclado, atalhos do Windows e controles de jogo. A autorização fica salva.",
                                        )),
                                )
                            })
                            .child(
                                div()
                                    .border_t_1()
                                    .border_color(rgb(theme.line))
                                    .pt_3()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .children(actions.into_iter().map(|(k, label)| {
                                        let is_primary =
                                            matches!(k, "desktop" | "copy" | "enable");
                                        let is_danger =
                                            matches!(k, "deny" | "disable" | "stop");
                                        div()
                                            .id(k)
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_2()
                                            .text_sm()
                                            .font_weight(if is_primary {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .border_1()
                                            .border_color(rgb(if is_primary {
                                                theme.blue
                                            } else {
                                                theme.line
                                            }))
                                            .bg(rgb(if is_primary {
                                                theme.blue
                                            } else if is_danger {
                                                theme.danger_soft
                                            } else {
                                                theme.soft
                                            }))
                                            .text_color(rgb(if is_primary {
                                                theme.on_blue
                                            } else if is_danger {
                                                theme.danger
                                            } else {
                                                theme.text
                                            }))
                                            .hover(move |s| {
                                                s.bg(rgb(if is_primary {
                                                    theme.blue_hover
                                                } else {
                                                    theme.hover
                                                }))
                                            })
                                            .child(label)
                                            .on_click(
                                                cx.listener(move |s, _, _, cx| s.act(k, cx)),
                                            )
                                    })),
                            ),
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
                            .gap_3()
                            .when(
                                cfg!(windows) && self.request.is_none() && self.sharing.is_none(),
                                |d| {
                                    d.when(self.guest_mode.is_none(), |g| {
                                        g.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .flex_wrap()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .child("Entrada por senha (sem registro)"),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(rgb(theme.dim))
                                                                .child("Somente visualização por uma sessão."),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .id("guest-temp")
                                                                .cursor_pointer()
                                                                .rounded_md()
                                                                .px_2()
                                                                .py_1()
                                                                .text_xs()
                                                                .bg(rgb(theme.soft))
                                                                .border_1()
                                                                .border_color(rgb(theme.line))
                                                                .text_color(rgb(theme.link))
                                                                .hover(move |s| s.bg(rgb(theme.hover)))
                                                                .child("Senha temporária")
                                                                .on_click(cx.listener(
                                                                    |s, _, _, cx| {
                                                                        s.act("guest-temp", cx)
                                                                    },
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("guest-fixed")
                                                                .cursor_pointer()
                                                                .rounded_md()
                                                                .px_2()
                                                                .py_1()
                                                                .text_xs()
                                                                .bg(rgb(theme.soft))
                                                                .border_1()
                                                                .border_color(rgb(theme.line))
                                                                .text_color(rgb(theme.link))
                                                                .hover(move |s| s.bg(rgb(theme.hover)))
                                                                .child("Senha fixa (colar)")
                                                                .on_click(cx.listener(
                                                                    |s, _, _, cx| {
                                                                        s.act("guest-fixed", cx)
                                                                    },
                                                                )),
                                                        ),
                                                ),
                                        )
                                    })
                                    .when_some(self.guest_mode, |g, mode| {
                                        let pw = self.guest_password.clone().unwrap_or_default();
                                        g.child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .rounded_md()
                                                .bg(rgb(theme.accent_soft))
                                                .border_1()
                                                .border_color(rgb(theme.blue))
                                                .px_3()
                                                .py_2()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(theme.text))
                                                        .child(format!("Senha: {pw}")),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .id("guest-copy")
                                                                .cursor_pointer()
                                                                .rounded_md()
                                                                .px_2()
                                                                .py_1()
                                                                .text_xs()
                                                                .bg(rgb(theme.blue))
                                                                .text_color(rgb(theme.on_blue))
                                                                .child("Copiar senha")
                                                                .on_click(cx.listener(
                                                                    |s, _, _, cx| {
                                                                        s.act("guest-copy", cx)
                                                                    },
                                                                )),
                                                        )
                                                        .when(mode == GuestMode::Temporary, |row| {
                                                            row.child(
                                                                div()
                                                                    .id("guest-rotate")
                                                                    .cursor_pointer()
                                                                    .rounded_md()
                                                                    .px_2()
                                                                    .py_1()
                                                                    .text_xs()
                                                                    .bg(rgb(theme.card))
                                                                    .border_1()
                                                                    .border_color(rgb(theme.line))
                                                                    .child("Nova senha")
                                                                    .on_click(cx.listener(
                                                                        |s, _, _, cx| {
                                                                            s.act(
                                                                                "guest-rotate",
                                                                                cx,
                                                                            )
                                                                        },
                                                                    )),
                                                            )
                                                        })
                                                        .child(
                                                            div()
                                                                .id("guest-stop")
                                                                .cursor_pointer()
                                                                .rounded_md()
                                                                .px_2()
                                                                .py_1()
                                                                .text_xs()
                                                                .bg(rgb(theme.danger_soft))
                                                                .text_color(rgb(theme.danger))
                                                                .child("Encerrar")
                                                                .on_click(cx.listener(
                                                                    |s, _, _, cx| {
                                                                        s.act("disable", cx)
                                                                    },
                                                                )),
                                                        ),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .border_t_1()
                                            .border_color(rgb(theme.line))
                                            .pt_2()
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
                                                            .child("Dispositivos e telas do host"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(rgb(theme.dim))
                                                            .child(format!(
                                                                "{}  ·  abrir pausa o acesso",
                                                                self.devices.summary()
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("devices")
                                                    .cursor_pointer()
                                                    .rounded_md()
                                                    .px_2()
                                                    .py_1()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(theme.link))
                                                    .hover(move |s| s.bg(rgb(theme.soft)))
                                                    .child("Configurar →")
                                                    .on_click(cx.listener(|s, _, _, cx| {
                                                        s.act("disable", cx);
                                                        s.devices.open();
                                                        cx.notify()
                                                    })),
                                            ),
                                    )
                                    .when_some(self.devices.notice, |d, text| {
                                        d.child(
                                            div()
                                                .rounded_md()
                                                .bg(rgb(theme.warn_soft))
                                                .px_3()
                                                .py_1()
                                                .text_xs()
                                                .text_color(rgb(theme.warn))
                                                .child(text),
                                        )
                                    })
                                    .when_some(self.devices.preview.clone(), |d, img| {
                                        d.child(gpui::img(img).w(px(160.)).h(px(90.)))
                                    })
                                },
                            )
                            .when(self.request.is_none(), |d| {
                                d.child(
                                    div()
                                        .when(cfg!(windows) && self.sharing.is_none(), |r| {
                                            r.border_t_1().border_color(rgb(theme.line)).pt_2()
                                        })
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
                                                        .child("Clientes autorizados"),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(theme.dim))
                                                        .child("Revisar vínculos salvos ou revogar acesso"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("access")
                                                .cursor_pointer()
                                                .rounded_md()
                                                .px_2()
                                                .py_1()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(theme.link))
                                                .hover(move |s| s.bg(rgb(theme.soft)))
                                                .child("Gerenciar →")
                                                .on_click(cx.listener(|s, _, _, cx| s.act("p", cx))),
                                        ),
                                )
                            }),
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
                    ),
                ViewTab::Preferences => div()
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
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child("Áudio, tela e controles"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme.dim))
                                                    .child("Preferências mantidas entre conexões."),
                                            ),
                                    ),
                            )
                            .child({
                                let on = self.library.hosts[0].listen;
                                div()
                                    .border_t_1()
                                    .border_color(rgb(theme.line))
                                    .pt_3()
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
                                                    .child("Ouvir som do computador"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme.dim))
                                                    .child("Receber áudio do host quando enviado (tecla A)."),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("pref-audio")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .border_1()
                                            .border_color(rgb(if on {
                                                theme.blue
                                            } else {
                                                theme.line
                                            }))
                                            .bg(rgb(if on { theme.blue } else { theme.soft }))
                                            .text_color(rgb(if on {
                                                theme.on_blue
                                            } else {
                                                theme.dim
                                            }))
                                            .child(if on { "Ativo" } else { "Desligado" })
                                            .on_click(
                                                cx.listener(|s, _, _, cx| s.act("a", cx)),
                                            ),
                                    )
                            })
                            .child({
                                let on = self.library.hosts[0].overlay;
                                div()
                                    .border_t_1()
                                    .border_color(rgb(theme.line))
                                    .pt_3()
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
                                                    .child("Overlay de estatísticas"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme.dim))
                                                    .child("Métricas sobre o vídeo (Ctrl+Alt+Shift+O no player)."),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("pref-overlay")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .border_1()
                                            .border_color(rgb(if on {
                                                theme.blue
                                            } else {
                                                theme.line
                                            }))
                                            .bg(rgb(if on { theme.blue } else { theme.soft }))
                                            .text_color(rgb(if on {
                                                theme.on_blue
                                            } else {
                                                theme.dim
                                            }))
                                            .child(if on { "Ativo" } else { "Desligado" })
                                            .on_click(
                                                cx.listener(|s, _, _, cx| s.act("o", cx)),
                                            ),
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
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child("Recursos temporários desta conexão"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme.dim))
                                                    .child("Desativados automaticamente ao trocar de PC ou modo."),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("clear-grants")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_xs()
                                            .bg(rgb(theme.soft))
                                            .border_1()
                                            .border_color(rgb(theme.line))
                                            .hover(move |s| s.bg(rgb(theme.hover)))
                                            .child("Limpar acessos")
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                s.act("clear-grants", cx)
                                            })),
                                    ),
                            )
                            .when(cfg!(windows), |d| {
                                let on = self.mic;
                                d.child(
                                    div()
                                        .border_t_1()
                                        .border_color(rgb(theme.line))
                                        .pt_3()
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
                                                        .child("Microfone padrão"),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(theme.dim))
                                                        .child("Enviar voz do cliente ao host (tecla M)."),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("voice")
                                                .cursor_pointer()
                                                .rounded_md()
                                                .px_3()
                                                .py_1()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .border_1()
                                                .border_color(rgb(if on {
                                                    theme.blue
                                                } else {
                                                    theme.line
                                                }))
                                                .bg(rgb(if on { theme.blue } else { theme.soft }))
                                                .text_color(rgb(if on {
                                                    theme.on_blue
                                                } else {
                                                    theme.dim
                                                }))
                                                .child(if on { "Ativo" } else { "Desligado" })
                                                .on_click(
                                                    cx.listener(|s, _, _, cx| s.act("m", cx)),
                                                ),
                                        ),
                                )
                            })
                            .child({
                                let on = self.client_clip;
                                div()
                                    .border_t_1()
                                    .border_color(rgb(theme.line))
                                    .pt_3()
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
                                                    .child("Troca de texto"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme.dim))
                                                    .child("Permitir envio e recebimento de texto nesta sessão."),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("client-clip")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .border_1()
                                            .border_color(rgb(if on { theme.blue } else { theme.line }))
                                            .bg(rgb(if on { theme.blue } else { theme.soft }))
                                            .text_color(rgb(if on {
                                                theme.on_blue
                                            } else {
                                                theme.dim
                                            }))
                                            .child(if on { "Ativo" } else { "Desligado" })
                                            .on_click(
                                                cx.listener(|s, _, _, cx| s.act("clip", cx)),
                                            ),
                                    )
                            })
                            .child({
                                let on = self.client_library;
                                div()
                                    .border_t_1()
                                    .border_color(rgb(theme.line))
                                    .pt_3()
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
                                                    .child("Biblioteca de aplicativos"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme.dim))
                                                    .child("Receber lista de apps autorizados pelo host."),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("client-library")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .border_1()
                                            .border_color(rgb(if on { theme.blue } else { theme.line }))
                                            .bg(rgb(if on { theme.blue } else { theme.soft }))
                                            .text_color(rgb(if on {
                                                theme.on_blue
                                            } else {
                                                theme.dim
                                            }))
                                            .child(if on { "Ativo" } else { "Desligado" })
                                            .on_click(
                                                cx.listener(|s, _, _, cx| s.act("library", cx)),
                                            ),
                                    )
                            })
                            .child(
                                div()
                                    .border_t_1()
                                    .border_color(rgb(theme.line))
                                    .pt_2()
                                    .text_xs()
                                    .text_color(rgb(theme.dim))
                                    .child("Texto copiado pode incluir senhas e substituir o conteúdo nos dois aparelhos. O PC também precisa permitir cada recurso."),
                            ),
                    ),
            }
        } else {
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
                        .bg(rgb(if selected { theme.accent_soft } else { theme.soft }))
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
                            if this.selected != i {
                                this.clear_grants();
                            }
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
                            ("m", "Microfone", self.mic),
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
                    div().text_xs().text_color(rgb(theme.dim)).child(
                        "↑ ↓ selecionar  ·  Enter conectar  ·  F favorito  ·  M microfone  ·  P acessos",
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
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Stream"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme.dim))
                                    .child("Rede local"),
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
                                        ("tab-client", "Computadores".to_owned(), ViewTab::Client),
                                        ("tab-host", host_label.to_owned(), ViewTab::Host),
                                        ("tab-prefs", prefs_label, ViewTab::Preferences),
                                    ]
                                    .into_iter()
                                    .map(
                                        |(id, label, tab_kind)| {
                                            let active = active_tab == tab_kind;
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
                                                    cx.listener(move |s, _, _, cx| s.act(id, cx)),
                                                )
                                        },
                                    ),
                                ),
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
            .when(simple, |root| {
                root.child(self.render_unified_bottom(active_tab, theme, cx))
            })
            .into_any_element()
    }
}
enum LaunchMode {
    Connect,
    Guest(String),
    Invite(String),
    Paired,
    Play,
}
type Launched = (
    std::sync::mpsc::Receiver<bool>,
    Option<std::sync::mpsc::SyncSender<String>>,
);
fn launch(
    host: &Host,
    mic: bool,
    client_clip: bool,
    client_library: bool,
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
    let is_connect = matches!(mode, LaunchMode::Connect);
    let is_guest = matches!(mode, LaunchMode::Guest(_));
    if (client_clip || client_library) && is_connect {
        cmd.env("STREAM_NEARBY_EXTRAS", "1")
            .env("STREAM_CLIPBOARD", if client_clip { "1" } else { "0" })
            .env("STREAM_LIBRARY", if client_library { "1" } else { "0" });
    } else {
        cmd.env("STREAM_NEARBY_EXTRAS", "0")
            .env("STREAM_CLIPBOARD", "0")
            .env("STREAM_LIBRARY", "0");
    }
    let mut initial_stdin = None;
    match mode {
        LaunchMode::Connect => {
            cmd.arg("connect")
                .arg(host.address.to_string())
                .env("STREAM_MOUSE", "absolute")
                .env("STREAM_NATIVE", "1")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped());
        }
        LaunchMode::Guest(pass) => {
            cmd.arg("play")
                .arg(host.address.to_string())
                .env("STREAM_UI_VIEW", "1")
                .env("STREAM_MIC", "0")
                .env("STREAM_NEARBY_EXTRAS", "0")
                .env("STREAM_CLIPBOARD", "0")
                .env("STREAM_LIBRARY", "0")
                .env("STREAM_MOUSE", "off")
                .stdin(std::process::Stdio::piped());
            if progress.is_some() {
                cmd.stdout(std::process::Stdio::piped());
            }
            initial_stdin = Some(format!("pw:{pass}"));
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
    if host.overlay {
        cmd.env("STREAM_OVERLAY", "1");
    }
    if host.listen {
        cmd.env("STREAM_LISTEN", "1");
    }
    if !is_guest {
        cmd.env("STREAM_MIC", if mic { "1" } else { "0" });
    }
    quick::quiet(&mut cmd);
    let mut child = cmd.spawn()?;
    let (cmd_tx, cmd_rx) = if is_connect {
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
    std::thread::spawn(move || {
        if let (Some(out), Some(events)) = (child.stdout.take(), progress) {
            use std::io::BufRead;
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                let _ = events.send(line);
            }
        }
        let _ = tx.send(child.wait().is_ok_and(|v| v.success()));
    });
    Ok((rx, cmd_tx))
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
                size(px(600.), px(700.))
            } else {
                size(px(640.), px(560. + hosts.len() as f32 * 56.))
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
                    eprintln!("active_sessions={}", active.len());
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
                    if simple {
                        cx.spawn(async move |this, cx| {
                            loop {
                                let list = cx
                                    .background_executor()
                                    .spawn(async { quick::scan() })
                                    .await;
                                if this
                                    .update(cx, move |s, cx| {
                                        if s.nearby != list {
                                            if s.client_ip.trim().is_empty() && list.len() == 1 {
                                                s.client_ip = list[0].ip().to_string();
                                            }
                                            if s.result.is_none()
                                                && !s.nearby.is_empty()
                                                && s.nearby.first() != list.first()
                                            {
                                                s.clear_grants();
                                            }
                                            s.nearby = list;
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
                    let saved_devices = SavedDevices::load_default();
                    let initial_ip = saved_devices
                        .devices
                        .first()
                        .map(|d| d.address.ip().to_string())
                        .unwrap_or_default();
                    let mut lobby = Lobby {
                        devices: devices::Devices::default(),
                        listener: None,
                        request: None,
                        nearby: vec![],
                        availability: String::new(),
                        progress: None,
                        active,
                        library,
                        saved_devices,
                        connecting_addr: None,
                        connecting_cert: None,
                        confirm_forget: None,
                        focus,
                        tab: ViewTab::Client,
                        selected: 0,
                        mic: false,
                        client_clip: false,
                        client_library: false,
                        client_catalog: ClientCatalog::default(),
                        client_cmd: None,
                        guest_mode: None,
                        guest_password: None,
                        client_ip: initial_ip,
                        client_mode: ClientMode::Direct,
                        client_secret: String::new(),
                        show_secret: false,
                        focus_field: ClientField::None,
                        compare_code: None,
                        scanning: false,
                        panel: None,
                        routes: quick::routes(),
                        route: 0,
                        sharing: None,
                        confirm: false,
                        result: None,
                        status:
                            "Selecione um PC para conectar. Na primeira vez, autorize no Windows."
                                .into(),
                    };
                    if simple && cfg!(windows) {
                        lobby.available()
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
    fn guest_password_passes_access_validation() {
        for _ in 0..16 {
            let pw = generate_guest_password().expect("generated password");
            assert_eq!(pw.len(), 12);
            assert!(stream_access::valid(&pw));
        }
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
        // Unowned index 1 cannot be stopped.
        assert!(cat.command_line(33).is_none());
        // Out-of-range commands and frames must be rejected.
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
    fn clear_grants_resets_temporary_permissions_and_guest_password() {
        let mut mic = true;
        let mut clip = true;
        let mut lib = true;
        let mut cat = ClientCatalog::default();
        cat.set_extras(16, "99");
        cat.apply_frame(br#"["alpha"]"#);
        let mut secret = "SecretPassword123".to_owned();
        let mut show_secret = true;
        let mut compare_code = Some("123456".to_owned());
        Lobby::clear_grants_fields(
            &mut mic,
            &mut clip,
            &mut lib,
            &mut cat,
            &mut secret,
            &mut show_secret,
            &mut compare_code,
        );
        assert!(!mic && !clip && !lib);
        assert!(cat.names.is_empty());
        assert!(cat.nonce.is_none());
        assert!(secret.is_empty());
        assert!(!show_secret);
        assert!(compare_code.is_none());
    }

    #[test]
    fn ip_filter_and_destination_accept_lan_tailscale_and_ula() {
        assert_eq!(filter_ip_chars(" 100.64.10.2!x "), "100.64.10.2");
        assert!(stream_access::lan::destination("192.168.1.50").is_some());
        assert!(stream_access::lan::destination("100.64.10.2").is_some());
        assert!(stream_access::lan::destination("fd7a:115c:a1e0::1").is_some());
        assert!(stream_access::lan::destination("8.8.8.8").is_none());
    }
}
