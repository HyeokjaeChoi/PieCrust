use piecrust_client::aside::{AsideAsk, Asides};
use piecrust_client::beside::{ANSWERED, NONE};

use super::goal::value;
use super::*;

const PANEL: &str = "곁질문";
const FIELD: &str = "질문";
const ASK: &str = "묻기";

fn look() -> Command {
    Command::Ask(Ask::Aside(AsideAsk::Look))
}

fn follow(version: u64) -> Command {
    Command::Ask(Ask::Aside(AsideAsk::Follow(version)))
}

/// The commands, and the one question among them.
fn asked(sent: &[Command]) -> (Ask, String) {
    let mut puts = sent.iter().filter_map(|command| match command {
        Command::Ask(ask @ Ask::Aside(AsideAsk::Put { question, .. })) => {
            Some((ask.clone(), question.clone()))
        }
        _ => None,
    });
    let put = puts
        .next()
        .unwrap_or_else(|| panic!("no question in {sent:?}"));
    assert_eq!(puts.next(), None, "{sent:?}");
    put
}

fn questions(sent: &[Command]) -> usize {
    let put =
        |command: &&Command| matches!(command, Command::Ask(Ask::Aside(AsideAsk::Put { .. })));
    sent.iter().filter(put).count()
}

fn answered(ui: &mut Ui, ask: Ask, asides: Asides) {
    ui.update(Update::Found(ask, Found::Asides(Ok(asides))));
}

/// Those of [`fixtures::asides`] with this version, where the open one is done or not.
fn told(version: u64, done: bool) -> Asides {
    let mut asides = fixtures::asides();
    asides.version = version;
    if done {
        for aside in asides.all.iter_mut().filter(|aside| aside.state.is_open()) {
            aside.state = piecrust_client::aside::State::Done;
        }
    }
    asides
}

/// A wide window with the panel open.
fn open() -> Ui {
    let mut ui = Ui::new(WIDE);
    ui.open_panel(PANEL);
    assert_eq!(ui.sent(), [look()]);
    ui
}

fn command(ui: &mut Ui, words: &str) {
    ui.click("textbox", "메시지");
    ui.write(words);
    ui.press(Key::Enter);
}

#[test]
fn cp32_gui_side_question_is_asked_without_a_press_of_the_user() {
    let mut ui = open();
    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    for (field, words) in [(FIELD, "붙인 질문\n"), ("메시지", "/btw 붙인 질문\n")] {
        clipboard.set_text(words);
        ui.click("textbox", field);
        ui.chord(Key::Command('v'), COMMAND);
        assert_eq!(ui.sent(), [], "{field}");
    }
    // Shift+Enter breaks the line, as in the composer.
    ui.click("textbox", FIELD);
    ui.chord(
        Key::Enter,
        Mods {
            shift: true,
            ..Mods::NONE
        },
    );
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp32_gui_written_question_is_not_asked_or_asked_with_other_words() {
    for written in ["/btw 지금 뭐 해?", "/곁질문 지금 뭐 해?"] {
        let mut ui = Ui::new(WIDE);
        command(&mut ui, written);
        let sent = ui.sent();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert_eq!(sent[0], look());
        assert_eq!(asked(&sent).1, "지금 뭐 해?");
        assert!(ui.names("region").iter().any(|name| name == PANEL));
        assert_eq!(
            (value(&ui, "메시지"), value(&ui, FIELD)),
            Default::default()
        );
    }
    // The command alone asks nothing, and the keyboard is in the field.
    let mut ui = Ui::new(WIDE);
    command(&mut ui, "/btw");
    assert_eq!(ui.sent(), [look()]);
    ui.write("왜?");
    assert_eq!(value(&ui, FIELD), "왜?");
    ui.press(Key::Enter);
    assert_eq!(asked(&ui.sent()).1, "왜?");
    assert_eq!(value(&ui, FIELD), "");
    ui.write("그럼?");
    ui.click("button", ASK);
    assert_eq!(asked(&ui.sent()).1, "그럼?");
    ui.click("button", ASK);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp32_gui_refused_question_loses_its_words() {
    let mut ui = open();
    ui.click("textbox", FIELD);
    ui.write("첫 질문");
    ui.press(Key::Enter);
    let (put, _) = asked(&ui.sent());
    // Written while it was on its way.
    ui.write("다음");
    let why = "동시에 셋까지 물을 수 있습니다";
    ui.update(Update::Found(put, Found::Asides(Err(Text::new(why)))));
    assert!(ui.shows(why), "{:#?}", ui.texts());
    assert_eq!(value(&ui, FIELD), "다음\n첫 질문");

    // One that is too long never leaves, whichever way it was written.
    let long = "a".repeat((4 << 10) + 1);
    ui.click("textbox", FIELD);
    ui.chord(Key::Command('a'), COMMAND);
    ui.press(Key::Backspace);
    command(&mut ui, &format!("/btw {long}"));
    assert_eq!(questions(&ui.sent()), 0);
    assert_eq!(value(&ui, FIELD), long);
    assert!(ui.shows("4KB까지"));
    ui.click("button", ASK);
    assert_eq!(ui.sent(), []);
    assert_eq!(value(&ui, FIELD), long);
}

#[test]
fn cp32_gui_question_that_could_not_leave_is_lost() {
    let mut ui = open();
    // The link has room for four commands, and nobody takes these.
    for _ in 0..4 {
        ui.click("textbox", FIELD);
        ui.write("q");
        ui.press(Key::Enter);
    }
    ui.write("남는 질문");
    ui.press(Key::Enter);
    assert_eq!(value(&ui, FIELD), "남는 질문");
    assert_eq!(questions(&ui.sent()), 4);
}

#[test]
fn cp32_gui_answers_are_unseen_or_their_buttons_name_another_question() {
    let mut ui = open();
    assert!(ui.shows("곁질문을 읽는 중입니다"));
    let look = Ask::Aside(AsideAsk::Look);
    answered(&mut ui, look.clone(), Asides::default());
    assert!(ui.shows(NONE) && !ui.shows("읽는 중"));
    answered(&mut ui, look, told(1, false));
    assert!(ui.shows("샌드박스 안의 내용"), "{:#?}", ui.texts());
    assert!(ui.shows("Duration::from_secs") && ui.shows("429: too many requests"));
    assert!(ui.shows("답하는 중입니다") && !ui.shows(NONE));
    // The newest is the first.
    let buttons: Vec<String> = ui
        .names("button")
        .into_iter()
        .filter(|name| name.starts_with("멈추기") || name.starts_with("치우기"))
        .collect();
    let names = [
        "멈추기: 지금까지 바꾼 파일은?",
        "치우기: 이 상수는 어디서 왔어?",
        "치우기: retry_after는 초야, 밀리초야?",
    ];
    assert_eq!(buttons, names);
    assert_eq!(ui.sent(), [follow(1)]);
    for (name, id) in names.into_iter().zip([3, 2, 1]) {
        let drop = [Command::Ask(Ask::Aside(AsideAsk::Drop(id)))];
        ui.click("button", name);
        assert_eq!(ui.sent(), drop, "{name}");
        ui.window.focus_by_role("button", name);
        ui.press(Key::Enter);
        assert_eq!(ui.sent(), drop, "{name}");
    }
}

#[test]
fn cp32_gui_refusal_of_the_provider_is_shown_as_it_came_alone() {
    let mut ui = open();
    let came = r#"429 {"type":"error","error":{"type":"rate_limit_error"}}"#;
    let mut asides = told(1, true);
    for aside in &mut asides.all {
        aside.state = piecrust_client::aside::State::Failed(Text::new(came));
    }
    answered(&mut ui, Ask::Aside(AsideAsk::Look), asides);
    let texts = ui.texts();
    let ours = |text: &String| text.contains("요청 한도에 걸렸습니다") && !text.contains("429");
    assert!(texts.iter().any(ours), "{texts:#?}");
    assert!(ui.shows("받은 답") && ui.shows(came), "{texts:#?}");
}

#[test]
fn cp32_gui_answer_comes_while_the_panel_is_closed_without_a_word() {
    for closes in [false, true] {
        let mut ui = Ui::new(WIDE);
        command(&mut ui, "/btw 왜?");
        let (put, _) = asked(&ui.sent());
        answered(&mut ui, put, told(1, false));
        if closes {
            ui.open_panel(PANEL);
            assert!(ui.names("region").iter().all(|name| name != PANEL));
        }
        assert!(!ui.shows(ANSWERED));
        answered(&mut ui, Ask::Aside(AsideAsk::Follow(1)), told(2, true));
        assert_eq!(ui.shows(ANSWERED), closes, "{:#?}", ui.texts());
    }
}

#[test]
fn cp32_gui_next_answer_is_never_asked_for_or_asked_for_twice() {
    let mut ui = Ui::new(WIDE);
    command(&mut ui, "/btw 왜?");
    let (put, _) = asked(&ui.sent());
    answered(&mut ui, put, told(1, false));
    assert_eq!(ui.sent(), [follow(1)]);
    // Another answer while the session has that one still.
    answered(&mut ui, Ask::Aside(AsideAsk::Look), told(1, false));
    assert_eq!(ui.sent(), []);
    answered(&mut ui, Ask::Aside(AsideAsk::Follow(1)), told(2, false));
    assert_eq!(ui.sent(), [follow(2)]);
    answered(&mut ui, Ask::Aside(AsideAsk::Follow(2)), told(3, true));
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp32_gui_questions_of_another_session_stay() {
    let mut ui = open();
    answered(&mut ui, Ask::Aside(AsideAsk::Look), told(9, true));
    assert!(ui.shows("429: too many requests"));
    ui.update(attached(8, "~/work", Session::default()));
    assert!(!ui.shows("429: too many requests"));
    // The panel is still open, and asks the new one.
    assert!(ui.sent().contains(&look()));
    answered(&mut ui, Ask::Aside(AsideAsk::Look), told(1, true));
    assert!(ui.shows("429: too many requests"));
}
