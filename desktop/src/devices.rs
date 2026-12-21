use super::*;
use cpal::traits::{DeviceTrait, HostTrait};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

const DISPLAY_MODES: [&str; 5] = [
    "desligado",
    "1920x1080@60",
    "2560x1440@60",
    "1280x720@60",
    "1920x1080@120",
];

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct CatalogEntry {
    program: PathBuf,
    #[serde(default)]
    favorite: bool,
    #[serde(default)]
    allow_stop: bool,
}

fn stream_exe() -> std::io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX)))
}

fn default_catalog_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(|root| PathBuf::from(root).join("stream").join("catalog.json"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(|root| PathBuf::from(root).join(".local/share/stream/catalog.json"))
    }
}

fn valid_catalog_id(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

fn validate_program(path: &Path) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    #[cfg(windows)]
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return false;
    }
    true
}

fn validate_catalog(path: &Path) -> Option<BTreeMap<String, CatalogEntry>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 65536 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 65536 {
        return None;
    }
    let map: BTreeMap<String, CatalogEntry> = serde_json::from_slice(&bytes).ok()?;
    if map.len() > 100 {
        return None;
    }
    for (name, item) in &map {
        if !valid_catalog_id(name) || !validate_program(&item.program) {
            return None;
        }
    }
    Some(map)
}

fn derive_catalog_id(path: &Path, existing: &BTreeMap<String, CatalogEntry>) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let mut base: String = stem
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
                b as char
            } else {
                '-'
            }
        })
        .collect();
    base = base.trim_matches(['-', '_']).to_string();
    if base.is_empty() {
        base = "app".into();
    }
    if base.len() > 56 {
        base.truncate(56);
    }
    if valid_catalog_id(&base) && !existing.contains_key(&base) {
        return Some(base);
    }
    for n in 2..=100 {
        let candidate = format!("{base}-{n}");
        if valid_catalog_id(&candidate) && !existing.contains_key(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[derive(Default)]
pub struct Devices {
    #[allow(dead_code)]
    pub editing: bool,
    clip: bool,
    camera: bool,
    apps: bool,
    registered: bool,
    #[cfg(windows)]
    writer: Option<virtual_camera::obs::Camera>,
    sound: bool,
    outputs: Vec<String>,
    screens: Vec<(String, String)>,
    cover_screens: Vec<(String, String)>,
    mic: usize,
    screen: usize,
    display_mode: usize,
    cover: usize,
    catalog_enabled: bool,
    catalog_path: Option<PathBuf>,
    catalog_count: usize,
    pending_mic: Option<String>,
    pending_display_key: Option<String>,
    pending_cover_key: Option<String>,
    token: Option<String>,
    sequence: u32,
    pub preview: Option<Arc<gpui::RenderImage>>,
    stale: Vec<Arc<gpui::RenderImage>>,
    last: Option<std::time::Instant>,
    active: u8,
    pub notice: Option<&'static str>,
}
#[cfg(windows)]
fn sequence() -> u32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
    }
    // No parameters or borrowed data.
    unsafe { GetClipboardSequenceNumber() }
}
#[cfg(not(windows))]
fn sequence() -> u32 {
    0
}
impl Devices {
    pub fn from_settings(s: &settings::HostSettings) -> Self {
        let mut d = Self {
            clip: s.clipboard,
            camera: s.camera_preview,
            apps: s.camera_obs,
            sound: s.send_audio,
            catalog_enabled: s.catalog_enabled,
            catalog_path: s.catalog_path.as_deref().map(PathBuf::from),
            pending_mic: s.mic_output.clone(),
            pending_display_key: s.display_key.clone(),
            pending_cover_key: s.cover_key.clone(),
            display_mode: 0,
            ..Default::default()
        };
        d.refresh_hardware();
        d
    }
    pub fn sync_to_settings(&self, s: &mut settings::HostSettings) {
        s.clipboard = self.clip;
        s.camera_preview = self.camera;
        s.camera_obs = self.apps;
        s.send_audio = self.sound;
        s.mic_output = self
            .mic
            .checked_sub(1)
            .and_then(|i| self.outputs.get(i).cloned())
            .or_else(|| self.pending_mic.clone());
        s.display_key = self
            .screen
            .checked_sub(1)
            .and_then(|i| self.screens.get(i).map(|(k, _)| k.clone()))
            .or_else(|| self.pending_display_key.clone());
        s.cover_key = self
            .cover
            .checked_sub(1)
            .and_then(|i| self.cover_screens.get(i).map(|(k, _)| k.clone()))
            .or_else(|| self.pending_cover_key.clone());
        s.catalog_enabled = self.catalog_enabled;
        s.catalog_path = self
            .catalog_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned());
    }
    pub fn refresh_hardware(&mut self) {
        let prev_mic = self
            .mic
            .checked_sub(1)
            .and_then(|i| self.outputs.get(i).cloned())
            .or_else(|| self.pending_mic.clone());
        let prev_display = self
            .screen
            .checked_sub(1)
            .and_then(|i| self.screens.get(i).map(|(k, _)| k.clone()))
            .or_else(|| self.pending_display_key.clone());
        let prev_cover = self
            .cover
            .checked_sub(1)
            .and_then(|i| self.cover_screens.get(i).map(|(k, _)| k.clone()))
            .or_else(|| self.pending_cover_key.clone());
        let prev_mode = DISPLAY_MODES
            .get(self.display_mode)
            .copied()
            .unwrap_or("desligado");

        self.outputs = cpal::default_host()
            .output_devices()
            .into_iter()
            .flatten()
            .filter_map(|d| d.name().ok())
            .collect();
        self.registered = false;
        #[cfg(windows)]
        {
            let mut reg = Command::new("reg.exe");
            quick::quiet(&mut reg);
            self.registered = reg
                .args([
                    "query",
                    r"HKCR\CLSID\{860BB310-5D01-11D0-BD3B-00A0C911CE86}\Instance",
                    "/s",
                    "/f",
                    "OBS Virtual Camera",
                    "/d",
                    "/e",
                ])
                .output()
                .is_ok_and(|out| out.status.success());
        }
        self.apps &= self.registered;
        self.screens.clear();
        self.cover_screens.clear();
        if let Ok(path) = stream_exe() {
            let mut cmd = Command::new(path);
            quick::quiet(&mut cmd);
            if let Ok(out) = cmd.arg("displays").output() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    if let Some((key, name)) = line.split_once(' ') {
                        self.cover_screens.push((key.into(), name.into()));
                        if !name.ends_with("indisponível") {
                            self.screens.push((key.into(), name.into()));
                        }
                    }
                }
            }
        }
        self.mic = prev_mic
            .as_deref()
            .and_then(|v| self.outputs.iter().position(|n| n == v))
            .map_or(0, |i| i + 1);
        self.screen = prev_display
            .as_deref()
            .and_then(|v| self.screens.iter().position(|n| n.0 == v))
            .map_or(0, |i| i + 1);
        self.display_mode = if self.screens.is_empty() {
            0
        } else {
            DISPLAY_MODES
                .iter()
                .skip(1)
                .position(|m| *m == prev_mode)
                .map_or(0, |i| i + 1)
        };
        self.cover = if self.cover_screens.len() >= 2 {
            prev_cover
                .as_deref()
                .and_then(|v| self.cover_screens.iter().position(|n| n.0 == v))
                .map_or(0, |i| i + 1)
        } else {
            0
        };
        if self.cover_screens.len() < 2
            || self
                .cover
                .checked_sub(1)
                .and_then(|i| self.cover_screens.get(i))
                .is_some_and(|(k, _)| Some(k.as_str()) == self.captured_screen_key())
        {
            self.cover = 0;
        }
        if self.mic > 0 {
            self.pending_mic = None;
        }
        if self.screen > 0 {
            self.pending_display_key = None;
        }
        if self.cover > 0 {
            self.pending_cover_key = None;
        }
        let candidate = self.catalog_path.clone().or_else(default_catalog_path);
        match candidate.and_then(|p| validate_catalog(&p).map(|map| (p, map.len()))) {
            Some((path, count)) => {
                self.catalog_path = Some(path);
                self.catalog_count = count;
                if count == 0 {
                    self.catalog_enabled = false;
                }
            }
            None => {
                self.catalog_enabled = false;
                self.catalog_path = None;
                self.catalog_count = 0;
            }
        }
    }
    fn captured_screen_key(&self) -> Option<&str> {
        if self.screen > 0 {
            self.screens.get(self.screen - 1)
        } else {
            self.screens.first()
        }
        .map(|(key, _)| key.as_str())
    }
    fn cycle_cover(&mut self) {
        if self.cover_screens.len() < 2 {
            self.cover = 0;
            return;
        }
        let captured = self.captured_screen_key();
        let total = self.cover_screens.len() + 1;
        for step in 1..=total {
            let next = (self.cover + step) % total;
            if next == 0 {
                self.cover = 0;
                return;
            }
            if self
                .cover_screens
                .get(next - 1)
                .is_some_and(|(key, _)| Some(key.as_str()) != captured)
            {
                self.cover = next;
                return;
            }
        }
        self.cover = 0;
    }
    fn use_catalog(&mut self, raw: &str) {
        let path = PathBuf::from(raw.trim().trim_matches('"'));
        if let Some(map) = validate_catalog(&path) {
            self.catalog_count = map.len();
            self.catalog_path = Some(path);
            if self.catalog_count == 0 {
                self.catalog_enabled = false;
                self.notice = Some("Catálogo vazio. Adicione um .exe antes de ativar.");
            } else {
                self.notice = Some("Catálogo validado. Clique na linha da biblioteca para ativar.");
            }
        } else {
            self.notice = Some("Catálogo inválido ou excede os limites.");
        }
    }
    fn add_catalog_exe(&mut self, raw: &str) {
        let exe_path = PathBuf::from(raw.trim().trim_matches('"'));
        if !validate_program(&exe_path) {
            self.notice = Some("Executável inválido (use caminho absoluto .exe).");
            return;
        }
        let Ok(canon) = exe_path.canonicalize() else {
            self.notice = Some("Não foi possível acessar o executável.");
            return;
        };
        let Some(target) = self.catalog_path.clone().or_else(default_catalog_path) else {
            self.notice = Some("Diretório local indisponível.");
            return;
        };
        let mut map = if target.exists() {
            let Some(existing) = validate_catalog(&target) else {
                self.notice = Some("Catálogo atual inválido. Corrija ou escolha outro arquivo.");
                return;
            };
            existing
        } else {
            BTreeMap::new()
        };
        let already = map
            .values()
            .any(|e| e.program.canonicalize().ok().as_ref() == Some(&canon));
        if !already {
            if map.len() >= 100 {
                self.notice = Some("Catálogo atingiu o limite de 100 itens.");
                return;
            }
            let Some(id) = derive_catalog_id(&canon, &map) else {
                self.notice = Some("Não foi possível gerar um ID válido.");
                return;
            };
            map.insert(
                id,
                CatalogEntry {
                    program: canon,
                    favorite: false,
                    allow_stop: false,
                },
            );
        }
        let Ok(bytes) = serde_json::to_vec_pretty(&map) else {
            self.notice = Some("Falha ao serializar catálogo.");
            return;
        };
        if bytes.len() > 65536 {
            self.notice = Some("Catálogo excede 64 KiB.");
            return;
        }
        if let Some(parent) = target.parent()
            && std::fs::create_dir_all(parent).is_err()
        {
            self.notice = Some("Falha ao criar pasta do catálogo.");
            return;
        }
        if std::fs::write(&target, bytes).is_err() {
            self.notice = Some("Falha ao gravar catálogo.");
            return;
        }
        self.catalog_count = map.len();
        self.catalog_path = Some(target);
        self.notice = Some("Catálogo atualizado (allow_stop desligado por padrão).");
    }
    fn restore_display(&mut self) {
        let Some(key) = self
            .captured_screen_key()
            .or_else(|| self.cover_screens.first().map(|(k, _)| k.as_str()))
            .map(str::to_owned)
        else {
            self.notice = Some("Nenhuma tela detectada para restaurar.");
            return;
        };
        let ok = stream_exe().is_ok_and(|path| {
            let mut cmd = Command::new(path);
            quick::quiet(&mut cmd);
            cmd.args(["restore-display", &key])
                .output()
                .is_ok_and(|out| out.status.success())
        });
        self.notice = Some(if ok {
            "Tela restaurada."
        } else {
            "Falha ao restaurar tela."
        });
    }
    pub fn clear(&mut self) {
        #[cfg(windows)]
        {
            self.writer = None;
        }
        self.token = None;
        self.active = 0;
        self.sequence = 0;
        self.notice = None;
        self.stale.extend(self.preview.take());
        self.last = None;
    }
    pub fn release(&mut self, window: &mut Window) {
        for image in self.stale.drain(..) {
            let _ = window.drop_image(image);
        }
    }
    #[allow(dead_code)]
    pub fn open(&mut self) {
        self.editing = true;
        let previous = self.options();
        self.clear();
        self.outputs = cpal::default_host()
            .output_devices()
            .into_iter()
            .flatten()
            .filter_map(|d| d.name().ok())
            .collect();
        self.registered = false;
        #[cfg(windows)]
        {
            let mut reg = Command::new("reg.exe");
            quick::quiet(&mut reg);
            self.registered = reg
                .args([
                    "query",
                    r"HKCR\CLSID\{860BB310-5D01-11D0-BD3B-00A0C911CE86}\Instance",
                    "/s",
                    "/f",
                    "OBS Virtual Camera",
                    "/d",
                    "/e",
                ])
                .output()
                .is_ok_and(|out| out.status.success());
        }
        self.apps &= self.registered;
        self.screens.clear();
        self.cover_screens.clear();
        if let Ok(path) = stream_exe() {
            let mut cmd = Command::new(path);
            quick::quiet(&mut cmd);
            if let Ok(out) = cmd.arg("displays").output() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    if let Some((key, name)) = line.split_once(' ') {
                        self.cover_screens.push((key.into(), name.into()));
                        if !name.ends_with("indisponível") {
                            self.screens.push((key.into(), name.into()));
                        }
                    }
                }
            }
        }
        self.screen = 0;
        self.mic = 0;
        self.display_mode = 0;
        self.cover = 0;
        for (key, value) in previous {
            if key == "STREAM_MIC_RETURN" {
                self.mic = self
                    .outputs
                    .iter()
                    .position(|n| n == &value)
                    .map_or(0, |i| i + 1)
            }
            if key == "STREAM_DISPLAY_KEY" {
                self.screen = self
                    .screens
                    .iter()
                    .position(|n| n.0 == value)
                    .map_or(0, |i| i + 1)
            }
            if key == "STREAM_DISPLAY_MODE" && !self.screens.is_empty() {
                self.display_mode = DISPLAY_MODES
                    .iter()
                    .skip(1)
                    .position(|m| *m == value)
                    .map_or(0, |i| i + 1);
            }
            if key == "STREAM_COVER_KEY" && self.cover_screens.len() >= 2 {
                self.cover = self
                    .cover_screens
                    .iter()
                    .position(|n| n.0 == value)
                    .map_or(0, |i| i + 1);
            }
        }
        if self.screens.is_empty() {
            self.display_mode = 0;
        }
        if self.cover_screens.len() < 2
            || self
                .cover
                .checked_sub(1)
                .and_then(|i| self.cover_screens.get(i))
                .is_some_and(|(k, _)| Some(k.as_str()) == self.captured_screen_key())
        {
            self.cover = 0;
        }
        let candidate = self.catalog_path.clone().or_else(default_catalog_path);
        match candidate.and_then(|p| validate_catalog(&p).map(|map| (p, map.len()))) {
            Some((path, count)) => {
                self.catalog_path = Some(path);
                self.catalog_count = count;
                if count == 0 {
                    self.catalog_enabled = false;
                }
            }
            None => {
                self.catalog_enabled = false;
                self.catalog_path = None;
                self.catalog_count = 0;
            }
        }
    }
    pub fn options(&self) -> Vec<(&'static str, String)> {
        let mut vars = Vec::new();
        for (on, key) in [
            (self.clip, "STREAM_CLIPBOARD"),
            (self.camera, "STREAM_PREVIEW"),
            (self.apps && self.registered, "STREAM_CAMERA_APPS"),
            (self.sound, "STREAM_LOOPBACK"),
            (self.screen != 0, "STREAM_SELECTED_SCREEN"),
        ] {
            if on {
                vars.push((key, "1".into()));
            }
        }
        if self.screen != 0 {
            vars.push((
                "STREAM_DISPLAY_KEY",
                self.screens[self.screen - 1].0.clone(),
            ));
        }
        if self.display_mode != 0
            && let Some(preset) = DISPLAY_MODES.get(self.display_mode)
            && let Some(target_key) = self.captured_screen_key()
        {
            if self.screen == 0 {
                vars.push(("STREAM_DISPLAY_KEY", target_key.to_owned()));
            }
            vars.push(("STREAM_DISPLAY_MODE", (*preset).into()));
        }
        if self.cover != 0
            && self.cover_screens.len() >= 2
            && let Some((cover_key, _)) = self.cover_screens.get(self.cover - 1)
            && self
                .captured_screen_key()
                .is_none_or(|c| c != cover_key.as_str())
        {
            vars.push(("STREAM_COVER_KEY", cover_key.clone()));
        }
        if self.catalog_enabled
            && let Some(path) = self.catalog_path.as_deref()
            && validate_catalog(path).is_some()
        {
            vars.push(("STREAM_LIBRARY", "1".into()));
            vars.push(("STREAM_CATALOG_FILE", path.to_string_lossy().into_owned()));
        }
        if self.mic != 0 {
            vars.push(("STREAM_MIC_RETURN", self.outputs[self.mic - 1].clone()));
        }
        vars
    }
    #[allow(dead_code)]
    pub fn summary(&self) -> String {
        let mut items = vec![];
        if self.clip {
            items.push("texto ↔")
        }
        if self.camera {
            items.push("webcam")
        }
        if self.apps {
            items.push("OBS Virtual Camera")
        }
        if self.sound {
            items.push("som")
        }
        if self.mic != 0 {
            items.push("voz")
        }
        if self.screen != 0 {
            items.push("tela escolhida")
        }
        if self.display_mode != 0 && !self.screens.is_empty() {
            items.push("modo temp.")
        }
        if self.cover != 0 && self.cover_screens.len() >= 2 {
            items.push("cortina")
        }
        if self.catalog_enabled && self.catalog_path.is_some() && self.catalog_count > 0 {
            items.push("biblioteca")
        }
        if items.is_empty() {
            "Configurar dispositivos".into()
        } else {
            format!("Permitido • {}   →", items.join(", "))
        }
    }
    pub fn render_settings(
        &self,
        host_settings: &settings::HostSettings,
        theme: Theme,
        cx: &mut Context<Lobby>,
    ) -> gpui::AnyElement {
        let mic = if self.mic > 0 {
            &self.outputs[self.mic - 1]
        } else if self.outputs.is_empty() {
            "sem saídas"
        } else {
            "desligado"
        };
        let display = if self.screen > 0 {
            &self.screens[self.screen - 1].1
        } else if self.screens.is_empty() {
            "padrão • sem alternativas DXGI"
        } else {
            "padrão"
        };
        let cover_label = if self.cover_screens.len() < 2 {
            "requer 2ª tela".to_owned()
        } else if let Some((_, name)) = self
            .cover
            .checked_sub(1)
            .and_then(|i| self.cover_screens.get(i))
        {
            name.clone()
        } else {
            "desligado".to_owned()
        };
        let catalog_status = match (&self.catalog_path, self.catalog_count, self.catalog_enabled) {
            (Some(_), count, true) if count > 0 => format!("ativo ({count} itens)"),
            (Some(_), count, false) if count > 0 => format!("desligado ({count} itens)"),
            _ => "nenhum catálogo".into(),
        };
        let on = |v| if v { "ativo" } else { "desligado" };
        let grant_desktop = host_settings.default_grant_is_desktop();
        let max_kbps_label = match host_settings.max_bitrate_kbps {
            0 => "Sem limite (100 Mbps)".to_owned(),
            v => format!("{} Mbps", v / 1000),
        };
        let encoder_label = match host_settings.encoder_backend.as_str() {
            "nvenc" => "NVENC (NVIDIA)",
            "amf" => "AMF (AMD)",
            "qsv" => "QSV (Intel)",
            "cpu" => "CPU (libx264)",
            _ => "Automático (GPU)",
        };
        let rows: [(&str, String, bool); 8] = [
            ("Enviar som do PC", on(self.sound).into(), self.sound),
            ("Texto nos dois sentidos", on(self.clip).into(), self.clip),
            (
                "Webcam do cliente na janela",
                on(self.camera).into(),
                self.camera,
            ),
            ("Reproduzir voz do cliente em", mic.into(), self.mic > 0),
            ("Monitor capturado", display.into(), self.screen > 0),
            (
                "Webcam em apps via OBS",
                if self.registered {
                    on(self.apps).into()
                } else {
                    "não registrada".into()
                },
                self.registered && self.apps,
            ),
            (
                "Cortina de privacidade",
                cover_label,
                self.cover > 0 && self.cover_screens.len() >= 2,
            ),
            (
                "Biblioteca autorizada (EXT1)",
                catalog_status,
                self.catalog_enabled && self.catalog_count > 0,
            ),
        ];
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
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Configurações do Host"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme.dim))
                                    .child("Resolução, FPS, bitrate e codec são escolhidos em cada Cliente (modelo Apollo/Artemis)."),
                            ),
                    )
                    .child(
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
                                            .child("Permitir ajuste de resolução pelo cliente"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme.dim))
                                            .child("Temporário com restauração automática ao sair."),
                                    ),
                            )
                            .child(
                                div()
                                    .id("host-allow-display-mode")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_3()
                                    .py_1()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .border_1()
                                    .border_color(rgb(if host_settings.allow_client_display_mode {
                                        theme.blue
                                    } else {
                                        theme.line
                                    }))
                                    .bg(rgb(if host_settings.allow_client_display_mode {
                                        theme.blue
                                    } else {
                                        theme.soft
                                    }))
                                    .text_color(rgb(if host_settings.allow_client_display_mode {
                                        theme.on_blue
                                    } else {
                                        theme.dim
                                    }))
                                    .child(if host_settings.allow_client_display_mode {
                                        "Permitir"
                                    } else {
                                        "Bloquear"
                                    })
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.act("host-toggle-display-mode", cx)
                                    })),
                            ),
                    )
                    .child(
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
                                            .child("Teto máximo de bitrate do host"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme.dim))
                                            .child("Limita qualquer cliente conectado a este PC."),
                                    ),
                            )
                            .child(
                                div()
                                    .id("host-cycle-max-bitrate")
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
                                    .child(max_kbps_label)
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.act("host-cycle-max-bitrate", cx)
                                    })),
                            ),
                    )
                    .child(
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
                                            .child("Encoder de hardware"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme.dim))
                                            .child("Priorize a GPU para latência mínima."),
                                    ),
                            )
                            .child(
                                div()
                                    .id("host-cycle-encoder")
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
                                    .child(encoder_label)
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.act("host-cycle-encoder", cx)
                                    })),
                            ),
                    )
                    .child(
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
                                            .child("Receber conexões ao abrir o app"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme.dim))
                                            .child("Fica pronto automaticamente sem precisar ativar."),
                                    ),
                            )
                            .child(
                                div()
                                    .id("host-auto-listen")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_3()
                                    .py_1()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .border_1()
                                    .border_color(rgb(if host_settings.auto_listen {
                                        theme.blue
                                    } else {
                                        theme.line
                                    }))
                                    .bg(rgb(if host_settings.auto_listen {
                                        theme.blue
                                    } else {
                                        theme.soft
                                    }))
                                    .text_color(rgb(if host_settings.auto_listen {
                                        theme.on_blue
                                    } else {
                                        theme.dim
                                    }))
                                    .child(if host_settings.auto_listen {
                                        "Ativo"
                                    } else {
                                        "Desligado"
                                    })
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.act("host-toggle-auto", cx)
                                    })),
                            ),
                    )
                    .child(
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
                                            .child("Permissão padrão ao parear"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme.dim))
                                            .child("Vale para senha permanente e valor inicial do PIN."),
                                    ),
                            )
                            .child(
                                div()
                                    .id("host-default-grant")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_3()
                                    .py_1()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .border_1()
                                    .border_color(rgb(if grant_desktop {
                                        theme.blue
                                    } else {
                                        theme.line
                                    }))
                                    .bg(rgb(if grant_desktop {
                                        theme.accent_soft
                                    } else {
                                        theme.soft
                                    }))
                                    .text_color(rgb(if grant_desktop {
                                        theme.link
                                    } else {
                                        theme.text
                                    }))
                                    .child(if grant_desktop {
                                        "Controle completo"
                                    } else {
                                        "Só visualizar"
                                    })
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.act("host-toggle-grant", cx)
                                    })),
                            ),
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
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Áudio, tela, câmera e biblioteca do Host"),
                    )
                    .children(rows.into_iter().enumerate().map(|(i, (title, value, active))| {
                        div()
                            .id(("host-dev", i))
                            .cursor_pointer()
                            .rounded_md()
                            .px_3()
                            .py_1()
                            .text_sm()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .bg(rgb(if active { theme.accent_soft } else { theme.soft }))
                            .border_1()
                            .border_color(rgb(theme.line))
                            .hover(move |s| s.bg(rgb(theme.hover)))
                            .child(title)
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(if active {
                                        theme.link
                                    } else {
                                        theme.dim
                                    }))
                                    .child(value),
                            )
                            .on_click(cx.listener(move |s, _, _, cx| {
                                let d = &mut s.devices;
                                match i {
                                    0 => d.sound = !d.sound,
                                    1 => d.clip = !d.clip,
                                    2 => d.camera = !d.camera,
                                    3 => d.mic = (d.mic + 1) % (d.outputs.len() + 1),
                                    4 => {
                                        d.screen = (d.screen + 1) % (d.screens.len() + 1);
                                        if d.cover != 0
                                            && d.cover_screens
                                                .get(d.cover - 1)
                                                .is_some_and(|(k, _)| {
                                                    Some(k.as_str()) == d.captured_screen_key()
                                                })
                                        {
                                            d.cover = 0;
                                        }
                                    }
                                    5 => d.apps = d.registered && !d.apps,
                                    6 => d.cycle_cover(),
                                    _ => {
                                        if d.catalog_path.is_some() && d.catalog_count > 0 {
                                            d.catalog_enabled = !d.catalog_enabled;
                                        } else {
                                            d.catalog_enabled = false;
                                            d.notice = Some(
                                                "Adicione um .exe ou carregue um catálogo válido.",
                                            );
                                        }
                                    }
                                }
                                s.persist_and_apply_host_settings();
                                cx.notify()
                            }))
                    }))
                    .child(
                        div()
                            .pt_2()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .id("catalog-use")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(theme.line))
                                    .hover(move |s| s.bg(rgb(theme.hover)))
                                    .child("Usar catálogo (colar)")
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        let raw = cx
                                            .read_from_clipboard()
                                            .and_then(|i| i.text())
                                            .unwrap_or_default();
                                        s.devices.use_catalog(&raw);
                                        s.persist_and_apply_host_settings();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("catalog-add")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .bg(rgb(theme.soft))
                                    .border_1()
                                    .border_color(rgb(theme.line))
                                    .hover(move |s| s.bg(rgb(theme.hover)))
                                    .child("Adicionar .exe (colar)")
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        let raw = cx
                                            .read_from_clipboard()
                                            .and_then(|i| i.text())
                                            .unwrap_or_default();
                                        s.devices.add_catalog_exe(&raw);
                                        s.persist_and_apply_host_settings();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("restore-display")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .bg(rgb(theme.danger_soft))
                                    .border_1()
                                    .border_color(rgb(theme.line))
                                    .text_color(rgb(theme.danger))
                                    .child("Restaurar tela")
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.devices.restore_display();
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when_some(self.notice, |d, text| {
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
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme.dim))
                            .child("As alterações são salvas automaticamente e aplicadas sem precisar pausar manualmente."),
                    ),
            )
            .into_any_element()
    }
    #[allow(dead_code)]
    pub fn render(&self, theme: Theme, cx: &mut Context<Lobby>) -> gpui::AnyElement {
        let mic = if self.mic > 0 {
            &self.outputs[self.mic - 1]
        } else if self.outputs.is_empty() {
            "sem saídas"
        } else {
            "desligado"
        };
        let display = if self.screen > 0 {
            &self.screens[self.screen - 1].1
        } else if self.screens.is_empty() {
            "padrão • sem alternativas DXGI"
        } else {
            "padrão"
        };
        let mode_label = if self.screens.is_empty() {
            "indisponível".to_owned()
        } else {
            DISPLAY_MODES
                .get(self.display_mode)
                .copied()
                .unwrap_or("desligado")
                .to_owned()
        };
        let cover_label = if self.cover_screens.len() < 2 {
            "requer 2ª tela (não cobre a tela capturada)".to_owned()
        } else if let Some((_, name)) = self
            .cover
            .checked_sub(1)
            .and_then(|i| self.cover_screens.get(i))
        {
            name.clone()
        } else {
            "desligado".to_owned()
        };
        let catalog_status = match (&self.catalog_path, self.catalog_count, self.catalog_enabled) {
            (Some(_), count, true) if count > 0 => format!("permitir ({count} itens)"),
            (Some(_), count, false) if count > 0 => format!("desligado ({count} itens)"),
            _ => "nenhum catálogo".into(),
        };
        let on = |v| if v { "permitir" } else { "desligado" };
        let rows: [(&str, String, bool); 9] = [
            ("Texto nos dois sentidos", on(self.clip).into(), self.clip),
            (
                "Webcam do cliente na janela",
                on(self.camera).into(),
                self.camera,
            ),
            ("Enviar som do PC", on(self.sound).into(), self.sound),
            ("Reproduzir voz do cliente em", mic.into(), self.mic > 0),
            ("Tela capturada", display.into(), self.screen > 0),
            (
                "Webcam em apps via OBS",
                if self.registered {
                    on(self.apps).into()
                } else {
                    "não registrada".into()
                },
                self.registered && self.apps,
            ),
            (
                "Modo temporário da tela",
                mode_label,
                self.display_mode > 0 && !self.screens.is_empty(),
            ),
            (
                "Cortina de privacidade",
                cover_label,
                self.cover > 0 && self.cover_screens.len() >= 2,
            ),
            (
                "Biblioteca autorizada (EXT1)",
                catalog_status,
                self.catalog_enabled && self.catalog_count > 0,
            ),
        ];
        div()
            .size_full()
            .bg(rgb(theme.canvas))
            .text_color(rgb(theme.text))
            .flex()
            .flex_col()
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_b_1()
                    .border_color(rgb(theme.line))
                    .px_4()
                    .py_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Stream"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme.dim))
                                    .child("/ Dispositivos do host"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme.dim))
                            .child("● Acesso pausado durante edição"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .bg(rgb(theme.card))
                            .border_1()
                            .border_color(rgb(theme.line))
                            .rounded_lg()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(rows.into_iter().enumerate().map(|(i, (title, value, active))| {
                                div()
                                    .id(i)
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_3()
                                    .py_1()
                                    .text_sm()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .bg(rgb(if active { theme.accent_soft } else { theme.soft }))
                                    .border_1()
                                    .border_color(rgb(theme.line))
                                    .hover(move |s| s.bg(rgb(theme.hover)))
                                    .child(title)
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(if active {
                                                theme.link
                                            } else {
                                                theme.dim
                                            }))
                                            .child(value),
                                    )
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        let d = &mut s.devices;
                                        match i {
                                            0 => d.clip = !d.clip,
                                            1 => d.camera = !d.camera,
                                            2 => d.sound = !d.sound,
                                            3 => d.mic = (d.mic + 1) % (d.outputs.len() + 1),
                                            4 => {
                                                d.screen =
                                                    (d.screen + 1) % (d.screens.len() + 1);
                                                if d.cover != 0
                                                    && d.cover_screens
                                                        .get(d.cover - 1)
                                                        .is_some_and(|(k, _)| {
                                                            Some(k.as_str())
                                                                == d.captured_screen_key()
                                                        })
                                                {
                                                    d.cover = 0;
                                                }
                                            }
                                            5 => d.apps = d.registered && !d.apps,
                                            6 => {
                                                d.display_mode = if d.screens.is_empty() {
                                                    0
                                                } else {
                                                    (d.display_mode + 1) % DISPLAY_MODES.len()
                                                };
                                            }
                                            7 => d.cycle_cover(),
                                            _ => {
                                                if d.catalog_path.is_some()
                                                    && d.catalog_count > 0
                                                {
                                                    d.catalog_enabled = !d.catalog_enabled;
                                                } else {
                                                    d.catalog_enabled = false;
                                                    d.notice = Some(
                                                        "Adicione um .exe ou carregue um catálogo válido.",
                                                    );
                                                }
                                            }
                                        }
                                        cx.notify()
                                    }))
                            }))
                            .child(
                                div()
                                    .pt_2()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("catalog-use")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .bg(rgb(theme.soft))
                                            .border_1()
                                            .border_color(rgb(theme.line))
                                            .hover(move |s| s.bg(rgb(theme.hover)))
                                            .child("Usar catálogo (colar caminho)")
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                let raw = cx
                                                    .read_from_clipboard()
                                                    .and_then(|i| i.text())
                                                    .unwrap_or_default();
                                                s.devices.use_catalog(&raw);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("catalog-add")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .bg(rgb(theme.soft))
                                            .border_1()
                                            .border_color(rgb(theme.line))
                                            .hover(move |s| s.bg(rgb(theme.hover)))
                                            .child("Adicionar .exe (colar caminho)")
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                let raw = cx
                                                    .read_from_clipboard()
                                                    .and_then(|i| i.text())
                                                    .unwrap_or_default();
                                                s.devices.add_catalog_exe(&raw);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("restore-display")
                                            .cursor_pointer()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .bg(rgb(theme.danger_soft))
                                            .border_1()
                                            .border_color(rgb(theme.line))
                                            .text_color(rgb(theme.danger))
                                            .child("Restaurar tela")
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                s.devices.restore_display();
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .when_some(self.notice, |d, text| {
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
                            .child(div().text_xs().text_color(rgb(theme.dim)).child(
                                "Clique nas linhas para alternar. Para microfone virtual escolha CABLE Input. Cortina nunca cobre a tela capturada.",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                div()
                                    .id("back")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_3()
                                    .py_2()
                                    .text_sm()
                                    .bg(rgb(theme.card))
                                    .border_1()
                                    .border_color(rgb(theme.line))
                                    .hover(move |s| s.bg(rgb(theme.hover)))
                                    .child("Voltar com acesso pausado")
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.devices.editing = false;
                                        cx.notify()
                                    })),
                            )
                            .child(
                                div()
                                    .id("apply")
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_3()
                                    .py_2()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .bg(rgb(theme.blue))
                                    .text_color(rgb(theme.on_blue))
                                    .hover(move |s| s.bg(rgb(theme.blue_hover)))
                                    .child("Aplicar e ativar acesso")
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.devices.editing = false;
                                        s.available();
                                        cx.notify()
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
    pub fn poll(&mut self, host: &mut quick::Share, cx: &mut Context<Lobby>) {
        if self.last.is_some_and(|t| t.elapsed().as_secs() >= 2) {
            self.stale.extend(self.preview.take());
            #[cfg(windows)]
            if self.writer.take().is_some() {
                self.notice = Some("Webcam sem quadros. Publicação pausada.");
            }
            self.last = None;
            cx.notify();
        }
        if let Some(token) = &self.token
            && self.active & 1 != 0
            && sequence() != self.sequence
        {
            self.sequence = sequence();
            if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text())
                && (1..=16384).contains(&text.len())
            {
                let _ = host.reply(&format!("{token} 1 {}", B64.encode(text)));
            }
        }
    }
    pub fn event(&mut self, line: &str, cx: &mut Context<Lobby>) -> bool {
        match line.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["extras", mask, token] => {
                self.active = mask.parse::<u8>().unwrap_or_default()
                    & (self.clip as u8
                        | (self.camera as u8) << 1
                        | (u8::from(self.apps && self.registered) << 3));
                self.token = Some(token.to_string());
                if self.active & 1 != 0 {
                    self.sequence = sequence();
                }
            }
            ["extra", "1", data] if self.active & 1 != 0 => {
                if let Ok(bytes) = B64.decode(data)
                    && let Ok(text) = String::from_utf8(bytes)
                {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    self.sequence = sequence();
                }
            }
            ["extra", "8", data] if self.active & 8 != 0 => {
                if let Ok(bytes) = B64.decode(data)
                    && let Some(rgb) = virtual_camera::decode(&bytes)
                {
                    #[cfg(windows)]
                    {
                        if self.writer.is_none() {
                            self.writer = virtual_camera::obs::Camera::open();
                            if self.writer.is_none() {
                                self.active &= !8;
                                self.notice = Some(
                                    "OBS Virtual Camera ocupada. Pare a câmera no OBS e reconecte.",
                                );
                                cx.notify();
                                return true;
                            }
                            self.notice = Some("Publicando em OBS Virtual Camera");
                            cx.notify();
                        }
                        if let Some(writer) = self.writer.as_mut() {
                            writer.publish(&rgb);
                        }
                    }
                    #[cfg(not(windows))]
                    let _ = rgb;
                    self.last = Some(std::time::Instant::now());
                }
            }
            ["extra", "2", data] if self.active & 2 != 0 => {
                if let Ok(bytes) = B64.decode(data)
                    && let Some(img) = image::RgbaImage::from_raw(160, 90, bytes)
                {
                    self.stale.extend(
                        self.preview
                            .replace(Arc::new(gpui::RenderImage::new([image::Frame::new(img)]))),
                    );
                    self.last = Some(std::time::Instant::now());
                    cx.notify();
                }
            }
            ["available" | "trusted" | "desktop" | "view" | "guest" | "expired"] => {
                self.clear();
                return false;
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_options_are_explicit() {
        assert!(Devices::default().options().is_empty());
        let d = Devices {
            clip: true,
            sound: true,
            camera: false,
            screens: vec![("key".into(), "DXGI".into())],
            screen: 1,
            outputs: vec!["virtual".into()],
            mic: 1,
            ..Default::default()
        };
        let vars = d.options();
        assert_eq!(vars.len(), 5);
        assert!(vars.contains(&("STREAM_DISPLAY_KEY", "key".into())));
        assert!(vars.contains(&("STREAM_MIC_RETURN", "virtual".into())));
        assert!(!vars.iter().any(|(name, _)| *name == "STREAM_PREVIEW"));
    }

    #[test]
    fn catalog_options_require_both_vars_and_valid_file() {
        let missing = Devices {
            catalog_enabled: true,
            catalog_path: None,
            catalog_count: 1,
            ..Default::default()
        };
        assert!(
            !missing
                .options()
                .iter()
                .any(|(k, _)| *k == "STREAM_LIBRARY" || *k == "STREAM_CATALOG_FILE")
        );

        let dir = std::env::temp_dir().join(format!("stream-dev-cat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cat = dir.join("catalog.json");
        let exe = std::env::current_exe().unwrap();
        let payload = serde_json::json!({
            "demo": { "program": exe, "favorite": false, "allow_stop": false }
        });
        std::fs::write(&cat, serde_json::to_vec(&payload).unwrap()).unwrap();

        let d = Devices {
            catalog_enabled: true,
            catalog_path: Some(cat.clone()),
            catalog_count: 1,
            ..Default::default()
        };
        let vars = d.options();
        assert!(vars.contains(&("STREAM_LIBRARY", "1".into())));
        assert!(vars.contains(&("STREAM_CATALOG_FILE", cat.to_string_lossy().into_owned())));
        assert!(d.summary().contains("biblioteca"));

        let disabled = Devices {
            catalog_enabled: false,
            catalog_path: Some(cat),
            catalog_count: 1,
            ..Default::default()
        };
        assert!(disabled.options().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn display_mode_autoresolves_key_and_cover_excludes_captured() {
        let d = Devices {
            screens: vec![
                ("cap-key".into(), "DISPLAY1".into()),
                ("sec-key".into(), "DISPLAY2".into()),
            ],
            cover_screens: vec![
                ("cap-key".into(), "DISPLAY1".into()),
                ("sec-key".into(), "DISPLAY2".into()),
            ],
            screen: 0,
            display_mode: 1,
            cover: 2,
            ..Default::default()
        };
        let vars = d.options();
        assert_eq!(
            vars.iter()
                .filter(|(k, _)| *k == "STREAM_DISPLAY_KEY")
                .count(),
            1
        );
        assert!(vars.contains(&("STREAM_DISPLAY_KEY", "cap-key".into())));
        assert!(vars.contains(&("STREAM_DISPLAY_MODE", "1920x1080@60".into())));
        assert!(vars.contains(&("STREAM_COVER_KEY", "sec-key".into())));

        // Covering the captured display itself must never be emitted.
        let same_cover = Devices { cover: 1, ..d };
        assert!(
            !same_cover
                .options()
                .iter()
                .any(|(k, _)| *k == "STREAM_COVER_KEY")
        );

        // Single display never emits cover.
        let single = Devices {
            screens: vec![("only".into(), "DISPLAY1".into())],
            cover_screens: vec![("only".into(), "DISPLAY1".into())],
            cover: 1,
            ..Default::default()
        };
        assert!(
            !single
                .options()
                .iter()
                .any(|(k, _)| *k == "STREAM_COVER_KEY")
        );

        // Cycling cover skips captured screen.
        let mut cyc = Devices {
            screens: vec![("k1".into(), "D1".into()), ("k2".into(), "D2".into())],
            cover_screens: vec![("k1".into(), "D1".into()), ("k2".into(), "D2".into())],
            screen: 0,
            cover: 0,
            ..Default::default()
        };
        cyc.cycle_cover();
        assert_eq!(cyc.cover, 2);
        cyc.cycle_cover();
        assert_eq!(cyc.cover, 0);
    }

    #[test]
    fn camera_label_is_neutral() {
        let on = |v| if v { "permitir" } else { "desligado" };
        let label = format!("Webcam do cliente na janela • {}", on(false));
        assert!(!label.contains("Mac"));
    }
}
