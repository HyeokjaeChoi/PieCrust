//! The tab of the user's own hooks and the plugins, and the words that a hook did not let go.

use piecrust_client::approval::Event as Approval;
use piecrust_client::plugins::{
    INSTALL, Manage, NO_GUARD, NO_HOOKS, NOT_USED, OF_THE_FOLDER, Plugins, Turned, Whose,
};
use piecrust_client::{Installing, Looks};
use piecrust_core::status::Report;
use piecrust_core::{Source, Text};

use super::costs::checks;
use super::*;

const LIST: Ask = Ask::Plugins(Manage::List);
/// The switch of the user's own hooks.
const MINE: &str = "내 훅";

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

    /// The switches, and whether each is on.
    fn turns(&self) -> Vec<(String, bool)> {
        checks(self, "switch")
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
        "~/Library/Application Support/PieCrust/hooks/hooks.json",
        "내 훅",
        "훅 쓰기",
        "도구를 쓴 뒤 · Edit|Write",
        "60초까지",
        "\"${CLAUDE_PLUGIN_ROOT}/hooks/fmt.sh\"",
        "일을 끝낼 때",
        "60초까지 · 실패하면 막습니다",
        // Every line of a command.
        "cd \"$CLAUDE_PROJECT_DIR\"\ncargo nextest run --workspace",
        NOT_USED,
        "SessionEnd: PieCrust에 없는 때입니다",
        OF_THE_FOLDER,
        ".codex/hooks.json",
    ] {
        assert!(texts.contains(&whole.to_owned()), "{whole}: {texts:#?}");
    }
    assert_eq!(ui.turns(), [(MINE.to_owned(), true)]);
    // What came from inside stands below its own mark, and only the hook that ran has some.
    let told: Vec<usize> = (0..texts.len())
        .filter(|&at| texts[at].contains("돌았습니다"))
        .collect();
    let [told] = told[..] else {
        panic!("{texts:#?}");
    };
    assert!(texts[told].starts_with("12번"), "{texts:#?}");
    assert_eq!(
        texts[told - 1],
        "도구를 쓴 뒤 · Edit|Write · 내 훅",
        "{texts:#?}"
    );
    assert_eq!(texts[told - 2], Source::Inside.label(), "{texts:#?}");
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
fn cp29_gui_hook_of_a_plugin_stands_where_the_plugin_does() {
    let mut ui = Ui::after((WIDE.0, 3000.0), fixtures::status());
    ui.hooks_tab();
    ui.update(plugins(fixtures::plugins()));
    let all = ui.window.elements();
    let left = |words: &str| {
        let found = all.iter().rfind(|one| one.text.as_deref() == Some(words));
        found.unwrap_or_else(|| panic!("{words}")).rect[0]
    };
    let plugin = left("rust-kit");
    for own in [
        "스킬",
        "MCP 서버 crates",
        "\"${CLAUDE_PLUGIN_ROOT}/bin/fmt.sh\"",
    ] {
        assert!(left(own) >= plugin + 16.0, "{own}: {} {plugin}", left(own));
    }
}

#[test]
fn cp29_gui_hooks_are_shown_on_while_they_are_off_or_turned_the_wrong_way() {
    let mut ui = Ui::new(WIDE);
    ui.hooks_tab();
    // Nothing is turned that is not there yet.
    assert_eq!(ui.turns(), Vec::new());
    let none = Plugins {
        each: Vec::new(),
        ..fixtures::plugins()
    };
    ui.update(plugins(none));
    assert!(ui.shows(NO_HOOKS));
    assert_eq!(ui.turns(), Vec::new());
    for (turned, state, on) in [
        (Turned::On, "훅 쓰기", false),
        (Turned::Off, "훅 쓰기", true),
        (Turned::Next, "다음 세션부터 켜집니다", false),
        (
            Turned::OnlyNow,
            "저장하지 못해 이 세션에서만 꺼져 있습니다",
            true,
        ),
    ] {
        let mut found = fixtures::plugins();
        found.each[0].turned = turned;
        ui.update(plugins(found));
        assert!(ui.texts().contains(&state.to_owned()), "{turned:?}");
        assert_eq!(ui.turns(), [(MINE.to_owned(), !on)], "{turned:?}");
        ui.click("switch", MINE);
        let turn = Manage::Turn(Whose::Mine, on);
        assert_eq!(ui.sent(), [Command::Ask(Ask::Plugins(turn))]);
    }
    // What cannot be used is not offered to be turned on.
    let mut found = fixtures::plugins();
    found.each[0].turned = Turned::Unusable;
    ui.update(plugins(found));
    assert!(ui.shows("쓸 수 없어 돌지 않습니다"));
    assert_eq!(ui.turns(), Vec::new());
    // How they stand after an error is not shown before it is read again.
    let failed = Found::Plugins(Err(Text::new("저장하지 못했습니다")));
    ui.update(Update::Found(LIST, failed));
    assert!(ui.shows("저장하지 못했습니다"));
    assert_eq!(ui.turns(), Vec::new());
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

const FROM: &str = "/Users/me/plugins/rust-kit";
const PICK: &str = "폴더에서 설치";
const LEAVE: &str = "그만두기";
/// Longer than all that is read here.
const TALL: (f32, f32) = (WIDE.0, 2600.0);

fn asked(manage: Manage) -> Command {
    Command::Ask(Ask::Plugins(manage))
}

fn folder(found: Result<(), &str>) -> Update {
    let found = match found {
        Ok(()) => Ok(Box::new(fixtures::candidate())),
        Err(why) => Err(Text::new(why)),
    };
    Update::Found(Ask::PluginFolder(FROM.into()), Found::PluginFolder(found))
}

fn yes() -> Command {
    asked(Manage::Install {
        from: Text::new(FROM),
        hash: fixtures::candidate().hash,
    })
}

#[derive(Clone, Copy)]
enum To {
    Top,
    End,
}

impl Ui {
    /// The tab, and a folder that the user picks there with the dialog of the system.
    fn picks(size: (f32, f32)) -> Self {
        let mut ui = Self::new(size);
        ui.hooks_tab();
        ui.update(plugins(fixtures::plugins()));
        // By the keyboard, which brings it into sight where the window is low.
        ui.tab_to(PICK);
        ui.press(Key::Enter);
        ui.pick();
        ui
    }

    fn pick(&mut self) {
        let core = self.window.core_mut();
        let (_, options) = core.file_dialog().expect("a dialog");
        assert_eq!(options.confirm_label.as_deref(), Some("읽어 보기"));
        self.window.resolve_file_dialog(Some(FROM.into())).unwrap();
        self.settle();
        assert_eq!(self.sent(), [Command::Ask(Ask::PluginFolder(FROM.into()))]);
        assert!(self.shows("폴더를 읽는 중입니다"));
    }

    /// The wheel over the body of the panel, to one of its ends, and then only a tenth of a
    /// second.
    fn roll(&mut self, to: To) {
        let (width, height) = self.size;
        let by = match to {
            To::Top => 20_000.0,
            To::End => -20_000.0,
        };
        let core = self.window.core_mut();
        core.wheel(width - 100.0, height - 100.0, by);
        for _ in 0..6 {
            self.frame(PresentedOutcome::Presented(None));
        }
    }

    /// Whether the yes to what is read is there to be pressed.
    fn offers(&self) -> bool {
        let mut elements = self.window.elements().into_iter();
        let found = elements.find(|element| {
            element.role == "button" && element.accessible_name.as_deref() == Some(INSTALL)
        });
        !found.expect("the button").disabled
    }

    /// Presses the yes, wherever it is, if it can be pressed at all.
    fn try_yes(&mut self) {
        let _outside = self.window.try_click_by_role("button", INSTALL);
        for _ in 0..3 {
            self.frame(PresentedOutcome::Presented(None));
        }
    }
}

/// What the user reads of the candidate, as the shared rule writes it.
/// Names in a line of a file or of what is not used are in the code font in the place of the marks.
fn written() -> Vec<String> {
    let mut installing = Installing::default();
    installing.look(FROM);
    let found = Found::PluginFolder(Ok(Box::new(fixtures::candidate())));
    installing.arrived(found);
    let paragraphs = installing.paragraphs().iter();
    let words = paragraphs.map(|it| match it.looks {
        Looks::File | Looks::Bad => it.words.replace('"', ""),
        _ => it.words.clone(),
    });
    words.collect()
}

#[test]
fn cp29_gui_plugin_is_turned_on_before_it_was_shown_whole() {
    let mut ui = Ui::picks(SMALL);
    ui.update(folder(Ok(())));
    // All of it, in this order, and each as a text of its own.
    let texts = ui.texts();
    let mut rest = texts.iter();
    for words in written() {
        assert!(rest.any(|text| *text == words), "{words}: {texts:#?}");
    }
    ui.seconds(3);
    assert!(!ui.offers());
    ui.try_yes();
    // Nor does a key press it that was not moved there.
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);

    // Not in the very moment in which the end comes into sight.
    ui.roll(To::End);
    assert!(!ui.offers());
    ui.seconds(2);
    assert!(ui.offers());
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    // The user has gone up again.
    ui.roll(To::Top);
    assert!(!ui.offers());
    ui.roll(To::End);
    assert!(!ui.offers());
    ui.try_yes();
    assert_eq!(ui.sent(), []);

    // Under an approval.
    ui.roll(To::End);
    ui.seconds(2);
    let [question, ..] = fixtures::questions().map(|(question, _)| question);
    ui.asks(&question);
    assert!(ui.is_asking() && !ui.offers());
    ui.seconds(2);
    assert!(!ui.offers());
    ui.update(Update::Approval(Approval::Over));
    drop(ui.sent());
    ui.seconds(2);
    assert!(ui.offers());

    // Another tab, and back: the time before a yes counts begins anew.
    ui.click("tab", "지침");
    ui.seconds(2);
    ui.click("tab", "훅");
    drop(ui.sent());
    ui.roll(To::Top);
    assert!(!ui.offers());
    ui.roll(To::End);
    assert!(!ui.offers());
    ui.seconds(2);
    assert!(ui.offers());

    ui.click("button", INSTALL);
    assert_eq!(ui.sent(), [yes()]);
    // Once is enough.
    assert!(!ui.offers());
    ui.try_yes();
    assert_eq!(ui.sent(), []);
    // An in-flight list reply must not close the reading view.
    ui.update(plugins(fixtures::plugins()));
    assert!(ui.shows("믿을 때만"));
    // What did not work is said above what was read.
    let yes_ask = Ask::Plugins(Manage::Install {
        from: Text::new(FROM),
        hash: fixtures::candidate().hash,
    });
    let failed = Found::Plugins(Err(Text::new("디스크가 가득 찼습니다")));
    ui.update(Update::Found(yes_ask.clone(), failed));
    assert!(ui.shows("디스크가 가득 찼습니다") && ui.shows("믿을 때만"));
    ui.roll(To::End);
    ui.seconds(2);
    ui.click("button", INSTALL);
    assert_eq!(ui.sent(), [yes()]);
    ui.update(Update::Found(
        yes_ask,
        Found::Plugins(Ok(Box::new(fixtures::plugins()))),
    ));
    assert!(ui.shows("PieCrust/hooks/hooks.json"));
    assert!(!ui.names("button").contains(&INSTALL.to_owned()));
}

/// Where the window has room for all of it, the end is in sight at once.
#[test]
fn cp29_gui_plugin_is_turned_on_without_a_yes() {
    let mut ui = Ui::picks(TALL);
    ui.update(folder(Ok(())));
    ui.seconds(2);
    assert!(ui.offers());
    // Leaving means no, and what comes late opens nothing.
    ui.click("button", LEAVE);
    assert!(ui.shows("PieCrust/hooks/hooks.json"));
    ui.update(folder(Ok(())));
    assert!(!ui.names("button").contains(&INSTALL.to_owned()));
    assert_eq!(ui.sent(), []);

    // A folder that is no plugin leaves nothing to say yes to.
    ui.click("button", PICK);
    ui.pick();
    ui.update(folder(Err("플러그인이 아닙니다")));
    ui.seconds(2);
    assert!(ui.shows("플러그인이 아닙니다"));
    assert!(!ui.names("button").contains(&INSTALL.to_owned()));
    ui.click("button", LEAVE);
    assert!(!ui.shows("플러그인이 아닙니다"));
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp29_gui_file_of_a_plugin_cannot_be_read() {
    let mut ui = Ui::picks(TALL);
    ui.update(folder(Ok(())));
    let path = Text::new("bin/fmt.sh");
    let ask = Ask::PluginFile {
        hash: fixtures::candidate().hash,
        path: path.clone(),
    };
    ui.click("button", "\"bin/fmt.sh\" 내용");
    assert_eq!(ui.sent(), [Command::Ask(ask.clone())]);
    assert!(ui.shows("읽는 중입니다"));
    let text = Ok(Text::new("#!/bin/sh\ncargo fmt --all"));
    ui.update(Update::Found(
        ask.clone(),
        Found::PluginFile(path.clone(), text),
    ));
    assert!(
        ui.texts()
            .contains(&"#!/bin/sh\ncargo fmt --all".to_owned())
    );
    ui.click("button", "\"bin/fmt.sh\" 내용");
    assert_eq!(ui.sent(), []);
    assert!(!ui.shows("cargo fmt --all"));
    // Why it cannot be read is said in its place.
    ui.click("button", "\"bin/fmt.sh\" 내용");
    assert_eq!(ui.sent(), [Command::Ask(ask.clone())]);
    let why = Err(Text::new("글이 아닙니다"));
    ui.update(Update::Found(ask, Found::PluginFile(path, why)));
    assert!(ui.shows("글이 아닙니다"));
}

#[test]
fn cp29_gui_button_means_another_plugin_than_its_own() {
    let kit = || Whose::Plugin(Text::new("rust-kit"));
    let mut ui = Ui::new(TALL);
    ui.hooks_tab();
    let mut found = fixtures::plugins();
    found.each[1].turned = Turned::On;
    ui.update(plugins(found.clone()));
    let texts = ui.texts();
    for fact in [
        "버전 1.2.0 · 켜짐",
        "/Users/me/plugins/rust-kit",
        "review-rust",
        "tidy",
        "MCP 서버 crates",
        "\"node\" \"${CLAUDE_PLUGIN_ROOT}/server.mjs\"",
    ] {
        assert!(texts.contains(&fact.to_owned()), "{fact}: {texts:#?}");
    }
    // The user's own hooks cannot be read again or deleted here.
    let buttons = ui.names("button");
    for none in ["내 훅 다시 읽기", "내 훅 지우기"] {
        assert!(!buttons.contains(&none.to_owned()), "{buttons:?}");
    }
    ui.click("button", "rust-kit 끄기");
    assert_eq!(ui.sent(), [asked(Manage::Turn(kit(), false))]);
    // Another one comes before it.
    let mut more = found.clone();
    more.each[1].whose = Whose::Plugin(Text::new("another"));
    more.each[1].from = Some(Text::new("/Users/me/plugins/another"));
    more.each.push(found.each[1].clone());
    ui.update(plugins(more));
    ui.click("button", "rust-kit 끄기");
    assert_eq!(ui.sent(), [asked(Manage::Turn(kit(), false))]);
    ui.click("button", "rust-kit 다시 읽기");
    assert_eq!(ui.sent(), [Command::Ask(Ask::PluginFolder(FROM.into()))]);
    ui.click("button", LEAVE);

    // Deleting asks first, and Enter keeps it.
    ui.click("button", "rust-kit 지우기");
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("\"rust-kit\" 플러그인을 지울까요?"));
    assert!(ui.shows("온 폴더는 그대로 남습니다"));
    ui.press(Key::Enter);
    assert!(!ui.shows("플러그인을 지울까요?"));
    assert_eq!(ui.sent(), []);
    ui.click("button", "rust-kit 지우기");
    ui.click("button", "지우기");
    let gone = Manage::Remove(Text::new("rust-kit"));
    assert_eq!(ui.sent(), [asked(gone)]);
}
