//! Every colour, sign and distance. Only the 16 colours that a terminal theme defines, on short
//! words and signs, and never a meaning that the words do not give as well. If the user chose
//! light or dark, [`of`] paints those over with colours of its own.
//!
//! The first [`INDENT`] columns belong to PieCrust: text from the session starts behind them, so
//! it cannot pass for a mark of ours.

use piecrust_client::Theme;
use piecrust_colour::Ink;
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
/// Code. Neither green nor red, which say what was added and removed.
pub(crate) const fn code(ink: Ink) -> Style {
    match ink {
        Ink::Keyword => Style::new().fg(Color::Magenta),
        Ink::Literal => ACCENT,
        Ink::Comment => QUIET,
    }
}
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

/// Of the 256 colours of a terminal, those above the first 16, which every theme of a terminal
/// leaves alone.
struct Palette {
    ground: u8,
    text: u8,
    quiet: u8,
    accent: u8,
    good: u8,
    bad: u8,
    /// Keywords of code.
    keyword: u8,
}

const LIGHT: Palette = Palette {
    ground: 231,
    text: 234,
    quiet: 241,
    accent: 24,
    good: 22,
    bad: 124,
    keyword: 61,
};
const DARK: Palette = Palette {
    ground: 234,
    text: 253,
    quiet: 246,
    accent: 80,
    good: 114,
    bad: 210,
    keyword: 146,
};

/// Paints every cell in the colours of the theme that the user chose. Dim becomes a colour, as
/// terminals dim it too far on a light ground.
pub(crate) fn of(buffer: &mut Buffer, theme: Theme) {
    let palette = match theme {
        Theme::System => return,
        Theme::Light => LIGHT,
        Theme::Dark => DARK,
    };
    for cell in &mut buffer.content {
        let dim = cell.modifier.contains(Modifier::DIM);
        cell.modifier.remove(Modifier::DIM);
        let colour = match cell.fg {
            Color::Cyan => palette.accent,
            Color::Green => palette.good,
            Color::Red => palette.bad,
            Color::Magenta => palette.keyword,
            _ if dim => palette.quiet,
            _ => palette.text,
        };
        (cell.fg, cell.bg) = (Color::Indexed(colour), Color::Indexed(palette.ground));
    }
}

#[cfg(test)]
mod tests {
    use ratatui::layout::Rect;

    use super::*;

    /// Of a colour of the cube or of the grays, as WCAG 2 weighs it.
    fn luminance(index: u8) -> f64 {
        let channels = match index {
            232.. => [8 + 10 * u32::from(index - 232); 3],
            _ => {
                let at = u32::from(index - 16);
                [at / 36, at / 6 % 6, at % 6].map(|step| if step == 0 { 0 } else { 55 + 40 * step })
            }
        };
        let linear = channels.map(|channel| {
            let part = f64::from(channel) / 255.0;
            if part <= 0.040_45 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
    }

    #[test]
    fn cp12_words_of_a_chosen_theme_cannot_be_read() {
        // Every way in which the pages colour their words.
        let styles = [
            Style::new(),
            Style::new().cyan(),
            Style::new().green(),
            Style::new().red(),
            Style::new().dim(),
            code(Ink::Keyword),
        ];
        for theme in [Theme::Light, Theme::Dark] {
            let mut buffer = Buffer::empty(Rect::new(0, 0, 6, 1));
            for (cell, style) in buffer.content.iter_mut().zip(styles) {
                cell.set_style(style);
            }
            of(&mut buffer, theme);
            for cell in &buffer.content {
                let (Color::Indexed(words), Color::Indexed(ground)) = (cell.fg, cell.bg) else {
                    panic!("a colour of the terminal stays: {cell:?}");
                };
                let (a, b) = (luminance(words), luminance(ground));
                let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(contrast >= 4.5, "{words} on {ground}: {contrast}");
                assert!(!cell.modifier.contains(Modifier::DIM), "{cell:?}");
            }
        }
    }
}
