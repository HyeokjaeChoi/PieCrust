//! What the panel for jobs shows: what the agent left running inside, its explorers, and the host
//! commands that the user approved.
//!
//! The two never mix. [`Inside`] is read from a note of the extension, which any code inside can
//! forge. [`Commands`] is the answer to [`Ask::Commands`](crate::Ask::Commands) and comes from the
//! journal of the approvals and from the session process that runs them.

use std::borrow::Cow;

use piecrust_core::cost::of_maker;
use piecrust_core::{STOP_JOB, Session, Source, Sourced, Text, Turn, quoted};
use serde::{Deserialize, Serialize};

/// The name of the note.
pub const NOTE: &str = "jobs";
/// The name of the note about the explorers, which are a second model inside. The user's own agents
/// and the models that give advice are in it too: they are run, shown and stopped the same way.
pub const EXPLORERS: &str = "explore";
/// Over the explorers. They run with the rights of the agent, so this promises nothing.
pub const EXPLORERS_ARE: &str = "에이전트가 부른 탐색자, 내 에이전트, 조언입니다. 탐색자와 조언은 읽기만 하도록 꾸몄습니다. \
     샌드박스와 권한은 모두 에이전트와 같습니다.";

/// Under the jobs inside, because the list says less than everything.
pub const NOT_ALL: &str =
    "여기에 없는 프로세스도 안에서 돌 수 있습니다. 세션을 끝내면 안의 것은 모두 끝납니다.";
/// Where a user looks for a server.
pub const ONLY_NODE_SERVERS: &str = "macOS의 샌드박스 안에서는 Node로 실행하는 개발 서버만 뜹니다. \
    뜬 서버는 브라우저 목록에서 열 수 있습니다.";
/// How a host command that runs is stopped.
pub const STOPS_WITH_THE_RUN: &str = "호스트 명령은 지금 작업을 중단하면 함께 끝납니다.";
/// The line in the app when [`Inside::ended_since`] says so. Nothing from inside is in it.
pub const ENDED: &str = "안에서 실행 중이던 작업이 끝났다고 합니다. 작업 패널에서 볼 수 있습니다";
/// A [`stop`] that did not reach the session.
pub const NOT_STOPPED: &str = "작업을 멈추라는 요청이 닿지 않았습니다. 다시 눌러 주세요";

/// The commands that the extension runs in the background, the newest first, each with its number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inside(pub Vec<(u32, Job)>);

impl Sourced for Inside {
    const SOURCE: Source = Source::Inside;
}

/// The explorers, the newest first, each with its number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Explorers {
    /// Programs for searching that are not there, so that they were given fewer tools.
    missing: Vec<Program>,
    pub each: Vec<(u32, Explorer)>,
}

impl Sourced for Explorers {
    const SOURCE: Source = Source::Inside;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explorer {
    /// Which one of the user's agents it is, or that it gives advice, and its model. What is in
    /// quotes was chosen by code inside, like the task. All of it is on one line.
    pub who: Text,
    /// The same with the name of the model in the place of its identifier, if it is a known one.
    pub brief: Text,
    /// Then also that name with the identifier.
    pub model: Option<(&'static str, Text)>,
    /// Its task in the place of the command, and what it did and answered in that of the output.
    pub job: Job,
}

/// What one of [`Explorers`] is that is no explorer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
enum Role {
    /// One of the user's own, with this name.
    Agent(String),
    Advice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Program {
    Rg,
    Fd,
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
    /// An explorer has answered.
    Done,
    /// An explorer was stopped at its limit of time or of answers.
    Limit,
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
            State::Running | State::Stopped | State::Unknown | State::Done | State::Limit => false,
        }
    }

    /// How it goes at this second since 1970, in one line.
    pub fn standing(&self, now: u64) -> String {
        let state = match self.state {
            State::Running => "실행 중".to_owned(),
            State::Exited(0) => "완료 · 종료 코드 0".to_owned(),
            State::Exited(status) => format!("실패 · 종료 코드 {status}"),
            State::Killed(signal) => format!("강제 종료됨 · signal {signal}"),
            State::Stopped => "멈춤".to_owned(),
            State::NotStarted => "시작하지 못함".to_owned(),
            State::Failed => "실패".to_owned(),
            State::Unknown => "결과를 모름".to_owned(),
            State::Done => "완료".to_owned(),
            State::Limit => "한도에 닿아 멈춤".to_owned(),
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

/// One job or explorer as the extension writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Told {
    id: u32,
    command: String,
    state: State,
    since: u64,
    until: Option<u64>,
    output: Vec<String>,
    /// An explorer says which.
    model: Option<String>,
    role: Option<Role>,
}

impl Told {
    /// JSON can spell what the note itself could not hold, so all of it is made safe again. With
    /// the harness all of them have ended, whatever its last note says.
    fn job(self, session: &Session) -> (u32, Job) {
        let mut job = Job {
            command: Text::new(&self.command),
            state: self.state,
            since: Some(self.since),
            until: self.until,
            output: Text::new(&self.output.join("\n")),
        };
        if session.turn() == Turn::Ended {
            job.end(State::Stopped);
        }
        (self.id, job)
    }
}

impl Inside {
    /// Without a note there is no job. `Err` is a sentence for the user: something else than our
    /// extension wrote the note.
    pub fn read(session: &Session) -> Result<Self, &'static str> {
        let Some(note) = session.status().note(NOTE) else {
            return Ok(Self::default());
        };
        let told: Vec<Told> = serde_json::from_str(note.as_str())
            .map_err(|_| "안에서 온 작업 목록을 읽을 수 없습니다")?;
        Ok(Self(told.into_iter().map(|one| one.job(session)).collect()))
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

impl Explorers {
    /// As [`Inside::read`].
    pub fn read(session: &Session) -> Result<Self, &'static str> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Note {
            missing: Vec<Program>,
            explorers: Vec<Told>,
        }
        const UNREADABLE: &str = "안에서 온 탐색자 목록을 읽을 수 없습니다";
        let Some(note) = session.status().note(EXPLORERS) else {
            return Ok(Self::default());
        };
        let note: Note = serde_json::from_str(note.as_str()).map_err(|_| UNREADABLE)?;
        let each = |mut one: Told| {
            let id = one.model.take().ok_or(UNREADABLE)?;
            let known = of_maker(&id);
            let role = one.role.take();
            let who = |model: &str| {
                Text::new(&match &role {
                    None => model.to_owned(),
                    Some(Role::Agent(name)) => format!("내 에이전트 {} · {model}", quoted(name)),
                    Some(Role::Advice) => format!("조언 · {model}"),
                })
            };
            let whole = who(&quoted(&id));
            let brief = known.map_or_else(|| whole.clone(), who);
            one.command = quoted(&one.command);
            let model = known.map(|name| (name, Text::new(&id)));
            let (number, job) = one.job(session);
            let one = Explorer {
                who: whole,
                brief,
                model,
                job,
            };
            Ok::<_, &str>((number, one))
        };
        Ok(Self {
            missing: note.missing,
            each: note
                .explorers
                .into_iter()
                .map(each)
                .collect::<Result<_, _>>()?,
        })
    }

    /// One line about what the explorers cannot search, and which program is missing for it.
    pub fn limited(&self) -> Option<&'static str> {
        let missing = |program| self.missing.contains(&program);
        match (missing(Program::Rg), missing(Program::Fd)) {
            (false, false) => None,
            (true, false) => Some("ripgrep(rg)이 없어 탐색자는 파일 내용을 검색하지 못합니다"),
            (false, true) => Some("fd가 없어 탐색자는 파일 이름을 검색하지 못합니다"),
            (true, true) => {
                Some("ripgrep(rg)과 fd가 없어 탐색자는 검색 없이 파일을 읽고 폴더만 봅니다")
            }
        }
    }

    pub fn running(&self) -> usize {
        self.each.iter().filter(|(_, one)| one.job.runs()).count()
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

/// The prompt that ends one explorer. It begins as [`stop`] does, so it is no word of the user
/// for the session either.
pub fn stop_explorer(id: u32) -> String {
    format!("{STOP_JOB}explorer {id}")
}

/// Whether this is what [`stop`] or [`stop_explorer`] made. A session that did not take it gives
/// it back, and it is no words of the user.
pub fn stops(prompt: &str) -> bool {
    let id = prompt.rsplit(' ').next().and_then(|id| id.parse().ok());
    id.is_some_and(|id| stop(id) == prompt || stop_explorer(id) == prompt)
}
