//! The approvals of one session: questions out, answers in, and between them everything that
//! happens because of a yes.
//!
//! `piecrust_policy::approval` decides. This module carries its effects out in their order: the
//! intent is on the disk before a push starts, and the result is on the disk before anybody
//! hears of it.
//!
//! # For whoever serves the UIs
//!
//! [`Approvals::attach`] once for each connection of a UI. What [`Ui::next`] gives and what
//! [`Answers::answer`] takes are the messages of [`piecrust_protocol::approval`], which says what
//! a UI does with each. All text in them is safe to draw, and what a person approves is never
//! changed for it.
//!
//! A UI that does not read is cut off: [`Ui::next`] ends, and it may attach again, unless
//! [`Approvals::are_over`].
//!
//! # The end of a session
//!
//! [`Approvals::abort`] for "stop": when it returns, nothing that waited can start any more, and
//! an approved host command that has not started yet does not start.
//! Dropping the [`Driver`] ends everything at once, also a push that is on its way and a host
//! command that runs. Those are unknown to the next session process. So does a panic in the work
//! for a request.
//!
//! A host command that runs is ended with all its processes when the work is stopped, and when
//! whoever asked for it is gone. Nothing else ends it: there is no time limit.
//!
//! # Calls that the user is not asked about
//!
//! A call of a remote MCP tool that the user has named in `allow` comes here too. It goes out
//! only after its line is in the conversation, and at most [`UNASKED`] of them for each prompt of
//! the user ([`Approvals::prompted`]). The journal does not have them.
//!
//! # While the session only plans
//!
//! [`Approvals::plan`] makes this refuse every push, new host, host command and call of a remote MCP
//! server without asking the user, also a call that it would not ask about, and what waited by
//! then. What the user approved before goes on.
//!
//! # What still gets through
//!
//! - Whether a screen kept to [`Question::hold`] cannot be seen from here.
//! - A push or an MCP call that a client gave up in the last moment before its start still goes
//!   out. It has to begin at some moment.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Display;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use piecrust_core::Text;
use piecrust_policy::Policy;
use piecrust_policy::approval::{
    self as rules, Action, Conclusion, Effect, Reply, Settlement, Stop, UiId,
};
use piecrust_policy::display::DisplayText;
use piecrust_policy::domain::Host;
use piecrust_policy::git::takes_pushes;
use piecrust_policy::host_command::{self, HostCommand, Refusal, WayOut};
use piecrust_policy::mcp::{AllowedCall, McpCall};
use piecrust_policy::push::{self, Outcome};
use piecrust_policy::recovery::{self, Listed};
use piecrust_proxy::{
    CallEnd, Caller, Client, HeldCall, HeldPush, HostQuestion, Question as Request, Requester,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::{AbortHandle, JoinSet, spawn_blocking};
use tokio::time::{Instant, sleep_until};

#[cfg(test)]
#[cfg(unix)]
mod tests;

use crate::host_command::{Commands, Ended, UNKNOWN};
use crate::journal::{Journal, OpenError};

use piecrust_protocol::SessionId;
use piecrust_protocol::approval::command_line;
pub use piecrust_protocol::approval::{
    Answer, Directory, Ending, Event, Question, RequestId, What,
};
use piecrust_protocol::git::{Push, Pushed};
use piecrust_protocol::jobs::{self, Job, State};

/// Brings the commits of the session into the user's repository, and says whether this one is there
/// then. It is called before each push is asked about, on a thread of its own: the user can look
/// at a commit with their own git before they approve it.
pub type BringOut = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// A call that goes out without a question, before it does.
#[derive(Debug)]
pub struct Unasked {
    /// For the conversation.
    pub line: String,
    /// Tell when the conversation has it. The call waits for that, and does not go out if this is
    /// dropped.
    pub kept: oneshot::Sender<()>,
}

/// How many MCP calls go out without a question after each prompt of the user.
const UNASKED: usize = 100;

/// How long a question waits for an answer. git waits as long, and connections to a host give
/// up earlier, but the answer still serves the next one.
pub const WAIT: Duration = Duration::from_secs(30 * 60);

/// Characters of the arguments in the line about a call that is not asked about.
const SHOWN_ARGUMENTS: usize = 200;
/// Events that wait for one UI. There are a few for each answer of a person.
const UI_QUEUE: usize = 64;
/// Host commands that the panel shows.
const COMMANDS: usize = 20;
/// The longest pause between two tries whether the journal can be written again.
const LONGEST_PAUSE: Duration = Duration::from_secs(60);

const STOPPED: &str = "the work was stopped before the user approved it";
const PLANS: &str = "the user switched plan mode on, so there is no push, no new host, no host \
    command and no call of a remote MCP server. Propose a plan instead";
const REFUSED: &str = "the user refused it";
const EXPIRED: &str = "nobody answered in time";
const NOT_RECORDED: &str = "PieCrust could not record the approval, so nothing was done";
const QUEUE_FULL: &str = "too many requests wait for the user already";
const TOO_LARGE: &str = "it is too large to be shown";
const SPENT: &str = "for each of their prompts the user lets 100 calls go out without a question, \
                     and there is none left. Tell them what is left to do, and wait for their next \
                     prompt";
const NOT_TOLD: &str = "PieCrust could not tell the user of it";

const NOT_CHECKED: &str = "PieCrust는 이 커밋의 내용을 확인하지 않았습니다.";
const UNRELATED: &str =
    "이 커밋과 상관없는 데이터도 올라갈 수 있고, 거부된 뒤에도 원격에 남을 수 있습니다.";
const MAY_DROP: &str = "기존 커밋이 사라질 수 있습니다.";
const NOT_BROUGHT: &str =
    "이 커밋은 사용자의 저장소에 없어서, 승인하기 전에 `git log`나 `git diff`로 볼 수 없습니다.";
const TAKES_PUSHES: &str = "이 호스트를 열면 샌드박스 안의 코드가 자기 token으로 여기에 push할 수 있습니다. 그런 push는 PieCrust가 묻지 않습니다.";

/// The first for a program that runs what it finds in files. The others are for every command.
const RUNS_CODE: &str = "빌드 도구나 스크립트 실행기입니다. 에이전트가 쓴 워크스페이스의 코드가 사용자 계정의 모든 권한으로 실행될 수 있습니다.";
const OUTSIDE: &str = "샌드박스 밖에서 사용자 계정의 모든 권한으로 실행되고, 출력은 에이전트와 LLM 제공자에게 전달됩니다.";
const FILES: &str = "워크스페이스의 파일은 에이전트가 썼을 수 있고, 파일 이름이 워크스페이스 밖의 파일로 이어질 수도 있습니다.";
const ENDS: &str = "시간 제한은 없고, 작업을 중지하면 멈춥니다. 끝나면 남은 프로세스도 끝내지만, 스스로 분리된 프로세스는 남을 수 있습니다.";

const WITH_TOKEN: &str = "이 요청은 사용자의 계정으로 서버에 전달되고 되돌릴 수 없습니다.";
const WITHOUT_TOKEN: &str = "이 요청은 서버에 전달되고 되돌릴 수 없습니다.";
const ANYONE: &str = "샌드박스 안의 어떤 프로그램이든 보냈을 수 있습니다.";
const ANSWER: &str = "답은 에이전트와 LLM 제공자에게 전달됩니다.";

/// The approvals of one session. Every clone may do the same.
#[derive(Debug, Clone)]
pub struct Approvals {
    session: SessionId,
    commands: mpsc::Sender<Command>,
    next_ui: Arc<AtomicU64>,
    waiting: watch::Receiver<usize>,
}

/// Holds the task that does the work. Dropping it ends every request, see the module.
#[derive(Debug)]
#[must_use]
pub struct Driver {
    _task: JoinSet<()>,
}

/// One connection of a UI. Dropping it detaches the UI. Questions go on waiting without one.
#[derive(Debug)]
pub struct Ui {
    events: mpsc::Receiver<Event>,
    answers: Answers,
}

/// What a UI answers with, for a task that does not read its events.
#[derive(Debug, Clone)]
pub struct Answers {
    session: SessionId,
    ui: UiId,
    commands: mpsc::Sender<Command>,
}

#[derive(Debug)]
enum Command {
    Attach(UiId, mpsc::Sender<Event>),
    Answer {
        ui: UiId,
        id: rules::RequestId,
        unknown: usize,
        answer: rules::Answer,
    },
    Abort(oneshot::Sender<()>),
    Prompted,
    Plan(bool, oneshot::Sender<()>),
    Pushes(oneshot::Sender<Result<Vec<Push>, String>>),
    Commands(oneshot::Sender<Result<jobs::Commands, String>>),
    Finished(oneshot::Sender<Result<Vec<push::Push>, String>>),
}

impl Approvals {
    /// Opens the journal of this session, which blocks for a moment, and takes the questions of
    /// its proxy from then on. `policy` is the one that the proxy reads. Call it inside the
    /// runtime that the proxy lives on.
    pub fn start(
        session: SessionId,
        journal: &Path,
        policy: Arc<Mutex<Policy>>,
        questions: mpsc::Receiver<Request>,
        (bring_out, unasked): (BringOut, mpsc::Sender<Unasked>),
        commands: Commands,
        wait: Duration,
    ) -> Result<(Self, Driver), OpenError> {
        let (journal, state) = match policy.lock() {
            Ok(policy) => Journal::open(journal, &policy)?,
            Err(_) => return Err(io::Error::other("the policy is lost").into()),
        };
        let journal = Arc::new(Mutex::new(journal));
        let hands = Hands::new(
            session,
            journal,
            policy,
            (bring_out, unasked),
            commands,
            wait,
        );
        Ok(drive(state, hands, questions))
    }

    /// A new connection of a UI.
    pub async fn attach(&self) -> Ui {
        let id = UiId(self.next_ui.fetch_add(1, Ordering::Relaxed));
        let (sender, events) = mpsc::channel(UI_QUEUE);
        // Without a driver the sender is gone, and the UI has seen its last event.
        drop(self.commands.send(Command::Attach(id, sender)).await);
        Ui {
            events,
            answers: Answers {
                session: self.session.clone(),
                ui: id,
                commands: self.commands.clone(),
            },
        }
    }

    /// Whether nothing can be approved in this session any more. Nobody answers then, and a new
    /// [`Ui`] ends without an event.
    pub fn are_over(&self) -> bool {
        self.commands.is_closed()
    }

    /// How many requests wait for an answer.
    pub fn waiting(&self) -> watch::Receiver<usize> {
        self.waiting.clone()
    }

    /// Ends every request that has not started. When this returns, none of them can start any
    /// more, and those that run have had their [`Event::TooLate`] or [`Event::Stopping`].
    pub async fn abort(&self) {
        let (done, is_done) = oneshot::channel();
        // Without a driver nothing starts either.
        drop(self.commands.send(Command::Abort(done)).await);
        drop(is_done.await);
    }

    /// Call it when the user has sent a prompt, before the agent hears of it. Nothing inside can
    /// make a prompt, so nothing inside can get more calls without a question.
    pub async fn prompted(&self) {
        drop(self.commands.send(Command::Prompted).await);
    }

    /// Whether the session only plans from now on. When this returns with `true`, nothing that
    /// waited for an answer can start any more, and nothing new is asked.
    pub async fn plan(&self, plans: bool) {
        let (done, is_done) = oneshot::channel();
        // Without a driver nothing starts either.
        drop(self.commands.send(Command::Plan(plans, done)).await);
        drop(is_done.await);
    }

    /// The pushes that the user approved in this session, by earlier processes of it too, the
    /// newest first. The journal alone says so, and nothing inside can write in it. `Err` is a
    /// sentence for the user.
    pub async fn pushes(&self) -> Result<Vec<Push>, String> {
        self.look(Command::Pushes).await
    }

    /// Those of them that GitHub has carried out, as the user approved them.
    pub(crate) async fn finished_pushes(&self) -> Result<Vec<push::Push>, String> {
        self.look(Command::Finished).await
    }

    /// The same for host commands. How long one ran and what it wrote is known of those that this
    /// process has started.
    pub async fn commands(&self) -> Result<jobs::Commands, String> {
        self.look(Command::Commands).await
    }

    async fn look<T>(
        &self,
        ask: impl FnOnce(oneshot::Sender<Result<T, String>>) -> Command,
    ) -> Result<T, String> {
        let (tell, told) = oneshot::channel();
        drop(self.commands.send(ask(tell)).await);
        let over = |_| "세션이 끝났습니다".to_owned();
        told.await.map_err(over)?
    }
}

impl Ui {
    /// The next event. `None` if this UI was cut off or the session is over.
    pub async fn next(&mut self) -> Option<Event> {
        self.events.recv().await
    }

    /// Answers a question, see [`Answers::answer`].
    pub async fn answer(&self, id: RequestId, unknown: usize, answer: Answer) {
        self.answers.answer(id, unknown, answer).await;
    }

    /// For as long as this UI is attached. Later answers change nothing.
    pub fn answers(&self) -> Answers {
        self.answers.clone()
    }
}

impl Answers {
    /// Answers this question, with the number of unknown results it was drawn with. It counts if
    /// this is the one that waits. An answer to any other changes nothing, also if it is one of
    /// another session.
    ///
    /// Nothing here knows what was on a screen, and for how long. That a person has seen the
    /// question is up to the UI and the client.
    pub async fn answer(&self, id: RequestId, unknown: usize, answer: Answer) {
        if id.session != self.session {
            return;
        }
        let command = Command::Answer {
            ui: self.ui,
            id: rules::RequestId {
                process: id.process,
                number: id.number,
            },
            unknown,
            answer: match answer {
                Answer::Approve => rules::Answer::Approve,
                Answer::Deny => rules::Answer::Deny,
            },
        };
        drop(self.commands.send(command).await);
    }
}

/// The name of a request as the UIs know it.
fn sent(session: &SessionId, id: rules::RequestId) -> RequestId {
    RequestId {
        session: session.clone(),
        process: id.process,
        number: id.number,
    }
}

/// What a task reports when it is over.
enum Report {
    Event(rules::Event),
    /// The commits are out, and the user has the one of this push or not.
    Brought {
        number: u64,
        has_it: bool,
    },
    /// The disk was asked about a command.
    Looked {
        number: u64,
        found: Result<HostCommand, Refusal>,
    },
    Ran {
        id: rules::RequestId,
        ended: Ended,
    },
    Sent {
        id: rules::RequestId,
        outcome: Outcome,
        messages: Vec<u8>,
    },
    Called {
        id: rules::RequestId,
        end: CallEnd,
        result: String,
    },
    /// The conversation has the line about a call that is not asked about, or never gets it.
    Told {
        number: u64,
        kept: bool,
    },
    /// A call that was not asked about is over, and its caller knows.
    Over,
    Repair {
        number: u64,
        pause: Duration,
        result: io::Result<rules::Event>,
    },
}

/// Who waits for a request.
enum Waiting {
    Push {
        /// Until it starts.
        held: Option<Box<HeldPush>>,
        client: Client,
        /// Once it has ended, and until that is on the disk.
        result: Option<(Outcome, Vec<u8>)>,
    },
    Host(Host, Vec<HostQuestion>),
    Mcp {
        /// Until it starts.
        held: Option<Box<HeldCall<McpCall>>>,
        caller: Caller,
        /// Once it has ended, and until that is on the disk.
        result: Option<(CallEnd, String)>,
    },
    Command {
        /// Until it starts.
        request: Option<host_command::Request>,
        requester: Requester,
        /// While it runs. A word on it ends the command, and so does letting go of it.
        running: Option<oneshot::Sender<Stop>>,
        /// Once it has ended, and until that is on the disk.
        result: Option<Ended>,
    },
}

struct Open {
    waiting: Waiting,
    /// The user can look at it. Always true for a host.
    has_it: bool,
    approved: bool,
    /// When the timer fires, in seconds since 1970.
    expires: u64,
    /// The timer, and the wait for the client to leave.
    watches: Vec<AbortHandle>,
}

/// Everything that [`carry_out`](Self::carry_out) works with.
struct Hands {
    session: SessionId,
    journal: Arc<Mutex<Journal>>,
    policy: Arc<Mutex<Policy>>,
    bring_out: BringOut,
    /// Where the lines go about calls that are not asked about.
    unasked: mpsc::Sender<Unasked>,
    /// How many of them may still go out.
    left: usize,
    commands: Arc<Commands>,
    wait: Duration,
    /// Pushes and commands that nobody is asked about yet, because their commits are on the way
    /// out or the program is being looked up, and calls whose line is on its way into the
    /// conversation. The proxy lets a few in at a time.
    preparing: BTreeMap<u64, Request>,
    /// The session only plans.
    plans: bool,
    /// The number of the last one.
    prepared: u64,
    /// The request that is being submitted in this very step, and whether the user can look at it.
    asking: Option<(Request, bool)>,
    open: BTreeMap<rules::RequestId, Open>,
    /// The last host commands that were approved.
    ran: BTreeMap<rules::RequestId, Job>,
    /// With the wait for the UI to leave.
    uis: BTreeMap<UiId, (mpsc::Sender<Event>, AbortHandle)>,
    /// The number of the last repair that was asked for.
    repair: u64,
    /// Why the journal takes nothing.
    broken: Option<String>,
    tasks: JoinSet<Report>,
    /// How many requests wait for an answer.
    waiting: watch::Sender<usize>,
}

fn drive(
    state: rules::Approvals,
    hands: Hands,
    questions: mpsc::Receiver<Request>,
) -> (Approvals, Driver) {
    let (commands, received) = mpsc::channel(16);
    let approvals = Approvals {
        session: hands.session.clone(),
        commands,
        next_ui: Arc::default(),
        waiting: hands.waiting.subscribe(),
    };
    let mut task = JoinSet::new();
    task.spawn(run(state, hands, received, questions));
    (approvals, Driver { _task: task })
}

async fn run(
    mut state: rules::Approvals,
    mut hands: Hands,
    mut commands: mpsc::Receiver<Command>,
    mut questions: mpsc::Receiver<Request>,
) {
    loop {
        let event = tokio::select! {
            Some(command) = commands.recv() => match command {
                Command::Attach(ui, events) => hands.attach(ui, events, &state),
                Command::Answer { ui, id, unknown, answer } => {
                    rules::Event::Answered { ui, id, unknown, answer }
                }
                Command::Prompted => {
                    hands.left = UNASKED;
                    continue;
                }
                Command::Abort(done) => {
                    hands.left = 0;
                    hands.refuse_unasked(&mut questions, STOPPED);
                    let ids: Vec<rules::RequestId> = hands.open.keys().copied().collect();
                    for id in ids {
                        handle(&mut state, &mut hands, rules::Event::AbortRequested(id));
                    }
                    // Nobody may wait for it any more.
                    done.send(()).ok();
                    continue;
                }
                Command::Plan(plans, done) => {
                    hands.plans = plans;
                    if plans {
                        hands.refuse_unasked(&mut questions, PLANS);
                        let open = hands.open.iter().filter(|(_, open)| !open.approved);
                        let ids: Vec<rules::RequestId> = open.map(|(id, _)| *id).collect();
                        for id in ids {
                            handle(&mut state, &mut hands, rules::Event::AbortRequested(id));
                        }
                    }
                    done.send(()).ok();
                    continue;
                }
                Command::Pushes(tell) => {
                    // Taken before the journal is read: what is unknown by then and not yet
                    // here counts as on its way.
                    let unknown = state.unknown().keys().copied().collect();
                    let journal = Arc::clone(&hands.journal);
                    spawn_blocking(move || tell.send(pushes(&journal, &unknown)));
                    continue;
                }
                Command::Finished(tell) => {
                    let journal = Arc::clone(&hands.journal);
                    spawn_blocking(move || tell.send(finished_pushes(&journal)));
                    continue;
                }
                Command::Commands(tell) => {
                    let unknown = state.unknown().keys().copied().collect();
                    let (journal, ran) = (Arc::clone(&hands.journal), hands.ran.clone());
                    spawn_blocking(move || tell.send(commands_in(&journal, &unknown, ran)));
                    continue;
                }
            },
            Some(question) = questions.recv() => match hands.prepare(question) {
                Some(event) => event,
                None => continue,
            },
            Some(report) = hands.tasks.join_next() => match report {
                Ok(report) => match hands.take(report) {
                    Some(event) => event,
                    None => continue,
                },
                // It died in a bug, and nobody knows what it did. The next session process says
                // what may have run.
                Err(lost) if lost.is_panic() => return,
                // It was no longer needed.
                Err(_) => continue,
            },
            else => return,
        };
        handle(&mut state, &mut hands, event);
    }
}

/// The one place that feeds the state machine. All effects of a step are carried out before the
/// next event goes in.
fn handle(state: &mut rules::Approvals, hands: &mut Hands, event: rules::Event) {
    let mut events = VecDeque::from([event]);
    while let Some(event) = events.pop_front() {
        for effect in rules::step(state, event) {
            hands.carry_out(effect, &mut events);
        }
    }
    let waiting = hands.open.values().filter(|open| !open.approved).count();
    hands.waiting.send_if_modified(|told| {
        let changed = *told != waiting;
        *told = waiting;
        changed
    });
}

impl Hands {
    fn new(
        session: SessionId,
        journal: Arc<Mutex<Journal>>,
        policy: Arc<Mutex<Policy>>,
        (bring_out, unasked): (BringOut, mpsc::Sender<Unasked>),
        commands: Commands,
        wait: Duration,
    ) -> Self {
        Self {
            session,
            journal,
            policy,
            bring_out,
            unasked,
            left: 0,
            commands: Arc::new(commands),
            wait,
            preparing: BTreeMap::new(),
            plans: false,
            prepared: 0,
            asking: None,
            open: BTreeMap::new(),
            ran: BTreeMap::new(),
            uis: BTreeMap::new(),
            repair: 0,
            broken: None,
            tasks: JoinSet::new(),
            waiting: watch::Sender::default(),
        }
    }

    /// The name of a request as the UIs know it.
    fn sent(&self, id: rules::RequestId) -> RequestId {
        sent(&self.session, id)
    }

    fn attach(
        &mut self,
        ui: UiId,
        events: mpsc::Sender<Event>,
        state: &rules::Approvals,
    ) -> rules::Event {
        let unknown = list(&self.session, state.unknown());
        let first = (!unknown.is_empty()).then_some(Event::Unknown(unknown));
        let broken = self.broken.clone().map(Event::CannotRecord);
        for event in first.into_iter().chain(broken) {
            // The queue is empty, or the UI is gone already, which its watch reports.
            drop(events.try_send(event));
        }
        let watched = events.clone();
        let watch = self.tasks.spawn(async move {
            watched.closed().await;
            Report::Event(rules::Event::UiDetached(ui))
        });
        self.uis.insert(ui, (events, watch));
        rules::Event::UiAttached(ui)
    }

    /// What nobody has seen yet. A report about one of them finds nothing any more.
    fn refuse_unasked(&mut self, questions: &mut mpsc::Receiver<Request>, reason: &'static str) {
        while let Ok(question) = questions.try_recv() {
            refuse(question, reason);
        }
        for (_, question) in std::mem::take(&mut self.preparing) {
            refuse(question, reason);
        }
    }

    /// Looks at what a question is about before anyone is asked. `None` if that takes a while, and
    /// a report of it comes later, or if nobody is asked.
    fn prepare(&mut self, question: Request) -> Option<rules::Event> {
        if self.plans {
            refuse(question, PLANS);
            return None;
        }
        self.prepared += 1;
        let number = self.prepared;
        match &question {
            Request::Host(host) => {
                let action = Action::OpenHost(host.host().clone());
                return Some(self.submit(question, action, true));
            }
            Request::Mcp(held) => {
                let action = Action::McpCall(held.call().clone());
                return Some(self.submit(question, action, true));
            }
            Request::AllowedMcp(held) => {
                let Some(left) = self.left.checked_sub(1) else {
                    refuse(question, SPENT);
                    return None;
                };
                self.left = left;
                let line = without_question(held.call(), left);
                let lines = self.unasked.clone();
                self.tasks.spawn(async move {
                    let (kept, is_kept) = oneshot::channel();
                    let told = lines.send(Unasked { line, kept }).await;
                    let kept = told.is_ok() && is_kept.await.is_ok();
                    Report::Told { number, kept }
                });
            }
            Request::Push(held) => {
                let commit = held.push().new_id().to_string();
                let bring_out = Arc::clone(&self.bring_out);
                self.tasks.spawn(async move {
                    let has_it = spawn_blocking(move || bring_out(&commit)).await;
                    Report::Brought {
                        number,
                        has_it: has_it.unwrap_or_default(),
                    }
                });
            }
            Request::Command(command) => {
                let (commands, request) = (Arc::clone(&self.commands), command.request().clone());
                self.tasks.spawn_blocking(move || Report::Looked {
                    number,
                    found: commands.find(&request),
                });
            }
        }
        self.preparing.insert(number, question);
        None
    }

    fn submit(&mut self, question: Request, action: Action, has_it: bool) -> rules::Event {
        self.asking = Some((question, has_it));
        rules::Event::Submitted(action)
    }

    /// What the state machine has to know about the end of a task.
    fn take(&mut self, report: Report) -> Option<rules::Event> {
        match report {
            Report::Event(event) => {
                if let rules::Event::UiDetached(ui) = event {
                    self.uis.remove(&ui);
                }
                Some(event)
            }
            // Nothing is there after an abort.
            Report::Brought { number, has_it } => {
                let Request::Push(held) = self.preparing.remove(&number)? else {
                    return None;
                };
                let action = Action::Push(held.push().clone());
                Some(self.submit(Request::Push(held), action, has_it))
            }
            Report::Looked { number, found } => {
                let Request::Command(question) = self.preparing.remove(&number)? else {
                    return None;
                };
                match found {
                    Ok(command) => {
                        let action = Action::HostCommand(command);
                        Some(self.submit(Request::Command(question), action, true))
                    }
                    Err(refusal) => {
                        not_run(&question.requester(), &refusal);
                        None
                    }
                }
            }
            Report::Told { number, kept } => {
                let question = self.preparing.remove(&number)?;
                let Request::AllowedMcp(held) = question else {
                    return None;
                };
                if kept {
                    self.send_allowed(*held);
                } else {
                    refuse(Request::AllowedMcp(held), NOT_TOLD);
                }
                None
            }
            Report::Over => None,
            Report::Called { id, end, result } => {
                let outcome = match end {
                    CallEnd::Succeeded => Some(rules::Outcome::Succeeded),
                    CallEnd::Failed(_) | CallEnd::NotSent(_) => Some(rules::Outcome::Failed),
                    CallEnd::Unknown => None,
                };
                if let Some(Waiting::Mcp { result: kept, .. }) = self.waiting(id) {
                    *kept = Some((end, result));
                }
                Some(rules::Event::ActionFinished { id, outcome })
            }
            Report::Ran { id, ended } => {
                let outcome = ended.outcome;
                if let Some(job) = self.ran.get_mut(&id) {
                    (job.state, job.until) = (ended.state, Some(seconds()));
                    job.output.clone_from(&ended.output);
                }
                if let Some(Waiting::Command {
                    running, result, ..
                }) = self.waiting(id)
                {
                    *running = None;
                    *result = Some(ended);
                }
                Some(rules::Event::ActionFinished { id, outcome })
            }
            Report::Sent {
                id,
                outcome,
                messages,
            } => {
                let known = match outcome {
                    Outcome::Succeeded => Some(rules::Outcome::Succeeded),
                    Outcome::Refused(_) => Some(rules::Outcome::Failed),
                    Outcome::Unknown => None,
                };
                if let Some(Waiting::Push { result, .. }) = self.waiting(id) {
                    *result = Some((outcome, messages));
                }
                Some(rules::Event::ActionFinished { id, outcome: known })
            }
            // Another write failed meanwhile, and has a repair of its own.
            Report::Repair { number, .. } if number != self.repair => None,
            Report::Repair {
                result: Ok(event), ..
            } => {
                if self.broken.take().is_some() {
                    self.tell_all(&Event::Records);
                }
                Some(event)
            }
            Report::Repair {
                number,
                pause,
                result: Err(error),
            } => {
                let reason = DisplayText::new(&error.to_string()).as_str().to_owned();
                if self.broken.as_ref() != Some(&reason) {
                    self.tell_all(&Event::CannotRecord(reason.clone()));
                    self.broken = Some(reason);
                }
                let longer = (pause * 2).clamp(Duration::from_secs(1), LONGEST_PAUSE);
                self.repair(number, longer);
                None
            }
        }
    }

    /// The user has allowed this one by name, and the conversation says that it goes.
    fn send_allowed(&mut self, held: HeldCall<AllowedCall>) {
        let caller = held.caller();
        if caller.is_gone() {
            return;
        }
        self.tasks.spawn(async move {
            let (_, result) = held.send().await;
            caller.tell(result);
            Report::Over
        });
    }

    fn carry_out(&mut self, effect: Effect, events: &mut VecDeque<rules::Event>) {
        match effect {
            Effect::Respond(reply) => self.respond(reply),
            Effect::StartTimer(id) => {
                let end = Instant::now() + self.wait;
                if let Some(open) = self.open.get_mut(&id) {
                    open.expires = seconds() + self.wait.as_secs();
                }
                self.watch(id, async move {
                    sleep_until(end).await;
                    rules::Event::TimerFired(id)
                });
            }
            Effect::Show {
                ui,
                id,
                action,
                unknown,
                unanswered,
            } => {
                let open = self.open.get(&id);
                let has_it = open.is_none_or(|open| open.has_it);
                let unseen = (!has_it).then(|| NOT_BROUGHT.to_owned());
                let of_call = match open.map(|open| &open.waiting) {
                    Some(Waiting::Mcp { held, .. }) => {
                        let with_token = held.as_ref().is_none_or(|held| held.uses_token());
                        Some(
                            if with_token {
                                WITH_TOKEN
                            } else {
                                WITHOUT_TOKEN
                            }
                            .to_owned(),
                        )
                    }
                    _ => None,
                };
                let first = unseen.into_iter().chain(of_call);
                let question = Question {
                    id: self.sent(id),
                    what: what(&action),
                    warnings: first.chain(warnings(&action)).collect(),
                    unknown,
                    unanswered: unanswered.map(|settlement| ending(settlement, String::new())),
                    expires: self.open.get(&id).map_or(0, |open| open.expires),
                    hold: action.hold(),
                };
                self.tell(ui, Event::Asked(question));
            }
            Effect::Withdraw(id) => {
                if let Some(open) = self.open.get_mut(&id) {
                    open.approved = true;
                }
                // It starts when the disk has the intent. A UI asks as soon as it hears of the yes.
                if let Some(Waiting::Command { .. }) = self.waiting(id) {
                    let job = Job {
                        // The journal holds it.
                        command: Text::default(),
                        state: State::Running,
                        since: Some(seconds()),
                        until: None,
                        output: Text::default(),
                    };
                    self.ran.insert(id, job);
                    if self.ran.len() > COMMANDS {
                        self.ran.pop_first();
                    }
                }
                self.tell_all(&Event::Approved(self.sent(id)));
            }
            Effect::Record(record) => {
                let journal = Arc::clone(&self.journal);
                self.tasks
                    .spawn_blocking(move || Report::Event(lock(&journal).record(&record)));
            }
            Effect::StartPush(approved) => {
                let id = approved.id();
                let held = match self.waiting(id) {
                    Some(Waiting::Push { held, .. }) => held.take(),
                    _ => None,
                };
                let Some(held) = held else {
                    // Never the case. Nothing was sent.
                    let outcome = Some(rules::Outcome::Failed);
                    return events.push_back(rules::Event::ActionFinished { id, outcome });
                };
                self.tasks.spawn(async move {
                    let (outcome, messages) = held.send(approved).await;
                    Report::Sent {
                        id,
                        outcome,
                        messages,
                    }
                });
            }
            Effect::StartMcpCall(approved) => {
                let id = approved.id();
                let held = match self.waiting(id) {
                    Some(Waiting::Mcp { held, .. }) => held.take(),
                    _ => None,
                };
                let Some(held) = held else {
                    // Never the case. Nothing was sent.
                    let outcome = Some(rules::Outcome::Failed);
                    return events.push_back(rules::Event::ActionFinished { id, outcome });
                };
                self.tasks.spawn(async move {
                    let (end, result) = held.send(approved).await;
                    Report::Called { id, end, result }
                });
            }
            Effect::StartHostCommand(approved) => {
                let id = approved.id();
                let (stop, stopped) = oneshot::channel();
                let request = match self.waiting(id) {
                    Some(Waiting::Command {
                        request, running, ..
                    }) => {
                        *running = Some(stop);
                        request.take()
                    }
                    _ => None,
                };
                let Some(request) = request else {
                    // Never the case. Nothing ran.
                    let outcome = Some(rules::Outcome::Failed);
                    return events.push_back(rules::Event::ActionFinished { id, outcome });
                };
                let commands = Arc::clone(&self.commands);
                self.tasks.spawn(async move {
                    let ended = commands.carry_out(approved, request, stopped).await;
                    Report::Ran { id, ended }
                });
            }
            Effect::AllowHost(approved) => {
                // If the policy is lost, the proxy opens nothing any more.
                if let Ok(mut policy) = self.policy.lock() {
                    policy.approve_host(approved);
                }
            }
            Effect::Announce { id, settlement } => self.settle(id, settlement),
            Effect::CannotApprove { ui, id } => self.tell(ui, Event::NotCounted(self.sent(id))),
            Effect::EndCommand { id, why } => self.end_command(id, why),
            Effect::AbortTooLate(id) => self.tell_all(&Event::TooLate(self.sent(id))),
            Effect::RepairRecording(number) => self.repair(number, Duration::ZERO),
        }
        // A UI whose queue is full now has heard its last.
        let full = self
            .uis
            .iter()
            .filter(|(_, (events, _))| events.capacity() == 0);
        let full: Vec<UiId> = full.map(|(ui, _)| *ui).collect();
        for ui in full {
            if let Some((_, watch)) = self.uis.remove(&ui) {
                watch.abort();
            }
            events.push_back(rules::Event::UiDetached(ui));
        }
    }

    fn respond(&mut self, reply: Reply) {
        let Some((request, has_it)) = self.asking.take() else {
            return;
        };
        match (reply, request) {
            (Reply::Waiting(id), Request::Push(held)) => {
                let client = held.client();
                let waiting = Waiting::Push {
                    held: Some(held),
                    client: client.clone(),
                    result: None,
                };
                let open = Open {
                    waiting,
                    has_it,
                    approved: false,
                    expires: 0,
                    watches: Vec::new(),
                };
                self.open.insert(id, open);
                self.watch(id, async move {
                    client.gone().await;
                    rules::Event::RequesterGone(id)
                });
            }
            (Reply::Waiting(id), Request::Mcp(held)) => {
                let caller = held.caller();
                let waiting = Waiting::Mcp {
                    held: Some(held),
                    caller: caller.clone(),
                    result: None,
                };
                let open = Open {
                    waiting,
                    has_it,
                    approved: false,
                    expires: 0,
                    watches: Vec::new(),
                };
                self.open.insert(id, open);
                self.watch(id, async move {
                    caller.gone().await;
                    rules::Event::RequesterGone(id)
                });
            }
            // Never the case: nobody is asked about one.
            (Reply::Waiting(_), request @ Request::AllowedMcp(_)) => refuse(request, REFUSED),
            // Its connection may leave: the answer is about the host.
            (Reply::Waiting(id), Request::Host(question)) => {
                let host = question.host().clone();
                let open = self.open.entry(id).or_insert_with(|| Open {
                    waiting: Waiting::Host(host, Vec::new()),
                    has_it,
                    approved: false,
                    expires: 0,
                    watches: Vec::new(),
                });
                if let Waiting::Host(_, questions) = &mut open.waiting {
                    questions.retain(|question| !question.is_gone());
                    questions.push(question);
                }
            }
            (Reply::Waiting(id), Request::Command(question)) => {
                let requester = question.requester();
                let waiting = Waiting::Command {
                    request: Some(question.request().clone()),
                    requester: requester.clone(),
                    running: None,
                    result: None,
                };
                let open = Open {
                    waiting,
                    has_it,
                    approved: false,
                    expires: 0,
                    watches: Vec::new(),
                };
                self.open.insert(id, open);
                self.watch(id, async move {
                    requester.gone().await;
                    rules::Event::RequesterGone(id)
                });
            }
            (Reply::HostAllowed, Request::Host(question)) => question.answer(Ok(())),
            (Reply::HostAllowed | Reply::HostDenied, request) => refuse(request, REFUSED),
            (Reply::QueueFull, request) => refuse(request, QUEUE_FULL),
            (Reply::TooLarge, request) => refuse(request, TOO_LARGE),
        }
    }

    fn settle(&mut self, id: rules::RequestId, settlement: Settlement) {
        let reason = match settlement {
            Settlement::Refused => REFUSED,
            Settlement::Expired => EXPIRED,
            Settlement::Stopped(Stop::Aborted | Stop::Abandoned) => STOPPED,
            Settlement::NotRecorded => NOT_RECORDED,
            Settlement::Completed(_) | Settlement::Unknown => "",
        };
        let ran = reason.is_empty();
        let mut failure = String::new();
        let open = self.open.remove(&id);
        for watch in open.iter().flat_map(|open| &open.watches) {
            watch.abort();
        }
        match open.map(|open| open.waiting) {
            Some(Waiting::Push {
                held,
                client,
                result,
            }) => {
                // The pack is gone before git hears.
                drop(held);
                let (known, messages) = result.unwrap_or((Outcome::Unknown, Vec::new()));
                let outcome = match settlement {
                    Settlement::Completed(_) => known,
                    _ if ran => Outcome::Unknown,
                    _ => Outcome::Refused(reason.to_owned()),
                };
                if let Outcome::Refused(why) = &outcome {
                    DisplayText::new(why).as_str().clone_into(&mut failure);
                }
                client.tell(outcome, messages);
            }
            Some(Waiting::Mcp {
                held,
                caller,
                result,
            }) => match result {
                Some((end, text)) => {
                    match end {
                        CallEnd::Failed(why) => failure = why,
                        CallEnd::NotSent(why) => failure = format!("보내지 않았습니다. {why}"),
                        CallEnd::Succeeded | CallEnd::Unknown => {}
                    }
                    caller.tell(text);
                }
                // To let go of it says that nobody knows.
                None if ran => drop(held),
                None => caller.refuse(reason),
            },
            Some(Waiting::Host(host, questions)) => {
                if settlement == Settlement::Refused
                    && let Ok(mut policy) = self.policy.lock()
                {
                    policy.refuse_host(host);
                }
                for question in questions {
                    question.answer(if ran { Ok(()) } else { Err(reason) });
                }
            }
            Some(Waiting::Command {
                requester, result, ..
            }) => match result {
                Some(ended) => {
                    let failed = settlement != Settlement::Completed(rules::Outcome::Succeeded);
                    requester.tell(failed, &ended.report);
                    failure = ended.failure;
                }
                None if ran => requester.tell(true, UNKNOWN),
                None => not_run(&requester, &reason),
            },
            None => {}
        }
        let ending = ending(settlement, failure);
        self.tell_all(&Event::Ended {
            id: self.sent(id),
            ending,
        });
    }

    /// Ends a host command, unless that is under way, and tells the UIs.
    fn end_command(&mut self, id: rules::RequestId, why: Stop) {
        if let Some(Waiting::Command { running, .. }) = self.waiting(id)
            && let Some(running) = running.take()
        {
            // If nobody listens, it is over.
            running.send(why).ok();
            self.tell_all(&Event::Stopping(self.sent(id)));
        }
    }

    /// Reports this event when it happens, as long as the request is open.
    fn watch(
        &mut self,
        id: rules::RequestId,
        event: impl Future<Output = rules::Event> + Send + 'static,
    ) {
        let watch = self.tasks.spawn(async { Report::Event(event.await) });
        match self.open.get_mut(&id) {
            Some(open) => open.watches.push(watch),
            None => watch.abort(),
        }
    }

    /// Tries after this pause whether the journal can be written again.
    fn repair(&mut self, number: u64, pause: Duration) {
        self.repair = number;
        let journal = Arc::clone(&self.journal);
        self.tasks.spawn(async move {
            sleep_until(Instant::now() + pause).await;
            let tried = spawn_blocking(move || lock(&journal).repair(number)).await;
            Report::Repair {
                number,
                pause,
                result: tried.unwrap_or_else(|lost| Err(io::Error::other(lost))),
            }
        });
    }

    fn waiting(&mut self, id: rules::RequestId) -> Option<&mut Waiting> {
        self.open.get_mut(&id).map(|open| &mut open.waiting)
    }

    fn tell(&self, ui: UiId, event: Event) {
        if let Some((events, _)) = self.uis.get(&ui) {
            // Its last place was not taken, or it would be cut off. So it has left at worst.
            drop(events.try_send(event));
        }
    }

    fn tell_all(&self, event: &Event) {
        for ui in self.uis.keys() {
            self.tell(*ui, event.clone());
        }
    }
}

/// A write that died left the journal broken, which the journal itself knows.
fn lock(journal: &Mutex<Journal>) -> MutexGuard<'_, Journal> {
    journal.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Since 1970.
fn seconds() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |now| now.as_secs())
}

/// What the journal says, the newest first. The caller holds up no other work: this waits for the
/// disk.
fn listed<T>(
    journal: &Mutex<Journal>,
    read: impl Fn(&[u8]) -> Result<Vec<Listed<T>>, recovery::Unreadable>,
) -> Result<Vec<Listed<T>>, String> {
    let text = lock(journal).text().map_err(|error| error.to_string())?;
    let mut found = read(&text).map_err(|at| OpenError::Unreadable(at).to_string())?;
    found.reverse();
    Ok(found)
}

/// Every host command. The journal alone says how one ended, and `ran` adds what it does not hold.
fn commands_in(
    journal: &Mutex<Journal>,
    unknown: &BTreeSet<rules::RequestId>,
    mut ran: BTreeMap<rules::RequestId, Job>,
) -> Result<jobs::Commands, String> {
    let mut found = listed(journal, recovery::commands)?;
    let more = found.len().saturating_sub(COMMANDS);
    found.truncate(COMMANDS);
    let job = |Listed {
                   id,
                   action,
                   conclusion,
               }: Listed<HostCommand>| {
        let known = ran.remove(&id);
        let state = match conclusion {
            Some(Conclusion::Ran(rules::Outcome::Succeeded)) => State::Exited(0),
            Some(Conclusion::Ran(rules::Outcome::Failed)) => {
                let ended = known.as_ref().filter(|job| !job.runs());
                ended.map_or(State::Failed, |job| job.state)
            }
            Some(Conclusion::Ran(rules::Outcome::Cut(_))) => State::Stopped,
            Some(Conclusion::DidNotRun(_)) => State::NotStarted,
            None if unknown.contains(&id) => State::Unknown,
            None => State::Running,
        };
        Job {
            command: Text::new(&command_line(action.program(), action.arguments())),
            state,
            since: known.as_ref().and_then(|job| job.since),
            until: known.as_ref().and_then(|job| job.until),
            output: known.map(|job| job.output).unwrap_or_default(),
        }
    };
    Ok(jobs::Commands {
        commands: found.into_iter().map(job).collect(),
        more,
    })
}

/// What became of every push.
fn pushes(
    journal: &Mutex<Journal>,
    unknown: &BTreeSet<rules::RequestId>,
) -> Result<Vec<Push>, String> {
    let found = listed(journal, recovery::pushes)?;
    let ended = |id, conclusion| match conclusion {
        Some(Conclusion::Ran(rules::Outcome::Succeeded)) => Pushed::Done,
        Some(Conclusion::Ran(rules::Outcome::Failed)) => Pushed::Refused,
        Some(Conclusion::DidNotRun(_)) => Pushed::NotSent,
        // Only a command is cut, so that is as good as no word.
        Some(Conclusion::Ran(rules::Outcome::Cut(_))) => Pushed::Unknown,
        None if unknown.contains(&id) => Pushed::Unknown,
        None => Pushed::Running,
    };
    Ok(found
        .into_iter()
        .map(
            |Listed {
                 id,
                 action,
                 conclusion,
             }| Push {
                repository: Text::new(&action.repository().to_string()),
                branch: Text::new(action.branch().as_str()),
                id: Text::new(&action.new_id().to_string()),
                ended: ended(id, conclusion),
            },
        )
        .collect())
}

fn finished_pushes(journal: &Mutex<Journal>) -> Result<Vec<push::Push>, String> {
    let mut found = listed(journal, recovery::pushes)?;
    found.retain(|push| push.conclusion == Some(Conclusion::Ran(rules::Outcome::Succeeded)));
    Ok(found.into_iter().map(|push| push.action).collect())
}

/// Nobody is asked. git hears the reason, or the tool that wanted the host.
fn refuse(request: Request, reason: &'static str) {
    match request {
        Request::Push(held) => {
            let client = held.client();
            drop(held);
            client.tell(Outcome::Refused(reason.to_owned()), Vec::new());
        }
        Request::Mcp(held) => held.caller().refuse(reason),
        Request::AllowedMcp(held) => held.caller().refuse(reason),
        Request::Host(question) => question.answer(Err(reason)),
        Request::Command(question) => not_run(&question.requester(), &reason),
    }
}

/// The tool that asked for a command hears why there was none.
fn not_run(requester: &Requester, reason: &dyn Display) {
    requester.tell(true, &format!("The command was not run: {reason}."));
}

/// What ran or may have run and nobody knows how it went, if the journal did not open and says
/// so.
pub fn unknown(session: &SessionId, error: &OpenError) -> Vec<(RequestId, What)> {
    match error {
        OpenError::Full { unknown } => list(session, unknown),
        _ => Vec::new(),
    }
}

fn list(
    session: &SessionId,
    actions: &BTreeMap<rules::RequestId, Action>,
) -> Vec<(RequestId, What)> {
    let list = actions.iter();
    list.map(|(id, action)| (sent(session, *id), what(action)))
        .collect()
}

fn what(action: &Action) -> What {
    match action {
        Action::Push(push) => What::Push {
            repository: push.repository().to_string(),
            branch: push.branch().as_str().to_owned(),
            old: push.old_id().map(|id| id.to_string()),
            new: push.new_id().to_string(),
            bytes: push.pack_bytes(),
        },
        Action::OpenHost(host) => What::Host(host.to_string()),
        Action::McpCall(call) => called(call),
        Action::HostCommand(command) => What::Command {
            program: command.program().to_owned(),
            real: (command.real() != command.program()).then(|| command.real().to_owned()),
            arguments: command.arguments().to_vec(),
            directory: match command.directory() {
                host_command::Directory::Workspace => Directory::Workspace,
                host_command::Directory::Empty => Directory::Empty,
            },
        },
    }
}

fn called(call: &McpCall) -> What {
    What::McpCall {
        server: call.server().to_string(),
        address: call.address().to_string(),
        tool: call.tool().to_string(),
        arguments: call.arguments().to_owned(),
    }
}

/// For the conversation, before a call goes out that the user is not asked about.
fn without_question(call: &McpCall, left: usize) -> String {
    let mut arguments: String = call.arguments().chars().take(SHOWN_ARGUMENTS).collect();
    if arguments.len() < call.arguments().len() {
        arguments.push('…');
    }
    let what = called(call).in_short();
    let last = if left == 0 {
        format!(
            " 묻지 않고 보내는 {UNASKED}번을 다 썼습니다. 다음 메시지를 보낼 때까지 이런 호출을 \
             거부합니다."
        )
    } else {
        String::new()
    };
    format!("묻지 않고 보냅니다 · {what} {arguments}.{last}")
}

fn warnings(action: &Action) -> Vec<String> {
    let mut found = Vec::new();
    if let Action::HostCommand(command) = action {
        found.extend(command.runs_code().then(|| RUNS_CODE.to_owned()));
        // The path comes last, so that nothing in it reads like a part of the warning.
        found.extend(command.ways_out().iter().map(|way| {
            let WayOut { argument, real } = way;
            format!("{argument}번째 인수는 워크스페이스 밖으로 이어집니다: {real}")
        }));
    }
    let warnings: &[&str] = match action {
        Action::Push(push) if push.may_drop_commits() => &[MAY_DROP, NOT_CHECKED, UNRELATED],
        Action::Push(_) => &[NOT_CHECKED, UNRELATED],
        Action::OpenHost(host) if takes_pushes(host) => &[TAKES_PUSHES],
        Action::OpenHost(_) => &[],
        Action::HostCommand(_) => &[OUTSIDE, FILES, ENDS],
        // The first one is about the server.
        Action::McpCall(_) => &[ANYONE, ANSWER],
    };
    found.extend(warnings.iter().map(|warning| (*warning).to_owned()));
    found
}

fn ending(settlement: Settlement, failure: String) -> Ending {
    match settlement {
        Settlement::Refused => Ending::Refused,
        Settlement::Expired => Ending::Expired,
        Settlement::Stopped(Stop::Aborted) => Ending::Aborted,
        Settlement::Stopped(Stop::Abandoned) => Ending::Left,
        Settlement::NotRecorded => Ending::NotRecorded,
        Settlement::Completed(rules::Outcome::Succeeded) => Ending::Done,
        Settlement::Completed(rules::Outcome::Failed) => Ending::Failed(failure),
        Settlement::Completed(rules::Outcome::Cut(Stop::Aborted)) => Ending::AbortedRunning,
        Settlement::Completed(rules::Outcome::Cut(Stop::Abandoned)) => Ending::LeftRunning,
        Settlement::Unknown => Ending::Unknown,
    }
}
