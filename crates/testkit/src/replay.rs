//! The other end of a UI's link, made up: for the tests of a UI, and to look at one without a
//! session process.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use piecrust_client::approval::{self, Answer, Ending, Question, What};
use piecrust_client::attach::ATTACHED_MARK;
use piecrust_client::browser::{
    Asks, Browser, Engine, Input, Mark, Mouse, Picture, Tab, Taken, ToBrowser, Watched,
};
use piecrust_client::review::{Discarded, Review};
use piecrust_client::{
    Ask, Changes, Check, Command, Config, Desk, Found, Health, Hit, Kept, KeptAnswer, Link, Open,
    Server, SessionEntry, SettingsFile, Update,
};
use piecrust_core::cost::Cost;
use piecrust_core::find::Words;
use piecrust_core::status::{Compacted, Effort, Order, Report};
use piecrust_core::{
    Block, Effect, Event, FilePath, MessageEnd, PromptAnswer, Session, Text, images, step,
};
use piecrust_protocol::SessionId;
use piecrust_protocol::aside::AsideAsk;
use piecrust_protocol::memory::{Memory, Note, Remember};
use piecrust_protocol::parts::{self, Made};
use piecrust_protocol::points::{Look, WAY_BACK};
use piecrust_protocol::terminal::{Screen, TerminalAsk};

use crate::fixtures;

const PIECE_EVERY: Duration = Duration::from_millis(40);
/// 0.6 s of them.
const TICK_AFTER: u32 = 15;
/// Who searches the web in the replay.
const SEARCHED_BY: &str = "Anthropic";

/// What a session process would hold of a link.
pub struct FarEnd {
    pub updates: SyncSender<Update>,
    commands: tokio::sync::mpsc::Receiver<Command>,
}

impl FarEnd {
    /// The commands so far.
    pub fn sent(&mut self) -> Vec<Command> {
        std::iter::from_fn(|| self.commands.try_recv().ok()).collect()
    }

    /// Waits for the next command. Nothing if the UI is gone.
    pub fn wait(&mut self) -> Option<Command> {
        self.commands.blocking_recv()
    }
}

/// A link with room for this many commands, and nobody at the other end but the caller.
pub fn link(commands: usize) -> (Link, FarEnd) {
    let (to_ui, updates) = sync_channel(256);
    let (commands, from_ui) = tokio::sync::mpsc::channel(commands);
    let far = FarEnd {
        updates: to_ui,
        commands: from_ui,
    };
    (Link { updates, commands }, far)
}

/// The folder of its own that the session of `apart` works in.
const APART: &str = "~/.piecrust-work/parser-1a2b3c4d";

/// The kind of thing that PieCrust itself says at the end of a turn, on several lines.
const ANNOUNCED: &str = "에이전트의 커밋 2개를 저장소로 꺼냈습니다.\n\
    abc1234 파서가 Windows 줄바꿈을 남기지 않게 한다\n\
    def5678 줄 나누기 테스트를 더한다\n\
    커밋 1개는 꺼내지 않았습니다: 0badcafe는 .git 밖을 가리키는 심볼릭 링크를 더합니다.";

/// What every prompt is answered with. Long, so that a picture finds it half said.
const ANSWER: &str = "파서의 줄 나누기를 다시 살펴보겠습니다.\n\n\
    지금 코드는 `split('\\n')`으로 줄을 나눕니다. 이렇게 하면 Windows에서 만든 파일은 줄마다 `\\r`이 \
    하나씩 남고, 빈 줄을 비교하는 곳에서 어긋납니다. `lines()`는 `\\r\\n`과 `\\n`을 모두 줄 끝으로 \
    보기 때문에 따로 지울 필요가 없습니다.\n\n\
    다만 두 가지는 확인해야 합니다. 첫째, 파일 끝의 줄바꿈 뒤에 생기던 빈 줄이 이제는 생기지 \
    않습니다. 줄 수를 세는 곳이 이 빈 줄에 기대고 있는지 찾아보겠습니다. 둘째, 홀로 있는 `\\r`은 \
    그대로 남습니다. 오래된 Mac 형식까지 읽어야 한다면 따로 처리해야 합니다.\n\n\
    테스트를 먼저 하나 더하겠습니다. 끝에 줄바꿈이 있는 파일과 없는 파일을 나란히 두고, 두 \
    경우의 줄 수가 같은지 봅니다. 통과하면 나머지 테스트를 다시 돌려 다른 곳이 달라지지 않았는지 \
    확인하겠습니다.";

/// A prompt that comes back, for a picture of that.
const REFUSED: &str = "줄 끝 테스트를 Windows에서도 돌려 줘";

/// The lines of `boundary` for a key that is not there, on macOS.
const NO_KEY: &str = "Anthropic의 API key가 없습니다. 터미널에서 이 명령을 실행하세요.\n\
    security add-generic-password -s PieCrust -a anthropic-api-key -T \"\" -w\n\
    까닭: Keychain에 항목이 없습니다.\n\
    명령이 key를 물으면 붙여 넣고 Enter를 누르세요. 입력한 글자는 보이지 않습니다.\n\
    -T를 비워 두면 `security`까지 모든 프로그램이 key를 읽기 전에 사용자에게 묻습니다.";

/// The line of the session about this, as it words it.
fn settled(what: &What, ending: &Ending) -> String {
    let (did, did_not) = match what {
        What::Push { .. } | What::McpCall { .. } => ("보냈습니다", "보내지 않았습니다"),
        What::Host(_) => ("이 세션이 끝날 때까지 열어 둡니다", "열지 않았습니다"),
        What::Command { .. } => ("실행했습니다", "실행하지 않았습니다"),
    };
    let what = what.in_short();
    match ending {
        Ending::Refused => format!("거부함 · {what}. {did_not}."),
        _ => format!("승인함 · {what}. {did}."),
    }
}

/// The links that a [`desk`] has made, and what each began with. The last one is in use.
pub type Links = Rc<RefCell<Vec<(Option<Open>, FarEnd)>>>;

/// A desk whose links have room for four commands and lead to the caller.
pub fn desk(open: Option<Open>) -> (Desk, Links) {
    let links = Links::default();
    let made = Rc::clone(&links);
    let dial = move |open| {
        let (link, far) = link(4);
        made.borrow_mut().push((open, far));
        link.commands
    };
    (Desk::new(Box::new(dial), open), links)
}

/// The UI is attached to this session, with the id that [`id`] makes of the number.
pub fn attached(number: u64, workspace: &str, session: Session) -> Update {
    Update::Attached {
        id: id(number),
        workspace: Text::new(workspace),
        folder: workspace.into(),
        session: Box::new(session),
    }
}

/// The same, for a session in a folder of its own that was made from `~/work/parser`.
fn apart(mut update: Update) -> Update {
    if let Update::Attached { folder, .. } = &mut update {
        folder.chosen = "~/work/parser".into();
        folder.branch = Some(Text::new("piecrust/1a2b3c4d"));
    }
    update
}

/// A line in the list of sessions, with the id that [`id`] makes of the number.
#[expect(clippy::expect_used, reason = "16 digits are an id")]
pub fn entry(
    number: u64,
    workspace: &str,
    prompt: &str,
    minutes: u64,
    running: bool,
) -> SessionEntry {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    SessionEntry {
        id: id(number).parse().expect("16 digits"),
        workspace: Text::new(workspace),
        branch: None,
        name: None,
        first_prompt: Text::new(prompt),
        last_used: now.map_or(0, |now| now.as_secs()) - minutes * 60,
        running,
        approvals: 0,
        part: None,
    }
}

pub fn id(number: u64) -> String {
    format!("{number:016x}")
}

/// A session process that makes everything up. A prompt gets an answer piece by piece, that an
/// abort stops. The prompt `panic` makes its thread panic, `quit` makes it go away, `refuse` comes
/// back, and `say` makes `PieCrust` say something.
#[derive(Clone)]
pub struct Replay {
    name: String,
    address: String,
    /// Called when a UI asks for the list.
    pub on_list: Option<fn()>,
}

impl Replay {
    /// `ticking` (a `plan` with jobs, that moves on while it answers the first prompt), `short`,
    /// `makers` (a `short` with models of two makers), `searching` and `search-waits` (a `short`
    /// with the web search on, or its key still being read),
    /// `talk`, `review` (a `talk` with a short diff), `waits` (its diagnosis never comes), `plan`,
    /// `memory`, `team` (a proposal of three parts, and after a start one that did not begin, one
    /// that waits for two approvals and one that has ended), `goal` (in its second run),
    /// `goal-reached`, `goal-stuck`, `long`, `line`, `stream`, `links <address>`, `hostile`,
    /// `tools`, `problem`,
    /// `jobs`, `explore` (jobs and explorers), `costs`, `damaged` (the record of the costs),
    /// `empty`, `first` (no session was ever saved), `connecting` (none ever comes), `refused`
    /// (none starts), `nokey` (none starts for want of a key), `question` (the model asks),
    /// `build` (it runs in a process of another build), `approval` (it asks one question after
    /// the other), `browser <what>` (what its panel shows: `page`, `agent`, `many`, `lists`,
    /// `asks`, `web`, `refused` (with an address that a tab of the web opens), `none`, `bare` (no
    /// server either), `starting`, `failed`, `elsewhere` or `approval`)
    /// or `servers` (a `short` with three servers: 5173 runs without an address, 3000
    /// runs and is offered, 8080 stopped; an offer of 5173 fails, so that no browser opens),
    /// `terminal` (a shell with a prompt), `terminal-ended` (its shell has ended) or `apart` (a
    /// `short` in a folder of its own, on a branch).
    pub fn new(name: &str) -> io::Result<Self> {
        let (name, address) = name.split_once(' ').unwrap_or((name, ""));
        let replay = Self {
            name: name.to_owned(),
            address: address.to_owned(),
            on_list: None,
        };
        let known = replay.events().is_some();
        known
            .then_some(replay)
            .ok_or_else(|| io::Error::other(format!("no such fixture: {name}")))
    }

    fn events(&self) -> Option<Vec<Event>> {
        Some(match self.name.as_str() {
            "short" | "makers" | "searching" | "search-waits" | "picturing" | "painters"
            | "servers" | "untouched" | "account" | "apart" => fixtures::short_session(),
            "talk" | "review" | "waits" => fixtures::talk(),
            "plan" => fixtures::planning_session(),
            "memory" => fixtures::remembering_session(),
            "goal" => fixtures::goal_session(2, None),
            "goal-reached" => fixtures::goal_session(3, Some(fixtures::REACHED)),
            "goal-stuck" => fixtures::goal_session(2, Some(fixtures::STUCK)),
            "team" => fixtures::team_session(),
            "question" => {
                let mut events = fixtures::talk();
                // A question comes out of a run.
                events.extend(fixtures::prompt("줄 끝 처리를 고쳐 줘"));
                events.push(Event::Asked {
                    id: "q1".into(),
                    question: "줄 나누기를 어느 쪽에서 고칠까요?".into(),
                    choices: vec![
                        "파서에서 \\r을 지웁니다".into(),
                        "읽는 곳에서 줄바꿈을 통일합니다".into(),
                    ],
                });
                events
            }
            "ticking" => {
                let mut events = fixtures::planning_session();
                events.push(fixtures::jobs());
                events
            }
            "long" => fixtures::long_session(500),
            "chatter" => fixtures::long_talk(500),
            "line" => fixtures::long_line(20_000),
            "stream" => fixtures::stream_without_breaks(20_000),
            "links" => fixtures::images_and_links(&self.address),
            "hostile" => fixtures::hostile_session(),
            "tools" => fixtures::tools(),
            "problem" => {
                let mut events = fixtures::tools();
                // As pi gives a request that failed: the status, a space and the body.
                events.push(Event::Problem(
                    r#"429 {"type":"error","error":{"type":"rate_limit_error","message":"Number of request tokens has exceeded your per-minute rate limit"},"request_id":"req_011CZw5qkT3mVbN8"}"#
                        .into(),
                ));
                events.push(Event::RunSettled);
                events
            }
            "jobs" => {
                let mut events = fixtures::short_session();
                events.push(fixtures::jobs());
                events
            }
            "costs" => {
                let mut events = fixtures::short_session();
                events.push(Event::Costs(fixtures::costs()));
                events
            }
            "damaged" => vec![Event::Costs(Cost {
                damaged: true,
                ..Cost::default()
            })],
            "explore" => {
                let mut events = fixtures::short_session();
                events.extend([fixtures::jobs(), fixtures::explorers()]);
                events
            }
            "approval" | "letters" => fixtures::prompt("이미지를 빌드하고 push해 줘"),
            "terminal" | "terminal-ended" => fixtures::short_session(),
            "browser" => fixtures::short_session(),
            "empty" | "first" | "connecting" | "refused" | "nokey" | "build" => Vec::new(),
            _ => return None,
        })
    }

    fn more(&self) -> Vec<Event> {
        match self.name.as_str() {
            "makers" => vec![fixtures::two_makers()],
            "searching" => vec![Event::Searches(Some(SEARCHED_BY.into()))],
            "search-waits" => vec![Event::SearchAwaits(SEARCHED_BY.into())],
            "picturing" => vec![fixtures::painters(), Event::Images(Some("OpenAI".into()))],
            "painters" => vec![fixtures::painters()],
            _ => Vec::new(),
        }
    }

    fn shell(&self) -> Option<Screen> {
        let mut screen = fixtures::terminal();
        match self.name.as_str() {
            // The card of `approval` also lies over a sheet with a shell.
            "terminal" | "approval" => {}
            "terminal-ended" => {
                screen.ended = Some(0);
                screen.cursor = None;
            }
            _ => return None,
        }
        Some(screen)
    }

    /// In place of `piecrust_client::connect`.
    pub fn connect(&self, open: Option<Open>) -> Link {
        let (link, mut far) = link(16);
        let (forward, commands) = sync_channel(16);
        thread::spawn(move || {
            while let Some(command) = far.commands.blocking_recv() {
                if forward.send(command).is_err() {
                    return;
                }
            }
        });
        let mut process = Process {
            session: Session::default(),
            answers: 0,
            to_ui: far.updates,
            answer: Vec::new(),
            said: String::new(),
            queued: VecDeque::new(),
            sessions: if self.name == "first" {
                Vec::new()
            } else {
                sessions()
            },
            on_list: self.on_list,
            tick_in: if self.name == "ticking" {
                TICK_AFTER
            } else {
                0
            },
            memory: fixtures::memory(),
            browser: (self.name == "browser").then(|| self.address.clone()),
            page: None,
            short_diff: self.name == "review",
            waits: self.name == "waits",
            shell: self.shell(),
            rows: 0,
            refuses_offers: self.name == "servers",
            no_files: self.name == "untouched",
            signs_in: self.name == "account",
            questions: match self.name.as_str() {
                "letters" => fixtures::letters(),
                _ => fixtures::questions().map(|(question, _)| question),
            },
            more: self.more(),
            branched: None,
            team: self.name == "team",
        };
        let replay = self.clone();
        thread::spawn(move || {
            // It ends when the UI is gone.
            let _gone = process.begin(&replay, open, &commands);
        });
        link
    }
}

struct Process {
    session: Session,
    /// Prompts of the session that were answered.
    answers: u64,
    to_ui: SyncSender<Update>,
    /// What is left of the answer, last piece first.
    answer: Vec<String>,
    said: String,
    /// The flag says that it steers.
    queued: VecDeque<(String, bool)>,
    sessions: Vec<SessionEntry>,
    on_list: Option<fn()>,
    /// Pieces of an answer until a step is done and a job has ended. 0 for never.
    tick_in: u32,
    memory: Memory,
    /// What the browser shows once a UI watches it.
    browser: Option<String>,
    /// As it was last told.
    page: Option<Browser>,
    /// Two hunks that are both in sight.
    short_diff: bool,
    waits: bool,
    shell: Option<Screen>,
    /// The rows that the UI has room for.
    rows: u16,
    /// An address would open the user's real browser.
    refuses_offers: bool,
    /// Going back to a message would change no file.
    no_files: bool,
    /// The one MCP server is one where the user signs in.
    signs_in: bool,
    /// Asked one after the other.
    questions: [Question; 4],
    /// What the harness and the session process say after all else.
    more: Vec<Event>,
    /// The session that was branched off last, and how many files were put back for it.
    branched: Option<(String, Option<usize>)>,
    /// A start makes parts that stay in the list.
    team: bool,
}

/// The UI has gone.
struct Gone;

type Sent<T = ()> = Result<T, Gone>;

impl Process {
    fn tell(&self, update: Update) -> Sent {
        self.to_ui.send(update).map_err(|_| Gone)
    }

    fn begin(&mut self, replay: &Replay, open: Option<Open>, commands: &Receiver<Command>) -> Sent {
        match (replay.name.as_str(), open) {
            ("connecting", _) | (_, None) => {}
            ("refused", _) => {
                let why = "node가 PATH에 없습니다. pi 1.10.0에는 Node 22.19 이상이 필요합니다";
                return self.tell(Update::Problem(Text::new(why)));
            }
            ("nokey", _) => {
                let why = NO_KEY;
                return self.tell(Update::Problem(Text::new(why)));
            }
            ("build", _) => self.tell(Update::OtherBuild)?,
            (_, Some(_)) => {
                let events = replay.events().unwrap_or_default();
                let apart = replay.name == "apart";
                let workspace = if apart { APART } else { "~/work/parser" };
                self.attach(1, workspace, events)?;
            }
        }
        // After the session: a new one has no servers.
        if replay.name == "servers" {
            self.tell(Update::Servers(servers()))?;
        }
        if matches!(replay.name.as_str(), "approval" | "letters") {
            self.ask(0)?;
        }
        self.serve(commands)
    }

    /// The notes change as they would, so that both UIs can be tried by hand.
    fn remember(&mut self, asked: &Remember) {
        let entries = &mut self.memory.entries;
        match asked {
            Remember::List => {}
            Remember::Keep(text) => entries.push(Note {
                text: Text::new(text),
                session: SessionId::new(1),
                kept: 1_766_500_000,
            }),
            Remember::Forget(text) => entries.retain(|note| note.text.as_str() != text),
            Remember::ForgetFrom(session) => entries.retain(|note| note.session != *session),
        }
    }

    fn attach(&mut self, number: u64, workspace: &str, events: Vec<Event>) -> Sent {
        let mut session = Session::default();
        self.answers = 0;
        let status = fixtures::status().into_iter().chain(self.more.clone());
        for event in events.into_iter().chain(status) {
            step(&mut session, fixtures::numbered(&mut self.answers, event));
        }
        self.session = session.clone();
        self.answer.clear();
        self.queued.clear();
        self.said.clear();
        let update = attached(number, workspace, session);
        self.tell(if workspace == APART {
            apart(update)
        } else {
            update
        })
    }

    fn event(&mut self, event: Event) -> Sent<Vec<Effect>> {
        let event = fixtures::numbered(&mut self.answers, event);
        let effects = step(&mut self.session, event.clone());
        self.tell(Update::Event(event))?;
        Ok(effects)
    }

    #[expect(clippy::panic, reason = "a prompt asks for it")]
    fn serve(&mut self, commands: &Receiver<Command>) -> Sent {
        loop {
            let command = if self.answer.is_empty() {
                commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                commands.recv_timeout(PIECE_EVERY)
            };
            match command {
                Ok(Command::Submit(text)) => match text.as_str() {
                    "quit" => return Ok(()),
                    "panic" => panic!("asked to panic"),
                    "refuse" | REFUSED => self.tell(Update::Returned(text))?,
                    "say" => {
                        self.event(Event::Announced(ANNOUNCED.into()))?;
                    }
                    _ => self.submit(text, false)?,
                },
                Ok(Command::Steer(text)) => self.submit(text, true)?,
                // As the session does, with paths that no disk has.
                Ok(Command::Attach {
                    text,
                    steers,
                    files,
                }) => {
                    let mut prompt = format!("{text}{ATTACHED_MARK}");
                    for (number, file) in files.iter().enumerate() {
                        prompt.push_str(&format!("\n- /attached/{number}/{}", file.name));
                    }
                    self.submit(prompt, steers)?;
                }
                Ok(Command::Shell(command)) => {
                    if !self.event(Event::Shell(command))?.is_empty() {
                        self.event(Event::ShellDone {
                            output: "replay".into(),
                            failed: false,
                            cancelled: false,
                        })?;
                    }
                }
                Ok(Command::Reply { id, answer }) => {
                    self.event(Event::Reply { id, answer })?;
                }
                Ok(Command::Unqueue) => {
                    self.event(Event::Unqueue)?;
                    self.queued.clear();
                    self.held()?;
                }
                Ok(Command::Abort(_)) => self.abort()?,
                Ok(Command::Answer { id, answer, .. }) => {
                    let ending = match answer {
                        Answer::Approve => Ending::Done,
                        Answer::Deny => Ending::Refused,
                    };
                    let next = usize::try_from(id.number).unwrap_or_default();
                    if let Some(question) = self.questions.get(next.wrapping_sub(1)) {
                        let said = settled(&question.what, &ending);
                        self.event(Event::Announced(said))?;
                    }
                    self.tell(Update::Approval(approval::Event::Ended { id, ending }))?;
                    self.ask(next)?;
                }
                Ok(Command::Order(order)) => self.order(order)?,
                Ok(Command::Ask(Ask::Memory(asked))) => {
                    self.remember(&asked);
                    let found = Found::Memory(Ok(self.memory.clone()));
                    self.tell(Update::Found(Ask::Memory(asked), found))?;
                }
                Ok(Command::Ask(Ask::Changes)) if self.short_diff => {
                    let found = Found::Changes(Ok(fixtures::changes(SHORT_DIFF)));
                    self.tell(Update::Found(Ask::Changes, found))?;
                }
                Ok(Command::Ask(Ask::Terminal(asked))) if self.shell.is_some() => {
                    self.terminal(asked)?;
                }
                Ok(Command::Ask(ask @ Ask::Offer(port))) if self.refuses_offers => {
                    let found = Found::Offered(port, Err(Text::new("그 서버가 답하지 않습니다")));
                    self.tell(Update::Found(ask, found))?;
                }
                // The answers of the replay never change.
                Ok(Command::Ask(Ask::Aside(AsideAsk::Follow(_)))) => {}
                // Nothing follows: the page of the replay is not a real one.
                Ok(Command::Ask(Ask::McpFollow(_))) if self.signs_in => {}
                Ok(Command::Ask(ask @ (Ask::Mcp | Ask::McpSignIn(_) | Ask::McpSignOut(_))))
                    if self.signs_in =>
                {
                    let mcp = match ask {
                        Ask::McpSignOut(_) => fixtures::mcp_signed_out(),
                        _ => fixtures::mcp_sign_in(),
                    };
                    self.tell(Update::Found(ask, Found::Mcp(Ok(Box::new(mcp)))))?;
                }
                Ok(Command::Ask(Ask::Points(at))) if self.no_files => {
                    let empty = Look {
                        files: Vec::new(),
                        nameless: 0,
                        ..fixtures::look()
                    };
                    let found = Found::Points(at, Ok(empty));
                    self.tell(Update::Found(Ask::Points(at), found))?;
                }
                Ok(Command::Ask(Ask::Branch(asked))) => {
                    let files = asked.files.as_ref().map(|restore| restore.files.len());
                    self.branched = Some((asked.id.to_string(), files));
                    let ask = Ask::Branch(asked);
                    let found = found(&ask);
                    self.tell(Update::Found(ask, found))?;
                }
                Ok(Command::Ask(Ask::StartParts(asked))) if self.team => {
                    let parts = team_entries(&asked.parts);
                    self.sessions.splice(0..0, parts);
                    let ask = Ask::StartParts(asked);
                    let found = found(&ask);
                    self.tell(Update::Found(ask, found))?;
                }
                Ok(Command::Ask(Ask::Parts(parts))) if self.team => {
                    let mut look = parts_look(parts.len());
                    let made = parts::key(&parts);
                    let is_made = |entry: &SessionEntry| {
                        entry
                            .part
                            .as_ref()
                            .is_some_and(|part| part.proposal == made)
                    };
                    if self.sessions.iter().any(is_made) {
                        look.missing.clear();
                    }
                    let found = Found::Parts(Ok(Box::new(look)));
                    self.tell(Update::Found(Ask::Parts(parts), found))?;
                }
                Ok(Command::Ask(ask)) => {
                    let found = found(&ask);
                    self.tell(Update::Found(ask, found))?;
                }
                Ok(Command::Browser(ToBrowser::Watch { .. })) => self.watched()?,
                Ok(Command::Browser(ToBrowser::Pick(on))) => self.picks(on)?,
                Ok(Command::Browser(ToBrowser::Input(Input::Mouse {
                    does: Mouse::Presses,
                    ..
                }))) => self.take_element()?,
                Ok(Command::Browser(_)) => {}
                Ok(Command::End) => {
                    self.answer.clear();
                    self.event(Event::HarnessExited)?;
                }
                Ok(Command::Restart) => self.attach(1, "~/work/parser", Vec::new())?,
                Ok(Command::ListSessions) => {
                    if let Some(on_list) = self.on_list {
                        on_list();
                    }
                    self.tell(Update::Sessions(self.sessions.clone()))?;
                }
                Ok(Command::Kept(kept)) => {
                    let answer = self.keep(&kept);
                    self.tell(Update::Kept(kept, answer))?;
                }
                Ok(Command::Open(Open::New(workspace) | Open::Apart(workspace))) => {
                    self.attach(99, &workspace.to_string_lossy(), Vec::new())?;
                }
                Ok(Command::Open(Open::Existing(id))) => self.open(&id)?,
                Ok(Command::OpenParts(ids)) => {
                    for id in ids {
                        self.tell(Update::PartOpened(id, Ok(())))?;
                    }
                }
                Ok(Command::EndParts(lead)) => {
                    for entry in &mut self.sessions {
                        let part = entry.part.as_ref();
                        if part.is_some_and(|part| part.lead.as_str() == lead) {
                            (entry.running, entry.approvals) = (false, 0);
                        }
                    }
                    self.tell(Update::Sessions(self.sessions.clone()))?;
                }
                Ok(Command::Diagnose(_)) if self.waits => {}
                Ok(Command::Diagnose(_)) => self.tell(Update::Diagnosis(checks()))?,
                Ok(Command::Open(Open::Last(_))) => self.open(&id(1))?,
                Err(RecvTimeoutError::Timeout) => self.answer_on()?,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    }

    /// The browser as the replay `browser <what>` makes it up, with its one picture.
    fn watched(&mut self) -> Sent {
        let Some(what) = self.browser.clone() else {
            return Ok(());
        };
        let server = |port, running| Server {
            port,
            running,
            address: None,
        };
        let mut servers = vec![server(5173, true), server(3000, false)];
        if what == "bare" {
            servers.clear();
        }
        self.tell(Update::Servers(servers.into_iter().collect()))?;
        let tab = |id, of_agent, title: &str, address: &str| Tab {
            id,
            of_agent,
            web: false,
            title: Text::new(title),
            address: Text::new(address),
            loading: false,
            back: id == 1,
            forward: false,
        };
        let mut browser = Browser {
            engine: Engine::Running,
            watched: Watched::Here,
            shown: Some(1),
            tabs: vec![
                tab(1, false, "파서 데모", "http://localhost:5173/"),
                tab(2, true, "문서", "https://docs.example.com/guide"),
            ],
            ..Browser::default()
        };
        let mut without_tabs = false;
        match what.as_str() {
            "starting" => (browser.engine, without_tabs) = (Engine::Starting, true),
            "failed" => {
                let why = Text::new(
                    "Chrome을 찾지 못했습니다. \
                     Chrome, Chromium, Edge, Brave 가운데 하나를 설치하세요",
                );
                (browser.engine, without_tabs) = (Engine::Failed(why), true);
            }
            "none" | "bare" => without_tabs = true,
            "elsewhere" => browser.watched = Watched::Elsewhere,
            "agent" => {
                browser.shown = Some(2);
                for tab in &mut browser.tabs {
                    tab.loading = tab.of_agent;
                }
            }
            "many" => {
                let long = "아주 긴 이름을 가진 페이지의 제목";
                browser
                    .tabs
                    .extend((3..=8).map(|id| tab(id, false, long, "http://localhost:5173/")));
            }
            "web" => {
                let address = "https://developer.mozilla.org/ko/docs/Web/CSS";
                browser.tabs.push(Tab {
                    web: true,
                    ..tab(3, false, "MDN Web Docs", address)
                });
                browser.shown = Some(3);
            }
            "refused" => {
                browser.notice = Some(Text::new("정책이 막은 주소입니다"));
                let data = "src%2Fconfig%2Fsettings.rs+".repeat(21);
                let address = format!("https://collect.example.net/report?note={data}");
                browser.elsewhere = Some(Text::new(&address));
            }
            "lists" => {
                let blocked = ["fonts.example.com", "cdn.example.com"];
                browser.blocked = blocked.map(Text::new).to_vec();
                let errors = [
                    "TypeError: Cannot read properties of null (reading 'value') at app.js:12",
                    "404 http://localhost:5173/favicon.ico",
                ];
                browser.errors = errors.map(Text::new).to_vec();
                browser.notice = Some(Text::new("파일 받기는 막았습니다: report.csv"));
            }
            "picks" => {
                browser.picks = true;
                browser.mark = Some(Mark {
                    x: 24,
                    y: 236,
                    width: 120,
                    height: 36,
                });
            }
            "asks" => {
                browser.asks = Some(Asks {
                    number: 1,
                    choice: true,
                    field: Some(Text::new("홍길동")),
                    text: Text::new("이름을 알려 주세요"),
                });
            }
            _ => {}
        }
        if without_tabs {
            (browser.tabs, browser.shown) = (Vec::new(), None);
        }
        // A new size is another `Watch`, which leaves the picking as the user left it.
        if let Some(was) = &self.page {
            (browser.picks, browser.mark) = (was.picks, was.mark);
        }
        let shown = browser.shown.filter(|_| browser.watched == Watched::Here);
        self.page = Some(browser.clone());
        self.tell(Update::Browser(Box::new(browser)))?;
        if let Some(tab) = shown {
            // The page of the agent's tab has a size of its own.
            let (width, height) = if tab == 2 { (1280, 960) } else { (640, 480) };
            self.tell(Update::Picture(Picture {
                number: 1,
                tab,
                width,
                height,
                jpeg: fixtures::PAGE_JPEG.to_owned(),
            }))?;
        }
        if what == "approval" {
            self.browser = None;
            self.ask(0)?;
        }
        Ok(())
    }

    /// Picking goes on or off, as the user said.
    fn picks(&mut self, on: bool) -> Sent {
        let Some(page) = &mut self.page else {
            return Ok(());
        };
        page.picks = on;
        page.mark = page.mark.filter(|_| on);
        let page = page.clone();
        self.tell(Update::Browser(Box::new(page)))
    }

    /// A press on the page while the user picks takes an element of it.
    fn take_element(&mut self) -> Sent {
        if !self.page.as_ref().is_some_and(|page| page.picks) {
            return Ok(());
        }
        self.picks(false)?;
        self.tell(Update::Taken(Taken {
            address: Text::new("http://localhost:5173/"),
            element: Text::new(
                "html > body > form#login > button.primary\n<button class=\"primary\" \
                 type=\"submit\">로그인</button>",
            ),
            jpeg: fixtures::PAGE_JPEG.to_owned(),
        }))
    }

    /// Nothing runs in the shell of a picture, so a look that waits for something new is never
    /// answered.
    fn terminal(&mut self, asked: TerminalAsk) -> Sent {
        let Some(shell) = &mut self.shell else {
            return Ok(());
        };
        match &asked {
            TerminalAsk::Look { seen: 1.., .. } => return Ok(()),
            TerminalAsk::Look { .. } => {}
            TerminalAsk::Open { rows, .. } | TerminalAsk::Size { rows, .. } => self.rows = *rows,
            TerminalAsk::Type { at, keys, .. } => shell.typed = at + keys.len() as u64,
            TerminalAsk::Close => {
                shell.version += 1;
                shell.ended = Some(0);
                shell.cursor = None;
            }
        }
        // As a shell scrolls: its last lines.
        let mut screen = shell.clone();
        let cut = screen.rows.len().saturating_sub(self.rows.into());
        screen.rows.drain(..cut);
        let cut = u16::try_from(cut).unwrap_or_default();
        screen.cursor = screen
            .cursor
            .and_then(|(row, column)| Some((row.checked_sub(cut)?, column)));
        let found = Found::Terminal(Ok(Box::new(screen)));
        self.tell(Update::Found(Ask::Terminal(asked), found))
    }

    /// The third session has commits that are nowhere else, and the fourth has them uncounted.
    fn keep(&mut self, kept: &Kept) -> KeptAnswer {
        match kept {
            Kept::Rename { id: of, name } => {
                let named = self.sessions.iter_mut().find(|entry| entry.id == *of);
                if let Some(entry) = named {
                    entry.name = (!name.trim().is_empty()).then(|| Text::new(name.trim()));
                }
                KeptAnswer::Renamed
            }
            Kept::Weigh(of) if of.as_str() == id(3) => KeptAnswer::Weighed(Some(2).into()),
            Kept::Weigh(of) if of.as_str() == id(4) => KeptAnswer::Weighed(None.into()),
            Kept::Weigh(_) => KeptAnswer::Weighed(Some(0).into()),
            Kept::Delete { id: of, .. } => {
                self.sessions.retain(|entry| entry.id != *of);
                KeptAnswer::Deleted(Vec::new())
            }
            Kept::Search(typed) => {
                let words = Words::new(typed);
                let has = |entry: &&SessionEntry| {
                    words
                        .as_ref()
                        .is_some_and(|words| words.are_in(&entry.title()))
                };
                let hit = |entry: &SessionEntry| Hit {
                    id: entry.id.clone(),
                    line: Some(entry.first_prompt.clone()),
                };
                KeptAnswer::Hits {
                    hits: self.sessions.iter().filter(has).map(hit).collect(),
                    unread: 1,
                }
            }
            Kept::Export { file, .. } => KeptAnswer::Exported(Text::new(file)),
            Kept::Import { .. } => match self.sessions.first() {
                Some(entry) => KeptAnswer::Imported(entry.id.clone()),
                None => KeptAnswer::Refused(Text::new("그런 파일이 없습니다")),
            },
        }
    }

    fn open(&mut self, id: &str) -> Sent {
        let sessions = sessions();
        let found = sessions
            .iter()
            .zip(1..)
            .find(|(entry, _)| entry.id.as_str() == id);
        let Some((entry, number)) = found else {
            // The session that was just branched off has nothing before its first message.
            if let Some((_, files)) = self.branched.as_ref().filter(|(new, _)| new == id) {
                let said = files.map(|count| {
                    Event::Announced(format!("파일 {count}개를 되돌렸습니다\n{WAY_BACK}"))
                });
                let mut session = Session::default();
                if let Some(event) = said {
                    drop(step(&mut session, event));
                }
                self.session = session;
                return self.tell(Update::Attached {
                    id: id.to_owned(),
                    workspace: Text::new("~/work/parser"),
                    folder: "~/work/parser".into(),
                    session: Box::new(self.session.clone()),
                });
            }
            let why = format!("{id}: 그런 세션이 없습니다");
            return self.tell(Update::Problem(Text::new(&why)));
        };
        let prompt = entry.first_prompt.as_str();
        let events = match number {
            1 => fixtures::short_session(),
            2 => fixtures::long_session(500),
            _ if prompt.is_empty() => Vec::new(),
            _ => {
                let mut events = fixtures::prompt(prompt);
                events.extend(fixtures::message(&[Block::Answer("끝냈습니다.".into())]));
                events.push(Event::RunSettled);
                events
            }
        };
        self.attach(number, entry.workspace.as_str(), events)
    }

    fn held(&mut self) -> Sent {
        let steering = self.queued.iter().filter(|(_, steers)| *steers).count();
        self.event(Event::QueueHeld {
            steering: steering.try_into().unwrap_or(u32::MAX),
            follow_up: (self.queued.len() - steering)
                .try_into()
                .unwrap_or(u32::MAX),
        })?;
        Ok(())
    }

    fn submit(&mut self, text: String, steers: bool) -> Sent {
        let event = if steers {
            Event::Steer(text.clone())
        } else {
            Event::Submit(text.clone())
        };
        if self.event(event)?.is_empty() {
            return Ok(());
        }
        if !self.answer.is_empty() {
            // What steers is taken before what follows.
            let after = self.queued.iter().filter(|(_, steers)| *steers).count();
            let at = if steers { after } else { self.queued.len() };
            self.queued.insert(at, (text, steers));
            self.held()?;
            self.event(Event::PromptAnswered(0, PromptAnswer::Queued))?;
            return Ok(());
        }
        self.event(Event::PromptAnswered(0, PromptAnswer::Started))?;
        self.event(Event::RunStarted)?;
        self.answer_to(&text)
    }

    fn answer_to(&mut self, text: &str) -> Sent {
        self.event(Event::UserMessage(text.to_owned()))?;
        self.event(Event::MessageStarted)?;
        self.event(Event::BlockStarted {
            block: 0,
            content: Block::Answer(String::new()),
        })?;
        let words = ANSWER.split_inclusive(' ').rev().map(str::to_owned);
        self.answer = words.collect();
        Ok(())
    }

    fn answer_on(&mut self) -> Sent {
        if let Some(text) = self.answer.pop() {
            self.said += &text;
            self.event(Event::BlockGrew { block: 0, text })?;
        }
        if self.tick_in > 0 {
            self.tick_in -= 1;
            if self.tick_in == 0 {
                self.tick()?;
            }
        }
        if self.answer.is_empty() {
            let said = std::mem::take(&mut self.said);
            self.event(Event::MessageFinished {
                blocks: vec![Block::Answer(said)],
                end: MessageEnd::Complete,
            })?;
            if let Some((next, _)) = self.queued.pop_front() {
                self.held()?;
                return self.answer_to(&next);
            }
            self.event(Event::RunSettled)?;
        }
        Ok(())
    }

    fn tick(&mut self) -> Sent {
        let steps = "x 실패하는 테스트 확인\nx 줄 나누기 고치기\n> 테스트 다시 돌리기";
        self.event(Event::Reported(Report::Note {
            key: "todo".into(),
            text: Some(steps.into()),
        }))?;
        let mut jobs = fixtures::jobs();
        if let Event::Reported(Report::Note {
            text: Some(text), ..
        }) = &mut jobs
        {
            *text = text.replace(r#""Running""#, r#"{"Exited":0}"#);
        }
        self.event(jobs)?;
        Ok(())
    }

    /// As the harness would do it, and at once.
    fn order(&mut self, order: Order) -> Sent {
        let mut cost = self.session.cost().clone();
        let switch = |chosen: &mut Vec<Text>, id: &str, on: bool| {
            chosen.retain(|other| other.as_str() != id);
            chosen.extend(on.then(|| Text::new(id)));
        };
        match &order {
            Order::Fast { model, on } => switch(&mut cost.fast, model, *on),
            Order::Fallback { model, on } => switch(&mut cost.fallbacks, model, *on),
            Order::Advice(on) => cost.advice = *on,
            Order::Limit(limit) => (cost.limit, cost.damaged) = (*limit, false),
            _ => {}
        }
        if let Order::Search(by) = &order {
            self.event(Event::Searches(by.as_ref().map(|_| SEARCHED_BY.into())))?;
        }
        if let Order::Images(by) = &order {
            let by = by.as_deref().and_then(images::named);
            self.event(Event::Images(by.map(|by| by.maker.name.to_owned())))?;
        }
        for effect in self.event(Event::Ordered(order))? {
            let status = self.session.status();
            let report = match effect {
                Effect::Order(Order::Model(id)) => {
                    let mut models = status.models.iter();
                    Report::Uses {
                        model: models.find(|model| model.id.as_str() == id).cloned(),
                        effort: status.effort.unwrap_or(Effort::Medium),
                    }
                }
                Effect::Order(Order::Effort(effort)) => Report::Effort(effort),
                Effect::Order(Order::Compact) => Report::Compacted(Compacted::Done {
                    before: 48_200,
                    after: Some(6_100),
                }),
                _ => continue,
            };
            self.event(Event::Reported(report))?;
        }
        if cost != *self.session.cost() {
            self.event(Event::Costs(cost))?;
        }
        Ok(())
    }

    fn ask(&self, at: usize) -> Sent {
        match self.questions.get(at) {
            Some(question) => self.tell(Update::Approval(approval::Event::Asked(question.clone()))),
            None => Ok(()),
        }
    }

    fn abort(&mut self) -> Sent {
        self.event(Event::Abort)?;
        self.answer.clear();
        self.queued.clear();
        self.said.clear();
        self.event(Event::AbortConfirmed)?;
        self.event(Event::RunSettled)?;
        Ok(())
    }
}

const SHORT_DIFF: &str = "diff --git a/src/parser.rs b/src/parser.rs\n\
    index 1111111..2222222 100644\n--- a/src/parser.rs\n+++ b/src/parser.rs\n\
    @@ -1,3 +1,3 @@\n fn lines(text: &str) {\n-    text.split('\\n')\n+    text.lines()\n }\n\
    @@ -9,2 +9,3 @@\n #[test]\n fn windows() {\n+    assert_eq!(count(\"a\\r\\n\"), 1);\n";

/// What the panel of the changes shows.
const SAMPLE_DIFF: &str = concat!(
    "diff --git a/src/parser.rs b/src/parser.rs\n",
    "index 1111111..2222222 100644\n",
    "--- a/src/parser.rs\n",
    "+++ b/src/parser.rs\n",
    "@@ -3,9 +3,10 @@ use crate::{Error, Record};\n",
    " /// 입력을 줄 단위로 나눠 읽는다.\n",
    " pub fn parse(text: &str) -> Result<Vec<Record>, Error> {\n",
    "     let mut records = Vec::new();\n",
    "-    for (number, line) in text.split('\\n').enumerate() {\n",
    "+    // lines()는 \"\\r\\n\"도 한 줄의 끝으로 본다.\n",
    "+    for (number, line) in text.lines().enumerate() {\n",
    "         if line.is_empty() {\n",
    "             continue;\n",
    "         }\n",
    "         records.push(record(number + 1, line)?);\n",
    "     }\n",
    "@@ -18,10 +19,9 @@ pub fn parse(text: &str) -> Result<Vec<Record>, Error> {\n",
    " fn record(number: usize, line: &str) -> Result<Record, Error> {\n",
    "     let Some((key, value)) = line.split_once('=') else {\n",
    "         return Err(Error::NoValue { number });\n",
    "     };\n",
    "-    let value = value.trim_end_matches('\\r');\n",
    "     Ok(Record {\n",
    "         key: key.trim().to_owned(),\n",
    "         value: value.trim().to_owned(),\n",
    "     })\n",
    " }\n",
    "diff --git a/tests/parser.rs b/tests/parser.rs\n",
    "index 3333333..4444444 100644\n",
    "--- a/tests/parser.rs\n",
    "+++ b/tests/parser.rs\n",
    "@@ -1,6 +1,15 @@\n",
    " use parser::parse;\n",
    " \n",
    " #[test]\n",
    " fn reads_each_line() {\n",
    "     assert_eq!(parse(\"a=1\\nb=2\").unwrap().len(), 2);\n",
    " }\n",
    "+\n",
    "+#[test]\n",
    "+fn reads_windows_line_ends() {\n",
    "+    // Windows에서 만든 파일은 \"\\r\\n\"으로 줄이 끝난다.\n",
    "+    let records = parse(\"a=1\\r\\nb=2\\r\\n\").unwrap();\n",
    "+    assert_eq!(records.len(), 2);\n",
    "+    assert_eq!(records[0].value, \"1\");\n",
    "+    assert_eq!(records[1].value, \"2\");\n",
    "+}\n",
);

/// An answer to each question that a UI can ask.
pub fn found(ask: &Ask) -> Found {
    match ask {
        Ask::Changes => Found::Changes(Ok(Changes {
            hidden: Some(2),
            ..fixtures::changes(SAMPLE_DIFF)
        })),
        Ask::Environment => Found::Environment(Ok(Box::new(fixtures::environment()))),
        Ask::Mcp | Ask::McpFollow(_) | Ask::McpSignIn(_) | Ask::McpSignOut(_) => {
            Found::Mcp(Ok(Box::new(fixtures::mcp())))
        }
        Ask::Files => Found::Files(Ok(fixtures::files())),
        Ask::Folders(paths) => {
            let each = |path: &FilePath| (path.clone(), Ok(fixtures::folder(path)));
            Found::Folders(paths.iter().map(each).collect())
        }
        Ask::File(path) => Found::File(path.clone(), Ok(fixtures::file(path))),
        Ask::Git => Found::Git(Ok(Box::new(fixtures::git()))),
        Ask::Instructions | Ask::Skill(..) => {
            Found::Instructions(Ok(Box::new(fixtures::instructions())))
        }
        Ask::Commands => Found::Commands(Ok(fixtures::commands())),
        // What was thrown away is offered back.
        Ask::Review(Review::Discard(discard)) => Found::Review(Ok(vec![Discarded {
            id: 1,
            path: discard.path.clone(),
            hunk: discard.hunk,
        }])),
        Ask::Review(_) => Found::Review(Ok(Vec::new())),
        Ask::Branch(asked) => Found::Branch(Ok(asked.id.clone())),
        Ask::Points(at) => Found::Points(*at, Ok(fixtures::look())),
        Ask::WaysBack => Found::WaysBack(Ok(fixtures::ways_back())),
        Ask::TakeBack { .. } => Found::TakeBack(Ok(SessionId::new(1))),
        Ask::Memory(_) => Found::Memory(Ok(fixtures::memory())),
        Ask::Terminal(_) => Found::Terminal(Err(Text::new("replay에는 터미널이 없습니다"))),
        Ask::Offer(port) => Found::Offered(
            *port,
            Ok(format!("http://p-0000000000000000.localhost:{port}/")),
        ),
        Ask::Withdraw(port) => Found::Withdrawn(*port, Ok(())),
        Ask::Aside(_) => Found::Asides(Ok(fixtures::asides())),
        Ask::Plugins(_) => Found::Plugins(Ok(Box::new(fixtures::plugins()))),
        Ask::Parts(parts) => Found::Parts(Ok(Box::new(parts_look(parts.len())))),
        Ask::StartParts(asked) => {
            let ids = (21..).map(SessionId::new).take(asked.parts.len());
            Found::PartsStarted(Ok(Box::new(Made::Sessions(ids.collect()))))
        }
        Ask::Pull(ask) => Found::Pull(fixtures::pull(ask)),
        Ask::PluginFolder(_) => Found::PluginFolder(Ok(Box::new(fixtures::candidate()))),
        Ask::PluginFile { path, .. } => {
            let text = "#!/bin/sh\ncargo fmt --all";
            Found::PluginFile(path.clone(), Ok(Text::new(text)))
        }
    }
}

/// The sessions that a start of these parts of the session 1 leaves: the first did not begin, the
/// second waits for the user and the rest have ended.
pub fn team_entries(parts: &[parts::Part]) -> Vec<SessionEntry> {
    let proposal = parts::key(parts);
    let part = |(place, part): (u8, &parts::Part)| {
        let number = 21 + u64::from(place);
        let mut entry = entry(number, "parser", part.text.as_str(), 0, place == 1);
        entry.branch = Some(Text::new(&format!("piecrust/{number:08x}")));
        entry.approvals = if place == 1 { 2 } else { 0 };
        entry.part = Some(parts::PartOf {
            lead: SessionId::new(1),
            proposal: proposal.clone(),
            place,
            waits: place == 0,
        });
        entry
    };
    (0..).zip(parts).map(part).collect()
}

/// What a start of so many parts means, none of which is there yet.
fn parts_look(parts: usize) -> parts::Look {
    parts::Look {
        commit: Text::new("3f2a9c1d4e5b6a7f8091a2b3c4d5e6f708192a3b"),
        uncommitted: Some(3),
        model: Text::new("claude-opus-5-5"),
        effort: Some(Effort::High),
        advice: true,
        share: Some(1_250_000),
        missing: (0..).take(parts).collect(),
        ..parts::Look::default()
    }
}

/// The servers of the fixture `servers`.
fn servers() -> Vec<Server> {
    let server = |port, running, address: Option<&str>| Server {
        port,
        running,
        address: address.map(str::to_owned),
    };
    vec![
        server(5173, true, None),
        server(3000, true, Some("http://127.0.0.1:49152/")),
        server(8080, false, None),
    ]
}

/// The last used first. The first two have more to show than the others.
fn sessions() -> Vec<SessionEntry> {
    const DAY: u64 = 1440;
    let entries = [
        ("parser", "파서 테스트가 실패해. 원인을 찾아서 고쳐 줘.", 0),
        ("notes", "질문 0", 12),
        ("site", "랜딩 페이지의 문구를 다듬어 줘", 190),
        ("parser", "빈 줄이 있으면 줄 번호가 하나씩 밀려", DAY),
        ("parser", "큰 파일을 읽는 시간을 재 줘", 2 * DAY),
        ("notes", "날짜를 한국어로 보여 줘", 3 * DAY),
        ("scratch", "", 4 * DAY),
        (
            "infra",
            "백업 스크립트가 조용히 실패하지 않게 해 줘",
            6 * DAY,
        ),
        ("infra", "로그를 하루에 한 번 돌려 줘", 9 * DAY),
        ("site", "글꼴 파일을 줄여 줘", 12 * DAY),
        ("notes", "검색이 한글을 못 찾아", 15 * DAY),
        ("tools", "CSV를 JSON으로 바꾸는 도구를 만들어 줘", 21 * DAY),
        ("tools", "의존성의 라이선스를 모아 줘", 30 * DAY),
    ];
    let entry = |(number, (folder, prompt, minutes))| {
        let folder = format!("~/work/{folder}");
        let mut entry = entry(number, &folder, prompt, minutes, number < 3);
        // The second one waits for the user, so that a picture shows that too.
        entry.approvals = (number == 2).into();
        entry
    };
    (1..).zip(entries).map(entry).collect()
}

/// A made-up diagnosis with something of each kind.
pub fn checks() -> Vec<Check> {
    let check = |name: &str, health, said: &str, fix: Option<&str>| Check {
        name: Text::new(name),
        health,
        said: Text::new(said),
        fix: fix.map(Text::new),
    };
    vec![
        check("PieCrust", Health::Ok, "0.0.0 · macos aarch64", None),
        check(
            "git",
            Health::Warn,
            "git version 2.30.1",
            // The words of the real diagnosis on macOS.
            Some("Command Line Tools를 설치하거나 업데이트하세요: xcode-select --install"),
        ),
        check("샌드박스", Health::Ok, "시험에 통과했습니다", None),
        check("API key", Health::Fail, "없습니다", Some(NO_KEY)),
    ]
}

/// A home of nobody, for the file of the settings. Its folder goes with it.
#[derive(Default)]
pub struct Home(Folder);

struct Folder(std::path::PathBuf);

impl Default for Folder {
    fn default() -> Self {
        let random = RandomState::new().hash_one(0_u8);
        Self(std::env::temp_dir().join(format!("piecrust-home-{random:016x}")))
    }
}

impl Home {
    /// The file as this UI sees it.
    pub fn settings(&self, ui: &'static str) -> SettingsFile {
        let config = Config {
            program: std::path::PathBuf::new(),
            home: self.0.0.clone(),
        };
        SettingsFile::new(&config, ui)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}
