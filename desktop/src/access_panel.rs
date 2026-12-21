use super::{Lobby, Theme};
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, rgb};
use std::process::Command;
#[derive(Clone, serde::Deserialize)]
pub struct Peer {
    id: String,
    profile: String,
    revision: String,
}
#[derive(Default)]
pub struct Panel {
    peers: Vec<Peer>,
    selected: usize,
    pending: bool,
    busy: bool,
    message: String,
}
fn command() -> anyhow::Result<Command> {
    let path =
        std::env::current_exe()?.with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX));
    let mut c = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c.stdin(std::process::Stdio::null());
    Ok(c)
}
fn refresh(revoke: Option<Peer>) -> anyhow::Result<Vec<Peer>> {
    if let Some(p) = revoke {
        let reply = command()?
            .args(["revoke-peer", &p.id, &p.revision])
            .output()?;
        anyhow::ensure!(
            reply.status.success(),
            "A autorização mudou ou o cofre recusou a revogação."
        );
    }
    let list = command()?.arg("permissions").output()?;
    anyhow::ensure!(list.status.success(), "Cofre indisponível.");
    Ok(serde_json::from_slice(&list.stdout)?)
}
impl Lobby {
    pub(super) fn access_action(&mut self, key: &str, cx: &mut Context<Self>) {
        self.mic = false;
        if self.panel.as_ref().is_some_and(|p| p.busy) {
            return;
        }
        if self.panel.is_some() && matches!(key, "p" | "escape") {
            self.panel = None;
            cx.notify();
            return;
        }
        let panel = self.panel.get_or_insert_with(Default::default);
        let count = panel.peers.len();
        let mut revoke = None;
        match key {
            "p" | "r" => {}
            "up" | "down" if count > 0 => {
                panel.selected = (panel.selected + if key == "up" { count - 1 } else { 1 }) % count;
                panel.pending = false;
                cx.notify();
                return;
            }
            "x" if count > 0 => {
                panel.pending = !panel.pending;
                cx.notify();
                return;
            }
            "enter" if panel.pending => {
                revoke = panel.peers.get(panel.selected).cloned();
            }
            _ => return,
        }
        panel.pending = false;
        panel.busy = true;
        panel.message = "Consultando o cofre…".into();
        cx.notify();
        let deleting = revoke.is_some();
        let task = cx
            .background_executor()
            .spawn(async move { refresh(revoke) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, move |lobby, cx| {
                let Some(panel) = lobby.panel.as_mut() else {
                    return;
                };
                panel.busy = false;
                panel.selected = 0;
                panel.peers.clear();
                panel.message = match result {
                    Ok(list) => {
                        panel.peers = list;
                        if deleting {
                            "Acesso revogado. Sessões ativas serão encerradas.".into()
                        } else if panel.peers.is_empty() {
                            "Nenhum cliente autorizado neste host.".into()
                        } else {
                            "Use as setas para selecionar um cliente.".into()
                        }
                    }
                    Err(e) => e.to_string(),
                };
                cx.notify();
            });
        })
        .detach();
    }
}
impl Panel {
    pub fn render(&self, lobby: &Lobby, theme: Theme, cx: &mut Context<Lobby>) -> AnyElement {
        let who = self.peers.get(self.selected);
        let id = who.map_or_else(
            || "Sem seleção".into(),
            |p| {
                format!(
                    "{} / {}   ·   {}",
                    self.selected + 1,
                    self.peers.len(),
                    p.id
                )
            },
        );
        let profile = match who.map(|p| p.profile.as_str()) {
            Some("Voice") => "Visualização, controle e microfone",
            Some("Play") => "Visualização e controle",
            Some("Desktop") => "Tela, teclado, atalhos, mouse e controles de jogo",
            Some("Mouse") => "Tela inteira e mouse enquanto o launcher estiver aberto",
            Some("View") => "Somente visualização",
            _ => "—",
        };
        let mut buttons = vec![("p", "Voltar"), ("r", "Atualizar")];
        if who.is_some() {
            buttons.extend([
                ("up", "Anterior"),
                ("down", "Próximo"),
                ("x", if self.pending { "Cancelar" } else { "Revogar" }),
            ]);
        }
        if self.pending {
            buttons = vec![("x", "Cancelar"), ("enter", "Confirmar revogação")];
        }
        div()
            .track_focus(&lobby.focus)
            .on_key_down(
                cx.listener(|s, e: &gpui::KeyDownEvent, _, cx| s.act(&e.keystroke.key, cx)),
            )
            .size_full()
            .bg(rgb(theme.canvas))
            .text_color(rgb(theme.text))
            .flex()
            .flex_col()
            .child(
                div()
                    .bg(rgb(theme.card))
                    .border_b_1()
                    .border_color(rgb(theme.line))
                    .px_4()
                    .py_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Stream"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme.dim))
                                    .child("/ Clientes autorizados"),
                            ),
                    )
                    .child(
                        div()
                            .id("access-back-top")
                            .cursor_pointer()
                            .rounded_md()
                            .px_3()
                            .py_1()
                            .text_sm()
                            .bg(rgb(theme.soft))
                            .border_1()
                            .border_color(rgb(theme.line))
                            .hover(move |s| s.bg(rgb(theme.hover)))
                            .child("Voltar")
                            .on_click(cx.listener(|s, _, _, cx| s.act("p", cx))),
                    ),
            )
            .child(
                div().flex_1().p_4().child(
                    div()
                        .bg(rgb(theme.card))
                        .border_1()
                        .border_color(rgb(theme.line))
                        .rounded_lg()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Clientes autorizados"),
                        )
                        .child(
                            div()
                                .rounded_md()
                                .bg(rgb(if self.pending {
                                    theme.danger_soft
                                } else {
                                    theme.accent_soft
                                }))
                                .border_1()
                                .border_color(rgb(if self.pending {
                                    theme.danger
                                } else {
                                    theme.line
                                }))
                                .p_3()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().font_weight(FontWeight::SEMIBOLD).text_sm().child(id))
                                .child(div().text_xs().text_color(rgb(theme.dim)).child(profile)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(if self.pending {
                                    theme.danger
                                } else {
                                    theme.dim
                                }))
                                .child(if self.pending {
                                    "Revogar o acesso deste cliente e encerrar a sessão?".to_owned()
                                } else {
                                    self.message.clone()
                                }),
                        )
                        .child(
                            div()
                                .border_t_1()
                                .border_color(rgb(theme.line))
                                .pt_3()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .children(buttons.into_iter().map(|(key, label)| {
                                    let is_danger = key == "enter" || (key == "x" && !self.pending);
                                    div()
                                        .id(key)
                                        .px_3()
                                        .py_2()
                                        .text_sm()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .border_1()
                                        .border_color(rgb(theme.line))
                                        .bg(rgb(if is_danger {
                                            theme.danger_soft
                                        } else {
                                            theme.soft
                                        }))
                                        .text_color(rgb(if is_danger {
                                            theme.danger
                                        } else {
                                            theme.text
                                        }))
                                        .hover(move |s| s.bg(rgb(theme.hover)))
                                        .child(label)
                                        .on_click(cx.listener(move |s, _, _, cx| s.act(key, cx)))
                                })),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme.dim))
                                .child("X revogar ou cancelar  ·  Enter confirmar  ·  Esc voltar"),
                        ),
                ),
            )
            .into_any_element()
    }
}
