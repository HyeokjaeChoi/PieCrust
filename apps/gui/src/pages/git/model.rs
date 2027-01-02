use std::time::{SystemTime, UNIX_EPOCH};

use piecrust_client::git::Git;
use piecrust_core::Text;

use crate::shared::kit::Copied;

/// One part of the page, from top to bottom. The numbers count in the lists of [`Git`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Standing,
    Stuck,
    /// There are no commits, or no pushes, in words.
    None(&'static str),
    Commits,
    Commit(usize),
    Cut,
    Pushes,
    Push(usize),
    KeptOnes,
    Kept(usize),
    Rest,
    Details,
}

#[derive(Default)]
pub(crate) struct Page {
    /// `None` until the first answer.
    pub(super) found: Option<Result<Box<Git>, Text>>,
    pub(super) parts: Vec<Part>,
    /// Seconds since 1970 when that came.
    pub(super) now: u64,
    /// Another one with every answer.
    pub(super) version: u64,
    pub(crate) copied: Copied,
    /// The kept commit whose commands are shown.
    pub(super) opened: Option<Text>,
    pub(super) details: bool,
}

impl Page {
    pub(crate) fn arrived(&mut self, found: Result<Box<Git>, Text>) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        self.now = now.map_or(0, |now| now.as_secs());
        self.parts = found.as_ref().map_or_else(|_| Vec::new(), |git| parts(git));
        self.found = Some(found);
        self.version += 1;
    }

    pub(super) fn git(&self) -> Option<&Git> {
        self.found.as_ref()?.as_deref().ok()
    }
}

fn parts(git: &Git) -> Vec<Part> {
    let mut parts = vec![Part::Standing];
    parts.extend(git.stuck.is_some().then_some(Part::Stuck));
    if git.commits.is_empty() {
        parts.push(Part::None("이 세션이 만든 커밋이 없습니다"));
    } else {
        parts.push(Part::Commits);
        parts.extend((0..git.commits.len()).map(Part::Commit));
    }
    parts.extend(git.cut.is_some().then_some(Part::Cut));
    if git.pushes.is_empty() {
        parts.push(Part::None("승인한 push가 없습니다"));
    } else {
        parts.push(Part::Pushes);
        parts.extend((0..git.pushes.len()).map(Part::Push));
    }
    if !git.kept.is_empty() {
        parts.push(Part::KeptOnes);
        parts.extend((0..git.kept.len()).map(Part::Kept));
        parts.extend(git.rest().is_some().then_some(Part::Rest));
    }
    parts.push(Part::Details);
    parts
}
