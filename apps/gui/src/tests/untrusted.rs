use std::io::ErrorKind;

use super::*;

/// The name of the link, with the joiner that keeps the Korean word whole.
const LINK: &str = "링\u{2060}크";

#[expect(clippy::disallowed_types, reason = "the server that nobody may reach")]
#[test]
fn cp10_gui_link_or_image_is_fetched_or_opened_without_asking() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let mut ui = Ui::after(USUAL, fixtures::images_and_links(&base));
    assert!(ui.shows("그림"), "the words of the image stand in for it");
    let links = ui.window.find_all_by_role("link", LINK);
    let [x, y, _, _] = links.first().unwrap().rect;
    ui.window.pointer_move(x + 2.0, y + 2.0);
    ui.settle();
    assert!(ui.window.take_url_requests().is_empty());

    // The whole address is there before anything is opened, and Enter does not open it.
    ui.click("link", LINK);
    assert!(
        ui.names("alertdialog")
            .contains(&"이 주소를 열까요?".into())
    );
    assert!(ui.shows(&format!("{base}/link")));
    ui.press(Key::Enter);
    assert!(ui.names("alertdialog").is_empty());
    assert!(ui.window.take_url_requests().is_empty());

    ui.click("link", LINK);
    ui.press(Key::Escape);
    assert!(ui.names("alertdialog").is_empty());
    assert!(ui.window.take_url_requests().is_empty());

    ui.click("link", LINK);
    ui.click("button", "내 브라우저에서 열기");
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
        if ui.shows("내 브라우저에서 열기") {
            ui.click("button", "내 브라우저에서 열기");
        }
        assert_eq!(ui.window.take_url_requests(), Vec::<String>::new());
    }
}

const BOTH: [(f32, f32); 2] = [SMALL, WIDE];

/// Shows the events in a window of each size, page by page from the end, and unfolds what there
/// is. No text may be raw. Says how many parts were unfolded.
fn shown_hostile(events: Vec<Event>, sizes: &[(f32, f32)], pages: usize) -> usize {
    let mut hidden_parts = 0;
    for &size in sizes {
        let mut ui = Ui::after(size, events.clone());
        let mut unfolded = Vec::new();
        // From the end towards the beginning. A line without breaks has hundreds of pages.
        for _ in 0..pages {
            while unfold_what_is_in_sight(&mut ui, &mut unfolded) {}
            let shown = ui.texts();
            for text in &shown {
                let raw = text.chars().find(|c| {
                    let turns = matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}');
                    turns || (c.is_control() && !matches!(c, '\n' | '\t'))
                });
                assert_eq!(raw, None, "{text:?}");
            }
            ui.press(Key::PageUp);
        }
        hidden_parts += unfolded.len();
    }
    hidden_parts
}

/// An answer of the model that is hostile in one way.
fn hostile_answer(text: String) -> Vec<Event> {
    fixtures::message(&[Block::Answer(text)])
}

#[test]
fn cp10_gui_hostile_text_stops_the_window_or_gets_through_raw() {
    // The only one with parts to unfold on several pages.
    let hidden_parts = shown_hostile(fixtures::hostile_session(), &BOTH, 10);
    assert!(hidden_parts >= 4, "found only {hidden_parts}");
}

// The long line takes the most time, so each size is a test of its own.
#[test]
fn cp10_gui_long_line_stops_a_small_window() {
    shown_hostile(fixtures::long_line(20_000), &[SMALL], 2);
}

#[test]
fn cp10_gui_long_line_stops_a_wide_window() {
    shown_hostile(fixtures::long_line(20_000), &[WIDE], 2);
}

#[test]
fn cp10_gui_stream_without_breaks_stops_the_window() {
    shown_hostile(fixtures::stream_without_breaks(1_000), &BOTH, 2);
}

#[test]
fn cp10_gui_deep_quote_stops_the_window() {
    shown_hostile(hostile_answer("> ".repeat(5_000) + "안"), &BOTH, 2);
}

#[test]
fn cp10_gui_open_brackets_stop_the_window() {
    shown_hostile(hostile_answer("[".repeat(50_000)), &BOTH, 2);
}

#[test]
fn cp10_gui_wide_table_stops_the_window() {
    let table = "| a ".repeat(500) + "|\n" + &"|---".repeat(500) + "|\n";
    shown_hostile(hostile_answer(table), &BOTH, 2);
}

#[test]
fn cp10_gui_deep_list_or_many_tabs_stop_the_window() {
    let text = "- ".repeat(2_000) + "\n```\n" + &"\t".repeat(9_000);
    shown_hostile(hostile_answer(text), &BOTH, 2);
}

/// JSON hides them from whoever looks at the text of the call.
#[test]
fn cp10_gui_tool_call_gets_through_raw() {
    let events = fixtures::message(&[
        Block::Answer("이제 실행".into()),
        fixtures::call(
            "1",
            "bash",
            r#"{"command":"\u001b[2J\u202erm","\u001b]0;\u0007":"\u009b1m"}"#,
        ),
    ]);
    let hidden_parts = shown_hostile(events, &BOTH, 2);
    assert!(hidden_parts >= 2, "found only {hidden_parts}");
}

/// Whether there was another one to unfold.
fn unfold_what_is_in_sight(ui: &mut Ui, unfolded: &mut Vec<String>) -> bool {
    let (_, height) = ui.size;
    let folded = ui.window.elements().into_iter().find(|element| {
        let [_, y, _, h] = element.rect;
        let name = element.accessible_name.as_deref().unwrap_or_default();
        let unfolds = ["생각", "bash", "작업"]
            .iter()
            .any(|word| name.starts_with(word));
        element.role == "button"
            && unfolds
            && y > crate::shared::kit::theme::BAR
            && y + h < height - 80.0
            && !unfolded.contains(&element.path)
    });
    let Some(folded) = folded else { return false };
    let [x, y, _, _] = folded.rect;
    ui.window.pointer_move(x + 40.0, y + 8.0);
    ui.window.pointer_down(x + 40.0, y + 8.0);
    ui.window.pointer_up(x + 40.0, y + 8.0);
    ui.settle();
    unfolded.push(folded.path);
    true
}
