//! The keys of vim in the input, once they are switched on in the settings.

use crossterm::event::KeyCode;
use piecrust_client::approval::{Answer, Event as Decision};
use piecrust_client::{Command, Update};
use piecrust_core::Event;
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::Home;

use super::{NONE, Ui};

/// With vim switched on, over these events.
fn vim(events: Vec<Event>) -> (Ui, Home) {
    let home = Home::default();
    home.settings("tui").change(|s| s.vim = true).unwrap();
    let mut ui = Ui::after(80, 24, events);
    ui.app.settings_from(home.settings("tui"));
    ui.draw();
    (ui, home)
}

fn submitted(text: &str) -> Vec<Command> {
    vec![Command::Submit(text.into())]
}

impl Ui {
    fn esc(&mut self) {
        self.key(KeyCode::Esc, NONE);
    }
}

#[test]
fn cp12_vim_is_on_unasked_or_its_mode_is_not_seen() {
    let mut ui = Ui::new(80, 24);
    ui.write("dd");
    ui.esc();
    ui.write("x");
    assert!(!ui.screen().contains("모드"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("ddx"));

    ui.command("/설정");
    ui.pick("vim 방식");
    ui.key(KeyCode::Enter, NONE);
    ui.esc();
    ui.shows("입력 모드");
    ui.write("abc");
    ui.esc();
    ui.shows("일반 모드");
    ui.write("x");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("ab"));
}

#[test]
fn cp12_command_of_vim_writes_into_the_input_or_loses_it() {
    let (mut ui, _home) = vim(Vec::new());
    ui.write("foo bar");
    ui.esc();
    // Also as a Korean input source sends the keys: `0`, `d`, `w`.
    ui.write("0ㅇㅈ");
    ui.write("A baz");
    ui.esc();
    ui.write("u");
    // An arrow moves as ever, and a letter that is no command writes nothing.
    ui.key(KeyCode::Left, NONE);
    ui.write("zZq");
    ui.key(KeyCode::Backspace, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("bar"));
}

#[test]
fn cp12_escape_stops_the_run_from_insert_mode() {
    let (mut ui, _home) = vim(fixtures::stream_without_breaks(1));
    ui.write("다음 일");
    ui.shows("Esc 일반 모드");
    ui.esc();
    assert_eq!(ui.sent(), []);
    ui.shows("Esc 중단");
    // A command that is not whole ends first.
    ui.write("d");
    ui.esc();
    assert_eq!(ui.sent(), []);
    ui.esc();
    assert_eq!(ui.sent(), [Command::Abort(0)]);
}

#[test]
fn cp13_vim_takes_or_changes_the_key_of_an_answer() {
    let (mut ui, _home) = vim(fixtures::stream_without_breaks(1));
    ui.events([Event::Asked {
        id: "q1".into(),
        question: "어느 쪽인가요?".into(),
        choices: vec!["왼쪽".into(), "오른쪽".into()],
    }]);
    ui.esc();
    ui.shows("일반 모드");
    // The number of a choice is typed in either mode, and is no command.
    ui.write("2");
    ui.key(KeyCode::Enter, NONE);
    let reply = Command::Reply {
        id: "q1".into(),
        answer: Some("오른쪽".into()),
    };
    assert_eq!(ui.sent(), [reply]);

    // A card of an approval has its keys in either mode. Esc puts it down and leaves the mode
    // alone, and Ctrl+N refuses on the card while it would be a key of the input otherwise.
    let [push, ..] = fixtures::questions().map(|(question, _)| question);
    let card = |push| Update::Approval(Decision::Asked(push));
    for normal in [false, true] {
        let (mut ui, _home) = vim(fixtures::stream_without_breaks(1));
        if normal {
            ui.esc();
        }
        let mode = if normal {
            "일반 모드"
        } else {
            "입력 모드"
        };
        ui.update(card(push.clone()));
        ui.esc();
        ui.shows("Tab으로 보기");
        ui.shows(mode);
        assert_eq!(ui.sent(), []);
        ui.key(KeyCode::Tab, NONE);
        ui.ctrl('n');
        let sent = ui.sent();
        assert!(
            matches!(
                &sent[..],
                [Command::Answer {
                    answer: Answer::Deny,
                    ..
                }]
            ),
            "{sent:?}"
        );
    }
}
