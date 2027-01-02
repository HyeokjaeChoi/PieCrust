//! The sheet of the terminal. Its shell is made up here: screens come as the session process would
//! give them.

use std::collections::BTreeMap;

use piecrust_client::TYPED_ON;
use piecrust_client::approval::{Answer, Ending, Event as Approval};
use piecrust_client::terminal::{INVERSE, Run, Screen, TerminalAsk, WARNING};
use piecrust_core::Sourced as _;

use super::approval::answer;
use super::motion::keyed;
use super::pages::{conversation, named, sheets};
use super::*;
use crate::shared::kit::theme::{self, CELL};
use crate::shared::kit::{
    self, AppSpec, Color, Cx, El, ElementInfo, FAMILIES, FONTS, KitEnv, WheelEvent, col, over, rich,
};

const SHIFTED: Mods = Mods {
    shift: true,
    ..COMMAND
};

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

pub(super) fn screen(version: u64, lines: &[&str]) -> Screen {
    Screen {
        version,
        shell: 1,
        columns: 80,
        rows: lines.iter().map(|line| vec![run(line)]).collect(),
        ..Screen::default()
    }
}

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

/// What was typed for the shell among what was sent.
fn typed(sent: &[Command]) -> Vec<&Command> {
    let typed = |command: &&Command| {
        matches!(
            command,
            Command::Ask(Ask::Terminal(TerminalAsk::Type { .. }))
        )
    };
    sent.iter().filter(typed).collect()
}

/// What Ctrl+C is here.
fn interrupt() -> KeyEvent {
    let (key, mods) = if cfg!(target_os = "macos") {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::NONE
        };
        (Key::Text("c".into()), ctrl)
    } else {
        (Key::Command('c'), COMMAND)
    };
    KeyEvent { key, mods }
}

impl Ui {
    /// The shortcut of the terminal.
    fn terminal(&mut self) {
        self.chord(Key::Command('t'), SHIFTED);
    }

    fn shell_shows(&mut self, asked: TerminalAsk, found: Result<Screen, &str>) {
        let found = found.map(Box::new).map_err(Text::new);
        self.update(Update::Found(Ask::Terminal(asked), Found::Terminal(found)));
    }

    /// What was asked of the shell, when nothing else was sent.
    fn asked_of_the_shell(&self) -> TerminalAsk {
        let sent = self.sent();
        let [Command::Ask(Ask::Terminal(asked))] = &sent[..] else {
            panic!("{sent:?}");
        };
        asked.clone()
    }

    /// The grid, where the keys of the shell go.
    fn grid(&self) -> ElementInfo {
        let mut elements = self.window.elements().into_iter();
        let grid = elements.find(|element| element.role == "terminal" && !element.exiting);
        grid.unwrap()
    }
}

/// The sheet with a shell that shows this. Also what opened it.
fn opened(mut ui: Ui, shown: Screen) -> (Ui, TerminalAsk) {
    ui.terminal();
    let open = ui.asked_of_the_shell();
    let version = shown.version;
    ui.shell_shows(open.clone(), Ok(shown));
    assert_eq!(ui.sent(), [ask(look(version, 0))]);
    (ui, open)
}

/// The same while the agent works.
pub(super) fn running(size: (f32, f32), shown: Screen) -> (Ui, TerminalAsk) {
    opened(Ui::after(size, fixtures::prompt("일")), shown)
}

/// A screen comes from a session process, may say anything and may be larger than its place.
#[test]
fn cp23_terminal_draws_outside_its_place() {
    let long = "x".repeat(500);
    let full = |runs: Vec<Run>| vec![runs; 100];
    let nasty = [
        // More rows and columns than there is room for.
        (u16::MAX, full(vec![run(&long)]), (u16::MAX, u16::MAX)),
        // Wide signs where the last column is, and ones that would go past it.
        (80, full((0..100).map(|_| wide("가")).collect()), (21, 0)),
        (
            80,
            full(vec![run(&"a".repeat(79)), wide("가"), run("z")]),
            (0, 79),
        ),
        // Columns and widths that lie.
        (1, full(vec![wide(&long)]), (100, 3)),
        (0, full(vec![run(&"가".repeat(500))]), (3, 500)),
        // Signs that the font does not have, control characters and signs that take no column.
        (
            80,
            full(vec![
                wide("漢字かな😀👨‍👩‍👧"),
                run("❯➜\u{1b}[2J\r\n\t\u{7}\u{8}\u{200b}\u{301}\u{9b}\u{202e}end"),
            ]),
            (u16::MAX, 0),
        ),
    ];
    for size in [SMALL, USUAL, WIDE] {
        let calm = opened(Ui::new(size), screen(1, &[])).0;
        let grid = calm.grid();
        let within = format!("{}/", grid.path);
        // All of the window but what is in the grid: the bar, the warning and everything else.
        let outside = |ui: &Ui| {
            let elements = ui.window.elements().into_iter();
            elements
                .filter(|element| !element.path.starts_with(&within) && !element.exiting)
                .map(|element| {
                    let words = element.text.or(element.accessible_name);
                    (element.role, words, element.rect.map(f32::to_bits))
                })
                .collect::<Vec<_>>()
        };
        assert!(calm.shows(WARNING), "{size:?}");
        let [left, top, width, height] = grid.rect;
        for (columns, rows, cursor) in nasty.clone() {
            let shown = Screen {
                columns,
                rows,
                cursor: Some(cursor),
                ..screen(1, &[])
            };
            let ui = opened(Ui::new(size), shown).0;
            assert_eq!(outside(&ui), outside(&calm), "{size:?} {columns}");
            let drawn = ui.window.elements().into_iter();
            for element in drawn.filter(|element| element.path.starts_with(&within)) {
                let [x, y, w, h] = element.rect;
                let inside = x >= left - 0.5
                    && y >= top - 0.5
                    && x + w <= left + width + 0.5
                    && y + h <= top + height + 0.5;
                assert!(
                    inside,
                    "{size:?} {columns}: {:?} {:?}",
                    element.text, element.rect
                );
            }
        }
    }
}

#[test]
fn cp23_gui_key_of_the_terminal_does_something_in_the_ui() {
    let (mut ui, _) = running(USUAL, screen(1, &["$ "]));
    // All that is said but the clock of the work.
    let said = |ui: &Ui| {
        let mut said = ui.texts();
        said.retain(|words| !words.starts_with("작업 중 "));
        said
    };
    let before = said(&ui);
    ui.press(Key::Escape);
    ui.press(Key::Tab);
    ui.press(Key::PageUp);
    ui.press(Key::Enter);
    ui.window.key(interrupt());
    ui.settle();
    ui.press(Key::Text("l".into()));
    // One piece is on its way at a time, and nothing has stopped the agent.
    assert_eq!(ui.sent(), [ask(keys(0, "\u{1b}"))]);
    let gone = Screen {
        typed: 1,
        ..screen(1, &["$ "])
    };
    ui.shell_shows(keys(0, "\u{1b}"), Ok(gone));
    assert_eq!(ui.sent(), [ask(keys(1, "\t\u{1b}[5~\r\u{3}l"))]);
    assert_eq!(said(&ui), before);

    // The shortcuts of the app still work, and the shell hears nothing of them.
    ui.chord(Key::Command('d'), SHIFTED);
    let sent = ui.sent();
    assert!(sent.contains(&Command::Ask(Ask::Changes)), "{sent:?}");
    assert_eq!(typed(&sent), Vec::<&Command>::new());

    // Now the input has the keyboard, and the shell gets nothing.
    let answered = Screen {
        typed: 9,
        ..screen(1, &["$ "])
    };
    ui.shell_shows(keys(1, "\t\u{1b}[5~\r\u{3}l"), Ok(answered));
    drop(ui.sent());
    ui.write("가");
    ui.press(Key::Text("q".into()));
    ui.press(Key::PageUp);
    ui.window.paste("rm -rf .");
    ui.settle();
    assert_eq!(typed(&ui.sent()), Vec::<&Command>::new());

    // Its own shortcut closes it, also from inside.
    ui.window.click_by_role("terminal", "터미널 화면");
    ui.settle();
    ui.terminal();
    assert!(!ui.shows(WARNING));
    assert_eq!(typed(&ui.sent()), Vec::<&Command>::new());
    ui.press(Key::Text("q".into()));
    assert_eq!(typed(&ui.sent()), Vec::<&Command>::new());
}

#[test]
fn cp12_gui_composed_hangul_is_typed_twice_or_lost() {
    let shown = Screen {
        cursor: Some((1, 2)),
        ..screen(1, &["$", "$ "])
    };
    let (mut ui, _) = running(USUAL, shown);
    let [left, top, ..] = ui.grid().rect;
    // The input method puts its window where the caret is.
    let [x, y, ..] = ui.window.ime_area().unwrap();
    assert!((x - left - 2.0 * CELL.0).abs() < 0.5 && (y - top - CELL.1).abs() < 0.5);
    for composed in ["ㅎ", "하", "한"] {
        ui.window
            .ime(Ime::Preedit(composed.into(), None, Vec::new()));
        ui.settle();
        assert!(ui.shows(composed), "{composed}");
    }
    assert_eq!(ui.sent(), []);
    ui.window.ime(Ime::Commit("한".into()));
    ui.settle();
    assert_eq!(ui.sent(), [ask(keys(0, "한"))]);
    assert!(!ui.shows("한"));

    // The next one is composed while the first is on its way.
    ui.write("글");
    assert_eq!(ui.sent(), []);
    let gone = Screen {
        typed: 3,
        ..screen(2, &["$", "$ "])
    };
    ui.shell_shows(keys(0, "한"), Ok(gone));
    assert_eq!(ui.sent(), [ask(keys(3, "글"))]);
    let gone = Screen {
        typed: 6,
        ..screen(3, &["$", "$ "])
    };
    ui.shell_shows(keys(3, "글"), Ok(gone));
    assert_eq!(ui.sent(), []);

    // What is composed under a card is not for the shell.
    let [(push, _), ..] = fixtures::questions();
    ui.asks(&push);
    ui.write("네");
    assert_eq!(typed(&ui.sent()), Vec::<&Command>::new());
}

#[test]
fn cp12_gui_terminal_opens_a_shell_unasked() {
    // A new window asks for none.
    let mut ui = Ui::new(USUAL);
    assert_eq!(ui.sent(), []);
    ui.terminal();
    let open = ui.asked_of_the_shell();
    ui.shell_shows(open.clone(), Ok(screen(1, &["$ "])));
    drop(ui.sent());

    // The same session comes back: the sheet stays and finds its shell, in the same size.
    ui.update(attached(9, "~/work", Session::default()));
    let sent = ui.sent();
    assert!(sent.contains(&ask(open.clone())), "{sent:?}");
    ui.shell_shows(open.clone(), Ok(screen(1, &["$ "])));
    drop(ui.sent());

    // A new size is told once. Without the list of sessions the sheet is wider.
    ui.chord(Key::Command('b'), COMMAND);
    let sizes = |sent: &[Command]| {
        let size = |command: &&Command| {
            matches!(
                command,
                Command::Ask(Ask::Terminal(TerminalAsk::Size { .. }))
            )
        };
        sent.iter().filter(size).count()
    };
    assert_eq!(sizes(&ui.sent()), 1);
    ui.settle();
    ui.shell_shows(look(1, 0), Ok(screen(2, &["$ "])));
    assert_eq!(sizes(&ui.sent()), 0);
    // The arrows move its edge up and down.
    let high = ui.region("터미널")[3];
    ui.click("separator", "터미널 높이");
    ui.press(Key::Up);
    assert!(ui.region("터미널")[3] > high);
    ui.press(Key::Down);
    assert!((ui.region("터미널")[3] - high).abs() < 0.5);
    drop(ui.sent());

    // Another session begins without it.
    ui.update(attached(1, "~/work", Session::default()));
    let sent = ui.sent();
    let of_a_shell = |command: &Command| matches!(command, Command::Ask(Ask::Terminal(_)));
    assert!(!sent.iter().any(of_a_shell), "{sent:?}");
    assert!(!ui.shows(WARNING));

    // A closed sheet asks for nothing either.
    ui.terminal();
    drop(ui.sent());
    ui.terminal();
    ui.update(attached(1, "~/work", Session::default()));
    let sent = ui.sent();
    assert!(!sent.iter().any(of_a_shell), "{sent:?}");

    // Under the page of the sessions, in a narrow window, it looks no further.
    let mut ui = Ui::new(SMALL);
    ui.terminal();
    let open = ui.asked_of_the_shell();
    ui.chord(Key::Command('b'), COMMAND);
    assert!(!ui.shows(WARNING));
    drop(ui.sent());
    ui.shell_shows(open, Ok(screen(1, &["$ "])));
    let sent = ui.sent();
    assert!(!sent.iter().any(of_a_shell), "{sent:?}");
}

#[test]
fn cp23_gui_state_of_the_terminal_is_not_told() {
    let mut ui = Ui::new(USUAL);
    ui.terminal();
    let open = ui.asked_of_the_shell();
    assert!(ui.shows("터미널을 여는 중입니다"));
    assert!(ui.shows(WARNING));
    // Where it comes from is not a line of its own: it is told of the sentence.
    assert!(!ui.shows(Screen::SOURCE.words()));
    let tree = ui.window.accessibility_json().to_string();
    assert!(tree.contains(Screen::SOURCE.words()), "{tree}");

    let shown = Screen {
        cursor: Some((0, 2)),
        ..screen(1, &["$ "])
    };
    ui.shell_shows(open.clone(), Ok(shown));
    assert_eq!(ui.sent(), [ask(look(1, 0))]);
    assert!(!ui.shows("여는 중"));

    // The wheel goes back by lines, and there is no caret there.
    let [x, y, ..] = ui.grid().rect;
    // As a host hands it over.
    let turn = WheelEvent::new(0.0, 3.0 * CELL.1).at(x + 1.0, y + 1.0);
    ui.window.wheel_event(turn);
    ui.settle();
    assert_eq!(ui.sent(), [ask(look(0, 3))]);
    let older = Screen {
        back: 3,
        cursor: Some((5, 5)),
        ..screen(1, &["older"])
    };
    ui.shell_shows(look(0, 3), Ok(older));
    assert!(ui.shows("3줄 위"), "{:?}", ui.texts());
    assert!(ui.shows("older"));
    ui.chord(
        Key::PageDown,
        Mods {
            shift: true,
            ..Mods::NONE
        },
    );
    assert_eq!(ui.sent(), [ask(look(0, 0))]);
    ui.shell_shows(look(0, 0), Ok(screen(2, &["news"])));
    assert!(!ui.shows("줄 위"));

    // What is pasted goes in as it is asked for, and too much is said.
    let paste = |ui: &mut Ui, text: &str| {
        ui.window.paste(text);
        ui.settle();
    };
    paste(&mut ui, &"x".repeat(70_000));
    assert!(ui.shows("붙여 넣기에는 너무 깁니다"));
    assert_eq!(typed(&ui.sent()), Vec::<&Command>::new());
    paste(&mut ui, "ls\n");
    assert_eq!(typed(&ui.sent()), [&ask(keys(0, "ls\r"))]);
    assert!(!ui.shows("너무 깁니다"));

    ui.click("button", "끝내기");
    ui.click("button", "끝내기");
    assert_eq!(ui.asked_of_the_shell(), TerminalAsk::Close);
    let ended = Screen {
        ended: Some(3),
        ..screen(3, &["$ exit"])
    };
    ui.shell_shows(look(1, 0), Ok(ended));
    assert!(ui.shows("끝남 · 3"), "{:?}", ui.texts());
    assert!(ui.shows("$ exit"));
    drop(ui.sent());
    ui.write("x");
    paste(&mut ui, "y");
    assert_eq!(ui.sent(), []);
    ui.click("button", "다시 열기");
    assert_eq!(ui.asked_of_the_shell(), open);
    assert!(ui.shows("터미널을 여는 중입니다"));
    ui.shell_shows(open.clone(), Ok(screen(4, &["$ ", "last line"])));
    assert_eq!(ui.sent(), [ask(look(4, 0))]);

    // The sentence stands above the last screen, and Enter opens it again.
    ui.shell_shows(look(4, 0), Err("터미널을 읽지 못했습니다"));
    assert!(ui.shows("! 터미널을 읽지 못했습니다"));
    assert!(ui.shows("last line"));
    ui.window.click_by_role("terminal", "터미널 화면");
    ui.settle();
    ui.press(Key::Enter);
    // The sentence takes lines of the grid, so the size is another one.
    let asked = ui.asked_of_the_shell();
    assert!(matches!(asked, TerminalAsk::Open { .. }), "{asked:?}");
}

/// Ending the shell also ends what runs in it, so it is asked about, and Enter agrees to nothing.
#[test]
fn cp12_gui_terminal_ends_a_shell_unasked() {
    const ASKS: &str = "실행 중인 프로그램도 끝납니다";
    let (mut ui, _) = running(USUAL, screen(1, &["$ "]));
    let tree = ui.window.accessibility_json().to_string();
    assert!(
        tree.contains("셸과 그 안에서 실행 중인 프로그램을 끝냅니다"),
        "{tree}"
    );

    // The upper end of the button is not that of the edge which resizes the sheet.
    let press_end = |ui: &mut Ui, down: f32| {
        let [x, y, width, _] = named(ui, "button", "끝내기").rect;
        let (x, y) = (x + width / 2.0, y + down);
        ui.window.pointer_move(x, y);
        ui.window.pointer_down(x, y);
        ui.window.pointer_up(x, y);
        ui.settle();
        assert!(ui.shows(ASKS));
    };
    // Where it is narrow, the question goes below and the sentence comes under the pointer.
    let (mut narrow, _) = running(SMALL, screen(1, &["$ "]));
    press_end(&mut narrow, theme::BUTTON / 2.0);
    narrow.seconds(3);
    assert!(!narrow.window.core_mut().has_visible_help());
    press_end(&mut ui, 2.5);
    ui.press(Key::Escape);

    // Enter and Esc keep the shell, and the agent goes on. The question resizes no shell.
    for key in [Key::Enter, Key::Escape] {
        ui.click("button", "끝내기");
        assert!(ui.shows(ASKS) && ui.shows(WARNING));
        ui.press(key.clone());
        assert!(!ui.shows(ASKS), "{key:?}");
        assert_eq!(ui.sent(), [], "{key:?}");
    }
    ui.click("button", "끝내기");
    ui.click("button", "취소");
    assert!(!ui.shows(ASKS));
    assert_eq!(ui.sent(), []);

    // A question that went out of sight is not there to be answered later.
    ui.click("button", "끝내기");
    ui.terminal();
    ui.terminal();
    let again = ui.asked_of_the_shell();
    assert!(matches!(again, TerminalAsk::Open { .. }), "{again:?}");
    ui.shell_shows(again, Ok(screen(1, &["$ "])));
    assert!(!ui.shows(ASKS));
    drop(ui.sent());

    ui.click("button", "끝내기");
    ui.click("button", "끝내기");
    assert_eq!(ui.sent(), [ask(TerminalAsk::Close)]);
}

/// One row at the top: the name, the sentence and the button. Where it is narrow the sentence wraps
/// and is all there.
#[test]
fn cp12_gui_sentence_of_the_terminal_is_cut_or_takes_the_room_of_the_shell() {
    for (size, most) in [(USUAL, theme::BAR), (SMALL, 2.0 * theme::BAR)] {
        let (ui, _) = running(size, screen(1, &["$ "]));
        let [left, top, width, _] = ui.region("터미널");
        let mut all = ui.window.elements().into_iter();
        let sentence = all.find(|element| element.text.as_deref() == Some(WARNING));
        let sentence = sentence.unwrap();
        let [x, y, w, h] = sentence.rect;
        assert!(x >= left && x + w <= left + width, "{size:?}: {x} {w}");
        assert!(!sentence.truncate, "{size:?}");
        let grid = ui.grid().rect[1];
        assert!(y >= top && y + h <= grid, "{size:?}: {y} {h} {grid}");
        assert!(grid - top <= most + 0.5, "{size:?}: {}", grid - top);
    }
}

/// How far down the sheet of the terminal is drawn, while it is built.
fn sheet_top(ui: &Ui) -> Option<i32> {
    let found = ui.window.elements().into_iter().find(|element| {
        element.role == "region" && element.accessible_name.as_deref() == Some("터미널")
    });
    found.map(|element| element.rect[1].round() as i32)
}

/// The middle of the edge that resizes the sheet.
fn edge(ui: &Ui) -> (f32, f32) {
    let found = ui.window.elements().into_iter().find(|element| {
        element.role == "separator" && element.accessible_name.as_deref() == Some("터미널 높이")
    });
    let [x, y, width, height] = found.unwrap().rect;
    (x + width / 2.0, y + height / 2.0)
}

/// Takes the edge of the sheet this far down.
fn drag(ui: &mut Ui, down: f32) {
    let (x, y) = edge(ui);
    ui.window.pointer_move(x, y);
    ui.window.pointer_down(x, y);
    ui.window.pointer_move(x, y + down);
    ui.window.pointer_up(x, y + down);
}

/// The sheet comes from below, opaque, and only it moves. The conversation above has its final
/// place from the first frame: at its end it stays there, and scrolled up it keeps what is at its
/// top. From the keyboard, and for who asks for less motion, the sheet is there at once.
#[test]
fn cp12_gui_conversation_jumps_when_the_sheet_of_the_terminal_moves() {
    for (scrolled, reduced) in [(false, false), (true, false), (false, true)] {
        let mut ui = Ui::after(USUAL, fixtures::long_session(12));
        ui.window.set_system_reduced_motion(reduced);
        if scrolled {
            ui.press(Key::PageUp);
        }
        for what in [
            "open",
            "higher",
            "lower",
            "close",
            "open by key",
            "close by key",
        ] {
            let case = format!("{what}, scrolled: {scrolled}, reduced: {reduced}");
            let before = conversation(&ui);
            let mut places = vec![sheet_top(&ui)];
            match what {
                "open" | "close" => ui.window.click_by_role("button", "터미널"),
                "higher" => drag(&mut ui, -80.0),
                "lower" => drag(&mut ui, 80.0),
                _ => ui.window.key(KeyEvent {
                    key: Key::Command('t'),
                    mods: SHIFTED,
                }),
            }
            ui.window.frame(FRAME);
            let first = conversation(&ui);
            for _ in 0..40 {
                places.push(sheet_top(&ui));
                assert!(
                    sheets(&ui).iter().all(|(_, opacity)| *opacity == 100),
                    "{case}: the sheet lets through"
                );
                ui.window.frame(FRAME);
                assert_eq!(conversation(&ui), first, "{case}");
            }
            ui.settle();
            places.push(sheet_top(&ui));
            places.dedup();
            // Where it was and where it is to be, and with a move also places between.
            let at_once = reduced || matches!(what, "higher" | "lower") || what.ends_with("key");
            assert_eq!(places.len() <= 2, at_once, "{case}: {places:?}");

            let same = |a: i32, b: i32| (a - b).abs() <= 1;
            if scrolled {
                // The first two of what is seen are the list and the input.
                let ((words, was), (now, is)) = (&before[2], &first[2]);
                assert!(
                    words == now && same(was[1], is[1]),
                    "{case}: {before:?} {first:?}"
                );
            } else {
                let end = |seen: &[(String, [i32; 4])]| {
                    let [_, y, _, height] = seen.last().unwrap().1;
                    seen[0].1[1] + seen[0].1[3] - (y + height)
                };
                assert!(
                    same(end(&before), end(&first)),
                    "{case}: {before:?} {first:?}"
                );
            }
        }
    }
}

/// The card lies over the window. At the smallest window and with the sheet as high as it goes,
/// its answers are pressed and not what is under them, also when it was put down.
#[test]
fn cp13_gui_sheet_of_the_terminal_covers_an_approval() {
    let (mut ui, _) = running(SMALL, screen(1, &["$ "]));
    drag(&mut ui, -1000.0);
    ui.settle();
    drop(ui.sent());
    let [(push, _), ..] = fixtures::questions();
    ui.asks(&push);
    ui.seconds(3);
    // As the pointer presses: what lies on top gets it.
    let press = |ui: &mut Ui, name: &str| {
        let found = ui.window.elements().into_iter().find(|element| {
            element.role == "button" && element.accessible_name.as_deref() == Some(name)
        });
        let [x, y, width, height] = found.unwrap().rect;
        let (x, y) = (x + width / 2.0, y + height / 2.0);
        assert!(y < SMALL.1, "{name}: {y}");
        ui.window.pointer_move(x, y);
        ui.window.pointer_down(x, y);
        ui.window.pointer_up(x, y);
        ui.settle();
    };
    press(&mut ui, "나중에");
    assert!(!ui.is_asking());
    press(&mut ui, "승인 보기");
    assert!(ui.is_asking());
    ui.seconds(3);
    press(&mut ui, "거부");
    let no = Command::Answer {
        id: push.id,
        unknown: push.unknown,
        answer: Answer::Deny,
    };
    assert!(ui.sent().contains(&no));
}

/// The sheet gives way to what else needs the height, down to its head and three rows. A window
/// that has less left shows none and says why.
#[test]
fn cp12_gui_terminal_leaves_nothing_of_the_conversation() {
    let is_open = |ui: &Ui| !ui.names("terminal").is_empty();
    let has_room = |ui: &Ui| {
        let talk = keyed(ui, "transcript").unwrap().rect[3];
        let rows = ui.grid().rect[3] / CELL.1;
        assert!(talk >= theme::TALK && rows >= 3.0, "{talk} {rows}");
    };
    let write = |ui: &mut Ui, lines: usize| {
        ui.window.click_by_role("textbox", "메시지");
        ui.write("한 줄");
        let shift = Mods {
            shift: true,
            ..Mods::NONE
        };
        for _ in 1..lines {
            ui.chord(Key::Enter, shift);
        }
    };
    // An approval that was put down has a row of its own at the bottom. With words in the input it
    // comes like that.
    let put_down = |ui: &mut Ui| {
        let [(push, _), ..] = fixtures::questions();
        ui.asks(&push);
        ui.seconds(3);
        if ui.is_asking() {
            ui.click("button", "나중에");
        }
        assert!(!ui.names("button").contains(&"나중에".into()) && ui.shows("승인 보기"));
    };
    let gives_way = |ui: &Ui, field: &str| {
        let low = "터미널을 열 자리가 없습니다. 창을 높이세요";
        assert!(!is_open(ui) && ui.shows(low), "{:?}", ui.texts());
        assert!(named(ui, "textbox", field).focused);
    };

    // As high as it goes.
    let mut ui = Ui::after(SMALL, fixtures::long_session(3));
    ui.terminal();
    drag(&mut ui, -1000.0);
    ui.settle();
    has_room(&ui);
    let before = ui.grid().rect[3];
    put_down(&mut ui);
    has_room(&ui);
    assert!(ui.grid().rect[3] < before);
    write(&mut ui, 2);
    has_room(&ui);
    // The keyboard stays where it is.
    ui.chord(Key::Command('f'), COMMAND);
    gives_way(&ui, "대화에서 찾기");

    // It does not open either, not even for one frame.
    let mut ui = Ui::after(SMALL, fixtures::long_session(3));
    put_down(&mut ui);
    write(&mut ui, 6);
    ui.window.key(KeyEvent {
        key: Key::Command('t'),
        mods: SHIFTED,
    });
    for _ in 0..3 {
        ui.frame(PresentedOutcome::Presented(None));
        assert_eq!(sheets(&ui), []);
    }
    ui.settle();
    gives_way(&ui, "메시지");
    assert_eq!(ui.sent(), []);

    // But not in a sheet that is gone. What was meant for the shell does not go to the model either.
    let mut ui = Ui::after(SMALL, fixtures::long_session(3));
    write(&mut ui, 4);
    ui.terminal();
    has_room(&ui);
    let open = ui.asked_of_the_shell();
    ui.shell_shows(open, Ok(screen(1, &["$ "])));
    let letters = |ui: &mut Ui, text: &str| {
        for letter in text.chars() {
            let key = Key::Text(letter.to_string());
            let mods = Mods::NONE;
            ui.window.key(KeyEvent { key, mods });
            ui.shortly();
        }
    };
    letters(&mut ui, "l");
    assert_eq!(typed(&ui.sent()), [&ask(keys(0, "l"))]);
    let [(push, _), ..] = fixtures::questions();
    ui.asks(&push);
    letters(&mut ui, "s ~/secret-word");
    // Elsewhere Esc stops the agent, and Tab gives the keyboard to something.
    for key in [Key::Enter, Key::Escape, Key::Tab, Key::Enter] {
        let mods = Mods::NONE;
        ui.window.key(KeyEvent { key, mods });
        ui.shortly();
    }
    let gone = "터미널을 둘 자리가 없어 닫았습니다. 이어서 친 키는 버립니다. 창을 높이세요";
    assert!(!is_open(&ui) && ui.shows(gone), "{:?}", ui.texts());
    let focused = |ui: &Ui| ui.window.elements().iter().any(|element| element.focused);
    assert!(!focused(&ui));
    // Nor after a pause. Whoever goes on as at the shell, with Tab for a name, opens no session.
    for first in [Key::Text("w".into()), Key::Tab] {
        ui.seconds(3);
        let word = "ord".chars().map(|letter| Key::Text(letter.into()));
        let keys = [first, Key::Tab].into_iter().chain(word);
        for key in keys.chain([Key::Enter, Key::Tab, Key::Tab, Key::Enter]) {
            let mods = Mods::NONE;
            ui.window.key(KeyEvent { key, mods });
            ui.shortly();
        }
        ui.settle();
        assert_eq!(ui.sent(), []);
        assert!(!ui.is_asking() && ui.shows("승인 보기"), "{:?}", ui.texts());
    }

    // The sheet can also go while a card covers it. After the answer nothing has the keyboard.
    let mut ui = Ui::after(SMALL, fixtures::long_session(3));
    ui.terminal();
    let open = ui.asked_of_the_shell();
    ui.shell_shows(open, Ok(screen(1, &["$ "])));
    ui.asks(&push);
    ui.window.set_viewport((SMALL.0, SMALL.1 - 200.0), 1.0);
    ui.seconds(3);
    assert!(ui.is_asking() && !is_open(&ui));
    drop(ui.sent());
    ui.window.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    ui.shortly();
    assert_eq!(ui.sent(), [answer(&push, Answer::Deny)]);
    let ended = Approval::Ended {
        id: push.id,
        ending: Ending::Refused,
    };
    ui.updates.try_send(Some(Update::Approval(ended))).unwrap();
    ui.shortly();
    // The panels ask anew once a question is over.
    drop(ui.sent());
    for key in [Key::Tab, Key::Enter, Key::Escape, Key::Tab, Key::Enter] {
        let mods = Mods::NONE;
        ui.window.key(KeyEvent { key, mods });
        ui.shortly();
        assert_eq!(ui.sent(), []);
        assert!(!focused(&ui) && !ui.is_asking(), "{:?}", ui.texts());
    }
    // A press of the pointer says where the next key goes, without a pause.
    letters(&mut ui, "x");
    ui.click_waits("textbox", "메시지");
    letters(&mut ui, "글");
    assert_eq!(ui.window.state.draft(), "글");
}

/// Each sign that the font lacks is a piece of its own, and an empty row has none.
#[test]
fn cp12_gui_copied_rows_of_the_terminal_are_not_what_is_shown() {
    let rows = vec![
        vec![run("ls "), wide("한글")],
        vec![run("two ❯ end")],
        vec![],
        vec![run("last")],
    ];
    let shown = Screen {
        rows,
        ..screen(1, &[])
    };
    let (mut ui, _) = running(USUAL, shown);
    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    let [left, top, ..] = ui.grid().rect;
    let (from, to) = ((left + 1.0, top + 1.0), (left + 200.0, top + 3.5 * CELL.1));
    ui.window.pointer_move(from.0, from.1);
    ui.window.pointer_down(from.0, from.1);
    ui.window.pointer_move(to.0, to.1);
    ui.window.pointer_up(to.0, to.1);
    ui.settle();
    if cfg!(target_os = "macos") {
        ui.chord(Key::Command('c'), COMMAND);
    } else {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::NONE
        };
        ui.chord(Key::Insert, ctrl);
    }
    let copied = clipboard.text().unwrap();
    assert_eq!(copied.as_str(), "ls 한글\ntwo ❯ end\n\nlast");
    assert_eq!(typed(&ui.sent()), Vec::<&Command>::new());
}

/// The width and height of what has a key in `view`.
fn drawn(view: fn(&(), &mut Cx<()>) -> El) -> BTreeMap<String, (f32, f32)> {
    let size = (2000.0, 100.0);
    let spec = AppSpec {
        fonts: FONTS,
        families: FAMILIES,
        ..AppSpec::without_init("font", size, view)
    };
    let mut window = spec
        .with_state(())
        .headless_runtime(size, Env::new(false, 1.0));
    window.frame(FRAME);
    let elements = window.elements().into_iter();
    let sizes = elements.filter_map(|element| {
        let [_, _, width, height] = element.rect;
        Some((element.key?.to_string(), (width, height)))
    });
    sizes.collect()
}

/// Outside of a grid a Hangul syllable has its own width, in code and in a name within a sentence.
#[test]
fn cp12_gui_hangul_in_code_falls_apart_into_letters() {
    fn view(_: &(), _: &mut Cx<()>) -> El {
        let code = |key: &'static str, words: &str| {
            let words = kit::tag(words, theme::CODE, Color::BLACK);
            words.nowrap().key(key)
        };
        let named = kit::foreign("\"검토자\"", theme::CODE, Color::BLACK);
        col()
            .items_start()
            .child(code("latin", "let x"))
            .child(code("hangul", "검토자"))
            .child(code("mixed", "x검토자x 한"))
            .child(named.nowrap().key("name"))
    }
    let sizes = drawn(view);
    let of = |key: &str| sizes[key].0 / theme::CODE.size;
    let word = 3.0 * 0.892;
    for (key, width) in [
        ("latin", 5.0 * 0.528),
        ("hangul", word),
        ("mixed", word + 3.0 * 0.528 + 0.892),
        ("name", word),
    ] {
        assert!((of(key) - width).abs() < 0.08, "{key}: {} {width}", of(key));
    }
}

/// Each row is placed by cells, so the font has to draw each of its signs that wide.
#[test]
fn cp23_gui_sign_of_the_terminal_is_wider_than_its_cells() {
    fn view(_: &(), _: &mut Cx<()>) -> El {
        let line = |key: &'static str, signs: String| {
            let text = rich(signs, Vec::new()).key(key).font(theme::TERMINAL);
            text.nowrap()
        };
        col()
            .items_start()
            .child(line("latin", "x|0─█é".repeat(20)))
            .child(line("hangul", "가힣ㄱㆎ！～".repeat(20)))
    }
    let sizes = drawn(view);
    for (key, cells) in [("latin", 120.0), ("hangul", 240.0)] {
        let (width, height) = sizes[key];
        assert!((width - cells * CELL.0).abs() < 1.0, "{key} {width}");
        assert!((height - CELL.1).abs() < 0.5, "{key} {height}");
    }
}

#[test]
fn cp23_gui_colour_of_the_terminal_is_hard_to_read_or_one_of_an_approval() {
    for dark in [false, true] {
        let k = theme::build(&KitEnv::new(dark));
        let solid = k.bg.critical_solid;
        let asks = [
            k.fg.warning,
            k.bg.warning_weak,
            k.bg.critical_weak,
            solid.rest,
            solid.hover,
            solid.pressed,
        ];
        // The block where the keys go, on the paper of the sheet.
        let block = over(k.fg.neutral.alpha(theme::CARET), k.bg.default.rest);
        let seen = pages::contrast(block, k.bg.default.rest);
        assert!(seen >= 3.0, "dark {dark} caret: {seen}");
        for (at, ink) in k.term.into_iter().enumerate() {
            let read = pages::contrast(ink, k.bg.default.rest);
            assert!(read >= 4.5, "dark {dark} {}: {read}", at + 1);
            assert!(!asks.contains(&ink), "dark {dark} {}", at + 1);
        }
    }
}

/// The paper of a run takes its colour from the same table, and inverse swaps the two.
#[test]
fn cp23_gui_inverse_run_of_the_terminal_cannot_be_read() {
    let painted = Run {
        style: INVERSE,
        ..run("x")
    };
    let shown = Screen {
        rows: vec![vec![painted]],
        ..screen(1, &[])
    };
    let (ui, _) = running(USUAL, shown);
    let mut elements = ui.window.elements().into_iter();
    let x = elements.find(|element| element.text.as_deref() == Some("x"));
    let k = theme::build(&KitEnv::new(false));
    assert_eq!(x.unwrap().fill, k.fg.neutral);
}

/// The window may come to a key long after it was pressed, and by then a no would count.
#[test]
fn cp13_gui_key_for_the_terminal_that_waited_answers_an_approval() {
    let [(push, _), ..] = fixtures::questions();
    let (mut ui, _) = running(USUAL, screen(1, &["$ "]));
    ui.asks(&push);
    ui.seconds(4);
    drop(ui.sent());
    let press = |ui: &mut Ui, key: Key, ago: Duration| {
        let mods = Mods::NONE;
        ui.window.key(KeyEvent { key, mods });
        ui.pressed(ago);
        ui.shortly();
        ui.sent()
    };
    press(&mut ui, Key::Text("l".into()), Duration::from_secs(10));
    // "거부" has the keyboard.
    let early = Duration::from_secs(4) - push.hold / 2;
    assert_eq!(press(&mut ui, Key::Enter, early), []);
    let no = Command::Answer {
        id: push.id.clone(),
        unknown: push.unknown,
        answer: Answer::Deny,
    };
    assert_eq!(press(&mut ui, Key::Enter, Duration::ZERO), [no]);
}

#[test]
fn cp13_key_for_the_terminal_answers_an_approval() {
    let [(push, _), (host, _), ..] = fixtures::questions();
    let (mut ui, _) = running(USUAL, screen(1, &["$ "]));
    ui.write("l");
    assert_eq!(ui.sent(), [ask(keys(0, "l"))]);
    let shown = Screen {
        typed: 1,
        ..screen(1, &["$ l"])
    };
    ui.shell_shows(keys(0, "l"), Ok(shown));
    assert_eq!(ui.sent(), []);

    // The card comes under the fingers, and "거부" has the keyboard.
    let hammer = |ui: &mut Ui| {
        for key in [
            Key::Enter,
            Key::Text(" ".into()),
            Key::Tab,
            Key::Enter,
            Key::Escape,
        ] {
            let mods = Mods::NONE;
            ui.window.key(KeyEvent { key, mods });
            ui.frame(PresentedOutcome::Presented(None));
        }
        ui.window.ime(Ime::Commit("가".into()));
        ui.window.paste("rm -rf .\n");
    };
    for question in [&push, &host] {
        ui.asks(question);
        assert!(ui.is_asking());
        hammer(&mut ui);
        assert!(ui.is_asking());
        assert_eq!(ui.sent(), []);
    }

    // Later too: whoever types on, or holds a key, answers nothing. The card says so.
    let quickly = |ui: &mut Ui, key: &Key| {
        ui.window.key(KeyEvent {
            key: key.clone(),
            mods: Mods::NONE,
        });
        ui.shortly();
    };
    for _ in 0..12 {
        for key in [Key::Enter, Key::Tab, Key::Enter, Key::Text(" ".into())] {
            quickly(&mut ui, &key);
        }
    }
    for _ in 0..40 {
        quickly(&mut ui, &Key::Enter);
    }
    assert_eq!(ui.sent(), []);
    assert!(ui.is_asking() && ui.shows(TYPED_ON), "{:?}", ui.texts());
    // Tab has not left it at another answer.
    let mut elements = ui.window.elements().into_iter();
    let focused = elements.find(|element| element.focused).unwrap();
    assert_eq!(focused.accessible_name.as_deref(), Some("거부"));

    // After a pause Tab goes to the other answers, and the key that comes at once is dropped still.
    ui.seconds(3);
    ui.write("a");
    ui.window.paste("b");
    ui.settle();
    for key in [Key::Tab, Key::Enter, Key::Tab, Key::Text(" ".into())] {
        quickly(&mut ui, &key);
    }
    assert_eq!(ui.sent(), []);
    assert!(ui.is_asking());

    // A press of the pointer is meant for the card, and then the keys are the shell's again.
    ui.click("button", "거부");
    let no = Command::Answer {
        id: host.id.clone(),
        unknown: host.unknown,
        answer: Answer::Deny,
    };
    assert_eq!(ui.sent(), [no]);
    ui.update(Update::Approval(Approval::Ended {
        id: host.id,
        ending: Ending::Refused,
    }));
    assert!(!ui.is_asking());
    ui.write("s");
    assert_eq!(typed(&ui.sent()), [&ask(keys(1, "s"))]);
}
