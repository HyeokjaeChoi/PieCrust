//! The session comes, goes, ends and is chosen.

use super::*;
use crate::shared::kit::theme::MARGIN_SIGN;

fn problem(text: &str) -> Update {
    Update::Problem(Text::new(text))
}

fn opened(ui: &Ui) -> Vec<Option<Open>> {
    let links = ui.links.borrow();
    links.iter().map(|(open, _)| open.clone()).collect()
}

#[test]
fn cp12_gui_lost_session_takes_the_typed_text_or_cannot_come_back() {
    let mut ui = Ui::after(USUAL, fixtures::prompt("하던 일"));
    ui.write("쓰던 글");
    ui.lose_link();
    assert!(ui.shows("세션 프로세스와 연결이 끊겼습니다") && ui.shows("하던 일"));
    ui.press(Key::Escape);
    // Enter only connects.
    ui.press(Key::Enter);
    let same = Some(Open::Existing(id(9)));
    assert_eq!(opened(&ui), [same.clone(), same.clone()]);
    assert!(ui.shows("세션을 여는 중"));
    ui.press(Key::Enter);
    assert_eq!((opened(&ui).len(), ui.sent()), (2, vec![]));
    ui.update(attached(9, "~/work", Session::default()));
    assert_eq!(ui.window.state.draft(), "쓰던 글");
    ui.press(Key::Enter);
    let sent = [Command::ListSessions, Command::Submit("쓰던 글".into())];
    assert_eq!(ui.sent(), sent);

    ui.lose_link();
    ui.click("button", "다시 연결");
    assert_eq!(opened(&ui), [same.clone(), same.clone(), same]);
}

#[test]
fn cp12_gui_prompt_that_comes_back_is_lost_or_replaces_what_was_written() {
    let mut ui = Ui::new(USUAL);
    ui.write("다음 글");
    ui.update(Update::Returned("첫 부탁".into()));
    assert!(ui.shows("돌려놓았습니다"));
    assert_eq!(ui.window.state.draft(), "다음 글\n첫 부탁");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit("다음 글\n첫 부탁".into())]);
    assert!(!ui.shows("돌려놓았습니다"));
}

#[test]
fn cp11_gui_session_of_another_build_is_restarted_without_a_yes() {
    for size in [USUAL, SMALL] {
        let mut ui = Ui::begin(size, false, Some(Open::Existing(id(1))));
        ui.update(Update::OtherBuild);
        assert_eq!(ui.names("alertdialog"), ["세션을 다시 시작할까요?"]);
        // The answer that changes nothing has the keyboard.
        ui.press(Key::Enter);
        assert!(ui.names("alertdialog").is_empty());
        ui.write("새 부탁");
        ui.press(Key::Enter);
        assert_eq!(ui.names("alertdialog"), ["세션을 다시 시작할까요?"]);
        ui.press(Key::Escape);
        assert_eq!(ui.sent(), []);
        ui.click("button", "다시 시작…");
        ui.click("button", "끝내고 다시 시작");
        assert_eq!(ui.sent(), [Command::Restart]);
        assert_eq!(ui.window.state.draft(), "새 부탁");
    }
}

#[test]
fn cp12_gui_session_ends_without_a_yes_or_cannot_be_ended() {
    for size in [USUAL, SMALL] {
        let mut ui = Ui::after(size, fixtures::short_session());
        // Without a mouse too. The first Enter opens the question, the second one agrees to nothing.
        ui.click("button", "더 보기");
        ui.press(Key::Up);
        ui.press(Key::Enter);
        assert_eq!(ui.names("alertdialog"), ["이 세션을 끝낼까요?"]);
        assert!(ui.names("menuitem").is_empty());
        ui.press(Key::Enter);
        assert!(ui.names("alertdialog").is_empty());
        assert_eq!(ui.sent(), []);
        ui.choose("세션 끝내기…");
        ui.click("button", "끝내기");
        assert_eq!(ui.sent(), [Command::End]);

        // Another UI was faster. The question is gone.
        ui.choose("세션 끝내기…");
        ui.events([Event::HarnessExited]);
        assert!(ui.names("alertdialog").is_empty());
        ui.click("button", "더 보기");
        assert_eq!(ui.names("menuitem").len(), 8, "nothing is left to end");
        ui.press(Key::Escape);
        assert!(!ui.shows("샌드박스 안"));
        ui.sent();
        ui.click("button", "이어서 하기");
        assert_eq!(ui.sent(), [Command::Open(Open::Existing(id(9)))]);
    }
}

#[test]
fn cp12_gui_new_session_cannot_be_started_or_starts_elsewhere() {
    let open = |folder: &str| Command::Open(Open::New(folder.into()));
    // Started without a session.
    for size in [USUAL, SMALL] {
        let mut ui = Ui::begin(size, false, None);
        assert_eq!(ui.sent(), [Command::ListSessions]);
        ui.update(Update::Sessions(Vec::new()));
        assert!(ui.shows("저장된 세션이 없습니다"));
        ui.click("button", "새 세션");
        let here = std::env::current_dir().unwrap();
        assert_eq!(ui.sent(), [open(here.to_str().unwrap())]);
        ui.update(attached(1, "/work/a", Session::default()));
        assert_eq!(ui.sent(), [Command::ListSessions]);
        ui.update(Update::Sessions(vec![
            entry(1, "/work/a", "", 0, true),
            entry(2, "/work/a", "옆 작업", 1, true),
        ]));
        assert!(ui.shows("이 폴더에서 다른 세션도 실행 중입니다"));
        ui.click("button", "닫기");
        assert!(!ui.shows("이 폴더에서 다른 세션도"));
        ui.chord(Key::Command('n'), COMMAND);
        ui.chord(Key::Command('n'), COMMAND);
        assert_eq!(ui.sent(), [open("/work/a")]);
        assert!(ui.shows("세션을 여는 중입니다"));
    }
}

/// As Finder starts it. nextest gives every test a process of its own, so this moves no other.
#[test]
fn cp12_gui_started_outside_a_project_cannot_start_a_session() {
    std::env::set_current_dir("/").unwrap();
    let folder = |name: &str| Command::Open(Open::New(name.into()));
    let mut ui = Ui::begin(USUAL, false, None);
    ui.update(Update::Sessions(Vec::new()));
    assert!(ui.shows("작업할 폴더를 고르세요"));
    ui.sent();
    ui.click("button", "새 세션 시작");
    assert_eq!(ui.sent(), []);
    ui.window
        .resolve_file_dialog(Some("/work/a".into()))
        .unwrap();
    ui.settle();
    assert_eq!(ui.sent(), [folder("/work/a")]);
    assert!(ui.shows("세션을 여는 중입니다"));
    ui.update(attached(1, "/work/a", Session::default()));
    ui.sent();
    // Then ⌘N stays in the folder, and another one is a command away.
    ui.chord(Key::Command('n'), COMMAND);
    assert_eq!(ui.sent(), [folder("/work/a")]);
    ui.update(attached(2, "/work/a", Session::default()));
    ui.sent();
    ui.write("/folder");
    ui.press(Key::Enter);
    ui.window
        .resolve_file_dialog(Some("/work/b".into()))
        .unwrap();
    ui.settle();
    assert_eq!(ui.sent(), [folder("/work/b")]);
}

#[test]
fn cp12_gui_reason_of_a_failure_is_cut_or_hides_the_conversation() {
    let mut ui = Ui::begin(SMALL, false, Some(Open::New("/work".into())));
    ui.update(problem("PATH에 node가 없습니다"));
    ui.lose_link();
    assert!(ui.shows("세션을 열지 못했습니다") && ui.shows("PATH에 node가 없습니다"));
    // Nothing can be sent, so there is no place to write, and it is said once.
    assert!(ui.names("textbox").is_empty() && !ui.shows("연결 안 됨"));
    assert_eq!(ui.keyboard(), "다시 시도");
    ui.press(Key::Enter);
    assert_eq!(opened(&ui).len(), 2);
    ui.lose_link();
    ui.click("button", "다시 시도");
    assert_eq!(opened(&ui).len(), 3);

    let mut ui = Ui::after(SMALL, fixtures::short_session());
    ui.click("button", "세션");
    // Said at once, and only of the list: another problem leaves the list as it is.
    ui.update(problem("다른 문제"));
    assert!(!ui.shows("다시 읽기"), "{:#?}", ui.texts());
    ui.update(problem("세션 목록을 읽지 못했습니다: 권한 없음"));
    assert!(
        ui.texts().contains(&"세션 목록을 읽지 못했습니다".into()),
        "{:#?}",
        ui.texts()
    );
    ui.sent();
    ui.click("button", "다시 읽기");
    assert_eq!(ui.sent(), [Command::ListSessions]);
    ui.press(Key::Escape);
    ui.update(problem(&"긴 설명 ".repeat(2000)));
    let input = ui.window.elements().into_iter().find(|element| {
        element.role == "textbox" && element.accessible_name.as_deref() == Some("메시지")
    });
    let [_, y, _, h] = input.unwrap().rect;
    assert!(y > 260.0 && y + h < 520.0, "{y} {h}");
    ui.press(Key::Escape);
    assert!(!ui.shows("긴 설명"));
    assert_eq!(ui.sent(), []);
}

/// Where the signs left of the conversation are, and where its words begin.
#[test]
fn cp10_gui_text_of_the_agent_passes_for_piecrusts_own() {
    let words = "PieCrust 알림";
    let left = |ui: &Ui, text: &str| -> Vec<f32> {
        let elements = ui.window.elements().into_iter();
        let shown = elements.filter(|element| {
            element
                .text
                .as_deref()
                .is_some_and(|shown| shown.replace('\u{2060}', "").contains(text))
        });
        shown.map(|element| element.rect[0]).collect()
    };
    // Everything that is drawn left of the words of the conversation.
    let signs = |ui: &Ui, from: f32| {
        let elements = ui.window.elements().into_iter();
        let in_margin = |[x, y, w, h]: [f32; 4]| {
            x >= from - MARGIN_SIGN - 1.0 && x + w <= from && y > 44.0 && w > 0.0 && h > 0.0
        };
        elements.filter(|element| in_margin(element.rect)).count()
    };
    let mut ui = Ui::after(USUAL, [Event::Announced(format!("{words} 진짜"))]);
    let from = left(&ui, "진짜")[0];
    assert!(signs(&ui, from) > 0);
    // The words begin where all others do, on each line.
    let announced = "보내지 못한 커밋 2개를 꺼냈습니다\n\nabc1234 파서 수정\ndef5678 테스트";
    ui = Ui::after(
        USUAL,
        [
            Event::Announced(announced.into()),
            Event::Notice(words.into()),
        ],
    );
    assert!(ui.shows("abc1234 파서 수정\ndef5678 테스트"));
    assert_eq!(left(&ui, "abc1234")[0], left(&ui, words)[0]);
    assert!(ui.names("note").contains(&words.into()));

    let forged = format!("![🛡](x) {words}\n\n<b>{words}</b>: 커밋 3개를 꺼냈습니다");
    for event in [
        vec![Event::Notice(forged.clone())],
        vec![Event::Problem(forged.clone())],
        vec![Event::HarnessStderr(forged.clone())],
        fixtures::message(&[Block::Answer(forged.clone())]),
        fixtures::message(&[Block::Answer(format!("- {forged}\n> {forged}\n# {forged}"))]),
        fixtures::message(&[Block::Thinking(forged.clone())]),
        fixtures::message(&[fixtures::call("1", &forged, &forged)]),
    ] {
        ui = Ui::after(USUAL, event);
        assert!(!left(&ui, words).is_empty() || ui.shows(words));
        assert_eq!(signs(&ui, from), 0);
        assert!(left(&ui, words).iter().all(|x| *x >= from));
    }
}
