//! Janela: barra lateral, barra superior, corpo e sobreposições.
use super::{
    components::{Btn, btn, card, dot, ibtn},
    icons::icon,
    theme::{Theme, mix, tint},
};
use crate::{Lobby, ViewTab};
use gpui::{
    AnyElement, Context, FontWeight, Window, WindowControlArea, div, prelude::*, px, relative, rgb,
    rgba, svg,
};

/// No Windows a janela não tem barra nativa: os botões e o desfoque são nossos.
pub(crate) const WIN_CHROME: bool = cfg!(windows);

/// Largura dos três botões da janela.
const CAPTION_W: f32 = 120.;

/// Botões da janela no lugar da barra nativa; o clique é tratado pelo próprio Windows.
fn caption(t: &Theme, window: &Window) -> AnyElement {
    let max = if window.is_maximized() {
        "win-restore"
    } else {
        "win-max"
    };
    let cells = [
        ("win-min", "win-min", WindowControlArea::Min),
        ("win-max", max, WindowControlArea::Max),
        ("win-close", "win-close", WindowControlArea::Close),
    ]
    .map(|(id, glyph, area)| {
        let close = area == WindowControlArea::Close;
        let hover = if close {
            tint(0xe81123, 1.)
        } else {
            tint(t.text, 0.10)
        };
        let ink = if close { 0xffffff } else { t.text };
        div()
            .id(id)
            .group(id)
            .w(px(CAPTION_W / 3.))
            .h(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .window_control_area(area)
            .hover(move |s| s.bg(hover))
            .child(icon(glyph, 12., t.muted).group_hover(id, move |s| s.text_color(rgb(ink))))
    });
    div()
        .absolute()
        .top_0()
        .right_0()
        .flex()
        .children(cells)
        .into_any_element()
}

/// Telas sem barra superior ganham uma faixa para arrastar e os botões da janela.
fn framed(t: &Theme, window: &Window, content: AnyElement) -> AnyElement {
    if !WIN_CHROME {
        return content;
    }
    div()
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .bg(rgb(t.canvas))
        .text_color(rgb(t.text))
        .child(
            div()
                .h(px(30.))
                .flex_shrink_0()
                .window_control_area(WindowControlArea::Drag),
        )
        .child(div().flex_1().min_h_0().child(content))
        .child(caption(t, window))
        .into_any_element()
}

/// Brilho do canto inferior esquerdo do protótipo (420 × 320, destaque a 9%).
fn glow(t: &Theme) -> AnyElement {
    div()
        .absolute()
        .left_0()
        .bottom_0()
        .child(
            svg()
                .path("fx/glow.svg")
                .w(px(420.))
                .h(px(320.))
                .text_color(tint(t.accent, 0.09)),
        )
        .into_any_element()
}

pub(crate) const HERE: &str = if cfg!(target_os = "macos") {
    "Este Mac"
} else {
    "Este PC"
};

const NAV: [(ViewTab, &str, &str); 5] = [
    (ViewTab::Client, "tab-client", "pc"),
    (ViewTab::Host, "tab-host", "shield"),
    (ViewTab::Session, "tab-session", "play"),
    (ViewTab::Settings, "tab-settings", "gear"),
    (ViewTab::Logs, "tab-logs", "term"),
];

fn title(tab: ViewTab) -> &'static str {
    match tab {
        ViewTab::Client => "Cliente",
        ViewTab::Host => HERE,
        ViewTab::Session => "Sessão",
        ViewTab::Settings => "Configurações",
        ViewTab::Logs => "Logs & Diagnóstico",
    }
}

/// Situação do host, na ordem de importância.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HostState {
    Permission,
    PinPending,
    InSession,
    Listening,
    Paused,
}

pub(crate) fn host_state(permission: bool, pin: bool, session: bool, listening: bool) -> HostState {
    match () {
        () if permission => HostState::Permission,
        () if pin => HostState::PinPending,
        () if session => HostState::InSession,
        () if listening => HostState::Listening,
        () => HostState::Paused,
    }
}

impl Lobby {
    fn host_state(&self) -> HostState {
        let permission = self.host_alert.as_ref().is_some_and(|a| {
            a.code.starts_with("permission-missing") || a.code.starts_with("host-missing-")
        });
        host_state(
            permission,
            self.pin_request.is_some() || self.request.is_some(),
            self.host_active_session,
            self.listener.is_some() || self.sharing.is_some(),
        )
    }

    pub(crate) fn toggle_theme(&mut self) {
        self.settings.theme = if self.ui.dark { "light" } else { "dark" }.into();
        if self.settings.save().is_err() {
            self.toast("Não foi possível salvar o tema.");
        }
    }

    fn sidebar(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let narrow = self.ui.narrow;
        let brand = div()
            .window_control_area(WindowControlArea::Drag)
            .flex()
            .items_center()
            .gap(px(9.))
            .px(px(6.))
            .when(narrow, |d| d.justify_center().px_0())
            .child(
                div()
                    .size(px(30.))
                    .flex_shrink_0()
                    .rounded(px(8.))
                    .bg(rgb(t.accent))
                    .border_t_1()
                    .border_color(rgba(0xffffff55)),
            )
            .when(!narrow, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().font_weight(FontWeight::BOLD).child("Stream"))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(t.muted))
                                .child(format!("{HERE} · {}", env!("CARGO_PKG_VERSION"))),
                        ),
                )
            });
        let busy = self.result.is_some() || self.host_active_session;
        let items = NAV.iter().map(|&(tab, action, icon_name)| {
            let active = self.tab == tab;
            let color = if active {
                mix(t.accent, t.text, 0.80)
            } else {
                t.muted
            };
            let hover = tint(t.text, 0.08);
            let text = t.text;
            div()
                .id(action)
                .relative()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(8.))
                .cursor_pointer()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(color))
                .when(active, |d| d.bg(tint(t.accent, 0.18)))
                .when(!active, |d| {
                    d.hover(move |s| s.bg(hover).text_color(rgb(text)))
                })
                .when(narrow, |d| {
                    d.justify_center()
                        .tooltip(super::components::tip(title(tab)))
                })
                .child(icon(icon_name, 17., color))
                .when(!narrow, |d| d.child(div().flex_1().child(title(tab))))
                .when(tab == ViewTab::Session && busy, |d| {
                    if narrow {
                        d.child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .child(dot(t.info, 6.)),
                        )
                    } else {
                        d.child(dot(t.info, 7.))
                    }
                })
                .on_click(cx.listener(move |s, _, _, cx| s.act(action, cx)))
        });
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(if narrow { 62. } else { 212. }))
            .h_full()
            .gap(px(14.))
            .px(px(10.))
            .py(px(14.))
            // No Windows passa um pouco mais do fundo, para o desfoque aparecer.
            .bg(tint(t.panel, if WIN_CHROME { 0.80 } else { 0.86 }))
            .border_r_1()
            .border_color(rgb(t.line))
            .child(brand)
            .child(div().flex().flex_col().gap(px(2.)).children(items))
            .into_any_element()
    }

    fn top_bar(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (label, tone) = match self.host_state() {
            HostState::Permission => ("⚠ Falta permissão", t.warn),
            HostState::PinPending => ("PIN pendente", t.info),
            HostState::InSession => ("Em sessão", t.info),
            HostState::Listening => ("Recebendo conexões", t.ok),
            HostState::Paused => ("Pausado", t.muted),
        };
        let listening = self.listener.is_some();
        let pill = div()
            .id("host-status")
            .w(px(190.))
            .h(px(24.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.))
            .rounded_full()
            .border_1()
            .border_color(rgb(t.line))
            .bg(tint(tone, 0.14))
            .text_color(rgb(t.tone_text(tone)))
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .cursor_pointer()
            .occlude()
            .tooltip(super::components::tip(self.availability.clone()))
            .child(dot(tone, 7.))
            .child(label)
            .on_click(cx.listener(|s, _, _, cx| s.act("tab-host", cx)));
        div()
            .h(px(52.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .when(WIN_CHROME, |d| d.pr(px(CAPTION_W + 8.)))
            .window_control_area(WindowControlArea::Drag)
            .border_b_1()
            .border_color(rgb(t.line))
            .bg(rgb(t.panel))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::BOLD)
                    .whitespace_nowrap()
                    .child(title(self.tab)),
            )
            .child(div().flex_1())
            .child(pill)
            .child(
                ibtn(
                    t,
                    "host-pause",
                    if listening { "pause" } else { "play" },
                    t.muted,
                    if listening {
                        "Pausar o Host"
                    } else {
                        "Retomar o Host"
                    },
                )
                .occlude()
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.act(if listening { "disable" } else { "enable" }, cx)
                })),
            )
            .child(div().w(px(1.)).h(px(20.)).bg(rgb(t.line)))
            .child(
                ibtn(
                    t,
                    "open-search",
                    "search",
                    t.muted,
                    if cfg!(target_os = "macos") {
                        "Buscar em tudo (⌘K ou /)"
                    } else {
                        "Buscar em tudo (Ctrl+K ou /)"
                    },
                )
                .occlude()
                .on_click(cx.listener(|s, _, _, cx| {
                    s.toggle_palette();
                    cx.notify();
                })),
            )
            .child(
                ibtn(
                    t,
                    "toggle-theme",
                    if t.dark { "sun" } else { "moon" },
                    t.muted,
                    if t.dark {
                        "Mudar para tema claro"
                    } else {
                        "Mudar para tema escuro"
                    },
                )
                .occlude()
                .on_click(cx.listener(|s, _, _, cx| {
                    s.toggle_theme();
                    cx.notify();
                })),
            )
            .into_any_element()
    }

    fn toast_view(&self) -> Option<AnyElement> {
        let (message, _) = self.ui.toast.as_ref()?;
        Some(
            div()
                .absolute()
                .bottom(px(18.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px(px(40.))
                .child(
                    div()
                        .px(px(15.))
                        .py(px(9.))
                        .rounded(px(10.))
                        .bg(rgba(0x0a0b0fe0))
                        .text_color(rgb(0xf0f0f4))
                        .shadow_lg()
                        .child(message.clone()),
                )
                .into_any_element(),
        )
    }

    /// Execução com argumentos (biblioteca): lista simples, como antes.
    fn render_library(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let picked = &self.library.hosts[self.selected];
        let hosts = self.library.hosts.iter().enumerate().map(|(i, host)| {
            let addr = host.address;
            let selected = self.selected == i;
            let playing = self.active.contains(&addr);
            div()
                .id(("library-host", i))
                .cursor_pointer()
                .flex()
                .justify_between()
                .items_center()
                .px(px(12.))
                .py(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(if selected { t.accent } else { t.line }))
                .when(selected, |d| d.bg(tint(t.accent, 0.14)))
                .child(format!(
                    "{}{}",
                    if host.favorite { "★  " } else { "" },
                    if host.name.is_empty() {
                        addr.to_string()
                    } else {
                        host.name.clone()
                    }
                ))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if playing { t.ok } else { t.accent }))
                        .child(if playing {
                            "● Em reprodução"
                        } else {
                            "Conectar →"
                        }),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = i;
                    this.act("enter", cx)
                }))
        });
        let toggles = [
            ("f", "Favorito", picked.favorite),
            ("o", "Overlay", picked.overlay),
            ("a", "Áudio", picked.listen),
            ("m", "Microfone", self.settings.client.microphone),
            ("w", "Acordar", false),
            ("p", "Acessos", false),
        ]
        .into_iter()
        .map(|(key, label, on)| {
            btn(
                t,
                key,
                label,
                if on { Btn::primary() } else { Btn::default() },
            )
            .on_click(cx.listener(move |s, _, _, cx| s.act(key, cx)))
        });
        div()
            .id("library-scroll")
            .size_full()
            .overflow_y_scroll()
            .p(px(16.))
            .child(
                card(t)
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::BOLD)
                            .child("Computadores"),
                    )
                    .children(hosts)
                    .child(div().flex().flex_wrap().gap(px(8.)).children(toggles))
                    .child(div().text_color(rgb(t.muted)).child(self.status.clone())),
            )
            .into_any_element()
    }
}

impl gpui::Render for Lobby {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::resolve(window, &self.settings.theme);
        self.devices.release(window);
        if let Some(panel) = &self.panel {
            return framed(&t, window, panel.render(self, t, cx));
        }
        self.ui.dark = t.dark;
        self.ui.narrow = window.viewport_size().width < px(1000.);
        let root = div()
            .track_focus(&self.focus)
            .on_key_down(
                cx.listener(|s, event: &gpui::KeyDownEvent, _, cx| s.handle_key(event, cx)),
            )
            .size_full()
            .relative()
            .flex()
            .text_color(rgb(t.text))
            .text_size(px(13.))
            // O padrão do GPUI (1,618) deixa tudo mais alto que o protótipo.
            .line_height(relative(1.35));
        if std::env::args_os().len() != 1 {
            let library = root.bg(rgb(t.canvas)).child(self.render_library(&t, cx));
            return framed(&t, window, library.into_any_element());
        }
        let content = match self.tab {
            ViewTab::Client => self.render_client(&t, cx),
            ViewTab::Host => self.render_host(&t, cx),
            ViewTab::Session => self.render_session(&t, cx),
            ViewTab::Settings => self.render_config(&t, cx),
            ViewTab::Logs => self.render_logs(&t, cx),
        };
        let sidebar = self.sidebar(&t, cx);
        let top = self.top_bar(&t, cx);
        let modal = self.render_modal(&t, cx);
        let palette = self.render_palette(&t, cx);
        // A barra lateral é translúcida, então o fundo opaco começa depois dela.
        let sidebar_w = if !WIN_CHROME {
            0.
        } else if self.ui.narrow {
            62.
        } else {
            212.
        };
        root.child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .left(px(sidebar_w))
                .bg(rgb(t.canvas)),
        )
        .child(glow(&t))
        .child(sidebar)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(top)
                .child(
                    div()
                        .id(("body", self.tab as usize))
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(px(16.))
                        .child(content),
                ),
        )
        .children(modal)
        .children(palette)
        .children(self.toast_view())
        .children(WIN_CHROME.then(|| caption(&t, window)))
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_pill_priority() {
        assert_eq!(host_state(true, true, true, true), HostState::Permission);
        assert_eq!(host_state(false, true, true, true), HostState::PinPending);
        assert_eq!(host_state(false, false, true, true), HostState::InSession);
        assert_eq!(host_state(false, false, false, true), HostState::Listening);
        assert_eq!(host_state(false, false, false, false), HostState::Paused);
    }
}
