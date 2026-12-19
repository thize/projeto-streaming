#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use gpui::{
    App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use std::{net::SocketAddr, process::Command};
mod access_panel;
mod lobby_profiles;
mod quick;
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
    routes: Vec<SocketAddr>,
    route: usize,
    confirm: bool,
    sharing: Option<quick::Share>,
    result: Option<std::sync::mpsc::Receiver<bool>>,
}
impl Lobby {
    fn act(&mut self, key: &str, cx: &mut Context<Self>) {
        if key != "screen" {
            self.confirm = false;
        }
        let address = self.routes[self.route];
        match key {
            "network" if self.sharing.is_none() => {
                self.route = (self.route + 1) % self.routes.len();
                self.status = "Endereço alterado.".into();
            }
            "demo" | "screen" if self.sharing.is_none() => {
                if key == "screen" && !self.confirm {
                    self.confirm = true;
                    self.status =
                        "A tela inteira ficará visível. Clique novamente para confirmar.".into();
                } else {
                    self.confirm = false;
                    match quick::Share::start(address, key == "screen") {
                        Ok(share) => {
                            self.sharing = Some(share);
                            self.status = "Preparando transmissão…".into();
                        }
                        Err(_) => self.status = "Não foi possível iniciar o host.".into(),
                    }
                }
            }
            "stop" => {
                self.sharing = None;
                self.status = "Transmissão encerrada.".into();
            }
            "copy" | "address" => {
                let item = if key == "address" {
                    Some(address.to_string())
                } else {
                    self.sharing.as_ref().and_then(|s| s.link.clone())
                };
                if let Some(text) = item {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    self.status = if key == "address" {
                        "ID copiado."
                    } else {
                        "Convite copiado. Envie em privado ao outro dispositivo."
                    }
                    .into();
                } else {
                    self.status = "Não há convite disponível.".into();
                }
            }
            _ => {
                self.normal(key, cx);
                return;
            }
        }
        cx.notify();
    }
    fn poll(&mut self, cx: &mut Context<Self>) {
        if let Some(share) = &mut self.sharing {
            let mut end = false;
            loop {
                match share.lines.try_recv() {
                    Ok(line) if line == "idle" => {
                        end = true;
                        break;
                    }
                    Ok(line) if line == "connecting" => {
                        share.link = None;
                        self.status = "Cliente conectado ao host.".into();
                        cx.notify();
                    }
                    Ok(line) => {
                        let link = format!("stream://{}/{}", self.routes[self.route], line);
                        if quick::split(&link).is_some() {
                            share.link = Some(link);
                            self.status =
                                "Convite pronto por 2 minutos. Copie e envie em privado.".into();
                            cx.notify();
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        end = true;
                        break;
                    }
                }
            }
            if end {
                self.status = if self.status.starts_with("Preparando") {
                    "Host indisponível. Confira a rede e a porta 4343."
                } else {
                    "Sessão encerrada ou convite expirado."
                }
                .into();
                self.sharing = None;
                cx.notify();
            }
        }
        if let Some(rx) = &self.result
            && let Ok(ok) = rx.try_recv()
        {
            self.status = if ok {
                "Reprodução encerrada."
            } else {
                "Falha na sessão. Verifique o convite, a rede e o player."
            }
            .into();
            self.result = None;
            cx.notify();
        }
    }
    fn normal(&mut self, key: &str, cx: &mut Context<Self>) {
        if key == "p" || self.panel.is_some() {
            self.access_action(key, cx);
            return;
        }
        let count = self.library.hosts.len();
        let host = &mut self.library.hosts[self.selected];
        match key {
            "up" => self.selected = (self.selected + count - 1) % count,
            "down" => self.selected = (self.selected + 1) % count,
            "enter" | "paste" => {
                let mut target = host.clone();
                let mut token = None;
                if key == "paste" || (host.paired.is_none() && std::env::args_os().len() == 1) {
                    let text = cx
                        .read_from_clipboard()
                        .and_then(|i| i.text())
                        .unwrap_or_default();
                    if let Some((address, code)) = quick::split(&text) {
                        target.address = address;
                        target.paired = None;
                        target.listen = true;
                        token = Some(code.to_owned());
                    } else {
                        self.status =
                            "Copie um convite do host e clique em Colar e conectar.".into();
                        cx.notify();
                        return;
                    }
                }
                if session_state::active(target.address) {
                    self.status = "Sessão já aberta.".into();
                } else {
                    match launch(&target, self.mic, token) {
                        Ok(result) => {
                            self.result = Some(result);
                            self.status = format!("Abrindo sessão em {}…", target.address);
                        }
                        Err(_) => self.status = "Não foi possível abrir o player.".into(),
                    }
                }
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
            .child(div().text_2xl().child("Conexão rápida"))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(format!("Este PC   {}", self.routes[self.route]))
                    .children(
                        [("network", "Trocar rede"), ("address", "Copiar ID")]
                            .into_iter()
                            .map(|(k, label)| {
                                div()
                                    .id(k)
                                    .cursor_pointer()
                                    .rounded_md()
                                    .p_2()
                                    .bg(rgb(0x243341))
                                    .text_sm()
                                    .child(label)
                                    .on_click(cx.listener(move |s, _, _, cx| s.act(k, cx)))
                            }),
                    ),
            )
            .child(
                div().flex().gap_2().children(
                    if self.sharing.is_some() {
                        vec![("copy", "Copiar convite"), ("stop", "Parar transmissão")]
                    } else {
                        vec![
                            ("paste", "Colar e conectar"),
                            ("demo", "Transmitir demo"),
                            (
                                "screen",
                                if self.confirm {
                                    "Confirmar tela inteira"
                                } else {
                                    "Compartilhar tela"
                                },
                            ),
                        ]
                    }
                    .into_iter()
                    .map(|(k, label)| {
                        div()
                            .id(k)
                            .cursor_pointer()
                            .rounded_md()
                            .p_2()
                            .text_sm()
                            .bg(rgb(match k {
                                "paste" | "copy" => 0x246858,
                                "stop" => 0x873743,
                                _ => 0x243341,
                            }))
                            .hover(|s| s.bg(rgb(0x326275)))
                            .child(label)
                            .on_click(cx.listener(move |s, _, _, cx| s.act(k, cx)))
                    }),
                ),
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
fn launch(
    host: &Host,
    mic: bool,
    token: Option<String>,
) -> std::io::Result<std::sync::mpsc::Receiver<bool>> {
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
    quick::quiet(&mut cmd);
    if token.is_some() {
        cmd.stdin(std::process::Stdio::piped());
    }
    let mut child = cmd.spawn()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::Write;
        if let Some(mut pipe) = child.stdin.take()
            && let Some(code) = token
        {
            let _ = writeln!(pipe, "{code}");
        }
        let _ = tx.send(child.wait().is_ok_and(|v| v.success()));
    });
    Ok(rx)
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
            size(px(680.), px(458. + hosts.len() as f32 * 78.)),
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
                    cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(400))
                                .await;
                            if this
                                .update(cx, |s, cx| {
                                    if s.sharing.is_some() || s.result.is_some() {
                                        s.poll(cx)
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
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
                        routes: quick::routes(),
                        route: 0,
                        sharing: None,
                        confirm: false,
                        result: None,
                        status: "Recebeu um convite? Copie e use Colar e conectar.".into(),
                    }
                })
            },
        )
        .expect("abrir launcher");
        cx.activate(true);
    });
    Ok(())
}
