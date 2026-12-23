//! The one seam to the session process: updates come in, commands go out.
//!
//! `piecrust-client` (M2a) will hold the other ends. Until then a test or the `gui-replay` example
//! does.

use std::sync::mpsc::{Receiver, SyncSender};
use std::time::SystemTime;

use piecrust_core::{Event, Session, Text};

/// The ends that the UI holds. When the other side drops `updates`, the connection is lost.
pub struct Link {
    pub updates: Receiver<Update>,
    /// The UI never waits here. A command that does not fit is reported to the user.
    pub commands: SyncSender<Command>,
}

pub enum Update {
    /// The UI is attached to this session. It replaces the one shown so far.
    Attached {
        workspace: Text,
        session: Box<Session>,
    },
    /// The next change of the attached session. The UI runs it through [`piecrust_core::step`]
    /// and drops the effects. Its own [`Command::Submit`] and [`Command::Abort`] come back this
    /// way too: the UI changes nothing before.
    Event(Event),
    /// Newest first.
    Sessions(Vec<SessionEntry>),
    /// The output of `git diff`, or nothing if nothing changed.
    Diff(Text),
}

pub struct SessionEntry {
    pub id: String,
    pub workspace: Text,
    pub first_prompt: Text,
    pub last_used: SystemTime,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Submit(String),
    Abort,
    ListSessions,
    /// The id of a [`SessionEntry`]. Attaches to a running session and resumes an ended one.
    OpenSession(String),
    ShowDiff,
}
