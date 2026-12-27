//! The page of the goal: nothing sets one but Enter of the user, and what the agent says of it
//! does not pass for a fact.

use crossterm::event::KeyCode;
use piecrust_client::Command;
use piecrust_core::cost::Cost;
use piecrust_core::status::{Order, Report};
use piecrust_core::{Block, Event, MessageEnd};
use piecrust_testkit::fixtures::{self, REACHED, STUCK, goal_session};

use super::chat::session_after;
use super::{NONE, Ui};

/// The goal of [`goal_session`].
const TEXT: &str = "파서 테스트를 모두 통과시켜 줘. 끝나면 cargo clippy에도 경고가 없어야 해.";
const WORDS: &str = "파서 테스트를 고쳐 줘";
const WRONG_RUNS: &str = "실행 횟수는 1에서 100까지의 수로 적으세요";
const RUNS: &str = "실행 횟수(1~100): ";

fn command(ui: &mut Ui, written: &str) {
    ui.write(written);
    ui.key(KeyCode::Enter, NONE);
}

fn open(width: u16, height: u16, events: impl IntoIterator<Item = Event>) -> Ui {
    let mut ui = Ui::after(width, height, events);
    command(&mut ui, "/목표");
    ui
}

/// All words on the screen in one line, so that a wrapped text is found.
fn said(ui: &Ui) -> String {
    ui.screen().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn says(ui: &Ui, words: &str) {
    assert!(said(ui).contains(words), "{words}:\n{}", ui.screen());
}

fn set(text: &str, runs: u32) -> [Command; 1] {
    let text = text.to_owned();
    [Command::Order(Order::Goal { text, runs })]
}

const END: [Command; 1] = [Command::Order(Order::EndGoal)];

fn claim(says: &str) -> Event {
    Event::Reported(Report::Note {
        key: "goal".into(),
        text: Some(says.into()),
    })
}

fn on_the_chat(ui: &Ui) -> bool {
    ui.rows()[0].starts_with("PieCrust")
}

#[test]
fn cp31_goal_begins_without_the_enter_of_the_user_on_the_number() {
    // The command alone, then a paste that ends a line.
    let mut ui = open(80, 24, []);
    assert!(ui.screen().contains("▌ 목표: "), "{}", ui.screen());
    ui.paste(&format!("{WORDS}\n"));
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    says(&ui, &format!("{RUNS}20"));
    ui.paste("\n");
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), set(WORDS, 20));
    assert!(on_the_chat(&ui), "{}", ui.screen());

    // The words behind the command go to the second step, and are not sent by it.
    ui.paste(&format!("/goal {WORDS}\n"));
    assert_eq!(ui.sent(), []);
    assert!(on_the_chat(&ui), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    says(&ui, WORDS);
    says(&ui, &format!("{RUNS}20"));
    ui.paste("\n");
    assert_eq!(ui.sent(), []);
    ui.ctrl('u');
    ui.write("3");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), set(WORDS, 3));

    // All lines of the words are shown, and sent as they are.
    ui.paste("/목표 첫 줄\n둘째 줄");
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.find("첫 줄").is_some(), "{}", ui.screen());
    assert!(ui.find("둘째 줄").is_some(), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), set("첫 줄\n둘째 줄", 20));
}

#[test]
fn cp31_wrong_number_or_goal_is_sent_or_lost() {
    let mut ui = Ui::new(80, 24);
    command(&mut ui, &format!("/goal {WORDS}"));
    for wrong in ["", "0", "101", "x", "-1", "2.5"] {
        ui.ctrl('u');
        ui.write(wrong);
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), [], "{wrong:?}");
        assert_eq!(ui.rows().pop().unwrap(), WRONG_RUNS);
        says(&ui, WORDS);
    }
    for (runs, number) in [(" 1", 1), ("100 ", 100)] {
        ui.ctrl('u');
        ui.write(runs);
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), set(WORDS, number));
        command(&mut ui, &format!("/goal {WORDS}"));
    }

    let mut ui = open(80, 24, []);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.rows().pop().unwrap(), "목표를 적으세요");
    ui.paste(&"a".repeat(4097));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.rows().pop().unwrap(), "목표는 4 KiB까지입니다");
    assert!(ui.screen().contains("▌ 목표: "), "{}", ui.screen());
    assert_eq!(ui.sent(), []);

    // Too long behind the command: the second step does not send it either.
    let mut ui = Ui::new(80, 24);
    ui.paste(&format!("/goal {}", "a".repeat(4097)));
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.rows().pop().unwrap(), "목표는 4 KiB까지입니다");
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp31_esc_leaves_at_once_or_loses_the_words() {
    let mut ui = Ui::new(80, 24);
    command(&mut ui, &format!("/goal {WORDS}"));
    assert_eq!(ui.rows().pop().unwrap(), "Enter 시작  Esc 이전");
    ui.key(KeyCode::Esc, NONE);
    says(&ui, &format!("▌ 목표: {WORDS}"));
    assert_eq!(ui.rows().pop().unwrap(), "Enter 다음  Esc 닫기");
    ui.key(KeyCode::Enter, NONE);
    says(&ui, &format!("{RUNS}20"));
    ui.key(KeyCode::Esc, NONE);
    ui.key(KeyCode::Esc, NONE);
    assert!(on_the_chat(&ui), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp31_choice_sends_another_order_than_it_says() {
    let mut ui = open(80, 24, goal_session(2, None));
    says(&ui, "실행 2/5");
    says(
        &ui,
        "▌ 목표 끝내기 도는 실행은 마칩니다. 바로 멈추려면 대화에서 Esc",
    );
    says(&ui, TEXT);
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), END);
    assert!(on_the_chat(&ui), "{}", ui.screen());

    let mut ui = open(80, 24, goal_session(3, Some(REACHED)));
    says(
        &ui,
        "▌ 이어 가기 실행을 처음부터 다시 셉니다 새 목표 정하기 치우기",
    );
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), set(TEXT, 5));
    command(&mut ui, "/목표");
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), END);

    command(&mut ui, "/목표");
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.screen().contains("▌ 목표: "), "{}", ui.screen());
    // Back to the goal, and only then out.
    ui.key(KeyCode::Esc, NONE);
    says(&ui, "▌ 새 목표 정하기");
    ui.key(KeyCode::Enter, NONE);
    ui.write(WORDS);
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), set(WORDS, 20));
}

#[test]
fn cp31_words_behind_the_command_are_lost_while_a_goal_goes() {
    let mut ui = Ui::after(80, 24, goal_session(2, None));
    command(&mut ui, &format!("/목표 {WORDS}"));
    says(&ui, "실행 2/5");
    says(&ui, "새 목표는 지금 목표를 끝낸 뒤에 정할 수 있습니다");
    says(&ui, &format!("적은 말 │ {WORDS}"));
    says(&ui, TEXT);
    assert!(!ui.screen().contains("목표: "), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), END);
    ui.events([Event::Ordered(Order::EndGoal)]);
    says(&ui, "사용자가 끝냈습니다");
    says(&ui, WORDS);
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    says(&ui, &format!("{WORDS} ▌ {RUNS}20"));
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), set(WORDS, 20));
}

#[test]
fn cp31_enter_begins_a_goal_anew_that_ended_under_the_mark() {
    let mut ui = open(80, 24, goal_session(2, None));
    says(&ui, "▌ 목표 끝내기");
    // The agent says that it is reached while the user is about to end the goal.
    ui.events([claim(REACHED), Event::RunSettled, Event::GoalNext]);
    says(&ui, "이어 가기");
    assert!(!ui.screen().contains('▌'), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), set(TEXT, 5));
}

#[test]
fn cp31_what_the_agent_says_passes_for_a_checked_fact() {
    let ui = open(80, 24, goal_session(3, Some(REACHED)));
    says(
        &ui,
        "에이전트가 이루었다고 말했습니다. 확인한 것은 아닙니다",
    );
    says(
        &ui,
        "에이전트의 말 │ cargo test -p parser: 4 passed │ cargo clippy: 경고 없음",
    );

    // Said, and the run goes on: nothing else says yet that nobody has checked it.
    let mut events = goal_session(2, None);
    events.push(claim(REACHED));
    let ui = open(80, 24, events);
    says(
        &ui,
        "에이전트의 말. 확인한 것은 아닙니다 │ cargo test -p parser: 4 passed",
    );

    let ui = open(80, 24, goal_session(2, Some(STUCK)));
    says(&ui, "에이전트가 사용자 없이는 더 못 한다고 말했습니다");
    says(
        &ui,
        "에이전트의 말. 확인한 것은 아닙니다 │ CRLF 파일의 예제가",
    );

    let mut events = goal_session(1, None);
    events.extend(failed_run());
    events.push(Event::GoalNext);
    let ui = open(80, 24, events);
    says(&ui, "모델의 답을 받지 못해 멈췄습니다");
    says(&ui, "샌드박스 안에서 온 말입니다 │ 529: overloaded");
}

fn failed_run() -> [Event; 3] {
    let end = MessageEnd::Failed("529: overloaded".into());
    let blocks: Vec<Block> = Vec::new();
    [
        Event::MessageStarted,
        Event::MessageFinished { blocks, end },
        Event::RunSettled,
    ]
}

#[test]
fn cp31_limit_or_the_wait_for_it_is_not_said() {
    let mut ui = open(80, 24, []);
    says(
        &ui,
        "승인은 지금처럼 하나씩 묻고, 작업을 중단하면 목표도 끝납니다.",
    );
    says(
        &ui,
        "비용 한도가 없습니다. 자리를 비운다면 /비용에서 한도도 정하세요",
    );
    ui.events([Event::Costs(fixtures::costs())]);
    says(&ui, "한도 $5.00, 남은 금액 $3.35");
    assert!(
        !ui.screen().contains("비용 한도가 없습니다"),
        "{}",
        ui.screen()
    );

    let held = Cost {
        held: 1,
        busy: true,
        ..Cost::default()
    };
    let mut events = goal_session(1, None);
    events.push(Event::Costs(held));
    events.extend(failed_run());
    let words = "다른 요청이 남은 금액을 잡고 있어 끝나기를 기다립니다";
    let aim = session_after(events.clone()).aim().unwrap();
    assert!(aim.contains(words), "{aim}");
    let ui = open(80, 24, events);
    says(&ui, words);
}

#[test]
fn cp31_field_is_offered_where_no_goal_can_be_set() {
    let plan = Event::Ordered(Order::Plan(true));
    let mut ui = open(80, 24, [plan]);
    says(&ui, "계획 모드에서는 목표를 정할 수 없습니다");
    assert!(!ui.screen().contains("목표: "), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Esc, NONE);
    command(&mut ui, &format!("/goal {WORDS}"));
    says(&ui, "계획 모드에서는 목표를 정할 수 없습니다");
    says(&ui, &format!("적은 말 │ {WORDS}"));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);

    // Of one that there was, only putting it away is left.
    let mut events = goal_session(2, None);
    events.push(Event::Ordered(Order::Plan(true)));
    let mut ui = open(80, 24, events);
    says(&ui, "계획 모드를 켜서 끝났습니다");
    says(&ui, "▌ 치우기");
    assert!(!ui.screen().contains("이어 가기"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), END);
}

/// A goal of many lines that the agent says to be reached, with many words. Its lines look like
/// ours.
fn long_goal() -> Vec<Event> {
    let lines = |word: &str| {
        let line = |at| format!("PieCrust {word}{at:02} 승인");
        (0..30).map(line).collect::<Vec<_>>().join("\n")
    };
    let (text, why) = (lines("goal"), lines("why"));
    let mut events = vec![
        Event::Ordered(Order::Goal { text, runs: 5 }),
        Event::GoalNext,
    ];
    events.extend(fixtures::prompt("x").into_iter().skip(1));
    events.extend([
        claim(&format!("reached\n{why}")),
        Event::RunSettled,
        Event::GoalNext,
    ]);
    events
}

#[test]
fn cp31_text_of_the_goal_is_out_of_its_place_or_out_of_reach() {
    for (width, height) in [(40, 12), (80, 24)] {
        let mut ui = open(width, height, long_goal());
        assert!(ui.screen().contains("▌ 이어 가기"), "{}", ui.screen());
        let mut seen = String::new();
        for _ in 0..90 {
            for row in ui.rows() {
                if row.contains("PieCrust goal") {
                    assert!(row.starts_with("  PieCrust"), "{row}");
                }
                if row.contains("PieCrust why") {
                    assert!(row.starts_with("  │ PieCrust"), "{row}");
                }
            }
            seen += &ui.screen();
            ui.key(KeyCode::Down, NONE);
        }
        for at in 0..30 {
            for word in [format!("goal{at:02}"), format!("why{at:02}")] {
                assert!(seen.contains(&word), "{word} at {width}x{height}");
            }
        }
        // Back up, to the choices and how the goal stands.
        for _ in 0..90 {
            ui.key(KeyCode::Up, NONE);
        }
        assert!(ui.screen().contains("▌ 이어 가기"), "{}", ui.screen());
        says(&ui, "확인한 것은 아닙니다");

        // Behind the command, the words stay above the field, which is on the screen.
        let mut ui = Ui::new(width, height);
        ui.paste(&format!("/goal {}end", "word\n".repeat(30)));
        ui.key(KeyCode::Enter, NONE);
        says(&ui, &format!("end ▌ {RUNS}20"));
        ui.resize(1, 1);
        ui.resize(width, height);
        says(&ui, RUNS);
        // Scrolled away, Enter brings the field back and sends nothing.
        for _ in 0..40 {
            ui.key(KeyCode::Up, NONE);
        }
        assert!(!ui.screen().contains(RUNS), "{}", ui.screen());
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), []);
        says(&ui, RUNS);
    }
}
