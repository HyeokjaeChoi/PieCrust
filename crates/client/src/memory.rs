//! What both UIs show of the notes that the user keeps for a workspace: the kept ones, what the
//! agent proposes in this session, and when a button of theirs counts.
//!
//! A proposal is a call of the tool `remember` in the conversation, so whatever runs inside can
//! make one up. It is shown as the literal characters that would be kept, and only the user keeps
//! it.

use std::collections::BTreeSet;
use std::time::Duration;

use piecrust_core::{Item, Session, Source, Sourced, Text, ToolState};
pub use piecrust_protocol::memory::{Memory, Note, Remember};
use time::{OffsetDateTime, UtcOffset};

use crate::Yes;

/// The tool of the extension that proposes.
const TOOL: &str = "remember";
/// Proposals that are not kept yet and are shown at once. The first come first, so that none
/// takes the place of another.
pub const SHOWN: usize = 20;
/// How long nothing must have moved before a button counts, as for an approval.
pub const HOLD: Duration = Duration::from_secs(1);

/// Above the proposals, always.
pub const WARNING: &str = "저장하면 다음에 여는 세션부터 이 폴더의 모든 대화에 들어갑니다. 비밀은 \
    넣지 마세요. 모델 제공자에게 전달됩니다.";
/// After a note was forgotten.
pub const FORGOTTEN: &str = "지운 글은 지금 열려 있는 세션과 제안한 대화에는 남아 있습니다.";
/// In place of the title of a session that is no longer in the list.
pub const DELETED_SESSION: &str = "지워진 세션";

/// A note that the agent proposes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub text: Text,
    /// It is kept already.
    pub kept: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Proposals {
    /// In the order in which they came. A new one is only ever added at the end.
    pub shown: Vec<Proposal>,
    /// How many more there are.
    pub more: usize,
}

impl Sourced for Proposals {
    const SOURCE: Source = Source::Inside;
}

/// What this session proposes, each text once.
pub fn proposals(session: &Session, memory: &Memory) -> Proposals {
    let mut found = Proposals::default();
    let mut seen = BTreeSet::new();
    let mut open = 0;
    for (_, item) in session.transcript().iter() {
        let Item::Tool(tool) = item else {
            continue;
        };
        if tool.name.as_str() != TOOL || tool.state != ToolState::Succeeded {
            continue;
        }
        let Ok(input) = serde_json::from_str::<serde_json::Value>(tool.input.as_str()) else {
            continue;
        };
        let Some(text) = input.get("text").and_then(serde_json::Value::as_str) else {
            continue;
        };
        // What the JSON escaped is made safe to draw only now.
        let text = Text::new(text);
        if text.as_str().trim().is_empty() || !seen.insert(text.as_str().to_owned()) {
            continue;
        }
        // Once the list is full, all that follows waits, so that nothing comes in between.
        if open == SHOWN {
            found.more += 1;
            continue;
        }
        let kept = memory.entries.iter().any(|note| note.text == text);
        open += usize::from(!kept);
        found.shown.push(Proposal { text, kept });
    }
    found
}

/// Follows what is on the screen of the notes, so that a press never means something else than
/// what the user saw: nothing is taken just after the list has moved, and no note is kept before
/// its end was on the screen.
#[derive(Debug, Default)]
pub struct Steady {
    /// Since when nothing has moved. `None` while nothing is on the screen.
    since: Option<Duration>,
    kept: Vec<Text>,
    proposed: Vec<Text>,
    /// Proposals whose last line has been on the screen.
    read: BTreeSet<String>,
}

impl Steady {
    /// Call it with what is about to be drawn. Every time is that of the UI's own clock. A new
    /// proposal at the end moves nothing; everything else does.
    pub fn look(&mut self, now: Duration, memory: &Memory, proposals: &Proposals) {
        let kept: Vec<Text> = memory
            .entries
            .iter()
            .map(|note| note.text.clone())
            .collect();
        let shown = proposals.shown.iter();
        let proposed: Vec<Text> = shown.map(|proposal| proposal.text.clone()).collect();
        if self.since.is_none() || kept != self.kept || !proposed.starts_with(&self.proposed) {
            self.since = Some(now);
        }
        (self.kept, self.proposed) = (kept, proposed);
    }

    /// The list is not on the screen any more.
    pub fn away(&mut self) {
        self.since = None;
    }

    /// The last line of this proposal is on the screen.
    pub fn seen(&mut self, text: &str) {
        if !self.read.contains(text) {
            self.read.insert(text.to_owned());
        }
    }

    /// When a button counts. Draw a frame then.
    pub fn opens_at(&self) -> Option<Duration> {
        Some(self.since? + HOLD)
    }

    /// Whether nothing has moved for long enough.
    pub fn still(&self, now: Duration) -> bool {
        self.opens_at().is_some_and(|at| now >= at)
    }

    /// Whether this proposal may be kept now.
    pub fn keeps(&self, now: Duration, text: &str) -> Yes {
        if !self.read.contains(text) {
            Yes::Unread
        } else if !self.still(now) {
            Yes::TooEarly
        } else {
            Yes::Counts
        }
    }
}

/// What is left, for the user.
pub fn room(memory: &Memory) -> String {
    let tenths = memory.room * 10 / 1024;
    format!("남은 공간 {}.{} KiB", tenths / 10, tenths % 10)
}

/// The day, where the user is, of seconds since 1970.
pub fn day(seconds: u64) -> String {
    let at = i64::try_from(seconds).ok();
    let at = at.and_then(|at| OffsetDateTime::from_unix_timestamp(at).ok());
    let at = at.unwrap_or(OffsetDateTime::UNIX_EPOCH);
    let at = UtcOffset::local_offset_at(at).map_or(at, |offset| at.to_offset(offset));
    format!("{}-{:02}-{:02}", at.year(), u8::from(at.month()), at.day())
}

#[cfg(test)]
mod tests {
    use piecrust_core::{Block, Event, MessageEnd, step};
    use piecrust_protocol::SessionId;

    use super::*;

    /// A conversation in which the model called these tools with these inputs.
    fn calls(calls: &[(&str, &str, Option<bool>)]) -> Session {
        let mut session = Session::default();
        for (at, (name, input, failed)) in calls.iter().enumerate() {
            let call = at.to_string();
            let block = Block::Tool {
                call: call.clone(),
                name: (*name).into(),
                input: (*input).into(),
            };
            let mut events = vec![
                Event::MessageStarted,
                Event::MessageFinished {
                    blocks: vec![block],
                    end: MessageEnd::Complete,
                },
                Event::ToolStarted {
                    call: call.clone(),
                    name: (*name).into(),
                    input: (*input).into(),
                },
            ];
            events.extend(failed.map(|failed| Event::ToolFinished {
                call,
                output: String::new(),
                failed,
            }));
            for event in events {
                step(&mut session, event);
            }
        }
        session
    }

    fn proposed(texts: &[&str]) -> Session {
        let inputs: Vec<String> = texts
            .iter()
            .map(|text| serde_json::json!({ "text": text }).to_string())
            .collect();
        let each: Vec<_> = inputs
            .iter()
            .map(|input| (TOOL, input.as_str(), Some(false)))
            .collect();
        calls(&each)
    }

    fn kept(texts: &[&str]) -> Memory {
        let note = |text: &&str| Note {
            text: Text::new(text),
            session: SessionId::new(1),
            kept: 1,
        };
        Memory {
            entries: texts.iter().map(note).collect(),
            room: 0,
        }
    }

    fn texts(proposals: &Proposals) -> Vec<(&str, bool)> {
        let each = proposals.shown.iter();
        each.map(|p| (p.text.as_str(), p.kept)).collect()
    }

    #[test]
    fn cp17_kept_text_is_not_what_was_shown() {
        // Escaped in the JSON, so the transcript did not see them.
        let hidden = r#"{"text":"a\u200bb\u202ec\tend"}"#;
        let session = calls(&[(TOOL, hidden, Some(false))]);
        let shown = proposals(&session, &Memory::default()).shown;
        let text = &shown.first().unwrap().text;
        assert_eq!(text.as_str(), "a\u{fffd}b\u{fffd}c    end");
        // What goes out to be kept is drawn the same once more.
        assert_eq!(&Text::new(text.as_str()), text);
    }

    #[test]
    fn cp17_proposal_is_one_that_no_call_of_the_tool_made() {
        let ok = r#"{"text":"x"}"#;
        let session = calls(&[
            ("bash", ok, Some(false)),
            (TOOL, ok, Some(true)),
            (TOOL, ok, None),
            (TOOL, "{", Some(false)),
            (TOOL, r#"{"text":7}"#, Some(false)),
            (TOOL, r#"{"text":"  "}"#, Some(false)),
        ]);
        assert_eq!(
            proposals(&session, &Memory::default()),
            Proposals::default()
        );
    }

    #[test]
    fn cp17_proposals_move_or_hide_one_another() {
        let many: Vec<String> = (0..25).map(|at| format!("note {at}")).collect();
        let mut many: Vec<&str> = many.iter().map(String::as_str).collect();
        many.push("note 0");
        let session = proposed(&many);
        let before = proposals(&session, &Memory::default());
        assert_eq!(before.shown.len(), SHOWN);
        assert_eq!(before.more, 5);
        // A kept one stays where it is, and the next comes in at the end.
        let after = proposals(&session, &kept(&["note 3"]));
        assert_eq!(after.shown.len(), SHOWN + 1);
        assert_eq!(after.more, 4);
        assert_eq!(after.shown.get(3).map(|p| p.kept), Some(true));
        let firsts = |p: &Proposals| {
            texts(p)
                .iter()
                .map(|(text, _)| (*text).to_owned())
                .take(SHOWN)
                .collect::<Vec<_>>()
        };
        assert_eq!(firsts(&before), firsts(&after));
    }

    #[test]
    fn cp17_proposal_is_kept_before_its_end_was_on_the_screen() {
        let session = proposed(&["long"]);
        let memory = Memory::default();
        let mut steady = Steady::default();
        steady.look(Duration::ZERO, &memory, &proposals(&session, &memory));
        assert_eq!(steady.keeps(10 * HOLD, "long"), Yes::Unread);
        steady.seen("long");
        assert_eq!(steady.keeps(HOLD / 2, "long"), Yes::TooEarly);
        assert_eq!(steady.keeps(HOLD, "long"), Yes::Counts);
    }

    #[test]
    fn cp17_press_after_the_list_moved_counts() {
        let memory = Memory::default();
        let one = proposals(&proposed(&["a"]), &memory);
        let mut steady = Steady::default();
        assert!(!steady.still(10 * HOLD), "nothing is on the screen");
        steady.look(Duration::ZERO, &memory, &one);
        assert!(steady.still(HOLD));
        // A new one below moves nothing.
        let two = proposals(&proposed(&["a", "b"]), &memory);
        steady.look(HOLD, &memory, &two);
        assert!(steady.still(HOLD));
        // A note that is kept or forgotten moves what is under it.
        let memory = kept(&["a"]);
        steady.look(HOLD, &memory, &proposals(&proposed(&["a", "b"]), &memory));
        assert!(!steady.still(HOLD) && steady.still(2 * HOLD));
        // So does a proposal that goes, as the oldest items of a long conversation do.
        let memory = kept(&["a"]);
        steady.look(3 * HOLD, &memory, &proposals(&proposed(&["b"]), &memory));
        assert!(!steady.still(3 * HOLD));
        steady.away();
        assert!(!steady.still(9 * HOLD));
    }
}
