//! The files of the workspace as they were before a message of the user, and how to put them back.
//! They were taken outside, where the session does not reach. Which of them the agent's editing
//! tools changed is what the agent says, and decides only what is chosen first.

use piecrust_core::{FilePath, ItemId, Text};
use serde::{Deserialize, Serialize};

/// How the announcement ends that says what came of putting files back, if there is a way back. A
/// UI knows it by this, to offer that way beside it.
pub const WAY_BACK: &str = "되돌리기 전의 파일은 30일 동안 남습니다";
/// That way: the files as they were before they were put back.
pub const REVIVE: &str = "되돌린 파일을 다시 살리기";

/// Which files are meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum At {
    /// As they were before the agent got this message.
    Message(ItemId),
    /// As they were before files were put back. The number is that of a [`WayBack`].
    Restore(u64),
}

impl At {
    /// The line above the files of its list.
    pub fn heading(self) -> &'static str {
        match self {
            Self::Message(_) => "되돌리면 파일이 이렇게 바뀝니다",
            Self::Restore(_) => "다시 살리면 파일이 이렇게 바뀝니다",
        }
    }
}

/// What stands by the yes. None if no chosen file goes.
pub fn warning(goes: usize) -> Option<String> {
    (goes > 0).then(|| format!("파일 {goes}개가 지워집니다"))
}

/// What putting them back would do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// Stand for the files then and now in a [`Restore`].
    pub then: String,
    pub now: String,
    /// In order.
    pub files: Vec<Listed>,
    /// How many more stay as they are because their names cannot be shown.
    pub nameless: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listed {
    pub path: FilePath,
    pub effect: Effect,
    pub mark: Mark,
}

/// What becomes of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    /// It gets its earlier content.
    Changes,
    /// It is gone, and is there again.
    Returns,
    /// It was not there then, and goes.
    Goes,
}

impl Effect {
    /// What will happen to the file, if it is put back. `at` says which list it is of.
    pub fn words(self, at: At) -> &'static str {
        match (self, at) {
            (Self::Changes, At::Message(_)) => "이전 내용으로",
            (Self::Changes, At::Restore(_)) => "되돌리기 전 내용으로",
            (Self::Returns, _) => "다시 생깁니다",
            (Self::Goes, _) => "지워집니다",
        }
    }
}

impl Listed {
    /// What will happen to the file. To one that nobody can choose, nothing.
    pub fn words(&self, at: At) -> &'static str {
        match self.mark {
            Mark::Stays(_) => "그대로 둡니다",
            _ => self.effect.words(at),
        }
    }

    /// Whether putting it back deletes it, so that it is marked as that.
    pub fn deletes(&self) -> bool {
        self.effect == Effect::Goes && !matches!(self.mark, Mark::Stays(_))
    }
}

/// Whether a file is chosen before the user has looked, and if not, why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mark {
    Chosen,
    /// The user can choose it.
    Offered(Text),
    /// Nobody can.
    Stays(Text),
}

/// The files that the user has chosen of a [`Look`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Restore {
    pub then: String,
    pub now: String,
    pub files: Vec<FilePath>,
}

/// One time that files were put back, which can be undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WayBack {
    pub run: u64,
    /// How many were chosen then.
    pub files: u32,
    /// When, and how long this is possible, in seconds since 1970.
    pub at: u64,
    pub until: u64,
}

/// The ways back that go with a session that is deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lost {
    pub ways: u32,
    /// What they take on the disk that nothing else needs, if that could be found out.
    pub bytes: Option<u64>,
    /// How long the last of them would stay, in seconds since 1970.
    pub until: u64,
}

/// All of them, the newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaysBack {
    pub ways: Vec<WayBack>,
    /// What they take on the disk that nothing else needs.
    pub bytes: u64,
}
