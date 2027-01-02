//! What both UIs show of a team (ADR 0025): the proposal of the agent, what a start would mean, and
//! how the parts stand.
//!
//! A proposal is a call of the tool `propose_parts` in the conversation, so whatever runs inside
//! can make one up. It is shown as the literal characters that the parts would get, and only the
//! user starts them.

use std::fmt;
use std::ops::Range;
use std::time::Duration;

use piecrust_core::cost::{dollars, name};
use piecrust_core::{Item, Session, Text, ToolState};
pub use piecrust_protocol::parts::{
    Look, MAX_PARTS, MAX_TEXT, MAX_TITLE, MIN_PARTS, Made, Part, PartOf, StartParts, check, key,
};
use piecrust_protocol::{SessionEntry, SessionId};

use crate::Yes;
use crate::memory::Steady;

/// The tool of the extension that proposes.
const TOOL: &str = "propose_parts";
/// How often a UI that shows the lead asks for the list of sessions while a part runs.
pub const AGAIN: Duration = Duration::from_secs(10);

/// The quiet line that says that there is a proposal.
pub const PROPOSED: &str = "에이전트가 작업을 나누자고 제안했습니다";
/// Above the texts of the parts.
pub const WARNING: &str = "아래 글은 에이전트가 썼습니다. 시작하면 파트마다 이 글이 첫 메시지로 \
    그대로 갑니다.";
/// Until all of it has been on the screen.
pub const UNREAD: &str = "끝까지 읽어야 시작할 수 있습니다";
/// The state was another one than the one on the screen, so nothing was made.
pub const CHANGED: &str = "그사이 바뀐 것이 있어 시작하지 않았습니다. 아래의 새 내용을 확인하세요";
/// Ends the parts that run.
pub const END_ALL: &str = "모두 끝내기";
/// Below the parts that were started.
pub const RESULTS: &str = "결과는 파트마다 브랜치에 있습니다. PieCrust는 합치지 않습니다. 커밋하지 않은 \
    것은 그 파트의 폴더에만 있습니다.";

/// The newest proposal of this session. `None` if there is none that could be started.
pub fn proposal(session: &Session) -> Option<Vec<Part>> {
    session.transcript().iter().rev().find_map(|(_, item)| {
        let Item::Tool(tool) = item else {
            return None;
        };
        if tool.name.as_str() != TOOL || tool.state != ToolState::Succeeded {
            return None;
        }
        let input: serde_json::Value = serde_json::from_str(tool.input.as_str()).ok()?;
        let part = |part: &serde_json::Value| {
            let of = |name: &str| part.get(name)?.as_str();
            Some(Part::new(of("title")?, of("text")?))
        };
        let parts: Option<Vec<Part>> = input.get("parts")?.as_array()?.iter().map(part).collect();
        parts.filter(|parts| check(parts).is_ok())
    })
}

/// The button that starts so many parts.
pub fn start(missing: usize) -> String {
    format!("세션 {missing}개 시작")
}

/// What a start makes, with which model and for how much, in one line to stand above the texts.
pub fn brief(look: &Look) -> String {
    let cost = look.share.map_or_else(
        || "비용 한도 없음".to_owned(),
        |share| format!("파트마다 {}까지", dollars(share)),
    );
    let model = name(look.model.as_str());
    format!("세션 {}개 · {model} · {cost}", look.missing.len())
}

/// What a start means, one fact on each line, below the texts: a name, a colon and what it is.
/// All of it comes from outside.
pub fn facts(look: &Look) -> Vec<String> {
    let names = |ids: &[Text]| {
        let names: Vec<String> = ids.iter().map(|id| name(id.as_str())).collect();
        names.join(", ")
    };
    let commit: String = look.commit.as_str().chars().take(7).collect();
    let mut facts = vec![format!(
        "폴더: 파트마다 ~/.piecrust-work/ 아래에 새 전용 폴더와 브랜치를 만듭니다. 이 폴더의 커밋 \
         {commit}에서 시작합니다. 이름은 만든 뒤에 보입니다."
    )];
    let effort = look
        .effort
        .map(|effort| format!(", 생각 {}", effort.words()));
    facts.push(format!(
        "모델: {}{}. 이 세션과 같습니다.",
        name(look.model.as_str()),
        effort.unwrap_or_default()
    ));
    let with = [
        (!look.fast.is_empty()).then(|| format!("빠른 모드({})", names(&look.fast))),
        (!look.fallbacks.is_empty())
            .then(|| format!("거부할 때 대신 답할 모델({})", names(&look.fallbacks))),
        look.advice.then(|| "더 강한 모델의 조언".to_owned()),
    ];
    let with: Vec<String> = with.into_iter().flatten().collect();
    if !with.is_empty() {
        facts.push(format!("함께 적용: {}.", with.join(", ")));
    }
    facts.push(match look.share {
        Some(share) => format!(
            "비용 한도: 파트마다 {0}, 이 세션에 {0}. 파트가 쓰지 않은 금액은 돌아오지 않습니다.",
            dollars(share)
        ),
        None => "비용 한도: 없습니다. 파트마다 한도 없이 비용이 듭니다. 먼저 비용 패널에서 한도를 \
                 정할 수 있습니다."
            .to_owned(),
    });
    facts.push(match look.uncommitted {
        Some(0) => "커밋 안 한 파일: 없습니다.".to_owned(),
        Some(count) => format!(
            "커밋 안 한 파일: {count}개는 파트에 없습니다. 먼저 커밋하거나 그대로 시작할 수 있습니다."
        ),
        None => "커밋 안 한 파일: 있는지 확인하지 못했습니다. 있다면 파트에는 없습니다."
            .to_owned(),
    });
    facts.push("승인: 파트마다 따로 묻습니다.".to_owned());
    facts
}

/// The sessions of these parts, by their places. `lead` is the session that proposed them.
pub fn sessions<'a>(
    entries: &'a [SessionEntry],
    lead: &str,
    parts: &[Part],
) -> Vec<Option<&'a SessionEntry>> {
    let proposal = key(parts);
    let at = |place: usize| {
        entries.iter().find(|entry| {
            entry.part.as_ref().is_some_and(|part| {
                part.lead.as_str() == lead
                    && part.proposal == proposal
                    && usize::from(part.place) == place
            })
        })
    };
    (0..parts.len()).map(at).collect()
}

/// Every running part of this lead, of whatever proposal. [`END_ALL`] ends these.
pub fn running<'a>(
    entries: &'a [SessionEntry],
    lead: &str,
) -> impl Iterator<Item = &'a SessionEntry> {
    entries.iter().filter(move |entry| {
        let part = entry.part.as_ref();
        entry.running && part.is_some_and(|part| part.lead.as_str() == lead)
    })
}

/// How a part stands. None of them says that its work succeeded: nobody out here knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Opening it starts it.
    NotStarted,
    Running,
    /// So many requests wait for the user.
    Waits(u32),
    Ended,
}

impl State {
    pub fn of(entry: &SessionEntry) -> Self {
        let waits = entry.part.as_ref().is_some_and(|part| part.waits);
        match entry.running {
            true if entry.approvals > 0 => Self::Waits(entry.approvals),
            true => Self::Running,
            false if waits => Self::NotStarted,
            false => Self::Ended,
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotStarted => f.write_str("시작하지 않음"),
            // Whether it works now or waits for its next message, this list cannot know.
            Self::Running => f.write_str("열려 있음"),
            Self::Waits(count) => write!(f, "승인 대기 {count}"),
            Self::Ended => f.write_str("끝남"),
        }
    }
}

/// What brings the work of a part into the branch that is checked out, for the user to run.
pub fn merge(entry: &SessionEntry) -> Option<String> {
    let branch = entry.branch.as_ref()?;
    Some(format!("git merge {}", branch.as_str()))
}

/// Follows what is on the screen of a proposal, so that the button only counts when all of it was
/// there and nothing has moved for a second.
#[derive(Debug, Default)]
pub struct Reading {
    steady: Steady,
    /// The texts of the parts with their titles, and last all the facts.
    shown: Vec<String>,
}

impl Reading {
    /// Call it with what is about to be drawn. Returns whether that is something else than before.
    pub fn look(&mut self, parts: &[Part], facts: &[String]) -> bool {
        let part = |part: &Part| format!("{}\n{}", part.title.as_str(), part.text.as_str());
        self.shown = parts.iter().map(part).collect();
        self.shown.push(facts.join("\n"));
        let shown = self.shown.iter().map(|text| Text::new(text)).collect();
        self.steady.shows(shown)
    }

    /// See [`Steady::seen`]. `at` is the place of the part, or the number of parts for the facts.
    pub fn seen(&mut self, at: usize, part: Range<usize>, layout: [usize; 2]) {
        if let Some(text) = self.shown.get(at) {
            self.steady.seen(text, part, layout);
        }
    }

    /// See [`Steady::on_screen`].
    pub fn on_screen(&mut self, now: Duration) -> bool {
        self.steady.on_screen(now)
    }

    /// See [`Steady::away`].
    pub fn away(&mut self) {
        self.steady.away();
    }

    /// See [`Steady::stood_still`].
    pub fn stood_still(&mut self, now: Duration) -> bool {
        self.steady.stood_still(now)
    }

    /// See [`Steady::opens_at`].
    pub fn opens_at(&self) -> Option<Duration> {
        self.steady.opens_at()
    }

    /// Whether all of it has been on the screen.
    pub fn read(&self) -> bool {
        !self.shown.is_empty() && self.shown.iter().all(|text| self.steady.read(text))
    }

    /// Whether the parts are started by what was `pressed` then.
    pub fn starts(&self, pressed: Duration) -> Yes {
        let each = self
            .shown
            .iter()
            .map(|text| self.steady.keeps(pressed, text));
        let each: Vec<Yes> = each.collect();
        match () {
            () if each.is_empty() || each.contains(&Yes::Unread) => Yes::Unread,
            () if each.iter().all(|yes| *yes == Yes::Counts) => Yes::Counts,
            () => Yes::TooEarly,
        }
    }
}

/// The ids for [`Command::OpenParts`](crate::Command::OpenParts) of those that did not begin.
pub fn not_started(sessions: &[Option<&SessionEntry>]) -> Vec<SessionId> {
    let sessions = sessions.iter().flatten();
    let waits = sessions.filter(|entry| State::of(entry) == State::NotStarted);
    waits.map(|entry| entry.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use piecrust_core::{Block, Event, MessageEnd, step};

    use super::*;
    use crate::memory::HOLD;

    fn called(calls: &[(&str, &str, bool)]) -> Session {
        let mut session = Session::default();
        for (at, (name, input, failed)) in calls.iter().enumerate() {
            let (call, name, input) = (at.to_string(), (*name).to_owned(), (*input).to_owned());
            let block = Block::Tool {
                call: call.clone(),
                name: name.clone(),
                input: input.clone(),
            };
            for event in [
                Event::MessageStarted,
                Event::MessageFinished {
                    blocks: vec![block],
                    end: MessageEnd::Complete,
                },
                Event::ToolStarted {
                    call: call.clone(),
                    name,
                    input,
                },
                Event::ToolFinished {
                    call,
                    output: String::new(),
                    failed: *failed,
                },
            ] {
                step(&mut session, event);
            }
        }
        session
    }

    fn input(texts: &[&str]) -> String {
        let part = |text: &&str| serde_json::json!({ "title": "t", "text": text });
        let parts: Vec<_> = texts.iter().map(part).collect();
        serde_json::json!({ "parts": parts }).to_string()
    }

    fn texts(session: &Session) -> Vec<String> {
        let parts = proposal(session).unwrap_or_default();
        let texts = parts.iter().map(|part| part.text.as_str().to_owned());
        texts.collect()
    }

    #[test]
    fn cp34_shown_proposal_is_not_the_newest_that_can_be_started() {
        let (one, two) = (input(&["a", "b"]), input(&["c", " d\u{200b}\n"]));
        let long = input(&["a", "b", "c", "d", "e"]);
        let slash = input(&["a", "/b"]);
        assert_eq!(texts(&called(&[(TOOL, &one, false)])), ["a", "b"]);
        let both = [(TOOL, &*one, false), (TOOL, &*two, false)];
        assert_eq!(texts(&called(&both)), ["c", "d\u{fffd}"]);
        for other in [
            ("bash", &*two, false),
            (TOOL, &*two, true),
            (TOOL, &*long, false),
            (TOOL, &*slash, false),
            (TOOL, "{", false),
            (TOOL, r#"{"parts":[{"title":"t"},{"text":"x"}]}"#, false),
        ] {
            let calls = [(TOOL, &*one, false), other];
            assert_eq!(texts(&called(&calls)), ["a", "b"], "{other:?}");
            assert_eq!(proposal(&called(&[other])), None, "{other:?}");
        }
    }

    fn look() -> Look {
        Look {
            commit: Text::new("0123456789"),
            uncommitted: Some(3),
            model: Text::new("claude-opus-5-5"),
            effort: Some(piecrust_core::status::Effort::High),
            fast: vec![Text::new("claude-opus-5-5")],
            fallbacks: vec![Text::new("claude-opus-5")],
            advice: true,
            share: Some(1_250_000),
            missing: vec![0, 1],
        }
    }

    #[test]
    fn cp34_something_that_a_start_means_is_unsaid() {
        let said = facts(&look()).join("\n");
        for word in [
            "0123456에서",
            "전용 폴더",
            "Opus 5.5, 생각 높음",
            "빠른 모드(Opus 5.5)",
            "대신 답할 모델(Opus 5)",
            "조언",
            "파트마다 $1.25, 이 세션에 $1.25",
            "커밋 안 한 파일: 3개는 파트에 없습니다",
            "승인: 파트마다",
        ] {
            assert!(said.contains(word), "{word}: {said}");
        }
        let without = Look {
            share: None,
            uncommitted: None,
            ..look()
        };
        let said = facts(&without).join("\n");
        assert!(said.contains("한도 없이") && said.contains("확인하지 못했습니다"));
        // The line above the texts says the same.
        let line = "세션 2개 · Opus 5.5 · 파트마다 $1.25까지";
        assert_eq!(brief(&look()), line);
        assert!(brief(&without).ends_with(" · 비용 한도 없음"));
    }

    fn entry(running: bool, waits: bool, approvals: u32) -> SessionEntry {
        SessionEntry {
            id: SessionId::new(2),
            workspace: Text::new("/w"),
            branch: Some(Text::new("piecrust/00000000")),
            name: None,
            first_prompt: Text::new("p"),
            last_used: 0,
            running,
            approvals,
            part: Some(PartOf {
                lead: SessionId::new(1),
                proposal: key(&[Part::new("t", "a"), Part::new("t", "b")]),
                place: 1,
                waits,
            }),
        }
    }

    #[test]
    fn cp34_part_looks_successful_or_its_state_is_another() {
        for (running, waits, approvals, said) in [
            (false, true, 0, "시작하지 않음"),
            (true, true, 0, "열려 있음"),
            (true, false, 0, "열려 있음"),
            (true, false, 2, "승인 대기 2"),
            (false, false, 0, "끝남"),
        ] {
            let state = State::of(&entry(running, waits, approvals));
            assert_eq!(state.to_string(), said);
        }
        let merged = merge(&entry(false, false, 0));
        assert_eq!(merged.as_deref(), Some("git merge piecrust/00000000"));
    }

    #[test]
    fn cp34_session_of_another_lead_or_proposal_is_taken_for_a_part() {
        let entries = [entry(true, false, 0)];
        let (lead, other) = (SessionId::new(1), SessionId::new(3));
        let parts = [Part::new("t", "a"), Part::new("t", "b")];
        let places = |lead: &SessionId, parts: &[Part]| -> Vec<bool> {
            let found = sessions(&entries, lead.as_str(), parts);
            found.iter().map(Option::is_some).collect()
        };
        assert_eq!(places(&lead, &parts), [false, true]);
        assert_eq!(places(&other, &parts), [false, false]);
        let another = [Part::new("t", "b"), Part::new("t", "a")];
        assert_eq!(places(&lead, &another), [false, false]);
        assert_eq!(running(&entries, lead.as_str()).count(), 1);
        assert_eq!(running(&entries, other.as_str()).count(), 0);
        assert_eq!(running(&[entry(false, true, 0)], lead.as_str()).count(), 0);
    }

    #[test]
    fn cp34_button_counts_before_all_of_it_was_on_the_screen() {
        let parts = [Part::new("t", "a"), Part::new("t", "b")];
        let facts = facts(&look());
        let mut reading = Reading::default();
        assert_eq!(reading.starts(9 * HOLD), Yes::Unread, "nothing was drawn");
        assert!(reading.look(&parts, &facts));
        for at in 0..3 {
            reading.on_screen(Duration::ZERO);
            assert_eq!(reading.starts(9 * HOLD), Yes::Unread, "{at}");
            reading.seen(at, 0..5, [5, 0]);
        }
        reading.on_screen(HOLD);
        assert!(reading.read());
        assert_eq!(reading.starts(HOLD / 2), Yes::TooEarly);
        assert_eq!(reading.starts(2 * HOLD), Yes::Counts);
        // Another share is another thing to read.
        let other = super::facts(&Look {
            share: None,
            ..look()
        });
        assert!(reading.look(&parts, &other));
        reading.on_screen(3 * HOLD);
        assert_eq!(reading.starts(9 * HOLD), Yes::Unread);
    }
}
