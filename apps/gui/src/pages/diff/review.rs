//! What the user does with the lines of the diff: comments on them, throws a hunk or a file away,
//! and marks a hunk as seen.

use piecrust_client::review::{Discarded, Review as Asked};
use piecrust_client::{Ask, Changed, Comments, Seen, read_diff};
use piecrust_core::Text;

use super::model::Diff;
use crate::shared::Request;
use crate::shared::kit::{Annotation, LineRange, LineRef, Side, TextEdit};

#[derive(Default)]
pub(crate) struct Review {
    pub(super) files: Vec<Changed>,
    pub(super) comments: Comments,
    pub(super) seen: Seen,
    /// What can be got back, the newest first.
    pub(super) discarded: Vec<Discarded>,
    /// Why something was not done.
    pub(super) problem: Option<Text>,
    pub(super) writing: Option<Writing>,
    /// What is typed for it. It is kept when the user picks other lines.
    pub(super) field: TextEdit,
}

/// A comment that is being written, on the lines as they were when it was begun.
pub(super) struct Writing {
    file: Changed,
    hunk: usize,
    from: usize,
    to: usize,
    /// The file and the line of the view that the field is under.
    under: (usize, LineRef),
}

impl Diff {
    /// Takes over a diff that has arrived.
    pub(super) fn read_again(&mut self) {
        let changes = self.found.as_ref().and_then(|found| found.as_ref().ok());
        self.review.files = changes.map(read_diff).unwrap_or_default();
        self.review.comments.follow(&self.review.files);
        self.annotate();
    }

    pub(crate) fn reviewed(&mut self, found: Result<Vec<Discarded>, Text>) {
        match found {
            Ok(discarded) => self.review.discarded = discarded,
            Err(why) => self.review.problem = Some(why),
        }
    }

    /// Where a file of the diff is in the view.
    fn view_of(&self, path: &str) -> Option<usize> {
        self.state
            .files()
            .iter()
            .position(|file| file.path() == path)
    }

    /// Where a file of the view is in the diff.
    pub(super) fn file_of(&self, view: usize) -> Option<usize> {
        let name = self.state.files().get(view)?.path();
        self.review.files.iter().position(|file| file.name == name)
    }

    /// Puts below their lines: the comments, the field for one, and what a hunk offers.
    fn annotate(&mut self) {
        let mut below = Vec::new();
        for (number, comment) in self.review.comments.0.iter().enumerate() {
            let side = if comment.removed {
                Side::Old
            } else {
                Side::New
            };
            if let Some(view) = self.view_of(&comment.path).filter(|_| !comment.gone) {
                let at = LineRef::new(side, comment.lines.1);
                below.push(Annotation::new(view, at, format!("c {number}")));
            }
        }
        if let Some(writing) = &self.review.writing {
            let (view, at) = writing.under;
            below.push(Annotation::new(view, at, "w"));
        }
        for (at, file) in self.review.files.iter().enumerate() {
            let Some(view) = self.view_of(&file.name) else {
                continue;
            };
            for (hunk, part) in file.hunks.iter().enumerate() {
                let Some(last) = part.lines.last() else {
                    continue;
                };
                let under = if last.new > 0 {
                    LineRef::new(Side::New, last.new)
                } else {
                    LineRef::new(Side::Old, last.old)
                };
                below.push(Annotation::new(view, under, format!("h {at} {hunk}")));
            }
        }
        self.state.set_annotations(below);
    }

    /// Returns whether there is a field to write into now.
    pub(super) fn write(&mut self, range: LineRange) -> bool {
        self.review.problem = None;
        let found = self.file_of(range.file).and_then(|at| {
            let file = self.review.files.get(at)?.clone();
            let line = |at: LineRef| file.find(at.side == Side::Old, at.line);
            let (hunk, from) = line(range.start)?;
            // A comment stays within a hunk.
            let to = line(range.end).filter(|end| end.0 == hunk);
            let to = to.map_or(from, |end| end.1);
            Some(Writing {
                file,
                hunk,
                from,
                to,
                under: (range.file, range.end),
            })
        });
        if found.is_none() {
            self.review.problem = Some(Text::new("바뀐 줄 근처에서 의견을 씁니다"));
        }
        self.review.writing = found;
        self.annotate();
        self.review.writing.is_some()
    }

    pub(super) fn save(&mut self) {
        if let Some(writing) = self.review.writing.take() {
            self.review.comments.add(
                &writing.file,
                writing.hunk,
                writing.from,
                writing.to,
                &self.review.field.text,
            );
            self.review.comments.follow(&self.review.files);
            self.review.field = TextEdit::default();
        }
        self.annotate();
    }

    pub(super) fn cancel(&mut self) {
        self.review.writing = None;
        self.review.field = TextEdit::default();
        self.annotate();
    }

    pub(super) fn delete(&mut self, comment: usize) {
        if comment < self.review.comments.0.len() {
            self.review.comments.0.remove(comment);
            self.annotate();
        }
    }

    pub(super) fn toggle_seen(&mut self, file: usize, hunk: usize) {
        if let Some(file) = self.review.files.get(file) {
            self.review.seen.toggle(file, hunk);
        }
    }

    /// What asks for a hunk, or for all of a file, to be thrown away.
    pub(super) fn discard(&mut self, file: usize, hunk: Option<usize>) -> Option<Request> {
        let discard = self.review.files.get(file)?.discard(hunk);
        self.review.problem = match discard {
            Some(_) => None,
            None => Some(Text::new("이 파일은 여기서 버릴 수 없습니다")),
        };
        discard.map(|discard| asks(Asked::Discard(Box::new(discard))))
    }

    pub(super) fn undo(&mut self) -> Option<Request> {
        self.review.problem = None;
        let newest = self.review.discarded.first()?;
        Some(asks(Asked::Undo(newest.id)))
    }

    /// The comments as one message for the input. They are no longer here then.
    pub(super) fn compose(&mut self) -> Request {
        let message = self.review.comments.message();
        self.review.comments.0.clear();
        self.annotate();
        Request::Compose(message)
    }
}

fn asks(review: Asked) -> Request {
    Request::Look(Ask::Review(review))
}
