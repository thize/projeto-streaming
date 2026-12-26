//! Estado que existe só para a interface.
use super::logs::Logs;
use crate::{Lobby, quick};
use gpui::{Bounds, Pixels, ScrollHandle};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    net::SocketAddr,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NumKind {
    Width,
    Height,
    Scale,
    Fps,
    Bitrate,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Scope {
    #[default]
    Client,
    Host,
}

#[derive(Clone)]
pub(crate) enum Modal {
    Rename,
    Forget(SocketAddr),
    Revoke(quick::HostPeer),
    HostPassword,
    /// Creates a profile (`None`) or renames one of the person.
    ProfileName(Option<String>),
    DropProfile(String),
}

#[derive(Default)]
pub(crate) struct Palette {
    pub query: String,
    pub index: usize,
}

/// Campo numérico em edição. `fresh` = valor ainda "selecionado": o 1º dígito substitui.
pub(crate) struct Editing {
    pub kind: NumKind,
    pub text: String,
    pub fresh: bool,
}

#[derive(Default)]
pub(crate) struct State {
    pub menu: Option<&'static str>,
    pub modal: Option<Modal>,
    pub palette: Option<Palette>,
    pub palette_scroll: ScrollHandle,
    pub scope: Scope,
    pub cat: usize,
    pub highlight: Option<(&'static str, Instant)>,
    pub toast: Option<(String, Instant)>,
    pub number: Option<Editing>,
    pub catalog_path: String,
    pub err_open: HashSet<String>,
    pub dev_open: HashSet<String>,
    /// Ordem congelada dos computadores salvos: favoritar não move a linha clicada até sair da aba.
    pub order: Vec<SocketAddr>,
    pub copied: Option<(&'static str, Instant)>,
    pub ip_error: bool,
    /// Erro da tentativa anterior mantido no lugar enquanto a nova conexão não responde.
    pub alert_stale: bool,
    /// Área desenhada das barras deslizantes e dos gatilhos de lista.
    pub bounds: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    /// Há alteração de controle deslizante ainda não gravada.
    pub dirty: bool,
    pub logs: Logs,
    /// Tema efetivo e largura estreita, atualizados a cada desenho.
    pub dark: bool,
    pub narrow: bool,
}

impl State {
    pub(crate) fn toggle_menu(&mut self, key: &'static str) {
        self.menu = (self.menu != Some(key)).then_some(key);
    }

    pub(crate) fn highlighted(&self, key: &str) -> bool {
        self.highlight.is_some_and(|(k, _)| k == key)
    }

    pub(crate) fn copied(&self, key: &str) -> bool {
        self.copied.is_some_and(|(k, _)| k == key)
    }

    pub(crate) fn expire(&mut self) -> bool {
        let mut changed = false;
        if self
            .toast
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(3200))
        {
            self.toast = None;
            changed = true;
        }
        if self
            .copied
            .is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(1800))
        {
            self.copied = None;
            changed = true;
        }
        if self
            .highlight
            .is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(2200))
        {
            self.highlight = None;
            changed = true;
        }
        changed
    }
}

impl Lobby {
    pub(crate) fn toast(&mut self, message: impl Into<String>) {
        self.ui.toast = Some((message.into(), Instant::now()));
    }

    /// Mostra a mensagem do cliente também como aviso temporário (resposta a um clique).
    pub(crate) fn say(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.toast(message.clone());
        self.status = message;
    }

    /// Idem para o host.
    pub(crate) fn say_host(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.toast(message.clone());
        self.availability = message;
    }

    pub(crate) fn flush_settings(&mut self) {
        if std::mem::take(&mut self.ui.dirty) {
            let _ = self.settings.save();
        }
    }

    fn number_value(&self, kind: NumKind) -> String {
        let c = &self.settings.client;
        match kind {
            NumKind::Width => c.custom_width.to_string(),
            NumKind::Height => c.custom_height.to_string(),
            NumKind::Scale => c.resolution_scale.to_string(),
            NumKind::Fps => c.fps.to_string(),
            NumKind::Bitrate => mbps_text(if c.bitrate_kbps == 0 {
                self.auto_bitrate_kbps()
            } else {
                c.bitrate_kbps
            }),
        }
    }

    pub(crate) fn focus_number(&mut self, kind: NumKind) {
        if self.ui.number.as_ref().is_some_and(|e| e.kind == kind) {
            return;
        }
        self.commit_number();
        self.focus_field = crate::ClientField::None;
        self.host_focus = crate::HostField::None;
        self.ui.number = Some(Editing {
            kind,
            text: self.number_value(kind),
            fresh: true,
        });
    }

    pub(crate) fn commit_number(&mut self) {
        let Some(edit) = self.ui.number.take() else {
            return;
        };
        if edit.fresh {
            return;
        }
        if apply_number(&mut self.settings.client, edit.kind, &edit.text) {
            let _ = self.settings.save();
        }
    }
}

/// Valor digitado → ajuste válido. Entrada inválida não muda nada.
pub(crate) fn apply_number(
    c: &mut crate::settings::ClientSettings,
    kind: NumKind,
    text: &str,
) -> bool {
    let text = text.trim().replace(',', ".");
    match kind {
        NumKind::Width => match text.parse::<u16>() {
            Ok(w) if (640..=7680).contains(&w) => c.custom_width = w & !1,
            _ => return false,
        },
        NumKind::Height => match text.parse::<u16>() {
            Ok(h) if (360..=4320).contains(&h) => c.custom_height = h & !1,
            _ => return false,
        },
        NumKind::Scale => match text.parse::<u16>() {
            Ok(v) => c.resolution_scale = v.clamp(50, 200),
            Err(_) => return false,
        },
        NumKind::Fps => match text.parse::<u16>() {
            Ok(v) => c.fps = v.clamp(10, 500),
            Err(_) => return false,
        },
        NumKind::Bitrate => match text.parse::<f64>() {
            Ok(v) if v.is_finite() && v > 0.0 => {
                c.bitrate_kbps = (v * 1000.0).round().clamp(500.0, 500_000.0) as u32;
            }
            _ => return false,
        },
    }
    true
}

pub(crate) fn mbps_text(kbps: u32) -> String {
    if kbps.is_multiple_of(1000) {
        (kbps / 1000).to_string()
    } else {
        format!("{:.1}", f64::from(kbps) / 1000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_numbers_are_validated_and_clamped() {
        let mut c = crate::settings::AppSettings::default().client;
        assert!(apply_number(&mut c, NumKind::Width, "1921"));
        assert_eq!(c.custom_width, 1920);
        assert!(!apply_number(&mut c, NumKind::Height, "100"));
        assert!(apply_number(&mut c, NumKind::Scale, "999"));
        assert_eq!(c.resolution_scale, 200);
        assert!(apply_number(&mut c, NumKind::Fps, "1"));
        assert_eq!(c.fps, 10);
        assert!(apply_number(&mut c, NumKind::Bitrate, "12,5"));
        assert_eq!(c.bitrate_kbps, 12_500);
        assert!(!apply_number(&mut c, NumKind::Bitrate, ""));
        assert_eq!(mbps_text(12_500), "12.5");
        assert_eq!(mbps_text(20_000), "20");
    }
}
