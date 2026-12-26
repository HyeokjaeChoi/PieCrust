//! The page of the terminal. Its shell is made up here: screens come as the session process would
//! give them.

use std::time::{Duration, Instant};

use crossterm::event::{Event as Input, KeyCode, KeyEvent, KeyModifiers};
use piecrust_client::approval::{Answer, Event, Question};
use piecrust_client::terminal::{INVERSE, MAX_COLUMNS, Run, Screen, TerminalAsk, WARNING};
use piecrust_client::{Ask, Command, Found, TYPED_ON, Update};
use piecrust_core::{Session, Text};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::attached;
use ratatui::buffer::Cell;
use ratatui::style::{Color, Modifier};

use super::{CTRL, NONE, Ui};

const SHIFT: KeyModifiers = KeyModifiers::SHIFT;
const SECOND: Duration = Duration::from_secs(1);
/// What a screen of 80 by 24 has room for.
const OPEN: TerminalAsk = TerminalAsk::Open {
    rows: 21,
    columns: 78,
};
const ENDS: &str = "Enter 다시 열기  Esc 돌아가기";

fn ask(ask: TerminalAsk) -> Command {
    Command::Ask(Ask::Terminal(ask))
}

fn look(seen: u64, back: u16) -> TerminalAsk {
    TerminalAsk::Look { seen, back }
}

fn keys(at: u64, keys: &str) -> TerminalAsk {
    let keys = keys.as_bytes().to_vec();
    TerminalAsk::Type { shell: 1, at, keys }
}

fn run(text: &str) -> Run {
    Run {
        text: Text::new(text),
        ..Run::default()
    }
}

fn wide(text: &str) -> Run {
    Run {
        wide: true,
        ..run(text)
    }
}

fn screen(version: u64, lines: &[&str]) -> Screen {
    Screen {
        version,
        shell: 1,
        columns: 78,
        rows: lines.iter().map(|line| vec![run(line)]).collect(),
        ..Screen::default()
    }
}

fn answered(asked: TerminalAsk, found: Result<Screen, &str>) -> Update {
    let found = found.map(Box::new).map_err(Text::new);
    Update::Found(Ask::Terminal(asked), Found::Terminal(found))
}

fn open(ui: &mut Ui) {
    ui.write("/터미널");
    ui.key(KeyCode::Enter, NONE);
}

fn shows(ui: &Ui, text: &str) {
    assert!(ui.screen().contains(text), "{text}:\n{}", ui.screen());
}

/// A shell on a screen of 80 by 24 that shows this, while the agent works.
fn running(shown: Screen) -> Ui {
    let mut ui = Ui::after(80, 24, fixtures::prompt("일"));
    open(&mut ui);
    assert_eq!(ui.sent(), [ask(OPEN)]);
    let version = shown.version;
    ui.update(answered(OPEN, Ok(shown)));
    assert_eq!(ui.sent(), [ask(look(version, 0))]);
    ui
}

/// A screen comes from a session process, may say anything and may be larger than its place.
#[test]
fn cp23_terminal_draws_outside_its_place() {
    // All cells but those of the grid: the header, the warning, the indent and the footer.
    let outside = |ui: &Ui| -> Vec<Cell> {
        let buffer = ui.terminal.backend().buffer();
        let all = (0..24).flat_map(|y| (0..80).map(move |x| (x, y)));
        let not_grid = all.filter(|&(x, y)| x < 2 || !(2..23).contains(&y));
        not_grid.map(|at| buffer[at].clone()).collect()
    };
    let calm = running(screen(1, &[]));
    assert_eq!(calm.rows()[1], WARNING);

    let long = "x".repeat(500);
    let full = |runs: Vec<Run>| vec![runs; 100];
    let nasty = [
        // More rows and columns than there is room for.
        (u16::MAX, full(vec![run(&long)]), (u16::MAX, u16::MAX)),
        // A wide sign at the last column, and ones that would go past it.
        (
            78,
            full(vec![run(&"a".repeat(76)), wide("가"), wide("나"), run("z")]),
            (21, 0),
        ),
        (
            78,
            full(vec![run(&"a".repeat(77)), wide("가"), run("z")]),
            (0, 78),
        ),
        // Columns and widths that lie.
        (1, full(vec![wide(&long)]), (100, 3)),
        (0, full(vec![run(&"가".repeat(500))]), (3, 500)),
        // Control characters, and signs that take no column.
        (
            78,
            full(vec![run(
                "\u{1b}[2J\r\n\t\u{7}\u{8}\u{200b}\u{301}\u{9b}end",
            )]),
            (u16::MAX, 0),
        ),
    ];
    for (columns, rows, cursor) in nasty {
        let ui = running(Screen {
            columns,
            rows,
            cursor: Some(cursor),
            ..screen(1, &[])
        });
        assert_eq!(outside(&ui), outside(&calm), "{}", ui.screen());
        // Nowhere new: it stays hidden where the chat had it.
        assert_eq!(ui.cursor(), calm.cursor(), "{cursor:?}");
        assert!(!ui.rows()[22].contains('z'), "{}", ui.screen());
    }

    // A window may have more columns than a grid.
    let beside = |rows: Vec<Vec<Run>>| -> Vec<Cell> {
        let mut ui = Ui::after(MAX_COLUMNS + 10, 24, fixtures::prompt("일"));
        open(&mut ui);
        let asked = TerminalAsk::Open {
            rows: 21,
            columns: MAX_COLUMNS,
        };
        let columns = MAX_COLUMNS;
        let shown = Screen {
            columns,
            rows,
            ..screen(1, &[])
        };
        ui.update(answered(asked, Ok(shown)));
        shows(&ui, WARNING);
        let buffer = ui.terminal.backend().buffer();
        let right = (0..24).flat_map(|y| (columns + 2..columns + 10).map(move |x| (x, y)));
        right.map(|at| buffer[at].clone()).collect()
    };
    let past = Run {
        paper: 1,
        ..wide("가")
    };
    let row = vec![run(&"a".repeat(199)), past.clone(), past];
    assert_eq!(beside(full(row)), beside(vec![]));

    // Each run at its own column, and each sign in its own cells, whatever it is counted as.
    let painted = Run {
        ink: 16,
        paper: 1,
        style: INVERSE,
        ..wide("x")
    };
    let beyond = Run {
        ink: 17,
        paper: 255,
        ..run("y")
    };
    let rows = vec![
        vec![run("ab"), wide("가나"), run("cd")],
        vec![run("e가f")],
        vec![painted, beyond],
    ];
    let ui = running(Screen {
        rows,
        cursor: Some((0, 3)),
        ..screen(1, &[])
    });
    assert_eq!(ui.rows()[2..5], ["  ab가나cd", "  e f", "  x y"]);
    assert_eq!(ui.cursor(), (2, 5));
    let buffer = ui.terminal.backend().buffer();
    for at in [(2, 4), (3, 4)] {
        let cell = &buffer[at];
        let colours = (cell.fg, cell.bg);
        assert_eq!(colours, (Color::Indexed(15), Color::Indexed(0)), "{at:?}");
        assert_eq!(cell.modifier, Modifier::REVERSED, "{at:?}");
    }
    assert_eq!((buffer[(4, 4)].fg, buffer[(4, 4)].bg), Default::default());

    // No screen is too large for its largest place, and none too small.
    let mut ui = Ui::new(230, 70);
    open(&mut ui);
    let largest = TerminalAsk::Open {
        rows: 60,
        columns: 200,
    };
    assert_eq!(ui.sent(), [ask(largest.clone())]);
    let rows = vec![vec![run(&long)]; 100];
    let shown = Screen {
        rows,
        ..screen(1, &[])
    };
    ui.update(answered(largest, Ok(shown)));
    let rows = ui.rows();
    assert_eq!(rows[61], format!("  {}", "x".repeat(200)));
    assert_eq!(rows[62], "");
    ui.resize(10, 3);
    assert_eq!(ui.rows()[1], "샌드박스");
    ui.resize(1, 1);
}

#[test]
fn cp13_key_for_the_terminal_answers_an_approval() {
    let mut ui = running(screen(1, &["$ "]));
    let start = Instant::now() + SECOND;
    ui.app.tick(start);
    ui.write("l");
    assert_eq!(ui.sent(), [ask(keys(0, "l"))]);
    let typed = Screen {
        typed: 1,
        ..screen(2, &["$ l"])
    };
    ui.update(answered(keys(0, "l"), Ok(typed)));
    assert_eq!(ui.sent(), []);

    // The card comes under the fingers: keys before it is drawn, and right after.
    let [(push, _), ..] = fixtures::questions();
    let press = |ui: &mut Ui| {
        let held = ['y', 'n', 'x', 'c', 'd'].map(|c| (KeyCode::Char(c), CTRL));
        let bare = [
            KeyCode::Char('y'),
            KeyCode::Enter,
            KeyCode::Tab,
            KeyCode::Esc,
        ];
        for (code, modifiers) in held.into_iter().chain(bare.map(|code| (code, NONE))) {
            ui.app.input(Input::Key(KeyEvent::new(code, modifiers)));
        }
        ui.app.input(Input::Paste("rm -rf .\n".into()));
    };
    ui.app.update(Update::Approval(Event::Asked(push.clone())));
    press(&mut ui);
    ui.draw();
    press(&mut ui);
    ui.draw();
    assert_eq!(ui.sent(), []);
    assert!(
        ui.rows()[0].starts_with(" PieCrust 승인"),
        "{}",
        ui.screen()
    );

    // Later too it goes on with what was typed, and says so. After a pause it answers, and still
    // nothing goes to the shell under the card.
    ui.at(start + 5 * SECOND);
    ui.write("a");
    ui.paste("b");
    ui.ctrl('y');
    assert_eq!(ui.sent(), []);
    shows(&ui, TYPED_ON);
    ui.at(start + 8 * SECOND);
    ui.ctrl('y');
    assert_eq!(ui.sent(), [answer(&push, Answer::Approve)]);
    ui.update(Update::Approval(Event::Approved(push.id)));
    ui.write("s");
    assert_eq!(ui.sent(), [ask(keys(1, "s"))]);
}

fn answer(question: &Question, answer: Answer) -> Command {
    Command::Answer {
        id: question.id.clone(),
        unknown: question.unknown,
        answer,
    }
}

/// `Ctrl+Y` moves a line in `vim` and `less`, and puts text back in a shell. The agent chooses when
/// the card comes, so it may come while that key is held.
#[test]
fn cp13_held_key_for_the_terminal_approves() {
    let [(push, _), ..] = fixtures::questions();
    let milliseconds = Duration::from_millis;
    // As fast as a key can repeat, and as slowly. The last one is somebody who types.
    let cases: [(&[char], Duration); 3] = [
        (&['y'], milliseconds(33)),
        (&['y'], milliseconds(2000)),
        (&['y', 'n', 'c', 'x', 'c'], milliseconds(450)),
    ];
    for (letters, every) in cases {
        let mut ui = running(screen(1, &["$ "]));
        let mut at = Instant::now() + SECOND;
        let mut asked = false;
        let begun = at;
        for letter in letters.iter().cycle() {
            if at - begun > 20 * SECOND {
                break;
            }
            ui.at(at);
            ui.ctrl(*letter);
            if !asked && at - begun >= SECOND {
                asked = true;
                drop(ui.sent());
                ui.update(Update::Approval(Event::Asked(push.clone())));
            }
            at += every;
        }
        assert_eq!(ui.sent(), [], "{every:?}");
        assert!(ui.rows()[0].starts_with(" PieCrust 승인"));
        shows(&ui, TYPED_ON);

        // Whoever has let go reads on with a key that is held, and answers with one of its own.
        at += 3 * SECOND;
        for _ in 0..30 {
            ui.at(at);
            ui.key(KeyCode::Down, NONE);
            at += milliseconds(33);
        }
        ui.ctrl('n');
        assert_eq!(ui.sent(), [], "{every:?}");
        at += 3 * SECOND;
        ui.at(at);
        ui.ctrl('n');
        assert_eq!(ui.sent(), [answer(&push, Answer::Deny)], "{every:?}");
    }
}

/// The loop may come to a key long after it was read, and by then a no would count.
#[test]
fn cp13_key_for_the_terminal_that_waited_answers_an_approval() {
    let [(push, _), ..] = fixtures::questions();
    for letter in ['n', 'x'] {
        let mut ui = running(screen(1, &["$ "]));
        let shown = Instant::now() + SECOND;
        ui.app.tick(shown);
        ui.update(Update::Approval(Event::Asked(push.clone())));
        ui.at(shown + 5 * SECOND);
        drop(ui.sent());
        ui.pressed(shown + push.hold / 2, KeyCode::Char(letter), CTRL);
        assert_eq!(ui.sent(), [], "{letter}");
        // Nothing says how long that one had waited, so this one may have followed at once.
        ui.pressed(shown + 5 * SECOND, KeyCode::Char(letter), CTRL);
        assert_eq!(ui.sent(), [], "{letter}");
        ui.at(shown + 8 * SECOND);
        ui.pressed(shown + 8 * SECOND, KeyCode::Char(letter), CTRL);
        assert_eq!(ui.sent()[..1], [answer(&push, Answer::Deny)], "{letter}");
    }
}

#[test]
fn cp23_key_of_the_terminal_does_something_in_the_ui() {
    let mut ui = running(screen(1, &["$ "]));
    for (code, modifiers) in [
        (KeyCode::Esc, NONE),
        (KeyCode::Char('c'), CTRL),
        (KeyCode::Char('d'), CTRL),
        (KeyCode::Char('l'), CTRL),
        (KeyCode::Char('?'), SHIFT),
        (KeyCode::Tab, NONE),
        (KeyCode::Enter, NONE),
    ] {
        ui.app.input(Input::Key(KeyEvent::new(code, modifiers)));
        let did = (
            ui.app.is_done(),
            ui.app.needs_frame(),
            ui.app.take_repaint(),
        );
        assert_eq!(did, (false, false, false), "{code:?} {modifiers:?}");
    }
    // One piece is on its way at a time, and nothing has stopped the agent.
    assert_eq!(ui.sent(), [ask(keys(0, "\u{1b}"))]);
    let typed = Screen {
        typed: 1,
        ..screen(1, &["$ "])
    };
    ui.update(answered(keys(0, "\u{1b}"), Ok(typed)));
    assert_eq!(ui.sent(), [ask(keys(1, "\u{3}\u{4}\u{c}?\t\r"))]);
    assert!(ui.rows()[0].starts_with("터미널"), "{}", ui.screen());

    // Terminals report Ctrl+] in one of two ways.
    for leave in ['5', ']'] {
        let mut ui = running(screen(1, &[]));
        ui.ctrl(leave);
        assert!(ui.rows()[0].starts_with("PieCrust"), "{}", ui.screen());
        assert_eq!(ui.sent(), []);
    }

    // After the end no key is a shell's.
    let ended = Screen {
        ended: Some(0),
        ..screen(2, &[])
    };
    ui.update(answered(look(1, 0), Ok(ended)));
    ui.ctrl('c');
    let sent = ui.sent();
    assert!(matches!(sent[..], [Command::Abort(_)]), "{sent:?}");
}

#[test]
fn cp23_state_of_the_terminal_is_not_told() {
    let mut ui = Ui::new(80, 24);
    open(&mut ui);
    assert_eq!(ui.sent(), [ask(OPEN)]);
    shows(&ui, "터미널  여는 중");
    shows(&ui, "터미널을 여는 중입니다");
    assert_eq!(ui.rows()[23], "Esc 돌아가기");

    let shown = Screen {
        cursor: Some((0, 2)),
        ..screen(1, &["$ "])
    };
    ui.update(answered(OPEN, Ok(shown.clone())));
    assert_eq!(ui.sent(), [ask(look(1, 0))]);
    assert!(!ui.screen().contains("여는 중"), "{}", ui.screen());
    assert_eq!(ui.rows()[2], "  $");
    assert_eq!(ui.cursor(), (2, 4));
    assert_eq!(ui.rows()[23], "Ctrl+] 돌아가기  Shift+PgUp 위로");

    // A shell where nothing happens answers every second, and draws no frame.
    ui.app.update(answered(look(1, 0), Ok(shown)));
    assert!(!ui.app.needs_frame());
    assert_eq!(ui.sent(), [ask(look(1, 0))]);
    ui.app
        .update(answered(look(1, 0), Ok(screen(2, &["news"]))));
    assert!(ui.app.needs_frame());
    ui.draw();
    assert_eq!(ui.sent(), [ask(look(2, 0))]);

    // One screen less one row, and there the cursor does not stand.
    ui.key(KeyCode::PageUp, SHIFT);
    assert_eq!(ui.sent(), [ask(look(0, 20))]);
    let older = Screen {
        back: 7,
        cursor: Some((5, 5)),
        ..screen(2, &["older"])
    };
    ui.update(answered(look(0, 20), Ok(older)));
    shows(&ui, "터미널  7줄 위");
    shows(&ui, "older");
    assert_eq!(ui.cursor(), (2, 4));
    ui.key(KeyCode::PageDown, SHIFT);
    assert_eq!(ui.sent(), [ask(look(0, 0))]);
    ui.update(answered(look(0, 0), Ok(screen(2, &["news"]))));
    assert!(!ui.screen().contains("줄 위"), "{}", ui.screen());

    // Its place is another one.
    ui.resize(100, 30);
    let size = TerminalAsk::Size {
        rows: 27,
        columns: 98,
    };
    assert_eq!(ui.sent(), [ask(size)]);
    ui.resize(80, 24);
    ui.sent();

    ui.paste(&"x".repeat(70_000));
    shows(&ui, "붙여 넣기에는 너무 깁니다");
    assert_eq!(ui.sent(), []);

    let ended = Screen {
        ended: Some(3),
        ..screen(3, &["$ exit"])
    };
    ui.update(answered(look(2, 0), Ok(ended)));
    shows(&ui, "터미널  끝남 · 3");
    shows(&ui, "$ exit");
    ui.write("x");
    ui.paste("y");
    assert_eq!(ui.sent(), []);
    assert_eq!(ui.rows()[23], ENDS);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [ask(OPEN)]);
    shows(&ui, "터미널을 여는 중입니다");
    ui.update(answered(OPEN, Ok(screen(4, &["$ ", "last line"]))));
    assert_eq!(ui.sent(), [ask(look(4, 0))]);

    // The sentence stands where the grid is, and the rest of the last screen stays.
    ui.update(answered(look(4, 0), Err("터미널을 읽지 못했습니다")));
    let rows = ui.rows();
    assert_eq!(
        rows[1..4],
        [WARNING, "! 터미널을 읽지 못했습니다", "  last line"]
    );
    assert_eq!(rows[23], ENDS);
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.rows()[0].starts_with("PieCrust"), "{}", ui.screen());

    // A session that came anew answers nothing of before, and the shell is found again.
    let mut ui = running(screen(1, &["$ "]));
    ui.update(attached(1, "~/work", Session::default()));
    assert_eq!(ui.sent(), [ask(OPEN)]);
    ui.app.link_lost();
    ui.draw();
    // The question could not be sent, which the next frame says.
    ui.draw();
    shows(&ui, "! 연결이 끊겼습니다");
    assert_eq!(ui.rows()[23], ENDS);

    // The shell is ended from the conversation.
    let mut ui = Ui::new(80, 24);
    ui.write("/터미널끄기");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [ask(TerminalAsk::Close)]);
    ui.update(answered(TerminalAsk::Close, Ok(screen(1, &[]))));
    shows(&ui, "터미널을 끝냈습니다");
    ui.key(KeyCode::Left, NONE);
    assert!(!ui.screen().contains("끝냈습니다"), "{}", ui.screen());
    ui.update(answered(TerminalAsk::Close, Err("끝내지 못했습니다")));
    shows(&ui, "! 끝내지 못했습니다");
}
