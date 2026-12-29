//! What the session process and `features/aside` of the extension say to each other about side
//! questions of the user.

use serde::{Deserialize, Deserializer, Serialize};

use crate::rpc::to_extension;

/// The state of the extension in which it answers.
pub const KEY: &str = "aside";

/// The lines that put this question to the extension.
/// The id travels as a JSON string because JavaScript numbers lose precision past `2^53 - 1`.
pub fn put(id: u64, question: &str) -> Vec<u8> {
    #[derive(Serialize)]
    struct Put<'a> {
        id: String,
        question: &'a str,
    }
    let id = id.to_string();
    let put = serde_json::to_string(&Put { id, question }).unwrap_or_default();
    to_extension(&format!("/piecrust-aside {put}"))
}

/// The lines that stop its answer.
pub fn stop(id: u64) -> Vec<u8> {
    to_extension(&format!("/piecrust-aside-stop {id}"))
}

fn id_from_string<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    let text = String::deserialize(deserializer)?;
    text.parse().map_err(serde::de::Error::custom)
}

/// What the extension says of one. Code inside can say it too, of any.
#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct Said {
    #[serde(deserialize_with = "id_from_string")]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp32_side_question_id_loses_digits_in_json() {
        let max = u64::MAX;
        let sent = String::from_utf8(put(max, "why?")).unwrap();
        assert!(sent.contains(&format!(r#"\"id\":\"{max}\""#)), "{sent}");
        let note = format!(r#"{{"id":"{max}","state":"done","answer":"ok","why":""}}"#);
        assert_eq!(
            said(&note),
            Some(Said {
                id: max,
                state: Says::Done,
                answer: "ok".to_owned(),
                why: String::new(),
            })
        );
        // Raw JSON numbers are refused so precision cannot be lost silently.
        let numeric = format!(r#"{{"id":{max},"state":"done","answer":"ok","why":""}}"#);
        assert_eq!(said(&numeric), None);
    }
}
