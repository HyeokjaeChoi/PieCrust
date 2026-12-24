//! The lines of a unified diff, and where the reader is.

use crossterm::event::KeyEvent;
use piecrust_client::Changes;
use piecrust_core::Text;

use super::review::Review;
use crate::shared::text::width;
use crate::shared::{Reply, keys};

/// Longer lines arrive broken into pieces of this many characters. Only the first piece has the
/// sign. (`MAX_LINE` of `piecrust_policy::display`.)
const PIECE: usize = 4096;
/// Columns that one key press moves sideways.
const STEP: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// The first line about a file.
    File,
    /// The other lines before the changes: modes, hashes, names.
    About,
    Hunk,
    Added,
    Removed,
    Same,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Line {
    pub(super) kind: Kind,
    /// The rest of a line that was too long.
    pub(super) continued: bool,
    /// Where it stands in the old and in the new file. 0 where it does not.
    pub(super) old: usize,
    pub(super) new: usize,
    pub(super) start: usize,
    pub(super) end: usize,
}

#[derive(Default)]
pub(super) struct Diff {
    /// Nothing until it arrives. Then the diff, or why there is none.
    pub(super) found: Option<Result<Changes, Text>>,
    pub(super) lines: Vec<Line>,
    /// Positions in `lines`.
    pub(super) files: Vec<usize>,
    pub(super) added: usize,
    pub(super) removed: usize,
    pub(super) top: usize,
    /// The line that the keys of a review are about.
    pub(super) cursor: usize,
    pub(super) review: Review,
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
        let (top, left) = (self.top, self.left);
        let diff = found.as_ref().map_or("", |changes| changes.diff.as_str());
        self.lines = lines(diff);
        let count = |kind| {
            let of_kind = |line: &&Line| line.kind == kind && !line.continued;
            self.lines.iter().filter(of_kind).count()
        };
        (self.added, self.removed) = (count(Kind::Added), count(Kind::Removed));
        let files = self.lines.iter().enumerate();
        self.files = files
            .filter(|(_, line)| line.kind == Kind::File)
            .map(|(at, _)| at)
            .collect();
        self.found = Some(found);
        self.read_again();
        self.cursor = self.cursor.min(self.lines.len().saturating_sub(1));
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

    /// The path of a file after the changes. `diff --git a/x b/x` holds it twice; with two paths
    /// a line below gives the new one.
    pub(super) fn name(&self, file: usize) -> &str {
        let mut lines = self.files.get(file).map(|at| &self.lines[*at..]);
        let lines = lines.get_or_insert_default().iter();
        let mut lines = lines.filter(|line| !line.continued);
        let head = lines.next().map_or("", |line| self.line_text(line));
        let about = lines.take_while(|line| line.kind == Kind::About);
        let moved = about.map(|line| self.line_text(line)).find_map(|line| {
            line.strip_prefix("rename to ")
                .or_else(|| line.strip_prefix("copy to "))
        });
        moved.unwrap_or_else(|| {
            let both = head.strip_prefix("diff --git ").unwrap_or(head);
            let second = both.get(both.len() / 2 + 1..).unwrap_or(both);
            second.strip_prefix("b/").unwrap_or(second)
        })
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
        (self.top, self.left, self.cursor) = (top, left, cursor);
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

/// Reads the counts of each hunk, so that a removed line `-- x` is not taken for a file name.
fn lines(diff: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut start = 0;
    // Lines of the old and the new file that the current hunk still has, and the next of each.
    let (mut old, mut new) = (0_usize, 0_usize);
    let (mut next_old, mut next_new) = (0_usize, 0_usize);
    let mut full = false;
    for text in diff.trim_end_matches('\n').split('\n') {
        let continued = full;
        full = text.len() >= PIECE && text.chars().count() >= PIECE;
        let kind = match lines.last() {
            Some(before) if continued => before.kind,
            _ if old > 0 || new > 0 => match text.chars().next() {
                Some('+') => {
                    new = new.saturating_sub(1);
                    Kind::Added
                }
                Some('-') => {
                    old = old.saturating_sub(1);
                    Kind::Removed
                }
                Some('\\') => Kind::About,
                _ => {
                    (old, new) = (old.saturating_sub(1), new.saturating_sub(1));
                    Kind::Same
                }
            },
            _ if text.starts_with("diff ") => Kind::File,
            _ => match hunk(text) {
                Some([(old_at, old_lines), (new_at, new_lines)]) => {
                    (old, new) = (old_lines, new_lines);
                    (next_old, next_new) = (old_at, new_at);
                    Kind::Hunk
                }
                None => Kind::About,
            },
        };
        let in_old = !continued && matches!(kind, Kind::Same | Kind::Removed);
        let in_new = !continued && matches!(kind, Kind::Same | Kind::Added);
        lines.push(Line {
            kind,
            continued,
            old: if in_old { next_old } else { 0 },
            new: if in_new { next_new } else { 0 },
            start,
            end: start + text.len(),
        });
        next_old = next_old.saturating_add(in_old.into());
        next_new = next_new.saturating_add(in_new.into());
        start += text.len() + 1;
    }
    if diff.is_empty() {
        lines.clear();
    }
    lines
}

/// `@@ -3,7 +4,9 @@ fn main()`: seven old lines from line 3 on, nine new ones from line 4 on. A
/// missing count means one.
fn hunk(line: &str) -> Option<[(usize, usize); 2]> {
    let mut ranges = line.strip_prefix("@@ -")?.splitn(3, ' ');
    let range = |range: &str| {
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    let old = range(ranges.next()?)?;
    let new = range(ranges.next()?.strip_prefix('+')?)?;
    ranges.next()?.starts_with("@@").then_some([old, new])
}
