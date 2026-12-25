//! What a UI does with the sessions that are kept, whether or not a process runs them:
//! `piecrust-session --kept` reads one [`Kept`] as JSON from its stdin and writes the
//! [`KeptAnswer`] to its stdout. No connection to a session has any of this, so it has no part in
//! [`PROTOCOL`](crate::PROTOCOL): the UI starts the program that lies beside it.

use piecrust_core::Text;
use serde::{Deserialize, Serialize};

use crate::SessionId;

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
    Delete { id: SessionId, told: Option<u32> },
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
    /// How many commits, and changes put aside with `git stash`, are nowhere but in the session.
    /// They were counted in files that code inside the sandbox has written. `None` if they could
    /// not be counted: there may be some.
    Weighed(Option<u32>),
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hit {
    pub id: SessionId,
    /// The last line with the words in it. `None` if only the name has them.
    pub line: Option<Text>,
}
