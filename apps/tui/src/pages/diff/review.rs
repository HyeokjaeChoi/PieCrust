//! What the user does with the lines of the diff: comments on them, throws a hunk or a file away,
//! and marks a hunk as seen.

use crossterm::event::KeyEvent;
use piecrust_client::review::{Discard, Discarded, Review as Asked};
use piecrust_client::{Ask, Changed, Command, Comments, DiffRow as Line, Seen, Yes, read_diff};
use piecrust_colour::{DiffLine, Diffed};
use piecrust_core::Text;

use super::model::Diff;
use crate::shared::draft::Draft;
use crate::shared::{Reply, keys};

#[derive(Default)]
pub(super) struct Review {
    pub(super) files: Vec<Changed>,
    pub(super) comments: Comments,
    pub(super) seen: Seen,
    pub(super) writing: Option<Writing>,
    /// Where the lines that are picked began.
    pub(super) anchor: Option<usize>,
    /// What can be got back, the newest first.
    pub(super) discarded: Vec<Discarded>,
    /// Why something was not done.
    pub(super) problem: Option<Text>,
}

/// A comment that is being written, on the lines as they were when it was begun.
pub(super) struct Writing {
    pub(super) field: Draft,
    file: Changed,
    hunk: usize,
    from: usize,
    to: usize,
}

impl Diff {
    /// Takes over a diff that has arrived.
    pub(super) fn read_again(&mut self) {
        self.review.files = self.changes().map(read_diff).unwrap_or_default();
        self.colours = colours(&self.review.files);
        self.review.comments.follow(&self.review.files);
        self.review.anchor = None;
    }

    /// The first and the last of the lines that are picked, as lines of the screen.
    pub(super) fn picked(&self) -> (usize, usize) {
        let anchor = self.review.anchor.unwrap_or(self.cursor);
        (anchor.min(self.cursor), anchor.max(self.cursor))
    }

    fn write(&mut self) {
        let (first, last) = self.picked();
        // The lines of one hunk, from the first of them on.
        let mut of_hunk = (first..=last)
            .filter_map(|line| self.lines.get(line))
            .filter(|at| at.line.is_some());
        let target = of_hunk.next().and_then(|from| {
            let same = |at: &&Line| (at.file, at.hunk) == (from.file, from.hunk);
            let to = of_hunk.take_while(same).last().unwrap_or(from);
            let file = self.review.files.get(from.file?)?.clone();
            Some(Writing {
                field: Draft::default(),
                file,
                hunk: from.hunk?,
                from: from.line?,
                to: to.line?,
            })
        });
        if target.is_none() {
            self.review.problem = Some(Text::new("바뀐 줄 위에서 의견을 씁니다"));
        }
        self.review.writing = target;
    }

    /// The comment on the line under the cursor.
    pub(super) fn comment_here(&self) -> Option<usize> {
        let line = self.lines.get(self.cursor)?;
        let file = self.review.files.get(line.file?)?;
        self.commented(&file.name, line.old, line.new)
    }

    pub(super) fn commented(&self, path: &str, old: u32, new: u32) -> Option<usize> {
        self.review.comments.0.iter().position(|comment| {
            let number = if comment.removed { old } else { new };
            let lines = comment.lines.0..=comment.lines.1;
            !comment.gone && comment.path == path && lines.contains(&number)
        })
    }

    /// What goes if the user discards what the cursor is on.
    pub(super) fn would_go(&self) -> Option<Discard> {
        let at = self.lines.get(self.cursor)?;
        self.review.files.get(at.file?)?.discard(at.hunk)
    }

    fn discard(&mut self) -> Reply {
        let line = self.lines.get(self.cursor);
        if line.is_none_or(|line| line.file.is_none()) {
            return Reply::Nothing;
        }
        match self.would_go() {
            Some(_) if self.consent.given() != Yes::Counts => Reply::Nothing,
            Some(discard) => asks(Asked::Discard(Box::new(discard))),
            None => Reply::Say("이 파일은 여기서 버릴 수 없습니다"),
        }
    }

    /// Marks the hunk under the cursor, and goes to the next one.
    fn mark_seen(&mut self) -> Reply {
        let Some(&Line {
            file: Some(file),
            hunk: Some(hunk),
            ..
        }) = self.lines.get(self.cursor)
        else {
            return Reply::Nothing;
        };
        let Some(file) = self.review.files.get(file) else {
            return Reply::Nothing;
        };
        self.review.seen.toggle(file, hunk);
        if self.review.seen.has(file, hunk) {
            let next = self.hunks().find(|at| *at > self.cursor);
            if let Some(next) = next {
                self.cursor = next;
                self.top = self.top.max(self.cursor.saturating_sub(self.height / 2));
                self.consent.gone();
            }
        }
        Reply::Redraw
    }

    /// `None` for a key that only moves.
    pub(super) fn review_key(&mut self, key: &KeyEvent) -> Option<Reply> {
        if let Some(writing) = &mut self.review.writing {
            if keys::ESCAPE.is(key) {
                self.review.writing = None;
            } else if keys::ENTER.is(key) {
                let note = writing.field.text().to_owned();
                let comments = &mut self.review.comments;
                comments.add(&writing.file, writing.hunk, writing.from, writing.to, &note);
                comments.follow(&self.review.files);
                (self.review.writing, self.review.anchor) = (None, None);
            } else {
                writing.field.line_key(key);
            }
            return Some(Reply::Redraw);
        }
        self.review.problem = None;
        if keys::SELECT_UP.is(key) || keys::SELECT_DOWN.is(key) {
            self.review.anchor.get_or_insert(self.cursor);
            return None;
        }
        if keys::ENTER.is(key) {
            self.write();
            return Some(Reply::Redraw);
        }
        let picked = self.review.anchor.take().is_some();
        if keys::ESCAPE.is(key) && picked {
            return Some(Reply::Redraw);
        }
        if keys::DISCARD.is(key) {
            Some(self.discard())
        } else if keys::UNDO.is(key) {
            Some(match self.review.discarded.first() {
                Some(discarded) => asks(Asked::Undo(discarded.id)),
                None => Reply::Say("버린 것이 없습니다"),
            })
        } else if keys::TOGGLE.is(key) {
            Some(self.mark_seen())
        } else if keys::PICK.is(key) {
            let comments = &mut self.review.comments;
            Some(if comments.0.is_empty() {
                Reply::Say("적은 의견이 없습니다")
            } else {
                let message = comments.message();
                comments.0.clear();
                Reply::Compose(message)
            })
        } else if keys::DELETE_LINE.is(key) {
            // The one under the cursor, or those whose lines are gone.
            match self.comment_here() {
                Some(here) => drop(self.review.comments.0.remove(here)),
                None => self.review.comments.0.retain(|comment| !comment.gone),
            }
            Some(Reply::Redraw)
        } else {
            None
        }
    }
}

fn asks(review: Asked) -> Reply {
    Reply::Send(Command::Ask(Ask::Review(review)))
}

/// Which code of these files to colour.
fn colours(files: &[Changed]) -> Diffed {
    let mut colours = Diffed::default();
    for (at, file) in files.iter().enumerate() {
        let hunks = file.hunks.iter().map(|part| {
            part.lines.iter().map(|line| DiffLine {
                sign: line.sign,
                old: line.old,
                new: line.new,
                text: &line.text,
            })
        });
        colours.file(at, &file.name, hunks);
    }
    colours
}
