//! Aba "Este PC" / "Este Mac".
use super::{
    components::{Btn, MONO, badge, btn, card, group, heading, note, rows, switch, tip},
    icons::icon,
    shell::HERE,
    state::Modal,
    theme::{RADIUS, RADIUS_SM, Theme, tint},
};
use crate::{HostField, Lobby, classify_route_ip, quick};
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, rgb};
use std::net::SocketAddr;

pub(crate) const GRANTS: [(&str, &str, u32); 6] = [
    ("Controle", "mouse", quick::PERM_CONTROL),
    ("Mic", "mic", quick::PERM_MICROPHONE),
    ("Webcam", "cam", quick::PERM_WEBCAM),
    ("Clipboard", "clip", quick::PERM_CLIPBOARD),
    ("Monitor Virtual", "pc", quick::PERM_DISPLAY),
    ("Apps", "grid", quick::PERM_APPS),
];

pub(crate) fn peer_name(peer: &quick::HostPeer) -> String {
    if peer.name.is_empty() {
        peer.id.clone()
    } else {
        peer.name.clone()
    }
}

fn peer_role(mask: u32) -> &'static str {
    if mask == quick::PERM_ALL {
        "Controle completo"
    } else if mask & quick::PERM_CONTROL != 0 {
        "Permissões personalizadas"
    } else if mask == 0 {
        "Só visualizar"
    } else {
        "Sem controle (extras ativos)"
    }
}

impl Lobby {
    pub(crate) fn render_host(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        // Com o erro no cartão acima, a linha de atividade só repetiria a mesma frase.
        let repeated = !self.host_active_session
            && self
                .host_alert
                .as_ref()
                .is_some_and(|a| a.message == self.availability);
        let top = if self.pin_request.is_some() {
            Some(self.pairing_card(t, cx))
        } else if self.request.is_some() {
            Some(self.legacy_request_card(t, cx))
        } else {
            (!repeated).then(|| self.activity_line(t, cx))
        };
        let narrow = self.ui.narrow;
        let left = div()
            .flex()
            .flex_col()
            .when(!narrow, |d| d.flex_1())
            .min_w_0()
            .gap(px(8.))
            .child(heading(
                t,
                if cfg!(target_os = "macos") {
                    "ENDEREÇOS DESTE MAC · ACEITA QUALQUER IP"
                } else {
                    "ENDEREÇOS DESTE PC · ACEITA QUALQUER IP"
                },
            ))
            .child(self.address_chips(t, cx))
            .child(self.password_block(t, cx));
        let right = div()
            .flex()
            .flex_col()
            .when(!narrow, |d| d.flex_1())
            .min_w_0()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(heading(t, "DISPOSITIVOS PAREADOS"))
                    .child(
                        btn(
                            t,
                            "host-refresh-peers",
                            "Atualizar",
                            Btn::ghost().sm().icon("refresh"),
                        )
                        .on_click(cx.listener(|s, _, _, cx| s.act("host-refresh-peers", cx))),
                    ),
            )
            .child(self.peer_list(t, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .when_some(self.host_alert.as_ref(), |d, alert| {
                d.child(self.alert_card(t, alert, true, cx))
            })
            .children(top)
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .map(|d| {
                        if narrow {
                            d.flex_col()
                        } else {
                            d.items_start()
                        }
                    })
                    .child(left)
                    .child(right),
            )
            .when_some(self.devices.preview.clone(), |d, img| {
                d.child(
                    group(t)
                        .p(px(13.))
                        .gap(px(8.))
                        .child(note(t, "Webcam do cliente (prévia)"))
                        .child(gpui::img(img).w(px(160.)).h(px(90.))),
                )
            })
            .into_any_element()
    }

    fn activity_line(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let live = self.host_active_session;
        // Sem recado do serviço (nunca iniciado), a linha diz a situação em vez de ficar vazia.
        let message = if !self.availability.is_empty() {
            self.availability.clone()
        } else if self.listener.is_some() {
            "Recebendo conexões".to_owned()
        } else {
            format!("Pausado. {HERE} não recebe conexões; use ▷ no topo para retomar.")
        };
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .min_h(px(45.))
            .px(px(13.))
            .py(px(8.))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(if live {
                tint(t.info, 0.5)
            } else {
                tint(t.line, 1.)
            })
            .when(live, |d| d.child(super::components::dot(t.info, 8.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(live, |d| d.font_weight(FontWeight::BOLD))
                    .text_color(rgb(if live { t.text } else { t.muted }))
                    .child(message),
            )
            .when(live, |d| {
                d.child(
                    btn(t, "host-interrupt", "Interromper", Btn::danger().sm())
                        .tooltip(tip(
                            "Reinicia o serviço do Host, o que encerra a sessão atual",
                        ))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.available();
                            s.toast("Sessão interrompida.");
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    fn legacy_request_card(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let code = self.request.clone().unwrap_or_default();
        let choice = |id: &'static str, label: &'static str, style: Btn, cx: &mut Context<Self>| {
            btn(t, id, label, style).on_click(cx.listener(move |s, _, _, cx| s.act(id, cx)))
        };
        card(t)
            .border_color(rgb(t.warn))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child("Pedido de acesso de um cliente antigo"),
                    )
                    .child(badge(t, format!("código {code}"), t.warn)),
            )
            .child(note(t, self.availability.clone()))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(choice("desktop", "Controle completo", Btn::primary(), cx))
                    .child(choice("allow", "Tela e mouse", Btn::default(), cx))
                    .child(choice("view", "Só visualizar", Btn::default(), cx))
                    .child(choice("deny", "Recusar", Btn::danger(), cx)),
            )
            .into_any_element()
    }

    fn pairing_card(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (ip, name) = self.pin_request.clone().unwrap_or_default();
        let focused = self.host_focus == HostField::Pin;
        let digits: Vec<char> = self.host_pin_input.chars().collect();
        let complete = digits.len() == 4;
        let boxes = div()
            .id("host-pin-input")
            .flex()
            .gap(px(8.))
            .cursor_text()
            .children((0..4).map(|i| {
                let current = focused && i == digits.len().min(3);
                div()
                    .w(px(46.))
                    .h(px(54.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(9.))
                    .bg(rgb(t.field))
                    .border_1()
                    .border_color(rgb(if current { t.accent } else { t.line }))
                    .font_family(MONO)
                    .text_size(px(26.))
                    .font_weight(FontWeight::BOLD)
                    .child(digits.get(i).map(char::to_string).unwrap_or_default())
            }))
            .on_click(cx.listener(|s, _, _, cx| {
                s.commit_number();
                s.act("focus-host-pin", cx)
            }));
        let grants = div()
            .grid()
            .grid_cols(if self.ui.narrow { 2 } else { 3 })
            .gap(px(6.))
            .children(GRANTS.iter().enumerate().map(|(i, &(label, _, bit))| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .px(px(9.))
                    .py(px(5.))
                    .rounded(px(RADIUS_SM))
                    .border_1()
                    .border_color(rgb(t.line))
                    .bg(rgb(t.panel))
                    .child(label)
                    .child(
                        switch(t, ("pin-perm", i), self.host_pin_perms & bit != 0).on_click(
                            cx.listener(move |s, _, _, cx| {
                                s.host_pin_perms ^= bit;
                                cx.notify();
                            }),
                        ),
                    )
            }));
        card(t)
            .bg(rgb(t.panel2))
            .border_color(rgb(t.accent))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child(format!("Pedido de pareamento · {name}")),
                    )
                    .child(badge(t, ip, t.warn)),
            )
            .child(note(
                t,
                "Digite o PIN de 4 dígitos exibido na tela do cliente.",
            ))
            .child(div().flex().child(boxes))
            .child(grants)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        btn(
                            t,
                            "pin-confirm",
                            "Autorizar e Conectar",
                            Btn::primary().off(!complete),
                        )
                        .when(complete, |b| {
                            b.on_click(cx.listener(|s, _, _, cx| s.act("pin-confirm", cx)))
                        }),
                    )
                    .child(
                        btn(t, "pin-deny", "Recusar", Btn::default())
                            .on_click(cx.listener(|s, _, _, cx| s.act("pin-deny", cx))),
                    ),
            )
            .into_any_element()
    }

    fn address_chips(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let non_loopback: Vec<SocketAddr> = self
            .routes
            .iter()
            .copied()
            .filter(|a| !a.ip().is_loopback())
            .collect();
        let routes = if non_loopback.is_empty() {
            self.routes.clone()
        } else {
            non_loopback
        };
        let chip = |label: &str, value: String| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(RADIUS_SM))
                .border_1()
                .bg(rgb(t.panel2))
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(t.muted))
                        .child(label.to_uppercase()),
                )
                .child(
                    div()
                        .font_family(MONO)
                        .text_size(px(12.))
                        .whitespace_nowrap()
                        .child(value),
                )
        };
        let chips = routes.into_iter().enumerate().map(|(i, route)| {
            let ip = route.ip().to_string();
            let copied = self.copied_ip.as_ref().is_some_and(|(last, _)| *last == ip);
            let value = ip.clone();
            let accent = t.accent;
            chip(classify_route_ip(route.ip()), ip)
                .id(("host-ip-chip", i))
                .cursor_pointer()
                .border_color(rgb(if copied { t.ok } else { t.line }))
                .when(!copied, |d| d.hover(move |s| s.border_color(rgb(accent))))
                .tooltip(tip(if copied {
                    "Copiado"
                } else {
                    "Copiar endereço"
                }))
                .child(icon(
                    if copied { "check" } else { "copy" },
                    12.,
                    if copied { t.ok } else { t.muted },
                ))
                .on_click(cx.listener(move |s, _, _, cx| s.copy_host_ip(value.clone(), cx)))
        });
        group(t)
            .px(px(13.))
            .py(px(10.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(chips)
                    .child(chip("UDP", "4343".into()).border_color(rgb(t.line))),
            )
            .into_any_element()
    }

    fn password_block(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let on = self.host_pw_configured;
        group(t)
            .px(px(13.))
            .py(px(10.))
            .gap(px(8.))
            .when(self.ui.highlighted("host-password"), |d| {
                d.border_color(rgb(t.accent))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child("Senha permanente do host"),
                    )
                    .child(badge(
                        t,
                        if on { "Ativa" } else { "Desativada" },
                        if on { t.ok } else { t.muted },
                    )),
            )
            .child(div().text_color(rgb(t.muted)).child(
                "Permite que novos clientes pareiem sozinhos na primeira conexão, sem digitar PIN.",
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        btn(
                            t,
                            "host-pw-open",
                            if on {
                                "Alterar senha…"
                            } else {
                                "Definir senha…"
                            },
                            if on {
                                Btn::default().sm().icon("lock")
                            } else {
                                Btn::primary().sm().icon("lock")
                            },
                        )
                        .w(px(150.))
                        .on_click(cx.listener(|s, _, _, cx| s.open_host_password(cx))),
                    )
                    .child(
                        btn(t, "host-pw-remove", "Remover", Btn::danger().sm())
                            .when(!on, |b| b.invisible())
                            .when(on, |b| {
                                b.on_click(cx.listener(|s, _, _, cx| s.act("host-pw-remove", cx)))
                            }),
                    ),
            )
            .when(!self.host_pw_msg.is_empty(), |d| {
                d.child(note(t, self.host_pw_msg.clone()))
            })
            .into_any_element()
    }

    pub(crate) fn open_host_password(&mut self, cx: &mut Context<Self>) {
        self.commit_number();
        self.host_pw_input.clear();
        self.host_pw_msg.clear();
        self.show_host_pw = false;
        self.host_focus = HostField::PermanentPassword;
        self.ui.modal = Some(Modal::HostPassword);
        cx.notify();
    }

    fn peer_list(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let items: Vec<AnyElement> = self
            .host_peers
            .iter()
            .enumerate()
            .map(|(i, peer)| self.peer_row(t, i, peer, cx))
            .collect();
        if items.is_empty() {
            return group(t)
                .child(
                    div()
                        .px(px(13.))
                        .py(px(14.))
                        .child(note(t, "Nenhum dispositivo pareado ainda.")),
                )
                .into_any_element();
        }
        group(t).children(rows(t, items)).into_any_element()
    }

    fn peer_row(
        &self,
        t: &Theme,
        i: usize,
        peer: &quick::HostPeer,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mask = peer.perms_mask();
        let open = self.ui.dev_open.contains(&peer.id);
        let id = peer.id.clone();
        let hover = tint(t.text, 0.07);
        let main = div()
            .id(("peer-row", i))
            .flex()
            .flex_1()
            .min_w(px(130.))
            .items_center()
            .gap(px(9.))
            .px(px(6.))
            .py(px(3.))
            .rounded(px(RADIUS_SM))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(icon("pc", 17., t.text))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .child(peer_name(peer)),
                    )
                    .child(note(t, peer_role(mask))),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                if !s.ui.dev_open.remove(&id) {
                    s.ui.dev_open.insert(id.clone());
                }
                cx.notify();
            }));
        let icons =
            div()
                .flex()
                .flex_shrink_0()
                .gap(px(2.))
                .children(
                    GRANTS
                        .iter()
                        .enumerate()
                        .map(|(bit_index, &(label, name, bit))| {
                            let on = mask & bit != 0;
                            let peer = peer.clone();
                            let border = t.muted;
                            div()
                                .id(("peer-perm", i * 16 + bit_index))
                                .relative()
                                .size(px(24.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(tint(t.line, 0.))
                                .cursor_pointer()
                                .when(on, |d| d.bg(tint(t.accent, 0.15)))
                                .hover(move |s| s.border_color(rgb(border)))
                                .tooltip(tip(format!(
                                    "{label}: {} · clique para {}",
                                    if on { "permitido" } else { "bloqueado" },
                                    if on { "bloquear" } else { "permitir" }
                                )))
                                .child(icon(name, 14., if on { t.accent } else { t.muted }))
                                .when(!on, |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .top(px(1.))
                                            .left(px(1.))
                                            .child(icon("strike", 20., t.muted)),
                                    )
                                })
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.toggle_host_peer_perm(peer.clone(), bit, cx);
                                }))
                        }),
                );
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .pl(px(6.))
            .pr(px(8.))
            .py(px(7.))
            .child(main)
            .child(icons);
        let pills = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(
                GRANTS
                    .iter()
                    .enumerate()
                    .map(|(bit_index, &(label, name, bit))| {
                        let on = mask & bit != 0;
                        let peer = peer.clone();
                        div()
                            .id(("peer-pill", i * 16 + bit_index))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .px(px(9.))
                            .py(px(2.))
                            .rounded_full()
                            .border_1()
                            .border_color(if on {
                                tint(t.accent, 0.45)
                            } else {
                                tint(t.line, 1.)
                            })
                            .when(on, |d| d.bg(tint(t.accent, 0.15)))
                            .text_size(px(11.5))
                            .text_color(rgb(if on { t.text } else { t.muted }))
                            .cursor_pointer()
                            .child(icon(name, 12., if on { t.accent } else { t.muted }))
                            .child(label)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.toggle_host_peer_perm(peer.clone(), bit, cx);
                            }))
                    }),
            );
        let revoke = peer.clone();
        div()
            .flex()
            .flex_col()
            .rounded(px(RADIUS))
            .child(row)
            .when(open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .px(px(12.))
                        .pb(px(10.))
                        .child(note(t, format!("Perfil {} · {}", peer.profile, peer.id)))
                        .child(pills)
                        .child(
                            div().flex().child(
                                btn(
                                    t,
                                    ("peer-revoke", i),
                                    "Revogar acesso…",
                                    Btn::danger().sm().icon("trash"),
                                )
                                .on_click(cx.listener(
                                    move |s, _, _, cx| {
                                        s.ui.modal = Some(Modal::Revoke(revoke.clone()));
                                        cx.notify();
                                    },
                                )),
                            ),
                        ),
                )
            })
            .into_any_element()
    }
}
