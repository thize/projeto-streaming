//! Aba Cliente.
use super::{
    components::{Btn, badge, btn, card, group, heading, ibtn, input, note, rows, tag},
    icons::icon,
    state::Modal,
    theme::{RADIUS_SM, Theme, tint},
};
use crate::{
    ClientField, Lobby, format_missing_permissions_summary,
    lobby_profiles::SavedDevice,
    quick,
    settings::{AppSettings, READY_PROFILES},
};
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, relative, rgb};
use std::{net::SocketAddr, process::Command};

const STAGES: [&str; 5] = [
    "Procurando na rede",
    "Conectando ao host (UDP 4343)",
    "Autenticando o dispositivo",
    "Negociando vídeo e captura",
    "Aguardando o primeiro quadro",
];

fn tile(t: &Theme, dim: bool) -> gpui::Div {
    div()
        .size(px(34.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(9.))
        .bg(if dim {
            tint(t.panel2, 1.)
        } else {
            tint(t.accent, 0.16)
        })
        .child(icon("pc", 20., if dim { t.muted } else { t.accent }))
}

fn title_block(t: &Theme, name: String, meta: String) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(div().font_weight(FontWeight::BOLD).truncate().child(name))
        .child(note(t, meta).truncate())
}

impl Lobby {
    /// Lista de computadores salvos mostrados (mesmo limite de antes).
    pub(crate) fn listed_devices(&self) -> impl Iterator<Item = &SavedDevice> {
        let mut list: Vec<&SavedDevice> = self.saved_devices.devices.iter().collect();
        // Sem ordem congelada todos empatam e vale a ordem salva.
        list.sort_by_key(|d| self.ui.order.iter().position(|a| *a == d.address));
        list.into_iter().take(12)
    }

    pub(crate) fn found_hosts(&self) -> Vec<&quick::DiscoveredHost> {
        self.discovered
            .iter()
            .filter(|h| !self.saved_devices.contains_address(h.address))
            .take(12)
            .collect()
    }

    fn device_online(&self, address: SocketAddr) -> bool {
        match self.device_statuses.get(&address) {
            Some(p) if p.online => true,
            _ => self.discovered.iter().any(|h| h.address == address),
        }
    }

    /// Nome do computador em conexão (ou o IP).
    pub(crate) fn target_name(&self) -> String {
        let Some(addr) = self.connecting_addr else {
            return self.client_ip.clone();
        };
        self.saved_devices
            .devices
            .iter()
            .find(|d| d.address == addr)
            .map(SavedDevice::display_name)
            .or_else(|| {
                self.connecting_name
                    .clone()
                    .filter(|n| !n.trim().is_empty())
            })
            .unwrap_or_else(|| addr.ip().to_string())
    }

    pub(crate) fn render_client(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let narrow = self.ui.narrow;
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
            .child(
                div()
                    .flex()
                    .flex_col()
                    .when(!narrow, |d| d.flex_1())
                    .min_w_0()
                    .gap(px(8.))
                    .children(self.client_notices(t, cx))
                    .child(self.saved_section(t, cx))
                    .child(self.found_section(t, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .when(!narrow, |d| d.w(px(312.)).flex_shrink_0())
                    .gap(px(10.))
                    .child(self.profile_card(t, cx))
                    .child(self.ip_card(t, cx)),
            )
            .into_any_element()
    }

    fn client_notices(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Some(alert) = &self.client_alert {
            let card = self.alert_card(t, alert, false, cx);
            out.push(
                div()
                    .when(self.ui.alert_stale, |d| d.opacity(0.55))
                    .child(card)
                    .into_any_element(),
            );
        }
        if let Some((ip, name)) = &self.pin_request {
            out.push(
                card(t)
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Pedido de pareamento de {name} ({ip})")),
                    )
                    .child(
                        btn(t, "jump-host-pin", "Digitar PIN", Btn::primary().sm())
                            .on_click(cx.listener(|s, _, _, cx| s.act("tab-host", cx))),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    fn saved_section(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let online = self
            .saved_devices
            .devices
            .iter()
            .filter(|d| self.device_online(d.address))
            .count();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(heading(t, "MEUS COMPUTADORES"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(note(
                        t,
                        format!(
                            "{online} online · {} salvos",
                            self.saved_devices.devices.len()
                        ),
                    ))
                    .child(
                        btn(
                            t,
                            "scan-now",
                            if self.scanning {
                                "Verificando…"
                            } else {
                                "Atualizar"
                            },
                            Btn::ghost().sm().icon("refresh"),
                        )
                        .w(px(124.))
                        .on_click(cx.listener(|s, _, _, cx| s.act("scan-now", cx))),
                    ),
            );
        let items: Vec<AnyElement> = self
            .listed_devices()
            .enumerate()
            .map(|(i, dev)| self.device_row(t, i, dev, cx))
            .collect();
        let list = if items.is_empty() {
            group(t).child(div().px(px(12.)).py(px(14.)).child(note(
                t,
                "Nenhum computador salvo ainda. Pareie abaixo ou conecte pelo IP.",
            )))
        } else {
            group(t).children(rows(t, items))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(header)
            .child(list)
            .into_any_element()
    }

    fn device_row(
        &self,
        t: &Theme,
        i: usize,
        dev: &SavedDevice,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let addr = dev.address;
        let probe = self.device_statuses.get(&addr);
        let busy = self.result.is_some();
        let here = busy && self.connecting_addr == Some(addr);
        let online = self.device_online(addr);
        let (state, tone) = if here && self.stage_connected {
            ("Conectado", t.ok)
        } else if here {
            ("Conectando", t.info)
        } else if probe.is_some_and(|p| p.online && p.busy) {
            ("Em sessão", t.warn)
        } else if online {
            ("Online", t.ok)
        } else if probe.is_some() || self.initial_probe_done {
            ("Offline", t.muted)
        } else {
            ("Verificando", t.muted)
        };
        let mut meta = vec![addr.ip().to_string()];
        if let Some(found) = self.discovered.iter().find(|h| h.address == addr) {
            meta.push(
                if found.via_tailscale {
                    "Tailscale"
                } else {
                    "LAN"
                }
                .into(),
            );
        }
        if let Some(p) = probe {
            if let Some(ms) = p.rtt_ms.filter(|_| p.online) {
                meta.push(format!("{ms} ms"));
            }
            if p.virtual_display {
                meta.push("Monitor Virtual".into());
            }
            if p.has_password {
                meta.push("Senha".into());
            }
        }
        let missing = self
            .host_missing_permissions
            .get(&addr)
            .and_then(|v| format_missing_permissions_summary(v));
        let favorite = dev.favorite;
        let mac = dev.mac.clone().filter(|_| !online && !here);
        let connect = if here {
            btn(
                t,
                ("saved-connect", i),
                if self.stage_connected {
                    "Desconectar"
                } else {
                    "Conectando…"
                },
                if self.stage_connected {
                    Btn::danger().sm()
                } else {
                    Btn::default().sm().off(true)
                },
            )
            .when(self.stage_connected, |d| {
                d.on_click(cx.listener(|s, _, _, cx| s.act("cancel-client", cx)))
            })
        } else {
            btn(
                t,
                ("saved-connect", i),
                "Conectar",
                Btn::primary().sm().off(busy),
            )
            .when(!busy, |d| {
                d.on_click(cx.listener(move |s, _, _, cx| s.join(addr, cx)))
            })
        };
        let row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(9.))
            .child(tile(t, false))
            .child(
                title_block(t, dev.display_name(), meta.join(" · ")).when_some(
                    missing,
                    |d, text| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(t.warn))
                                .child(format!("⚠ {text}")),
                        )
                    },
                ),
            )
            .child(badge(t, state, tone))
            .child(
                div()
                    .flex()
                    .child(
                        ibtn(
                            t,
                            ("saved-fav", i),
                            if favorite { "star-fill" } else { "star" },
                            if favorite { t.warn } else { t.muted },
                            if favorite {
                                "Remover dos favoritos"
                            } else {
                                "Marcar como favorito"
                            },
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if s.ui.order.is_empty() {
                                s.ui.order = s.listed_devices().map(|d| d.address).collect();
                            }
                            if s.saved_devices.toggle_favorite(addr).is_err() {
                                s.say("Não foi possível salvar o favorito.");
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        ibtn(t, ("saved-rename", i), "edit", t.muted, "Renomear")
                            .on_click(cx.listener(move |s, _, _, cx| s.open_rename(addr, cx))),
                    )
                    .child(
                        ibtn(t, ("saved-forget", i), "trash", t.muted, "Esquecer").on_click(
                            cx.listener(move |s, _, _, cx| {
                                s.ui.modal = Some(Modal::Forget(addr));
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .when_some(mac, |d, mac| {
                d.child(
                    btn(
                        t,
                        ("saved-wake", i),
                        "Acordar",
                        Btn::default().sm().icon("power").off(busy),
                    )
                    .when(!busy, |d| {
                        d.on_click(
                            cx.listener(move |s, _, _, cx| s.wake(mac.clone(), addr.ip(), cx)),
                        )
                    }),
                )
            })
            .child(
                div()
                    .w(px(104.))
                    .flex()
                    .flex_shrink_0()
                    .child(connect.w_full()),
            );
        div()
            .flex()
            .flex_col()
            .child(row)
            .when(here && !self.stage_connected, |d| {
                d.child(self.stepper(t, 54., true, cx))
            })
            .into_any_element()
    }

    pub(crate) fn open_rename(&mut self, addr: SocketAddr, cx: &mut Context<Self>) {
        self.commit_number();
        self.rename_addr = Some(addr);
        self.rename_input = self
            .saved_devices
            .devices
            .iter()
            .find(|d| d.address == addr)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        self.focus_field = ClientField::RenameDevice;
        self.ui.modal = Some(Modal::Rename);
        cx.notify();
    }

    /// The computer may be on and only not answering the search, so "Conectar" stays available.
    pub(crate) fn wake(&mut self, mac: String, ip: std::net::IpAddr, cx: &mut Context<Self>) {
        self.say("Enviando sinal de ativação…");
        cx.notify();
        cx.spawn(async move |this, cx| {
            let ok = cx
                .background_executor()
                .spawn(async move {
                    let exe = std::env::current_exe()
                        .ok()?
                        .with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX));
                    let mut cmd = Command::new(exe);
                    quick::quiet(&mut cmd);
                    Some(
                        cmd.args(["wake", &mac, &ip.to_string()])
                            .status()
                            .ok()?
                            .success(),
                    )
                })
                .await
                .unwrap_or(false);
            let _ = this.update(cx, move |s, cx| {
                s.say(if ok {
                    "Sinal enviado. O computador leva alguns segundos para acordar."
                } else {
                    "Falha ao enviar o sinal de ativação."
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// `cancel` falso onde a tela já tem um botão de cancelar fixo (aba Sessão).
    pub(crate) fn stepper(
        &self,
        t: &Theme,
        indent: f32,
        cancel: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let step = self.stage_step.clamp(1, 5);
        let elapsed = self
            .connecting_started
            .map_or(0, |at| at.elapsed().as_secs());
        let list = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .children(STAGES.iter().enumerate().map(|(i, label)| {
                let n = i as u8 + 1;
                let done = n < step;
                let now = n == step;
                let text = if now && !self.stage_label.is_empty() {
                    self.stage_label.clone()
                } else {
                    (*label).to_owned()
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .text_color(rgb(if done || now { t.text } else { t.muted }))
                    .when(now, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(
                        div()
                            .size(px(20.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(if done {
                                t.ok
                            } else if now {
                                t.accent
                            } else {
                                t.line
                            }))
                            .when(done, |d| d.bg(rgb(t.ok)))
                            .when(now, |d| d.border_2())
                            .text_size(px(10.5))
                            .font_weight(FontWeight::BOLD)
                            .map(|d| {
                                if done {
                                    d.child(icon("check", 12., t.canvas))
                                } else {
                                    d.child(n.to_string())
                                }
                            }),
                    )
                    .child(text)
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pl(px(indent))
            .when(indent > 0., |d| d.pr(px(12.)).pb(px(12.)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .child(format!("Conectando a {}", self.target_name())),
                            )
                            .child(note(t, format!("Etapa {step}/5 · {elapsed} s"))),
                    )
                    .children(cancel.then(|| {
                        btn(t, "progress-cancel-client", "Cancelar", Btn::default().sm())
                            .on_click(cx.listener(|s, _, _, cx| s.act("cancel-client", cx)))
                    })),
            )
            .child(list)
            .child(
                div()
                    .h(px(3.))
                    .rounded_full()
                    .bg(rgb(t.line))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(f32::from(step - 1) * 0.2 + 0.12))
                            .bg(rgb(t.accent)),
                    ),
            )
            .into_any_element()
    }

    fn found_section(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.result.is_some();
        let items: Vec<AnyElement> = self
            .found_hosts()
            .into_iter()
            .enumerate()
            .map(|(i, host)| {
                let addr = host.address;
                let here = busy && self.connecting_addr == Some(addr);
                let missing = self
                    .host_missing_permissions
                    .get(&addr)
                    .and_then(|v| format_missing_permissions_summary(v));
                let tags = div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .pt(px(3.))
                    .child(tag(
                        t,
                        if host.via_tailscale {
                            "Tailscale"
                        } else {
                            "LAN"
                        },
                    ))
                    .when(host.has_password, |d| d.child(tag(t, "Senha disponível")))
                    .when(host.virtual_display, |d| d.child(tag(t, "Monitor Virtual")))
                    .when(host.busy, |d| d.child(tag(t, "Em sessão")))
                    .when(missing.is_some(), |d| {
                        d.child(tag(t, "⚠ Permissão pendente").text_color(rgb(t.warn)))
                    });
                let name = if host.name.trim().is_empty() {
                    addr.ip().to_string()
                } else {
                    host.name.clone()
                };
                let row = div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(12.))
                    .py(px(9.))
                    .child(tile(t, true))
                    .child(
                        title_block(t, name, addr.ip().to_string())
                            .child(tags)
                            .when_some(missing, |d, text| {
                                d.child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(rgb(t.warn))
                                        .child(text),
                                )
                            }),
                    )
                    .when(host.has_password, |d| {
                        d.child(
                            btn(
                                t,
                                ("lan-pw", i),
                                "Entrar com senha",
                                Btn::default().sm().off(busy),
                            )
                            .when(!busy, |b| {
                                b.on_click(cx.listener(move |s, _, _, cx| {
                                    s.commit_number();
                                    s.open_lan_password_prompt(addr, cx);
                                }))
                            }),
                        )
                    })
                    .child(
                        btn(
                            t,
                            ("lan-pair", i),
                            "Parear com PIN",
                            Btn::primary().sm().off(busy),
                        )
                        .when(!busy, |b| {
                            b.on_click(cx.listener(move |s, _, _, cx| s.join(addr, cx)))
                        }),
                    );
                div()
                    .flex()
                    .flex_col()
                    .child(row)
                    .when(here && !self.stage_connected, |d| {
                        d.child(self.stepper(t, 54., true, cx))
                    })
                    .into_any_element()
            })
            .collect();
        let list = if items.is_empty() {
            group(t).child(div().px(px(12.)).py(px(14.)).child(note(
                t,
                if self.initial_probe_done {
                    "Nenhum computador novo na rede. A busca se repete a cada 4 segundos."
                } else {
                    "Procurando computadores na rede e no Tailscale…"
                },
            )))
        } else {
            group(t).children(rows(t, items))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(heading(t, "ENCONTRADOS NA REDE / TAILSCALE"))
            .child(list)
            .into_any_element()
    }

    /// Tells what happened to the profile and, with a session open, when it starts to count.
    pub(crate) fn say_profile(&mut self, what: &str) {
        let title = self.settings.profile_title(&self.settings.profile);
        let late = if self.result.is_some() {
            " Vale na próxima conexão."
        } else {
            ""
        };
        self.toast(format!("Perfil {title} {what}.{late}"));
    }

    pub(crate) fn pick_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        self.commit_number();
        if self.settings.choose_profile(id) {
            let _ = self.settings.save();
            self.say_profile("em uso");
        }
        cx.notify();
    }

    pub(crate) fn open_profile_name(&mut self, id: Option<String>) {
        self.commit_number();
        self.ui.menu = None;
        self.rename_input = id
            .as_deref()
            .map(|id| self.settings.profile_title(id))
            .unwrap_or_default();
        self.focus_field = ClientField::RenameDevice;
        self.ui.modal = Some(Modal::ProfileName(id));
    }

    fn profile_row(
        &self,
        t: &Theme,
        id: &str,
        icon_name: &'static str,
        title: String,
        detail: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let active = self.settings.profile == id;
        let hover = tint(t.text, 0.05);
        let pick = id.to_owned();
        div()
            .id(gpui::SharedString::from(format!("profile-{id}")))
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(9.))
            .py(px(5.))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(if active {
                tint(t.accent, 0.55)
            } else {
                tint(t.accent, 0.)
            })
            .cursor_pointer()
            .when(active, |d| d.bg(tint(t.accent, 0.16)))
            .when(!active, |d| d.hover(move |s| s.bg(hover)))
            .child(icon(
                icon_name,
                16.,
                if active { t.accent } else { t.muted },
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::BOLD).child(title))
                    .child(note(t, detail).truncate()),
            )
            .on_click(cx.listener(move |s, _, _, cx| s.pick_profile(&pick, cx)))
    }

    fn profile_card(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut list: Vec<AnyElement> = Vec::new();
        for p in &READY_PROFILES {
            list.push(
                self.profile_row(t, p.id, p.icon, p.title.into(), p.detail.into(), cx)
                    .into_any_element(),
            );
        }
        if !self.settings.profiles.is_empty() {
            list.push(note(t, "Personalizados").pt(px(5.)).into_any_element());
        }
        for (i, p) in self.settings.profiles.iter().enumerate() {
            // The one in use is ahead of its copy in the list until the next save.
            let c = if p.id == self.settings.profile {
                &self.settings.client
            } else {
                &p.client
            };
            let detail = format!(
                "{} · {}",
                if c.yuv444 {
                    "Texto nítido"
                } else {
                    "Texto comum"
                },
                match c.pointer_mode.as_str() {
                    "absolute" => "mouse de desktop",
                    "relative" => "mouse de jogo",
                    _ => "mouse automático",
                }
            );
            let (edit, gone) = (p.id.clone(), p.id.clone());
            list.push(
                self.profile_row(t, &p.id, "gear", p.name.clone(), detail, cx)
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .mr(px(-5.))
                            .ml(px(-5.))
                            .child(
                                ibtn(t, ("profile-edit", i), "edit", t.muted, "Renomear").on_click(
                                    cx.listener(move |s, _, _, cx| {
                                        cx.stop_propagation();
                                        s.open_profile_name(Some(edit.clone()));
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                ibtn(t, ("profile-drop", i), "trash", t.muted, "Excluir").on_click(
                                    cx.listener(move |s, _, _, cx| {
                                        cx.stop_propagation();
                                        s.ui.modal = Some(Modal::DropProfile(gone.clone()));
                                        cx.notify();
                                    }),
                                ),
                            ),
                    )
                    .into_any_element(),
            );
        }
        let full = self.settings.profiles.len() >= AppSettings::MAX_PROFILES;
        let late = self.result.is_some() && self.session_profile != self.settings.profile;
        card(t)
            .child(div().font_weight(FontWeight::BOLD).child("Perfil rápido"))
            .child(div().flex().flex_col().gap(px(2.)).children(list))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        btn(
                            t,
                            "new-profile",
                            "Criar perfil",
                            Btn::ghost().sm().off(full),
                        )
                        .when(!full, |b| {
                            b.on_click(cx.listener(|s, _, _, cx| s.act("new-profile", cx)))
                        }),
                    )
                    .child(
                        btn(
                            t,
                            "open-client-settings",
                            "Mais ajustes",
                            Btn::ghost().sm().icon("gear"),
                        )
                        .on_click(cx.listener(|s, _, _, cx| s.act("open-client-settings", cx))),
                    ),
            )
            .when(late, |d| {
                d.child(
                    note(
                        t,
                        "A sessão aberta usa outro perfil. Este vale na próxima conexão.",
                    )
                    .text_color(rgb(t.tone_text(t.warn))),
                )
            })
            .child(note(t, self.client_profile_summary()).min_h(px(34.)))
            .into_any_element()
    }

    fn ip_card(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.result.is_some();
        let target = self.resolve_client_addr();
        let here = busy && !self.client_ip.trim().is_empty() && self.connecting_addr == target;
        // O passo a passo fica aqui quando o endereço não está em nenhuma das listas.
        let stepper_here = busy
            && !self.stage_connected
            && self.connecting_addr.is_some_and(|a| {
                !self.listed_devices().any(|d| d.address == a)
                    && !self.found_hosts().iter().any(|h| h.address == a)
            });
        let primary = if here && self.stage_connected {
            btn(t, "connect-primary", "Desconectar", Btn::danger())
                .on_click(cx.listener(|s, _, _, cx| s.act("cancel-client", cx)))
        } else {
            btn(t, "connect-primary", "Conectar", Btn::primary().off(busy)).when(!busy, |d| {
                d.on_click(cx.listener(|s, _, _, cx| s.act("connect-primary", cx)))
            })
        };
        let mut recent: Vec<&SavedDevice> = self.saved_devices.devices.iter().collect();
        recent.sort_by_key(|d| std::cmp::Reverse(d.last_connected));
        let recent: Vec<String> = recent
            .iter()
            .take(2)
            .map(|d| d.address.ip().to_string())
            .collect();
        let password: String = if self.show_client_password {
            self.client_password.clone()
        } else {
            "•".repeat(self.client_password.chars().count())
        };
        let checkbox = div()
            .id("toggle-use-password")
            .flex()
            .items_center()
            .gap(px(7.))
            .cursor_pointer()
            .child(
                div()
                    .size(px(15.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(if self.use_password { t.accent } else { t.line }))
                    .bg(rgb(if self.use_password { t.accent } else { t.field }))
                    .when(self.use_password, |d| {
                        d.child(icon("check", 11., t.on_accent))
                    }),
            )
            .child("Usar senha permanente")
            .on_click(cx.listener(|s, _, _, cx| {
                s.commit_number();
                s.act("toggle-use-password", cx)
            }));
        card(t)
            .when(self.ui.highlighted("ipform"), |d| {
                d.border_color(rgb(t.accent))
            })
            .child(div().font_weight(FontWeight::BOLD).child("Conectar por IP"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        input(
                            t,
                            "ip-input",
                            &self.client_ip,
                            self.focus_field == ClientField::Ip,
                            "Ex.: 192.168.1.50 ou 100.x.y.z",
                        )
                        .flex_1()
                        .when(self.ui.ip_error, |d| d.border_color(rgb(t.err)))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.commit_number();
                            s.act("focus-ip", cx)
                        })),
                    )
                    .child(primary.w(px(104.))),
            )
            .when(!recent.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.))
                        .child(note(t, "Recentes"))
                        .children(recent.into_iter().enumerate().map(|(i, ip)| {
                            btn(t, ("recent-ip", i), ip.clone(), Btn::ghost().sm()).on_click(
                                cx.listener(move |s, _, _, cx| {
                                    s.client_ip = ip.clone();
                                    s.ui.ip_error = false;
                                    cx.notify();
                                }),
                            )
                        })),
                )
            })
            .child(checkbox)
            .when(self.use_password, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            input(
                                t,
                                "client-pw-input",
                                &password,
                                self.focus_field == ClientField::Password,
                                "Senha permanente do host",
                            )
                            .flex_1()
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.commit_number();
                                s.act("focus-client-pw", cx)
                            })),
                        )
                        .child(
                            btn(
                                t,
                                "toggle-show-client-pw",
                                if self.show_client_password {
                                    "Ocultar"
                                } else {
                                    "Mostrar"
                                },
                                Btn::default().sm(),
                            )
                            .w(px(72.))
                            .on_click(
                                cx.listener(|s, _, _, cx| s.act("toggle-show-client-pw", cx)),
                            ),
                        ),
                )
            })
            // Com o cartão de erro na tela, a mesma frase não se repete aqui.
            .when(
                self.client_alert
                    .as_ref()
                    .is_none_or(|a| a.message != self.status),
                |d| d.child(note(t, self.status.clone()).rounded(px(RADIUS_SM))),
            )
            .when(stepper_here, |d| d.child(self.stepper(t, 0., true, cx)))
            .into_any_element()
    }
}
