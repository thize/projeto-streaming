use serde::{Deserialize, Serialize};
use std::path::PathBuf;

fn default_true() -> bool {
    true
}

fn default_resolution() -> String {
    "native".to_owned()
}

fn default_fps() -> u16 {
    60
}

fn default_codec() -> String {
    "auto".to_owned()
}

fn default_mouse_mode() -> String {
    "absolute".to_owned()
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
    #[serde(default = "default_fps")]
    pub fps: u16,
    pub bitrate_kbps: u32,
    #[serde(default = "default_codec")]
    pub codec: String,
    pub hdr: bool,
    #[serde(default = "default_true")]
    pub yuv444: bool,
    pub vsync: bool,
    pub fullscreen: bool,
    #[serde(default = "default_true")]
    pub audio_fec: bool,
    pub match_host_display: bool,
    #[serde(default = "default_mouse_mode")]
    pub mouse_mode: String,
    #[serde(default = "default_true")]
    pub audio: bool,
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
            fps: default_fps(),
            bitrate_kbps: 0,
            codec: default_codec(),
            hdr: false,
            yuv444: true,
            vsync: false,
            fullscreen: false,
            audio_fec: true,
            match_host_display: false,
            mouse_mode: default_mouse_mode(),
            audio: true,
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
    pub max_bitrate_kbps: u32,
    #[serde(default = "default_encoder_backend")]
    pub encoder_backend: String,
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
            max_bitrate_kbps: 0,
            encoder_backend: default_encoder_backend(),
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
        if !matches!(
            parsed.client.resolution.as_str(),
            "native" | "720p" | "1080p" | "1440p" | "4k"
        ) {
            parsed.client.resolution = default_resolution();
        }
        if !matches!(parsed.client.fps, 30 | 60 | 90 | 120 | 144) {
            parsed.client.fps = default_fps();
        }
        if !matches!(
            parsed.client.codec.as_str(),
            "auto" | "h264" | "hevc" | "av1"
        ) {
            parsed.client.codec = default_codec();
        }
        if !matches!(parsed.client.mouse_mode.as_str(), "absolute" | "relative") {
            parsed.client.mouse_mode = default_mouse_mode();
        }
        if !matches!(parsed.client.session_mode.as_str(), "desktop" | "game") {
            parsed.client.session_mode = default_session_mode();
        }
        if !matches!(parsed.host.default_grant.as_str(), "desktop" | "view") {
            parsed.host.default_grant = default_grant();
        }
        if !matches!(
            parsed.host.encoder_backend.as_str(),
            "auto" | "nvenc" | "amf" | "qsv" | "cpu"
        ) {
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
        assert!(s.client.yuv444);
        assert!(!s.client.vsync);
        assert!(!s.client.fullscreen);
        assert!(s.client.audio_fec);
        assert_eq!(s.client.resolution, "native");
        assert_eq!(s.client.fps, 60);
        assert_eq!(s.client.bitrate_kbps, 0);
        assert_eq!(s.client.codec, "auto");
        assert!(!s.client.hdr);
        assert!(!s.client.match_host_display);
        assert_eq!(s.client.mouse_mode, "absolute");
        assert!(s.client.audio);

        assert!(s.host.auto_listen);
        assert!(s.host.send_audio);
        assert!(s.host.allow_client_display_mode);
        assert_eq!(s.host.max_bitrate_kbps, 0);
        assert_eq!(s.host.encoder_backend, "auto");
        assert!(s.host.default_grant_is_desktop());
        assert!(!s.client.clipboard && !s.host.clipboard);

        s.client.resolution = "1440p".into();
        s.client.fps = 120;
        s.client.bitrate_kbps = 35_000;
        s.client.codec = "hevc".into();
        s.client.hdr = true;
        s.client.fullscreen = true;
        s.client.match_host_display = true;
        s.client.mouse_mode = "relative".into();
        s.client.overlay = true;
        s.client.clipboard = true;
        s.host.send_audio = false;
        s.host.allow_client_display_mode = false;
        s.host.max_bitrate_kbps = 25_000;
        s.host.encoder_backend = "nvenc".into();
        s.host.default_grant = "view".into();
        s.host.mic_output = Some("CABLE Input".into());
        s.save().unwrap();

        let reloaded = AppSettings::load_from(path.clone());
        assert_eq!(reloaded.client, s.client);
        assert_eq!(reloaded.host, s.host);
        assert!(!reloaded.host.default_grant_is_desktop());

        // Legacy partial JSON keeps defaults for new fields and ignores removed display_mode.
        std::fs::write(
            &path,
            br#"{"client":{"overlay":true,"resolution":"invalid"},"host":{"display_mode":"1920x1080@60"}}"#,
        )
        .unwrap();
        let partial = AppSettings::load_from(path.clone());
        assert!(partial.client.overlay);
        assert!(partial.client.audio);
        assert_eq!(partial.client.resolution, "native");
        assert_eq!(partial.client.fps, 60);
        assert!(
            partial.host.auto_listen
                && partial.host.send_audio
                && partial.host.allow_client_display_mode
        );

        // Corrupt JSON gracefully falls back to defaults.
        std::fs::write(&path, b"{broken").unwrap();
        let corrupt = AppSettings::load_from(path);
        assert_eq!(corrupt.client, ClientSettings::default());
        assert_eq!(corrupt.host, HostSettings::default());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
