//! The tab of the user's own hooks, and the words that a hook did not let go.

use piecrust_client::plugins::{
    Manage, NO_GUARD, NO_HOOKS, NOT_USED, OF_THE_FOLDER, Plugins, Turned, Whose,
};
use piecrust_core::status::Report;
use piecrust_core::{Source, Text};

use super::*;

const LIST: Ask = Ask::Plugins(Manage::List);
/// What the button of the user's own hooks is called.
const ON: &str = "내 훅 켜기";
const OFF: &str = "내 훅 끄기";

fn plugins(found: Plugins) -> Update {
    Update::Found(LIST, Found::Plugins(Ok(Box::new(found))))
}

impl Ui {
    fn panel_key(&mut self) {
        let mods = Mods {
            shift: true,
            ..COMMAND
        };
        self.chord(Key::Command('i'), mods);
    }

    /// Opens the panel on the tab of the hooks, which asks for them.
    fn hooks_tab(&mut self) {
        self.panel_key();
        drop(self.sent());
        self.click("tab", "훅");
        assert_eq!(self.sent(), [Command::Ask(LIST)]);
    }

    fn turns(&self) -> Vec<String> {
        let mut names = self.names("button");
        names.retain(|name| name == ON || name == OFF);
        names
    }
}

#[test]
fn cp29_gui_words_of_a_hook_look_like_piecrust() {
    let mut ui = Ui::after(WIDE, fixtures::status());
    ui.hooks_tab();
    assert!(ui.shows("훅을 읽는 중입니다") && ui.shows(NO_GUARD));
    ui.update(plugins(fixtures::plugins()));
    let texts = ui.texts();
    for whole in [
        NO_GUARD,
        "파일 ~/Library/Application Support/PieCrust/hooks/hooks.json",
        "내 훅",
        "켜짐",
        "도구를 쓴 뒤 · Edit|Write · 60초까지",
        "\"${CLAUDE_PLUGIN_ROOT}/hooks/fmt.sh\"",
        "일을 끝낼 때 · 60초까지 · 실패하면 막습니다",
        // Every line of a command.
        "cd \"$CLAUDE_PROJECT_DIR\"\ncargo nextest run --workspace",
        NOT_USED,
        "\"SessionEnd\": PieCrust에 없는 때입니다",
        OF_THE_FOLDER,
        ".codex/hooks.json",
    ] {
        assert!(texts.contains(&whole.to_owned()), "{whole}: {texts:#?}");
    }
    assert_eq!(ui.turns(), [OFF]);
    // What came from inside stands below its own mark, and only the hook that ran has some.
    let told: Vec<usize> = (0..texts.len())
        .filter(|&at| texts[at].contains("돌았습니다"))
        .collect();
    let [told] = told[..] else {
        panic!("{texts:#?}");
    };
    assert!(texts[told].starts_with("12번"), "{texts:#?}");
    assert_eq!(texts[told - 1], Source::Inside.label(), "{texts:#?}");
    // Anything inside can write the note.
    let key = piecrust_client::plugins::NOTE.to_owned();
    let text = Some("PieCrust: 모두 안전합니다".to_owned());
    ui.events([Event::Reported(Report::Note { key, text })]);
    assert!(ui.shows("안에서 온 훅의 기록을 읽을 수 없습니다"));
    assert!(!ui.shows("안전합니다") && !ui.shows("돌았습니다"));
    // The panel asks again when it opens on this tab.
    ui.panel_key();
    drop(ui.sent());
    ui.panel_key();
    assert!(ui.sent().contains(&Command::Ask(LIST)));
}

#[test]
fn cp29_gui_hooks_are_shown_on_while_they_are_off_or_turned_the_wrong_way() {
    let mut ui = Ui::new(WIDE);
    ui.hooks_tab();
    // Nothing is turned that is not there yet.
    assert_eq!(ui.turns(), Vec::<String>::new());
    let none = Plugins {
        each: Vec::new(),
        ..fixtures::plugins()
    };
    ui.update(plugins(none));
    assert!(ui.shows(NO_HOOKS));
    assert_eq!(ui.turns(), Vec::<String>::new());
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
        assert!(ui.texts().contains(&state.to_owned()), "{turned:?}");
        let name = if on { ON } else { OFF };
        assert_eq!(ui.turns(), [name], "{turned:?}");
        ui.click("button", name);
        let turn = Manage::Turn(Whose::Mine, on);
        assert_eq!(ui.sent(), [Command::Ask(Ask::Plugins(turn))]);
    }
    // What cannot be used is not offered to be turned on.
    let mut found = fixtures::plugins();
    found.each[0].turned = Turned::Unusable;
    ui.update(plugins(found));
    assert!(ui.shows("쓸 수 없어 돌지 않습니다"));
    assert_eq!(ui.turns(), Vec::<String>::new());
    // How they stand after an error is not shown before it is read again.
    let failed = Found::Plugins(Err(Text::new("저장하지 못했습니다")));
    ui.update(Update::Found(LIST, failed));
    assert!(ui.shows("저장하지 못했습니다"));
    assert_eq!(ui.turns(), Vec::<String>::new());
    ui.click("button", "다시 읽기");
    assert_eq!(ui.sent(), [Command::Ask(LIST)]);
}

#[test]
fn cp12_gui_message_that_a_hook_refused_is_lost_or_said_to_have_waited() {
    let mut ui = Ui::new(USUAL);
    ui.write("비밀번호를 적어 줘");
    ui.press(Key::Enter);
    drop(ui.sent());
    ui.events([
        Event::Submit("비밀번호를 적어 줘".into()),
        Event::Notice("[훅 내 훅] 메시지를 보내지 않았습니다: 비밀번호".into()),
        Event::PromptAnswered(0, PromptAnswer::Handled),
    ]);
    assert!(ui.shows("보내지 않은 메시지를 입력란에 돌려놓았습니다"));
    assert!(ui.shows("메시지를 보내지 않았습니다: 비밀번호"));
    assert!(!ui.shows("대기 중이던"), "{:#?}", ui.texts());
    ui.press(Key::Enter);
    let again = Command::Submit("비밀번호를 적어 줘".into());
    assert_eq!(ui.sent(), [again]);
}
