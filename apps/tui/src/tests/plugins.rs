//! The page of the user's own hooks and the plugins, and the words that a hook did not let go.

use std::time::{Duration, Instant};

use crossterm::event::KeyCode;
use piecrust_client::plugins::{
    INSTALL, Manage, NO_GUARD, NO_HOOKS, Plugins, TRUST, Turned, Whose,
};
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
    let mut ui = Ui::after(80, 60, fixtures::status());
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
        // A plugin and all that it brings.
        "rust-kit",
        "버전 1.2.0",
        "온 곳 /Users/me/plugins/rust-kit",
        "스킬 review-rust",
        "명령 tidy",
        "MCP 서버 crates · \"node\"",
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

fn asked(manage: Manage) -> Command {
    Command::Ask(Ask::Plugins(manage))
}

fn folder(ui: &mut Ui, path: &str) {
    let candidate = Found::PluginFolder(Ok(Box::new(fixtures::candidate())));
    ui.update(Update::Found(Ask::PluginFolder(path.into()), candidate));
}

/// The page, with what a folder would bring on it.
fn reading(height: u16) -> Ui {
    let mut ui = Ui::new(80, height);
    ui.command("/플러그인");
    ui.update(plugins(fixtures::plugins()));
    ui.sent();
    ui.key(KeyCode::Char('i'), NONE);
    // The letters that are keys of the page are only letters here.
    ui.paste("~/is");
    ui.key(KeyCode::Char('r'), NONE);
    ui.shows("폴더: ~/isr");
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    let path = "~/isr";
    assert_eq!(ui.sent(), [Command::Ask(Ask::PluginFolder(path.into()))]);
    ui.shows("폴더를 읽는 중입니다");
    ui.key(KeyCode::Char('s'), NONE);
    assert_eq!(ui.sent(), []);
    folder(&mut ui, path);
    ui
}

fn pass(ui: &mut Ui, now: &mut Instant, seconds: u64) {
    *now += Duration::from_secs(seconds);
    ui.app.tick(*now);
}

fn yes() -> Command {
    asked(Manage::Install {
        from: Text::new("/Users/me/plugins/rust-kit"),
        hash: fixtures::candidate().hash,
    })
}

#[test]
fn cp29_tui_plugin_is_turned_on_before_it_was_shown_whole() {
    let mut ui = reading(20);
    let mut now = Instant::now();
    let mut seen = ui.screen();
    assert!(!seen.contains("믿을 때만"), "{seen}");
    pass(&mut ui, &mut now, 10);
    ui.key(KeyCode::Char('s'), NONE);
    assert_eq!(ui.sent(), []);
    ui.shows("끝까지 읽어야 켤 수 있습니다");
    // Enter would be too easy.
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    for _ in 0..10 {
        ui.key(KeyCode::PageDown, NONE);
        seen.push_str(&ui.screen());
    }
    for part in [
        "rust-kit · 1.2.0",
        "도구를 쓴 뒤 · Edit|Write · 60초까지",
        "\"${CLAUDE_PLUGIN_ROOT}/bin/fmt.sh\"",
        "\"node\" \"${CLAUDE_PLUGIN_ROOT}/server.mjs\"",
        "review-rust",
        "\"agents\": PieCrust가 쓰지 않는 종류입니다",
        "description: Rust 코드를 읽고",
        "\"bin/fmt.sh\" · 실행 파일 · 27바이트",
        "\"server.mjs\" · 5120바이트",
    ] {
        assert!(seen.contains(part), "{part}:\n{seen}");
    }
    assert!(squashed(&ui.screen()).contains(&squashed(TRUST)), "{seen}");
    // Not in the very moment in which the end comes into sight.
    ui.key(KeyCode::Char('s'), NONE);
    assert_eq!(ui.sent(), []);
    pass(&mut ui, &mut now, 1);
    ui.shows(INSTALL);
    ui.key(KeyCode::Char('s'), NONE);
    assert_eq!(ui.sent(), [yes()]);
    // A second press is not a second yes, and what did not work is said over what was read.
    ui.key(KeyCode::Char('s'), NONE);
    assert_eq!(ui.sent(), []);
    // An in-flight list reply must not close the reading view.
    ui.update(plugins(fixtures::plugins()));
    let seen = ui.screen();
    assert!(
        squashed(&seen).contains(&squashed("만든 사람을 믿을 때만")),
        "{seen}"
    );
    let Command::Ask(yes_ask) = yes() else {
        panic!("expected Ask");
    };
    let failed = Found::Plugins(Err(Text::new("디스크가 가득 찼습니다")));
    ui.update(Update::Found(yes_ask.clone(), failed));
    ui.shows("디스크가 가득 찼습니다");
    let seen = ui.screen();
    assert!(
        squashed(&seen).contains(&squashed("만든 사람을 믿을 때만")),
        "{seen}"
    );
    pass(&mut ui, &mut now, 1);
    ui.key(KeyCode::Char('s'), NONE);
    assert_eq!(ui.sent(), [yes()]);
    ui.update(Update::Found(
        yes_ask,
        Found::Plugins(Ok(Box::new(fixtures::plugins()))),
    ));
    ui.shows("PieCrust/hooks/hooks.json");
}

/// A folder without a plugin leaves nothing to say yes to, and leaving means no.
#[test]
fn cp29_tui_plugin_is_turned_on_without_a_yes() {
    let mut ui = reading(80);
    pass(&mut ui, &mut Instant::now(), 9);
    ui.key(KeyCode::Esc, NONE);
    ui.shows("PieCrust/hooks/hooks.json");
    ui.key(KeyCode::Char('s'), NONE);
    assert_eq!(ui.sent(), []);

    let mut ui = reading(80);
    let none = Found::PluginFolder(Err(Text::new("플러그인이 아닙니다")));
    ui.update(Update::Found(Ask::PluginFolder("/a".into()), none));
    ui.shows("플러그인이 아닙니다");
    pass(&mut ui, &mut Instant::now(), 9);
    ui.key(KeyCode::Char('s'), NONE);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp29_tui_file_of_a_plugin_cannot_be_read() {
    let mut ui = reading(80);
    for _ in 0..3 {
        ui.key(KeyCode::Tab, NONE);
        ui.screen();
    }
    ui.key(KeyCode::Char(' '), NONE);
    let path = Text::new("bin/fmt.sh");
    let hash = fixtures::candidate().hash;
    let ask = Ask::PluginFile {
        hash,
        path: path.clone(),
    };
    assert_eq!(ui.sent(), [Command::Ask(ask.clone())]);
    let text = Ok(Text::new("#!/bin/sh\ncargo fmt --all"));
    ui.update(Update::Found(ask, Found::PluginFile(path, text)));
    ui.shows("│ cargo fmt --all");
    ui.key(KeyCode::Char(' '), NONE);
    assert_eq!(ui.sent(), []);
    assert!(!ui.screen().contains("cargo fmt --all"), "{}", ui.screen());
}

#[test]
fn cp29_tui_key_means_another_plugin_than_the_marked_one() {
    let kit = || Whose::Plugin(Text::new("rust-kit"));
    let mut ui = Ui::new(80, 60);
    ui.command("/플러그인");
    let mut found = fixtures::plugins();
    found.each[1].turned = Turned::On;
    ui.update(plugins(found.clone()));
    ui.sent();
    // The user's own hooks cannot be deleted here.
    ui.key(KeyCode::Delete, NONE);
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Char('r'), NONE);
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Char(' '), NONE);
    assert_eq!(ui.sent(), [asked(Manage::Turn(kit(), false))]);
    // Another one comes before it, and the mark stays.
    let mut more = found.clone();
    more.each[1].whose = Whose::Plugin(Text::new("another"));
    more.each.push(found.each[1].clone());
    ui.update(plugins(more));
    ui.key(KeyCode::Char(' '), NONE);
    assert_eq!(ui.sent(), [asked(Manage::Turn(kit(), false))]);
    ui.key(KeyCode::Delete, NONE);
    assert_eq!(ui.sent(), []);
    ui.shows("\"rust-kit\" 플러그인을 지울까요?");
    ui.key(KeyCode::Esc, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Delete, NONE);
    ui.key(KeyCode::Enter, NONE);
    let gone = Manage::Remove(Text::new("rust-kit"));
    assert_eq!(ui.sent(), [asked(gone)]);
    ui.key(KeyCode::Char('r'), NONE);
    let from = Ask::PluginFolder("/Users/me/plugins/rust-kit".into());
    assert_eq!(ui.sent(), [Command::Ask(from)]);
}
