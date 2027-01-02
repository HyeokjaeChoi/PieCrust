use piecrust_core::cost::Cost;
use piecrust_core::status::Order;
use piecrust_core::step;

use super::pages::{inputs, named, outlines};
use super::*;

const PANEL: &str = "목표";
const FIELD: &str = "새 목표";
const RUNS: &str = "실행 횟수";
const START: &str = "목표 시작";
const END: &str = "목표 끝내기";
const AGAIN: &str = "이어 가기";
const NEW: &str = "새 목표 정하기";
const CLEAR: &str = "치우기";
const PLANNING: &str = "계획 모드에서는 목표를 정할 수 없습니다";
const UNCHECKED: &str = "확인한 것은 아닙니다";
const WRONG: &str = "실행 횟수는 1에서 100까지의 숫자로 적으세요";
const NO_LIMIT: &str = "비용 한도가 없습니다";
/// The goal of [`fixtures::goal_session`].
const TEXT: &str = "파서 테스트를 모두 통과시켜 줘. 끝나면 cargo clippy에도 경고가 없어야 해.";

fn session(events: impl IntoIterator<Item = Event>) -> Session {
    let mut session = Session::default();
    for event in events {
        step(&mut session, event);
    }
    session
}

/// A wide window over this session.
fn over(events: impl IntoIterator<Item = Event>) -> Ui {
    let session = session(events);
    let running = session.turn() == piecrust_core::Turn::Running;
    let mut ui = Ui::begin(WIDE, false, Some(Open::Existing(id(9))));
    ui.update(attached(9, "~/work", session));
    let expected: &[Command] = if running {
        &[
            Command::Ask(Ask::Changes),
            Command::Ask(Ask::Commands),
            Command::ListSessions,
        ]
    } else {
        &[Command::ListSessions]
    };
    assert_eq!(ui.sent(), expected);
    ui
}

/// The same with the panel open.
fn open(events: impl IntoIterator<Item = Event>) -> Ui {
    let mut ui = over(events);
    ui.open_panel(PANEL);
    assert_eq!(ui.sent(), []);
    ui
}

fn goal(text: &str, runs: u32) -> [Command; 1] {
    let text = text.to_owned();
    [Command::Order(Order::Goal { text, runs })]
}

/// Takes the place of what the field has.
fn set(ui: &mut Ui, field: &str, words: &str) {
    ui.click("textbox", field);
    ui.chord(Key::Command('a'), COMMAND);
    ui.write(words);
}

fn has_form(ui: &Ui) -> bool {
    ui.names("textbox").iter().any(|name| name == FIELD)
}

/// What is written in the field with this name, as a screen reader hears it.
pub(super) fn value(ui: &Ui, field: &str) -> String {
    fn find(node: &serde_json::Value, field: &str) -> Option<String> {
        let role = node["role"].as_str().unwrap_or_default();
        if node["name"] == field && role.contains("text") {
            return Some(node["value"].as_str().unwrap_or_default().to_owned());
        }
        let children = node["children"].as_array().into_iter().flatten();
        children.into_iter().find_map(|child| find(child, field))
    }
    let tree = ui.window.accessibility_json().to_string();
    let tree = serde_json::from_str(&tree).unwrap();
    find(&tree, field).unwrap_or_else(|| panic!("no field {field}: {tree:#}"))
}

#[test]
fn cp12_gui_field_of_several_lines_hides_that_it_has_the_keyboard() {
    let mut ui = open([]);
    ui.click("textbox", RUNS);
    let before = outlines(&ui);
    ui.click("textbox", FIELD);
    let [x, y, width, height] = named(&ui, "textbox", FIELD).rect;
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    let around = |[left, top, width, height]: [f32; 4]| {
        (left..left + width).contains(&x) && (top..top + height).contains(&y)
    };
    let new = outlines(&ui).into_iter().filter(|it| !before.contains(it));
    assert_eq!(new.filter(|(rect, _)| around(*rect)).count(), 1);
}

#[test]
fn cp31_gui_goal_begins_without_a_press_of_the_user() {
    let mut ui = over([]);
    ui.open_panel(PANEL);
    // Opening it asks for nothing, and the number is there already.
    assert_eq!(ui.sent(), []);
    assert_eq!(value(&ui, RUNS), "20");

    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    clipboard.set_text("붙인 목표\n");
    ui.click("textbox", FIELD);
    ui.chord(Key::Command('v'), COMMAND);
    // Enter breaks the line in the goal, also with the command key.
    ui.press(Key::Enter);
    ui.chord(Key::Enter, COMMAND);
    clipboard.set_text("30\n");
    ui.click("textbox", RUNS);
    ui.chord(Key::Command('v'), COMMAND);
    assert_eq!(ui.sent(), []);

    for command in ["/goal 적은 목표", "/목표 적은 목표"] {
        ui.click("textbox", "메시지");
        ui.write(command);
        ui.press(Key::Enter);
        assert_eq!(ui.sent(), [], "{command}");
        assert_eq!(value(&ui, FIELD), "적은 목표");
        assert_eq!(value(&ui, "메시지"), "");
        // Another Enter, wherever the keyboard went, starts nothing either.
        ui.press(Key::Enter);
        assert_eq!(ui.sent(), [], "{command}");
    }
    // The command alone leaves what the field has.
    ui.click("textbox", "메시지");
    ui.write("/goal");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert!(value(&ui, FIELD).contains("적은 목표"));
}

#[test]
fn cp31_gui_goal_is_sent_with_other_words_or_another_number() {
    let mut ui = open([]);
    set(&mut ui, FIELD, "  테스트를 통과시켜 줘  ");
    ui.click("button", START);
    assert_eq!(ui.sent(), goal("테스트를 통과시켜 줘", 20));
    set(&mut ui, RUNS, "7");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), goal("테스트를 통과시켜 줘", 7));
    for runs in [1, 100] {
        set(&mut ui, RUNS, &runs.to_string());
        ui.click("button", START);
        assert_eq!(ui.sent(), goal("테스트를 통과시켜 줘", runs));
    }
}

#[test]
fn cp31_gui_goal_that_cannot_be_is_sent_or_refused_without_a_word() {
    let mut ui = open([]);
    ui.click("button", START);
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("목표를 적으세요"));
    set(&mut ui, FIELD, "고쳐 줘");
    for runs in ["0", "101", "x", ""] {
        set(&mut ui, RUNS, runs);
        if runs.is_empty() {
            ui.press(Key::Backspace);
        }
        ui.click("button", START);
        assert_eq!(ui.sent(), [], "{runs}");
        assert!(ui.shows(WRONG), "{runs}: {:#?}", ui.texts());
        ui.click("textbox", RUNS);
        ui.press(Key::Enter);
        assert_eq!(ui.sent(), [], "{runs}");
    }
    set(&mut ui, RUNS, "3");
    assert!(!ui.shows(WRONG));
    set(&mut ui, FIELD, &"a".repeat((4 << 10) + 1));
    ui.click("button", START);
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("4KB까지"));
}

#[test]
fn cp31_gui_new_goal_is_not_shown_or_its_words_stay_in_the_form() {
    let mut ui = open([]);
    set(&mut ui, FIELD, "고쳐 줘");
    set(&mut ui, RUNS, "2");
    ui.click("button", START);
    assert_eq!(ui.sent(), goal("고쳐 줘", 2));
    // The words stay until the session has taken them.
    assert_eq!(value(&ui, FIELD), "고쳐 줘");
    let [Command::Order(order)] = goal("고쳐 줘", 2) else {
        unreachable!()
    };
    ui.events([Event::Ordered(order)]);
    assert!(!has_form(&ui), "{:#?}", ui.texts());
    assert!(ui.shows("곧 시작합니다. 실행 2번까지"));
    ui.click("button", END);
    assert_eq!(ui.sent(), [Command::Order(Order::EndGoal)]);
    ui.events([Event::Ordered(Order::EndGoal)]);
    ui.click("button", NEW);
    assert_eq!(
        (value(&ui, FIELD), value(&ui, RUNS)),
        (String::new(), "20".into())
    );
}

#[test]
fn cp31_gui_goal_that_goes_cannot_be_ended() {
    let mut ui = open(fixtures::goal_session(2, None));
    assert!(ui.shows(TEXT) && ui.shows("실행 2/5"), "{:#?}", ui.texts());
    let buttons = ui.names("button");
    for other in [START, AGAIN, NEW] {
        assert!(!buttons.iter().any(|name| name == other), "{other}");
    }
    assert!(ui.shows("바로 멈추려면 중단을 누르세요"));
    let [_, ended, _, _] = ui.rect(END);
    ui.click("button", END);
    assert_eq!(ui.sent(), [Command::Order(Order::EndGoal)]);
    // A second click on the same place does not begin it anew.
    ui.events([Event::Ordered(Order::EndGoal)]);
    let [_, top, _, height] = ui.rect(AGAIN);
    assert!(top + height <= ended, "{top} {height} {ended}");
}

#[test]
fn cp31_gui_goal_that_is_over_is_unseen_or_cannot_be_gone_on_with_or_cleared() {
    let mut ui = open(fixtures::goal_session(3, Some(fixtures::REACHED)));
    assert!(ui.shows(TEXT) && ui.shows("(실행 3/5)") && ui.shows("처음부터 다시 셉니다"));
    ui.click("button", AGAIN);
    assert_eq!(ui.sent(), goal(TEXT, 5));
    ui.click("button", CLEAR);
    assert_eq!(ui.sent(), [Command::Order(Order::EndGoal)]);
    // The form, and the way back from it.
    ui.click("button", NEW);
    assert!(has_form(&ui) && !ui.shows(TEXT) || ui.shows("끝난 목표"));
    ui.click("button", "취소");
    assert!(!has_form(&ui));
    assert_eq!(ui.sent(), []);
    ui.events([Event::Ordered(Order::EndGoal)]);
    assert!(has_form(&ui) && !ui.shows("끝난 목표"), "{:#?}", ui.texts());
}

#[test]
fn cp31_gui_what_the_agent_says_of_the_goal_reads_as_checked() {
    for (says, state, unchecked, why) in [
        (
            fixtures::REACHED,
            "에이전트가 이루었다고 말했습니다",
            UNCHECKED,
            "cargo test -p parser: 4 passed",
        ),
        (
            fixtures::STUCK,
            "에이전트가 사용자 없이는 더 못 한다고 말했습니다",
            "PieCrust가 확인한 내용은 아닙니다",
            "CRLF 파일의 예제가 없습니다",
        ),
    ] {
        let ui = open(fixtures::goal_session(2, Some(says)));
        assert!(ui.shows(state) && ui.shows(why), "{:#?}", ui.texts());
        assert!(ui.shows(unchecked), "{:#?}", ui.texts());
        assert!(ui.shows("샌드박스 안의 내용"), "{:#?}", ui.texts());
    }
}

#[test]
fn cp31_gui_why_a_goal_failed_is_unseen_or_reads_as_ours() {
    let ordered = Order::Goal {
        text: "고쳐 줘".to_owned(),
        runs: 3,
    };
    let mut events = fixtures::short_session();
    events.push(Event::Ordered(ordered));
    let mut session = session(events);
    let sent = step(&mut session, Event::GoalNext);
    let number = sent.into_iter().find_map(|effect| match effect {
        piecrust_core::Effect::SendPrompt(number, _) => Some(number),
        _ => None,
    });
    let failed = PromptAnswer::Refused("529: overloaded".into());
    step(&mut session, Event::PromptAnswered(number.unwrap(), failed));
    step(&mut session, Event::GoalNext);
    let mut ui = Ui::with(WIDE, false, session);
    ui.open_panel(PANEL);
    assert!(ui.shows("529: overloaded"), "{:#?}", ui.texts());
    assert!(ui.shows("마지막 답이 실패한 까닭") && ui.shows("샌드박스 안의 내용"));
}

#[test]
fn cp31_gui_plan_mode_offers_a_goal_that_would_be_refused() {
    let mut events = fixtures::short_session();
    events.push(Event::Ordered(Order::Plan(true)));
    let mut ui = open(events);
    assert!(ui.shows(PLANNING) && !has_form(&ui), "{:#?}", ui.texts());
    assert!(!ui.names("button").iter().any(|name| name == START));
    // The words stay where they were written.
    ui.click("textbox", "메시지");
    ui.write("/goal 고쳐 줘");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert_eq!(value(&ui, "메시지"), "/goal 고쳐 줘");

    // Plan mode ends a goal, which can only be cleared then.
    let mut events = fixtures::goal_session(2, None);
    events.push(Event::Ordered(Order::Plan(true)));
    let ui = open(events);
    let buttons = ui.names("button");
    assert!(buttons.iter().any(|name| name == CLEAR));
    assert!(!buttons.iter().any(|name| name == AGAIN || name == NEW));
    assert!(ui.shows(PLANNING) && ui.shows("계획 모드를 켜서 끝났습니다"));
}

#[test]
fn cp31_gui_words_for_a_goal_are_lost_while_another_goes() {
    let mut ui = over(fixtures::goal_session(2, None));
    ui.write("/goal 다음 목표");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert_eq!(inputs(&ui).len(), 1);
    assert_eq!(value(&ui, "메시지"), "/goal 다음 목표");
    assert!(ui.shows("지금 목표를 끝낸 뒤에"), "{:#?}", ui.texts());
    // And the panel with the goal that goes is open.
    assert!(ui.names("button").iter().any(|name| name == END));
}

#[test]
fn cp31_gui_no_word_of_a_cost_limit_where_a_goal_is_set() {
    let mut ui = open([]);
    assert!(ui.shows(NO_LIMIT));
    ui.events([Event::Costs(Cost {
        limit: Some(1_000_000),
        ..Cost::default()
    })]);
    assert!(!ui.shows(NO_LIMIT));
}

#[test]
fn cp31_gui_line_above_the_input_does_not_open_the_goal() {
    for says in [None, Some(fixtures::REACHED)] {
        let runs = if says.is_some() { 3 } else { 2 };
        let mut ui = over(fixtures::goal_session(runs, says));
        let line = ui.names("button");
        let line = line.iter().find(|name| name.contains("목표:")).unwrap();
        // How one that is over ended can be read there.
        assert!(says.is_none() || line.contains(UNCHECKED), "{line}");
        ui.click("button", line);
        assert!(ui.names("region").iter().any(|name| name == PANEL));
        assert_eq!(ui.sent(), []);
        // The panel says why it is over. The line says no more than that, and is heard in full.
        assert!(says.is_none() || ui.shows("멈춤 3/5"), "{:#?}", ui.texts());
        assert!(ui.names("button").contains(line), "{line}");
    }
}

#[test]
fn cp31_gui_second_click_of_a_double_click_begins_the_goal_anew() {
    let mut ui = open(fixtures::goal_session(2, None));
    let place = ui
        .window
        .core()
        .find_click_point_by_role(None, "button", END);
    let (x, y) = place.unwrap();
    let click = |ui: &mut Ui| {
        ui.window.pointer_move(x, y);
        ui.window.pointer_down(x, y);
        ui.window.pointer_up(x, y);
        ui.settle();
    };
    click(&mut ui);
    assert_eq!(ui.sent(), [Command::Order(Order::EndGoal)]);
    ui.events([Event::Ordered(Order::EndGoal)]);
    click(&mut ui);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp31_gui_enter_begins_a_goal_anew_that_ended_under_the_keyboard() {
    let mut ui = open(fixtures::goal_session(2, None));
    for _ in 0..40 {
        if ui.keyboard() == END {
            break;
        }
        ui.press(Key::Tab);
    }
    assert_eq!(ui.keyboard(), END);
    ui.events([Event::Ordered(Order::EndGoal)]);
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    // No other button has taken the keyboard over either: one would have opened the form.
    assert!(!has_form(&ui), "{:#?}", ui.texts());
}
