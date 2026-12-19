use rune::*;
fn view(status: &String, _: &mut Cx<String>) -> El {
    col().w_full().h_full().fill(Color::BLACK).child(
        row().w_full().h(48.).center().child(
            text(status.clone())
                .font(TextStyle::new(16., 400.))
                .color(Color::WHITE),
        ),
    )
}
fn main() {
    let app = App::new(AppSpec::new(
        "Stream AB",
        (1000., 620.),
        || "STREAM".to_string(),
        view,
    ));
    let handle = app.handle();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            handle.update(move |s, _| {
                *s = line;
                eprintln!("tick {s}");
            });
        }
    });
    app.run();
}
