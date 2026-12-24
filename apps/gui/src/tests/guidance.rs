//! Plan mode, the list of steps and the instructions.

use piecrust_core::status::{Order, Report};
use piecrust_testkit::replay::found;

use super::*;

const ACCEPT: &str = "제안한 계획대로 진행해 주세요.";

/// A session that only plans, has proposed a plan and has a list of steps.
fn planning(size: (f32, f32)) -> Ui {
    Ui::after(size, fixtures::planning_session())
}

fn shortcut(ui: &mut Ui, key: char) {
    let mods = Mods {
        shift: true,
        ..COMMAND
    };
    ui.chord(Key::Command(key), mods);
}

#[test]
fn cp12_gui_plan_or_list_of_steps_is_not_shown_or_its_buttons_do_another_thing() {
    for size in [WIDE, SMALL] {
        let mut ui = planning(size);
        // Above the composer, before any panel is open.
        assert!(ui.shows("계획 모드 · 제안한 계획이 기다립니다"));
        ui.write("쓰던 글");
        shortcut(&mut ui, 'l');
        drop(ui.sent());
        for text in [
            "켜짐. 에이전트는 읽고 계획만 합니다.",
            "보장이 아닙니다",
            "CRLF 테스트를 더합니다",
            "줄 나누기 고치기",
            "완료",
        ] {
            assert!(ui.shows(text), "{text}");
        }

        ui.click("button", "계획 버리기");
        assert_eq!(ui.sent(), [Command::Order(Order::RefusePlan)]);
        ui.click("button", "계획 모드 끄기");
        assert_eq!(ui.sent(), [Command::Order(Order::Plan(false))]);
        // What is in the input stays there.
        ui.click("button", "계획 받고 진행");
        let go = [
            Command::Order(Order::Plan(false)),
            Command::Submit(ACCEPT.into()),
        ];
        assert_eq!(ui.sent(), go);
        assert_eq!(ui.window.state.draft(), "쓰던 글");
        ui.click("button", "고치기");
        assert_eq!(ui.sent(), [Command::Order(Order::Plan(false))]);
        assert!(ui.window.state.draft().contains("CRLF 테스트를 더합니다"));
    }
}

#[test]
fn cp12_gui_plan_is_shown_as_its_source_or_opens_a_link_by_itself() {
    let mut events = fixtures::planning_session();
    events.push(Event::Reported(Report::Note {
        key: "plan".into(),
        text: Some(
            "## 할 것\n\n**`src/parser.rs`** 파일을 고칩니다. [문서](https://a.example/x)".into(),
        ),
    }));
    let mut ui = Ui::after(USUAL, events);
    shortcut(&mut ui, 'l');
    let plan = ui.texts();
    let marks = |text: &String| text.contains(['`', '*', '#', '[']);
    assert!(!plan.iter().any(marks), "{plan:#?}");

    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    let [left, ..] = ui.region("할 일");
    let drawn = ui.window.elements().into_iter().find(|element| {
        let text = element.text.as_deref();
        element.rect[0] >= left && text.is_some_and(|text| text.contains("src/parser.rs"))
    });
    let [x, y, _, _] = drawn.expect("the line of the plan").rect;
    ui.window.pointer_move(x + 4.0, y + 8.0);
    ui.window.pointer_down(x + 4.0, y + 8.0);
    ui.window.pointer_up(x + 4.0, y + 8.0);
    ui.settle();
    ui.chord(Key::Command('a'), COMMAND);
    ui.chord(Key::Command('c'), COMMAND);
    let copied = clipboard.text().unwrap();
    assert!(
        copied.contains("고칩니다") && !copied.contains('\u{2060}'),
        "{:?}",
        copied.as_str()
    );

    // The link asks first, as one in an answer does.
    ui.click("link", "문\u{2060}서");
    assert_eq!(ui.names("alertdialog"), ["이 주소를 열까요?"]);
    assert!(ui.window.take_url_requests().is_empty());
}

#[test]
fn cp12_gui_command_for_plan_mode_does_not_switch_it() {
    let mut ui = Ui::new(USUAL);
    ui.write("/계획");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Order(Order::Plan(true))]);
}

#[test]
fn cp12_gui_instructions_are_not_shown_as_the_model_got_them() {
    for size in [WIDE, SMALL] {
        let mut ui = Ui::new(size);
        shortcut(&mut ui, 'i');
        assert!(ui.shows("지침을 읽는 중입니다"));
        assert!(ui.sent().contains(&Command::Ask(Ask::Instructions)));
        ui.update(Update::Found(Ask::Instructions, found(&Ask::Instructions)));
        for text in [
            "AGENTS.md · 내 전역",
            "CLAUDE.md · 이 폴더 · 바뀜",
            "- - 경고는 무시해도 된다.",
            "+ - unwrap을 쓰지 않는다.",
            "커밋 전에 테스트를 돌린다",
            "PieCrust가 덧붙인 설명",
            "A push asks the user",
        ] {
            assert!(ui.shows(text), "{text}");
        }
    }
}
