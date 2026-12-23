//! ratatui sends only the cells that differ from the last frame. Its releases up to 0.30.2 miss
//! some beside wide characters (ratatui #2804 and #2968). These tests draw through the real
//! backend into a terminal emulator and compare with a terminal that saw only the last frame.

use std::io::{self, Write};
use std::num::NonZeroU16;

use proptest::collection::vec;
use proptest::prelude::{Just, Strategy};
use proptest::test_runner::Config;
use proptest::{prop_assert_eq, prop_oneof, proptest};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::{Terminal, TerminalOptions, Viewport};

use crate::shared::text::paint;

const AREA: Rect = Rect::new(0, 0, 12, 2);

struct Emulator(vt100::Parser);

impl Write for Emulator {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.process(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Texts with the column where each starts, on two rows.
type Screen = Vec<(u16, u16, String, Style)>;

fn size(cells: u16) -> NonZeroU16 {
    NonZeroU16::new(cells).unwrap()
}

/// What a terminal shows after these frames: text, colours and all.
fn shown_after(frames: &[Screen]) -> Vec<(String, vt100::Color, bool)> {
    let mut emulator = Emulator(vt100::Parser::new(size(AREA.height), size(AREA.width), 0));
    let viewport = Viewport::Fixed(AREA);
    let backend = CrosstermBackend::new(&mut emulator);
    let mut terminal = Terminal::with_options(backend, TerminalOptions { viewport }).unwrap();
    for screen in frames {
        terminal
            .draw(|frame| {
                for (x, y, text, style) in screen {
                    let place = Rect::new(*x, *y, AREA.width - x, 1);
                    paint(frame.buffer_mut(), place, text, *style);
                }
            })
            .unwrap();
    }
    drop(terminal);
    let screen = emulator.0.screen();
    let cell = |row, column| {
        let cell = screen.cell(row, column).unwrap();
        // An empty cell and a space look the same.
        let text = Some(cell.contents()).filter(|text| !text.is_empty());
        (
            text.unwrap_or(" ").to_owned(),
            cell.bgcolor(),
            cell.is_wide_continuation(),
        )
    };
    (0..AREA.height)
        .flat_map(|row| (0..AREA.width).map(move |column| cell(row, column)))
        .collect()
}

fn screen() -> impl Strategy<Value = Screen> {
    let style = prop_oneof![Just(Style::new()), Just(Style::new().bg(Color::Blue))];
    let text = vec(
        prop_oneof!["[가-힣]", "[a-c ]", Just("ᄒ\u{1161}ᆫ".to_owned())],
        0..8,
    );
    let text = (
        0..12_u16,
        0..2_u16,
        text.prop_map(|parts| parts.concat()),
        style,
    );
    vec(text, 0..4)
}

proptest! {
    #![proptest_config(Config { cases: 2000, failure_persistence: None, ..Config::default() })]

    #[test]
    fn cp12_wide_character_leaves_something_behind(frames in vec(screen(), 1..4)) {
        let last = std::slice::from_ref(frames.last().unwrap());
        prop_assert_eq!(shown_after(&frames), shown_after(last));
    }
}
