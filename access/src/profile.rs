//! Client-negotiated video profile exchanged in the 16-byte `CP2` header.
use anyhow::{Result, ensure};

pub const CODEC_AUTO: u8 = 0;
pub const CODEC_H264: u8 = 1;
pub const CODEC_HEVC: u8 = 2;
pub const CODEC_AV1: u8 = 3;

pub const FLAG_HDR_10BIT: u8 = 1;
pub const FLAG_ADAPTIVE: u8 = 2;
pub const FLAG_MATCH_DISPLAY: u8 = 4;
pub const FLAG_LOW_LATENCY: u8 = 8;
pub const FLAG_FRAME_DATAGRAM: u8 = 16;
pub const FLAG_RAW_VIDEO: u8 = 32;
pub const FLAG_CURSOR_SYNC: u8 = 64;
pub const FLAG_YUV444: u8 = 128;

pub const EXT_GAME_MODE: u8 = 1;
/// Sent by every older client and never acted on, so it cannot negotiate a real protection.
pub const EXT_AUDIO_FEC: u8 = 2;
pub const EXT_VIRTUAL_DISPLAY: u8 = 4;
/// Older hosts refuse the profile when these are set, so they only go to a host that says it
/// understands them.
pub const EXT_MUTE_HOST: u8 = 8;
pub const EXT_ONLY_VIRTUAL: u8 = 16;

const KNOWN_FLAGS: u8 = FLAG_HDR_10BIT
    | FLAG_ADAPTIVE
    | FLAG_MATCH_DISPLAY
    | FLAG_LOW_LATENCY
    | FLAG_FRAME_DATAGRAM
    | FLAG_RAW_VIDEO
    | FLAG_CURSOR_SYNC
    | FLAG_YUV444;

const KNOWN_EXT_FLAGS: u8 =
    EXT_GAME_MODE | EXT_AUDIO_FEC | EXT_VIRTUAL_DISPLAY | EXT_MUTE_HOST | EXT_ONLY_VIRTUAL;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamProfile {
    pub width: u16,
    pub height: u16,
    pub fps: u16,
    pub kbps: u32,
    pub codec: u8,
    pub flags: u8,
    pub ext_flags: u8,
}

impl Default for StreamProfile {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            fps: 60,
            kbps: 0,
            codec: CODEC_AUTO,
            flags: FLAG_ADAPTIVE | FLAG_LOW_LATENCY,
            ext_flags: 0,
        }
    }
}

impl StreamProfile {
    pub fn hdr_10bit(self) -> bool {
        self.flags & FLAG_HDR_10BIT != 0
    }

    pub fn adaptive(self) -> bool {
        self.flags & FLAG_ADAPTIVE != 0
    }

    pub fn match_display(self) -> bool {
        self.flags & FLAG_MATCH_DISPLAY != 0
    }

    pub fn low_latency(self) -> bool {
        self.flags & FLAG_LOW_LATENCY != 0
    }

    pub fn frame_datagram(self) -> bool {
        self.flags & FLAG_FRAME_DATAGRAM != 0
    }

    pub fn raw_video(self) -> bool {
        self.flags & FLAG_RAW_VIDEO != 0
    }

    pub fn cursor_sync(self) -> bool {
        self.flags & FLAG_CURSOR_SYNC != 0
    }

    pub fn yuv444(self) -> bool {
        self.flags & FLAG_YUV444 != 0
    }

    pub fn game_mode(self) -> bool {
        self.ext_flags & EXT_GAME_MODE != 0
    }

    pub fn audio_fec(self) -> bool {
        self.ext_flags & EXT_AUDIO_FEC != 0
    }

    pub fn virtual_display(self) -> bool {
        self.ext_flags & EXT_VIRTUAL_DISPLAY != 0
    }

    /// The computer stays silent while the viewer listens.
    pub fn mute_host(self) -> bool {
        self.ext_flags & EXT_MUTE_HOST != 0
    }

    /// The other screens turn off while the virtual one is in use.
    pub fn only_virtual(self) -> bool {
        self.virtual_display() && self.ext_flags & EXT_ONLY_VIRTUAL != 0
    }

    pub fn validate(self) -> Result<Self> {
        ensure!(
            self.width == 0 || (640..=7680).contains(&self.width),
            "largura inválida"
        );
        ensure!(
            self.height == 0 || (360..=4320).contains(&self.height),
            "altura inválida"
        );
        ensure!(
            self.fps == 0 || (10..=500).contains(&self.fps),
            "fps inválido"
        );
        ensure!(
            self.kbps == 0 || (500..=500_000).contains(&self.kbps),
            "bitrate inválido"
        );
        ensure!(self.codec <= CODEC_AV1, "codec inválido");
        const { assert!(KNOWN_FLAGS == u8::MAX) };
        ensure!(
            self.ext_flags & !KNOWN_EXT_FLAGS == 0,
            "ext_flags inválidas"
        );
        Ok(self)
    }

    pub fn encode(self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[0..2].copy_from_slice(&self.width.to_be_bytes());
        out[2..4].copy_from_slice(&self.height.to_be_bytes());
        out[4..6].copy_from_slice(&self.fps.to_be_bytes());
        out[6..10].copy_from_slice(&self.kbps.to_be_bytes());
        out[10] = self.codec;
        out[11] = self.flags;
        out[12] = self.ext_flags;
        // Bytes 13..16 reserved (0) for future extensions.
        out
    }

    pub fn decode(raw: &[u8; 16]) -> Result<Self> {
        ensure!(raw[13..16] == [0, 0, 0], "bytes reservados inválidos");
        let profile = Self {
            width: u16::from_be_bytes([raw[0], raw[1]]),
            height: u16::from_be_bytes([raw[2], raw[3]]),
            fps: u16::from_be_bytes([raw[4], raw[5]]),
            kbps: u32::from_be_bytes([raw[6], raw[7], raw[8], raw[9]]),
            codec: raw[10],
            flags: raw[11],
            ext_flags: raw[12],
        };
        profile.validate()
    }

    pub fn effective_kbps(self) -> u32 {
        self.effective_kbps_for(self.yuv444())
    }

    /// Computes effective bitrate using the actually negotiated `yuv444` flag,
    /// avoiding an unwanted +50% auto-bitrate bump when 4:4:4 falls back to 4:2:0.
    pub fn effective_kbps_for(self, negotiated_yuv444: bool) -> u32 {
        self.effective_kbps_on(negotiated_yuv444, None)
    }

    /// `screen` is what the host really captures, for a client that asked for the native size.
    pub fn effective_kbps_on(self, negotiated_yuv444: bool, screen: Option<(u16, u16)>) -> u32 {
        if self.kbps > 0 {
            self.kbps
        } else {
            let (width, height) = match screen {
                Some(screen) if self.width == 0 || self.height == 0 => screen,
                _ => (self.width, self.height),
            };
            let base = auto_kbps(width, height, self.fps);
            if negotiated_yuv444 {
                ((u64::from(base) * 150) / 100).min(500_000) as u32
            } else {
                base
            }
        }
    }
}

pub fn auto_kbps(width: u16, height: u16, fps: u16) -> u32 {
    let (w, h) = if width == 0 || height == 0 {
        (1920.0_f64, 1080.0_f64)
    } else {
        (f64::from(width), f64::from(height))
    };
    let pixels = w * h;
    let res_table: [(f64, f64); 6] = [
        (640.0 * 360.0, 1.0),
        (854.0 * 480.0, 2.0),
        (1280.0 * 720.0, 5.0),
        (1920.0 * 1080.0, 10.0),
        (2560.0 * 1440.0, 20.0),
        (3840.0 * 2160.0, 40.0),
    ];
    let res_factor = if pixels <= res_table[0].0 {
        res_table[0].1
    } else if pixels >= res_table[res_table.len() - 1].0 {
        res_table[res_table.len() - 1].1
    } else {
        let mut factor = res_table[0].1;
        for pair in res_table.windows(2) {
            let (p0, f0) = pair[0];
            let (p1, f1) = pair[1];
            if pixels >= p0 && pixels <= p1 {
                let t = (pixels - p0) / (p1 - p0);
                factor = f0 + t * (f1 - f0);
                break;
            }
        }
        factor
    };
    let fps_eff = f64::from(if fps == 0 { 60 } else { fps.clamp(10, 500) });
    let fps_factor = if fps_eff <= 60.0 {
        fps_eff
    } else {
        (fps_eff / 60.0).sqrt() * 60.0
    } / 30.0;
    let mbps = (res_factor * fps_factor).round().max(1.0);
    ((mbps as u32).saturating_mul(1_000)).clamp(1_500, 150_000)
}

pub fn aspect_ratio_label(width: u16, height: u16) -> String {
    if width == 0 || height == 0 {
        return String::new();
    }
    let ratio = f64::from(width) / f64::from(height);
    if (2.30..=2.45).contains(&ratio) {
        return "21:9".to_owned();
    }
    let known: [(f64, &str); 6] = [
        (16.0 / 9.0, "16:9"),
        (16.0 / 10.0, "16:10"),
        (32.0 / 9.0, "32:9"),
        (3.0 / 2.0, "3:2"),
        (4.0 / 3.0, "4:3"),
        (5.0 / 4.0, "5:4"),
    ];
    for (target, label) in known {
        if ((ratio - target) / target).abs() <= 0.015 {
            return label.to_owned();
        }
    }
    let (mut a, mut b) = (u32::from(width), u32::from(height));
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    let g = a.max(1);
    let rw = u32::from(width) / g;
    let rh = u32::from(height) / g;
    if rw > 50 || rh > 50 {
        return format!("{ratio:.2}:1");
    }
    format!("{rw}:{rh}")
}

pub fn scaled_dims(width: u16, height: u16, scale_pct: u16) -> (u16, u16) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let pct = f64::from(scale_pct.clamp(50, 200)) / 100.0;
    let w = ((f64::from(width) * pct).round() as u32).clamp(640, 7680) & !1;
    let h = ((f64::from(height) * pct).round() as u32).clamp(360, 4320) & !1;
    (w as u16, h as u16)
}

pub fn resolution_dims(preset: &str) -> (u16, u16) {
    let lower = preset.trim().to_ascii_lowercase();
    match lower.as_str() {
        "720p" => (1280, 720),
        "1080p" => (1920, 1080),
        "1440p" => (2560, 1440),
        "4k" | "2160p" => (3840, 2160),
        "native" | "host_native" | "client_native" | "client_safe" | "custom" => (0, 0),
        other => {
            if let Some((w_str, h_str)) = other.split_once('x')
                && let (Ok(w), Ok(h)) = (w_str.trim().parse::<u16>(), h_str.trim().parse::<u16>())
                && (640..=7680).contains(&w)
                && (360..=4320).contains(&h)
            {
                (w & !1, h & !1)
            } else {
                (0, 0)
            }
        }
    }
}

pub fn parse_codec(raw: &str) -> u8 {
    match raw.trim().to_ascii_lowercase().as_str() {
        "h264" => CODEC_H264,
        "hevc" | "h265" => CODEC_HEVC,
        "av1" => CODEC_AV1,
        _ => CODEC_AUTO,
    }
}

pub fn codec_name(codec: u8) -> &'static str {
    match codec {
        CODEC_H264 => "h264",
        CODEC_HEVC => "hevc",
        CODEC_AV1 => "av1",
        _ => "auto",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_size_uses_the_captured_screen() {
        let native = StreamProfile::default();
        let screen = Some((2880, 1808));
        assert_eq!(native.effective_kbps_on(false, None), 20_000);
        let real = native.effective_kbps_on(false, screen);
        assert_eq!(real, auto_kbps(2880, 1808, 60));
        assert!((50_000..60_000).contains(&real), "{real}");
        let sized = StreamProfile {
            width: 1280,
            height: 720,
            ..native
        };
        assert_eq!(sized.effective_kbps_on(false, screen), 10_000);
        let manual = StreamProfile {
            kbps: 8_000,
            ..native
        };
        assert_eq!(manual.effective_kbps_on(true, screen), 8_000);
    }

    #[test]
    fn roundtrip_and_bounds() {
        let p = StreamProfile {
            width: 1920,
            height: 1080,
            fps: 120,
            kbps: 35_000,
            codec: CODEC_HEVC,
            flags: FLAG_HDR_10BIT | FLAG_ADAPTIVE | FLAG_MATCH_DISPLAY,
            ext_flags: 0,
        };
        let encoded = p.encode();
        let decoded = StreamProfile::decode(&encoded).unwrap();
        assert_eq!(decoded, p);
        assert!(decoded.hdr_10bit());
        assert!(decoded.adaptive());
        assert!(decoded.match_display());
        assert!(!decoded.low_latency());
        assert!(!decoded.frame_datagram());
        assert!(!decoded.raw_video());
        assert!(!decoded.yuv444());
        assert!(!decoded.game_mode());
        assert!(!decoded.audio_fec());

        let rfd = StreamProfile {
            flags: FLAG_LOW_LATENCY
                | FLAG_FRAME_DATAGRAM
                | FLAG_RAW_VIDEO
                | FLAG_CURSOR_SYNC
                | FLAG_YUV444,
            ext_flags: EXT_GAME_MODE
                | EXT_AUDIO_FEC
                | EXT_VIRTUAL_DISPLAY
                | EXT_MUTE_HOST
                | EXT_ONLY_VIRTUAL,
            kbps: 0,
            ..p
        };
        let rfd_dec = StreamProfile::decode(&rfd.encode()).unwrap();
        assert!(
            rfd_dec.frame_datagram()
                && rfd_dec.raw_video()
                && rfd_dec.low_latency()
                && rfd_dec.cursor_sync()
                && rfd_dec.yuv444()
                && rfd_dec.game_mode()
                && rfd_dec.audio_fec()
                && rfd_dec.virtual_display()
                && rfd_dec.mute_host()
                && rfd_dec.only_virtual()
        );
        // Auto bitrate gets +50% headroom only when YUV 4:4:4 is actually negotiated.
        let base_auto = auto_kbps(1920, 1080, 120);
        assert_eq!(
            rfd_dec.effective_kbps(),
            ((u64::from(base_auto) * 150) / 100).min(500_000) as u32
        );
        assert_eq!(rfd_dec.effective_kbps_for(false), base_auto);
        assert_eq!(
            rfd_dec.effective_kbps_for(true),
            ((u64::from(base_auto) * 150) / 100).min(500_000) as u32
        );
        let non_444 = StreamProfile {
            flags: FLAG_LOW_LATENCY,
            kbps: 0,
            ..p
        };
        assert_eq!(non_444.effective_kbps(), base_auto);

        // Max Artemis parity caps (500 fps, 500 Mbps) decode cleanly.
        let maxed = StreamProfile {
            fps: 500,
            kbps: 500_000,
            ..p
        };
        assert_eq!(StreamProfile::decode(&maxed.encode()).unwrap(), maxed);

        // Native defaults decode cleanly.
        assert_eq!(
            StreamProfile::decode(&StreamProfile::default().encode()).unwrap(),
            StreamProfile::default()
        );

        // Invalid fields rejected.
        for bad in [
            StreamProfile { width: 320, ..p },
            StreamProfile { height: 240, ..p },
            StreamProfile { fps: 9, ..p },
            StreamProfile { fps: 501, ..p },
            StreamProfile { kbps: 100, ..p },
            StreamProfile { kbps: 500_001, ..p },
            StreamProfile { codec: 4, ..p },
            StreamProfile {
                ext_flags: 128,
                ..p
            },
        ] {
            let bytes = bad.encode();
            assert!(StreamProfile::decode(&bytes).is_err(), "{bad:?}");
        }
        let mut reserved = p.encode();
        reserved[15] = 1;
        assert!(StreamProfile::decode(&reserved).is_err());
    }

    #[test]
    fn helpers_compute_expected_values() {
        assert_eq!(auto_kbps(1280, 720, 60), 10_000);
        assert_eq!(auto_kbps(1920, 1080, 60), 20_000);
        assert_eq!(auto_kbps(2560, 1440, 60), 40_000);
        assert_eq!(auto_kbps(3840, 2160, 60), 80_000);
        assert_eq!(auto_kbps(1920, 1080, 120), 28_000);
        assert_eq!(auto_kbps(2560, 1440, 120), 57_000);
        assert_eq!(auto_kbps(1280, 720, 30), 5_000);
        assert_eq!(auto_kbps(3440, 1440, 60), 51_000);
        assert_eq!(auto_kbps(0, 0, 60), 20_000);
        assert_eq!(aspect_ratio_label(1920, 1080), "16:9");
        assert_eq!(aspect_ratio_label(3024, 1890), "16:10");
        assert_eq!(aspect_ratio_label(3024, 1964), "1.54:1");
        assert_eq!(aspect_ratio_label(2560, 1080), "21:9");
        assert_eq!(aspect_ratio_label(3440, 1440), "21:9");
        assert_eq!(aspect_ratio_label(5120, 1440), "32:9");
        assert_eq!(aspect_ratio_label(1000, 1000), "1:1");
        assert_eq!(scaled_dims(1920, 1080, 100), (1920, 1080));
        assert_eq!(scaled_dims(1920, 1080, 150), (2880, 1620));
        assert_eq!(scaled_dims(1920, 1080, 50), (960, 540));
        assert_eq!(scaled_dims(0, 0, 125), (0, 0));
        assert_eq!(resolution_dims("720p"), (1280, 720));
        assert_eq!(resolution_dims("1080p"), (1920, 1080));
        assert_eq!(resolution_dims("1440p"), (2560, 1440));
        assert_eq!(resolution_dims("4k"), (3840, 2160));
        assert_eq!(resolution_dims("3440x1440"), (3440, 1440));
        assert_eq!(resolution_dims("2560x1080"), (2560, 1080));
        assert_eq!(resolution_dims("native"), (0, 0));
        assert_eq!(resolution_dims("host_native"), (0, 0));
        assert_eq!(resolution_dims("client_native"), (0, 0));
        assert_eq!(resolution_dims("custom"), (0, 0));
        assert_eq!(parse_codec("h264"), CODEC_H264);
        assert_eq!(parse_codec("hevc"), CODEC_HEVC);
        assert_eq!(parse_codec("av1"), CODEC_AV1);
        assert_eq!(parse_codec("auto"), CODEC_AUTO);
        assert_eq!(codec_name(CODEC_HEVC), "hevc");
    }
}
