//! The files of the workspace, for the panel that shows them and for whoever names one in a
//! prompt. All of it was read outside, by a program in a sandbox that writes nothing, but the files
//! and their names are what the agent made of them.

use piecrust_core::{FilePath, Source, Sourced, Text};
use serde::{Deserialize, Serialize};

/// Folders that one question may name.
pub const MAX_FOLDERS: usize = 200;

/// The files that git does not ignore, and what it says of the others.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Files {
    /// In order.
    pub names: Vec<FilePath>,
    /// Against the commit at which the session was opened, as in the diff. In order.
    pub changed: Vec<(FilePath, Change)>,
    /// Files, and folders of which git ignores all. In order.
    pub ignored: Vec<FilePath>,
    /// What is missing here, as a sentence for the user.
    pub note: Option<Text>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Change {
    Added,
    Modified,
    /// Its folder still shows that something in it changed.
    Deleted,
}

/// What a line of the tree is marked with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Added,
    Modified,
    /// A folder in which something changed.
    Within,
    Ignored,
}

impl Mark {
    pub fn words(self) -> &'static str {
        match self {
            Self::Added => "새 파일",
            Self::Modified => "고침",
            Self::Within => "안에 바뀐 파일",
            Self::Ignored => "git이 무시함",
        }
    }
}

/// What is in one folder, folders first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Folder {
    pub entries: Vec<Entry>,
    /// How many more there are: too many to show, or with names that nobody can ask for.
    pub left_out: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub path: FilePath,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Folder,
    File,
    /// Nothing outside follows it.
    Link,
    /// A named pipe, a socket or a device.
    Other,
}

/// One file, as it was when it was opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum File {
    Text {
        /// Every line of it is one line of the file.
        text: Text,
        /// What of the file is not in it, as a sentence for the user.
        cut: Option<Text>,
    },
    /// An image or a program, with its size in bytes.
    Binary(u64),
    /// Where the link says that it leads.
    Link(Text),
    /// A named pipe, a socket or a device. Nobody has opened it.
    Other,
}

impl Sourced for Files {
    const SOURCE: Source = Source::Inside;
}

impl Files {
    /// What a search never finds.
    pub const LEFT_OUT: &str = "찾지 않는 것: git이 무시하는 파일, 폴더 이름, submodule 안";

    pub fn mark(&self, path: &FilePath) -> Option<Mark> {
        let listed = |path: &FilePath| self.ignored.binary_search(path).is_ok();
        if listed(path) || path.above().any(|folder| listed(&folder)) {
            return Some(Mark::Ignored);
        }
        let at = self.changed.partition_point(|(changed, _)| changed < path);
        if let Some((_, change)) = self.changed.get(at).filter(|(changed, _)| changed == path) {
            match change {
                Change::Added => return Some(Mark::Added),
                Change::Modified => return Some(Mark::Modified),
                // Something else has the name now.
                Change::Deleted => {}
            }
        }
        let folder = format!("{}/", path.as_str());
        let first = |(changed, _): &(FilePath, Change)| changed.as_str() < folder.as_str();
        let below = self.changed.get(self.changed.partition_point(first));
        let within = below.is_some_and(|(changed, _)| changed.as_str().starts_with(&folder));
        within.then_some(Mark::Within)
    }

    /// At most so many files whose path has these letters, in any case. First those that begin
    /// with them, then those that have them in their name, the ones near the workspace before the
    /// others.
    pub fn matching(&self, typed: &str, most: usize) -> Vec<&FilePath> {
        let typed = piecrust_core::composed(typed.trim()).to_lowercase();
        if typed.is_empty() {
            return Vec::new();
        }
        let rank = |path: &FilePath| {
            let whole = path.as_str().to_lowercase();
            let name = whole.rsplit('/').next().unwrap_or_default();
            let place = match (name.find(&typed), whole.contains(&typed)) {
                (Some(0), _) => 0,
                (Some(_), _) => 1,
                (None, true) => 2,
                (None, false) => return None,
            };
            Some((place, whole.matches('/').count()))
        };
        let mut found: Vec<_> = self
            .names
            .iter()
            .filter_map(|path| Some((rank(path)?, path)))
            .collect();
        found.sort_unstable();
        found.truncate(most);
        found.into_iter().map(|(_, path)| path).collect()
    }
}
