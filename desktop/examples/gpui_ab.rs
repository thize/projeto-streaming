#[cfg(feature = "ui")]
mod bench {
    use gpui::{
        App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
    };
    struct Panel(String);
    impl Render for Panel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().bg(rgb(0)).child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .h(px(48.))
                    .text_size(px(16.))
                    .text_color(rgb(0xffffff))
                    .child(self.0.clone()),
            )
        }
    }
    pub fn run() {
        let (send, mut recv) = tokio::sync::mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        gpui_platform::application().run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1000.), px(620.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                move |_, cx| {
                    cx.new(|cx: &mut Context<Panel>| {
                        cx.spawn(async move |this, cx| {
                            loop {
                                let Some(line) = recv.recv().await else {
                                    break;
                                };
                                {
                                    if this
                                        .update(cx, |s, cx| {
                                            eprintln!("tick {line}");
                                            s.0 = line;
                                            cx.notify();
                                        })
                                        .is_err()
                                    {
                                        break;
                                    }
                                }
                            }
                        })
                        .detach();
                        Panel("STREAM".into())
                    })
                },
            )
            .unwrap();
            cx.activate(true);
        });
    }
}
fn main() {
    #[cfg(feature = "ui")]
    bench::run();
}
