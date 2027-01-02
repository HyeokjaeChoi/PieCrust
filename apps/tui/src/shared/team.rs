//! What the app keeps of the parts of the session on the screen, also while their page is closed.

use std::collections::BTreeMap;

use piecrust_client::parts::{self, Part};
use piecrust_client::{SessionEntry, SessionId};
use piecrust_core::{Session, Text};

#[derive(Debug, Default, Clone)]
pub(crate) struct Team {
    /// The session on the screen.
    pub(crate) lead: String,
    /// The newest proposal of its conversation.
    pub(crate) proposal: Option<Vec<Part>>,
    /// The runs that are over, after each of which a start may mean something else.
    pub(crate) turns: u64,
    /// The parts in the last list of sessions, of whatever lead.
    pub(crate) entries: Vec<SessionEntry>,
    /// Why a part did not start.
    pub(crate) errors: BTreeMap<SessionId, Text>,
    /// A start has no answer yet.
    pub(crate) starting: bool,
    /// Why the last start made nothing.
    pub(crate) trouble: Option<Text>,
}

impl Team {
    pub(crate) fn runs(&self) -> bool {
        parts::running(&self.entries, &self.lead).next().is_some()
    }

    pub(crate) fn reads(&mut self, session: &Session) {
        self.proposal = parts::proposal(session);
    }
}
