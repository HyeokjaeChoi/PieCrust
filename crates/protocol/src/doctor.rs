//! What a diagnosis of this machine says. `piecrust-session --doctor` writes it as JSON, and both
//! UIs and `piecrust doctor` show it. It never goes over the socket of a session.

use piecrust_core::Text;
use serde::{Deserialize, Serialize};

/// One thing that was looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub name: Text,
    pub health: Health,
    /// What was found.
    pub said: Text,
    /// What the user can do about it.
    pub fix: Option<Text>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Health {
    Ok,
    /// It could not be looked at, or a session starts without it.
    Warn,
    /// A session does not start, or lacks what it is for.
    Fail,
}

impl Health {
    pub fn words(self) -> &'static str {
        match self {
            Self::Ok => "정상",
            Self::Warn => "주의",
            Self::Fail => "문제",
        }
    }
}
