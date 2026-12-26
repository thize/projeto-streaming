//! Busca global (⌘K / Ctrl+K / "/").
use super::{
    components::{MONO, note, scrim},
    host::peer_name,
    icons::icon,
    state::{Palette, Scope},
    theme::{Theme, tint},
};
use crate::{Lobby, lobby_profiles::SavedDevice, settings::READY_PROFILES};
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, rgb};
use std::{net::SocketAddr, time::Instant};

#[derive(Clone)]
pub(crate) enum Run {
    Tab(&'static str),
    Connect(SocketAddr),
    Pair(SocketAddr),
    Device(String),
    Setting(Scope, usize, &'static str),
    Profile(String),
    Action(&'static str),
}

#[derive(Clone)]
pub(crate) struct Item {
    pub group: &'static str,
    pub icon: &'static str,
    pub title: String,
    pub sub: String,
    pub run: Run,
}

/// (título, categoria do Cliente ou 5 = Host, chave do destaque)
const SETTINGS: [(&str, usize, &str); 33] = [
    ("Monitor no Host", 0, "display"),
    ("Resolução", 0, "resolution"),
    ("Escala de resolução", 0, "scale"),
    ("Tela cheia sem bordas", 0, "fullscreen"),
    ("Taxa de quadros (FPS)", 1, "fps"),
    ("Bitrate", 1, "bitrate"),
    ("Prioridade do vídeo", 1, "session"),
    ("Codec de vídeo", 1, "codec"),
    ("Texto nítido (YUV 4:4:4)", 1, "yuv444"),
    ("10 bits", 1, "hdr cor"),
    ("V-Sync", 1, "vsync"),
    ("Frame Pacing", 1, "pacing"),
    ("Overlay de estatísticas", 1, "overlay"),
    ("Ouvir som do computador", 2, "audio"),
    ("Tocar o som só aqui", 2, "mute-host"),
    ("Canais de áudio", 2, "channels"),
    ("Modo do mouse", 3, "mouse"),
    ("Atalhos do sistema no Host", 3, "shortcuts"),
    ("Área de transferência", 4, "clipboard"),
    ("Biblioteca de aplicativos", 4, "library"),
    ("Webcam", 4, "webcam"),
    ("Modo Debug & logs de sessão", 4, "debug"),
    ("Monitor físico padrão", 5, "host-screen"),
    ("Cortina de privacidade", 5, "host-cover"),
    ("Teto máximo de bitrate", 5, "host-bitrate"),
    ("Encoder de hardware", 5, "host-encoder"),
    ("Enviar som do computador", 5, "host-audio"),
    ("Saída da voz do cliente", 5, "host-mic"),
    ("Receber conexões ao abrir o app", 5, "host-auto"),
    ("Permissão padrão ao parear", 5, "host-grant"),
    ("Biblioteca autorizada (EXT1)", 5, "host-catalog"),
    ("Restaurar tela", 5, "host-restore"),
    ("Monitor Virtual", 5, "host-vd"),
];

/// Minúsculas e sem acentos, para "configuracoes" achar "Configurações".
pub(crate) fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'ê' | 'è' => 'e',
            'í' | 'ì' | 'î' => 'i',
            'ó' | 'ô' | 'õ' | 'ò' => 'o',
            'ú' | 'ü' | 'ù' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

pub(crate) fn matches(query: &str, haystack: &str) -> bool {
    let haystack = fold(haystack);
    fold(query)
        .split_whitespace()
        .all(|word| haystack.contains(word))
}

impl Lobby {
    pub(crate) fn toggle_palette(&mut self) {
        self.commit_number();
        self.ui.menu = None;
        if self.ui.palette.take().is_none() {
            self.ui.palette = Some(Palette::default());
        }
    }

    fn all_items(&self) -> Vec<Item> {
        let item = |group, icon, title: String, sub: String, run| Item {
            group,
            icon,
            title,
            sub,
            run,
        };
        let mut out = Vec::new();
        let here = if cfg!(target_os = "macos") {
            "Este Mac"
        } else {
            "Este PC"
        };
        for (icon_name, title, key) in [
            ("pc", "Cliente", "tab-client"),
            ("shield", here, "tab-host"),
            ("play", "Sessão", "tab-session"),
            ("gear", "Configurações", "tab-settings"),
            ("term", "Logs & Diagnóstico", "tab-logs"),
        ] {
            out.push(item(
                "Abas",
                icon_name,
                title.to_owned(),
                String::new(),
                Run::Tab(key),
            ));
        }
        for dev in &self.saved_devices.devices {
            out.push(item(
                "Computadores",
                "pc",
                SavedDevice::display_name(dev),
                format!("Conectar · {}", dev.address.ip()),
                Run::Connect(dev.address),
            ));
        }
        for host in self.found_hosts() {
            out.push(item(
                "Encontrados na rede",
                "pc",
                host.name.clone(),
                format!("Parear com PIN · {}", host.address.ip()),
                Run::Pair(host.address),
            ));
        }
        for peer in &self.host_peers {
            out.push(item(
                "Dispositivos pareados",
                "shield",
                peer_name(peer),
                "Permissões".to_owned(),
                Run::Device(peer.id.clone()),
            ));
        }
        let ready = READY_PROFILES.iter().map(|p| (p.id, p.icon, p.title));
        let custom = &self.settings.profiles;
        let custom = custom.iter().map(|p| (p.id.as_str(), "gear", &*p.name));
        for (id, icon_name, title) in ready.chain(custom) {
            out.push(item(
                "Perfis",
                icon_name,
                format!("Perfil {title}"),
                if self.settings.profile == id {
                    "Em uso".to_owned()
                } else {
                    String::new()
                },
                Run::Profile(id.to_owned()),
            ));
        }
        let listening = self.listener.is_some();
        let mut actions: Vec<(&str, &str, &str)> = vec![
            if listening {
                ("pause", "Pausar recebimento de conexões", "disable")
            } else {
                ("play", "Retomar recebimento de conexões", "enable")
            },
            ("refresh", "Atualizar busca na rede", "scan-now"),
            ("gear", "Criar perfil", "new-profile"),
            ("term", "Abrir pasta de logs", "open-logs"),
            ("chart", "Rodar diagnóstico", "diagnose"),
            ("copy", "Exportar log (copiar)", "export-logs"),
            ("chart", "Abrir benchmark visual", "open-benchmark"),
            ("sun", "Alternar tema claro/escuro", "toggle-theme"),
        ];
        if self.result.is_some() {
            actions.push(("power", "Desconectar sessão", "cancel-client"));
        }
        for (icon_name, title, key) in actions {
            out.push(item(
                "Ações",
                icon_name,
                title.to_owned(),
                String::new(),
                Run::Action(key),
            ));
        }
        for (title, cat, key) in SETTINGS {
            let (scope, cat, sub) = if cat == 5 {
                (Scope::Host, 0, "Host".to_owned())
            } else {
                (
                    Scope::Client,
                    cat,
                    format!("Cliente · {}", super::config::CLIENT_CATS[cat]),
                )
            };
            out.push(item(
                "Ajustes",
                "gear",
                title.to_owned(),
                sub,
                Run::Setting(scope, cat, key),
            ));
        }
        out
    }

    pub(crate) fn palette_items(&self) -> Vec<Item> {
        let query = self
            .ui
            .palette
            .as_ref()
            .map(|p| p.query.as_str())
            .unwrap_or_default();
        self.all_items()
            .into_iter()
            .filter(|i| {
                // Sem texto, mostra o essencial; os ajustes aparecem ao digitar.
                if query.trim().is_empty() {
                    i.group != "Ajustes"
                } else {
                    matches(query, &format!("{} {} {}", i.title, i.sub, i.group))
                }
            })
            .collect()
    }

    pub(crate) fn run_item(&mut self, run: Run, cx: &mut Context<Self>) {
        self.ui.palette = None;
        match run {
            Run::Tab(key) => self.act(key, cx),
            Run::Connect(addr) => {
                self.act("tab-client", cx);
                self.join(addr, cx);
            }
            Run::Pair(addr) => {
                self.act("tab-client", cx);
                self.join(addr, cx);
            }
            Run::Device(id) => {
                self.act("tab-host", cx);
                self.ui.dev_open.insert(id);
            }
            Run::Setting(scope, cat, key) => {
                self.act("tab-settings", cx);
                self.set_scope(scope, cx);
                self.ui.cat = cat;
                self.ui.highlight = Some((key, Instant::now()));
            }
            Run::Profile(id) => self.pick_profile(&id, cx),
            Run::Action("export-logs") => self.export_logs(cx),
            Run::Action("toggle-theme") => self.toggle_theme(),
            Run::Action("diagnose") => {
                self.act("tab-logs", cx);
                self.run_diagnose(cx);
            }
            Run::Action(key) => self.act(key, cx),
        }
        cx.notify();
    }

    /// Posição do item selecionado na lista, contando os títulos de grupo.
    fn palette_child(items: &[Item], index: usize) -> usize {
        let mut groups = 0;
        let mut last = "";
        for item in items.iter().take(index + 1) {
            if item.group != last {
                last = item.group;
                groups += 1;
            }
        }
        index + groups
    }

    pub(crate) fn palette_move(&mut self, delta: isize) {
        let items = self.palette_items();
        if items.is_empty() {
            return;
        }
        if let Some(p) = &mut self.ui.palette {
            let len = items.len() as isize;
            p.index = ((p.index as isize + delta).rem_euclid(len)) as usize;
            self.ui
                .palette_scroll
                .scroll_to_item(Self::palette_child(&items, p.index));
        }
    }

    pub(crate) fn render_palette(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let palette = self.ui.palette.as_ref()?;
        let items = self.palette_items();
        let index = palette.index.min(items.len().saturating_sub(1));
        let mut list: Vec<AnyElement> = Vec::new();
        let mut last = "";
        for (i, item) in items.into_iter().enumerate() {
            if item.group != last {
                last = item.group;
                list.push(
                    div()
                        .px(px(10.))
                        .pt(px(8.))
                        .pb(px(3.))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(t.muted))
                        .child(item.group.to_uppercase())
                        .into_any_element(),
                );
            }
            let hover = tint(t.accent, 0.12);
            let run = item.run.clone();
            list.push(
                div()
                    .id(("palette-item", i))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(i == index, |d| d.bg(tint(t.accent, 0.20)))
                    .hover(move |s| s.bg(hover))
                    .child(icon(item.icon, 15., t.muted))
                    .child(div().flex_1().min_w_0().truncate().child(item.title))
                    .child(note(t, item.sub).flex_shrink_0())
                    .on_click(cx.listener(move |s, _, _, cx| s.run_item(run.clone(), cx)))
                    .into_any_element(),
            );
        }
        let empty = list.is_empty();
        let query = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(14.))
            .h(px(46.))
            .border_b_1()
            .border_color(rgb(t.line))
            .child(icon("search", 15., t.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(15.))
                    .when(palette.query.is_empty(), |d| d.text_color(rgb(t.muted)))
                    .child(if palette.query.is_empty() {
                        "|Buscar computadores, ajustes, ações…".to_owned()
                    } else {
                        format!("{}|", palette.query)
                    }),
            )
            .child(
                div()
                    .px(px(5.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(t.line))
                    .font_family(MONO)
                    .text_size(px(10.5))
                    .text_color(rgb(t.muted))
                    .child("esc"),
            );
        let card = div()
            .id("palette")
            .occlude()
            .w(px(560.))
            .max_w_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .overflow_hidden()
            .bg(rgb(t.panel))
            .border_1()
            .border_color(rgb(t.line))
            .shadow_lg()
            .text_color(rgb(t.text))
            .child(query)
            .child(
                div()
                    .id("palette-list")
                    .flex()
                    .flex_col()
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .track_scroll(&self.ui.palette_scroll)
                    .p(px(6.))
                    .children(list)
                    .when(empty, |d| {
                        d.child(div().p(px(10.)).child(note(t, "Nada encontrado.")))
                    }),
            );
        Some(
            scrim(64., card)
                .id("palette-scrim")
                .on_click(cx.listener(|s, _, _, cx| {
                    s.ui.palette = None;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ignores_accents_and_needs_every_word() {
        assert!(matches("configuracoes", "Configurações Abas"));
        assert!(matches("teto bitrate", "Teto máximo de bitrate Host"));
        assert!(!matches("teto audio", "Teto máximo de bitrate Host"));
        assert!(matches("", "qualquer"));
    }
}
