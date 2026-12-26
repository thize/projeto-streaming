use serde::{Deserialize, Serialize};
use std::path::PathBuf;

fn default_true() -> bool {
    true
}

fn default_resolution() -> String {
    "host_native".to_owned()
}

fn default_custom_width() -> u16 {
    1920
}

fn default_custom_height() -> u16 {
    1080
}

fn default_resolution_scale() -> u16 {
    100
}

fn default_fps() -> u16 {
    60
}

fn default_codec() -> String {
    "auto".to_owned()
}

fn default_display_target() -> String {
    "host".to_owned()
}

fn default_window_mode() -> String {
    "windowed".to_owned()
}

fn default_audio_channels() -> String {
    "stereo".to_owned()
}

fn default_webcam_mode() -> String {
    "off".to_owned()
}

fn default_pointer_mode() -> String {
    "auto".to_owned()
}

fn default_capture_system_shortcuts() -> String {
    "fullscreen".to_owned()
}

fn default_session_mode() -> String {
    "desktop".to_owned()
}

fn default_grant() -> String {
    "desktop".to_owned()
}

fn default_encoder_backend() -> String {
    "auto".to_owned()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ClientSettings {
    #[serde(default = "default_session_mode")]
    pub session_mode: String,
    #[serde(default = "default_resolution")]
    pub resolution: String,
    #[serde(default = "default_custom_width")]
    pub custom_width: u16,
    #[serde(default = "default_custom_height")]
    pub custom_height: u16,
    #[serde(default = "default_resolution_scale")]
    pub resolution_scale: u16,
    #[serde(default = "default_fps")]
    pub fps: u16,
    pub bitrate_kbps: u32,
    /// Keeps a manual bitrate even when the network cannot carry it.
    #[serde(default)]
    pub fixed_bitrate: bool,
    #[serde(default = "default_codec")]
    pub codec: String,
    #[serde(default)]
    pub display_target: String,
    /// With the virtual monitor, turns the other screens of the host off during the session.
    #[serde(default)]
    pub only_virtual: bool,
    #[serde(default)]
    pub window_mode: String,
    pub hdr: bool,
    #[serde(default)]
    pub yuv444: bool,
    pub vsync: bool,
    pub frame_pacing: bool,
    pub fullscreen: bool,
    #[serde(default = "default_audio_channels")]
    pub audio_channels: String,
    #[serde(default = "default_webcam_mode")]
    pub webcam_mode: String,
    pub match_host_display: bool,
    /// Older files have `mouse_mode`, with what the session mode picked and not a choice of the
    /// person. It is not read.
    #[serde(default = "default_pointer_mode")]
    pub pointer_mode: String,
    #[serde(default = "default_capture_system_shortcuts")]
    pub capture_system_shortcuts: String,
    #[serde(default = "default_true")]
    pub audio: bool,
    /// The host stays silent while this computer plays its sound.
    #[serde(default)]
    pub mute_host: bool,
    pub overlay: bool,
    pub microphone: bool,
    pub clipboard: bool,
    pub library: bool,
}

impl Default for ClientSettings {
    fn default() -> Self {
        Self {
            session_mode: default_session_mode(),
            resolution: default_resolution(),
            custom_width: default_custom_width(),
            custom_height: default_custom_height(),
            resolution_scale: default_resolution_scale(),
            fps: default_fps(),
            bitrate_kbps: 0,
            fixed_bitrate: false,
            codec: default_codec(),
            display_target: default_display_target(),
            only_virtual: false,
            window_mode: default_window_mode(),
            hdr: false,
            yuv444: false,
            vsync: false,
            frame_pacing: false,
            fullscreen: false,
            audio_channels: default_audio_channels(),
            webcam_mode: default_webcam_mode(),
            match_host_display: false,
            pointer_mode: default_pointer_mode(),
            capture_system_shortcuts: default_capture_system_shortcuts(),
            audio: true,
            mute_host: false,
            overlay: false,
            microphone: false,
            clipboard: false,
            library: false,
        }
    }
}

impl ClientSettings {
    /// Turns what the file has and the app does not know into the default.
    fn clean(&mut self) {
        if self.resolution == "native" {
            self.resolution = default_resolution();
        }
        if !matches!(
            self.resolution.as_str(),
            "host_native"
                | "client_native"
                | "client_safe"
                | "720p"
                | "1080p"
                | "1440p"
                | "2560x1080"
                | "3440x1440"
                | "4k"
                | "custom"
        ) {
            self.resolution = default_resolution();
        }
        self.custom_width = self.custom_width.clamp(640, 7680) & !1;
        self.custom_height = self.custom_height.clamp(360, 4320) & !1;
        self.resolution_scale = self.resolution_scale.clamp(50, 200);
        if !(10..=500).contains(&self.fps) {
            self.fps = default_fps();
        }
        if self.bitrate_kbps != 0 && !(500..=500_000).contains(&self.bitrate_kbps) {
            self.bitrate_kbps = 0;
        }
        if !matches!(self.codec.as_str(), "auto" | "h264" | "hevc" | "av1") {
            self.codec = default_codec();
        }
        if self.display_target.is_empty() {
            self.display_target = if self.match_host_display {
                "host_match".to_owned()
            } else {
                default_display_target()
            };
        }
        if !matches!(
            self.display_target.as_str(),
            "host" | "host_match" | "virtual"
        ) {
            self.display_target = default_display_target();
        }
        self.match_host_display = self.display_target == "host_match";
        if self.window_mode.is_empty() {
            self.window_mode = if self.fullscreen {
                "fullscreen".to_owned()
            } else {
                default_window_mode()
            };
        }
        if !matches!(self.window_mode.as_str(), "windowed" | "fullscreen") {
            self.window_mode = default_window_mode();
        }
        self.fullscreen = self.window_mode == "fullscreen";
        if !matches!(self.audio_channels.as_str(), "stereo" | "5.1") {
            self.audio_channels = default_audio_channels();
        }
        if !matches!(self.webcam_mode.as_str(), "off" | "obs" | "preview") {
            self.webcam_mode = default_webcam_mode();
        }
        if !matches!(self.pointer_mode.as_str(), "auto" | "absolute" | "relative") {
            self.pointer_mode = default_pointer_mode();
        }
        if !matches!(
            self.capture_system_shortcuts.as_str(),
            "never" | "fullscreen" | "always"
        ) {
            self.capture_system_shortcuts = default_capture_system_shortcuts();
        }
        if !matches!(self.session_mode.as_str(), "desktop" | "game") {
            self.session_mode = default_session_mode();
        }
    }
}

/// A quick profile that comes with the app. What it sets cannot be changed while it is in use; every
/// other setting stays as the person left it.
pub struct ReadyProfile {
    pub id: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    pub detail: &'static str,
    session_mode: &'static str,
    yuv444: bool,
    pointer_mode: &'static str,
    /// `None` leaves the codec to the person.
    codec: Option<&'static str>,
}

pub const READY_PROFILES: [ReadyProfile; 3] = [
    ReadyProfile {
        id: "auto",
        title: "Automático",
        icon: "refresh",
        detail: "O mouse troca sozinho nos jogos",
        session_mode: "desktop",
        // The Windows player may have to decode 4:4:4 in software, too heavy for a default.
        yuv444: false,
        pointer_mode: "auto",
        codec: Some("auto"),
    },
    ReadyProfile {
        id: "desktop",
        title: "Trabalho / Desktop",
        icon: "pc",
        detail: "Texto nítido e mouse de desktop",
        session_mode: "desktop",
        yuv444: true,
        pointer_mode: "absolute",
        // 4:4:4 needs HEVC, which is what "auto" picks.
        codec: Some("auto"),
    },
    ReadyProfile {
        id: "game",
        title: "Jogos",
        icon: "play",
        detail: "Menos atraso e mouse de jogo",
        session_mode: "game",
        yuv444: false,
        pointer_mode: "relative",
        codec: None,
    },
];

impl ReadyProfile {
    fn apply(&self, client: &mut ClientSettings) {
        client.session_mode = self.session_mode.into();
        client.yuv444 = self.yuv444;
        client.pointer_mode = self.pointer_mode.into();
        client.vsync = false;
        if let Some(codec) = self.codec {
            client.codec = codec.into();
        }
    }
}

/// A profile of the person: a full copy of the settings, except the extras, which are general.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CustomProfile {
    pub id: String,
    pub name: String,
    pub client: ClientSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HostSettings {
    #[serde(default = "default_true")]
    pub auto_listen: bool,
    #[serde(default = "default_true")]
    pub send_audio: bool,
    #[serde(default = "default_true")]
    pub allow_client_display_mode: bool,
    #[serde(default = "default_true")]
    pub allow_virtual_display: bool,
    pub max_bitrate_kbps: u32,
    #[serde(default = "default_encoder_backend")]
    pub encoder_backend: String,
    #[serde(default)]
    pub webcam_mode: String,
    pub clipboard: bool,
    pub camera_preview: bool,
    pub camera_obs: bool,
    pub mic_output: Option<String>,
    pub display_key: Option<String>,
    pub cover_key: Option<String>,
    pub catalog_enabled: bool,
    pub catalog_path: Option<String>,
    #[serde(default = "default_grant")]
    pub default_grant: String,
    pub preferred_route: Option<String>,
}

impl Default for HostSettings {
    fn default() -> Self {
        Self {
            auto_listen: true,
            send_audio: true,
            allow_client_display_mode: true,
            allow_virtual_display: true,
            max_bitrate_kbps: 0,
            encoder_backend: default_encoder_backend(),
            webcam_mode: default_webcam_mode(),
            clipboard: false,
            camera_preview: false,
            camera_obs: false,
            mic_output: None,
            display_key: None,
            cover_key: None,
            catalog_enabled: false,
            catalog_path: None,
            default_grant: default_grant(),
            preferred_route: None,
        }
    }
}

impl HostSettings {
    pub fn default_grant_is_desktop(&self) -> bool {
        self.default_grant != "view"
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AppSettings {
    /// What the next connection uses, with the profile already applied.
    pub client: ClientSettings,
    /// Id of the profile in use: one of `READY_PROFILES` or of `profiles`.
    pub profile: String,
    pub profiles: Vec<CustomProfile>,
    /// Settings of the ready profiles, kept while a custom one is in use.
    general: Option<ClientSettings>,
    pub host: HostSettings,
    #[serde(default)]
    pub debug_logs: bool,
    /// Tema da interface: "system" (ou vazio), "light" ou "dark".
    #[serde(default)]
    pub theme: String,
    /// Ordenação escolhida na tabela de logs, ex.: "time:asc" (vazio = padrão).
    #[serde(default)]
    pub log_sort: String,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl AppSettings {
    const MAX_BYTES: u64 = 65536;
    pub const MAX_PROFILES: usize = 12;
    pub const MAX_PROFILE_NAME: usize = 32;

    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os(if cfg!(windows) {
            "LOCALAPPDATA"
        } else {
            "HOME"
        })?;
        Some(PathBuf::from(base).join("stream").join("settings.json"))
    }

    pub fn load_default() -> Self {
        match Self::default_path() {
            Some(path) => Self::load_from(path),
            None => Self {
                profile: "auto".into(),
                ..Self::default()
            },
        }
    }

    pub fn ready_profile(&self) -> Option<&'static ReadyProfile> {
        READY_PROFILES.iter().find(|p| p.id == self.profile)
    }

    pub fn profile_title(&self, id: &str) -> String {
        READY_PROFILES
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.title.to_owned())
            .or_else(|| {
                self.profiles
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.clone())
            })
            .unwrap_or_default()
    }

    fn has_profile(&self, id: &str) -> bool {
        READY_PROFILES.iter().any(|p| p.id == id) || self.profiles.iter().any(|p| p.id == id)
    }

    /// Whether the ready profile in use holds this setting: "session", "yuv444", "mouse", "vsync" or
    /// "codec".
    pub fn is_fixed(&self, setting: &str) -> bool {
        self.ready_profile().is_some_and(|p| match setting {
            "session" | "yuv444" | "mouse" | "vsync" => true,
            "codec" => p.codec.is_some(),
            _ => false,
        })
    }

    /// Puts the settings in use back where they belong.
    fn store_active(&mut self) {
        if let Some(custom) = self.profiles.iter_mut().find(|p| p.id == self.profile) {
            custom.client = self.client.clone();
            return;
        }
        let mut general = self.client.clone();
        if self.is_fixed("codec")
            && let Some(old) = &self.general
        {
            general.codec = old.codec.clone();
        }
        self.general = Some(general);
    }

    fn load_active(&mut self) {
        let mut next = self
            .profiles
            .iter()
            .find(|p| p.id == self.profile)
            .map(|p| p.client.clone())
            .or_else(|| self.general.clone())
            .unwrap_or_else(|| self.client.clone());
        next.clipboard = self.client.clipboard;
        next.library = self.client.library;
        next.webcam_mode = self.client.webcam_mode.clone();
        next.overlay = self.client.overlay;
        if let Some(ready) = self.ready_profile() {
            ready.apply(&mut next);
        }
        self.client = next;
    }

    /// False when that profile does not exist or is already in use.
    pub fn choose_profile(&mut self, id: &str) -> bool {
        if id == self.profile || !self.has_profile(id) {
            return false;
        }
        self.store_active();
        self.profile = id.to_owned();
        self.load_active();
        true
    }

    /// The new profile starts as a copy of what is in use now.
    pub fn create_profile(&mut self, name: &str) {
        self.store_active();
        let id = format!("{:016x}", rand::random::<u64>());
        self.profiles.push(CustomProfile {
            id: id.clone(),
            name: self.free_name(name, None),
            client: self.client.clone(),
        });
        self.profile = id;
    }

    pub fn rename_profile(&mut self, id: &str, name: &str) {
        let name = self.free_name(name, Some(id));
        if let Some(custom) = self.profiles.iter_mut().find(|p| p.id == id) {
            custom.name = name;
        }
    }

    pub fn remove_profile(&mut self, id: &str) {
        self.profiles.retain(|p| p.id != id);
        if !self.has_profile(&self.profile) {
            self.profile = "auto".into();
            self.load_active();
        }
    }

    /// H.264 has no room in a profile with the codec fixed: it goes to one of the person, always the
    /// same.
    pub fn use_h264(&mut self) {
        const NAME: &str = "Compatível (H.264)";
        if self.is_fixed("codec") {
            let known = self.profiles.iter().find(|p| p.name == NAME);
            match known.map(|p| p.id.clone()) {
                Some(id) => {
                    self.choose_profile(&id);
                }
                None => self.create_profile(NAME),
            }
        }
        self.client.codec = "h264".into();
        self.client.yuv444 = false;
    }

    fn clean_name(raw: &str) -> String {
        let name: String = raw
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(Self::MAX_PROFILE_NAME)
            .collect();
        match name.trim() {
            "" => "Meu perfil".into(),
            name => name.into(),
        }
    }

    /// Names never repeat, not even the ones of the ready profiles.
    fn free_name(&self, raw: &str, except: Option<&str>) -> String {
        let name = Self::clean_name(raw);
        let taken = |name: &str| {
            let name = name.to_lowercase();
            READY_PROFILES
                .iter()
                .any(|p| p.title.to_lowercase() == name)
                || self
                    .profiles
                    .iter()
                    .any(|p| Some(p.id.as_str()) != except && p.name.to_lowercase() == name)
        };
        if !taken(&name) {
            return name;
        }
        let short: String = name.chars().take(Self::MAX_PROFILE_NAME - 4).collect();
        (2..)
            .map(|n| format!("{short} {n}"))
            .find(|name| !taken(name))
            .unwrap_or(name)
    }

    /// Settings from before the profiles. Nothing set by hand is lost: a mix no ready profile has
    /// becomes a custom one.
    fn adopt_older_settings(&mut self) {
        let c = &self.client;
        let game = c.session_mode == "game";
        let mouse = c.pointer_mode.as_str();
        let codec = c.codec.as_str();
        let ready = if c.vsync {
            None
        } else if game {
            (!c.yuv444 && mouse != "absolute").then_some("game")
        } else if c.yuv444 {
            (matches!(codec, "auto" | "hevc") && mouse != "relative").then_some("desktop")
        } else {
            (codec == "auto" && mouse == "auto").then_some("auto")
        };
        self.general = Some(self.client.clone());
        match ready {
            Some(id) => {
                self.profile = id.into();
                self.load_active();
            }
            None => self.create_profile("Meus ajustes"),
        }
    }

    pub fn load_from(path: PathBuf) -> Self {
        let fallback = Self {
            profile: "auto".into(),
            path: Some(path.clone()),
            ..Self::default()
        };
        let Ok(meta) = path.metadata() else {
            return fallback;
        };
        if !meta.is_file() || meta.len() > Self::MAX_BYTES {
            return fallback;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            return fallback;
        };
        let Ok(mut parsed) = serde_json::from_slice::<Self>(&bytes) else {
            return fallback;
        };
        parsed.client.clean();
        parsed.general.iter_mut().for_each(ClientSettings::clean);
        let mut seen = std::collections::HashSet::new();
        parsed.profiles.retain_mut(|p| {
            p.client.clean();
            p.name = Self::clean_name(&p.name);
            !p.id.is_empty()
                && READY_PROFILES.iter().all(|r| r.id != p.id)
                && seen.insert(p.id.clone())
        });
        if parsed.profile.is_empty() {
            parsed.adopt_older_settings();
        } else {
            if !parsed.has_profile(&parsed.profile) {
                parsed.profile = "auto".into();
            }
            parsed.load_active();
        }
        if parsed.host.webcam_mode.is_empty() {
            parsed.host.webcam_mode = if parsed.host.camera_obs {
                "obs".to_owned()
            } else if parsed.host.camera_preview {
                "preview".to_owned()
            } else {
                default_webcam_mode()
            };
        }
        if !matches!(parsed.host.webcam_mode.as_str(), "off" | "obs" | "preview") {
            parsed.host.webcam_mode = default_webcam_mode();
        }
        parsed.host.camera_obs = parsed.host.webcam_mode == "obs";
        parsed.host.camera_preview = parsed.host.webcam_mode == "preview";
        if !matches!(parsed.host.default_grant.as_str(), "desktop" | "view") {
            parsed.host.default_grant = default_grant();
        }
        let linux_only = cfg!(target_os = "linux")
            && matches!(parsed.host.encoder_backend.as_str(), "vaapi" | "v4l2m2m");
        if !linux_only
            && !matches!(
                parsed.host.encoder_backend.as_str(),
                "auto" | "nvenc" | "amf" | "qsv" | "cpu"
            )
        {
            parsed.host.encoder_backend = default_encoder_backend();
        }
        parsed.path = Some(path);
        parsed
    }

    pub fn save(&self) -> anyhow::Result<()> {
        use std::io::Write;
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut stored = self.clone();
        stored.store_active();
        let tmp = path.with_extension(format!("{}.tmp", rand::random::<u64>()));
        let mut f = std::fs::File::create_new(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(&stored)?)?;
        f.sync_all()?;
        drop(f);
        if let Err(err) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_roundtrip_and_corrupt_fallback() {
        let dir = std::env::temp_dir().join(format!("stream-settings-{}", rand::random::<u64>()));
        let path = dir.join("settings.json");

        let mut s = AppSettings::load_from(path.clone());
        assert_eq!(s.client.session_mode, "desktop");
        assert!(!s.client.yuv444);
        assert!(!s.debug_logs);
        assert!(!s.client.vsync);
        assert!(!s.client.frame_pacing);
        assert!(!s.client.fullscreen);
        assert_eq!(s.client.window_mode, "windowed");
        assert_eq!(s.client.display_target, "host");
        assert_eq!(s.client.resolution, "host_native");
        assert_eq!(s.client.custom_width, 1920);
        assert_eq!(s.client.custom_height, 1080);
        assert_eq!(s.client.resolution_scale, 100);
        assert_eq!(s.client.audio_channels, "stereo");
        assert_eq!(s.client.webcam_mode, "off");
        assert_eq!(s.client.fps, 60);
        assert_eq!(s.client.bitrate_kbps, 0);
        assert_eq!(s.client.codec, "auto");
        assert!(!s.client.hdr);
        assert!(!s.client.match_host_display);
        assert_eq!(s.client.pointer_mode, "auto");
        assert_eq!(s.client.capture_system_shortcuts, "fullscreen");
        assert!(s.client.audio);
        assert!(!s.client.mute_host && !s.client.only_virtual);

        assert!(s.host.auto_listen);
        assert!(s.host.send_audio);
        assert!(s.host.allow_client_display_mode);
        assert!(s.host.allow_virtual_display);
        assert_eq!(s.host.webcam_mode, "off");
        assert_eq!(s.host.max_bitrate_kbps, 0);
        assert_eq!(s.host.encoder_backend, "auto");
        assert!(s.host.default_grant_is_desktop());
        assert!(!s.client.clipboard && !s.host.clipboard);

        s.create_profile("Teste");
        s.client.resolution = "custom".into();
        s.client.custom_width = 3440;
        s.client.custom_height = 1440;
        s.client.resolution_scale = 125;
        s.client.fps = 165;
        s.client.bitrate_kbps = 35_000;
        s.client.codec = "hevc".into();
        s.client.hdr = true;
        s.client.frame_pacing = true;
        s.client.window_mode = "fullscreen".into();
        s.client.fullscreen = true;
        s.client.display_target = "virtual".into();
        s.client.match_host_display = false;
        s.client.audio_channels = "5.1".into();
        s.client.webcam_mode = "obs".into();
        s.client.pointer_mode = "relative".into();
        s.client.capture_system_shortcuts = "always".into();
        s.client.overlay = true;
        s.client.clipboard = true;
        s.host.send_audio = false;
        s.host.allow_client_display_mode = false;
        s.host.allow_virtual_display = false;
        s.host.webcam_mode = "preview".into();
        s.host.camera_preview = true;
        s.host.camera_obs = false;
        s.host.max_bitrate_kbps = 25_000;
        s.host.encoder_backend = "nvenc".into();
        s.host.default_grant = "view".into();
        s.host.mic_output = Some("CABLE Input".into());
        s.debug_logs = true;
        s.save().unwrap();

        let reloaded = AppSettings::load_from(path.clone());
        assert_eq!(reloaded.client, s.client);
        assert_eq!(reloaded.host, s.host);
        assert!(reloaded.debug_logs);
        assert!(!reloaded.host.default_grant_is_desktop());

        // Legacy partial JSON migrates native/fullscreen/match_host_display/camera fields cleanly.
        std::fs::write(
            &path,
            br#"{"client":{"overlay":true,"resolution":"native","fullscreen":true,"match_host_display":true,"custom_width":333,"resolution_scale":999},"host":{"display_mode":"1920x1080@60","camera_obs":true}}"#,
        )
        .unwrap();
        let partial = AppSettings::load_from(path.clone());
        assert!(partial.client.overlay);
        assert!(partial.client.audio);
        assert_eq!(partial.client.resolution, "host_native");
        assert_eq!(partial.client.display_target, "host_match");
        assert!(partial.client.match_host_display);
        assert_eq!(partial.client.window_mode, "fullscreen");
        assert!(partial.client.fullscreen);
        assert_eq!(partial.client.custom_width, 640);
        assert_eq!(partial.client.resolution_scale, 200);
        assert_eq!(partial.client.fps, 60);
        assert_eq!(partial.client.capture_system_shortcuts, "fullscreen");
        assert_eq!(partial.host.webcam_mode, "obs");
        assert!(partial.host.camera_obs && !partial.host.camera_preview);
        assert!(
            partial.host.auto_listen
                && partial.host.send_audio
                && partial.host.allow_client_display_mode
                && partial.host.allow_virtual_display
        );

        // Invalid capture_system_shortcuts falls back to default "fullscreen".
        std::fs::write(
            &path,
            br#"{"client":{"capture_system_shortcuts":"invalid_mode"}}"#,
        )
        .unwrap();
        let invalid_sc = AppSettings::load_from(path.clone());
        assert_eq!(invalid_sc.client.capture_system_shortcuts, "fullscreen");

        // The old mouse key is left behind and the rest of the file is kept.
        for (json, expected) in [
            (r#"{"mouse_mode":"relative","fps":144}"#, "auto"),
            (
                r#"{"mouse_mode":"relative","pointer_mode":"absolute","fps":144}"#,
                "absolute",
            ),
            (r#"{"pointer_mode":"relative","fps":144}"#, "relative"),
            (r#"{"pointer_mode":"auto","fps":144}"#, "auto"),
            (r#"{"pointer_mode":"invalid","fps":144}"#, "auto"),
        ] {
            std::fs::write(&path, format!(r#"{{"client":{json}}}"#)).unwrap();
            let mouse = AppSettings::load_from(path.clone());
            assert_eq!(
                (mouse.client.pointer_mode.as_str(), mouse.client.fps),
                (expected, 144)
            );
            mouse.save().unwrap();
            assert!(
                !std::fs::read_to_string(&path)
                    .unwrap()
                    .contains("mouse_mode")
            );
        }

        // Corrupt JSON gracefully falls back to defaults.
        std::fs::write(&path, b"{broken").unwrap();
        let corrupt = AppSettings::load_from(path);
        assert_eq!(corrupt.client, ClientSettings::default());
        assert_eq!(corrupt.host, HostSettings::default());

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn fixed(s: &AppSettings) -> (String, String, bool, String, bool, String) {
        let c = &s.client;
        (
            s.profile_title(&s.profile),
            c.session_mode.clone(),
            c.yuv444,
            c.pointer_mode.clone(),
            c.vsync,
            c.codec.clone(),
        )
    }

    fn values(
        title: &str,
        session: &str,
        yuv444: bool,
        mouse: &str,
        vsync: bool,
        codec: &str,
    ) -> (String, String, bool, String, bool, String) {
        (
            title.into(),
            session.into(),
            yuv444,
            mouse.into(),
            vsync,
            codec.into(),
        )
    }

    #[test]
    fn a_ready_profile_applies_what_it_promises_and_keeps_the_rest() {
        let work = values(
            "Trabalho / Desktop",
            "desktop",
            true,
            "absolute",
            false,
            "auto",
        );
        let mut s = AppSettings::load_from(PathBuf::from("/nao/existe.json"));
        assert_eq!(
            fixed(&s),
            values("Automático", "desktop", false, "auto", false, "auto")
        );
        assert!(!s.choose_profile("auto") && !s.choose_profile("nada"));
        assert!(s.choose_profile("desktop"));
        assert_eq!(fixed(&s), work);
        for setting in ["session", "yuv444", "mouse", "vsync", "codec"] {
            assert!(s.is_fixed(setting));
        }
        assert!(!s.is_fixed("hdr") && !s.is_fixed(""));

        // Even a value changed by code leaves the profile as it was; the rest is general.
        s.client.yuv444 = false;
        s.client.pointer_mode = "relative".into();
        s.client.fps = 120;
        assert!(s.choose_profile("game"));
        assert_eq!(
            fixed(&s),
            values("Jogos", "game", false, "relative", false, "auto")
        );
        assert_eq!(s.client.fps, 120);
        assert!(!s.is_fixed("codec"));
        s.client.codec = "av1".into();
        s.choose_profile("desktop");
        assert_eq!(fixed(&s), work);
        s.choose_profile("game");
        assert_eq!(s.client.codec, "av1");
    }

    #[test]
    fn a_custom_profile_takes_every_change_and_gives_none_away() {
        let dir = std::env::temp_dir().join(format!("stream-profiles-{}", rand::random::<u64>()));
        let path = dir.join("settings.json");
        let mut s = AppSettings::load_from(path.clone());
        s.choose_profile("desktop");
        s.create_profile("  Notebook ");
        assert_eq!(
            fixed(&s),
            values("Notebook", "desktop", true, "absolute", false, "auto")
        );
        assert!(!s.is_fixed("yuv444") && !s.is_fixed("codec"));
        s.client.pointer_mode = "relative".into();
        s.client.vsync = true;
        s.client.fps = 30;
        s.client.overlay = true;
        s.client.clipboard = true;
        s.save().unwrap();
        let notebook = s.profile.clone();

        // Another start of the app finds the same thing.
        let mut s = AppSettings::load_from(path.clone());
        assert_eq!(s.profile, notebook);
        assert_eq!((s.client.fps, s.client.vsync), (30, true));
        s.choose_profile("desktop");
        assert_eq!((s.client.fps, s.client.vsync), (60, false));
        assert_eq!(s.client.pointer_mode, "absolute");
        assert!(s.client.overlay && s.client.clipboard); // the extras are general
        s.client.clipboard = false;
        s.save().unwrap();
        let mut s = AppSettings::load_from(path);
        assert_eq!(s.profile, "desktop");
        s.choose_profile(&notebook);
        assert_eq!((s.client.fps, s.client.clipboard), (30, false));

        // Names never repeat, not even the ones of the ready profiles.
        s.create_profile("notebook");
        assert_eq!(s.profile_title(&s.profile), "notebook 2");
        let second = s.profile.clone();
        s.rename_profile(&second, "Jogos");
        assert_eq!(s.profile_title(&second), "Jogos 2");
        s.rename_profile(&second, "Jogos 2");
        assert_eq!(s.profile_title(&second), "Jogos 2");
        s.rename_profile("game", "Outro");
        assert_eq!(s.profile_title("game"), "Jogos");

        // Removing the one in use goes back to the automatic profile, with the general settings.
        s.remove_profile(&second);
        assert_eq!((s.profile.as_str(), s.client.fps), ("auto", 60));
        s.remove_profile("game");
        assert!(s.choose_profile("game"));
        s.remove_profile(&notebook);
        assert_eq!(s.profile, "game");
        assert!(s.profiles.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn h264_leaves_a_ready_profile_as_it_is() {
        let mut s = AppSettings::load_from(PathBuf::from("/nao/existe.json"));
        s.choose_profile("desktop");
        for _ in 0..2 {
            s.use_h264();
            assert_eq!(
                fixed(&s),
                values(
                    "Compatível (H.264)",
                    "desktop",
                    false,
                    "absolute",
                    false,
                    "h264"
                )
            );
            s.choose_profile("desktop");
            assert_eq!((s.client.codec.as_str(), s.client.yuv444), ("auto", true));
        }
        assert_eq!(s.profiles.len(), 1);
        s.choose_profile("game");
        s.use_h264();
        assert_eq!(
            (s.profile.as_str(), s.client.codec.as_str()),
            ("game", "h264")
        );
    }

    #[test]
    fn settings_from_before_the_profiles_keep_working() {
        let dir = std::env::temp_dir().join(format!("stream-older-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        for (json, title, mouse, codec) in [
            (r#"{}"#, "Automático", "auto", "auto"),
            (
                r#"{"session_mode":"game","yuv444":false}"#,
                "Jogos",
                "relative",
                "auto",
            ),
            (
                r#"{"session_mode":"desktop","yuv444":true}"#,
                "Trabalho / Desktop",
                "absolute",
                "auto",
            ),
            (
                r#"{"yuv444":true,"vsync":true}"#,
                "Meus ajustes",
                "auto",
                "auto",
            ),
            (
                r#"{"session_mode":"game","yuv444":true}"#,
                "Meus ajustes",
                "auto",
                "auto",
            ),
            (r#"{"codec":"h264"}"#, "Meus ajustes", "auto", "h264"),
        ] {
            std::fs::write(&path, format!(r#"{{"client":{json}}}"#)).unwrap();
            let s = AppSettings::load_from(path.clone());
            assert_eq!(s.profile_title(&s.profile), title, "{json}");
            assert_eq!(
                (s.client.pointer_mode.as_str(), s.client.codec.as_str()),
                (mouse, codec)
            );
            s.save().unwrap();
            let again = AppSettings::load_from(path.clone());
            assert_eq!((again.profile, again.client), (s.profile, s.client));
        }
        // A list someone broke by hand loses only what makes no sense.
        std::fs::write(
            &path,
            r#"{"profile":"sumiu","profiles":[{"id":"game","name":"Falso"},{"name":"Sem id"},{"id":"a","name":" "},{"id":"a"}]}"#,
        )
        .unwrap();
        let s = AppSettings::load_from(path);
        assert_eq!((s.profile.as_str(), s.profiles.len()), ("auto", 1));
        assert_eq!(s.profiles[0].name, "Meu perfil");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
