//! The approval journal as text, and what a new session process concludes from the one that it
//! finds.
//!
//! Nothing read here starts anything. A push or host command with an intent and no result ran or
//! may have run: it is unknown, it is shown as such ([`Approvals::unknown`]), and it is never
//! carried out by itself. An open host ended with the process that opened it, so its intent says
//! only that somebody approved it. Requests that had no answer yet are not in the journal, and
//! are gone.
//!
//! # The format
//!
//! One record per line, only ever added at the end:
//!
//! ```text
//! <checksum> start   <process>
//! <checksum> intent  <process> <number> push    <repository> <branch> <old> <new> <bytes of the pack>
//! <checksum> intent  <process> <number> command <workspace|empty> <found path> <real path> <argument>...
//! <checksum> intent  <process> <number> host    <host>
//! <checksum> result  <process> <number> <succeeded|failed|cut-aborted|cut-abandoned|aborted|abandoned>
//! ```
//!
//! Fields are separated by a tab. In a field, a backslash and a line feed are written `\\` and
//! `\n`, and nothing that is stored can hold a tab. The checksum finds damage, not forgery: the file lies where the sandbox cannot
//! write. A line counts only if writing its record again gives the same bytes.
//!
//! # What is refused
//!
//! A write that was cut short can damage the last line only, and it was never reported as
//! written. So a last line whose checksum is wrong is dropped, and [`Past::intact`] ends before
//! it. Everything else that cannot be read, or that this module never writes in that place,
//! refuses the whole journal: a result without its intent, an ID that comes twice, a record of a
//! newer PieCrust. After an update that adds a kind of record, the older build no longer opens
//! the sessions of the newer one.
//!
//! A last line that was written in full and that the disk damages **later** looks the same as one
//! that was cut short, and is dropped too. If it was an intent, something that ran is no longer
//! called unknown. If it was a start, the next process gets a number that was taken: its request
//! IDs come a second time, and an answer that a UI still has from the earlier process fits a new
//! request. Nothing here can tell the two apart.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use crate::Policy;
use crate::approval::{Action, Approvals, Conclusion, Outcome, RequestId, Stop};

/// What the journal is told while the session runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Intent {
        id: RequestId,
        action: Action,
    },
    Result {
        id: RequestId,
        conclusion: Conclusion,
    },
}

/// What earlier session processes left behind, and the number of the new one. It has no `Clone`:
/// two states from one of these would give out the same request IDs.
///
/// ```compile_fail,E0599
/// # fn twice(past: piecrust_policy::recovery::Past) {
/// let another = past.clone();
/// # }
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct Past {
    process: NonZeroU64,
    unknown: BTreeMap<RequestId, Action>,
    intact: usize,
}

/// The journal cannot be read from this byte on. No session starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable {
    pub at: usize,
}

/// Reads a journal. An empty one is a session that never ran.
pub fn read(journal: &[u8]) -> Result<Past, Unreadable> {
    let mut last_process = 0;
    // `None` once there is a result.
    let mut intents: BTreeMap<RequestId, Option<Action>> = BTreeMap::new();
    let mut intact = 0;
    for bytes in journal.split_inclusive(|&byte| byte == b'\n') {
        let end = intact + bytes.len();
        let refused = Err(Unreadable { at: intact });
        let Some(line) = Line::parse(bytes) else {
            if end == journal.len() && !is_whole(bytes) {
                break;
            }
            return refused;
        };
        let in_place = match line {
            // The same number again is a repair of the journal, see `Past::start`.
            Line::Start(process) => {
                let in_place = process.get() >= last_process;
                last_process = process.get();
                in_place
            }
            Line::Record(Record::Intent { id, action }) => {
                last_process != 0
                    && id.process == last_process
                    && intents.insert(id, Some(action)).is_none()
            }
            Line::Record(Record::Result { id, .. }) => {
                id.process == last_process
                    && intents.get_mut(&id).is_some_and(|a| a.take().is_some())
            }
        };
        if !in_place {
            return refused;
        }
        intact = end;
    }
    let process = last_process.checked_add(1).and_then(NonZeroU64::new);
    let may_have_run = |action: &Action| match action {
        Action::Push(_) | Action::HostCommand(_) => true,
        Action::OpenHost(_) => false,
    };
    Ok(Past {
        process: process.ok_or(Unreadable { at: intact })?,
        unknown: intents
            .into_iter()
            .filter_map(|(id, action)| Some((id, action.filter(may_have_run)?)))
            .collect(),
        intact,
    })
}

/// The state of a new session process, from the policy file and the journal alone.
///
/// Its request IDs repeat no earlier one, on one condition: [`Past::start`] is on the disk
/// before the first ID leaves this process.
pub fn recover(past: Past, policy: &Policy) -> Approvals {
    Approvals::new(past.process.get(), policy.host_rules(), past.unknown)
}

impl Past {
    /// The record that takes the number of the new process, so that no later one gets it. Write
    /// it first, at [`intact`](Self::intact). After a failed write, writing it again shows that
    /// the journal can be written, and says nothing new.
    pub fn start(&self) -> String {
        Line::Start(self.process).to_text()
    }

    /// The number of bytes from the start of the journal that can be read. What follows is a
    /// write that was cut short: cut it off before writing anything.
    pub fn intact(&self) -> usize {
        self.intact
    }
}

impl Record {
    /// The line to add to the journal, with its line feed.
    pub fn to_text(&self) -> String {
        Line::Record(self.clone()).to_text()
    }
}

#[derive(Debug)]
enum Line {
    Start(NonZeroU64),
    Record(Record),
}

impl Line {
    fn to_text(&self) -> String {
        let id = |id: &RequestId| [id.process.to_string(), id.number.to_string()];
        let mut fields = Vec::new();
        match self {
            Self::Start(process) => fields.extend(["start".to_owned(), process.to_string()]),
            Self::Record(Record::Intent { id: of, action }) => {
                fields.push("intent".to_owned());
                fields.extend(id(of));
                fields.extend(action.fields().iter().map(|f| escape(f)));
            }
            Self::Record(Record::Result { id: of, conclusion }) => {
                fields.push("result".to_owned());
                fields.extend(id(of));
                fields.push(word(*conclusion).to_owned());
            }
        }
        let body = fields.join("\t");
        format!("{:016x} {body}\n", checksum(body.as_bytes()))
    }

    /// Reads a line with its line feed, if it is exactly what `to_text` writes.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let text = str::from_utf8(bytes).ok()?;
        let (_, body) = text.strip_suffix('\n')?.split_once(' ')?;
        let fields: Vec<String> = body.split('\t').map(unescape).collect();
        let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
        let id = |process: &str, number: &str| {
            Some(RequestId {
                process: process.parse().ok()?,
                number: number.parse().ok()?,
            })
        };
        let line = match *fields.as_slice() {
            ["start", process] => Self::Start(process.parse().ok()?),
            ["intent", process, number, ref action @ ..] => Self::Record(Record::Intent {
                id: id(process, number)?,
                action: Action::from_fields(action)?,
            }),
            ["result", process, number, said] => Self::Record(Record::Result {
                id: id(process, number)?,
                conclusion: CONCLUSIONS.into_iter().find(|c| word(*c) == said)?,
            }),
            _ => return None,
        };
        // This also compares the checksum, and leaves one spelling for each record.
        (line.to_text() == text).then_some(line)
    }
}

const CONCLUSIONS: [Conclusion; 6] = [
    Conclusion::Ran(Outcome::Succeeded),
    Conclusion::Ran(Outcome::Failed),
    Conclusion::Ran(Outcome::Cut(Stop::Aborted)),
    Conclusion::Ran(Outcome::Cut(Stop::Abandoned)),
    Conclusion::DidNotRun(Stop::Aborted),
    Conclusion::DidNotRun(Stop::Abandoned),
];

fn word(conclusion: Conclusion) -> &'static str {
    match conclusion {
        Conclusion::Ran(Outcome::Succeeded) => "succeeded",
        Conclusion::Ran(Outcome::Failed) => "failed",
        Conclusion::Ran(Outcome::Cut(Stop::Aborted)) => "cut-aborted",
        Conclusion::Ran(Outcome::Cut(Stop::Abandoned)) => "cut-abandoned",
        Conclusion::DidNotRun(Stop::Aborted) => "aborted",
        Conclusion::DidNotRun(Stop::Abandoned) => "abandoned",
    }
}

fn escape(field: &str) -> String {
    field.replace('\\', "\\\\").replace('\n', "\\n")
}

/// Undoes `escape`. What `escape` never writes comes out as something else than what went in,
/// and fails the comparison in `Line::parse`.
fn unescape(field: &str) -> String {
    let mut text = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        text.extend(match c {
            '\\' => match chars.next() {
                Some('n') => Some('\n'),
                other => other,
            },
            _ => Some(c),
        });
    }
    text
}

/// A line with its line feed and the right checksum was not cut short. If it means nothing here,
/// another build wrote it.
fn is_whole(line: &[u8]) -> bool {
    let text = str::from_utf8(line).ok();
    let parts = text.and_then(|text| text.strip_suffix('\n')?.split_once(' '));
    parts.is_some_and(|(sum, body)| sum == format!("{:016x}", checksum(body.as_bytes())))
}

/// FNV-1a, 64 bits. A change of one byte always changes it.
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
