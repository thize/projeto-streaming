//! Tokens da UI 1 (Obsidian Native) com a paleta da UI 9, claro e escuro.
use gpui::{Hsla, Window, WindowAppearance, rgb};

pub(crate) const RADIUS: f32 = 11.;
pub(crate) const RADIUS_SM: f32 = 7.;

#[derive(Clone, Copy)]
pub(crate) struct Theme {
    pub dark: bool,
    pub canvas: u32,
    pub panel: u32,
    pub panel2: u32,
    pub field: u32,
    pub line: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub on_accent: u32,
    pub ok: u32,
    pub warn: u32,
    pub err: u32,
    pub info: u32,
}

/// Mistura opaca: `share` é a fração de `a` (equivale a color-mix em sRGB).
pub(crate) fn mix(a: u32, b: u32, share: f32) -> u32 {
    let channel = |shift: u32| {
        let x = ((a >> shift) & 0xff) as f32;
        let y = ((b >> shift) & 0xff) as f32;
        ((x * share + y * (1. - share)).round() as u32).min(255) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Cor com transparência.
pub(crate) fn tint(color: u32, alpha: f32) -> Hsla {
    Hsla::from(rgb(color)).opacity(alpha)
}

impl Theme {
    pub(crate) fn dark() -> Self {
        Self {
            dark: true,
            canvas: 0x17181d,
            panel: 0x202127,
            panel2: 0x2b2d35,
            field: 0x17181d,
            line: 0x3a3c47,
            text: 0xf0f0f4,
            muted: 0x9b9da9,
            accent: 0xff6a3d,
            on_accent: 0x1e0a02,
            ok: 0x3fd68b,
            warn: 0xf7b541,
            err: 0xff6b70,
            info: 0x6fb4ff,
        }
    }

    pub(crate) fn light() -> Self {
        Self {
            dark: false,
            canvas: 0xf0f0f4,
            panel: 0xfbfbfd,
            panel2: 0xf0f0f4,
            field: 0xffffff,
            line: 0xdbdce3,
            text: 0x1a1b21,
            muted: 0x5f616d,
            accent: 0xc2410c,
            on_accent: 0xffffff,
            ok: 0x127a48,
            warn: 0x925b00,
            err: 0xc62a35,
            info: 0x1c6ec4,
        }
    }

    /// `choice` vem das configurações: "light", "dark" ou qualquer outra coisa para seguir o sistema.
    pub(crate) fn resolve(window: &Window, choice: &str) -> Self {
        match choice {
            "light" => Self::light(),
            "dark" => Self::dark(),
            _ => match window.appearance() {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
                _ => Self::light(),
            },
        }
    }

    /// Texto colorido legível sobre um fundo suave do mesmo tom.
    pub(crate) fn tone_text(&self, tone: u32) -> u32 {
        mix(tone, self.text, 0.72)
    }
}
