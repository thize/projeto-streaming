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
pub const EXT_AUDIO_FEC: u8 = 2;

const KNOWN_FLAGS: u8 = FLAG_HDR_10BIT
    | FLAG_ADAPTIVE
    | FLAG_MATCH_DISPLAY
    | FLAG_LOW_LATENCY
    | FLAG_FRAME_DATAGRAM
    | FLAG_RAW_VIDEO
    | FLAG_CURSOR_SYNC
    | FLAG_YUV444;

const KNOWN_EXT_FLAGS: u8 = EXT_GAME_MODE | EXT_AUDIO_FEC;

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
            self.fps == 0 || (15..=240).contains(&self.fps),
            "fps inválido"
        );
        ensure!(
            self.kbps == 0 || (500..=150_000).contains(&self.kbps),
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
        if self.kbps > 0 {
            self.kbps
        } else {
            let base = auto_kbps(self.width, self.height, self.fps);
            if self.yuv444() {
                ((u64::from(base) * 135) / 100).min(100_000) as u32
            } else {
                base
            }
        }
    }
}

pub fn auto_kbps(width: u16, height: u16, fps: u16) -> u32 {
    let base_60: u64 = if height >= 2160 || width >= 3840 {
        45_000
    } else if height >= 1440 || width >= 2560 {
        25_000
    } else if height >= 1080 || width >= 1920 || (width == 0 && height == 0) {
        15_000
    } else {
        6_000
    };
    let effective_fps = u64::from(if fps == 0 { 60 } else { fps.clamp(15, 240) });
    let scaled = base_60.saturating_mul(effective_fps) / 60;
    scaled.clamp(1_500, 100_000) as u32
}

pub fn resolution_dims(preset: &str) -> (u16, u16) {
    match preset.trim().to_ascii_lowercase().as_str() {
        "720p" => (1280, 720),
        "1080p" => (1920, 1080),
        "1440p" => (2560, 1440),
        "4k" | "2160p" => (3840, 2160),
        _ => (0, 0),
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
            ext_flags: EXT_GAME_MODE | EXT_AUDIO_FEC,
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
        );
        // Auto bitrate gets +35% headroom when YUV 4:4:4 is enabled.
        let base_auto = auto_kbps(1920, 1080, 120);
        assert_eq!(
            rfd_dec.effective_kbps(),
            ((u64::from(base_auto) * 135) / 100).min(100_000) as u32
        );
        let non_444 = StreamProfile {
            flags: FLAG_LOW_LATENCY,
            kbps: 0,
            ..p
        };
        assert_eq!(non_444.effective_kbps(), base_auto);

        // Native defaults decode cleanly.
        assert_eq!(
            StreamProfile::decode(&StreamProfile::default().encode()).unwrap(),
            StreamProfile::default()
        );

        // Invalid fields rejected.
        for bad in [
            StreamProfile { width: 320, ..p },
            StreamProfile { height: 240, ..p },
            StreamProfile { fps: 10, ..p },
            StreamProfile { kbps: 100, ..p },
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
        assert_eq!(auto_kbps(1280, 720, 60), 6_000);
        assert_eq!(auto_kbps(1920, 1080, 60), 15_000);
        assert_eq!(auto_kbps(2560, 1440, 60), 25_000);
        assert_eq!(auto_kbps(3840, 2160, 60), 45_000);
        assert_eq!(auto_kbps(1920, 1080, 120), 30_000);
        assert_eq!(auto_kbps(1280, 720, 30), 3_000);
        assert_eq!(resolution_dims("720p"), (1280, 720));
        assert_eq!(resolution_dims("1080p"), (1920, 1080));
        assert_eq!(resolution_dims("1440p"), (2560, 1440));
        assert_eq!(resolution_dims("4k"), (3840, 2160));
        assert_eq!(resolution_dims("native"), (0, 0));
        assert_eq!(parse_codec("h264"), CODEC_H264);
        assert_eq!(parse_codec("hevc"), CODEC_HEVC);
        assert_eq!(parse_codec("av1"), CODEC_AV1);
        assert_eq!(parse_codec("auto"), CODEC_AUTO);
        assert_eq!(codec_name(CODEC_HEVC), "hevc");
    }
}
