//! What a UI does with the sessions that are kept, whether or not a process runs them:
//! `piecrust-session --kept` reads one [`Kept`] as JSON from its stdin and writes the
//! [`KeptAnswer`] to its stdout. No connection to a session has any of this, so it has no part in
//! [`PROTOCOL`](crate::PROTOCOL): the UI starts the program that lies beside it.

use piecrust_core::Text;
use serde::{Deserialize, Serialize};

use crate::SessionId;
use crate::points::Lost;

/// Bytes of a [`Kept`] in JSON.
pub const MAX_KEPT: usize = 64 << 10;
/// Characters of the name of a session. What comes after them is left out.
pub const MAX_NAME: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Kept {
    /// Gives the session this name. With nothing in it the first prompt names the session again.
    Rename { id: SessionId, name: String },
    /// What the user has to know before [`Delete`](Self::Delete).
    Weigh(SessionId),
    /// Deletes everything that is kept of the session: the conversation, the git directory of its
    /// own, and the record of the approvals. `told` is what the user was told, as
    /// [`Weighed`](KeptAnswer::Weighed) said it. If more would be lost by now, nothing is deleted
    /// and the new count comes back.
    Delete { id: SessionId, told: Weighed },
    /// Looks for these words in the names of all sessions and in what was said and done in them.
    Search(String),
    /// Writes the conversation as Markdown into a new file at this absolute path, which the user
    /// chose. It never writes over anything.
    Export { id: SessionId, file: String },
    /// Makes a session of this workspace from the conversation of another tool in this file, which
    /// the user picked. The file is only read.
    Import { workspace: String, file: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum KeptAnswer {
    Renamed,
    Weighed(Weighed),
    /// It is gone. The lines are for the user.
    Deleted(Vec<Text>),
    /// The sessions with the words in them, the last used first.
    Hits {
        hits: Vec<Hit>,
        /// Sessions that were not looked through to the end. There may be words in them.
        unread: u32,
    },
    /// The path of the file that was written.
    Exported(Text),
    /// The new session, which opening continues.
    Imported(SessionId),
    /// Nothing was done. A sentence for the user.
    Refused(Text),
}

/// What is lost with a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weighed {
    /// How many commits, and changes put aside with `git stash`, are nowhere but in the session.
    /// They were counted in files that code inside the sandbox has written. `None` if they could
    /// not be counted: there may be some.
    pub commits: Option<u32>,
    pub ways_back: Lost,
    /// The session has a folder of its own that goes too: no other session works there, and git
    /// would lose nothing else of the user's with it.
    pub folder: Option<LostFolder>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LostFolder {
    /// Files that are not as the last commit of its branch has them, in it or staged, without
    /// those that git ignores. `None` if not everything in it could be looked at: then nothing is
    /// known of `repositories` either.
    pub changes: Option<u32>,
    /// Repositories of their own in it, such as submodules that were checked out. Their settings
    /// may name programs, so nobody has looked into them: there may be work in each.
    pub repositories: u32,
    /// Tells these repositories, and the state of their files, from any others.
    pub stamp: u64,
    /// A rebase, a merge or a cherry-pick was begun and not finished. git may have put changes
    /// aside for it.
    pub is_unfinished: bool,
    /// The repository that it belongs to is gone or cannot be read, so nobody knows whether a
    /// branch has its commits.
    pub is_cut_off: bool,
}

/// Without a way back.
impl From<Option<u32>> for Weighed {
    fn from(commits: Option<u32>) -> Self {
        Self {
            commits,
            ways_back: Lost::default(),
            folder: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hit {
    pub id: SessionId,
    /// The last line with the words in it. `None` if only the name has them.
    pub line: Option<Text>,
}
