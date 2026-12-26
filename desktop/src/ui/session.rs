//! Aba Sessão: estado real da conexão, apps do host e atalhos do player.
use super::{
    components::{Btn, MONO, btn, card, dot, group, heading, note, rows},
    icons::icon,
};
use crate::{Lobby, lobby_profiles::SavedDevice, ui::theme::Theme};
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, rgb};

const SHORTCUTS: [(&str, &str); 10] = [
    ("Ctrl+Alt+Shift+Z", "Liberar ou capturar o mouse"),
    ("Ctrl+Alt+Shift+M", "Alternar o mouse automático e o fixo"),
    ("Ctrl+Alt+Shift+X", "Tela cheia"),
    ("Ctrl+Alt+Shift+O", "Estatísticas ao vivo"),
    (
        "Ctrl+Alt+Shift+K",
        "Enviar ou não os atalhos do sistema ao Host",
    ),
    ("Ctrl+Alt+Shift+D", "Minimizar o player"),
    ("Ctrl+Alt+Shift+Q", "Encerrar a sessão"),
    ("Ctrl+Alt+Shift+F8", "Ligar ou silenciar o microfone"),
    (
        "Ctrl+Alt+Shift+1…6",
        "No Host: Win, Alt+Tab, Win+Tab, Win+D, Win+R, Ctrl+Shift+Esc",
    ),
    (
        "Ctrl+Alt+Shift+F10",
        "No Host: sair da cortina de privacidade",
    ),
];

impl Lobby {
    /// Último computador usado, para o botão do estado vazio.
    pub(crate) fn last_device(&self) -> Option<&SavedDevice> {
        self.saved_devices
            .devices
            .iter()
            .max_by_key(|d| d.last_connected)
    }

    pub(crate) fn render_session(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.result.is_some();
        let alert = self.client_alert.as_ref().map(|a| {
            div()
                .when(self.ui.alert_stale, |d| d.opacity(0.55))
                .child(self.alert_card(t, a, false, cx))
        });
        let body = div().flex().flex_col().gap(px(10.)).children(alert);
        if !busy {
            return body.child(self.no_session(t, cx)).into_any_element();
        }
        let ready = self.stage_connected;
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(9.))
            .child(dot(if ready { t.ok } else { t.info }, 8.))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(15.))
                    .child(self.target_name()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .truncate()
                    .child(note(t, self.client_profile_summary())),
            )
            .child(
                btn(
                    t,
                    "session-disconnect",
                    if ready { "Desconectar" } else { "Cancelar" },
                    Btn::danger().icon("power"),
                )
                .w(px(134.))
                .on_click(cx.listener(|s, _, _, cx| s.act("cancel-client", cx))),
            );
        body.child(head)
            .child(if ready {
                card(t)
                    .items_center()
                    .py(px(22.))
                    .child(icon("play", 30., t.muted))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child("Sessão ativa na janela do player"),
                    )
                    .child(note(
                        t,
                        "A imagem aparece na janela do player. Ctrl+Alt+Shift+Z libera o mouse para voltar aqui.",
                    ))
                    .when(self.relayed, |d| {
                        d.child(
                            div()
                                .text_color(rgb(t.warn))
                                .child("Conexão retransmitida: mais atraso"),
                        )
                    })
                    .into_any_element()
            } else {
                group(t)
                    .p(px(13.))
                    .child(self.stepper(t, 0., false, cx))
                    .into_any_element()
            })
            .children(self.apps_panel(t, cx))
            .child(self.shortcuts(t))
            .into_any_element()
    }

    fn no_session(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let last = self.last_device().map(|d| (d.address, d.display_name()));
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .py(px(48.))
                    .child(icon("play", 34., t.muted))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::BOLD)
                            .child("Nenhuma sessão ativa"),
                    )
                    .child(
                        div()
                            .text_color(rgb(t.muted))
                            .child(if self.host_active_session {
                                self.availability.clone()
                            } else {
                                "Conecte a um computador salvo para abrir o player.".into()
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap(px(10.))
                            .when_some(last, |d, (addr, name)| {
                                d.child(
                                    btn(
                                        t,
                                        "session-last",
                                        format!("Conectar ao {name}"),
                                        Btn::primary().lg().icon("play"),
                                    )
                                    .on_click(cx.listener(move |s, _, _, cx| s.join(addr, cx))),
                                )
                            })
                            .child(
                                btn(
                                    t,
                                    "session-computers",
                                    "Ver computadores",
                                    Btn::default().lg(),
                                )
                                .on_click(cx.listener(|s, _, _, cx| s.act("tab-client", cx))),
                            ),
                    ),
            )
            .child(self.shortcuts(t))
            .into_any_element()
    }

    fn apps_panel(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.client_catalog.names.is_empty() {
            return None;
        }
        let items: Vec<AnyElement> = self
            .client_catalog
            .names
            .iter()
            .enumerate()
            .map(|(idx, name)| {
                let running = self.client_catalog.running.contains(&idx);
                let owned = self.client_catalog.owned.contains(&idx);
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(7.))
                    .child(icon("grid", 16., t.muted))
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .child(
                        btn(t, ("cat-stop", idx), "Encerrar", Btn::danger().sm())
                            .when(!owned, |b| b.invisible())
                            .when(owned, |b| {
                                b.on_click(cx.listener(move |s, _, _, cx| {
                                    s.send_catalog_cmd(32 + idx as u8);
                                    cx.notify();
                                }))
                            }),
                    )
                    .child(
                        btn(
                            t,
                            ("cat-open", idx),
                            if running { "Retomar" } else { "Abrir" },
                            Btn::primary().sm(),
                        )
                        .w(px(84.))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.send_catalog_cmd(idx as u8);
                            cx.notify();
                        })),
                    )
                    .into_any_element()
            })
            .collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(heading(t, "BIBLIOTECA DE APPS DO HOST"))
                .child(group(t).children(rows(t, items)))
                .into_any_element(),
        )
    }

    fn shortcuts(&self, t: &Theme) -> AnyElement {
        let items: Vec<AnyElement> = SHORTCUTS
            .iter()
            .map(|(keys, what)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(13.))
                    .py(px(6.))
                    .child(
                        div()
                            .w(px(150.))
                            .flex_shrink_0()
                            .font_family(MONO)
                            .text_size(px(11.5))
                            .child(*keys),
                    )
                    .child(div().flex_1().min_w_0().child(note(t, *what)))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(heading(t, "ATALHOS DO PLAYER"))
            .child(group(t).children(rows(t, items)))
            .into_any_element()
    }
}
