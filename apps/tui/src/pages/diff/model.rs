//! The lines of a unified diff, and where the reader is.

use crossterm::event::KeyEvent;
use piecrust_client::{Changes, DiffKind as Kind, DiffRow as Line, diff_rows};
use piecrust_colour::Diffed;
use piecrust_core::Text;

use super::review::Review;
use crate::shared::consent::Consent;
use crate::shared::text::width;
use crate::shared::{Reply, keys};

/// Columns that one key press moves sideways.
const STEP: usize = 20;

#[derive(Default)]
pub(super) struct Diff {
    /// Nothing until it arrives. Then the diff, or why there is none.
    pub(super) found: Option<Result<Changes, Text>>,
    pub(super) lines: Vec<Line>,
    /// The colours of the code in them.
    pub(super) colours: Diffed,
    /// Positions in `lines`.
    pub(super) files: Vec<usize>,
    pub(super) added: usize,
    pub(super) removed: usize,
    pub(super) top: usize,
    /// The line that the keys of a review are about.
    pub(super) cursor: usize,
    pub(super) review: Review,
    /// To what a discard takes away. The lines change by themselves while the agent works.
    pub(super) consent: Consent,
    /// Columns that are scrolled out on the left.
    pub(super) left: usize,
    pub(super) height: usize,
    /// Columns for the text of a changed line, and for a line about the changes.
    pub(super) columns: usize,
    pub(super) wide_columns: usize,
}

impl Diff {
    /// Keeps the place if the page is already read.
    pub(super) fn show(&mut self, found: Result<Changes, Text>) {
        let (top, left, went) = (self.top, self.left, self.would_go());
        self.lines = found.as_ref().map(diff_rows).unwrap_or_default();
        let count = |kind| {
            let of_kind = |line: &&Line| line.kind == kind && !line.continued;
            self.lines.iter().filter(of_kind).count()
        };
        (self.added, self.removed) = (count(Kind::Added), count(Kind::Removed));
        let files = self.lines.iter().enumerate();
        self.files = files
            .filter(|(_, line)| line.kind == Kind::File && !line.continued)
            .map(|(at, _)| at)
            .collect();
        self.found = Some(found);
        self.read_again();
        self.cursor = self.cursor.min(self.lines.len().saturating_sub(1));
        if self.would_go() != went {
            self.consent.gone();
        }
        self.top = top.min(self.last_top());
        self.left = left;
    }

    pub(super) fn changes(&self) -> Option<&Changes> {
        self.found.as_ref()?.as_ref().ok()
    }

    /// The file at the top of the screen, counted from 0.
    pub(super) fn file(&self) -> Option<usize> {
        self.files
            .partition_point(|at| *at <= self.top)
            .checked_sub(1)
    }

    /// The path of a file after the changes.
    pub(super) fn name(&self, file: usize) -> &str {
        let file = self.review.files.get(file);
        file.map_or("", |file| &file.name)
    }

    fn last_top(&self) -> usize {
        self.lines.len().saturating_sub(self.height.max(1))
    }

    pub(super) fn press(&mut self, key: &KeyEvent) -> Reply {
        if let Some(reply) = self.review_key(key) {
            return reply;
        }
        let page = self.height.saturating_sub(1).max(1);
        let (mut top, mut left, mut cursor) = (self.top, self.left, self.cursor);
        let end = self.lines.len().saturating_sub(1);
        // A jump puts its line at the top, and the cursor on it.
        let mut jumped = None;
        if keys::UP.is(key) || keys::SELECT_UP.is(key) {
            cursor = cursor.saturating_sub(1);
            top = top.min(cursor);
        } else if keys::DOWN.is(key) || keys::SELECT_DOWN.is(key) {
            cursor = (cursor + 1).min(end);
            top = top.max((cursor + 1).saturating_sub(self.height.max(1)));
        } else if keys::PAGE_UP.is(key) {
            top = top.saturating_sub(page);
            cursor = cursor.saturating_sub(page);
        } else if keys::PAGE_DOWN.is(key) {
            top += page;
            cursor = (cursor + page).min(end);
        } else if keys::TOP.is(key) || keys::HOME.is(key) {
            (top, left, cursor) = (0, 0, 0);
        } else if keys::BOTTOM.is(key) || keys::END.is(key) {
            (top, cursor) = (self.last_top(), end);
        } else if keys::NEXT_FILE.is(key) {
            jumped = self.files.iter().find(|at| **at > cursor).copied();
        } else if keys::PREVIOUS_FILE.is(key) {
            let previous = self.files.iter().rev().find(|at| **at < cursor);
            jumped = Some(previous.copied().unwrap_or(0));
        } else if keys::NEXT_HUNK.is(key) {
            jumped = self.hunks().find(|at| *at > cursor);
        } else if keys::PREVIOUS_HUNK.is(key) {
            let above = self.hunks().filter(|at| *at < cursor);
            jumped = Some(above.last().unwrap_or(0));
        } else if keys::LEFT.is(key) {
            left = left.saturating_sub(STEP);
        } else if keys::RIGHT.is(key) {
            left = (left + STEP).min(self.hidden().max(left));
        } else {
            return Reply::Nothing;
        }
        if let Some(at) = jumped {
            (top, cursor) = (at, at);
        }
        // The last file may be shorter than the screen and must still reach the top.
        let last_file = self.files.last().copied().unwrap_or(0);
        top = top.min(self.last_top().max(last_file));
        let moved = (top, left, cursor) != (self.top, self.left, self.cursor);
        let cursor_moved = cursor != self.cursor;
        (self.top, self.left, self.cursor) = (top, left, cursor);
        if cursor_moved {
            self.consent.gone();
        }
        Reply::redraw_if(moved)
    }

    pub(super) fn hunks(&self) -> impl Iterator<Item = usize> {
        let lines = self.lines.iter().enumerate();
        lines
            .filter(|(_, line)| line.kind == Kind::Hunk && !line.continued)
            .map(|(at, _)| at)
    }

    /// How far to move sideways to see the end of every line on the screen.
    pub(super) fn hidden(&self) -> usize {
        let shown = self.lines.iter().skip(self.top).take(self.height);
        let hidden = shown.map(|line| {
            let columns = match line.kind {
                Kind::File | Kind::About | Kind::Hunk => self.wide_columns,
                Kind::Added | Kind::Removed | Kind::Same => self.columns,
            };
            width(self.line_text(line)).saturating_sub(columns)
        });
        hidden.max().unwrap_or(0)
    }

    /// Without the sign that a changed or unchanged line begins with.
    pub(super) fn line_text(&self, line: &Line) -> &str {
        let changes = self.changes().map(|changes| changes.diff.as_str());
        let text = changes.unwrap_or_default();
        let text = text.get(line.start..line.end).unwrap_or_default();
        let sign = match line.kind {
            Kind::Added => "+",
            Kind::Removed => "-",
            Kind::Same => " ",
            Kind::File | Kind::About | Kind::Hunk => return text,
        };
        if line.continued {
            text
        } else {
            text.strip_prefix(sign).unwrap_or(text)
        }
    }
}
