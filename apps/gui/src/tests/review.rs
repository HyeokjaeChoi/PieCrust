//! What the user does with the lines of the diff.

use piecrust_client::review::{Discarded, Review};
use piecrust_client::{Ask, Command, Found, Update};

use super::{Key, Ui, WIDE};

const DIFF: &str = "diff --git a/a.rs b/a.rs\nindex 1111111..2222222 100644\n\
    --- a/a.rs\n+++ b/a.rs\n\
    @@ -1,2 +1,2 @@\n one\n-two\n+TWO\n@@ -9,1 +9,2 @@\n nine\n+ten\n";

fn opened() -> Ui {
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    ui.changes(DIFF);
    drop(ui.sent());
    ui
}

fn asked(commands: Vec<Command>) -> Review {
    match <[Command; 1]>::try_from(commands) {
        Ok([Command::Ask(Ask::Review(review))]) => review,
        other => panic!("{other:?}"),
    }
}

#[test]
fn cp12_gui_discard_names_another_file_or_cannot_be_undone() {
    let mut ui = opened();
    ui.click("button", "a.rs의 바뀐 것 모두 버리기");
    let Review::Discard(discard) = asked(ui.sent()) else {
        panic!("not a discard")
    };
    assert_eq!(discard.path.as_str(), "a.rs");
    assert_eq!(discard.hunk, None);
    let done = vec![Discarded {
        id: 7,
        path: discard.path.clone(),
        hunk: None,
    }];
    let ask = Ask::Review(Review::Discard(discard));
    ui.update(Update::Found(ask, Found::Review(Ok(done))));
    // The workspace is another one now.
    let again = ui.sent();
    assert!(again.contains(&Command::Ask(Ask::Changes)), "{again:?}");
    ui.click("button", "버린 내용 되돌리기: a.rs");
    assert_eq!(asked(ui.sent()), Review::Undo(7));
}

/// Below a line as long as a screen takes, and a name that differs by what no screen shows.
#[test]
fn cp12_gui_discard_below_a_long_line_names_the_next_file() {
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    let file = |name: &str, first: &str| {
        format!(
            "diff --git a/{name} b/{name}\nindex 1111111..2222222 100644\n--- a/{name}\n\
             +++ b/{name}\n@@ -1,2 +1,2 @@\n {first}\n-old\n+new\n"
        )
    };
    for long in [4095, 9000] {
        let diff = file("a b", &"x".repeat(long)) + &file("a\u{a0}b", "y") + &file("c", "z");
        ui.changes(&diff);
        drop(ui.sent());
        for (shown, path) in [("a b", "a b"), ("a\\u{a0}b", "a\u{a0}b"), ("c", "c")] {
            ui.click("button", &format!("{shown}의 바뀐 것 모두 버리기"));
            let Review::Discard(discard) = asked(ui.sent()) else {
                panic!("not a discard")
            };
            assert_eq!(discard.path.as_str(), path);
        }
    }
}

#[test]
fn cp12_gui_comment_quotes_other_lines() {
    let mut ui = opened();
    // The mark beside the last line, which is `+ten`.
    let mut marks = ui
        .window
        .elements()
        .into_iter()
        .filter(|element| element.label.as_deref() == Some("이 줄에 의견 쓰기"));
    let [x, y, w, h] = marks.next_back().unwrap().rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    ui.window.pointer_move(x, y);
    ui.window.pointer_down(x, y);
    ui.window.pointer_up(x, y);
    ui.settle();
    ui.write("대문자?");
    ui.press(Key::Enter);
    assert!(ui.shows("의견 1개"), "{:#?}", ui.texts());
    ui.changes("");
    assert!(ui.shows("의견의 줄이 이제 없습니다: a.rs:10"));
    ui.changes(DIFF);
    ui.click("button", "의견 1개를 입력란에 넣기");
    assert!(
        ui.shows("a.rs:10") && ui.shows("+ten") && ui.shows("대문자?"),
        "{:#?}",
        ui.texts()
    );
    // Nothing is sent before the user does.
    let sent = ui.sent();
    assert!(
        !sent
            .iter()
            .any(|command| matches!(command, Command::Submit(_))),
        "{sent:?}"
    );
}
