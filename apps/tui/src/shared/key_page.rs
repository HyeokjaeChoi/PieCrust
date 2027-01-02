//! Who gets what is sent with the key of a maker, and how to put it in, for a page that offers a
//! maker without one.

use crossterm::event::KeyEvent;
use piecrust_core::keys as maker_keys;
use piecrust_core::makers::Maker;
use ratatui::Frame;
use ratatui::layout::Rect;

use super::keys::Key;
use super::scroll::Scroll;
use super::text::{indent, paint, row, wrap};
use super::{Reply, keys, theme};

pub(crate) const TITLE: &str = "제공사의 API key";

pub(crate) fn draw(frame: &mut Frame, area: Rect, maker: &Maker, scroll: &mut Scroll) {
    let area = indent(area, theme::INDENT);
    let parts = maker_keys::page(maker);
    let mut rows = Vec::new();
    for (title, words) in &parts {
        for (text, style, deep) in [
            (*title, theme::STRONG, 0),
            (words.as_str(), theme::PLAIN, theme::INDENT),
        ] {
            let width = usize::from(area.width.saturating_sub(deep));
            wrap(text, 0, width, |start, end| {
                rows.push((text.get(start..end).unwrap_or_default(), style, deep));
            });
        }
    }
    scroll.fit(rows.len(), usize::from(area.height).saturating_sub(1));
    for (at, (text, style, deep)) in scroll.shown(&rows) {
        let place = indent(row(area, at + 1), *deep);
        paint(frame.buffer_mut(), place, text, *style);
    }
}

pub(crate) fn hints(scroll: &Scroll) -> Vec<Key> {
    let own = [keys::ENTER.to("명령 복사"), keys::ESCAPE.to("목록으로")];
    own.into_iter().chain(scroll.hint()).collect()
}

/// Every key but the one that goes back, which is the page's own matter.
pub(crate) fn key(key: &KeyEvent, maker: &Maker, scroll: &mut Scroll) -> Reply {
    if keys::ENTER.is(key) {
        return Reply::Copy(maker_keys::command(maker));
    }
    scroll.key(key)
}
