//! What both UIs show of the notes that the user keeps for a workspace: the kept ones, what the
//! agent proposes in this session, and when a button of theirs counts.
//!
//! A proposal is a call of the tool `remember` in the conversation, so whatever runs inside can
//! make one up. It is shown as the literal characters that would be kept, and only the user keeps
//! it.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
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
/// Above the kept notes: where the list comes from is not where its words come from.
pub const KEPT_ARE: &str = "목록은 샌드박스 밖에서 읽었고, 글은 에이전트가 쓴 것입니다.";
/// Until all of a proposal has been on the screen.
pub const UNREAD: &str = "끝까지 읽어야 저장할 수 있습니다";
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

/// What stands below the proposals if there are more.
pub fn waiting(more: usize) -> String {
    format!("{more}개가 더 있습니다. 앞의 것을 저장하거나 치우면 보입니다")
}

/// What this session proposes, each text once, without what the user has put away.
pub fn proposals(session: &Session, memory: &Memory, put_away: &BTreeSet<String>) -> Proposals {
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
        // What the JSON escaped is made safe to draw only now. What is around it cannot be seen,
        // so it goes: what is shown is what is kept.
        let text = Text::new(Text::new(text).as_str().trim());
        if text.as_str().is_empty()
            || put_away.contains(text.as_str())
            || !seen.insert(text.as_str().to_owned())
        {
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

/// How much of a proposal has been on the screen, from its start and without a gap.
#[derive(Debug, Default)]
struct Read {
    layout: [usize; 2],
    reached: usize,
    whole: bool,
}

/// Follows what is on the screen of the notes, so that a press never means something else than
/// what the user saw: nothing is taken just after the list has moved, and no note is kept before
/// all of it was on the screen.
#[derive(Debug, Default)]
pub struct Steady {
    /// Since when nothing has moved. `None` while nothing is on the screen.
    since: Option<Duration>,
    kept: Vec<Text>,
    proposed: Vec<Text>,
    read: BTreeMap<String, Read>,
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

    /// This part of a proposal is on the screen, measured from its start in units of the UI's
    /// own. `layout` is its whole length in them, and whatever else decides what a unit holds,
    /// such as a width that it is wrapped at: after another layout it is read from its start
    /// again. One more or less is rounding. Gives whether all of it has been seen only now.
    pub fn seen(&mut self, text: &str, part: Range<usize>, layout: [usize; 2]) -> bool {
        if !self.read.contains_key(text) {
            self.read.insert(text.to_owned(), Read::default());
        }
        let Some(read) = self.read.get_mut(text).filter(|read| !read.whole) else {
            return false;
        };
        let other = |(before, now): (&usize, &usize)| before.abs_diff(*now) > 1;
        if read.layout.iter().zip(&layout).any(other) {
            read.reached = 0;
        }
        read.layout = layout;
        if part.start <= read.reached {
            read.reached = read.reached.max(part.end);
        }
        read.whole = read.reached >= layout[0];
        read.whole
    }

    /// Whether all of this proposal has been on the screen.
    pub fn read(&self, text: &str) -> bool {
        self.read.get(text).is_some_and(|read| read.whole)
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
        if !self.read(text) {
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
        let shown = proposals(&session, &Memory::default(), &BTreeSet::new()).shown;
        let text = &shown.first().unwrap().text;
        assert_eq!(text.as_str(), "a\u{fffd}b\u{fffd}c    end");
        // What goes out to be kept is drawn the same once more.
        assert_eq!(&Text::new(text.as_str()), text);
        // What has nothing to draw around it is not kept either.
        let session = calls(&[(TOOL, r#"{"text":"  ok \n\n"}"#, Some(false))]);
        let shown = proposals(&session, &Memory::default(), &BTreeSet::new()).shown;
        assert_eq!(shown.first().unwrap().text.as_str(), "ok");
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
            proposals(&session, &Memory::default(), &BTreeSet::new()),
            Proposals::default()
        );
    }

    #[test]
    fn cp17_proposals_move_or_hide_one_another() {
        let many: Vec<String> = (0..25).map(|at| format!("note {at}")).collect();
        let mut many: Vec<&str> = many.iter().map(String::as_str).collect();
        many.push("note 0");
        let session = proposed(&many);
        let before = proposals(&session, &Memory::default(), &BTreeSet::new());
        assert_eq!(before.shown.len(), SHOWN);
        assert_eq!(before.more, 5);
        // A kept one stays where it is, and the next comes in at the end.
        let after = proposals(&session, &kept(&["note 3"]), &BTreeSet::new());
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
    fn cp17_proposal_is_kept_before_all_of_it_was_on_the_screen() {
        let session = proposed(&["long"]);
        let memory = Memory::default();
        let mut steady = Steady::default();
        let shown = proposals(&session, &memory, &BTreeSet::new());
        steady.look(Duration::ZERO, &memory, &shown);
        let unread = |steady: &Steady| steady.keeps(10 * HOLD, "long") == Yes::Unread;
        assert!(unread(&steady));
        // Its end, and then its start: the middle was nowhere.
        assert!(!steady.seen("long", 60..100, [100, 0]));
        assert!(!steady.seen("long", 0..40, [100, 0]));
        assert!(unread(&steady));
        // What goes on from where it was seen counts, one row or one point at a time.
        assert!(!steady.seen("long", 40..59, [100, 0]));
        assert!(!steady.seen("long", 59..99, [100, 0]));
        assert!(steady.seen("long", 70..100, [100, 0]));
        assert_eq!(steady.keeps(HOLD / 2, "long"), Yes::TooEarly);
        assert_eq!(steady.keeps(HOLD, "long"), Yes::Counts);
        // Once read it stays read, whatever the layout does.
        assert!(!steady.seen("long", 0..1, [500, 0]) && steady.read("long"));
        // Before that, another layout starts over, and a point of rounding does not.
        assert!(!steady.seen("other", 0..50, [100, 300]));
        assert!(!steady.seen("other", 50..60, [101, 300]));
        assert!(!steady.seen("other", 60..100, [120, 250]));
        assert!(!steady.read("other"));
        assert!(steady.seen("other", 0..120, [120, 250]));
    }

    #[test]
    fn cp17_proposals_put_away_block_the_later_ones() {
        let many: Vec<String> = (0..22).map(|at| format!("note {at}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let session = proposed(&many);
        let put_away = BTreeSet::from(["note 0".to_owned()]);
        let found = proposals(&session, &Memory::default(), &put_away);
        assert_eq!(texts(&found).first(), Some(&("note 1", false)));
        assert_eq!(texts(&found).last(), Some(&("note 20", false)));
        assert_eq!(found.more, 1);
    }

    #[test]
    fn cp17_press_after_the_list_moved_counts() {
        let memory = Memory::default();
        let one = proposals(&proposed(&["a"]), &memory, &BTreeSet::new());
        let mut steady = Steady::default();
        assert!(!steady.still(10 * HOLD), "nothing is on the screen");
        steady.look(Duration::ZERO, &memory, &one);
        assert!(steady.still(HOLD));
        // A new one below moves nothing.
        let two = proposals(&proposed(&["a", "b"]), &memory, &BTreeSet::new());
        steady.look(HOLD, &memory, &two);
        assert!(steady.still(HOLD));
        // A note that is kept or forgotten moves what is under it.
        let memory = kept(&["a"]);
        steady.look(
            HOLD,
            &memory,
            &proposals(&proposed(&["a", "b"]), &memory, &BTreeSet::new()),
        );
        assert!(!steady.still(HOLD) && steady.still(2 * HOLD));
        // So does a proposal that goes, as the oldest items of a long conversation do.
        let memory = kept(&["a"]);
        steady.look(
            3 * HOLD,
            &memory,
            &proposals(&proposed(&["b"]), &memory, &BTreeSet::new()),
        );
        assert!(!steady.still(3 * HOLD));
        steady.away();
        assert!(!steady.still(9 * HOLD));
    }
}
