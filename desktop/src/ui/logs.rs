//! Aba "Logs & Diagnóstico": tabela lida dos arquivos de `session_log`.
use super::{
    components::{Btn, MONO, btn, group, note, seg_item, seg_track, switch, tip, with_emoji},
    theme::{Theme, tint},
};
use crate::{Lobby, session_log};
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, rgb};
use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
    time::{Duration, Instant},
};

const MAX_ROWS: usize = 300;
const MAX_FILES: usize = 8;
const TAIL_BYTES: u64 = 128 * 1024;
const FILTERS: [&str; 5] = ["Todos", "Info", "Avisos", "Erros", "Debug"];
const COLUMNS: [(&str, &str, f32); 4] = [
    ("time", "Hora (UTC)", 122.),
    ("level", "Nível", 78.),
    ("origin", "Origem", 104.),
    ("event", "Evento", 0.),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogRow {
    pub stamp: String,
    pub level: Level,
    pub origin: String,
    pub event: String,
}

/// A ordem das variantes é a ordem de gravidade.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    fn label(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "AVISO",
            Self::Error => "ERRO",
        }
    }

    fn tone(self, t: &Theme) -> u32 {
        match self {
            Self::Debug => t.muted,
            Self::Info => t.info,
            Self::Warn => t.warn,
            Self::Error => t.err,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Diag {
    pub json: String,
    pub file: String,
    /// (rtt ms, jitter ms, perda %, entregues, perdidos, recuperados)
    pub samples: Vec<[u64; 6]>,
}

#[derive(Default)]
pub(crate) struct Logs {
    pub rows: Vec<LogRow>,
    pub filter: usize,
    pub loading: bool,
    pub loaded_at: Option<Instant>,
    pub diag: Option<Diag>,
    pub diag_running: bool,
}

pub(crate) fn parse_line(line: &str) -> Option<LogRow> {
    let (stamp, rest) = line.split_once(' ')?;
    if stamp.len() < 20 || !stamp.ends_with('Z') || stamp.as_bytes().get(10) != Some(&b'T') {
        return None;
    }
    let (level, rest) = rest.strip_prefix('[')?.split_once("] ")?;
    let level = match level {
        "DEBUG" => Level::Debug,
        "INFO" => Level::Info,
        "WARN" => Level::Warn,
        "ERROR" => Level::Error,
        _ => return None,
    };
    let (component, event) = rest.strip_prefix('[')?.split_once(']')?;
    let origin = match component {
        "launcher" | "session_log" => "App",
        "launcher-client" | "client" => "Cliente",
        "launcher-host" | "host" => "Host",
        other => other,
    };
    Some(LogRow {
        stamp: stamp.to_owned(),
        level,
        origin: origin.to_owned(),
        event: event.trim().to_owned(),
    })
}

fn tail(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Some(if start > 0 {
        text.split_once('\n').map(|(_, t)| t.to_owned())?
    } else {
        text
    })
}

/// Linhas mais recentes dos arquivos `session-*.log`, da mais nova para a mais antiga.
pub(crate) fn read_logs(dir: &Path) -> Vec<LogRow> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with("session-") && name.ends_with(".log")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut rows: Vec<LogRow> = files
        .iter()
        .take(MAX_FILES)
        .filter_map(|(_, path)| tail(path))
        .flat_map(|text| text.lines().filter_map(parse_line).collect::<Vec<_>>())
        .collect();
    rows.sort_by(|a, b| b.stamp.cmp(&a.stamp));
    rows.truncate(MAX_ROWS);
    rows
}

/// `sort` vazio mantém a ordem padrão (mais novo primeiro); vazios sempre no fim.
pub(crate) fn sorted<'a>(rows: &'a [LogRow], filter: usize, sort: &str) -> Vec<&'a LogRow> {
    let mut out: Vec<&LogRow> = rows
        .iter()
        .filter(|r| match filter {
            1 => r.level == Level::Info,
            2 => r.level == Level::Warn,
            3 => r.level == Level::Error,
            4 => r.level == Level::Debug,
            _ => true,
        })
        .collect();
    let Some((column, direction)) = sort.split_once(':') else {
        return out;
    };
    let down = direction == "desc";
    out.sort_by(|a, b| {
        let text = |r: &LogRow| match column {
            "origin" => r.origin.to_lowercase(),
            "event" => r.event.to_lowercase(),
            "time" => r.stamp.clone(),
            _ => String::new(),
        };
        let order = if column == "level" {
            a.level.cmp(&b.level)
        } else {
            let (x, y) = (text(a), text(b));
            match (x.is_empty(), y.is_empty()) {
                (true, false) => return std::cmp::Ordering::Greater,
                (false, true) => return std::cmp::Ordering::Less,
                _ => x.cmp(&y),
            }
        };
        if down { order.reverse() } else { order }
    });
    out
}

/// 1º toque ordena, 2º inverte, 3º volta ao padrão.
pub(crate) fn next_sort(current: &str, column: &str) -> String {
    match current.split_once(':') {
        Some((c, "asc")) if c == column => format!("{column}:desc"),
        Some((c, "desc")) if c == column => String::new(),
        _ => format!("{column}:asc"),
    }
}

fn clock(stamp: &str) -> &str {
    stamp.get(11..21).unwrap_or(stamp)
}

impl Lobby {
    pub(crate) fn refresh_logs(&mut self, cx: &mut Context<Self>) {
        if self.ui.logs.loading {
            return;
        }
        self.ui.logs.loading = true;
        cx.spawn(async move |this, cx| {
            let rows = cx
                .background_executor()
                .spawn(async {
                    session_log::log_dir()
                        .map(|dir| read_logs(&dir))
                        .unwrap_or_default()
                })
                .await;
            let _ = this.update(cx, move |s, cx| {
                s.ui.logs.loading = false;
                s.ui.logs.loaded_at = Some(Instant::now());
                if s.ui.logs.rows != rows {
                    s.ui.logs.rows = rows;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Chamado pelo laço de atualização enquanto a aba está visível.
    pub(crate) fn refresh_logs_if_due(&mut self, cx: &mut Context<Self>) {
        if self
            .ui
            .logs
            .loaded_at
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(2))
        {
            self.refresh_logs(cx);
        }
    }

    pub(crate) fn export_logs(&mut self, cx: &mut Context<Self>) {
        let logs = &self.ui.logs;
        let rows = sorted(&logs.rows, logs.filter, &self.settings.log_sort);
        if rows.is_empty() {
            self.toast("Nada para copiar neste filtro.");
        } else {
            let text: String = rows
                .iter()
                .map(|r| {
                    format!(
                        "{} [{}] [{}] {}\n",
                        r.stamp,
                        r.level.label(),
                        r.origin,
                        r.event
                    )
                })
                .collect();
            let count = rows.len();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(session_log::redact(&text)));
            self.toast(format!(
                "{count} linhas copiadas para a área de transferência."
            ));
        }
        cx.notify();
    }

    pub(crate) fn render_logs(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let filters = seg_track(t).children(FILTERS.iter().enumerate().map(|(i, label)| {
            seg_item(t, ("log-filter", i), *label, self.ui.logs.filter == i).on_click(cx.listener(
                move |s, _, _, cx| {
                    s.ui.logs.filter = i;
                    cx.notify();
                },
            ))
        }));
        let debug = switch(t, "log-debug", self.settings.debug_logs)
            .on_click(cx.listener(|s, _, _, cx| s.act("toggle-debug-logs", cx)));
        let bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(filters)
            .child(div().flex_1())
            .child(div().child("Modo Debug"))
            .child(debug)
            .child(
                btn(
                    t,
                    "log-export",
                    "Exportar .log",
                    Btn::default().sm().icon("copy"),
                )
                .tooltip(tip("Copia as linhas visíveis para a área de transferência"))
                .on_click(cx.listener(|s, _, _, cx| s.export_logs(cx))),
            )
            .child(
                btn(t, "log-folder", "Abrir pasta", Btn::default().sm())
                    .on_click(cx.listener(|s, _, _, cx| s.act("open-logs", cx))),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(bar)
            .child(note(
                t,
                with_emoji("🔒", "Senhas, PINs e clipboard redigidos automaticamente"),
            ))
            .child(self.log_table(t, cx))
            .child(self.diagnostics(t, cx))
            .into_any_element()
    }

    fn log_table(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let sort = self.settings.log_sort.as_str();
        let rows = sorted(&self.ui.logs.rows, self.ui.logs.filter, sort);
        let header = div()
            .flex()
            .px(px(13.))
            .border_b_1()
            .border_color(rgb(t.line))
            .children(COLUMNS.iter().map(|&(column, label, width)| {
                let (arrow, active) = match sort.split_once(':') {
                    Some((c, "asc")) if c == column => ("▲", true),
                    Some((c, "desc")) if c == column => ("▼", true),
                    _ => ("↕", false),
                };
                let text = t.text;
                div()
                    .id(column)
                    .map(|d| {
                        if width > 0. {
                            d.w(px(width)).flex_shrink_0()
                        } else {
                            d.flex_1()
                        }
                    })
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(8.))
                    .py(px(7.))
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(if active { t.text } else { t.muted }))
                    .hover(move |s| s.text_color(rgb(text)))
                    .child(label)
                    .child(div().text_size(px(9.)).child(arrow))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.settings.log_sort = next_sort(&s.settings.log_sort, column);
                        let _ = s.settings.save();
                        cx.notify();
                    }))
            }));
        let empty = rows.is_empty();
        let body = div()
            .id("log-body")
            .h(px(268.))
            .overflow_y_scroll()
            .px(px(13.))
            .children(rows.into_iter().enumerate().map(|(i, row)| {
                div()
                    .id(("log-row", i))
                    .flex()
                    .items_start()
                    .border_b_1()
                    .border_color(tint(t.line, 0.8))
                    .py(px(6.))
                    .child(
                        div()
                            .w(px(122.))
                            .flex_shrink_0()
                            .px(px(8.))
                            .font_family(MONO)
                            .text_size(px(12.))
                            .child(clock(&row.stamp).to_owned()),
                    )
                    .child(
                        div()
                            .w(px(78.))
                            .flex_shrink_0()
                            .px(px(8.))
                            .text_size(px(11.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(row.level.tone(t)))
                            .child(row.level.label()),
                    )
                    .child(
                        div()
                            .w(px(104.))
                            .flex_shrink_0()
                            .px(px(8.))
                            .truncate()
                            .child(row.origin.clone()),
                    )
                    .child(div().flex_1().min_w_0().px(px(8.)).child(row.event.clone()))
                    .tooltip(tip(row.stamp.clone()))
            }))
            .when(empty, |d| {
                d.child(div().py(px(14.)).px(px(8.)).child(note(
                    t,
                    if self.ui.logs.loaded_at.is_none() {
                        "Lendo os arquivos de log…"
                    } else {
                        "Nenhuma linha neste filtro."
                    },
                )))
            });
        group(t).child(header).child(body).into_any_element()
    }

    fn diagnostics(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let logs = &self.ui.logs;
        let run = btn(
            t,
            "diag-run",
            if logs.diag_running {
                "Gerando…"
            } else {
                "Rodar diagnóstico"
            },
            Btn::primary().icon("chart").off(logs.diag_running),
        )
        .w(px(168.))
        .when(!logs.diag_running, |d| {
            d.on_click(cx.listener(|s, _, _, cx| s.run_diagnose(cx)))
        });
        let cell = |i: usize| {
            let sample = logs.diag.as_ref().and_then(|d| d.samples.get(i).copied());
            let tone = match sample {
                Some([_, _, _, _, 0, _]) => t.ok,
                Some(_) => t.warn,
                None => t.line,
            };
            div()
                .id(("diag-cell", i))
                .flex_1()
                .h(px(16.))
                .rounded(px(4.))
                .bg(rgb(tone))
                .when_some(sample, |d, [rtt, jitter, drop, sent, lost, fixed]| {
                    d.tooltip(tip(format!(
                        "RTT {rtt} ms · jitter {jitter} ms · perda simulada {drop}% · entregues {sent} · perdidos {lost} · recuperados {fixed}"
                    )))
                })
        };
        let summary = match &logs.diag {
            Some(d) => {
                let clean = d.samples.iter().filter(|s| s[4] == 0).count();
                format!(
                    "{clean} de {} cenários sem perda · salvo em {}",
                    d.samples.len(),
                    d.file
                )
            }
            None => {
                "Simula 20 condições de rede e monta um relatório local, sem enviar nada.".into()
            }
        };
        group(t)
            .p(px(13.))
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child("Diagnóstico Sintético (20 cenários)"),
                    )
                    .child(run),
            )
            .children([0, 10].map(|start| {
                div()
                    .flex()
                    .gap(px(3.))
                    .children((start..start + 10).map(cell))
            }))
            .child(note(t, summary))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .when(logs.diag.is_some(), |d| {
                        d.child(
                            btn(
                                t,
                                "diag-copy",
                                "Copiar JSON",
                                Btn::default().sm().icon("copy"),
                            )
                            .on_click(cx.listener(|s, _, _, cx| {
                                if let Some(diag) = &s.ui.logs.diag {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        diag.json.clone(),
                                    ));
                                    s.toast("Diagnóstico copiado.");
                                    cx.notify();
                                }
                            })),
                        )
                    })
                    .child(
                        btn(t, "diag-bench", "Abrir benchmark visual", Btn::ghost().sm())
                            .on_click(cx.listener(|s, _, _, cx| s.act("open-benchmark", cx))),
                    ),
            )
            .into_any_element()
    }
}

/// Lê o JSON gerado por `stream diagnose`.
pub(crate) fn parse_diag(json: String, file: String) -> Option<Diag> {
    let value: serde_json::Value = serde_json::from_str(&json).ok()?;
    let samples = value
        .get("samples")?
        .as_array()?
        .iter()
        .map(|s| {
            [
                "rtt_ms",
                "jitter_ms",
                "drop_pct",
                "delivered",
                "lost",
                "recovered",
            ]
            .map(|k| s.get(k).and_then(serde_json::Value::as_u64).unwrap_or(0))
        })
        .collect();
    Some(Diag {
        json,
        file,
        samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_session_log_lines() {
        let row = parse_line("2026-12-22T10:00:01.250Z [WARN] [launcher-host] capture-failed: x")
            .unwrap();
        assert_eq!(row.level, Level::Warn);
        assert_eq!(row.origin, "Host");
        assert_eq!(row.event, "capture-failed: x");
        assert_eq!(clock(&row.stamp), "10:00:01.2");
        assert!(parse_line("linha solta de stderr").is_none());
    }

    #[test]
    fn sorts_filters_and_cycles_back_to_default() {
        let row = |t: &str, level, origin: &str| LogRow {
            stamp: t.into(),
            level,
            origin: origin.into(),
            event: "e".into(),
        };
        let rows = vec![
            row("3", Level::Info, ""),
            row("2", Level::Error, "App"),
            row("1", Level::Warn, "Host"),
        ];
        let stamps = |filter, sort: &str| {
            sorted(&rows, filter, sort)
                .iter()
                .map(|r| r.stamp.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(stamps(0, ""), ["3", "2", "1"]);
        assert_eq!(stamps(0, "time:asc"), ["1", "2", "3"]);
        assert_eq!(stamps(0, "level:desc"), ["2", "1", "3"]);
        assert_eq!(stamps(0, "origin:asc"), ["2", "1", "3"]);
        assert_eq!(stamps(0, "origin:desc"), ["1", "2", "3"]);
        assert_eq!(stamps(3, ""), ["2"]);
        assert_eq!(next_sort("", "time"), "time:asc");
        assert_eq!(next_sort("time:asc", "time"), "time:desc");
        assert_eq!(next_sort("time:desc", "time"), "");
        assert_eq!(next_sort("time:desc", "level"), "level:asc");
    }
}
