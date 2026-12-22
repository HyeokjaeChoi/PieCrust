//! The real app without a window: no display and no GPU.

use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use rune::{Env, Ime, Key, KeyEvent, Runtime};
use s2_gui::{Outbox, State, app};

const SIZE: (f32, f32) = (720.0, 560.0);
const DT: f64 = 1.0 / 60.0;

fn start(messages: Vec<String>) -> (Outbox, Runtime<State>) {
    let (outbox, app) = app(messages);
    let mut rt = app.headless_runtime(SIZE, Env::new(true, 1.0));
    settle(&mut rt);
    (outbox, rt)
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..10 {
        rt.frame(DT);
    }
}

fn tree(rt: &Runtime<State>) -> String {
    rt.accessibility_json().to_string()
}

#[test]
fn virtual_rows_build_only_what_is_visible() {
    let (_, rt) = start((0..1000).map(|i| format!("message number {i}.")).collect());
    let tree = tree(&rt);
    assert!(
        tree.contains("message number 999."),
        "stick_bottom shows the newest row"
    );
    assert!(
        !tree.contains("message number 0."),
        "the oldest row is not built"
    );
}

#[test]
fn a_background_thread_can_add_a_message() {
    let (outbox, mut rt) = start(Vec::new());
    std::thread::spawn(move || outbox.send("from another thread".to_owned()))
        .join()
        .unwrap();
    settle(&mut rt);
    assert!(tree(&rt).contains("from another thread"));
}

#[test]
fn korean_composition_then_return_submits_the_committed_text() {
    let (_, mut rt) = start(Vec::new());
    rt.click_by_role("textbox", "Prompt");
    settle(&mut rt);
    for preedit in ["ㅎ", "하", "한"] {
        rt.ime(Ime::Preedit(
            preedit.to_owned(),
            Some((preedit.len(), preedit.len())),
            Vec::new(),
        ));
        rt.frame(DT);
    }
    assert!(rt.state.messages.is_empty());
    rt.ime(Ime::Commit("한".to_owned()));
    rt.ime(Ime::Preedit("글".to_owned(), Some((3, 3)), Vec::new()));
    rt.ime(Ime::Commit("글".to_owned()));
    settle(&mut rt);
    assert_eq!(rt.state.draft.text, "한글");
    // While a syllable is still composing, Return belongs to the IME and submits nothing.
    rt.ime(Ime::Preedit("을".to_owned(), Some((3, 3)), Vec::new()));
    rt.key(KeyEvent::from(Key::Enter));
    settle(&mut rt);
    assert!(rt.state.messages.is_empty());
    rt.ime(Ime::Preedit(String::new(), None, Vec::new()));
    rt.key(KeyEvent::from(Key::Enter));
    settle(&mut rt);
    assert_eq!(rt.state.messages, ["한글"]);
    assert_eq!(rt.state.draft.text, "");
}

#[test]
fn markdown_connects_nowhere_and_opens_nothing_without_a_click() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    std::thread::spawn(move || {
        for connection in listener.incoming().flatten() {
            counter.fetch_add(1, Ordering::SeqCst);
            drop(connection);
        }
    });
    let url = format!("http://{address}");
    let (_, mut rt) = start(vec![format!(
        "![remote image]({url}/image.png)\n\n[remote link]({url}/link)\n\n<img src=\"{url}/html.png\">"
    )]);

    // Render, hover the link, wait: nothing may connect or ask the OS to open anything.
    let link = rt.find_by_role("link", "remote link").unwrap();
    rt.pointer_move(link.rect[0] + 2.0, link.rect[1] + 2.0);
    settle(&mut rt);
    std::thread::sleep(Duration::from_millis(500));
    settle(&mut rt);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert!(rt.take_url_requests().is_empty());
    assert!(
        tree(&rt).contains("remote image"),
        "the alt text stands in for the image"
    );

    // A click asks us, not the OS.
    rt.click_by_role("link", "remote link");
    settle(&mut rt);
    assert_eq!(
        rt.state.pending_link.as_deref(),
        Some(format!("{url}/link").as_str())
    );
    assert!(rt.take_url_requests().is_empty());

    // Only the confirm button reaches the OS opener (recorded, not run, when headless).
    rt.click_by_role("button", "Open");
    settle(&mut rt);
    assert_eq!(rt.take_url_requests(), [format!("{url}/link")]);
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Control: the counter does see a connection when there is one.
    TcpStream::connect(address).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
