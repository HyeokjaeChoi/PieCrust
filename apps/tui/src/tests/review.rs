//! What the user does with the lines of the diff.

use crossterm::event::{KeyCode, KeyModifiers};
use piecrust_client::review::{Discarded, Review};
use piecrust_client::{Ask, Changes, Command, Found, Update};
use piecrust_core::Text;

use super::{NONE, Ui};

const DIFF: &str = "diff --git a/한 글.rs b/한 글.rs\nindex 1111111..2222222 100644\n\
    --- a/한 글.rs\t\n+++ b/한 글.rs\t\n\
    @@ -1,2 +1,2 @@\n one\n-two\n+TWO\n@@ -9,1 +9,2 @@\n nine\n+ten\n";

fn opened() -> Ui {
    let mut ui = Ui::new(80, 24);
    ui.ctrl('t');
    ui.update(changes(DIFF));
    ui.sent();
    ui
}

fn changes(diff: &str) -> Update {
    let diff = Text::new(diff);
    let changes = Changes {
        diff,
        cut: None,
        hidden: Some(0),
    };
    Update::Found(Ask::Changes, Found::Changes(Ok(changes)))
}

fn asked(commands: Vec<Command>) -> Review {
    match <[Command; 1]>::try_from(commands) {
        Ok([Command::Ask(Ask::Review(review))]) => review,
        other => panic!("{other:?}"),
    }
}

/// Down to the line that reads like this.
fn to(ui: &mut Ui, sign_and_text: &str) {
    let found = DIFF.lines().position(|line| line == sign_and_text);
    for _ in 0..found.unwrap() {
        ui.key(KeyCode::Down, NONE);
    }
}

#[test]
fn cp12_discard_in_the_tui_names_another_hunk() {
    let mut ui = opened();
    to(&mut ui, "+ten");
    ui.key(KeyCode::Delete, NONE);
    let Review::Discard(discard) = asked(ui.sent()) else {
        panic!("not a discard")
    };
    assert_eq!(discard.path.as_str(), "한 글.rs");
    assert_eq!(discard.hunk.map(|hunk| hunk.new), Some((9, 2)));
    let done = vec![Discarded {
        id: 7,
        path: discard.path.clone(),
        hunk: discard.hunk,
    }];
    let answer = Found::Review(Ok(done));
    let ask = Ask::Review(Review::Discard(discard));
    ui.update(Update::Found(ask, answer));
    // The workspace is another one now.
    assert_eq!(ui.sent(), [Command::Ask(Ask::Changes)]);
    assert!(ui.screen().contains("버린 것 1개"), "{}", ui.screen());
    ui.ctrl('z');
    assert_eq!(asked(ui.sent()), Review::Undo(7));
    // Why it was not done is said.
    let ask = Ask::Review(Review::Undo(7));
    ui.update(Update::Found(
        ask,
        Found::Review(Err(Text::new("그 뒤에 바뀌었습니다"))),
    ));
    assert!(ui.screen().contains("그 뒤에 바뀌었습니다"));
}

#[test]
fn cp12_comment_in_the_tui_quotes_other_lines() {
    let mut ui = opened();
    to(&mut ui, "-two");
    ui.key(KeyCode::Down, KeyModifiers::SHIFT);
    ui.key(KeyCode::Enter, NONE);
    ui.write("대문자? [그대로]");
    ui.key(KeyCode::Enter, NONE);
    let screen = ui.screen();
    assert!(screen.contains("의견 1개"), "{screen}");
    assert!(screen.contains("의견 · 대문자? [그대로]"), "{screen}");
    // It stays while the page is closed, and while its lines are gone.
    ui.key(KeyCode::Esc, NONE);
    ui.ctrl('t');
    ui.update(changes(""));
    let screen = ui.screen();
    assert!(
        screen.contains("의견의 줄이 이제 없습니다: 한 글.rs:2"),
        "{screen}"
    );
    ui.update(changes(DIFF));
    ui.ctrl('o');
    let screen = ui.screen();
    assert!(screen.contains("한 글.rs:2"), "{screen}");
    assert!(
        screen.contains("-two") && screen.contains("+TWO"),
        "{screen}"
    );
    assert!(screen.contains("대문자? [그대로]"), "{screen}");
    // Nothing is sent before the user does.
    assert_eq!(
        ui.sent()
            .iter()
            .filter(|command| matches!(command, Command::Submit(_)))
            .count(),
        0
    );
}

#[test]
fn cp12_seen_hunk_in_the_tui_writes_something() {
    let mut ui = opened();
    to(&mut ui, " one");
    ui.key(KeyCode::Char(' '), NONE);
    assert_eq!(ui.sent(), []);
    let screen = ui.screen();
    assert!(screen.contains("본 묶음 1/2"), "{screen}");
    assert!(screen.contains("✓ 봄 @@ -1,2"), "{screen}");
}

#[test]
fn cp12_tui_comments_on_the_diff_run_as_part_of_a_command() {
    let mut ui = Ui::new(80, 24);
    ui.write("!ls");
    ui.ctrl('t');
    ui.update(changes(DIFF));
    to(&mut ui, "-two");
    ui.key(KeyCode::Enter, NONE);
    ui.write("왜?");
    ui.key(KeyCode::Enter, NONE);
    ui.ctrl('o');
    ui.sent();
    ui.key(KeyCode::Enter, NONE);
    let sent = ui.sent();
    assert!(
        matches!(&sent[..], [Command::Submit(text)] if text.contains("왜?")),
        "{sent:?}"
    );
}
