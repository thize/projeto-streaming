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

fn default_mouse_mode() -> String {
    "absolute".to_owned()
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
    #[serde(default = "default_mouse_mode")]
    pub mouse_mode: String,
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
            mouse_mode: default_mouse_mode(),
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
    pub client: ClientSettings,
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
            None => Self::default(),
        }
    }

    pub fn load_from(path: PathBuf) -> Self {
        let fallback = Self {
            client: ClientSettings::default(),
            host: HostSettings::default(),
            debug_logs: false,
            theme: String::new(),
            log_sort: String::new(),
            path: Some(path.clone()),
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
        if parsed.client.resolution == "native" {
            parsed.client.resolution = default_resolution();
        }
        if !matches!(
            parsed.client.resolution.as_str(),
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
            parsed.client.resolution = default_resolution();
        }
        parsed.client.custom_width = parsed.client.custom_width.clamp(640, 7680) & !1;
        parsed.client.custom_height = parsed.client.custom_height.clamp(360, 4320) & !1;
        parsed.client.resolution_scale = parsed.client.resolution_scale.clamp(50, 200);
        if !(10..=500).contains(&parsed.client.fps) {
            parsed.client.fps = default_fps();
        }
        if parsed.client.bitrate_kbps != 0 && !(500..=500_000).contains(&parsed.client.bitrate_kbps)
        {
            parsed.client.bitrate_kbps = 0;
        }
        if !matches!(
            parsed.client.codec.as_str(),
            "auto" | "h264" | "hevc" | "av1"
        ) {
            parsed.client.codec = default_codec();
        }
        if parsed.client.display_target.is_empty() {
            parsed.client.display_target = if parsed.client.match_host_display {
                "host_match".to_owned()
            } else {
                default_display_target()
            };
        }
        if !matches!(
            parsed.client.display_target.as_str(),
            "host" | "host_match" | "virtual"
        ) {
            parsed.client.display_target = default_display_target();
        }
        parsed.client.match_host_display = parsed.client.display_target == "host_match";
        if parsed.client.window_mode.is_empty() {
            parsed.client.window_mode = if parsed.client.fullscreen {
                "fullscreen".to_owned()
            } else {
                default_window_mode()
            };
        }
        if !matches!(
            parsed.client.window_mode.as_str(),
            "windowed" | "fullscreen"
        ) {
            parsed.client.window_mode = default_window_mode();
        }
        parsed.client.fullscreen = parsed.client.window_mode == "fullscreen";
        if !matches!(parsed.client.audio_channels.as_str(), "stereo" | "5.1") {
            parsed.client.audio_channels = default_audio_channels();
        }
        if !matches!(
            parsed.client.webcam_mode.as_str(),
            "off" | "obs" | "preview"
        ) {
            parsed.client.webcam_mode = default_webcam_mode();
        }
        if !matches!(parsed.client.mouse_mode.as_str(), "absolute" | "relative") {
            parsed.client.mouse_mode = default_mouse_mode();
        }
        if !matches!(
            parsed.client.capture_system_shortcuts.as_str(),
            "never" | "fullscreen" | "always"
        ) {
            parsed.client.capture_system_shortcuts = default_capture_system_shortcuts();
        }
        if !matches!(parsed.client.session_mode.as_str(), "desktop" | "game") {
            parsed.client.session_mode = default_session_mode();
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
        let tmp = path.with_extension(format!("{}.tmp", rand::random::<u64>()));
        let mut f = std::fs::File::create_new(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(self)?)?;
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
        assert_eq!(s.client.mouse_mode, "absolute");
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
        s.client.mouse_mode = "relative".into();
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

        // Corrupt JSON gracefully falls back to defaults.
        std::fs::write(&path, b"{broken").unwrap();
        let corrupt = AppSettings::load_from(path);
        assert_eq!(corrupt.client, ClientSettings::default());
        assert_eq!(corrupt.host, HostSettings::default());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
