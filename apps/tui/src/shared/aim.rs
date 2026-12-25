//! One quiet line above the composer: whether the model is fast, whether the session only plans
//! and what is to do.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::text::{indent, paint_clipped, paint_right};
use super::theme;

/// It holds words of the model, so it starts behind the columns of `PieCrust`. `command` opens
/// the page that says more.
pub(crate) fn draw(buffer: &mut Buffer, area: Rect, aim: &str, command: &str) {
    let before = paint_right(buffer, area, command);
    paint_clipped(buffer, indent(before, theme::INDENT), aim, theme::QUIET);
}
