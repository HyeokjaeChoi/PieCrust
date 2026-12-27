//! What the session process and `features/aside` of the extension say to each other about side
//! questions of the user.

use serde::{Deserialize, Serialize};

use crate::rpc::to_extension;

/// The state of the extension in which it answers.
pub const KEY: &str = "aside";

/// The lines that put this question to the extension.
pub fn put(id: u64, question: &str) -> Vec<u8> {
    #[derive(Serialize)]
    struct Put<'a> {
        id: u64,
        question: &'a str,
    }
    let put = serde_json::to_string(&Put { id, question }).unwrap_or_default();
    to_extension(&format!("/piecrust-aside {put}"))
}

/// The lines that stop its answer.
pub fn stop(id: u64) -> Vec<u8> {
    to_extension(&format!("/piecrust-aside-stop {id}"))
}

/// What the extension says of one. Code inside can say it too, of any.
#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct Said {
    pub id: u64,
    pub state: Says,
    /// All of the answer so far.
    pub answer: String,
    /// Why it failed.
    pub why: String,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Says {
    Answers,
    Done,
    Cut,
    Failed,
}

/// `None` if it is not what the extension writes.
pub fn said(note: &str) -> Option<Said> {
    serde_json::from_str(note).ok()
}
