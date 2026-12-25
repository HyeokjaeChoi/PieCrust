//! How far down a page of rows is, for pages that only show.

use crossterm::event::KeyEvent;

use super::keys::Key;
use super::{Reply, keys};

#[derive(Default)]
pub(crate) struct Scroll {
    top: usize,
    /// Rows on the screen, as last drawn, and all of them.
    height: usize,
    rows: usize,
}

impl Scroll {
    /// Before drawing, because a screen that grew shows more of the end.
    pub(crate) fn fit(&mut self, rows: usize, height: usize) {
        (self.rows, self.height) = (rows, height);
        self.top = self.top.min(self.last());
    }

    /// Moves no further than it takes to have this row on the screen. After [`fit`](Self::fit).
    pub(crate) fn show(&mut self, row: usize) {
        let first = (row + 1).saturating_sub(self.height);
        self.top = self.top.clamp(first, row.max(first));
    }

    /// Puts this row at the top, or as near to it as the end allows. After [`fit`](Self::fit).
    pub(crate) fn show_from(&mut self, row: usize) {
        self.top = row.min(self.last());
    }

    fn last(&self) -> usize {
        self.rows.saturating_sub(self.height)
    }

    /// The rows on the screen, counted from its top.
    pub(crate) fn shown<'a, T>(&self, rows: &'a [T]) -> impl Iterator<Item = (usize, &'a T)> {
        rows.iter().skip(self.top).take(self.height).enumerate()
    }

    pub(crate) fn hint(&self) -> Option<Key> {
        (self.top < self.last()).then(|| keys::DOWN.to("아래로"))
    }

    /// One row toward the rest of what spans these rows, if part of it is in sight and the rest
    /// is off the screen on that side.
    pub(crate) fn toward(&mut self, up: bool, (head, tail): (usize, usize)) -> bool {
        let bottom = self.top + self.height;
        let more = head < bottom && tail >= self.top && self.height > 0;
        let more = more && if up { head < self.top } else { tail >= bottom };
        if more {
            self.top = if up {
                self.top - 1
            } else {
                (self.top + 1).min(self.last())
            };
        }
        more
    }

    pub(crate) fn key(&mut self, key: &KeyEvent) -> Reply {
        let page = self.height.saturating_sub(1).max(1);
        let top = if keys::UP.is(key) {
            self.top.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            self.top + 1
        } else if keys::PAGE_UP.is(key) {
            self.top.saturating_sub(page)
        } else if keys::PAGE_DOWN.is(key) {
            self.top + page
        } else {
            return Reply::Nothing;
        };
        let top = top.min(self.last());
        let moved = top != self.top;
        self.top = top;
        Reply::redraw_if(moved)
    }
}
