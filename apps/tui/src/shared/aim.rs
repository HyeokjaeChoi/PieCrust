//! One quiet line above the composer: whether the session only plans and what is to do.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::text::{indent, paint_clipped, paint_right};
use super::theme;

/// It holds words of the model, so it starts behind the columns of `PieCrust`.
pub(crate) fn draw(buffer: &mut Buffer, area: Rect, aim: &str) {
    let before = paint_right(buffer, area, "/할 일");
    paint_clipped(buffer, indent(before, theme::INDENT), aim, theme::QUIET);
}
