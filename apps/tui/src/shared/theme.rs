//! Every colour, sign and distance. Only the 16 colours that a terminal theme defines, and
//! never a meaning that the words do not give as well.

use ratatui::style::{Color, Modifier, Style};

pub(crate) const PLAIN: Style = Style::new();
pub(crate) const QUIET: Style = Style::new().add_modifier(Modifier::DIM);
pub(crate) const STRONG: Style = Style::new().add_modifier(Modifier::BOLD);
/// A key in a hint, and what is picked.
pub(crate) const ACCENT: Style = Style::new().fg(Color::Cyan);
pub(crate) const USER: Style = STRONG;
pub(crate) const BUSY: Style = Style::new().fg(Color::Yellow);
pub(crate) const GOOD: Style = Style::new().fg(Color::Green);
pub(crate) const BAD: Style = Style::new().fg(Color::Red);
pub(crate) const ADDED: Style = GOOD;
pub(crate) const REMOVED: Style = BAD;
pub(crate) const HUNK: Style = ACCENT;

/// Before a prompt, in the transcript and in the input.
pub(crate) const PROMPT: &str = "›";
/// Beside what a tool printed or the model thought.
pub(crate) const QUOTE: &str = "│";
/// Beside the picked item.
pub(crate) const PICKED: &str = "▌";
pub(crate) const RULE: &str = "─";
pub(crate) const ELLIPSIS: &str = "…";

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
