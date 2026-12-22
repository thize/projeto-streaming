//! Teclado das camadas que ficam por cima: busca, lista suspensa e campo numérico.
use super::state::NumKind;
use crate::Lobby;
use gpui::{Context, KeyDownEvent};

fn typed(event: &KeyDownEvent) -> Option<&str> {
    let key = event.keystroke.key.as_str();
    event
        .keystroke
        .key_char
        .as_deref()
        .or((key.len() == 1).then_some(key))
}

impl Lobby {
    /// Devolve `true` quando a tecla já foi consumida.
    pub(crate) fn overlay_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let key = event.keystroke.key.as_str();
        let cmd = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        let alt = event.keystroke.modifiers.alt;
        if self.ui.palette.is_some() {
            self.palette_key(event, cx);
        } else if cmd && key == "k" {
            self.toggle_palette();
        } else if self.ui.menu.is_some() && key == "escape" {
            self.ui.menu = None;
        } else if let Some(edit) = self.ui.number.as_mut() {
            match key {
                "enter" | "tab" => self.commit_number(),
                "escape" => self.ui.number = None,
                "backspace" => {
                    if std::mem::take(&mut edit.fresh) {
                        edit.text.clear();
                    } else {
                        edit.text.pop();
                    }
                }
                _ if cmd || alt => {}
                _ => {
                    let decimal = edit.kind == NumKind::Bitrate;
                    for ch in typed(event).unwrap_or_default().chars() {
                        if !(ch.is_ascii_digit() || decimal && matches!(ch, '.' | ',')) {
                            continue;
                        }
                        if std::mem::take(&mut edit.fresh) {
                            edit.text.clear();
                        }
                        if edit.text.len() < 5 {
                            edit.text.push(ch);
                        }
                    }
                }
            }
        } else {
            return false;
        }
        cx.notify();
        true
    }

    fn palette_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let cmd = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        let text = match key {
            "escape" => {
                self.ui.palette = None;
                return;
            }
            "k" if cmd => {
                self.ui.palette = None;
                return;
            }
            "up" => return self.palette_move(-1),
            "down" => return self.palette_move(1),
            "enter" => {
                let index = self.ui.palette.as_ref().map_or(0, |p| p.index);
                if let Some(item) = self.palette_items().into_iter().nth(index) {
                    self.run_item(item.run, cx);
                }
                return;
            }
            "v" if cmd => cx.read_from_clipboard().and_then(|i| i.text()),
            "backspace" => None,
            _ if cmd || event.keystroke.modifiers.alt => return,
            _ => match typed(event) {
                Some(text) => Some(text.to_owned()),
                None => return,
            },
        };
        if let Some(palette) = self.ui.palette.as_mut() {
            match text {
                Some(text) => palette.query.extend(
                    text.chars()
                        .filter(|c| !c.is_control())
                        .take(64usize.saturating_sub(palette.query.chars().count())),
                ),
                None => {
                    palette.query.pop();
                }
            }
            palette.index = 0;
            self.ui.palette_scroll.scroll_to_item(0);
        }
    }
}
