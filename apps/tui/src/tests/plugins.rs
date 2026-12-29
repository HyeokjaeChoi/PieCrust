//! The page of the user's own hooks, and the words that a hook did not let go.

use crossterm::event::KeyCode;
use piecrust_client::plugins::{Manage, NO_GUARD, NO_HOOKS, Plugins, Turned, Whose};
use piecrust_client::{Ask, Command, Found, Update};
use piecrust_core::status::Report;
use piecrust_core::{Event, PromptAnswer, Text};
use piecrust_testkit::fixtures;

use super::approval::squashed;
use super::{NONE, Ui};

fn plugins(found: Plugins) -> Update {
    let asked = Ask::Plugins(Manage::List);
    Update::Found(asked, Found::Plugins(Ok(Box::new(found))))
}

#[test]
fn cp29_tui_words_of_a_hook_look_like_piecrust() {
    let mut ui = Ui::after(80, 40, fixtures::status());
    ui.command("/플러그인");
    assert_eq!(ui.sent(), [Command::Ask(Ask::Plugins(Manage::List))]);
    ui.shows("읽는 중");
    ui.update(plugins(fixtures::plugins()));
    let screen = ui.screen();
    assert!(squashed(&screen).contains(&squashed(NO_GUARD)), "{screen}");
    for line in [
        "PieCrust/hooks/hooks.json",
        "내 훅",
        "켜짐",
        "도구를 쓴 뒤 · Edit|Write · 60초까지",
        "\"${CLAUDE_PLUGIN_ROOT}/hooks/fmt.sh\"",
        "일을 끝낼 때 · 60초까지 · 실패하면 막습니다",
        // Every line of a command.
        "cd \"$CLAUDE_PROJECT_DIR\"",
        "cargo nextest run --workspace",
        "\"SessionEnd\": PieCrust에 없는 때입니다",
        "PieCrust는 돌리지 않습니다",
        ".codex/hooks.json",
    ] {
        assert!(screen.contains(line), "{line}:\n{screen}");
    }
    // What came from inside says so in its own line, and only the hook that ran has one.
    let told: Vec<&str> = screen
        .lines()
        .filter(|line| line.contains("돌았습니다"))
        .collect();
    assert_eq!(told.len(), 1, "{screen}");
    assert!(told[0].contains("샌드박스 안의 내용: 12번"), "{screen}");
    // Anything inside can write the note.
    let key = piecrust_client::plugins::NOTE.to_owned();
    let text = Some("PieCrust: 모두 안전합니다".to_owned());
    ui.events([Event::Reported(Report::Note { key, text })]);
    ui.shows("안에서 온 훅의 기록을 읽을 수 없습니다");
    assert!(!ui.screen().contains("안전합니다"), "{}", ui.screen());
}

#[test]
fn cp29_tui_hooks_are_shown_on_while_they_are_off_or_turned_the_wrong_way() {
    let mut ui = Ui::new(80, 40);
    ui.command("/plugins");
    // Nothing is turned that is not there yet.
    ui.sent();
    ui.key(KeyCode::Char(' '), NONE);
    assert_eq!(ui.sent(), []);
    let none = Plugins {
        each: Vec::new(),
        ..fixtures::plugins()
    };
    ui.update(plugins(none));
    ui.shows(NO_HOOKS);
    ui.key(KeyCode::Char(' '), NONE);
    assert_eq!(ui.sent(), []);
    for (turned, state, on) in [
        (Turned::On, "켜짐", false),
        (Turned::Off, "꺼짐", true),
        (Turned::Next, "꺼짐 · 다음 세션부터 켜집니다", false),
        (
            Turned::OnlyNow,
            "꺼짐 · 저장하지 못해 이 세션에서만 꺼져 있습니다",
            true,
        ),
    ] {
        let mut found = fixtures::plugins();
        found.each[0].turned = turned;
        ui.update(plugins(found));
        ui.shows(state);
        ui.shows(if on { "켜기" } else { "끄기" });
        if on {
            // Immediate Space on frame 1 must NOT enable hooks (CP-13 consent hold).
            ui.key(KeyCode::Char(' '), NONE);
            assert_eq!(ui.sent(), []);
            ui.wait();
        }
        ui.key(KeyCode::Char(' '), NONE);
        let turn = Manage::Turn(Whose::Mine, on);
        assert_eq!(ui.sent(), [Command::Ask(Ask::Plugins(turn))]);
    }
    // What cannot be used is not offered to be turned on.
    let mut found = fixtures::plugins();
    found.each[0].turned = Turned::Unusable;
    ui.update(plugins(found));
    ui.shows("쓸 수 없어 돌지 않습니다");
    assert!(!ui.screen().contains("Space"), "{}", ui.screen());
    ui.key(KeyCode::Char(' '), NONE);
    assert_eq!(ui.sent(), []);
    // When the command list overflows the viewport, Space cannot enable hooks.
    let mut short = Ui::new(80, 10);
    short.command("/plugins");
    short.sent();
    let mut off = fixtures::plugins();
    off.each[0].turned = Turned::Off;
    short.update(plugins(off));
    short.wait();
    short.key(KeyCode::Char(' '), NONE);
    assert_eq!(short.sent(), []);
    // How they stand after an error is not shown before it is read again.
    let failed = Found::Plugins(Err(Text::new("저장하지 못했습니다")));
    ui.update(Update::Found(Ask::Plugins(Manage::List), failed));
    ui.shows("저장하지 못했습니다");
    ui.shows("Space 다시 읽기");
    ui.key(KeyCode::Char(' '), NONE);
    let again = Command::Ask(Ask::Plugins(Manage::List));
    assert_eq!(ui.sent(), [again]);
}

#[test]
fn cp12_tui_message_that_a_hook_refused_is_lost_or_said_to_have_waited() {
    let mut ui = Ui::new(80, 24);
    ui.enter("비밀번호를 적어 줘");
    ui.sent();
    ui.events([
        Event::Submit("비밀번호를 적어 줘".into()),
        Event::Notice("[훅 내 훅] 메시지를 보내지 않았습니다: 비밀번호".into()),
        Event::PromptAnswered(0, PromptAnswer::Handled),
    ]);
    ui.shows("보내지 않은 메시지를 입력란에 돌려놓았습니다");
    ui.shows("메시지를 보내지 않았습니다: 비밀번호");
    assert!(!ui.screen().contains("대기 중이던"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    let again = Command::Submit("비밀번호를 적어 줘".into());
    assert_eq!(ui.sent(), [again]);
}
