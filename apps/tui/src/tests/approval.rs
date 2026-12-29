//! CP-11 and CP-13 on the page of an approval.

use std::time::{Duration, Instant};

use crossterm::event::{Event as Input, KeyCode, KeyEvent};
use piecrust_client::approval::{Answer, Ending, Event, Question, RequestId};
use piecrust_client::{Command, Update};
use piecrust_core::Session;
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::attached;
use ratatui::style::Modifier;

use super::{CTRL, NONE, Ui};

const SECOND: Duration = Duration::from_secs(1);

pub(super) fn squashed(text: &str) -> String {
    text.split_whitespace().collect()
}

fn questions() -> [Question; 4] {
    fixtures::questions().map(|(question, _)| question)
}

fn answer(question: &Question, answer: Answer) -> Command {
    Command::Answer {
        id: question.id.clone(),
        unknown: question.unknown,
        answer,
    }
}

impl Ui {
    fn asks(&mut self, question: &Question) {
        self.update(Update::Approval(Event::Asked(question.clone())));
    }

    fn is_asking(&self) -> bool {
        self.rows()[0].starts_with(" PieCrust 승인")
    }
}

#[test]
fn cp11_approval_leaves_out_something_that_was_asked_for() {
    for (question, wanted) in fixtures::questions() {
        for width in [40, 59, 60, 80, 130] {
            // High enough to see all of it at once.
            let mut ui = Ui::new(width, 120);
            ui.asks(&question);
            // Without the space that a break and an indent put into a value.
            let screen = squashed(&ui.screen());
            for text in wanted {
                assert!(screen.contains(&squashed(text)), "{text}:\n{}", ui.screen());
            }
        }
    }
}

#[test]
fn cp10_command_draws_what_only_piecrust_may() {
    let [_, _, command, _] = questions();
    for width in [40, 80] {
        let mut ui = Ui::new(width, 60);
        ui.asks(&command);
        let buffer = ui.terminal.backend().buffer();
        let bands = (0..60).filter(|&y| buffer[(0, y)].modifier.contains(Modifier::REVERSED));
        assert_eq!(bands.collect::<Vec<_>>(), [0]);
        let (at, column) = ui.find("PieCrust 승인 · git push").unwrap();
        assert!(at > 0 && column >= 2, "{}", ui.screen());
        // What is ours looks different from the same words in a value.
        let (row, column) = ui.find("↳").unwrap();
        let style = |x: usize| buffer[(x as u16, row as u16)].modifier;
        assert_eq!(style(column), Modifier::DIM);
        assert_eq!(style(column + 2), Modifier::BOLD);
    }
}

/// A row that begins in the middle of a string has a mark of its own, however narrow it is.
#[test]
fn cp11_ui_hides_a_field_of_an_mcp_call() {
    let [.., call] = questions();
    for width in [40, 80, 130] {
        let mut ui = Ui::new(width, 60);
        ui.asks(&call);
        let screen = ui.screen();
        let (first, column) = ui.find("\"title\":").unwrap();
        let (last, _) = ui.find("\"parent\":{}").unwrap();
        let buffer = ui.terminal.backend().buffer();
        let mut sent = String::new();
        for row in first..=last {
            let cells = (column..usize::from(width)).map(|x| &buffer[(x as u16, row as u16)]);
            // What is ours is dim.
            let value = cells.clone().filter(|cell| cell.modifier == Modifier::BOLD);
            let value: String = value.map(|cell| cell.symbol()).collect();
            let all: String = cells.map(|cell| cell.symbol()).collect();
            let all = all.trim_start();
            let begins = |sign: &str| all.starts_with(sign);
            assert!(
                begins("\"") || begins("]") || begins("↳ "),
                "{width} {all}\n{screen}"
            );
            sent += &value;
        }
        let squashed = squashed(fixtures::MCP_ARGUMENTS);
        assert_eq!(format!("{{{}}}", self::squashed(&sent)), squashed);
    }
}

#[test]
fn cp13_key_that_was_pressed_before_the_question_answers_it() {
    let mut ui = Ui::new(80, 24);
    let start = Instant::now() + SECOND;
    ui.app.tick(start);
    let [push, host, command, _] = questions();
    // They wait in the queue behind the question, and no frame has shown it.
    ui.app.update(Update::Approval(Event::Asked(push.clone())));
    let press = |ui: &mut Ui, c| {
        ui.app
            .input(Input::Key(KeyEvent::new(KeyCode::Char(c), CTRL)));
    };
    for key in ['y', 'n', 'x'] {
        press(&mut ui, key);
    }
    // The frame is drawn, and the terminal has not taken it yet.
    ui.terminal.draw(|frame| ui.app.draw(frame)).unwrap();
    ui.at(start + 9 * SECOND);
    for key in ['y', 'n', 'x'] {
        press(&mut ui, key);
    }
    assert_eq!(ui.sent(), []);

    ui.app.written();
    let shown = start + 9 * SECOND;
    ui.at(shown + SECOND / 2);
    for _ in 0..5 {
        ui.ctrl('y');
    }
    assert_eq!(ui.app.next_change(), Some(shown + SECOND));
    ui.at(shown + SECOND);
    assert_eq!(ui.sent(), [], "a key was saved up");
    ui.ctrl('y');
    ui.ctrl('y');
    ui.ctrl('n');
    assert_eq!(ui.sent(), [answer(&push, Answer::Approve)]);

    // The next one comes under the same finger.
    ui.update(Update::Approval(Event::Approved(push.id.clone())));
    assert!(!ui.is_asking());
    ui.asks(&host);
    ui.ctrl('y');
    assert_eq!(ui.sent(), []);
    ui.ctrl('n');
    assert_eq!(ui.sent(), [answer(&host, Answer::Deny)]);

    ui.asks(&command);
    ui.at(shown + 2 * SECOND);
    ui.key(KeyCode::PageDown, NONE);
    ui.key(KeyCode::PageDown, NONE);
    ui.ctrl('y');
    assert_eq!(ui.sent(), [], "a command waits for longer");
    ui.at(shown + 3 * SECOND);
    ui.ctrl('y');
    assert_eq!(ui.sent(), [answer(&command, Answer::Approve)]);
}

/// The key has waited for the loop. If the whole program stood still, not even its time is known.
#[test]
fn cp13_tui_key_that_waited_for_a_screen_that_stood_still_answers() {
    let (yes, no) = (KeyCode::Char('y'), KeyCode::Char('n'));
    for question in questions() {
        let hold = question.hold;
        let shown = Instant::now() + 9 * SECOND;
        let ask = || {
            let mut ui = Ui::new(80, 60);
            ui.app.tick(shown);
            ui.asks(&question);
            ui
        };
        let mut ui = ask();
        ui.app.tick(shown + hold + SECOND / 10);
        ui.pressed(shown - SECOND / 10, no, CTRL);
        ui.pressed(shown + hold / 2, yes, CTRL);
        assert_eq!(ui.sent(), [], "{question:?}");
        ui.pressed(shown + hold, yes, CTRL);
        assert_eq!(ui.sent(), [answer(&question, Answer::Approve)]);

        let mut ui = ask();
        let awake = shown + 9 * SECOND;
        ui.turn(awake);
        ui.pressed(awake, yes, CTRL);
        ui.at(awake + hold / 2);
        ui.pressed(awake + hold / 2, yes, CTRL);
        assert_eq!(ui.sent(), [], "{question:?}");
        ui.at(awake + hold);
        ui.pressed(awake + hold, yes, CTRL);
        assert_eq!(ui.sent(), [answer(&question, Answer::Approve)]);
    }
}

#[test]
fn cp13_approval_counts_before_its_end_was_on_the_screen() {
    let [_, _, command, _] = questions();
    let mut ui = Ui::new(80, 16);
    let start = Instant::now() + SECOND;
    ui.app.tick(start);
    ui.asks(&command);
    ui.at(start + 9 * SECOND);
    ui.ctrl('y');
    ui.shows("끝까지 읽어야");
    ui.shows("줄이 더 있습니다");
    assert_eq!(ui.sent(), []);
    while ui.screen().contains("줄이 더 있습니다") {
        ui.key(KeyCode::Down, NONE);
    }
    ui.shows("시간 제한은 없고");

    // Too small for a question.
    for (width, height) in [(39, 24), (80, 9)] {
        ui.resize(width, height);
        ui.ctrl('y');
        assert_eq!(ui.sent(), []);
    }
    ui.resize(80, 16);
    ui.ctrl('y');
    assert_eq!(ui.sent(), [answer(&command, Answer::Approve)]);

    let mut ui = Ui::new(30, 8);
    ui.asks(&command);
    ui.ctrl('n');
    assert_eq!(ui.sent(), [answer(&command, Answer::Deny)]);
}

#[test]
fn cp13_writing_or_a_key_of_another_page_answers_a_question() {
    let mut ui = Ui::after(80, 24, fixtures::prompt("일"));
    let start = Instant::now() + SECOND;
    ui.app.tick(start);
    let [push, host, ..] = questions();
    ui.write("쓰던 글");
    ui.asks(&push);
    // The keys still belong to the input.
    assert!(!ui.is_asking());
    ui.shows("! PieCrust 승인 대기 · git push · Tab으로 보기");
    ui.at(start + 5 * SECOND);
    for key in ['y', 'x', 'n'] {
        ui.ctrl(key);
    }
    ui.write("도");
    ui.shows("쓰던 글도");
    assert_eq!(ui.sent(), []);

    ui.key(KeyCode::Tab, NONE);
    assert!(ui.is_asking());
    // It was not on the screen until now.
    ui.ctrl('y');
    assert_eq!(ui.sent(), []);
    ui.at(start + 7 * SECOND);
    ui.key(KeyCode::Enter, NONE);
    ui.shows("Enter로는 답하지 않습니다");
    ui.write("y");
    assert!(!ui.is_asking());
    ui.shows("쓰던 글도y");
    ui.key(KeyCode::Tab, NONE);
    ui.key(KeyCode::Esc, NONE);
    assert!(!ui.is_asking());
    assert_eq!(ui.sent(), []);
    ui.at(start + 9 * SECOND);
    ui.key(KeyCode::Tab, NONE);
    // It was away in between, so its time begins again.
    ui.ctrl('y');
    assert_eq!(ui.sent(), []);
    ui.paste("ㅛ");
    ui.shows("쓰던 글도yㅛ");
    assert_eq!(ui.sent(), []);

    // Nobody writes on another page.
    ui.ctrl('t');
    ui.sent();
    ui.asks(&host);
    assert!(ui.is_asking());
    ui.write("y1 ");
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.is_asking());
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Esc, NONE);
    ui.shows("바뀐 내용");
    ui.shows("대화에서 Tab으로 보기");
}

#[test]
fn cp13_refusing_and_stopping_leaves_the_work_or_the_question() {
    let mut ui = Ui::after(80, 24, fixtures::prompt("일"));
    let [push, host, ..] = questions();
    ui.asks(&push);
    ui.ctrl('x');
    let run = ui.sent();
    let [refusal, Command::Abort(_)] = &run[..] else {
        panic!("{run:?}");
    };
    assert_eq!(*refusal, answer(&push, Answer::Deny));

    // The key that stops everywhere stops here too, and leaves nothing half done.
    let mut ui = Ui::after(80, 24, fixtures::prompt("일"));
    ui.asks(&host);
    ui.ctrl('c');
    assert!(matches!(ui.sent()[..], [Command::Abort(_)]));
    ui.ctrl('d');
    assert!(!ui.app.is_done());
}

#[test]
fn cp11_key_for_the_session_that_is_left_answers_its_question() {
    let [push, host, ..] = questions();
    let mut ui = Ui::new(80, 24);
    let start = Instant::now() + SECOND;
    ui.asks(&push);
    ui.at(start);
    ui.key(KeyCode::Esc, NONE);
    ui.write("/새로");
    ui.key(KeyCode::Enter, NONE);
    assert!(matches!(ui.sent()[..], [Command::Open(_)]));
    let nothing_counts = |ui: &mut Ui, at| {
        ui.at(at);
        assert!(!ui.screen().contains("승인 대기"), "{}", ui.screen());
        ui.key(KeyCode::Tab, NONE);
        assert!(!ui.is_asking());
        for key in ['y', 'n', 'x'] {
            ui.ctrl(key);
        }
        assert_eq!(ui.sent(), []);
    };
    nothing_counts(&mut ui, start + 5 * SECOND);
    // It was on its way while the other session was asked for.
    ui.asks(&host);
    nothing_counts(&mut ui, start + 10 * SECOND);
    // The other session is there, without a question.
    ui.update(attached(2, "~/other", Session::default()));
    drop(ui.sent());
    nothing_counts(&mut ui, start + 15 * SECOND);

    // Nothing comes of it, so the old one goes on, and can be answered.
    ui.asks(&push);
    ui.key(KeyCode::Esc, NONE);
    ui.write("/새로");
    ui.key(KeyCode::Enter, NONE);
    assert!(matches!(ui.sent()[..], [Command::Open(_)]));
    ui.update(Update::Problem(piecrust_core::Text::new("열지 못했습니다")));
    assert!(ui.screen().contains("승인 대기"), "{}", ui.screen());
    ui.key(KeyCode::Tab, NONE);
    ui.ctrl('y');
    assert_eq!(ui.sent(), []);
    ui.at(start + 20 * SECOND);
    ui.ctrl('y');
    assert_eq!(ui.sent(), [answer(&push, Answer::Approve)]);
}

#[test]
fn cp11_question_stays_when_it_is_settled_or_its_session_is_gone() {
    let [push, host, ..] = questions();
    let gone = [
        Update::Approval(Event::Approved(push.id.clone())),
        Update::Approval(Event::Ended {
            id: push.id.clone(),
            ending: Ending::Refused,
        }),
        Update::Approval(Event::Over),
        attached(1, "~/work", Session::default()),
        attached(2, "~/other", Session::default()),
        Update::OtherBuild,
    ];
    for update in gone {
        let mut ui = Ui::new(80, 24);
        ui.asks(&push);
        assert_eq!(ui.app.take_news(), Some(true));
        ui.update(update);
        assert!(!ui.is_asking());
        assert!(!ui.screen().contains("승인 대기"), "{}", ui.screen());
        assert_eq!(ui.app.take_news(), Some(false));
    }
    // Another request is no reason.
    let mut ui = Ui::new(80, 24);
    ui.asks(&push);
    ui.update(Update::Approval(Event::Approved(RequestId {
        number: 9,
        ..push.id.clone()
    })));
    assert!(ui.is_asking());

    let mut ui = Ui::new(80, 24);
    ui.asks(&push);
    ui.app.link_lost();
    ui.draw();
    assert!(!ui.is_asking());
    ui.shows("승인에 답할 수 없습니다");

    // It says that this is not the one that was there before.
    let mut ui = Ui::new(80, 24);
    ui.asks(&push);
    ui.asks(&Question {
        unanswered: Some(Ending::Expired),
        unknown: 2,
        ..host
    });
    ui.shows("이것은 다른 요청입니다");
    ui.shows("결과를 모르는 동작이 2건");
}
