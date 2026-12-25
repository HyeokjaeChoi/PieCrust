//! A new session that begins with the conversation of a running one before one of the user's
//! messages. The earlier session stays as it is.

use piecrust_core::ItemId;
use serde::{Deserialize, Serialize};

use crate::SessionId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    /// Of the new session. The UI chooses it, so that asking twice makes one session.
    pub id: SessionId,
    /// The message of the user that the new conversation ends before.
    pub before: ItemId,
}
