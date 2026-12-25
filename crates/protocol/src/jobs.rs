//! What the panel for jobs shows: what the agent left running inside, and the host commands that
//! the user approved.
//!
//! The two never mix. [`Inside`] is read from a note of the extension, which any code inside can
//! forge. [`Commands`] is the answer to [`Ask::Commands`](crate::Ask::Commands) and comes from the
//! journal of the approvals and from the session process that runs them.

use std::borrow::Cow;

use piecrust_core::{STOP_JOB, Session, Source, Sourced, Text, Turn};
use serde::{Deserialize, Serialize};

/// The name of the note.
pub const NOTE: &str = "jobs";

/// Under the jobs inside, because the list says less than everything.
pub const NOT_ALL: &str =
    "여기에 없는 프로세스도 안에서 돌 수 있습니다. 세션을 끝내면 안의 것은 모두 끝납니다.";
/// Where a user looks for a server.
pub const ONLY_NODE_SERVERS: &str = "macOS의 샌드박스 안에서는 Node로 도는 개발 서버만 뜹니다. \
    뜬 서버는 브라우저 목록에서 열 수 있습니다.";
/// How a host command that runs is stopped.
pub const STOPS_WITH_THE_RUN: &str = "호스트 명령은 지금 작업을 중단하면 함께 끝납니다.";
/// The line in the app when [`Inside::ended_since`] says so. Nothing from inside is in it.
pub const ENDED: &str = "안에서 돌던 작업이 끝났다고 합니다. 작업 패널에서 볼 수 있습니다";
/// A [`stop`] that did not reach the session.
pub const NOT_STOPPED: &str = "작업을 멈추라는 요청이 닿지 않았습니다. 다시 눌러 주세요";

/// The commands that the extension runs in the background, the newest first, each with its number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inside(pub Vec<(u32, Job)>);

impl Sourced for Inside {
    const SOURCE: Source = Source::Inside;
}

/// Host commands that the user approved in this session, the newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commands {
    pub commands: Vec<Job>,
    /// How many earlier ones are left out.
    pub more: usize,
}

impl Sourced for Commands {
    const SOURCE: Source = Source::Outside;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub command: Text,
    pub state: State,
    /// Seconds since 1970. `None` for a host command of an earlier session process.
    pub since: Option<u64>,
    pub until: Option<u64>,
    /// The end of what it wrote. That of a host command is there when it has ended.
    pub output: Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Running,
    /// With this exit status.
    Exited(i32),
    /// By this signal.
    Killed(i32),
    /// Somebody stopped it.
    Stopped,
    NotStarted,
    /// It did not succeed, and nobody has written down more.
    Failed,
    /// It ran or may have run.
    Unknown,
}

impl Job {
    pub fn runs(&self) -> bool {
        self.state == State::Running
    }

    /// If it ran until now, when it ended is not known.
    fn end(&mut self, state: State) {
        if self.runs() {
            (self.state, self.since) = (state, None);
        }
    }

    /// Whether it did not do what it was meant to.
    pub fn failed(&self) -> bool {
        match self.state {
            State::Exited(status) => status != 0,
            State::Killed(_) | State::NotStarted | State::Failed => true,
            State::Running | State::Stopped | State::Unknown => false,
        }
    }

    /// How it goes at this second since 1970, in one line.
    pub fn standing(&self, now: u64) -> String {
        let state = match self.state {
            State::Running => "실행 중".to_owned(),
            State::Exited(0) => "끝남 · 종료 코드 0".to_owned(),
            State::Exited(status) => format!("실패 · 종료 코드 {status}"),
            State::Killed(signal) => format!("강제로 끝남 · signal {signal}"),
            State::Stopped => "멈춤".to_owned(),
            State::NotStarted => "시작하지 못함".to_owned(),
            State::Failed => "실패".to_owned(),
            State::Unknown => "결과를 모름".to_owned(),
        };
        let until = if self.runs() { Some(now) } else { self.until };
        match (self.since, until) {
            (Some(since), Some(until)) => {
                format!("{state} · {}", span(until.saturating_sub(since)))
            }
            _ => state,
        }
    }
}

/// `5초`, `3분 5초` or `2시간 3분`.
fn span(seconds: u64) -> String {
    match (seconds / 60, seconds % 60) {
        (0, seconds) => format!("{seconds}초"),
        (minutes @ 1..60, seconds) => format!("{minutes}분 {seconds}초"),
        (minutes, _) => format!("{}시간 {}분", minutes / 60, minutes % 60),
    }
}

/// One job as the extension writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Told {
    id: u32,
    command: String,
    state: State,
    since: u64,
    until: Option<u64>,
    output: Vec<String>,
}

impl Inside {
    /// Without a note there is no job. `Err` is a sentence for the user: something else than our
    /// extension wrote the note. With the harness all of them have ended, whatever its last note
    /// says.
    pub fn read(session: &Session) -> Result<Self, &'static str> {
        let Some(note) = session.status().note(NOTE) else {
            return Ok(Self::default());
        };
        let told: Vec<Told> = serde_json::from_str(note.as_str())
            .map_err(|_| "안에서 온 작업 목록을 읽을 수 없습니다")?;
        // JSON can spell what the note itself could not hold, so all of it is made safe again.
        let job = |told: Told| {
            let mut job = Job {
                command: Text::new(&told.command),
                state: told.state,
                since: Some(told.since),
                until: told.until,
                output: Text::new(&told.output.join("\n")),
            };
            if session.turn() == Turn::Ended {
                job.end(State::Stopped);
            }
            (told.id, job)
        };
        Ok(Self(told.into_iter().map(job).collect()))
    }

    pub fn running(&self) -> usize {
        self.0.iter().filter(|(_, job)| job.runs()).count()
    }

    /// Whether one that ran before has ended.
    pub fn ended_since(&self, before: &Self) -> bool {
        let ran = |id: u32| before.0.iter().any(|(was, job)| *was == id && job.runs());
        self.0.iter().any(|(id, job)| !job.runs() && ran(*id))
    }
}

impl Commands {
    /// What to show and count of them. After the session has ended none runs, and how one ended
    /// that ran was not heard of here.
    pub fn now(&self, session: &Session) -> Cow<'_, Self> {
        if session.turn() != Turn::Ended || self.running() == 0 {
            return Cow::Borrowed(self);
        }
        let mut ended = self.clone();
        for job in &mut ended.commands {
            job.end(State::Unknown);
        }
        Cow::Owned(ended)
    }

    pub fn running(&self) -> usize {
        self.commands.iter().filter(|job| job.runs()).count()
    }
}

/// The prompt that ends one job inside. The extension takes it, and it never reaches the model.
pub fn stop(id: u32) -> String {
    format!("{STOP_JOB}{id}")
}

/// Whether this is what [`stop`] made. A session that did not take it gives it back, and it is
/// no words of the user.
pub fn stops(prompt: &str) -> bool {
    let id = prompt.rsplit(' ').next().and_then(|id| id.parse().ok());
    id.is_some_and(|id| stop(id) == prompt)
}
