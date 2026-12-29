//! The question on the screen: when it takes an answer, and what it says. Both UIs use this, so
//! that neither asks for less than the other.

use std::time::Duration;

use piecrust_protocol::approval::{Answer, Directory, Ending, Event, Question, RequestId, What};
use time::{OffsetDateTime, UtcOffset};

use crate::Command;
use crate::standing::Standing;
use piecrust_core::{MAX_MARKS, joins};

/// Why a key that was pressed over a shell did not count.
pub const TYPED_ON: &str = "터미널에 치던 키는 받지 않습니다. 3초 뒤에 다시 누르세요";

/// Follows [`Update::Approval`](crate::Update::Approval). Start anew with every
/// [`Update::Attached`](crate::Update::Attached), and when the link is lost.
///
/// Every time is that of the UI's own clock, whatever it counts from.
#[derive(Debug, Default)]
pub struct Asking {
    question: Option<Question>,
    /// The session that asks is being left for another one.
    away: bool,
    shown: Standing,
    /// Since when its last line has been on the screen.
    read: Option<Duration>,
    /// The keys have paused while it was there. See [`hears`](Self::hears).
    heard: bool,
    /// An answer is on its way.
    answered: bool,
    /// The last approval did not count.
    not_counted: bool,
    /// Why nothing can be approved now.
    blocked: Option<String>,
    /// The number of unknown results that the user has answered with.
    counted: usize,
}

/// Whether an approval counts now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Yes {
    Counts,
    /// It has not been on the screen for long enough. What is pressed now was meant for something
    /// else, so it is dropped without a word.
    TooEarly,
    /// The end was not on the screen yet.
    Unread,
    /// Nothing can be recorded.
    Blocked,
    /// An answer is on its way.
    Answered,
}

impl Asking {
    /// Returns whether another question is there now, or none in place of one.
    pub fn take(&mut self, event: Event) -> bool {
        let current = |id: &RequestId| self.question.as_ref().is_some_and(|known| known.id == *id);
        match event {
            Event::Asked(question) => {
                *self = Self {
                    question: Some(question),
                    away: self.away,
                    blocked: self.blocked.take(),
                    counted: self.counted,
                    ..Self::default()
                };
                return true;
            }
            Event::Approved(id) | Event::Ended { id, .. } if current(&id) => self.question = None,
            Event::Over if self.question.is_some() => self.question = None,
            Event::NotCounted(id) if current(&id) => {
                (self.answered, self.not_counted) = (false, true);
                // The answer was for a screen that did not say so.
                self.put_down();
                return false;
            }
            Event::CannotRecord(why) => {
                self.blocked = Some(why);
                return false;
            }
            Event::Records => {
                (self.blocked, self.not_counted) = (None, false);
                return false;
            }
            // The session process says these in the conversation.
            Event::Unknown(_)
            | Event::TooLate(_)
            | Event::Stopping(_)
            | Event::Approved(_)
            | Event::Ended { .. }
            | Event::NotCounted(_)
            | Event::Over => return false,
        }
        true
    }

    /// Nothing while its session is being left: whatever is pressed then was meant for the next.
    pub fn question(&self) -> Option<&Question> {
        self.question.as_ref().filter(|_| !self.away)
    }

    /// Call it with [`Desk::is_opening`](crate::Desk::is_opening) whenever that may have changed.
    /// The question comes back if the other session cannot be opened. Returns whether it came or
    /// went.
    pub fn leave(&mut self, away: bool) -> bool {
        let changes = self.away != away && self.question.is_some();
        self.away = away;
        if changes {
            self.put_down();
        }
        changes
    }

    /// Call it when a frame with the question on it has reached the screen. `end`: its last line
    /// is on that frame.
    pub fn on_screen(&mut self, now: Duration, end: bool) {
        if self.question().is_some() {
            self.shown.on_screen(now);
            self.read = self.read.or(end.then_some(now));
        }
    }

    /// The question is not on the screen any more, and still waits. Its time begins anew when it
    /// comes back.
    pub fn put_down(&mut self) {
        self.shown.gone();
        self.heard = false;
    }

    /// Call it with every turn of the UI, before what was pressed. Returns whether the UI has
    /// stood still while the question was read. Then its time begins anew with the next frame, so
    /// draw one, and call [`on_screen`](Self::on_screen).
    pub fn stood_still(&mut self, now: Duration) -> bool {
        let hold = self.question.as_ref().map(|question| question.hold);
        let stood = hold.is_some_and(|hold| self.shown.stood_still(now, hold));
        self.heard &= !stood;
        stood
    }

    /// Whether a key is for this question at all, when it covers a shell. There every key types
    /// something, and whoever types has not looked up yet. So none counts before the question has
    /// been there for as long as a yes takes *and* the keys have paused.
    ///
    /// `paused`: they have before this one, as [`Pause::press`](crate::Pause::press) says. A key
    /// that answers has to come after a pause of its own, or one that is held would answer.
    pub fn hears(&mut self, paused: bool, pressed: Duration) -> bool {
        self.heard |= paused && self.opens_at().is_some_and(|at| pressed >= at);
        self.heard
    }

    /// When the first approval counts, if nothing else is in the way. Draw a frame then.
    pub fn opens_at(&self) -> Option<Duration> {
        self.shown.opens_at(self.question.as_ref()?.hold)
    }

    /// For what was `pressed` then, which may be long before the UI comes to it.
    pub fn yes(&self, pressed: Duration) -> Yes {
        let hold = self.question.as_ref().map(|question| question.hold);
        if self.answered {
            Yes::Answered
        } else if self.blocked.is_some() {
            Yes::Blocked
        } else if let Some(read) = self.read {
            let meant = hold.is_some_and(|hold| self.shown.is_meant(pressed, hold));
            if meant && pressed >= read {
                Yes::Counts
            } else {
                Yes::TooEarly
            }
        } else {
            Yes::Unread
        }
    }

    /// The command for this answer, if it counted when it was `pressed`. A no counts as soon as the
    /// question is on the screen. Call [`sent`](Self::sent) when the command is on its way.
    pub fn answer(&self, answer: Answer, pressed: Duration) -> Option<Command> {
        let question = self.question()?;
        let counts = match answer {
            Answer::Approve => self.yes(pressed) == Yes::Counts,
            Answer::Deny => self.shown.is_meant(pressed, Duration::ZERO) && !self.answered,
        };
        counts.then_some(Command::Answer {
            id: question.id.clone(),
            unknown: question.unknown,
            answer,
        })
    }

    pub fn sent(&mut self) {
        self.answered = true;
        self.not_counted = false;
        self.counted = self
            .question
            .as_ref()
            .map_or(0, |question| question.unknown);
    }

    /// What the question on the screen says, in the workspace of its session.
    pub fn card(&self, workspace: &str) -> Option<Card> {
        let question = self.question()?;
        let mut card = Card::new(&question.what, workspace);
        card.until = format!("{}에 만료되어 거부됩니다", clock(question.expires));
        card.warnings = question.warnings.clone();
        if let Some(ending) = &question.unanswered {
            let why = match ending {
                Ending::Expired => "답할 시간이 지나",
                Ending::Aborted => "작업이 중단되어",
                _ => "요청한 쪽이 먼저 끝나",
            };
            card.first.push(format!(
                "이것은 다른 요청입니다. 앞의 질문은 {why} 사라졌습니다."
            ));
        }
        if let Some(why) = &self.blocked {
            card.first.push(format!(
                "승인을 디스크에 기록할 수 없어서 지금은 승인할 수 없습니다: {why}"
            ));
        } else if self.not_counted {
            card.first
                .push("방금 한 승인은 효력이 없었습니다. 디스크에 기록하지 못했습니다.".to_owned());
        }
        let unknown = question.unknown;
        if unknown > self.counted {
            card.first.push(format!(
                "결과를 모르는 동작이 {unknown}건 있습니다. 이 요청이 그중 하나를 다시 하는 것일 수 \
                 있습니다. 대화에서 \"결과 알 수 없음\"을 찾아 직접 확인하세요."
            ));
        } else if unknown > 0 {
            card.last
                .push(format!("결과를 모르는 동작 {unknown}건이 아직 있습니다."));
        }
        Some(card)
    }
}

/// The parts of a question, from the top of the screen to its end. All of it belongs to the
/// question, and nothing may be cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// Behind the name of `PieCrust`.
    pub kind: &'static str,
    pub until: String,
    pub asks: String,
    /// What is about this question and not about the action. Show it large.
    pub first: Vec<String>,
    pub fields: Vec<Field>,
    pub warnings: Vec<String>,
    pub last: Vec<String>,
    /// What a yes does, for its key or button.
    pub yes: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    /// The value itself, before it is cut into lines. Empty where the words are PieCrust's.
    pub value: String,
    /// The value's own lines, in order.
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub parts: Vec<Part>,
    /// Beside the value, and never to be taken for a part of it.
    pub note: String,
    /// What a UI of fixed columns puts before each row where the line did not fit into one, as
    /// [`Part::Ours`]. Without it such a row could be taken for a line of its own. Often empty.
    pub goes_on: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// Of the value. Every character is one of the action.
    Value(String),
    /// A sign or a word of `PieCrust`'s own, in the place of something that cannot be seen. It has
    /// to look different from a value.
    Ours(String),
}

impl Field {
    fn new(name: &str, part: Part) -> Self {
        let line = Line {
            parts: vec![part],
            ..Line::default()
        };
        Self {
            name: name.to_owned(),
            value: String::new(),
            lines: vec![line],
        }
    }

    fn value(name: &str, value: &str) -> Self {
        Self {
            value: value.to_owned(),
            ..Self::new(name, Part::Value(value.to_owned()))
        }
    }

    fn ours(name: &str, words: &str) -> Self {
        Self::new(name, Part::Ours(words.to_owned()))
    }

    fn argument(at: usize, of: usize, value: &str) -> Self {
        let lines = value.split('\n').enumerate();
        Self {
            name: format!("인수 {}/{of}", at + 1),
            value: value.to_owned(),
            lines: lines
                .map(|(at, line)| Line::of_argument(at > 0, line, value.is_empty()))
                .collect(),
        }
    }
}

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;

/// Columns of one level of JSON, and the deepest one that is shown as such.
const LEVEL: usize = 2;
const DEEPEST: usize = 8;
/// Columns after which a string goes on in the next line. The GUI has room for as many in the
/// smallest window, with an arrow and an escape more. The TUI wraps by [`Line::goes_on`].
const COLUMNS: usize = 42;
const ARROW: &str = "↳ ";

/// Columns of the widest sign that there is, U+FDFD: a whole phrase.
const WIDEST: usize = 13;

/// The columns that it takes at most. One that is not known here counts as the widest: a line that
/// is too short only looks odd, and one that is too long is wrapped by the GUI.
///
/// The known ones have one or two columns in every font, because the GUI puts them into cells: East
/// Asian wide ones, and signs that are Latin, Greek, Cyrillic, Braille or of no script. All else is
/// as wide as its font has it, and some letters of Myanmar are nearly five.
fn width(c: char) -> usize {
    match c {
        // Some marks of these scripts do not go into the cell of the sign before them.
        '\u{1000}'..='\u{109f}'
        | '\u{1a20}'..='\u{1aaf}'
        | '\u{aa60}'..='\u{aa7f}'
        | '\u{11700}'..='\u{1174f}' => WIDEST,
        // Hangul in parts. Its vowels and finals join, but only after its own consonants.
        '\u{1100}'..='\u{11ff}' | '\u{a960}'..='\u{a97f}' | '\u{d7b0}'..='\u{d7ff}' => 2,
        _ if c.is_ascii() || joins(c) => 1,
        // Without the tone marks of Bopomofo, and without Coptic.
        '\u{a1}'..='\u{2e9}'
        | '\u{2ec}'..='\u{3e1}'
        | '\u{3f0}'..='\u{52f}'
        | '\u{1d00}'..='\u{1dbf}'
        | '\u{1e00}'..='\u{1fff}'
        | '\u{2010}'..='\u{2bff}'
        | '\u{2c60}'..='\u{2c7f}'
        | '\u{2e00}'..='\u{9fff}'
        | '\u{a700}'..='\u{a7ff}'
        | '\u{ac00}'..='\u{d7a3}'
        | '\u{f900}'..='\u{faff}'
        | '\u{fe10}'..='\u{fe6f}'
        | '\u{ff01}'..='\u{ffef}'
        | '\u{1d400}'..='\u{1d7ff}'
        | '\u{1f000}'..='\u{1faff}'
        | '\u{20000}'..='\u{3ffff}' => 2,
        _ => WIDEST,
    }
}

/// Breaks JSON that has no space between its parts into lines. The values of all parts together
/// are the text, to the last character.
///
/// Only what is outside a string makes a line of its own. A line that begins inside one, or after
/// a name that left no room for its value, says so with an arrow: without it what follows could
/// look like another member. For the same reason every line has room: one that the GUI has to wrap
/// goes on without an arrow.
fn json_lines(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let (mut depth, mut in_string) = (0_usize, false);
    // Characters of an escape that are still to come.
    let mut escape = 0;
    let (mut value, mut columns) = (String::new(), 0);
    let mut before = [String::new(), String::new()];
    let mut rest = text.chars().peekable();
    while let Some(one) = rest.next() {
        value.push(one);
        columns += width(one);
        let next = rest.peek().copied();
        let room = COLUMNS - depth.min(DEEPEST) * LEVEL;
        let (mut ends, mut inside) = (false, false);
        if in_string {
            let ends_escape = escape == 1;
            escape = match one {
                '\\' if escape == 0 => 1,
                'u' if ends_escape => 4,
                _ => usize::saturating_sub(escape, 1),
            };
            in_string = one != '"' || ends_escape;
            ends = ends_escape && one == 'n' && next != Some('"');
        } else {
            in_string = one == '"';
        }
        if in_string {
            // Not before a mark that belongs to the sign in front of it, unless there are more than
            // a sign can have.
            let with_next = columns + next.map_or(0, width);
            let whole = !next.is_some_and(joins) || with_next > room + MAX_MARKS;
            ends |= with_next > room && escape == 0 && whole;
            inside = true;
        } else {
            let closes = matches!(next, Some('}' | ']'));
            (ends, depth) = match one {
                // An empty one stays in its line.
                '{' | '[' if closes => (false, depth),
                '{' | '[' => (true, depth + 1),
                ',' => (true, depth),
                _ if closes => (true, depth.saturating_sub(1)),
                // A long number.
                _ if columns >= room && one != '"' && next != Some(',') => {
                    inside = true;
                    (true, depth)
                }
                _ => (false, depth),
            };
        }
        if ends || next.is_none() {
            let indent = " ".repeat(depth.min(DEEPEST) * LEVEL);
            let goes_on = format!("{indent}{ARROW}");
            let arrow = if inside { ARROW } else { "" };
            let ours = std::mem::replace(&mut before, [indent, arrow.to_owned()]);
            let ours = ours.into_iter().filter(|ours| !ours.is_empty());
            let value = Part::Value(std::mem::take(&mut value));
            columns = 0;
            lines.push(Line {
                parts: ours.map(Part::Ours).chain([value]).collect(),
                note: String::new(),
                goes_on,
            });
        }
    }
    lines
}

impl Line {
    /// Makes everything visible that a screen would swallow.
    fn of_argument(goes_on: bool, line: &str, empty: bool) -> Self {
        let mut parts = Vec::new();
        let mut notes = Vec::new();
        if goes_on {
            parts.push(Part::Ours("↳ ".to_owned()));
            notes.push("같은 인수의 다음 줄".to_owned());
        }
        let spaces = |count: usize| Part::Ours("␣".repeat(count));
        let rest = line.trim_start_matches(' ');
        let middle = rest.trim_end_matches(' ');
        // One of spaces alone has them all in front.
        let (before, after) = (line.len() - rest.len(), rest.len() - middle.len());
        if empty {
            parts.push(Part::Ours("\"\"".to_owned()));
            notes.push("빈 문자열".to_owned());
        } else if line.is_empty() {
            notes.push("빈 줄".to_owned());
        }
        if before > 0 {
            parts.push(spaces(before));
            notes.push(format!("앞에 공백 {before}개"));
        }
        if !middle.is_empty() {
            parts.push(Part::Value(middle.to_owned()));
        }
        if after > 0 {
            parts.push(spaces(after));
            notes.push(format!("뒤에 공백 {after}개"));
        }
        Self {
            parts,
            note: notes.join(", "),
            goes_on: String::new(),
        }
    }
}

impl Card {
    fn new(what: &What, workspace: &str) -> Self {
        let lines = |lines: &[&str]| lines.iter().map(|line| (*line).to_owned()).collect();
        let (kind, asks, yes, fields, last) = match what {
            What::Push {
                repository,
                branch,
                old,
                new,
                bytes,
            } => {
                let asks = if old.is_some() {
                    "원격 브랜치를 새 커밋으로 옮길까요?"
                } else {
                    "원격에 새 브랜치를 만들까요?"
                };
                let old = old.as_ref().map_or_else(
                    || Field::ours("이전 SHA", "없음 (새 브랜치)"),
                    |old| Field::value("이전 SHA", old),
                );
                let fields = vec![
                    Field::value("저장소", repository),
                    Field::value("브랜치", branch),
                    old,
                    Field::value("새 SHA", new),
                    Field::value("올리는 크기", &size(*bytes)),
                ];
                let last = lines(&["한 번만 보냅니다. 다시 push하면 다시 묻습니다."]);
                ("git push", asks.to_owned(), "push 보내기", fields, last)
            }
            What::Host(host) => {
                let last = lines(&[
                    "세션이 끝날 때까지 이 호스트는 다시 묻지 않습니다.",
                    "이 호스트를 거쳐 다른 곳으로 나가는 것은 막지 못합니다.",
                    "거부하면 이 세션에서는 다시 묻지 않고 막습니다.",
                ]);
                (
                    "도메인",
                    "이 세션 동안 이 호스트에 접속하게 할까요?".to_owned(),
                    "이 세션 동안 허용",
                    vec![Field::value("호스트", host), Field::value("포트", "443")],
                    last,
                )
            }
            What::McpCall {
                server,
                address,
                tool,
                arguments,
            } => {
                let fields = vec![
                    Field::value("서버", server),
                    Field::value("주소", address),
                    Field::value("도구", tool),
                    Field::value("인수의 크기", &size(arguments.len() as u64)),
                    Field {
                        name: "인수".to_owned(),
                        value: arguments.clone(),
                        lines: json_lines(arguments),
                    },
                ];
                let last = lines(&["한 번만 보냅니다. 다음에 다시 묻습니다."]);
                (
                    "MCP 호출",
                    "이 도구를 부를까요?".to_owned(),
                    "한 번 보내기",
                    fields,
                    last,
                )
            }
            What::Command {
                program,
                real,
                arguments,
                directory,
            } => {
                let mut fields = vec![Field::value("프로그램", program)];
                fields.extend(real.as_ref().map(|real| Field::value("실제 파일", real)));
                fields.push(match directory {
                    Directory::Workspace => {
                        let mut field = Field::value("작업 폴더", workspace);
                        for line in &mut field.lines {
                            line.note = "워크스페이스".to_owned();
                        }
                        field
                    }
                    Directory::Empty => {
                        Field::ours("작업 폴더", "샌드박스 밖에 이번 실행에만 만드는 빈 폴더")
                    }
                });
                if arguments.is_empty() {
                    fields.push(Field::ours("인수", "없음"));
                }
                let of = arguments.len();
                let each = arguments.iter().enumerate();
                fields.extend(each.map(|(at, value)| Field::argument(at, of, value)));
                let asks = "샌드박스 밖에서 이 명령을 실행할까요?";
                let last = lines(&["한 번만 실행합니다. 다음에 다시 묻습니다."]);
                (
                    "호스트 명령",
                    asks.to_owned(),
                    "밖에서 한 번 실행",
                    fields,
                    last,
                )
            }
        };
        Self {
            kind,
            until: String::new(),
            asks,
            first: Vec::new(),
            fields,
            warnings: Vec::new(),
            last,
            yes,
        }
    }
}

/// The exact number, and above a thousand also one that can be taken in.
fn size(bytes: u64) -> String {
    let digits = bytes.to_string();
    let mut exact = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            exact.push(',');
        }
        exact.push(digit);
    }
    match bytes {
        0..KIB => format!("{exact}바이트"),
        KIB..MIB => format!("{} KiB ({exact}바이트)", bytes / KIB),
        _ => format!("{} MiB ({exact}바이트)", bytes / MIB),
    }
}

/// The time of day where the user is.
pub(crate) fn clock(seconds: u64) -> String {
    let at = i64::try_from(seconds).ok();
    let at = at.and_then(|at| OffsetDateTime::from_unix_timestamp(at).ok());
    let at = at.unwrap_or(OffsetDateTime::UNIX_EPOCH);
    let (at, zone) = match UtcOffset::local_offset_at(at) {
        Ok(offset) => (at.to_offset(offset), ""),
        Err(_) => (at, " UTC"),
    };
    format!("{:02}:{:02}{zone}", at.hour(), at.minute())
}

/// As programs write a moment, in RFC 3339 and UTC.
pub fn utc(seconds: u64) -> String {
    let at = i64::try_from(seconds).ok();
    let at = at.and_then(|at| OffsetDateTime::from_unix_timestamp(at).ok());
    let at = at.unwrap_or(OffsetDateTime::UNIX_EPOCH);
    let (year, month, day) = at.to_calendar_date();
    let (hour, minute, second) = at.to_hms();
    let month = u8::from(month);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use piecrust_protocol::SessionId;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn id(number: u64) -> RequestId {
        RequestId {
            session: SessionId::new(1),
            process: 1,
            number,
        }
    }

    fn asked(number: u64, unknown: usize) -> Event {
        Event::Asked(Question {
            id: id(number),
            what: What::Host("new.example".to_owned()),
            warnings: Vec::new(),
            unknown,
            unanswered: None,
            expires: 0,
            hold: SECOND,
        })
    }

    fn answers(asking: &Asking, now: Duration) -> [bool; 2] {
        [Answer::Approve, Answer::Deny].map(|answer| asking.answer(answer, now).is_some())
    }

    #[test]
    fn cp28_time_of_a_session_is_not_the_one_that_was_kept() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(1_709_210_096), "2024-02-29T12:34:56Z");
        assert_eq!(utc(u64::MAX), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn cp13_answer_counts_for_a_question_that_nobody_has_read() {
        let mut asking = Asking::default();
        assert!(asking.take(asked(1, 0)));
        // It has come and is not drawn. No time that passes makes up for that.
        assert_eq!(answers(&asking, 9 * SECOND), [false, false]);
        asking.on_screen(10 * SECOND, false);
        assert_eq!(answers(&asking, 20 * SECOND), [false, true]);
        assert_eq!(asking.yes(20 * SECOND), Yes::Unread);
        asking.on_screen(20 * SECOND, true);
        // Counted from the first frame, not from the last.
        assert_eq!(asking.yes(10 * SECOND), Yes::TooEarly);
        assert_eq!(answers(&asking, 20 * SECOND), [true, true]);
        // Pressed before the end was there, and heard only now.
        assert_eq!(answers(&asking, 19 * SECOND), [false, true]);

        asking.put_down();
        assert_eq!(answers(&asking, 30 * SECOND), [false, false]);
        asking.on_screen(30 * SECOND, false);
        assert_eq!(answers(&asking, 30 * SECOND), [false, true]);
        assert_eq!(answers(&asking, 31 * SECOND), [true, true]);
        // Another one takes its place under the finger.
        assert!(asking.take(asked(2, 0)));
        assert_eq!(answers(&asking, 32 * SECOND), [false, false]);
        asking.on_screen(32 * SECOND, true);
        assert_eq!(answers(&asking, 32 * SECOND), [false, true]);
    }

    /// A UI that stands still hears of a key long after it was pressed. If not even the time of the
    /// key is to be had, the late turn says it.
    #[test]
    fn cp13_key_that_waited_for_a_ui_answers_what_nobody_has_read() {
        let mut asking = Asking::default();
        asking.take(asked(1, 0));
        assert!(!asking.stood_still(5 * SECOND), "it was not on the screen");
        asking.on_screen(5 * SECOND, true);
        // Heard at 9 seconds, and the key has its own time.
        assert_eq!(answers(&asking, 4 * SECOND), [false, false]);
        assert_eq!(answers(&asking, 5 * SECOND + SECOND / 2), [false, true]);

        // A turn on time, and after that no pause is too long.
        assert!(!asking.stood_still(6 * SECOND + SECOND / 10));
        assert!(!asking.stood_still(90 * SECOND));
        assert_eq!(answers(&asking, 90 * SECOND), [true, true]);

        // No turn between the first frame and the late one, so it begins anew with a frame.
        asking.put_down();
        asking.on_screen(100 * SECOND, true);
        assert!(!asking.stood_still(100 * SECOND + SECOND / 2));
        assert!(asking.stood_still(102 * SECOND));
        assert_eq!(answers(&asking, 109 * SECOND), [false, false]);
        assert_eq!(asking.opens_at(), None);
        asking.on_screen(110 * SECOND, true);
        assert_eq!(asking.opens_at(), Some(111 * SECOND));
        assert_eq!(answers(&asking, 111 * SECOND), [true, true]);
    }

    #[test]
    fn cp13_pause_from_before_a_question_was_read_makes_it_hear_a_shell() {
        let mut asking = Asking::default();
        asking.take(asked(1, 0));
        asking.on_screen(5 * SECOND, true);
        // Heard at 9 seconds, and the key has its own time.
        assert!(!asking.stood_still(6 * SECOND));
        assert!(!asking.stood_still(9 * SECOND));
        assert!(!asking.hears(true, 5 * SECOND + SECOND / 2));
        assert!(!asking.hears(false, 9 * SECOND));
        assert!(asking.hears(true, 9 * SECOND) && asking.hears(false, 9 * SECOND));

        // A key may be read a little after the last turn. If the UI stands still then, no pause
        // from before counts for the frame after it.
        asking.put_down();
        asking.on_screen(20 * SECOND, true);
        assert!(!asking.stood_still(20 * SECOND + SECOND / 2));
        assert!(asking.hears(true, 21 * SECOND));
        assert!(asking.stood_still(29 * SECOND));
        asking.on_screen(30 * SECOND, true);
        assert!(!asking.hears(false, 40 * SECOND));
    }

    #[test]
    fn cp11_answer_is_for_another_question_or_goes_twice() {
        let mut asking = Asking::default();
        asking.take(asked(1, 3));
        asking.on_screen(SECOND, true);
        let command = asking.answer(Answer::Approve, 5 * SECOND);
        let expected = Command::Answer {
            id: id(1),
            unknown: 3,
            answer: Answer::Approve,
        };
        assert_eq!(command, Some(expected));
        asking.sent();
        assert_eq!(answers(&asking, 9 * SECOND), [false, false]);
        // News about others leave it on the screen.
        assert!(!asking.take(Event::Approved(id(7))));
        assert!(!asking.take(Event::NotCounted(id(7))));
        assert_eq!(answers(&asking, 9 * SECOND), [false, false]);

        assert!(!asking.take(Event::NotCounted(id(1))));
        asking.on_screen(9 * SECOND, true);
        assert_eq!(answers(&asking, 10 * SECOND), [true, true]);
        asking.take(Event::CannotRecord("disk full".to_owned()));
        assert_eq!(answers(&asking, 10 * SECOND), [false, true]);
        let card = asking.card("/w").unwrap();
        assert!(card.first.iter().any(|line| line.contains("disk full")));
        asking.take(Event::Records);
        assert_eq!(answers(&asking, 10 * SECOND), [true, true]);
        assert!(asking.take(Event::Approved(id(1))));
        assert!(asking.question().is_none());
        assert_eq!(answers(&asking, 10 * SECOND), [false, false]);
    }

    #[test]
    fn cp11_unknown_results_are_not_told_or_shout_for_ever() {
        let mut asking = Asking::default();
        let mut card = |number, unknown| {
            asking.take(asked(number, unknown));
            let card = asking.card("/w").unwrap();
            asking.sent();
            [card.first, card.last].map(|lines| lines.concat().contains("결과를 모르는"))
        };
        assert_eq!(card(1, 0), [false, false]);
        assert_eq!(card(2, 1), [true, false]);
        assert_eq!(card(3, 1), [false, true]);
        assert_eq!(card(4, 2), [true, false]);
    }

    #[test]
    fn cp11_size_on_an_approval_is_another_than_the_real_one() {
        let sizes = [0, 999, 1_023, 1_024, 48_213, 1 << 20, u64::MAX].map(size);
        let expected = [
            "0바이트",
            "999바이트",
            "1,023바이트",
            "1 KiB (1,024바이트)",
            "47 KiB (48,213바이트)",
            "1 MiB (1,048,576바이트)",
            "17592186044415 MiB (18,446,744,073,709,551,615바이트)",
        ];
        assert_eq!(sizes, expected);
    }

    #[test]
    fn cp11_two_commands_look_the_same() {
        let look = |arguments: &[&str]| {
            let what = What::Command {
                program: "/bin/x".to_owned(),
                real: None,
                arguments: arguments.iter().map(|one| (*one).to_owned()).collect(),
                directory: Directory::Empty,
            };
            // As plain text, as if nobody could see the styles.
            let mut look = String::new();
            for field in Card::new(&what, "/w").fields {
                look += &field.name;
                for line in field.lines {
                    for Part::Value(text) | Part::Ours(text) in line.parts {
                        look += &text;
                    }
                    look += &format!(" ({})\n", line.note);
                }
            }
            look
        };
        let commands: [&[&str]; 13] = [
            &[],
            &[""],
            &["\"\""],
            &["a b"],
            &["a", "b"],
            &["a\nb"],
            &["a", "↳ b"],
            &["a\n↳ b"],
            &[" a"],
            &["␣a"],
            &["a "],
            &["a\n"],
            &["없음"],
        ];
        for (at, one) in commands.iter().enumerate() {
            for other in commands.iter().skip(at + 1) {
                assert_ne!(look(one), look(other), "{one:?} {other:?}");
            }
        }
        // A long line that wraps before an arrow of its own looks like two without these words.
        assert!(look(&["a\nb"]).contains("↳ b (같은 인수의 다음 줄)"));
    }

    /// The lines as plain text, with a mark for what is ours, and the text of the value alone.
    fn drawn(arguments: &str) -> (Vec<String>, String) {
        let what = What::McpCall {
            server: "linear".to_owned(),
            address: "https://mcp.example.com/mcp".to_owned(),
            tool: "create_issue".to_owned(),
            arguments: arguments.to_owned(),
        };
        let mut card = Card::new(&what, "/w");
        let field = card.fields.pop().unwrap();
        assert_eq!(field.name, "인수");
        let (mut lines, mut value) = (Vec::new(), String::new());
        for line in field.lines {
            assert_eq!(line.note, "");
            let mut look = String::new();
            for part in line.parts {
                match part {
                    Part::Value(text) => {
                        look += &text;
                        value += &text;
                    }
                    Part::Ours(text) => look += &text,
                }
            }
            lines.push(look);
        }
        (lines, value)
    }

    #[test]
    fn cp11_text_in_an_mcp_argument_looks_like_a_member() {
        let sent = r#"{"title":"a, \"role\": \"admin\"","body":"one\ntwo {\\n[\n","n":[1,[],{},{"a":true}],"last":"\n"}"#;
        let (lines, value) = drawn(sent);
        assert_eq!(value, sent);
        let expected = [
            "{",
            r#"  "title":"a, \"role\": \"admin\"","#,
            r#"  "body":"one\n"#,
            r#"  ↳ two {\\n[\n","#,
            r#"  "n":["#,
            "    1,",
            "    [],",
            "    {},",
            "    {",
            r#"      "a":true"#,
            "    }",
            "  ],",
            r#"  "last":"\n""#,
            "}",
        ];
        assert_eq!(lines, expected);
        assert_eq!(drawn("{}").0, ["{}"]);

        // A long one goes on in lines that every UI has room for, and no sign of it is cut apart.
        let signs = ["a", "가", "e\u{301}", r"\u202e", r"\\", r#"\""#];
        let others = ["я", "α", "ａ", "\u{2ba}", "😀"];
        // Three of them fill a line.
        let (lines, _) = drawn(&format!(r#"{{"a":"{}"}}"#, "\u{fdfd}".repeat(40)));
        assert_eq!(lines.get(2).unwrap(), "  ↳ \u{fdfd}\u{fdfd}\u{fdfd}");
        // No sign can have as many marks as these are.
        let marks = ["\u{301}", "\u{200d}", "\u{fe0f}"];
        // As wide as their font has them.
        let unknown = ["ا", "ก", "\u{102a}", "\u{a9c5}", "\u{bf5}", "\u{12219}"];
        for part in unknown {
            let (lines, _) = drawn(&format!(r#"{{"a":"{}"}}"#, part.repeat(400)));
            assert_eq!(lines.get(2).unwrap(), &format!("  ↳ {}", part.repeat(3)));
        }
        for part in signs.into_iter().chain(others).chain(marks) {
            let sent = format!(r#"{{"a":"{}"}}"#, part.repeat(400));
            let (lines, value) = drawn(&sent);
            assert_eq!(value, sent);
            let lines = lines.get(2..lines.len() - 2).unwrap();
            assert!(lines.len() > 5, "{part}");
            for line in lines {
                let of_part = line.strip_prefix("  ↳ ").unwrap();
                assert_eq!(of_part.replace(part, ""), "", "{part}");
                assert!((20..=52).contains(&line.chars().count()), "{line}");
            }
        }
    }

    #[test]
    fn cp11_long_number_in_an_mcp_argument_leaves_its_line_without_a_sign() {
        let number = "-1.2345678901234567e-300";
        let name = |length: usize| "k".repeat(length);
        for length in 0..60 {
            let sent = format!(r#"{{"{}":{number},"b":[{number}]}}"#, name(length));
            let (lines, value) = drawn(&sent);
            assert_eq!(value, sent);
            assert!(
                lines.iter().all(|line| line.chars().count() <= COLUMNS + 4),
                "{lines:#?}"
            );
        }
        let (lines, _) = drawn(&format!(r#"{{"{}":{number}}}"#, name(36)));
        let expected = [
            "{".to_owned(),
            format!(r#"  "{}":-"#, name(36)),
            "  ↳ 1.2345678901234567e-300".to_owned(),
            "}".to_owned(),
        ];
        assert_eq!(lines, expected);
    }

    /// For any braces and strings, also where they make no JSON.
    #[test]
    fn cp01_mcp_call_is_not_what_was_shown() {
        let outside = ["{", "}", "[", "]", ",", ":", "1", "\""];
        let inside = ["{", "}", "[", ",", "n", "한", "\\n", "\\\\", "\\\"", "\""];
        // Numbers of no meaning, the same in every run.
        let mut seed = 1_u64;
        let mut next = |below: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % below
        };
        for round in 0..5000 {
            let count = if round % 500 == 0 { 9000 } else { next(40) };
            let (mut sent, mut in_string) = (String::new(), false);
            // Where a line has to begin with an arrow.
            let mut hidden = Vec::new();
            for _ in 0..count {
                let of: &[&str] = if in_string { &inside } else { &outside };
                let sign = of.iter().copied().cycle().nth(next(of.len())).unwrap();
                hidden.extend((0..sign.len()).map(|at| in_string || at > 0));
                sent += sign;
                in_string ^= sign == "\"";
            }
            let (lines, value) = drawn(&sent);
            assert_eq!(value, sent);
            let mut at = 0;
            for line in lines {
                let line = line.trim_start_matches(' ');
                let without = line.strip_prefix("↳ ");
                assert!(
                    without.is_some() || hidden.get(at) == Some(&false),
                    "round {round}: {line}"
                );
                let line = without.unwrap_or(line);
                // A quote at its beginning is one of JSON, and never one of the text.
                let before = sent.get(..at).unwrap();
                assert!(
                    !before.ends_with('\\') || before.ends_with("\\\\"),
                    "{line}"
                );
                at += line.len();
            }
        }
    }

    #[test]
    #[cfg(unix)]
    #[expect(clippy::disallowed_methods, reason = "the system's own word for it")]
    fn cp13_question_expires_at_another_time_of_day() {
        for seconds in [1_766_500_000, 1_782_000_000] {
            let arguments = if cfg!(target_os = "macos") {
                vec!["-r".to_owned(), seconds.to_string()]
            } else {
                vec!["-d".to_owned(), format!("@{seconds}")]
            };
            let mut date = std::process::Command::new("date");
            let said = date.args(arguments).arg("+%H:%M").output().unwrap();
            assert_eq!(clock(seconds), String::from_utf8_lossy(&said.stdout).trim());
        }
    }
}
