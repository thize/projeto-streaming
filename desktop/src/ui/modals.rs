//! Modais: PIN do pareamento, senha do host, renomear, esquecer, revogar.
use super::{
    components::{Btn, MONO, btn, input, modal_card, modal_title, note, scrim},
    host::peer_name,
    state::Modal,
    theme::{RADIUS, Theme},
};
use crate::{ClientField, HostField, Lobby, lobby_profiles::SavedDevice};
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, rgb};
use std::{net::SocketAddr, time::Instant};

fn masked(value: &str, shown: bool) -> String {
    if shown {
        value.to_owned()
    } else {
        "•".repeat(value.chars().count())
    }
}

fn actions() -> gpui::Div {
    div().flex().flex_wrap().justify_end().gap(px(8.))
}

impl Lobby {
    /// Há um modal na tela (teclado e atalhos passam por ele primeiro).
    pub(crate) fn modal_open(&self) -> bool {
        self.pin_code.is_some()
            || (self.lan_pw_addr.is_some() && self.result.is_none())
            || self.ui.modal.is_some()
    }

    /// Fecha o modal atual. O do PIN só sai por "Cancelar".
    pub(crate) fn close_modal(&mut self) -> bool {
        if self.pin_code.is_some() {
            return false;
        }
        if self.lan_pw_addr.is_some() && self.result.is_none() {
            self.cancel_lan_password_prompt();
            return true;
        }
        match self.ui.modal.take() {
            Some(Modal::Rename | Modal::ProfileName(_)) => {
                self.rename_addr = None;
                self.rename_input.clear();
                self.focus_field = ClientField::None;
            }
            Some(Modal::HostPassword) => {
                self.host_pw_input.clear();
                self.host_pw_msg.clear();
                self.show_host_pw = false;
                self.host_focus = HostField::None;
            }
            Some(_) => {}
            None => return false,
        }
        true
    }

    /// Ação principal (Enter).
    pub(crate) fn submit_modal(&mut self, cx: &mut Context<Self>) {
        if self.pin_code.is_some() {
            return;
        }
        if self.lan_pw_addr.is_some() && self.result.is_none() {
            self.submit_lan_password(cx);
            return;
        }
        match self.ui.modal.clone() {
            Some(Modal::Rename) => {
                self.commit_rename_device();
                self.ui.modal = None;
                self.toast("Nome salvo.");
            }
            Some(Modal::Forget(addr)) => self.confirm_forget_device(addr, cx),
            Some(Modal::Revoke(peer)) => {
                self.ui.modal = None;
                self.confirm_revoke_id = Some(peer.id.clone());
                self.revoke_host_peer(peer, cx);
            }
            Some(Modal::HostPassword) => self.save_host_password(cx),
            Some(Modal::ProfileName(id)) => {
                if self.rename_input.trim().is_empty() {
                    return;
                }
                match id {
                    Some(id) => {
                        self.settings.rename_profile(&id, &self.rename_input);
                        self.toast("Nome salvo.");
                    }
                    None => {
                        self.settings.create_profile(&self.rename_input);
                        self.say_profile("criado");
                    }
                }
                let _ = self.settings.save();
                self.close_modal();
            }
            Some(Modal::DropProfile(id)) => {
                let active = self.settings.profile == id;
                self.settings.remove_profile(&id);
                let _ = self.settings.save();
                self.ui.modal = None;
                if active {
                    self.say_profile("em uso");
                } else {
                    self.toast("Perfil excluído.");
                }
            }
            None => {}
        }
        cx.notify();
    }

    fn confirm_forget_device(&mut self, addr: SocketAddr, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        self.ui.modal = None;
        self.confirm_forget = Some(addr);
        self.forget_saved(addr, cx);
        self.toast(self.status.clone());
    }

    fn device_name(&self, addr: SocketAddr) -> String {
        self.saved_devices
            .devices
            .iter()
            .find(|d| d.address == addr)
            .map(SavedDevice::display_name)
            .or_else(|| {
                self.discovered
                    .iter()
                    .find(|h| h.address == addr)
                    .map(|h| h.name.clone())
                    .filter(|n| !n.trim().is_empty())
            })
            .unwrap_or_else(|| addr.ip().to_string())
    }

    pub(crate) fn render_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(pin) = self.pin_code.clone() {
            return Some(self.pin_modal(t, pin, cx));
        }
        let card = if let Some(addr) = self.lan_pw_addr.filter(|_| self.result.is_none()) {
            self.lan_password_modal(t, addr, cx)
        } else {
            match self.ui.modal.as_ref()? {
                Modal::Rename => self.rename_modal(t, cx),
                Modal::Forget(addr) => self.forget_modal(t, *addr, cx),
                Modal::Revoke(peer) => {
                    let title = format!("Revogar {}?", peer_name(peer));
                    modal_card(t, 480.)
                        .child(modal_title(title))
                        .child(div().child(
                            "O aparelho perde o acesso imediatamente e precisa parear de novo.",
                        ))
                        .child(
                            actions()
                                .child(self.cancel_button(t, cx))
                                .child(self.submit_button(t, "Revogar", false, cx)),
                        )
                }
                Modal::HostPassword => self.host_password_modal(t, cx),
                Modal::ProfileName(id) => self.profile_name_modal(t, id.is_some(), cx),
                Modal::DropProfile(id) => {
                    let title = format!("Excluir o perfil {}?", self.settings.profile_title(id));
                    modal_card(t, 480.)
                        .child(modal_title(title))
                        .child(div().child(if self.settings.profile == *id {
                            "Os ajustes dele serão perdidos e o perfil Automático entra no lugar."
                        } else {
                            "Os ajustes dele serão perdidos."
                        }))
                        .child(
                            actions()
                                .child(self.cancel_button(t, cx))
                                .child(self.submit_button(t, "Excluir", false, cx)),
                        )
                }
            }
        };
        Some(
            scrim(72., card)
                .id("scrim")
                .on_click(cx.listener(|s, _, _, cx| {
                    s.close_modal();
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    fn cancel_button(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        btn(t, "modal-cancel", "Cancelar", Btn::default()).on_click(cx.listener(|s, _, _, cx| {
            s.close_modal();
            cx.notify();
        }))
    }

    fn submit_button(
        &self,
        t: &Theme,
        label: &'static str,
        off: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        btn(t, "modal-submit", label, Btn::primary().off(off)).when(!off, |b| {
            b.on_click(cx.listener(|s, _, _, cx| s.submit_modal(cx)))
        })
    }

    fn pin_modal(&self, t: &Theme, pin: String, cx: &mut Context<Self>) -> AnyElement {
        let compare = self.last_stage == "compare";
        let digits: Vec<char> = pin.chars().collect();
        let big = if digits.len() <= 6 {
            div().flex().gap(px(8.)).children(digits.iter().map(|d| {
                div()
                    .w(px(58.))
                    .h(px(70.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(RADIUS + 1.))
                    .bg(rgb(t.panel2))
                    .border_1()
                    .border_color(rgb(t.line))
                    .font_family(MONO)
                    .text_size(px(38.))
                    .font_weight(FontWeight::BOLD)
                    .child(d.to_string())
            }))
        } else {
            div()
                .font_family(MONO)
                .text_size(px(26.))
                .font_weight(FontWeight::BOLD)
                .child(pin.clone())
        };
        let copied = self.ui.copied("pin");
        let copy = btn(
            t,
            "pin-copy",
            if copied { "Copiado" } else { "Copiar" },
            Btn::default()
                .sm()
                .icon(if copied { "check" } else { "copy" }),
        )
        .w(px(96.))
        .on_click(cx.listener(move |s, _, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(pin.clone()));
            s.ui.copied = Some(("pin", Instant::now()));
            cx.notify();
        }));
        let card = modal_card(t, 480.)
            .child(modal_title(if compare {
                "Confirme este código no aplicativo do Host"
            } else {
                "Digite este PIN no aplicativo do Host para parear"
            }))
            .child(note(
                t,
                format!(
                    "{} · a conexão continua assim que o Host aprovar.",
                    self.target_name()
                ),
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(big)
                    .child(copy),
            )
            .child(
                actions().child(
                    btn(t, "cancel-pin", "Cancelar", Btn::default())
                        .on_click(cx.listener(|s, _, _, cx| s.act("cancel-client", cx))),
                ),
            );
        scrim(72., card).into_any_element()
    }

    fn lan_password_modal(
        &self,
        t: &Theme,
        addr: SocketAddr,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let value = masked(&self.lan_pw_input, self.show_lan_pw);
        modal_card(t, 480.)
            .child(modal_title(format!(
                "Entrar com senha em {}",
                self.device_name(addr)
            )))
            .child(note(
                t,
                "Digite a senha permanente cadastrada no host para parear e conectar sem precisar do PIN.",
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        input(
                            t,
                            "lan-pw-input",
                            &value,
                            self.focus_field == ClientField::DiscoveredPassword,
                            "Senha permanente do host",
                        )
                        .flex_1()
                        .on_click(cx.listener(|s, _, _, cx| s.act("focus-lan-pw", cx))),
                    )
                    .child(
                        btn(
                            t,
                            "lan-pw-show",
                            if self.show_lan_pw {
                                "Ocultar"
                            } else {
                                "Mostrar"
                            },
                            Btn::default().sm(),
                        )
                        .w(px(72.))
                        .on_click(cx.listener(|s, _, _, cx| s.act("toggle-show-lan-pw", cx))),
                    ),
            )
            .child(
                div()
                    .min_h(px(18.))
                    .text_size(px(12.))
                    .text_color(rgb(t.err))
                    .child(self.lan_pw_error.clone().unwrap_or_default()),
            )
            .child(
                actions()
                    .child(self.cancel_button(t, cx))
                    .child(self.submit_button(t, "Conectar", false, cx)),
            )
    }

    fn rename_modal(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        modal_card(t, 480.)
            .child(modal_title("Renomear computador"))
            .child(note(t, "O nome aparece só neste computador."))
            .child(
                input(
                    t,
                    "rename-input",
                    &self.rename_input,
                    self.focus_field == ClientField::RenameDevice,
                    "Nome",
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    s.focus_field = ClientField::RenameDevice;
                    cx.notify();
                })),
            )
            .child(
                actions()
                    .child(self.cancel_button(t, cx))
                    .child(self.submit_button(t, "Salvar", false, cx)),
            )
    }

    fn profile_name_modal(
        &self,
        t: &Theme,
        rename: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let current = self.settings.profile_title(&self.settings.profile);
        let (title, text, button) = if rename {
            (
                "Renomear perfil",
                "O nome aparece só neste computador.".to_owned(),
                "Salvar",
            )
        } else {
            (
                "Criar perfil",
                format!(
                    "Começa com os ajustes de {current}. O que você mudar depois fica salvo nele."
                ),
                "Criar",
            )
        };
        modal_card(t, 480.)
            .child(modal_title(title))
            .child(note(t, text))
            .child(
                input(
                    t,
                    "profile-input",
                    &self.rename_input,
                    self.focus_field == ClientField::RenameDevice,
                    "Ex.: Notebook, Edição de vídeo",
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    s.focus_field = ClientField::RenameDevice;
                    cx.notify();
                })),
            )
            .child(
                actions()
                    .child(self.cancel_button(t, cx))
                    .child(self.submit_button(t, button, self.rename_input.trim().is_empty(), cx)),
            )
    }

    fn forget_modal(
        &self,
        t: &Theme,
        addr: SocketAddr,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let busy = self.result.is_some();
        modal_card(t, 480.)
            .child(modal_title(format!("Esquecer {}?", self.device_name(addr))))
            .child(div().child("O dispositivo e o vínculo salvo neste computador serão removidos."))
            .when(busy, |d| {
                d.child(note(t, "Encerre a sessão antes de esquecer um computador."))
            })
            .child(
                actions()
                    .child(self.cancel_button(t, cx))
                    .child(self.submit_button(t, "Esquecer", busy, cx)),
            )
    }

    fn host_password_modal(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let value = masked(&self.host_pw_input, self.show_host_pw);
        modal_card(t, 480.)
            .child(modal_title("Senha permanente do host"))
            .child(note(
                t,
                "Use de 4 a 128 caracteres sem espaços nas pontas. Permite que novos clientes pareiem sozinhos na primeira conexão, sem digitar PIN.",
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        input(
                            t,
                            "host-pw-input",
                            &value,
                            self.host_focus == HostField::PermanentPassword,
                            "Nova senha",
                        )
                        .flex_1()
                        .on_click(cx.listener(|s, _, _, cx| s.act("focus-host-pw", cx))),
                    )
                    .child(
                        btn(
                            t,
                            "toggle-show-host-pw",
                            if self.show_host_pw {
                                "Ocultar"
                            } else {
                                "Mostrar"
                            },
                            Btn::default().sm(),
                        )
                        .w(px(72.))
                        .on_click(cx.listener(|s, _, _, cx| s.act("toggle-show-host-pw", cx))),
                    ),
            )
            .child(
                div()
                    .min_h(px(18.))
                    .text_size(px(12.))
                    .text_color(rgb(t.muted))
                    .child(self.host_pw_msg.clone()),
            )
            .child(
                actions()
                    .child(self.cancel_button(t, cx))
                    .child(self.submit_button(t, "Salvar", false, cx)),
            )
    }
}
