//! One line of pi's own record of a session: a JSONL file of version 3, which code in the sandbox
//! writes.

use std::borrow::Cow;

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::rpc::{content_text, replace_lone_surrogates};

#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub kind: EntryKind,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A message of the user: the text that `Event::UserMessage` gave of it, and the bytes of its
    /// images in base64.
    User {
        text: String,
        images: usize,
    },
    /// Told of a conversation with another tool, as [`record`](crate::record) writes it.
    Imported,
    /// The messages before the entry of this id are summarized. It is its own if all are.
    Compaction {
        kept: String,
    },
    Other,
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
    id: String,
    #[serde(rename = "customType")]
    custom: Option<String>,
    #[serde(rename = "firstKeptEntryId")]
    kept: Option<String>,
    #[serde(borrow)]
    message: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow)]
    role: Cow<'a, str>,
    #[serde(borrow)]
    content: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Part<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
    /// Of an image.
    #[serde(borrow)]
    data: Option<Cow<'a, str>>,
}

/// `None` for a line that is no entry with an id, such as one that cannot be read.
pub fn entry(line: &[u8]) -> Option<Entry> {
    let line = replace_lone_surrogates(std::str::from_utf8(line).ok()?);
    let line: Line<'_> = serde_json::from_str(&line).ok()?;
    let kind = match line.kind.as_ref() {
        "message" => line.message.and_then(user).unwrap_or(EntryKind::Other),
        "custom_message" if line.custom.as_deref() == Some("imported") => EntryKind::Imported,
        "compaction" => line
            .kept
            .map_or(EntryKind::Other, |kept| EntryKind::Compaction { kept }),
        _ => EntryKind::Other,
    };
    Some(Entry { id: line.id, kind })
}

fn user(message: &RawValue) -> Option<EntryKind> {
    let message: Message<'_> = serde_json::from_str(message.get()).ok()?;
    if message.role != "user" {
        return None;
    }
    // What this does not take is no event either.
    let text = content_text(message.content, false, "message").ok()?;
    let parts = message.content.map(RawValue::get);
    let parts: Vec<Part<'_>> = parts
        .and_then(|parts| serde_json::from_str(parts).ok())
        .unwrap_or_default();
    let images = parts.iter().filter(|part| part.kind == "image");
    let images = images.filter_map(|part| Some(part.data.as_ref()?.len()));
    Some(EntryKind::User {
        text,
        images: images.sum(),
    })
}

#[cfg(test)]
mod tests {
    use piecrust_core::Event;

    use super::*;
    use crate::Decoder;

    #[test]
    fn cp21_branch_reads_the_record_otherwise_than_it_is() {
        let read = |line: &str| entry(line.as_bytes()).map(|entry| (entry.id, entry.kind));
        let of = |id: &str, kind| Some((id.to_owned(), kind));
        let user = |text: &str, images| EntryKind::User {
            text: text.to_owned(),
            images,
        };
        let message = |role: &str, content: &str| {
            format!(
                r#"{{"type":"message","id":"a1","parentId":null,"message":{{"role":"{role}","content":{content}}}}}"#
            )
        };
        // A list of parts, a string, and half of a pair of surrogates.
        let parts = r#"[{"type":"text","text":"one"},{"type":"image","data":"AAAA","mimeType":"image/png"},{"type":"text","text":"two"},{"type":"image","data":"BB","mimeType":"image/png"}]"#;
        for (content, text, images) in [
            (parts, "one\n[image]\ntwo\n[image]", 6),
            // The words of a hook are no words of the user, and nothing gives them back.
            (
                r#"[{"type":"text","text":"see"},{"type":"text","text":"[Hook x] add","hook":"x"}]"#,
                "see",
                0,
            ),
            (r#""plain""#, "plain", 0),
            (r#""cut \ud83d""#, "cut \u{fffd}", 0),
        ] {
            assert_eq!(
                read(&message("user", content)),
                of("a1", user(text, images))
            );
            // The same words as the UI got.
            let event = format!(
                "{{\"type\":\"message_end\",\"message\":{{\"role\":\"user\",\"content\":{content}}}}}\n"
            );
            let heard = Decoder::default().feed(event.as_bytes());
            assert_eq!(heard, [Ok(Event::UserMessage(text.to_owned()))]);
        }
        assert_eq!(
            read(&message("assistant", r#""x""#)),
            of("a1", EntryKind::Other)
        );
        assert_eq!(read(&message("user", "7")), of("a1", EntryKind::Other));

        let custom = |custom: &str| {
            format!(
                r#"{{"type":"custom_message","id":"b2","customType":"{custom}","content":"x"}}"#
            )
        };
        assert_eq!(read(&custom("imported")), of("b2", EntryKind::Imported));
        assert_eq!(read(&custom("plan")), of("b2", EntryKind::Other));
        let compaction = r#"{"type":"compaction","id":"c3","summary":"s","firstKeptEntryId":"a1","tokensBefore":1}"#;
        let kept = "a1".to_owned();
        assert_eq!(read(compaction), of("c3", EntryKind::Compaction { kept }));
        let header = r#"{"type":"session","version":3,"id":"0123","cwd":"/w"}"#;
        assert_eq!(read(header), of("0123", EntryKind::Other));

        for broken in [
            "",
            "{",
            "[1]",
            r#"{"type":"message"}"#,
            r#"{"type":"message","id":7}"#,
        ] {
            assert_eq!(entry(broken.as_bytes()), None, "{broken}");
        }
        assert_eq!(entry(b"{\"type\":\"message\",\"id\":\"\xff\"}"), None);
    }

    #[test]
    fn cp21_branch_does_not_know_what_import_wrote() {
        let mut session = piecrust_core::Session::default();
        piecrust_core::step(&mut session, Event::UserMessage("hi".into()));
        let record = crate::record(&session, "0123456789abcdef", "/w");
        let kinds = record.lines().skip(1).map(|line| entry(line.as_bytes()));
        let kinds: Vec<_> = kinds.map(|entry| entry.map(|entry| entry.kind)).collect();
        assert_eq!(kinds, [(); 2].map(|()| Some(EntryKind::Imported)));
    }
}
