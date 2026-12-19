use gpui::{
    App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use std::{net::SocketAddr, process::Command};
mod access_panel;
mod lobby_profiles;
mod session_state;
use lobby_profiles::{Host, Library};
fn playing(hosts: &[SocketAddr]) -> Vec<SocketAddr> {
    hosts
        .iter()
        .copied()
        .filter(|a| session_state::active(*a))
        .collect()
}
struct Lobby {
    active: Vec<SocketAddr>,
    library: Library,
    focus: gpui::FocusHandle,
    selected: usize,
    mic: bool,
    panel: Option<access_panel::Panel>,
    status: String,
}
impl Lobby {
    fn act(&mut self, key: &str, cx: &mut Context<Self>) {
        if key == "p" || self.panel.is_some() {
            self.access_action(key, cx);
            return;
        }
        let count = self.library.hosts.len();
        let host = &mut self.library.hosts[self.selected];
        match key {
            "up" => self.selected = (self.selected + count - 1) % count,
            "down" => self.selected = (self.selected + 1) % count,
            "enter" => {
                if session_state::active(host.address) {
                    return;
                }
                self.status = match launch(host, self.mic)
                    .inspect_err(|error| eprintln!("Falha ao iniciar player: {error}"))
                {
                    Ok(()) if host.paired.is_some() => "Abrindo sessão pareada.".into(),
                    Ok(()) => "Player iniciado. Cole o convite no terminal.".into(),
                    Err(e) => e.to_string(),
                };
                self.mic = false;
            }
            "m" => self.mic = !self.mic,
            "w" => {
                if let Some(mac) = host.mac.as_ref() {
                    self.status = match Command::new(
                        std::env::current_exe()
                            .unwrap()
                            .with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX)),
                    )
                    .args(["wake", mac])
                    .status()
                    {
                        Ok(s) if s.success() => "Sinal de ativação enviado.".into(),
                        _ => "Falha ao enviar sinal.".into(),
                    }
                } else {
                    self.status = "Configure o MAC na biblioteca.".into()
                }
            }
            "f" | "o" | "a" => {
                match key {
                    "f" => host.favorite = !host.favorite,
                    "o" => host.overlay = !host.overlay,
                    _ => host.listen = !host.listen,
                }
                if let Err(e) = self.library.save() {
                    self.status = e.to_string()
                }
            }
            _ => return,
        }
        if matches!(key, "up" | "down") {
            self.mic = false
        }
        cx.notify();
    }
}
impl Render for Lobby {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(panel) = &self.panel {
            return panel.render(self, cx);
        }
        let picked = &self.library.hosts[self.selected];
        div()
            .track_focus(&self.focus)
            .on_key_down(
                cx.listener(|s, event: &gpui::KeyDownEvent, _, cx| s.act(&event.keystroke.key, cx)),
            )
            .size_full()
            .bg(rgb(0x101720))
            .text_color(rgb(0xf3f8ff))
            .flex()
            .flex_col()
            .p_6()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0x65ddba))
                    .child("STREAM   /   REDE LOCAL"),
            )
            .child(div().text_2xl().child("Computadores"))
            .children(self.library.hosts.iter().enumerate().map(|(i, host)| {
                let addr = host.address;
                div()
                    .id(i)
                    .cursor_pointer()
                    .flex()
                    .justify_between()
                    .p_4()
                    .rounded_lg()
                    .bg(rgb(if self.selected == i {
                        0x234754
                    } else {
                        0x1d2b39
                    }))
                    .hover(|s| s.bg(rgb(0x264356)))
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
                            .text_color(rgb(0x65ddba))
                            .child(if self.active.contains(&addr) {
                                "Em reprodução"
                            } else {
                                "Conectar  →"
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.selected != i {
                            this.mic = false;
                        }
                        this.selected = i;
                        this.act("enter", cx)
                    }))
            }))
            .child(
                div().flex().gap_2().children(
                    [
                        ("f", "Favorito", picked.favorite),
                        ("o", "Overlay", picked.overlay),
                        ("a", "Áudio", picked.listen),
                        ("m", "Microfone", self.mic),
                        ("w", "Acordar", false),
                        ("p", "Acessos", false),
                    ]
                    .into_iter()
                    .map(|(key, label, on)| {
                        div()
                            .id(key)
                            .cursor_pointer()
                            .bg(rgb(if on { 0x246858 } else { 0x243341 }))
                            .p_2()
                            .rounded_md()
                            .text_sm()
                            .child(label)
                            .on_click(cx.listener(move |s, _, _, cx| s.act(key, cx)))
                    }),
                ),
            )
            .child(
                div().text_sm().child(
                    "↑ ↓ selecionar   ·   Enter conectar   ·   F favorito   ·   M microfone",
                ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0xa9bace))
                    .child(self.status.clone()),
            )
            .into_any_element()
    }
}
fn launch(host: &Host, mic: bool) -> std::io::Result<()> {
    let exe =
        std::env::current_exe()?.with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = Command::new(&exe);
    if std::env::var_os("STREAM_NATIVE").is_none() {
        let native = exe.with_file_name("native");
        let installed = if cfg!(windows) {
            [
                "stream_video.dll",
                "avcodec-63.dll",
                "avformat-63.dll",
                "avutil-61.dll",
                "swresample-7.dll",
            ]
            .iter()
            .all(|file| native.join(file).is_file())
        } else {
            cfg!(target_os = "macos") && exe.with_file_name("metal-player").is_file()
        };
        if installed {
            cmd.env("STREAM_NATIVE", "1");
        }
    }
    if let Some(id) = &host.paired {
        cmd.arg("paired").arg(host.address.to_string()).arg(id);
    } else {
        cmd.arg("play").arg(host.address.to_string());
    }
    if host.overlay {
        cmd.env("STREAM_OVERLAY", "1");
    }
    if host.listen {
        cmd.env("STREAM_LISTEN", "1");
    }
    cmd.env("STREAM_MIC", if mic { "1" } else { "0" });
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || match child.wait() {
        Ok(status) if !status.success() => eprintln!("player encerrou com {status}"),
        Err(e) => eprintln!("falha ao aguardar player: {e}"),
        _ => {}
    });
    Ok(())
}
fn main() -> anyhow::Result<()> {
    let library = Library::load(&std::env::args().skip(1).collect::<Vec<_>>())?;
    let hosts = library.hosts.iter().map(|h| h.address).collect::<Vec<_>>();
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let bounds = Bounds::centered(
            None,
            size(px(680.), px(300. + hosts.len() as f32 * 78.)),
            cx,
        );
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                cx.new(|cx: &mut Context<Lobby>| {
                    let active = playing(&hosts);
                    eprintln!("active_sessions={}", active.len());
                    let poll = hosts.clone();
                    cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(2))
                                .await;
                            let next = playing(&poll);
                            if this
                                .update(cx, |s, cx| {
                                    if s.active != next {
                                        s.active = next;
                                        cx.notify()
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    #[cfg(windows)]
                    cx.spawn(async move |this, cx| {
                        let mut previous = 0;
                        loop {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(80))
                                .await;
                            let state = lobby_profiles::gamepad();
                            let press = state & !previous;
                            previous = state;
                            if this
                                .update(cx, |s, cx| {
                                    for (mask, key) in [
                                        (1, "up"),
                                        (2, "down"),
                                        (4096, "enter"),
                                        (8192, "escape"),
                                        (32768, "p"),
                                        (16384, if s.panel.is_some() { "x" } else { "f" }),
                                    ] {
                                        if press & mask != 0 {
                                            s.act(key, cx)
                                        }
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    Lobby {
                        active,
                        library,
                        focus,
                        selected: 0,
                        mic: false,
                        panel: None,
                        status: "Selecione um host e mantenha o terminal aberto.".into(),
                    }
                })
            },
        )
        .expect("abrir launcher");
        cx.activate(true);
    });
    Ok(())
}
