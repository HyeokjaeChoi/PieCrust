//! Typing, sending and stopping.

use crossterm::event::{KeyCode, KeyModifiers};
use piecrust_core::Event;
use piecrust_testkit::fixtures;

use super::{NONE, Ui};
use crate::shared::link::Command;

fn submitted(text: &str) -> Vec<Command> {
    vec![Command::Submit(text.into())]
}

#[test]
fn cp12_korean_input_is_changed_or_the_cursor_is_beside_it() {
    let mut ui = Ui::new(80, 24);
    ui.write("안녕 PieCrust");
    let (row, column) = ui.find("안녕 PieCrust").unwrap();
    assert_eq!(ui.cursor(), (row, column + 4 + 9));

    // One key takes a whole syllable, also one that is written as three characters.
    ui.write("\u{1112}\u{1161}\u{11ab}");
    assert_eq!(ui.cursor(), (row, column + 4 + 9 + 2));
    ui.key(KeyCode::Backspace, NONE);
    for _ in 0..9 {
        ui.key(KeyCode::Left, NONE);
    }
    ui.key(KeyCode::Backspace, NONE);
    assert_eq!(ui.cursor(), (row, column + 2));
    ui.write("반");
    assert_eq!(ui.cursor(), (row, column + 4));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("안반 PieCrust"));
}

#[test]
fn cp12_line_break_in_the_input_sends_it_or_is_lost() {
    let mut ui = Ui::new(80, 24);
    ui.write("첫 줄");
    ui.ctrl('j');
    ui.write("둘째 줄");
    ui.key(KeyCode::Enter, KeyModifiers::ALT);
    ui.write("셋째");
    assert_eq!(ui.sent(), []);
    let (first, column) = ui.find("첫 줄").unwrap();
    assert_eq!(ui.find("둘째 줄"), Some((first + 1, column)));
    // Up keeps the column where it can.
    ui.key(KeyCode::Up, NONE);
    assert_eq!(ui.cursor(), (first + 1, column + 4));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("첫 줄\n둘째 줄\n셋째"));
}

#[test]
fn cp12_pasted_text_is_sent_line_by_line_or_changed_unseen() {
    let mut ui = Ui::new(80, 24);
    let long = "x".repeat(10_000);
    ui.paste(&format!("한 줄\r\n두 줄\r\u{1b}[31m{long}"));
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    // Terminals paste a line break as a carriage return.
    assert_eq!(ui.sent(), submitted(&format!("한 줄\n두 줄\n␛[31m{long}")));
}

#[test]
fn cp12_input_wider_than_the_screen_cannot_be_seen() {
    let mut ui = Ui::new(20, 12);
    ui.write(&"가나다라마바사아자차".repeat(3));
    let (row, _) = ui.cursor();
    assert!(ui.rows()[row].contains("차"), "{}", ui.screen());
    for text in ["첫", "둘", "셋", "넷", "다섯", "여섯"] {
        ui.ctrl('j');
        ui.write(text);
        let (row, column) = ui.cursor();
        assert!(ui.rows()[row].trim_end().ends_with(text), "{}", ui.screen());
        assert!(column < 20);
    }
}

#[test]
fn cp12_prompt_is_lost_when_it_cannot_be_sent() {
    // Core drops a prompt while the session stops or after it ended.
    for (last, note) in [
        (Event::Abort, "멈추는 중"),
        (Event::HarnessExited, "끝난 세션"),
    ] {
        let mut ui = Ui::after(80, 24, fixtures::prompt("시작").into_iter().chain([last]));
        ui.write("다음 질문");
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), []);
        assert!(ui.screen().contains("다음 질문"), "{}", ui.screen());
        assert!(ui.rows().last().unwrap().contains(note), "{}", ui.screen());
    }

    // The session process takes nothing any more.
    let mut ui = Ui::new(80, 24);
    for n in 0..4 {
        ui.write(&n.to_string());
        ui.key(KeyCode::Enter, NONE);
    }
    ui.write("다섯째");
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.screen().contains("다섯째"));
    assert_eq!(ui.sent().len(), 4);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("다섯째"));
    assert!(!ui.screen().contains("다섯째"));
}

#[test]
fn cp08_stop_key_does_not_reach_the_session() {
    for (code, modifiers) in [
        (KeyCode::Esc, NONE),
        (KeyCode::Char('c'), KeyModifiers::CONTROL),
    ] {
        for start in [vec![Event::Submit("일".into())], fixtures::prompt("일")] {
            let mut ui = Ui::after(80, 24, start);
            ui.write("쓰던 글");
            ui.key(code, modifiers);
            assert_eq!(ui.sent(), [Command::Abort]);
            assert!(ui.screen().contains("쓰던 글"));
            assert!(!ui.app.is_done());
        }
    }
    // Ctrl+C stops from every page. There Esc goes back.
    let mut ui = Ui::after(80, 24, fixtures::prompt("일"));
    ui.ctrl('g');
    ui.ctrl('c');
    assert_eq!(ui.sent(), [Command::ShowDiff, Command::Abort]);
}

#[test]
fn cp12_one_key_press_closes_the_app_and_loses_the_input() {
    let mut ui = Ui::new(80, 24);
    ui.write("쓰던 글");
    ui.ctrl('d');
    assert!(!ui.app.is_done());
    ui.key(KeyCode::Left, NONE);
    ui.ctrl('d');
    assert!(!ui.app.is_done(), "the first press was taken back");
    ui.ctrl('d');
    assert!(ui.app.is_done());

    let mut ui = Ui::new(80, 24);
    ui.write("쓰던 글");
    ui.ctrl('c');
    assert!(!ui.screen().contains("쓰던 글"));
    ui.ctrl('c');
    assert!(!ui.app.is_done());
    ui.ctrl('c');
    assert!(ui.app.is_done());
    assert_eq!(ui.sent(), []);
}
