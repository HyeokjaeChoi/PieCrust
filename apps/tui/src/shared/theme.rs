//! Every colour, sign and distance. Only the 16 colours that a terminal theme defines, on short
//! words and signs, and never a meaning that the words do not give as well.
//!
//! The first [`INDENT`] columns belong to PieCrust: text from the session starts behind them, so
//! it cannot pass for a mark of ours.

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier, Style};

pub(crate) const PLAIN: Style = Style::new();
pub(crate) const QUIET: Style = Style::new().add_modifier(Modifier::DIM);
pub(crate) const STRONG: Style = Style::new().add_modifier(Modifier::BOLD);
/// A key in a hint, and what is picked.
pub(crate) const ACCENT: Style = Style::new().fg(Color::Cyan);
pub(crate) const USER: Style = STRONG;
/// Words that were looked for.
pub(crate) const FOUND: Style = Style::new()
    .add_modifier(Modifier::BOLD)
    .add_modifier(Modifier::UNDERLINED);
/// Not yellow: that is hard to read on the white of many light themes.
pub(crate) const BUSY: Style = STRONG;
pub(crate) const GOOD: Style = Style::new().fg(Color::Green);
pub(crate) const BAD: Style = Style::new().fg(Color::Red).add_modifier(Modifier::BOLD);
/// Only the sign of a changed line.
pub(crate) const ADDED: Style = GOOD;
pub(crate) const REMOVED: Style = BAD;
pub(crate) const HUNK: Style = ACCENT;
/// The line of the diff that the keys are about.
pub(crate) const CURSOR: Style = Style::new().add_modifier(Modifier::UNDERLINED);

/// What PieCrust itself says in the conversation. It starts in the first column, where nothing
/// from the session can be.
pub(crate) const OURS: Style = Style::new().add_modifier(Modifier::REVERSED);
/// An approval. Nothing else fills a whole row like this.
pub(crate) const BAND: Style = Style::new()
    .add_modifier(Modifier::REVERSED)
    .add_modifier(Modifier::BOLD);
pub(crate) const OURS_LABEL: &str = " PieCrust 알림 ";
pub(crate) const OURS_BESIDE: &str = " ";

/// Before a prompt, in the transcript and in the input.
pub(crate) const PROMPT: &str = "▸";
/// Beside what a tool printed or the model thought.
pub(crate) const QUOTE: &str = "│";
/// Beside the picked item.
pub(crate) const PICKED: &str = "▌";
pub(crate) const RULE: &str = "─";
pub(crate) const ELLIPSIS: &str = "…";

/// Text wider than this is hard to read.
pub(crate) const TEXT_WIDTH: u16 = 100;
/// A lower screen shows the conversation without a header.
pub(crate) const HEADER_FROM: u16 = 16;
/// A narrower screen shows a diff without line numbers, and puts a value below its name.
pub(crate) const NUMBERS_FROM: u16 = 60;

/// A screen this wide shows the changed files beside the lines, in so many columns, if there are
/// more than a few.
pub(crate) const FILES_FROM: u16 = 120;
pub(crate) const FILES: u16 = 30;
pub(crate) const FEW_FILES: usize = 8;

/// Columns left of the text of an item, and of a quote.
pub(crate) const INDENT: u16 = 2;
pub(crate) const QUOTE_INDENT: u16 = 4;
/// Columns between two hints.
pub(crate) const HINT_GAP: u16 = 2;

/// Rows of output or thought that a folded item shows.
pub(crate) const FOLDED_OUTPUT: usize = 5;
pub(crate) const FOLDED_THOUGHT: usize = 3;
/// The input takes at most one row in this many.
pub(crate) const INPUT_SHARE: u16 = 3;
/// Slash commands on the screen at once, and columns for their names.
pub(crate) const COMMANDS: usize = 8;
pub(crate) const COMMAND: u16 = 16;

/// For `NO_COLOR`. Bold, dim and reversed stay. crossterm has a switch of its own, but that one
/// also ends those three whenever a colour changes.
pub(crate) fn without_colour(buffer: &mut Buffer) {
    for cell in &mut buffer.content {
        (cell.fg, cell.bg) = (Color::Reset, Color::Reset);
    }
}
