//! The keys of vim in the input, once they are switched on in the settings, and the earlier
//! prompts behind the up key.

use piecrust_client::Command;
use piecrust_core::Event;
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::Home;

use super::*;

/// The window with vim switched on, over these events.
fn vim(events: Vec<Event>) -> (Ui, Home) {
    let home = Home::default();
    home.settings("gui").change(|s| s.vim = true).unwrap();
    let mut ui = Ui::kept(
        USUAL,
        false,
        Some(Open::Existing(id(9))),
        Some(home.settings("gui")),
    );
    ui.update(attached(9, "~/work", Session::default()));
    ui.events(events);
    drop(ui.sent());
    (ui, home)
}

/// Keys as a keyboard sends them, one by one.
fn keys(ui: &mut Ui, keys: &str) {
    for key in keys.chars() {
        ui.press(Key::Text(key.into()));
    }
}

fn draft(ui: &Ui) -> &str {
    ui.window.state.draft()
}

#[test]
fn cp12_gui_vim_is_on_unasked_or_its_mode_is_not_seen() {
    let mut ui = Ui::new(USUAL);
    drop(ui.sent());
    keys(&mut ui, "dd");
    ui.press(Key::Escape);
    keys(&mut ui, "x");
    assert_eq!(draft(&ui), "ddx");
    assert!(!ui.shows("입력 모드") && !ui.shows("일반 모드"));

    ui.choose("설정");
    ui.click("switch", "vim 방식");
    ui.press(Key::Escape);
    ui.click("textbox", "메시지");
    assert!(ui.shows("입력 모드"));
    ui.press(Key::Escape);
    assert!(ui.shows("일반 모드"));
    keys(&mut ui, "x");
    assert_eq!(draft(&ui), "dd");
}

#[test]
fn cp12_gui_command_of_vim_writes_into_the_input_or_loses_it() {
    let (mut ui, _home) = vim(Vec::new());
    keys(&mut ui, "foo bar");
    ui.press(Key::Escape);
    // Also with a Korean input source: `0`, `d`, `w`.
    keys(&mut ui, "0ㅇㅈ");
    assert_eq!(draft(&ui), "bar");
    keys(&mut ui, "A baz");
    ui.press(Key::Escape);
    assert_eq!(draft(&ui), "bar baz");
    keys(&mut ui, "uzq");
    ui.press(Key::Backspace);
    assert_eq!(draft(&ui), "bar");
    keys(&mut ui, "yyp");
    assert_eq!(draft(&ui), "bar\nbar");
    // Enter sends from normal mode too, and the next message starts in insert mode.
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit("bar\nbar".into())]);
    assert!(ui.shows("입력 모드"));
}

/// The buttons stand in the input, whose keys are for what is written.
#[test]
fn cp12_gui_key_on_a_button_in_the_input_sends_the_message() {
    let (mut ui, _home) = vim(super::makers::chosen_of(3, 1).to_vec());
    keys(&mut ui, "foo");
    ui.press(Key::Escape);
    ui.tab_to("모델, Sonnet 1");
    ui.press(Key::Up);
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert_eq!(draft(&ui), "foo");
    assert_eq!(ui.names("menu"), ["모델"]);
}

#[test]
fn cp12_gui_korean_composition_is_broken_by_vim() {
    let (mut ui, _home) = vim(fixtures::stream_without_breaks(1));
    ui.window
        .ime(Ime::Preedit("한".into(), Some((3, 3)), Vec::new()));
    ui.settle();
    // Esc is for the input method: the syllable and the mode stay, and the run goes on.
    ui.press(Key::Escape);
    assert!(ui.shows("입력 모드"));
    assert_eq!(ui.sent(), []);
    ui.window.ime(Ime::Commit("한".into()));
    ui.settle();
    ui.write("글");
    assert_eq!(draft(&ui), "한글");
    // In normal mode the input method writes nothing into the text.
    ui.press(Key::Escape);
    ui.write("ㅇㅇ");
    assert_eq!(draft(&ui), "한글");
    assert!(ui.shows("일반 모드"));
    keys(&mut ui, "a");
    ui.write("날");
    assert_eq!(draft(&ui), "한글날");
}

#[test]
fn cp12_gui_escape_stops_the_run_from_insert_mode() {
    let (mut ui, _home) = vim(fixtures::stream_without_breaks(1));
    keys(&mut ui, "다음 일");
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), []);
    // A command that is not whole ends first.
    keys(&mut ui, "d");
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), []);
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), [Command::Abort(0)]);
    assert_eq!(draft(&ui), "다음 일");
}

#[test]
fn cp13_gui_vim_takes_or_changes_the_key_of_an_answer() {
    let (mut ui, _home) = vim(fixtures::stream_without_breaks(1));
    ui.events([Event::Asked {
        id: "q1".into(),
        question: "어느 쪽인가요?".into(),
        choices: vec!["왼쪽".into(), "오른쪽".into()],
    }]);
    ui.press(Key::Escape);
    keys(&mut ui, "2");
    assert_eq!(draft(&ui), "2");
    ui.press(Key::Enter);
    let reply = Command::Reply {
        id: "q1".into(),
        answer: Some("2".into()),
    };
    assert_eq!(ui.sent(), [reply]);

    // Once the card of an approval is open the keyboard is its own: the input and its mode stay as
    // they were, Esc puts the card down, and nothing is answered. A question does not take the
    // keyboard from somebody who writes (cp13_gui_question_takes_the_keyboard_...), so it is
    // opened from its row.
    let (mut ui, _home) = vim(fixtures::stream_without_breaks(1));
    keys(&mut ui, "남은 글");
    ui.press(Key::Escape);
    let [push, ..] = fixtures::questions().map(|(question, _)| question);
    ui.asks(&push);
    if !ui.is_asking() {
        ui.click("button", "승인 보기");
        ui.shortly();
    }
    assert!(ui.is_asking());
    keys(&mut ui, "ddix");
    assert_eq!(draft(&ui), "남은 글");
    ui.press(Key::Escape);
    assert!(!ui.is_asking());
    assert_eq!(draft(&ui), "남은 글");
    assert!(ui.shows("일반 모드"));
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp12_gui_earlier_prompt_does_not_come_back_or_replaces_what_was_written() {
    let mut events = fixtures::prompt("첫 질문");
    events.extend(fixtures::prompt("/둘째"));
    events.extend(fixtures::prompt("셋째\n질문"));
    let mut ui = Ui::after(USUAL, events);
    keys(&mut ui, "쓰던 글");
    // In the text the key moves the caret, and only at its start it goes back.
    ui.press(Key::Up);
    assert_eq!(draft(&ui), "쓰던 글");
    ui.press(Key::Up);
    assert_eq!(draft(&ui), "셋째\n질문");
    // Also past a prompt that opens the list of commands.
    ui.press(Key::Up);
    ui.press(Key::Up);
    assert_eq!(draft(&ui), "첫 질문");
    ui.press(Key::Up);
    ui.press(Key::Up);
    assert_eq!(draft(&ui), "첫 질문");
    for _ in 0..4 {
        ui.press(Key::Down);
    }
    assert_eq!(draft(&ui), "쓰던 글");

    // Vim has the caret on the last character, and the prompts come back the same.
    let mut events = fixtures::prompt("첫 질문");
    events.extend(fixtures::prompt("둘째"));
    let (mut ui, _home) = vim(events);
    ui.press(Key::Escape);
    ui.press(Key::Up);
    ui.press(Key::Up);
    assert_eq!(draft(&ui), "첫 질문");
}
