//! Settings, the keys that the user changed, notifications, the status line and the diagnosis.

use crossterm::event::{Event as Input, KeyCode};
use piecrust_client::approval::{Answer, Event as Decision};
use piecrust_client::{Command, Notice, Update};
use piecrust_core::status::{Context, Effort, Model, Report, Usage};
use piecrust_core::{Event, PromptAnswer, Text};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::{Home, checks};
use ratatui::style::Color;

use super::{NONE, Ui};
use crate::shared::text::width;

impl Ui {
    /// Moves to the row of the settings that says this.
    fn pick(&mut self, words: &str) {
        for direction in [KeyCode::Up, KeyCode::Down] {
            for _ in 0..30 {
                let rows = self.rows();
                if rows
                    .iter()
                    .any(|row| row.starts_with('▌') && row.contains(words))
                {
                    return;
                }
                self.key(direction, NONE);
            }
        }
        panic!("no row says {words}:\n{}", self.screen());
    }

    fn row_of(&self, words: &str) -> String {
        let row = self.rows().into_iter().find(|row| row.contains(words));
        row.unwrap_or_else(|| panic!("{words} is not there:\n{}", self.screen()))
    }

    fn title(&self) -> String {
        self.rows().swap_remove(0)
    }

    /// The grounds of what a terminal gets: the cell behind a wide character is not sent.
    fn grounds(&self) -> Vec<Color> {
        let buffer = self.terminal.backend().buffer();
        let mut grounds = Vec::new();
        for row in buffer.content.chunks(buffer.area.width.into()) {
            let mut covered = 0;
            for cell in row {
                if covered > 0 {
                    covered -= 1;
                    continue;
                }
                grounds.push(cell.bg);
                covered = width(cell.symbol()).saturating_sub(1);
            }
        }
        grounds.dedup();
        grounds
    }

    /// A run from its prompt to its end.
    fn run_one(&mut self) {
        self.events([
            Event::Submit("secret words".into()),
            Event::PromptAnswered(PromptAnswer::Started),
            Event::RunSettled,
        ]);
    }

    fn focus(&mut self, in_front: bool) {
        let event = if in_front {
            Input::FocusGained
        } else {
            Input::FocusLost
        };
        self.app.input(event);
    }
}

#[test]
fn cp13_changed_key_answers_an_approval_or_takes_another_commands_key() {
    let mut ui = Ui::new(80, 40);
    ui.command("/설정");
    ui.pick("/바뀐 내용");
    for approval in ['y', 'n', 'x'] {
        ui.key(KeyCode::Enter, NONE);
        ui.ctrl(approval);
        ui.shows("승인에 답하거나");
        assert!(
            ui.row_of("/바뀐 내용").ends_with("Ctrl+T"),
            "{}",
            ui.screen()
        );
    }
    // A narrow terminal says all of why not.
    ui.resize(46, 40);
    ui.shows("없습니다");
    ui.resize(80, 40);
    // While a key is awaited, Esc only ends the wait.
    ui.key(KeyCode::Enter, NONE);
    let hints = ui.rows().pop().unwrap();
    assert!(
        hints.contains("Esc 그만두기") && !hints.contains("돌아가기"),
        "{hints}"
    );
    ui.key(KeyCode::Esc, NONE);
    // What is typed is no key for a command.
    ui.key(KeyCode::Enter, NONE);
    ui.write("b");
    ui.shows("F1~F12를 누르세요");
    ui.key(KeyCode::Esc, NONE);
    ui.pick("/파일");
    ui.key(KeyCode::Enter, NONE);
    ui.ctrl('t');
    ui.shows("이미 '바뀐 내용'에 쓰는 키입니다");
    assert!(ui.row_of("/파일").ends_with("Ctrl+F"), "{}", ui.screen());
    ui.pick("/바뀐 내용");
    ui.key(KeyCode::Enter, NONE);
    ui.ctrl('b');
    assert!(
        ui.row_of("/바뀐 내용").ends_with("Ctrl+B"),
        "{}",
        ui.screen()
    );
    ui.key(KeyCode::Esc, NONE);
    ui.ctrl('t');
    assert!(ui.title().contains("PieCrust"), "{}", ui.screen());
    ui.ctrl('b');
    assert!(ui.title().contains("바뀐 내용"), "{}", ui.screen());
    ui.ctrl('b');
    assert!(ui.title().contains("PieCrust"), "{}", ui.screen());
    // The hints and the help say the new key.
    ui.shows("Ctrl+B 바뀐 내용");
    ui.command("?");
    ui.shows("Ctrl+B");
    ui.key(KeyCode::Esc, NONE);
    // Back to its own.
    ui.command("/설정");
    ui.pick("/바뀐 내용");
    ui.key(KeyCode::Delete, NONE);
    assert!(
        ui.row_of("/바뀐 내용").ends_with("Ctrl+T"),
        "{}",
        ui.screen()
    );
}

#[test]
fn cp12_notification_comes_while_in_front_or_says_what_was_asked() {
    let mut ui = Ui::new(80, 40);
    // A terminal that never says where it is gets none.
    ui.run_one();
    assert_eq!(ui.app.take_notice(), None);
    ui.focus(false);
    ui.run_one();
    let notice = ui.app.take_notice().unwrap();
    assert_eq!(notice, Notice::Done);
    assert!(!notice.words().contains("secret"));
    ui.focus(true);
    ui.run_one();
    assert_eq!(ui.app.take_notice(), None);
    ui.focus(false);
    let (question, _) = fixtures::questions()[0].clone();
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    assert_eq!(ui.app.take_notice(), Some(Notice::Approval));
    // The notification answers nothing.
    assert!(!ui.sent().iter().any(|command| matches!(
        command,
        Command::Answer {
            answer: Answer::Approve,
            ..
        }
    )));
    // Nor does a question that is gone say that one waits.
    ui.update(Update::Approval(Decision::Over));
    assert_eq!(ui.app.take_notice(), None);
    ui.command("/설정");
    ui.pick("터미널이 앞에 없을 때");
    ui.key(KeyCode::Enter, NONE);
    assert!(
        ui.row_of("터미널이 앞에").ends_with('끔'),
        "{}",
        ui.screen()
    );
    ui.focus(false);
    ui.run_one();
    ui.update(Update::Approval(Decision::Asked(question)));
    assert_eq!(ui.app.take_notice(), None);
    assert!(!ui.app.rings_blind());
}

#[test]
fn cp12_chosen_theme_or_key_is_not_painted_or_forgotten() {
    let home = Home::default();
    let mut ui = Ui::new(80, 40);
    ui.app.settings_from(home.settings("tui"));
    ui.command("/설정");
    assert_eq!(ui.grounds(), [Color::Reset]);
    ui.pick("테마");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.grounds(), [Color::Indexed(231)]);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.grounds(), [Color::Indexed(234)]);
    ui.pick("/바뀐 내용");
    ui.key(KeyCode::Enter, NONE);
    ui.ctrl('b');
    // The next UI of this user, with the page of an approval too.
    let mut next = Ui::new(80, 24);
    next.app.settings_from(home.settings("tui"));
    next.ctrl('b');
    assert!(next.title().contains("바뀐 내용"), "{}", next.screen());
    let (question, _) = fixtures::questions()[0].clone();
    next.update(Update::Approval(Decision::Asked(question)));
    assert_eq!(next.grounds(), [Color::Indexed(234)]);
    // `NO_COLOR` counts for more.
    let (desk, _links) = piecrust_testkit::replay::desk(None);
    next.app = crate::app::App::new(desk, false);
    next.app.settings_from(home.settings("tui"));
    next.draw();
    assert_eq!(next.grounds(), [Color::Reset]);
}

#[test]
fn cp12_status_line_shows_what_was_switched_off_or_not_what_was_switched_on() {
    let mut ui = Ui::new(80, 40);
    let usage = Usage {
        cost: 1_230_000,
        context: Some(Context {
            tokens: Some(50_000),
            window: 200_000,
        }),
        ..Usage::default()
    };
    ui.events(
        [
            Report::Uses {
                model: Some(Model {
                    id: Text::new("claude-sonnet-5-5"),
                    name: Text::new("Sonnet"),
                }),
                effort: Effort::High,
            },
            Report::Usage(usage),
        ]
        .map(Event::Reported),
    );
    ui.shows("Sonnet · 추론 높음 · 컨텍스트 25%");
    assert!(!ui.screen().contains("$1.23"), "{}", ui.screen());
    ui.command("/설정");
    ui.pick("비용");
    ui.key(KeyCode::Enter, NONE);
    ui.pick("모델");
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Esc, NONE);
    ui.shows("추론 높음 · 컨텍스트 25% · $1.23");
    assert!(!ui.screen().contains("Sonnet"), "{}", ui.screen());
    // A narrow terminal shows as much of its end as fits.
    ui.resize(30, 40);
    ui.shows("컨텍스트 25% · $1.23");
}

#[test]
fn cp12_diagnosis_is_not_asked_for_or_shows_no_remedy() {
    let mut ui = Ui::new(80, 40);
    ui.command("/진단");
    let asks = |command: &Command| matches!(command, Command::Diagnose(_));
    assert!(ui.sent().iter().any(asks));
    ui.shows("확인하는 중입니다");
    ui.update(Update::Diagnosis(checks()));
    ui.shows("[문제] LLM key");
    ui.shows("security add-generic-password");
    ui.shows("xcode-select --install");
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.sent().iter().any(asks));
    // When no session came at all, it is needed most.
    ui.key(KeyCode::Esc, NONE);
    ui.app.link_lost();
    ui.command("/진단");
    assert!(ui.sent().iter().any(asks), "{}", ui.screen());
}
