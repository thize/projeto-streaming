//! Short notices of a session, shown over the image and in the app.
#![allow(dead_code)]

/// The number is what the window gets. It matches `quickNotice` in macos/MetalPlayer.mm and
/// windows/native.cpp, and `HostPanel.notices` in macos/Host.swift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Notice {
    TooBig = 16,
    OneFile = 17,
    Outdated = 18,
    MicrophoneLost = 19,
    MicrophoneBack = 20,
}

impl Notice {
    pub const ALL: [Self; 5] = [
        Self::TooBig,
        Self::OneFile,
        Self::Outdated,
        Self::MicrophoneLost,
        Self::MicrophoneBack,
    ];

    pub fn text(self) -> &'static str {
        match self {
            Self::TooBig => "Grande demais para copiar (limite de 3,9 MB)",
            Self::OneFile => "Só dá para copiar um arquivo por vez",
            Self::Outdated => "Atualize o Stream no outro computador para copiar textos grandes",
            Self::MicrophoneLost => "Microfone desconectado",
            Self::MicrophoneBack => "Microfone de volta",
        }
    }

    /// The status line the app reads.
    pub fn line(self) -> String {
        format!("notice {}", self as u8)
    }

    pub fn read(line: &str) -> Option<Self> {
        let code = line.strip_prefix("notice ")?.parse::<u8>().ok()?;
        Self::ALL.into_iter().find(|notice| *notice as u8 == code)
    }
}

#[test]
fn notices_survive_the_status_line() {
    for notice in Notice::ALL {
        assert_eq!(Notice::read(&notice.line()), Some(notice));
        assert!(!notice.text().is_empty());
    }
    for line in ["notice", "notice 2", "notice 15", "notice 21", "notice x"] {
        assert_eq!(Notice::read(line), None);
    }
}
