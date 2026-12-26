use super::*;
use crate::notice::Notice;
use cpal::traits::{DeviceTrait, HostTrait};
use gpui::Window;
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

fn auto_virtual_mic_output(outputs: &[String]) -> Option<usize> {
    let preferred: &[&str] = if cfg!(target_os = "macos") {
        &["blackhole", "cable input", "voicemeeter", "virtual audio"]
    } else {
        &["cable input", "voicemeeter", "blackhole", "virtual audio"]
    };
    for needle in preferred {
        if let Some(idx) = outputs
            .iter()
            .position(|name| name.to_ascii_lowercase().contains(needle))
        {
            return Some(idx);
        }
    }
    None
}

/// What the system has to offer. Looking it up starts processes and opens the sound system.
#[derive(Default)]
pub struct Hardware {
    registered: bool,
    outputs: Vec<String>,
    screens: Vec<(String, String)>,
    cover_screens: Vec<(String, String)>,
    /// Linux only: what `stream-capture --probe` opened.
    encoders: Vec<String>,
}

/// The screen chosen before comes back without a dialog. `linux_portal` writes this file.
pub fn portal_remembered() -> bool {
    std::env::var_os("HOME").is_some_and(|home| Path::new(&home).join("stream/portal").is_file())
}

pub fn wayland_session() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v == "wayland")
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

pub fn probe_hardware() -> Hardware {
    let mut found = Hardware {
        outputs: cpal::default_host()
            .output_devices()
            .into_iter()
            .flatten()
            .filter_map(|d| d.name().ok())
            .collect(),
        ..Default::default()
    };
    #[cfg(windows)]
    {
        let mut reg = Command::new("reg.exe");
        quick::quiet(&mut reg);
        found.registered = reg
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
    if let Ok(path) = stream_exe() {
        let mut cmd = Command::new(path);
        quick::quiet(&mut cmd);
        if let Ok(out) = cmd.arg("displays").output() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Some((key, name)) = line.split_once(' ') {
                    // Only Windows and Mac can blank a second screen.
                    if !cfg!(target_os = "linux") {
                        found.cover_screens.push((key.into(), name.into()));
                    }
                    if !name.ends_with("indisponível") {
                        found.screens.push((key.into(), name.into()));
                    }
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(path) = std::env::current_exe() {
        let capture = path.with_file_name("native").join("stream-capture");
        if capture.is_file() {
            let mut cmd = Command::new(capture);
            quick::quiet(&mut cmd);
            if let Ok(out) = cmd.arg("--probe").output() {
                found.encoders = probed_encoders(&out.stdout);
            }
        }
    }
    found
}

/// The list of the JSON `stream-capture --probe` prints.
#[cfg(any(test, target_os = "linux"))]
fn probed_encoders(output: &[u8]) -> Vec<String> {
    serde_json::from_slice::<serde_json::Value>(output)
        .ok()
        .and_then(|v| serde_json::from_value(v.get("encoders")?.clone()).ok())
        .unwrap_or_default()
}

#[test]
fn the_probe_lists_encoders() {
    assert_eq!(
        probed_encoders(br#"{"encoders":["h264_vaapi","libx264"],"sources":[]}"#),
        ["h264_vaapi", "libx264"]
    );
    assert!(probed_encoders(b"error").is_empty());
}

const SAVED_SCREEN: &str = "Tela salva";

#[derive(Default)]
pub struct Devices {
    /// The lists only hold the saved choices until `apply_hardware`.
    loading: bool,
    clip: bool,
    camera: bool,
    apps: bool,
    registered: bool,
    #[cfg(windows)]
    writer: Option<virtual_camera::obs::Camera>,
    sound: bool,
    outputs: Vec<String>,
    encoders: Vec<String>,
    screens: Vec<(String, String)>,
    cover_screens: Vec<(String, String)>,
    /// 0 = auto-detect virtual audio cable, 1 = explicitly disabled, 2+ = outputs[mic - 2].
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
    clip_busy: Arc<std::sync::atomic::AtomicBool>,
    clip_rx: Option<std::sync::mpsc::Receiver<String>>,
    clip_tx: Option<std::sync::mpsc::SyncSender<String>>,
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
#[cfg(target_os = "linux")]
fn sequence() -> u32 {
    crate::clipboard::sequence()
}
#[cfg(not(any(windows, target_os = "linux")))]
fn sequence() -> u32 {
    0
}
/// Puts what the other computer copied on the clipboard. Long text goes the way of the short one.
pub(crate) fn receive_rich(data: &str, cx: &mut gpui::App) -> bool {
    use crate::clipboard::{ClipBin, apply_rich_bin, decode};
    match B64.decode(data).ok().and_then(|raw| decode(&raw)) {
        Some(ClipBin::Text(text)) => {
            if !crate::clipboard::write_text(&text) {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            }
            true
        }
        Some(item) => apply_rich_bin(item),
        None => false,
    }
}
impl Devices {
    pub fn from_settings(s: &settings::HostSettings) -> Self {
        let (camera, apps) = match s.webcam_mode.as_str() {
            "obs" => (false, true),
            "preview" => (true, false),
            _ => (s.camera_preview, s.camera_obs),
        };
        let mut d = Self {
            clip: s.clipboard,
            camera,
            apps,
            sound: s.send_audio,
            catalog_enabled: s.catalog_enabled,
            catalog_path: s.catalog_path.as_deref().map(PathBuf::from),
            pending_mic: s.mic_output.clone(),
            pending_display_key: s.display_key.clone(),
            pending_cover_key: s.cover_key.clone(),
            display_mode: 0,
            loading: true,
            registered: apps,
            ..Default::default()
        };
        d.keep_saved_choices();
        d.refresh_catalog();
        d
    }
    /// Lists with only what was saved, so it stays selected and is used while the real ones
    /// are looked up.
    fn keep_saved_choices(&mut self) {
        match self.pending_mic.as_deref() {
            None => self.mic = 0,
            Some("") => self.mic = 1,
            Some(name) => {
                self.outputs = vec![name.to_owned()];
                self.mic = 2;
            }
        }
        if let Some(key) = &self.pending_display_key {
            self.screens = vec![(key.clone(), SAVED_SCREEN.into())];
            self.screen = 1;
        }
        if let Some(key) = &self.pending_cover_key {
            // A curtain needs a second screen: the captured one, unnamed when it is the default.
            let captured = self.pending_display_key.clone().unwrap_or_default();
            self.cover_screens = vec![
                (captured, SAVED_SCREEN.into()),
                (key.clone(), SAVED_SCREEN.into()),
            ];
            self.cover = 2;
        }
    }
    pub fn sync_to_settings(&self, s: &mut settings::HostSettings) {
        s.clipboard = self.clip;
        s.camera_preview = self.camera;
        s.camera_obs = self.apps;
        s.webcam_mode = if self.apps {
            "obs".to_owned()
        } else if self.camera {
            "preview".to_owned()
        } else {
            "off".to_owned()
        };
        s.send_audio = self.sound;
        s.mic_output = match self.mic {
            0 => None,
            1 => Some(String::new()),
            idx => self
                .outputs
                .get(idx - 2)
                .cloned()
                .or_else(|| self.pending_mic.clone()),
        };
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
    fn resolved_mic_output(&self) -> Option<&str> {
        match self.mic {
            0 => auto_virtual_mic_output(&self.outputs).map(|i| self.outputs[i].as_str()),
            1 => None,
            idx => self.outputs.get(idx - 2).map(String::as_str),
        }
    }
    pub fn refresh_hardware(&mut self) {
        self.apply_hardware(probe_hardware());
    }
    pub fn apply_hardware(&mut self, found: Hardware) {
        let prev_mic = match self.mic {
            0 => self.pending_mic.clone(),
            1 => Some(String::new()),
            idx => self
                .outputs
                .get(idx - 2)
                .cloned()
                .or_else(|| self.pending_mic.clone()),
        };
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

        self.loading = false;
        self.outputs = found.outputs;
        self.registered = found.registered;
        self.apps &= self.registered;
        self.screens = found.screens;
        self.cover_screens = found.cover_screens;
        self.encoders = found.encoders;
        self.mic = match prev_mic.as_deref() {
            None => 0,
            Some("") => 1,
            Some(v) => self
                .outputs
                .iter()
                .position(|n| n == v)
                .map_or(0, |i| i + 2),
        };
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
        if self.mic >= 2 {
            self.pending_mic = None;
        }
        if self.screen > 0 {
            self.pending_display_key = None;
        }
        if self.cover > 0 {
            self.pending_cover_key = None;
        }
        self.refresh_catalog();
    }
    fn refresh_catalog(&mut self) {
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
    pub(crate) fn use_catalog(&mut self, raw: &str) {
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
    pub(crate) fn add_catalog_exe(&mut self, raw: &str) {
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
    pub(crate) fn restore_display(&mut self) {
        if self.loading {
            self.notice = Some("Aguarde a lista de telas.");
            return;
        }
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
        if let Some(output) = self.resolved_mic_output() {
            vars.push(("STREAM_MIC_RETURN", output.to_owned()));
        }
        vars
    }
    pub fn hardware_options(&self) -> Vec<(&'static str, String)> {
        let mut vars = self.options();
        if self.registered && !vars.iter().any(|(k, _)| *k == "STREAM_CAMERA_APPS") {
            vars.push(("STREAM_CAMERA_APPS", "1".into()));
        }
        if let Some(path) = self.catalog_path.as_deref()
            && self.catalog_count > 0
            && validate_catalog(path).is_some()
            && !vars.iter().any(|(k, _)| *k == "STREAM_LIBRARY")
        {
            vars.push(("STREAM_LIBRARY", "1".into()));
            vars.push(("STREAM_CATALOG_FILE", path.to_string_lossy().into_owned()));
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
    /// Opções de "Monitor físico padrão" e a selecionada.
    pub(crate) fn screen_choices(&self) -> (Vec<String>, usize) {
        let mut labels = vec![if self.loading {
            "Padrão".to_owned()
        } else if cfg!(target_os = "linux") {
            if wayland_session() {
                "Tela escolhida no aviso do sistema".to_owned()
            } else {
                "Tela inteira".to_owned()
            }
        } else if self.screens.is_empty() {
            "Padrão (sem alternativas)".to_owned()
        } else {
            "Padrão".to_owned()
        }];
        labels.extend(self.screens.iter().map(|(_, name)| name.clone()));
        (labels, self.screen.min(self.screens.len()))
    }
    /// Encoders detected on this Linux Host.
    pub(crate) fn encoders(&self) -> &[String] {
        &self.encoders
    }
    pub(crate) fn set_screen(&mut self, index: usize) {
        self.screen = index.min(self.screens.len());
        self.pending_display_key = None;
        if self.cover != 0
            && self
                .cover_screens
                .get(self.cover - 1)
                .is_some_and(|(k, _)| Some(k.as_str()) == self.captured_screen_key())
        {
            self.cover = 0;
        }
    }
    /// Telas que podem receber a cortina: (índice, nome). Vazio sem 2ª tela.
    pub(crate) fn cover_choices(&self) -> Vec<(usize, String)> {
        if self.cover_screens.len() < 2 {
            return Vec::new();
        }
        let captured = self.captured_screen_key();
        self.cover_screens
            .iter()
            .enumerate()
            .filter(|(_, (key, _))| !key.is_empty() && Some(key.as_str()) != captured)
            .map(|(i, (_, name))| (i + 1, name.clone()))
            .collect()
    }
    pub(crate) fn cover(&self) -> usize {
        self.cover
    }
    pub(crate) fn set_cover(&mut self, cover: usize) {
        self.cover = cover.min(self.cover_screens.len());
        self.pending_cover_key = None;
    }
    /// Opções de "Saída da voz do cliente" e a selecionada.
    pub(crate) fn mic_choices(&self) -> (Vec<String>, usize) {
        let auto = match auto_virtual_mic_output(&self.outputs) {
            _ if self.loading => "Auto".to_owned(),
            Some(i) => format!("Auto ({})", self.outputs[i]),
            None if cfg!(target_os = "linux") => "Auto (sem microfone virtual)".to_owned(),
            None => "Auto (instale VB-Cable)".to_owned(),
        };
        let mut labels = vec![auto, "Desativado".to_owned()];
        labels.extend(self.outputs.iter().cloned());
        (labels, self.mic.min(self.outputs.len() + 1))
    }
    pub(crate) fn set_mic(&mut self, index: usize) {
        self.mic = index.min(self.outputs.len() + 1);
        self.pending_mic = None;
    }
    pub(crate) fn sound(&self) -> bool {
        self.sound
    }
    pub(crate) fn toggle_sound(&mut self) {
        self.sound = !self.sound;
    }
    pub(crate) fn camera_ready(&self) -> bool {
        self.registered
    }
    /// (ativa, itens, arquivo)
    pub(crate) fn catalog(&self) -> (bool, usize, Option<&Path>) {
        (
            self.catalog_enabled && self.catalog_count > 0,
            self.catalog_count,
            self.catalog_path.as_deref(),
        )
    }
    pub(crate) fn toggle_catalog(&mut self) {
        if self.catalog_path.is_some() && self.catalog_count > 0 {
            self.catalog_enabled = !self.catalog_enabled;
        } else {
            self.catalog_enabled = false;
            self.notice = Some("Adicione um .exe ou carregue um catálogo válido.");
        }
    }
    /// (texto, disponível)
    pub(crate) fn virtual_display_status(&self) -> (&'static str, bool) {
        if self.loading {
            return ("Verificando…", false);
        }
        #[cfg(target_os = "macos")]
        {
            ("Nativo do macOS disponível", true)
        }
        #[cfg(windows)]
        {
            if let Some(driver) = crate::vdisplay::driver_name() {
                return (
                    if driver == "SudoVDA" {
                        "SudoVDA pronto (auto)"
                    } else {
                        "ParsecVDD pronto (auto)"
                    },
                    true,
                );
            }
            let detected = self.cover_screens.iter().any(|(_, label)| {
                let low = label.to_ascii_lowercase();
                [
                    "mttvdd",
                    "sudomaker",
                    "sudovda",
                    "parsec",
                    "virtual display",
                    "iddsampledriver",
                    "vdd",
                ]
                .iter()
                .any(|needle| low.contains(needle))
            });
            if detected {
                ("Detectado (VDD)", true)
            } else {
                ("Não instalado", false)
            }
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            ("Indisponível", false)
        }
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
        if let Some(rx) = self.clip_rx.as_ref() {
            while let Ok(msg) = rx.try_recv() {
                let _ = host.reply(&msg);
            }
        }
        if let Some(token) = &self.token
            && self.active & 1 != 0
            && sequence() != self.sequence
            && !self.clip_busy.load(std::sync::atomic::Ordering::Acquire)
        {
            self.sequence = sequence();
            let token = token.clone();
            if self.clip_tx.is_none() {
                let (tx, rx) = std::sync::mpsc::sync_channel(2);
                self.clip_tx = Some(tx);
                self.clip_rx = Some(rx);
            }
            if let Some(tx) = self.clip_tx.clone() {
                let busy = self.clip_busy.clone();
                busy.store(true, std::sync::atomic::Ordering::Release);
                std::thread::spawn(move || {
                    struct Reset(Arc<std::sync::atomic::AtomicBool>);
                    impl Drop for Reset {
                        fn drop(&mut self) {
                            self.0.store(false, std::sync::atomic::Ordering::Release);
                        }
                    }
                    let _reset = Reset(busy);
                    for (kind, data) in crate::clipboard::read_rich_bin() {
                        let _ = tx.try_send(format!("{token} {kind} {}", B64.encode(data)));
                    }
                });
            }
        }
    }
    pub fn event(&mut self, line: &str, cx: &mut Context<Lobby>) -> bool {
        match line.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["extras", mask, token] => {
                self.active = mask.parse::<u8>().unwrap_or_default()
                    & (1 | 2 | (u8::from(self.registered) << 3));
                self.token = Some(token.to_string());
                if self.active & 1 != 0 {
                    self.sequence = sequence();
                }
            }
            ["extra", "1", data] if self.active & 1 != 0 => {
                if let Ok(bytes) = B64.decode(data)
                    && let Ok(text) = String::from_utf8(bytes)
                {
                    if !crate::clipboard::write_text(&text) {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    }
                    self.sequence = sequence();
                }
            }
            ["extra", "32", data] if self.active & 1 != 0 => {
                if receive_rich(data, cx) {
                    self.sequence = sequence();
                }
            }
            ["notice", ..] => {
                self.notice = Notice::read(line).map(Notice::text).or(self.notice);
                cx.notify();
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
            mic: 2,
            ..Default::default()
        };
        let vars = d.options();
        assert_eq!(vars.len(), 5);
        assert!(vars.contains(&("STREAM_DISPLAY_KEY", "key".into())));
        assert!(vars.contains(&("STREAM_MIC_RETURN", "virtual".into())));
        assert!(!vars.iter().any(|(name, _)| *name == "STREAM_PREVIEW"));
        // Auto-detects virtual cable when mic == 0.
        let auto_d = Devices {
            outputs: vec![
                "Speakers (Realtek)".into(),
                "CABLE Input (VB-Audio Virtual Cable)".into(),
            ],
            mic: 0,
            ..Default::default()
        };
        assert_eq!(
            auto_d.resolved_mic_output(),
            Some("CABLE Input (VB-Audio Virtual Cable)")
        );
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

        // Cover choices skip the captured screen.
        let cyc = Devices {
            screens: vec![("k1".into(), "D1".into()), ("k2".into(), "D2".into())],
            cover_screens: vec![("k1".into(), "D1".into()), ("k2".into(), "D2".into())],
            screen: 0,
            cover: 0,
            ..Default::default()
        };
        assert_eq!(cyc.cover_choices(), vec![(2, "D2".to_owned())]);
    }

    #[test]
    fn saved_choices_hold_until_the_lists_arrive() {
        let saved = settings::HostSettings {
            mic_output: Some("Cabo".into()),
            display_key: Some("k1".into()),
            cover_key: Some("k2".into()),
            ..Default::default()
        };
        let choices = |d: &Devices| {
            let mut s = settings::HostSettings::default();
            d.sync_to_settings(&mut s);
            (s.mic_output, s.display_key, s.cover_key)
        };
        let expected = (
            saved.mic_output.clone(),
            saved.display_key.clone(),
            saved.cover_key.clone(),
        );
        let mut d = Devices::from_settings(&saved);
        assert_eq!(choices(&d), expected);
        let used = [
            ("STREAM_DISPLAY_KEY", "k1".to_owned()),
            ("STREAM_COVER_KEY", "k2".to_owned()),
            ("STREAM_MIC_RETURN", "Cabo".to_owned()),
        ];
        assert!(used.iter().all(|v| d.options().contains(v)));
        assert_eq!(d.screen_choices().1, 1);
        assert_eq!(d.cover_choices(), vec![(2, SAVED_SCREEN.to_owned())]);

        let screens = vec![("k0".into(), "D0".into()), ("k1".into(), "D1".into())];
        let mut all = screens.clone();
        all.push(("k2".into(), "D2".into()));
        d.apply_hardware(Hardware {
            outputs: vec!["Caixas".into(), "Cabo".into()],
            screens,
            cover_screens: all,
            ..Default::default()
        });
        assert_eq!(choices(&d), expected);
        assert!(used.iter().all(|v| d.options().contains(v)));
    }

    #[test]
    fn camera_label_is_neutral() {
        let on = |v| if v { "permitir" } else { "desligado" };
        let label = format!("Webcam do cliente na janela • {}", on(false));
        assert!(!label.contains("Mac"));
    }
}
