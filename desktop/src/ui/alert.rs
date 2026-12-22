//! Cartão de erro neutro: no máximo 2 ações, com o resto em "Detalhes".
use super::{
    components::{Btn, MONO, btn, ibtn, tip},
    icons::icon,
    theme::{RADIUS, Theme, tint},
};
use crate::{AlertAction, AlertKind, Lobby, UiAlert, session_log};
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, rgb};
use std::time::Instant;

pub(crate) fn report(alert: &UiAlert) -> String {
    let mut text = format!(
        "Stream {} · {}\n{} [{}]\n{}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        alert.title,
        alert.code,
        alert.message
    );
    if let Some(detail) = &alert.detail {
        text.push_str(detail);
        text.push('\n');
    }
    session_log::redact(&text)
}

/// Ações da barra (até 2; a 1ª é a principal). Sem outra, "Abrir logs" sobe para a barra.
pub(crate) fn bar_actions(actions: &[AlertAction]) -> Vec<AlertAction> {
    let mut out: Vec<AlertAction> = actions
        .iter()
        .copied()
        .filter(|a| *a != AlertAction::OpenLogs)
        .take(2)
        .collect();
    if out.is_empty() && actions.contains(&AlertAction::OpenLogs) {
        out.push(AlertAction::OpenLogs);
    }
    out
}

impl Lobby {
    pub(crate) fn alert_card(
        &self,
        t: &Theme,
        alert: &UiAlert,
        is_host: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = if is_host { "host" } else { "client" };
        let tone = match alert.kind {
            AlertKind::Error => t.err,
            AlertKind::Warning => t.warn,
            AlertKind::Info => t.info,
        };
        let key = format!("{side}:{}", alert.code);
        let open = self.ui.err_open.contains(&key);
        let logs_action = if is_host {
            "open-logs-host"
        } else {
            "open-logs"
        };
        let dismiss = if is_host {
            "dismiss-host-alert"
        } else {
            "dismiss-client-alert"
        };
        let permission = is_host
            && (alert.code.starts_with("permission-missing")
                || alert.code.starts_with("host-missing-"));

        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .child(
                div()
                    .size(px(22.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .bg(tint(tone, 0.14))
                    .child(icon("warn", 15., tone)),
            )
            .child(
                div()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(alert.title.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px(px(5.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(rgb(t.line))
                    .bg(rgb(t.panel))
                    .font_family(MONO)
                    .text_size(px(10.5))
                    .text_color(rgb(t.muted))
                    .child(alert.code.clone()),
            )
            .child(div().flex_1())
            .child(
                ibtn(t, (side, 0usize), "x", t.muted, "Fechar")
                    .size(px(22.))
                    .on_click(cx.listener(move |s, _, _, cx| s.act(dismiss, cx))),
            );

        let mut bar = div().flex().flex_wrap().items_center().gap(px(6.));
        let mut shown = 0usize;
        if permission {
            bar = bar.child(
                btn(
                    t,
                    (side, 1usize),
                    "Reverificar",
                    Btn::primary().sm().icon("refresh"),
                )
                .tooltip(tip(
                    "Reinicia o serviço do Host e confere as permissões de novo",
                ))
                .on_click(cx.listener(|s, _, _, cx| {
                    s.host_alert = None;
                    s.available();
                    s.toast("Verificando permissões…");
                    cx.notify();
                })),
            );
            shown = 1;
        }
        for action in bar_actions(&alert.actions).into_iter().take(2 - shown) {
            let style = if shown == 0 {
                Btn::primary().sm()
            } else {
                Btn::ghost().sm()
            };
            bar = bar.child(match action {
                AlertAction::Retry => btn(t, (side, 2usize), "Tentar novamente", style)
                    .on_click(cx.listener(|s, _, _, cx| s.act("alert-retry", cx))),
                AlertAction::TryH264 => btn(t, (side, 3usize), "Tentar em H.264 (4:2:0)", style)
                    .on_click(cx.listener(|s, _, _, cx| s.act("alert-try-h264", cx))),
                AlertAction::OpenLogs => btn(t, (side, 4usize), "Abrir logs", style)
                    .on_click(cx.listener(move |s, _, _, cx| s.act(logs_action, cx))),
            });
            shown += 1;
        }
        let toggle_key = key.clone();
        let muted_hover = t.text;
        bar = bar.child(div().flex_1()).child(
            div()
                .id((side, 5usize))
                .flex_shrink_0()
                .px(px(4.))
                .py(px(3.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(rgb(if open { t.text } else { t.muted }))
                .hover(move |s| s.text_color(rgb(muted_hover)))
                .child(if open { "Detalhes ▴" } else { "Detalhes ▾" })
                .on_click(cx.listener(move |s, _, _, cx| {
                    if !s.ui.err_open.remove(&toggle_key) {
                        s.ui.err_open.insert(toggle_key.clone());
                    }
                    cx.notify();
                })),
        );

        let copy_key = if is_host {
            "report-host"
        } else {
            "report-client"
        };
        let full = report(alert);
        let trace = alert
            .detail
            .clone()
            .unwrap_or_else(|| format!("{}: {}", alert.code, alert.message));
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(RADIUS))
            .bg(rgb(t.panel2))
            .border_1()
            .border_color(rgb(t.line))
            .child(header)
            .child(div().child(alert.message.clone()))
            .child(bar)
            .when(open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(7.))
                        .pt(px(8.))
                        .border_t_1()
                        .border_color(rgb(t.line))
                        .child(
                            div()
                                .id((side, 6usize))
                                .max_h(px(110.))
                                .overflow_y_scroll()
                                .px(px(9.))
                                .py(px(7.))
                                .rounded(px(7.))
                                .bg(rgb(t.field))
                                .border_1()
                                .border_color(rgb(t.line))
                                .font_family(MONO)
                                .text_size(px(11.))
                                .text_color(rgb(t.muted))
                                .child(trace),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(4.))
                                .child(
                                    btn(
                                        t,
                                        (side, 7usize),
                                        if self.ui.copied(copy_key) {
                                            "Copiado"
                                        } else {
                                            "Copiar relatório"
                                        },
                                        Btn::ghost().sm().icon(if self.ui.copied(copy_key) {
                                            "check"
                                        } else {
                                            "copy"
                                        }),
                                    )
                                    .w(px(146.))
                                    .on_click(cx.listener(
                                        move |s, _, _, cx| {
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                full.clone(),
                                            ));
                                            s.ui.copied = Some((copy_key, Instant::now()));
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    btn(
                                        t,
                                        (side, 8usize),
                                        "Abrir logs",
                                        Btn::ghost().sm().icon("term"),
                                    )
                                    .on_click(
                                        cx.listener(move |s, _, _, cx| s.act(logs_action, cx)),
                                    ),
                                ),
                        ),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_most_two_actions_and_logs_only_when_alone() {
        use AlertAction::{OpenLogs, Retry, TryH264};
        assert_eq!(bar_actions(&[TryH264, Retry, OpenLogs]), [TryH264, Retry]);
        assert_eq!(bar_actions(&[Retry, OpenLogs]), [Retry]);
        assert_eq!(bar_actions(&[OpenLogs]), [OpenLogs]);
        assert!(bar_actions(&[]).is_empty());
    }
}
