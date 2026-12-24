//! The files of the workspace, for the panel that shows them and for whoever names one in a
//! prompt. All of it was read outside, by a program in a sandbox that writes nothing, but the files
//! and their names are what the agent made of them.

use piecrust_core::find::strokes;
use piecrust_core::{FilePath, Source, Sourced, Text, composed};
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
            Self::Within => "변경 있음",
            Self::Ignored => "git 무시",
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

/// The folders that were asked for, each with what is in it.
pub type Folders = Vec<(FilePath, Result<Folder, Text>)>;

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
    /// others. A syllable that is still being composed counts as the keys pressed so far.
    pub fn matching(&self, typed: &str, most: usize) -> Vec<&FilePath> {
        let typed = typed.trim();
        // Taking every name apart costs more, and only these need it.
        let by_keys = !typed.is_ascii();
        let form = |text: &str| {
            if by_keys {
                strokes(&composed(text))
            } else {
                composed(text).to_lowercase()
            }
        };
        let typed = form(typed);
        if typed.is_empty() {
            return Vec::new();
        }
        let rank = |path: &FilePath| {
            let whole = form(path.as_str());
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

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use super::*;

    fn paths(paths: &[&str]) -> Vec<FilePath> {
        let path = |path: &&str| FilePath::new(path).unwrap();
        paths.iter().map(path).collect()
    }

    #[test]
    fn cp12_mark_of_another_file_is_shown() {
        let changes = [Change::Modified, Change::Added, Change::Deleted];
        let files = Files {
            changed: paths(&["a-b", "a/x/new", "gone"])
                .into_iter()
                .zip(changes)
                .collect(),
            ignored: paths(&["a/build", "log"]),
            ..Files::default()
        };
        for (path, mark) in [
            ("a", Some(Mark::Within)),
            ("a-b", Some(Mark::Modified)),
            ("a/x", Some(Mark::Within)),
            ("a/x/new", Some(Mark::Added)),
            ("a/x/ne", None),
            ("a/build", Some(Mark::Ignored)),
            ("a/build/deep/one", Some(Mark::Ignored)),
            ("a/buildx", None),
            ("log", Some(Mark::Ignored)),
            ("gone", None),
            ("zz", None),
        ] {
            assert_eq!(files.mark(&paths(&[path])[0]), mark, "{path}");
        }
    }

    #[test]
    fn cp12_search_misses_a_file_or_puts_it_last() {
        let files = Files {
            names: paths(&[
                "Main.rs",
                "deep/er/main.c",
                "domain/x",
                "src/domain.rs",
                "src/main.rs",
                "문서",
                "\u{1100}\u{1161}",
            ]),
            ..Files::default()
        };
        let found = |typed: &str, most| -> Vec<&str> {
            let found = files.matching(typed, most).into_iter();
            found.map(FilePath::as_str).collect()
        };
        let all = [
            "Main.rs",
            "src/main.rs",
            "deep/er/main.c",
            "src/domain.rs",
            "domain/x",
        ];
        assert_eq!(found(" MAIN ", 9), all);
        assert_eq!(found("main", 2), all[..2]);
        assert_eq!(found("src/ma", 9), ["src/main.rs"]);
        // What an input shows while `문서` is typed key by key, and a syllable in its parts.
        for typed in ["ㅁ", "무", "문", "문ㅅ", "문서", "\u{1106}\u{116e}\u{11ab}"] {
            assert_eq!(found(typed, 9), ["문서"], "{typed}");
        }
        assert_eq!(found("뭇", 9), [""; 0]);
        // On a disk that keeps the parts of a letter, its name is still the parts.
        let parts = FilePath::new("\u{1100}\u{1161}").unwrap();
        assert_eq!(found("가", 9), [parts.as_str()]);
        assert_eq!(found(" ", 9), [""; 0]);
        assert_eq!(found("nothing", 9), [""; 0]);
    }
}
