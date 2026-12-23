use std::io::ErrorKind;
use std::net::TcpListener;

use super::*;

#[test]
fn cp10_gui_link_or_image_is_fetched_or_opened_without_asking() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let mut ui = Ui::after(USUAL, fixtures::images_and_links(&base));
    assert!(ui.shows("그림"), "the words of the image stand in for it");
    let links = ui.window.find_all_by_role("link", "링크");
    let [x, y, _, _] = links.first().unwrap().rect;
    ui.window.pointer_move(x + 2.0, y + 2.0);
    ui.settle();
    assert!(ui.window.take_url_requests().is_empty());

    // The whole address is there before anything is opened, and Enter does not open it.
    ui.click("link", "링크");
    assert!(
        ui.names("alertdialog")
            .contains(&"이 주소를 열까요?".into())
    );
    assert!(ui.shows(&format!("{base}/link")));
    ui.press(Key::Enter);
    assert!(ui.names("alertdialog").is_empty());
    assert!(ui.window.take_url_requests().is_empty());

    ui.click("link", "링크");
    ui.press(Key::Escape);
    assert!(ui.names("alertdialog").is_empty());
    assert!(ui.window.take_url_requests().is_empty());

    ui.click("link", "링크");
    ui.click("button", "브라우저에서 열기");
    assert_eq!(ui.window.take_url_requests(), [format!("{base}/link")]);
    // The system would be the one to connect.
    assert_eq!(server.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

/// `file:` and the like would start something on this computer.
#[test]
fn cp10_gui_link_opens_something_else_than_a_web_page() {
    for address in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "vscode://file/x",
        "ssh://host",
    ] {
        let answer = Block::Answer(format!("[여기]({address})"));
        let mut ui = Ui::after(USUAL, fixtures::message(&[answer]));
        if let Some(link) = ui.window.find_all_by_role("link", "여기").first() {
            let [x, y, _, _] = link.rect;
            ui.window.pointer_move(x + 2.0, y + 2.0);
            ui.window.pointer_down(x + 2.0, y + 2.0);
            ui.window.pointer_up(x + 2.0, y + 2.0);
            ui.settle();
        }
        if ui.shows("브라우저에서 열기") {
            ui.click("button", "브라우저에서 열기");
        }
        assert_eq!(ui.window.take_url_requests(), Vec::<String>::new());
    }
}

#[test]
fn cp10_gui_hostile_text_stops_the_window_or_gets_through_raw() {
    let hostile: Vec<Vec<Event>> = vec![
        fixtures::hostile_session(),
        fixtures::long_line(200_000),
        fixtures::stream_without_breaks(5_000),
        fixtures::message(&[Block::Answer("> ".repeat(5_000) + "안")]),
        fixtures::message(&[Block::Answer("[".repeat(50_000))]),
        fixtures::message(&[Block::Answer(
            "| a ".repeat(500) + "|\n" + &"|---".repeat(500) + "|\n",
        )]),
        fixtures::message(&[Block::Answer(
            "- ".repeat(2_000) + "\n```\n" + &"\t".repeat(9_000),
        )]),
    ];
    for events in hostile {
        for size in [SMALL, WIDE] {
            let mut ui = Ui::after(size, events.clone());
            for role in ["생각", "bash"] {
                let elements = ui.window.elements();
                let name = elements.iter().find_map(|element| {
                    let name = element.accessible_name.as_deref()?;
                    (element.role == "button" && name.starts_with(role)).then(|| name.to_owned())
                });
                if let Some(name) = name {
                    ui.click("button", &name);
                }
            }
            for text in ui.texts() {
                let raw = text.chars().find(|c| {
                    let hidden = matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}');
                    hidden || (c.is_control() && !matches!(c, '\n' | '\t'))
                });
                assert_eq!(raw, None, "{text:?}");
            }
        }
    }
}
