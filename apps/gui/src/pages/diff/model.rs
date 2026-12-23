use piecrust_core::Text;

use crate::shared::kit::{DiffMode, DiffState, FileDiff, LineKind, PreparedDiff, parse};

/// `MAX_LINE` of `piecrust_policy::display`: a longer line arrives broken into pieces of this
/// many characters.
const PIECE: usize = 4096;

#[derive(Default)]
pub(crate) struct Diff {
    /// The old one stays while a new one is on its way.
    pub(super) arrived: bool,
    pub(super) waits: bool,
    pub(super) state: DiffState,
    pub(super) files: usize,
    pub(super) added: usize,
    pub(super) removed: usize,
    /// Bytes that did not fit.
    pub(super) dropped: usize,
}

impl Diff {
    /// Another session is shown. Its diff is not known.
    pub(crate) fn forget(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn requested(&mut self) {
        self.waits = true;
    }

    pub(crate) fn arrived(&mut self, text: &Text) {
        let files = parse(&whole_lines(text.as_str()));
        *self = Self {
            arrived: true,
            waits: false,
            files: files.len(),
            added: count(&files, LineKind::Added),
            removed: count(&files, LineKind::Removed),
            dropped: text.dropped(),
            // Long lines wrap.
            state: PreparedDiff::with_options(files, self.state.mode(), true, None).into_state(),
        };
    }

    pub(super) fn split(&mut self, split: bool) {
        self.state.set_mode(if split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        });
    }
}

fn count(files: &[FileDiff], kind: LineKind) -> usize {
    let lines = files.iter().flat_map(|file| &file.hunks);
    let lines = lines.flat_map(|hunk| &hunk.lines);
    lines.filter(|line| line.kind == kind).count()
}

/// Joins the pieces again. A piece has no sign of its own, so a reader of diffs would take it for
/// something else, and every hunk after it would be off.
// ponytail: rune draws 4,096 bytes of a line and `…`. Copying gives all of it.
fn whole_lines(diff: &str) -> String {
    let mut whole = String::with_capacity(diff.len());
    for line in diff.split_inclusive('\n') {
        let full = line.len() > PIECE && line.chars().count() == PIECE + 1;
        whole.push_str(if full {
            line.trim_end_matches('\n')
        } else {
            line
        });
    }
    whole
}
