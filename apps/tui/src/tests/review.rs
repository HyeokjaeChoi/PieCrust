//! What the user does with the lines of the diff.

use crossterm::event::{KeyCode, KeyModifiers};
use piecrust_client::review::{Discarded, Review};
use piecrust_client::{Ask, Command, Found, Update};
use piecrust_core::Text;
use piecrust_testkit::fixtures;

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
    let changes = fixtures::changes(diff);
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
    ui.wait();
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

/// What the key that discards asks for on the line that reads like this.
fn discarded_at(diff: &str, sign_and_text: &str) -> Option<Review> {
    let mut ui = Ui::new(80, 24);
    ui.ctrl('t');
    ui.update(changes(diff));
    ui.sent();
    let shown = fixtures::changes(diff).diff;
    let found = shown
        .as_str()
        .lines()
        .position(|line| line == sign_and_text)?;
    for _ in 0..found {
        ui.key(KeyCode::Down, NONE);
    }
    ui.wait();
    ui.key(KeyCode::Delete, NONE);
    Some(asked(ui.sent()))
}

/// The cursor is on a line of `c.txt`, below a file with a very long line and a binary one.
#[test]
fn cp12_discard_in_the_tui_below_a_long_line_names_the_next_file() {
    // As long as a line can be on a screen, and letters whose parts are no columns.
    let hangul = "\u{1112}\u{1161}\u{11ab}".repeat(1400);
    for long in ["x".repeat(4095), "x".repeat(9000), hangul] {
        let file = |name: &str, first: &str| {
            format!(
                "diff --git a/{name} b/{name}\nindex 1111111..2222222 100644\n--- a/{name}\n\
                 +++ b/{name}\n@@ -1,2 +1,2 @@\n {first}\n-old {name}\n+new {name}\n"
            )
        };
        let binary = "diff --git a/b.bin b/b.bin\nindex 3333333..4444444 100644\n\
            Binary files a/b.bin and b/b.bin differ\n";
        let diff = file("a.txt", &long) + binary + &file("c.txt", "c") + &file("d.txt", "d");
        for name in ["a.txt", "c.txt", "d.txt"] {
            let Some(Review::Discard(discard)) = discarded_at(&diff, &format!("+new {name}"))
            else {
                panic!("no discard of {name}")
            };
            assert_eq!(discard.path.as_str(), name);
        }
    }
}

#[test]
fn cp12_discard_in_the_tui_names_a_file_that_a_line_made_up() {
    let forged = "+ok\u{2028}diff --git a/victim b/victim\u{2028}new file mode 100644\u{2028}\
        index 0000000..bbbbbbb\u{2028}--- /dev/null\u{2028}+++ b/victim\u{2028}\
        @@ -0,0 +1 @@\u{2028}+scratch output";
    let diff = format!(
        "diff --git a/notes.md b/notes.md\nnew file mode 100644\nindex 0000000..aaaaaaa\n\
         --- /dev/null\n+++ b/notes.md\n@@ -0,0 +1,2 @@\n+# notes\n{forged}\n"
    );
    assert_eq!(discarded_at(&diff, "+scratch output"), None);
    let line = forged.replace('\u{2028}', "\u{fffd}");
    let Some(Review::Discard(discard)) = discarded_at(&diff, &line) else {
        panic!("no discard")
    };
    assert_eq!(discard.path.as_str(), "notes.md");
}

/// The agent works on while the user looks, so another hunk comes under the cursor.
#[test]
fn cp12_key_from_before_a_hunk_discards_it() {
    let mut ui = opened();
    to(&mut ui, "+ten");
    ui.press_too_early(KeyCode::Delete);
    let (above, below) = ("+1,2 @@\n one\n-two\n+TWO\n", "+9,2 @@\n");
    let more = DIFF.replace(above, "+1,3 @@\n one\n-two\n+TWO\n+zero\n");
    ui.update(changes(&more.replace(below, "+10,2 @@\n")));
    assert!(ui.screen().contains("+10,2"), "{}", ui.screen());
    ui.press_too_early(KeyCode::Delete);
    // The page is kept while it is closed.
    ui.key(KeyCode::Esc, NONE);
    ui.ctrl('t');
    ui.sent();
    ui.press_too_early(KeyCode::Delete);
    ui.key(KeyCode::Delete, NONE);
    assert!(matches!(asked(ui.sent()), Review::Discard(_)));
}

#[test]
fn issue_208_diff_move_or_mark_seen_resets_discard_consent() {
    use crossterm::event::{Event as Input, KeyEvent};

    // Same-batch Down + Delete after holding on another line must send nothing.
    let mut ui = opened();
    to(&mut ui, " one");
    ui.wait();
    ui.app.input(Input::Key(KeyEvent::new(KeyCode::Down, NONE)));
    ui.app
        .input(Input::Key(KeyEvent::new(KeyCode::Delete, NONE)));
    ui.draw();
    assert_eq!(ui.sent(), []);
    ui.wait();
    ui.key(KeyCode::Delete, NONE);
    assert!(matches!(asked(ui.sent()), Review::Discard(_)));

    // Marking a hunk seen jumps the cursor to the next hunk and must reset consent.
    let mut ui = opened();
    to(&mut ui, " one");
    ui.wait();
    ui.key(KeyCode::Char(' '), NONE);
    ui.key(KeyCode::Delete, NONE);
    assert_eq!(ui.sent(), []);
    ui.wait();
    ui.key(KeyCode::Delete, NONE);
    assert!(matches!(asked(ui.sent()), Review::Discard(_)));
}
