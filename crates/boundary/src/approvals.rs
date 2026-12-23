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
//! [`Ui::answer`] takes is plain data without a type of git or the proxy, made to be sent as
//! messages. All text in it is safe to draw, and what a person approves is never changed for it.
//!
//! | [`Event`] | What the UI does |
//! |---|---|
//! | [`Unknown`](Event::Unknown) | shows what ran or may have run and nobody knows how it went. It comes first, if there is any |
//! | [`Asked`](Event::Asked) | draws this question in place of any other. For [`Question::hold`] after it is drawn an approval is dropped, not kept for later. A refusal counts at once |
//! | [`Approved`](Event::Approved) | takes the question off the screen. Its `Ended` follows |
//! | [`Ended`](Event::Ended) | takes the question off the screen if it is still there, and says how it ended |
//! | [`TooLate`](Event::TooLate) | says that the abort did not stop this one: it goes on until its `Ended` |
//! | [`Stopping`](Event::Stopping) | says that this command is being ended, which may take [`GRACE`]. Its `Ended` follows |
//! | [`NotCounted`](Event::NotCounted) | says that the approval did not count, because nothing can be recorded. The question stays |
//! | [`CannotRecord`](Event::CannotRecord), [`Records`](Event::Records) | says that nothing can be approved now, and why, or that it works again |
//!
//! An event about a request that this UI never showed is still news to the user, except
//! `Approved`. A UI that does not read is cut off: [`Ui::next`] ends, and it may attach again.
//! If that one ends without any event, the approvals are over for this session.
//!
//! # The end of a session
//!
//! [`Approvals::abort`] for "stop": when it returns, nothing that waited can start any more.
//! Dropping the [`Driver`] ends everything at once, also a push that is on its way and a host
//! command that runs. Those are unknown to the next session process. So does a panic in the work
//! for a request.
//!
//! A host command that runs is ended with all its processes when the work is stopped, and when
//! whoever asked for it is gone. Nothing else ends it: there is no time limit.
//!
//! # What still gets through
//!
//! - Whether a screen kept to [`Question::hold`] cannot be seen from here.
//! - A push that a client gave up in the last moment before its start still goes out. A push has
//!   to begin at some moment.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use std::{fmt, io};

use piecrust_policy::Policy;
use piecrust_policy::approval::{self as rules, Action, Effect, Reply, Settlement, UiId};
use piecrust_policy::display::DisplayText;
use piecrust_policy::domain::Host;
use piecrust_policy::git::takes_pushes;
use piecrust_policy::host_command::{self, HostCommand, Refusal};
use piecrust_policy::push::Outcome;
use piecrust_proxy::{
    Client, CommandQuestion, HeldPush, HostQuestion, Question as Request, Requester,
};
use tokio::sync::{mpsc, oneshot};
use tokio::task::{AbortHandle, JoinSet, spawn_blocking};
use tokio::time::{Instant, sleep_until};

#[cfg(test)]
#[cfg(unix)]
mod tests;

use crate::host_command::{Commands, Ended, UNKNOWN};
use crate::journal::{Journal, OpenError};

pub use piecrust_policy::approval::{Answer, RequestId, Stop};
pub use piecrust_policy::host_command::Directory;
pub use piecrust_sandbox::process_tree::GRACE;

/// How long a question waits for an answer. git waits as long, and connections to a host give
/// up earlier, but the answer still serves the next one.
pub const WAIT: Duration = Duration::from_secs(30 * 60);

/// Events that wait for one UI. There are a few for each answer of a person.
const UI_QUEUE: usize = 64;
/// The longest pause between two tries whether the journal can be written again.
const LONGEST_PAUSE: Duration = Duration::from_secs(60);

const STOPPED: &str = "the work was stopped before the user approved it";
const REFUSED: &str = "the user refused it";
const EXPIRED: &str = "nobody answered in time";
const NOT_RECORDED: &str = "PieCrust could not record the approval, so nothing was done";
const QUEUE_FULL: &str = "too many requests wait for the user already";
const TOO_LARGE: &str = "it is too large to be shown";

const NOT_CHECKED: &str = "PieCrust는 이 commit의 내용을 확인하지 않았습니다.";
const UNRELATED: &str =
    "이 commit과 상관없는 데이터도 올라갈 수 있고, 거부된 뒤에도 원격에 남을 수 있습니다.";
const MAY_DROP: &str = "기존 commit이 사라질 수 있습니다.";
const TAKES_PUSHES: &str = "이 host를 열면 샌드박스 안의 코드가 자기 token으로 여기에 push할 수 있습니다. 그런 push는 PieCrust가 묻지 않습니다.";

const OUTSIDE: &str = "이 명령은 샌드박스 밖에서 당신 계정의 모든 권한으로 실행됩니다. 이 명령이 읽는 워크스페이스 파일은 에이전트가 썼을 수 있고, 실행 중에도 바뀔 수 있습니다.";
const ENDS_ALL: &str = "명령이 끝나면 그 명령이 백그라운드에 남긴 프로세스도 함께 끝납니다.";
const NO_LIMIT: &str = "실행 시간 제한은 없습니다. 멈추려면 작업을 중지하세요.";

/// What a UI is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Unknown(Vec<(RequestId, What)>),
    Asked(Question),
    Approved(RequestId),
    Ended {
        id: RequestId,
        ending: Ending,
    },
    TooLate(RequestId),
    Stopping(RequestId),
    NotCounted(RequestId),
    /// With the reason of the system.
    CannotRecord(String),
    Records,
}

/// One request that waits for an answer. Show all of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: RequestId,
    pub what: What,
    /// Whole sentences. They belong to the question.
    pub warnings: Vec<&'static str>,
    /// How many actions ran or may have run without a known result. This may be one of them
    /// again. Show it if it is not 0, and send it back with the answer.
    pub unknown: usize,
    /// How the question before this one ended if nobody answered it. The user may have been
    /// reading that one.
    pub unanswered: Option<Ending>,
    pub hold: Duration,
}

/// What is asked for, or was carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Push {
        /// `github.com/owner/name`.
        repository: String,
        branch: String,
        /// Where the branch is now. `None` if the push creates it.
        old: Option<String>,
        new: String,
        /// The size of the upload, whatever is in it.
        bytes: u64,
    },
    /// Connections to this host for the rest of the session.
    Host(String),
    /// One run of a program outside the sandbox.
    Command {
        /// The path that was found, and under whose name it runs.
        program: String,
        /// The file that runs, if the path leads to another one.
        real: Option<String>,
        /// One line for each, with a mark on the lines that go on after a line break. An empty
        /// one and spaces at the ends have to be seen.
        arguments: Vec<String>,
        directory: Directory,
    },
}

/// One line for a log or a stream. A question on a screen shows each field by itself.
impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Push {
                repository,
                branch,
                old,
                new,
                bytes,
            } => {
                let old = old.as_deref().unwrap_or("nothing");
                write!(
                    f,
                    "git push to {repository}, {branch} from {old} to {new}, {bytes} bytes"
                )
            }
            Self::Host(host) => write!(f, "connections to {host}"),
            Self::Command {
                program,
                real,
                arguments,
                directory,
            } => {
                let real = real.as_deref().unwrap_or(program);
                let directory = match directory {
                    Directory::Workspace => "the workspace",
                    Directory::Empty => "an empty directory",
                };
                write!(f, "{program} ({real}) {arguments:?} in {directory}")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    Refused,
    Expired,
    Aborted,
    /// Whoever asked is gone.
    Left,
    /// It was approved, and the intent could not be written. It did not run.
    NotRecorded,
    Done,
    /// It ran and did not succeed. What the other side gave as the reason.
    Failed(String),
    /// A host command that was ended while it ran, and nothing of it is left. Say why: the
    /// work was stopped, or whoever asked for it is gone.
    Cut(Stop),
    /// It ran or may have run. It is never done again by itself.
    Unknown,
}

/// The approvals of one session. Every clone may do the same.
#[derive(Debug, Clone)]
pub struct Approvals {
    commands: mpsc::Sender<Command>,
    next_ui: Arc<AtomicU64>,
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
    id: UiId,
    events: mpsc::Receiver<Event>,
    commands: mpsc::Sender<Command>,
}

#[derive(Debug)]
enum Command {
    Attach(UiId, mpsc::Sender<Event>),
    Answer {
        ui: UiId,
        id: RequestId,
        unknown: usize,
        answer: Answer,
    },
    Abort(oneshot::Sender<()>),
}

impl Approvals {
    /// Opens the journal of the session, which blocks for a moment, and takes the questions of
    /// its proxy from then on. `policy` is the one that the proxy reads. Call it inside the
    /// runtime that the proxy lives on.
    pub(crate) fn start(
        journal: &Path,
        policy: Arc<Mutex<Policy>>,
        questions: mpsc::Receiver<Request>,
        commands: Commands,
        wait: Duration,
    ) -> Result<(Self, Driver), OpenError> {
        let (journal, state) = match policy.lock() {
            Ok(policy) => Journal::open(journal, &policy)?,
            Err(_) => return Err(io::Error::other("the policy is lost").into()),
        };
        let hands = Hands::new(Arc::new(Mutex::new(journal)), policy, commands, wait);
        Ok(drive(state, hands, questions))
    }

    /// A new connection of a UI.
    pub async fn attach(&self) -> Ui {
        let id = UiId(self.next_ui.fetch_add(1, Ordering::Relaxed));
        let (sender, events) = mpsc::channel(UI_QUEUE);
        // Without a driver the sender is gone, and the UI has seen its last event.
        drop(self.commands.send(Command::Attach(id, sender)).await);
        Ui {
            id,
            events,
            commands: self.commands.clone(),
        }
    }

    /// Ends every request that has not started. When this returns, none of them can start any
    /// more, and those that run have had their [`Event::TooLate`] or [`Event::Stopping`].
    pub async fn abort(&self) {
        let (done, is_done) = oneshot::channel();
        // Without a driver nothing starts either.
        drop(self.commands.send(Command::Abort(done)).await);
        drop(is_done.await);
    }
}

impl Ui {
    /// The next event. `None` if this UI was cut off or the session is over.
    pub async fn next(&mut self) -> Option<Event> {
        self.events.recv().await
    }

    /// Answers the question on the screen, with the number of unknown results it was drawn with.
    /// An answer to any other question changes nothing.
    pub async fn answer(&self, id: RequestId, unknown: usize, answer: Answer) {
        let ui = self.id;
        let command = Command::Answer {
            ui,
            id,
            unknown,
            answer,
        };
        drop(self.commands.send(command).await);
    }
}

/// What a task reports when it is over.
enum Report {
    Event(rules::Event),
    /// The disk was asked about a command.
    Looked {
        question: Box<CommandQuestion>,
        found: Result<HostCommand, Refusal>,
        /// The number of aborts when it was asked for.
        aborts: u64,
    },
    Ran {
        id: RequestId,
        ended: Ended,
    },
    Sent {
        id: RequestId,
        outcome: Outcome,
        messages: Vec<u8>,
    },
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
    /// The timer, and the wait for the client to leave.
    watches: Vec<AbortHandle>,
}

/// Everything that [`carry_out`](Self::carry_out) works with.
struct Hands {
    journal: Arc<Mutex<Journal>>,
    policy: Arc<Mutex<Policy>>,
    commands: Arc<Commands>,
    wait: Duration,
    /// How often everything was aborted.
    aborts: u64,
    /// The request that is being submitted in this very step.
    asking: Option<Request>,
    open: BTreeMap<RequestId, Open>,
    /// With the wait for the UI to leave.
    uis: BTreeMap<UiId, (mpsc::Sender<Event>, AbortHandle)>,
    /// The number of the last repair that was asked for.
    repair: u64,
    /// Why the journal takes nothing.
    broken: Option<String>,
    tasks: JoinSet<Report>,
}

fn drive(
    state: rules::Approvals,
    hands: Hands,
    questions: mpsc::Receiver<Request>,
) -> (Approvals, Driver) {
    let (commands, received) = mpsc::channel(16);
    let mut task = JoinSet::new();
    task.spawn(run(state, hands, received, questions));
    let approvals = Approvals {
        commands,
        next_ui: Arc::default(),
    };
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
                Command::Abort(done) => {
                    // Those that are being looked for hear of it when they are found.
                    hands.aborts += 1;
                    while let Ok(question) = questions.try_recv() {
                        refuse(question, STOPPED);
                    }
                    let ids: Vec<RequestId> = hands.open.keys().copied().collect();
                    for id in ids {
                        handle(&mut state, &mut hands, rules::Event::AbortRequested(id));
                    }
                    // Nobody may wait for it any more.
                    done.send(()).ok();
                    continue;
                }
            },
            Some(question) = questions.recv() => match hands.submit(question) {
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
}

impl Hands {
    fn new(
        journal: Arc<Mutex<Journal>>,
        policy: Arc<Mutex<Policy>>,
        commands: Commands,
        wait: Duration,
    ) -> Self {
        Self {
            journal,
            policy,
            commands: Arc::new(commands),
            wait,
            aborts: 0,
            asking: None,
            open: BTreeMap::new(),
            uis: BTreeMap::new(),
            repair: 0,
            broken: None,
            tasks: JoinSet::new(),
        }
    }

    fn attach(
        &mut self,
        ui: UiId,
        events: mpsc::Sender<Event>,
        state: &rules::Approvals,
    ) -> rules::Event {
        let unknown = list(state.unknown());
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

    /// `None` if the disk has to be asked first.
    fn submit(&mut self, question: Request) -> Option<rules::Event> {
        let (action, question) = match question {
            Request::Push(held) => (Action::Push(held.push().clone()), Request::Push(held)),
            Request::Host(question) => {
                let action = Action::OpenHost(question.host().clone());
                (action, Request::Host(question))
            }
            Request::Command(question) => {
                let (commands, aborts) = (Arc::clone(&self.commands), self.aborts);
                self.tasks.spawn_blocking(move || Report::Looked {
                    found: commands.find(question.request()),
                    question: Box::new(question),
                    aborts,
                });
                return None;
            }
        };
        self.asking = Some(question);
        Some(rules::Event::Submitted(action))
    }

    /// What the state machine has to know about the end of a task.
    fn take(&mut self, report: Report) -> Option<rules::Event> {
        match report {
            Report::Event(event) => {
                match event {
                    rules::Event::UiDetached(ui) => drop(self.uis.remove(&ui)),
                    // The state machine only knows that it runs.
                    rules::Event::RequesterGone(id) => self.end_command(id, Stop::Abandoned),
                    _ => {}
                }
                Some(event)
            }
            Report::Looked {
                question, aborts, ..
            } if aborts != self.aborts => {
                refuse(Request::Command(*question), STOPPED);
                None
            }
            Report::Looked {
                question, found, ..
            } => match found {
                Ok(command) => {
                    self.asking = Some(Request::Command(*question));
                    Some(rules::Event::Submitted(Action::HostCommand(command)))
                }
                Err(refusal) => {
                    not_run(&question.requester(), &refusal);
                    None
                }
            },
            Report::Ran { id, ended } => {
                let outcome = ended.outcome;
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

    fn carry_out(&mut self, effect: Effect, events: &mut VecDeque<rules::Event>) {
        match effect {
            Effect::Respond(reply) => self.respond(reply),
            Effect::StartTimer(id) => {
                let end = Instant::now() + self.wait;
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
                let question = Question {
                    id,
                    what: what(&action),
                    warnings: warnings(&action),
                    unknown,
                    unanswered: unanswered.map(|settlement| ending(settlement, String::new())),
                    hold: action.hold(),
                };
                self.tell(ui, Event::Asked(question));
            }
            Effect::Withdraw(id) => self.tell_all(&Event::Approved(id)),
            Effect::Record(record) => {
                let journal = Arc::clone(&self.journal);
                self.tasks
                    .spawn_blocking(move || Report::Event(lock(&journal).record(&record)));
            }
            Effect::StartPush(approved) => {
                let id = approved.id();
                let held = match self.waiting(id) {
                    Some(Waiting::Push { held, .. }) => held.take(),
                    Some(Waiting::Host(..) | Waiting::Command { .. }) | None => None,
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
                    Some(Waiting::Host(..) | Waiting::Push { .. }) | None => None,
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
            Effect::CannotApprove { ui, id } => self.tell(ui, Event::NotCounted(id)),
            Effect::AbortTooLate(id) => match self.waiting(id) {
                Some(Waiting::Command { .. }) => self.end_command(id, Stop::Aborted),
                Some(Waiting::Push { .. } | Waiting::Host(..)) | None => {
                    self.tell_all(&Event::TooLate(id));
                }
            },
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
        let Some(request) = self.asking.take() else {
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
                    watches: Vec::new(),
                };
                self.open.insert(id, open);
                self.watch(id, async move {
                    client.gone().await;
                    rules::Event::RequesterGone(id)
                });
            }
            // Its connection may leave: the answer is about the host.
            (Reply::Waiting(id), Request::Host(question)) => {
                let host = question.host().clone();
                let open = self.open.entry(id).or_insert_with(|| Open {
                    waiting: Waiting::Host(host, Vec::new()),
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

    fn settle(&mut self, id: RequestId, settlement: Settlement) {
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
        self.tell_all(&Event::Ended { id, ending });
    }

    /// Ends a host command if it runs, for this reason, and tells the UIs.
    fn end_command(&mut self, id: RequestId, why: Stop) {
        if let Some(Waiting::Command { running, .. }) = self.waiting(id)
            && let Some(running) = running.take()
        {
            // If nobody listens, it is over.
            running.send(why).ok();
            self.tell_all(&Event::Stopping(id));
        }
    }

    /// Reports this event when it happens, as long as the request is open.
    fn watch(&mut self, id: RequestId, event: impl Future<Output = rules::Event> + Send + 'static) {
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

    fn waiting(&mut self, id: RequestId) -> Option<&mut Waiting> {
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

/// Nobody is asked. git hears the reason, or the tool that wanted the host.
fn refuse(request: Request, reason: &'static str) {
    match request {
        Request::Push(held) => {
            let client = held.client();
            drop(held);
            client.tell(Outcome::Refused(reason.to_owned()), Vec::new());
        }
        Request::Host(question) => question.answer(Err(reason)),
        Request::Command(question) => not_run(&question.requester(), &reason),
    }
}

/// The tool that asked for a command hears why there was none.
fn not_run(requester: &Requester, reason: &dyn fmt::Display) {
    requester.tell(true, &format!("The command was not run: {reason}."));
}

/// What ran or may have run and nobody knows how it went, if the journal did not open and says
/// so.
pub fn unknown(error: &OpenError) -> Vec<(RequestId, What)> {
    match error {
        OpenError::Full { unknown } => list(unknown),
        _ => Vec::new(),
    }
}

fn list(actions: &BTreeMap<RequestId, Action>) -> Vec<(RequestId, What)> {
    let list = actions.iter();
    list.map(|(id, action)| (*id, what(action))).collect()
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
        Action::HostCommand(command) => What::Command {
            program: command.program().to_owned(),
            real: (command.real() != command.program()).then(|| command.real().to_owned()),
            arguments: command.arguments().to_vec(),
            directory: command.directory(),
        },
    }
}

fn warnings(action: &Action) -> Vec<&'static str> {
    match action {
        Action::Push(push) if push.may_drop_commits() => vec![NOT_CHECKED, UNRELATED, MAY_DROP],
        Action::Push(_) => vec![NOT_CHECKED, UNRELATED],
        Action::OpenHost(host) if takes_pushes(host) => vec![TAKES_PUSHES],
        Action::OpenHost(_) => Vec::new(),
        Action::HostCommand(_) => vec![OUTSIDE, ENDS_ALL, NO_LIMIT],
    }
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
        Settlement::Completed(rules::Outcome::Cut(why)) => Ending::Cut(why),
        Settlement::Unknown => Ending::Unknown,
    }
}
