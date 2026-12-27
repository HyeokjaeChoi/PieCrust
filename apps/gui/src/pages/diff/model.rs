use piecrust_client::{Changes, DiffKind, REST, diff_rows};
use piecrust_core::Text;

use super::review::Review;
use crate::shared::kit::{
    DiffMode, DiffState, FileDiff, LineKind, PreparedDiff, Side, diff_colours, parse,
};

#[derive(Default)]
pub(crate) struct Diff {
    /// Nothing until it arrives. Then the diff, or why there is none.
    pub(super) found: Option<Result<Changes, Text>>,
    /// Another one is on its way.
    pub(super) reading: bool,
    pub(super) state: DiffState,
    pub(super) files: usize,
    pub(super) added: usize,
    pub(super) removed: usize,
    /// The numbers of the changed lines of each file, in order.
    changed: Vec<Changed>,
    pub(super) review: Review,
    /// The user wants to read what is never in a diff.
    pub(super) left_out: bool,
}

struct Changed {
    removed: Vec<u32>,
    added: Vec<u32>,
}

impl Diff {
    pub(crate) fn asked(&mut self) {
        self.reading = true;
    }

    /// How many files changed, as far as it is known.
    pub(crate) fn files(&self) -> usize {
        self.files
    }

    pub(crate) fn arrived(&mut self, found: Result<Changes, Text>) {
        self.reading = false;
        if self.found.as_ref() == Some(&found) {
            // Where the reader is, and what is unfolded, stays.
            return;
        }
        let files = found.as_ref().map(files).unwrap_or_default();
        let colours = diff_colours(&files);
        *self = Self {
            review: std::mem::take(&mut self.review),
            left_out: self.left_out,
            reading: false,
            files: files.len(),
            added: count(&files, LineKind::Added),
            removed: count(&files, LineKind::Removed),
            changed: files.iter().map(changed).collect(),
            found: Some(found),
            // Long lines wrap.
            state: PreparedDiff::with_options(files, self.state.mode(), true, None).into_state(),
        };
        self.state.set_highlight_provider(colours);
        self.read_again();
    }

    pub(super) fn split(&mut self, split: bool) {
        self.state.set_mode(if split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        });
    }

    /// Whether this line of the file is on that side only.
    pub(super) fn is_changed(&self, file: usize, side: Side, line: Option<u32>) -> bool {
        let changed = self.changed.get(file).map(|changed| match side {
            Side::Old => &changed.removed,
            Side::New => &changed.added,
        });
        let found = line.and_then(|line| changed?.binary_search(&line).ok());
        found.is_some()
    }
}

fn changed(file: &FileDiff) -> Changed {
    let on = |side| {
        let kind = match side {
            Side::Old => LineKind::Removed,
            Side::New => LineKind::Added,
        };
        let lines = file.hunks.iter().flat_map(|hunk| &hunk.lines);
        let lines = lines.filter(|line| line.kind == kind);
        let mut lines: Vec<u32> = lines.filter_map(|line| line.number(side)).collect();
        // The text says where a hunk starts, so nothing is sure to be in order.
        lines.sort_unstable();
        lines
    };
    Changed {
        removed: on(Side::Old),
        added: on(Side::New),
    }
}

fn count(files: &[FileDiff], kind: LineKind) -> usize {
    let lines = files.iter().flat_map(|file| &file.hunks);
    let lines = lines.flat_map(|hunk| &hunk.lines);
    lines.filter(|line| line.kind == kind).count()
}

/// The files of the diff as `read_diff` finds them: each is read by itself, so that both have the
/// same ones in the same order.
// ponytail: rune draws 4,096 bytes of a line and `…`. Copying gives all of it.
fn files(changes: &Changes) -> Vec<FileDiff> {
    let rows = diff_rows(changes).into_iter();
    let first = rows.filter(|row| row.kind == DiffKind::File && !row.continued);
    let mut starts: Vec<usize> = first.map(|row| row.start).collect();
    let diff = changes.diff.as_str();
    starts.push(diff.len());
    let files = starts.array_windows().filter_map(|[start, end]| {
        let file = diff.get(*start..*end)?;
        parse(&file.replace(&format!("\n{REST}"), ""))
            .into_iter()
            .next()
    });
    files.collect()
}
