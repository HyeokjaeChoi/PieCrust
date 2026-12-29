//! The colours of code, in the diff and in the answers. These look at colours, as it is what they
//! are about.

use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};
use std::{panic, thread};

use crossterm::event::KeyCode;
use piecrust_client::{Ask, Found, Update};
use piecrust_colour::{Colourer, DiffLine, Diffed};
use piecrust_core::Block;
use piecrust_testkit::{CountingAllocator, fixtures};
use ratatui::style::{Color, Modifier};

use super::{NONE, Ui};
use crate::app::restore_on_panic;

/// The colour of the first cell of `words` in the last row that has them, and whether it is dim.
fn colour(ui: &Ui, words: &str) -> (Color, bool) {
    let (row, column) = ui.find(words).unwrap();
    let place = (column.try_into().unwrap(), row.try_into().unwrap());
    let cell = &ui.terminal.backend().buffer()[place];
    (cell.fg, cell.modifier.contains(Modifier::DIM))
}

const KEYWORD: (Color, bool) = (Color::Magenta, false);
const LITERAL: (Color, bool) = (Color::Cyan, false);
const COMMENT: (Color, bool) = (Color::Reset, true);
const PLAIN: (Color, bool) = (Color::Reset, false);

fn diff(diff: &str) -> Ui {
    let mut ui = Ui::new(80, 24);
    ui.ctrl('t');
    let changes = fixtures::changes(diff);
    ui.update(Update::Found(Ask::Changes, Found::Changes(Ok(changes))));
    ui
}

#[test]
fn cp12_code_in_a_diff_of_the_tui_has_no_colours_or_takes_those_of_the_signs() {
    let ui = diff(
        "diff --git a/a.rs b/a.rs\nindex 1111111..2222222 100644\n--- a/a.rs\n+++ b/a.rs\n\
         @@ -1,3 +1,3 @@\n let kept = 1; // why\n-let gone = \"old\";\n+let come = total;\n",
    );
    for line in ["let kept", "let gone", "let come"] {
        assert_eq!(colour(&ui, line), KEYWORD, "{line}: {}", ui.screen());
    }
    assert_eq!(colour(&ui, "1; //"), LITERAL);
    assert_eq!(colour(&ui, "// why"), COMMENT);
    assert_eq!(colour(&ui, "\"old\""), LITERAL);
    assert_eq!(colour(&ui, "total"), PLAIN);
    assert_eq!(colour(&ui, "- let gone").0, Color::Red);
    assert_eq!(colour(&ui, "+ let come").0, Color::Green);
}

#[test]
fn cp12_colours_of_a_diff_of_the_tui_stay_where_the_text_was_before_it_moved() {
    let long = format!("{}let a = 1;", "x + ".repeat(30));
    let mut ui = diff(&format!(
        "diff --git a/a.rs b/a.rs\n@@ -0,0 +1,2 @@\n+// 한글 주석 let\n+{long}\n"
    ));
    assert_eq!(colour(&ui, "// 한글"), COMMENT, "{}", ui.screen());
    for _ in 0..5 {
        ui.key(KeyCode::Right, NONE);
    }
    assert_eq!(colour(&ui, "let a"), KEYWORD, "{}", ui.screen());
    assert_eq!(colour(&ui, "x + "), PLAIN);
}

fn answer(text: &str) -> Ui {
    let mut events = fixtures::prompt("보여 줘");
    events.extend(fixtures::message(&[Block::Answer(text.into())]));
    Ui::after(80, 24, events)
}

#[test]
fn cp12_fenced_code_of_an_answer_has_no_colours_or_its_text_moves() {
    let code = "  let name = \"값\"; // 설명\n";
    let ui = answer(&format!("let it be\n```rust\n{code}```\nreturn home"));
    assert_eq!(colour(&ui, "let name"), KEYWORD, "{}", ui.screen());
    assert_eq!(colour(&ui, "\""), LITERAL);
    assert_eq!(colour(&ui, "// "), COMMENT);
    // Words outside of the fences are no code.
    assert_eq!(colour(&ui, "let it"), PLAIN);
    assert_eq!(colour(&ui, "return"), PLAIN);
    // The same text without a language is shown cell for cell the same way.
    let plain = answer(&format!("let it be\n```text\n{code}```\nreturn home"));
    assert_eq!(colour(&plain, "let name"), PLAIN);
    let moved = plain.screen().replace("```text", "```rust");
    assert_eq!(ui.screen(), moved);
}

#[test]
fn cp12_fence_that_is_still_open_gets_colours_that_change_while_it_grows() {
    let ui = answer("```rust\nlet a = 1;\n");
    assert_eq!(colour(&ui, "let a"), PLAIN, "{}", ui.screen());
    let closed = answer("~~~ py\nimport os\n```\nstill = 1\n~~~\n");
    assert_eq!(colour(&closed, "import"), KEYWORD, "{}", closed.screen());
    // The other fence does not end it.
    assert_eq!(colour(&closed, "1"), LITERAL);
}

/// The largest diff that the session process sends, all of it code. What one thread beside the
/// screen does for it, and what stays in memory.
#[test]
fn budget_colours_of_the_largest_diff_take_too_long_or_fill_memory() {
    const LARGEST: usize = 1 << 20;
    let line = |at: usize| format!("    let value{at} = compute(\"text\", {at}) + 42; // note");
    let files: Vec<Vec<String>> = (0..8)
        .map(|_| {
            let mut bytes = 0;
            let lines = (0..).map(line);
            lines
                .take_while(|line| {
                    bytes += line.len() + 2;
                    bytes <= LARGEST / 8
                })
                .collect()
        })
        .collect();
    let before = CountingAllocator::live();
    let start = Instant::now();
    let (mut diffed, colourer) = (Diffed::default(), Colourer::default());
    for (at, lines) in files.iter().enumerate() {
        let hunk = (1..).zip(lines).map(|(new, text)| DiffLine {
            sign: '+',
            old: 0,
            new,
            text,
        });
        diffed.file(at, "a.rs", [hunk]);
    }
    let mut spans = 0;
    for (at, lines) in files.iter().enumerate() {
        for (number, text) in (1..).zip(lines) {
            spans += diffed
                .line(&colourer, (at, true, number), text)
                .unwrap()
                .len();
        }
    }
    let took = start.elapsed();
    let live = CountingAllocator::live() - before;
    println!("{spans} spans in {took:?}, {live} bytes live");
    // A keyword, a string, two numbers and a comment in each line.
    assert_eq!(spans, 5 * files.iter().map(Vec::len).sum::<usize>());
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert!(live < 16 << 20, "{live} bytes are live");
}

/// Unexpected panics on the colour thread (outside lexing) or elsewhere still stop the terminal UI.
#[test]
fn cp10_lexer_that_gives_up_ends_the_terminal_ui() {
    let (sender, messages) = sync_channel(2);
    restore_on_panic(sender);
    let panics = |name: &str| {
        let thread = thread::Builder::new().name(name.into());
        let caught = || panic::catch_unwind(|| panic!("unexpected panic")).is_err();
        assert!(thread.spawn(caught).unwrap().join().unwrap());
        messages.try_recv().is_ok()
    };
    let of_colours = panics(piecrust_colour::THREAD);
    let of_another = panics("another");
    drop(panic::take_hook());
    assert!(
        of_colours,
        "an unexpected panic on the colour thread goes unheard"
    );
    assert!(of_another, "a panic elsewhere goes unheard");
}

#[test]
fn cp12_restyle_rejects_invalid_or_mid_utf8_ranges_without_underflow() {
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use ratatui::style::Style;

    use crate::shared::text::restyle;

    let area = Rect::new(0, 0, 20, 1);
    let mut buffer = Buffer::empty(area);
    let text = "let 값 = 1;";
    let style = Style::default().fg(Color::Magenta);
    let (hi, lo) = (5, 3);
    for bad in [hi..lo, 4..6, 6..10] {
        restyle(&mut buffer, area, text, 0..text.len(), bad, style);
    }
    // Mid-UTF-8 shown.start and out-of-bounds shown.end must also never panic or underflow.
    restyle(&mut buffer, area, text, 5..text.len(), 0..text.len(), style);
    restyle(&mut buffer, area, text, 0..99, 0..99, style);
    for x in 0..area.width {
        assert_eq!(buffer[(x, 0)].fg, Color::Reset);
    }
    // A valid span past shown.end clamps safely to the visible window.
    restyle(&mut buffer, area, text, 0..text.len(), 0..99, style);
    assert_eq!(buffer[(0, 0)].fg, Color::Magenta);
}
