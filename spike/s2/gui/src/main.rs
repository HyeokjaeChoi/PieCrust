use std::time::Duration;

fn main() {
    let mut seed = vec![
        "# 제목 heading\n\n한글과 English, `code`, **bold**.\n\n```rust\nfn main() {}\n```"
            .to_owned(),
    ];
    // Probe mode: render a remote image and a link to a local server, wake the UI from a
    // background thread after 3 s, quit after 10 s.
    let probe = std::env::var("S2_PROBE_URL").ok();
    if let Some(url) = &probe {
        seed.push(format!("![remote image]({url}/image.png)\n\n[remote link]({url}/link)\n\n<img src=\"{url}/html.png\">"));
    }
    let (outbox, mut app) = s2_gui::app(seed);
    if probe.is_some() {
        app = app.on_window(|_| eprintln!("probe: window opened"));
        let handle = app.handle();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            eprintln!("probe: sending from a background thread");
            outbox.send("woken from a background thread".to_owned());
            std::thread::sleep(Duration::from_secs(7));
            handle.quit();
        });
    }
    app.run();
}
