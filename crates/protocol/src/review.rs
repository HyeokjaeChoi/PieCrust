//! What the user throws away of the changes that a diff shows, and gets back again. The session
//! process writes the workspace, and only what was shown: see `boundary::review`.

use piecrust_core::{FilePath, Source, Sourced};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Review {
    /// Only what can be got back.
    Discarded,
    Discard(Box<Discard>),
    /// Gets back what one [`Discarded`] took.
    Undo(u32),
}

/// One file, or one hunk of it, as a diff showed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Discard {
    pub path: FilePath,
    /// What the `index` line of the diff names: the content at the commit and the one that was
    /// shown, each by the beginning of its name in git, all zeros where there is no file. `None`
    /// if the diff has no such line, when only the mode changed.
    pub blobs: Option<(String, String)>,
    /// The mode at the commit, as the diff tells it: `0o100644`, say. `None` for a new file.
    pub mode: Option<u32>,
    /// All of the file if `None`.
    pub hunk: Option<Hunk>,
}

/// The line numbers of `@@ -old +new @@`: where each side starts and how many lines it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hunk {
    pub old: (u32, u32),
    pub new: (u32, u32),
}

/// Something that was thrown away and can be got back, the newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Discarded {
    pub id: u32,
    pub path: FilePath,
    pub hunk: Option<Hunk>,
}

/// The names of files that were changed inside.
impl Sourced for Discarded {
    const SOURCE: Source = Source::Inside;
}
