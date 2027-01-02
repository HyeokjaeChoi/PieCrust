//! The session process: reads pi, feeds the session state and carries out what follows from it.
//!
//! ```no_run
//! # async fn example(start: piecrust_boundary::Start) -> Result<(), piecrust_boundary::NotStarted> {
//! let started = piecrust_boundary::start(start).await?;
//! let (handle, ended) = piecrust_session::open(started);
//! handle.submit("hi".to_owned()).await.ok();
//! let mut session = handle.session();
//! // Drawing: `session.changed().await`, then `session.borrow()`.
//! handle.end().await;
//! let ended = ended.await; // nothing of the session is left
//! # Ok(()) }
//! ```
//!
//! # One place
//!
//! One loop owns the [`Session`] and is the only code that changes it, with `core::step`. It
//! takes what pi wrote and what people ask for from two bounded queues, and gives what pi must
//! be told to a third. A thread per pipe does the blocking reading and writing, so pi can never
//! hold up the loop, and a pi that is not read never stops for longer than the loop takes. The
//! loop has a thread too, so a flood of large records holds up nothing else on the runtime.
//!
//! When pi comes to rest, the loop waits until the sandbox has settled: after an abort nothing
//! that the stopped run started is left inside. What an earlier run left there on purpose, a
//! server for example, stays. An abort while pi says that it rests ends those too: they are all
//! that it can mean then.
//!
//! Then the commits that pi made go into the user's repository, beside the loop, and a notice says
//! where they are. The same happens before the user is asked about a push.
//!
//! The loop ends for exactly one `Reason`, and what comes after it is the only end of a
//! session: the proxy closes, everything inside is killed, the last commits come out, the session
//! directory goes.
//!
//! # UIs in other processes
//!
//! [`run`] is the program `piecrust-session`: it holds the lock of the session, opens a socket
//! and lets in who shows the token (`door`). `Served` is the loop's other half then. It numbers
//! the events that the loop takes and sends them to every UI, which changes its copy of the state
//! with the same `core::step`. A UI that does not read is cut and never waited for. One that is
//! stopped or hangs answers no ping, and is cut after [`SILENCE`].
//!
//! Such a session ends when a UI says so, or when the last UI has left and the run that it left
//! is over. After two hours without a UI the run is aborted.
//!
//! # What pi says is not authority
//!
//! Code inside the sandbox can forge everything pi says. So the state decides what to draw and
//! when to give up on an abort, and nothing else. Only [`Handle::end`] and the end of this
//! process are sure to stop what runs inside. PieCrust's own words are an item of their own
//! ([`Item::Announcement`](piecrust_core::Item::Announcement)), which pi cannot make.
#![forbid(unsafe_code)]

mod asides;
mod asks;
mod attached;
#[cfg(unix)]
mod door;
mod news;
#[cfg(unix)]
mod points;
mod programs;
#[cfg(unix)]
mod serve;
mod stop;
mod turn;
#[cfg_attr(not(unix), path = "no_uis.rs")]
mod uis;

use std::collections::BTreeSet;
use std::future::pending;
use std::io::{self, Read, Write};
use std::pin::Pin;
use std::process::{ChildStderr, ChildStdin, ChildStdout};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use piecrust_boundary::approvals::{Approvals, Unasked};
use piecrust_boundary::{
    Attachments, Brought, CostNews, Costs, Ended, Files, GitToken, HasLlmKey, Hooks, Left, LlmKey,
    McpToken, NotBrought, Notes, Outside, Panel, Programs, Refusal, Servers, Settle, SignIns,
    Started, Surroundings, Terminal, UserEnvironment, WithoutGit, not_chosen,
};
use piecrust_core::images;
use piecrust_core::keys::OWN;
use piecrust_core::makers::{self, Maker};
use piecrust_core::search::{self, By};
use piecrust_core::status::{self, CommandOrigin, Compacted, Order, Question, Report};
use piecrust_core::{Effect, Event, Item, STOP_JOB, Session, Turn, goal, step};
use piecrust_pi::{Decoder, Image, Rejected, aside, encode, encode_with, reconnect, to_extension};
use piecrust_protocol::aside::AsideAsk;
use piecrust_protocol::attach::Upload;
use piecrust_protocol::instructions::Instructions;
#[cfg(unix)]
use piecrust_protocol::{Places, SessionId};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::{Instant, sleep_until, timeout, timeout_at};

use asides::Side;
use news::News;
pub use programs::{environment, programs};
#[cfg(unix)]
pub use serve::{doctor, run};
pub use stop::told_to_stop;
pub use turn::one_turn;
use uis::Served;

/// Git in a session runs no filter of the user's: a filter is a program. So it takes a large file
/// for what is on the disk, and a pointer for the file.
const LARGE_FILES: &str = "이 저장소는 git LFS를 쓰는데, 세션 안의 git은 LFS를 쓰지 않습니다. \
    에이전트가 고치거나 더한 큰 파일은 보통 파일로 커밋됩니다. 안에서 git switch나 git \
    stash로 꺼낸 큰 파일은 폴더에서 짧은 포인터로 바뀝니다. 세션 밖에서 `git lfs pull`을 하면 \
    돌아옵니다. LFS로 올리는 요청은 거부합니다.";
const SLOW_END: &str = "이 시스템은 샌드박스 안에서 프로세스 목록을 보여 주지 않습니다. 그래서 명령이나 세션을 \
    끝낼 때 번호를 하나씩 모두 확인하느라 조금 더 걸립니다. 남은 프로세스가 없는지는 똑같이 확인합니다.";
/// One read of a pipe.
const READ: usize = 64 << 10;
/// Reads that wait for the loop, decoded. One can end a record of
/// [`MAX_LINE`](piecrust_pi::MAX_LINE) bytes, so this bounds the bytes that wait as well.
const WAITING_READS: usize = 1;
/// Writes that wait for pi. All that follows from one read is one write.
const WAITING_WRITES: usize = 64;
const NO_ROOM: &str = "pi가 지금 입력을 받지 않아 방금 고른 것을 전하지 못했습니다. 바뀐 것은 없습니다. \
    잠시 뒤에 다시 고르세요.";
const NO_GOAL: &str = "목표를 정하지 않았습니다. 이미 가고 있는 목표가 있거나, 계획 모드이거나, 글이 \
    너무 깁니다.";
/// How long pi gets to confirm an abort. Measured, it takes some milliseconds.
const STOP_PATIENCE: Duration = Duration::from_secs(5);
/// How long a line about a request waits for the prompt that it was for. pi reports the prompt first,
/// so it is on its way already, and code inside that never reports it holds no line back for longer.
const PROMPT_PATIENCE: Duration = Duration::from_secs(5);
/// How much of the end of pi's stderr is shown when pi ends by itself.
const SHOWN_STDERR: usize = 4 << 10;
/// Records of pi's that are logged as not understood. Hostile code can write any number.
const LOGGED: usize = 64;

/// Records as one read of pi's stdout gave them.
struct Records {
    decoded: Vec<Result<Event, Rejected>>,
    /// They took more than one read. Working through them can take long.
    large: bool,
}

/// What a session needs of the machine it runs on. The tests bring a model and a clock of their
/// own.
pub struct World {
    pub programs: Programs,
    pub environment: UserEnvironment,
    pub llm_key: LlmKey,
    pub has_llm_key: HasLlmKey,
    pub git_token: GitToken,
    pub mcp_token: McpToken,
    pub sign_ins: Arc<dyn SignIns>,
    pub outside: Outside,
    /// How long a run goes on without any UI. [`UNATTENDED`].
    pub unattended: Duration,
    /// How long a UI may leave a ping without an answer. [`SILENCE`].
    pub silence: Duration,
    /// How long a prompt waits until the files are taken. [`RECORDING`].
    pub recording: Duration,
}

/// How long a run goes on without any UI, and is aborted then.
///
/// The longest thing that must survive is a turn of about an hour with one approval that waits
/// for the 30 minutes that S4 measured a request can be held. Twice an hour leaves room for that.
/// Without a limit, a model that goes round in circles would spend the user's money all night.
/// The clock stands still while the computer sleeps.
pub const UNATTENDED: Duration = Duration::from_secs(2 * 60 * 60);

/// How long a UI may leave a ping without an answer. There is one ping in this time, so a UI that
/// is stopped counts as somebody who watches for at most twice as long. The time in which a prompt
/// waits for the files does not count: nobody reads an answer then.
///
/// The thread of the UI that answers does nothing else for long. A UI that was cut attaches again
/// by itself when it runs, if the session has not ended meanwhile.
pub const SILENCE: Duration = Duration::from_secs(60);

/// How long a prompt waits until the files are taken as they are before it. Without them the run
/// goes on all the same, and its files cannot be put back.
pub const RECORDING: Duration = Duration::from_secs(3);

enum Command {
    /// Hands the text back when the session cannot take it.
    /// The flag says to steer. The images go with it to the harness, and to no UI.
    Submit(
        String,
        bool,
        Vec<(String, Image)>,
        oneshot::Sender<Result<(), String>>,
    ),
    Unqueue,
    Reply(String, Option<String>),
    Shell(String, oneshot::Sender<Result<(), String>>),
    /// Names the run that it means.
    Abort(u64),
    Order(Order),
    /// Puts a side question or ends one. The answer says why not.
    Aside(AsideAsk, oneshot::Sender<Result<(), String>>),
    /// Asks to hear when every command before it is done, also a choice that waits for its key.
    #[cfg(unix)]
    Decided(oneshot::Sender<()>),
    End,
}

/// What a UI holds. Every clone may do the same. Dropping the last one ends the session.
#[derive(Debug, Clone)]
pub struct Handle {
    approvals: Approvals,
    /// Or why the session has none.
    commits: Result<piecrust_boundary::Commits, String>,
    surroundings: Surroundings,
    files: Files,
    /// Where a served session is kept, so that one can be branched from it.
    #[cfg(unix)]
    kept: Option<(Places, SessionId)>,
    /// The same, so that it can start parts.
    #[cfg(unix)]
    team: Option<serve::Team>,
    #[cfg(unix)]
    recorder: Option<points::Recorder>,
    instructions: Arc<Instructions>,
    notes: Notes,
    attachments: Attachments,
    terminal: Terminal,
    servers: Servers,
    #[cfg_attr(not(unix), expect(dead_code, reason = "no UI comes in there"))]
    browser: Panel,
    hooks: Hooks,
    commands: mpsc::Sender<Command>,
    coming: Coming,
    side: Side,
    session: watch::Receiver<Session>,
}

impl Handle {
    /// The session now, and word of every change. The loop waits while a `borrow` lives, so
    /// draw and let go.
    pub fn session(&self) -> watch::Receiver<Session> {
        self.session.clone()
    }

    /// Sends a prompt. When this returns, the session is no longer idle. While it is stopping or
    /// over, the text comes back.
    pub async fn submit(&self, text: String) -> Result<(), String> {
        self.prompt(text, false, Vec::new()).await
    }

    /// Like [`submit`](Self::submit), but a run that goes on gets it before its next step.
    pub async fn steer(&self, text: String) -> Result<(), String> {
        self.prompt(text, true, Vec::new()).await
    }

    /// Like the two above, with files. They are kept where the sandbox reads them and cannot
    /// write, and the prompt lists them.
    pub async fn attach(
        &self,
        text: String,
        steers: bool,
        files: Vec<Upload>,
    ) -> Result<(), String> {
        let (kept, said) = (self.attachments.clone(), text.clone());
        let made = spawn_blocking(move || attached::prompt(&kept, &said, files)).await;
        let Ok(Ok((prompt, images))) = made else {
            return Err(text);
        };
        self.prompt(prompt, steers, images).await.map_err(|_| text)
    }

    async fn prompt(
        &self,
        text: String,
        steers: bool,
        images: Vec<(String, Image)>,
    ) -> Result<(), String> {
        // No run of a goal overtakes it from here on.
        let _coming = self.coming.one();
        // Until the loop has it, no other prompt takes the files.
        #[cfg(unix)]
        let going = match &self.recorder {
            Some(recorder) => recorder.before(&self.session, false).await,
            None => None,
        };
        let (answer, answered) = oneshot::channel();
        let command = Command::Submit(text, steers, images, answer);
        let sent = match self.commands.send(command).await {
            // The loop answers every command that it took, so there is an answer.
            Ok(()) => answered.await.unwrap_or(Ok(())),
            Err(mpsc::error::SendError(Command::Submit(text, ..))) => Err(text),
            Err(_) => Ok(()),
        };
        #[cfg(unix)]
        if let (Some(recorder), Some(going), Err(_)) = (&self.recorder, going, &sent) {
            // No run follows.
            recorder.end_held(going);
        }
        sent
    }

    /// Takes back what waits in the queue.
    pub async fn unqueue(&self) {
        drop(self.commands.send(Command::Unqueue).await);
    }

    /// Runs a command of the user inside the sandbox. Gives it back if it cannot run now.
    pub async fn shell(&self, command: String) -> Result<(), String> {
        let (answer, answered) = oneshot::channel();
        match self.commands.send(Command::Shell(command, answer)).await {
            // The loop answers every command that it took, so there is an answer.
            Ok(()) => answered.await.unwrap_or(Ok(())),
            Err(mpsc::error::SendError(Command::Shell(command, _))) => Err(command),
            Err(_) => Ok(()),
        }
    }

    /// Answers the question of the model that has this id, or passes it over.
    pub async fn reply(&self, id: String, answer: Option<String>) {
        drop(self.commands.send(Command::Reply(id, answer)).await);
    }

    /// What waits for the user to approve it. A UI attaches to this, beside
    /// [`session`](Self::session).
    pub fn approvals(&self) -> &Approvals {
        &self.approvals
    }

    /// Tells the harness something else than a prompt, if [`Session::takes`] it.
    pub async fn order(&self, order: Order) {
        drop(self.commands.send(Command::Order(order)).await);
    }

    /// Returns when it is decided which model the last choice before this has led to.
    #[cfg(unix)]
    async fn decided(&self) {
        let (answer, answered) = oneshot::channel();
        drop(self.commands.send(Command::Decided(answer)).await);
        // A session that is over answers nothing, and decides nothing any more.
        drop(answered.await);
    }

    /// Stops the run, everything queued and what waits for an approval. While the session is idle it stops what earlier runs
    /// left running, a server for example, so a UI should not send it by accident then. pi that
    /// does not confirm it in time is ended.
    pub async fn abort(&self) {
        let run = self.session.borrow().run();
        self.abort_run(run).await;
    }

    /// The same for a UI that has seen the session at this [`Session::run`]. It does nothing if
    /// that run is over and none goes on: the run may end while the abort is on its way.
    pub(crate) async fn abort_run(&self, run: u64) {
        // Over already is as good as aborted.
        drop(self.commands.send(Command::Abort(run)).await);
    }

    /// Ends the session, whatever goes on inside. The task that [`open`] returned ends when
    /// nothing is left.
    pub async fn end(&self) {
        drop(self.commands.send(Command::End).await);
    }
}

/// Counts the prompts of the user that the loop does not have yet.
#[derive(Debug, Clone)]
struct Coming(Arc<watch::Sender<usize>>);

struct OneComes(Coming);

impl Coming {
    fn one(&self) -> OneComes {
        self.0.send_modify(|count| *count += 1);
        OneComes(self.clone())
    }
}

impl Drop for OneComes {
    fn drop(&mut self) {
        let Self(Coming(count)) = self;
        count.send_modify(|count| *count -= 1);
    }
}

#[cfg(unix)]
type Held = points::Held;
#[cfg(not(unix))]
type Held = ();

/// Why the loop is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    /// Someone asked for it, or nobody is left who could.
    Asked,
    /// pi closed its stdout.
    HarnessGone,
    /// pi did not confirm an abort in time.
    IgnoredAbort,
    /// pi does not read what it is told. Waiting for it would stop the reading, and then both
    /// sides wait for ever.
    DoesNotRead,
    /// The proxy takes no more connections, so pi can reach neither the model nor anything else.
    WayOutLost,
    /// What watches the sandbox did not answer when pi came to rest, so nobody knows what a
    /// stopped run left behind.
    Unwatched,
}

/// What came of bringing commits out.
type Commits = Result<Vec<Brought>, NotBrought>;

const OVER: &str = "이 세션에서는 더 승인할 수 없습니다. 계속하려면 세션을 끝내고 다시 여세요.";

/// What the loop waits for.
enum Next {
    Command(Option<Command>),
    Commits(Commits),
    Unasked(Unasked),
    Costs(CostNews),
    News(Option<Vec<String>>),
    Records(Option<Records>),
    /// Why the user cannot have the model that they chose.
    NotOpened(String),
    /// The same for the web search.
    NotSearching(String),
    /// The same for the images.
    NotPicturing(String),
    /// The files are taken, or not in time, and the next run for the goal can begin.
    GoalReady(Option<Held>),
    /// A server whose tools pi has asked for before the user signed in at it.
    Late(String),
}

/// Reads the key that an order of the user needs, and then gives the order again.
type Opening = Pin<Box<dyn Future<Output = Next> + Send>>;

struct Loop {
    approvals: Approvals,
    costs: Option<Costs>,
    /// Lines about requests that came before the prompt that they belong below, and until when they
    /// wait for it.
    early: Option<(Instant, Vec<String>)>,
    /// The model that the session began with, and those that the user has chosen since. What pi
    /// says of its model may come from code inside.
    chosen: BTreeSet<String>,
    /// The last of them. The conversation goes to its maker and to no other.
    model: Option<String>,
    /// The choice that waits for its key. The next choice takes its place.
    opening: Option<Opening>,
    /// The same for the switch of the web search.
    opening_search: Option<Opening>,
    /// The same for that of the images.
    opening_images: Option<Opening>,
    /// Takes the files before the next run for the goal.
    readying: Option<Opening>,
    /// The prompts that go before that run.
    coming: watch::Receiver<usize>,
    /// The side questions, which the session knows nothing of.
    side: Side,
    /// Who waits until that is decided.
    undecided: Vec<oneshot::Sender<()>>,
    /// The UIs in other processes. `None` for a session that only its [`Handle`]s use.
    served: Option<Served>,
    session: watch::Sender<Session>,
    commands: mpsc::Receiver<Command>,
    records: mpsc::Receiver<Records>,
    to_harness: mpsc::Sender<Vec<u8>>,
    /// What makes a word of ours one for the extension, if hooks run in this session.
    hooks: Option<String>,
    /// What the last abort ends.
    aborted: Settle,
    /// Set when pi has come to rest, until the sandbox has settled.
    rested: Option<Settle>,
    /// Brings commits out since the last time that pi came to rest.
    bringing: Option<JoinHandle<Commits>>,
    /// What came of the same before a push.
    before_push: mpsc::Receiver<Commits>,
    #[cfg(unix)]
    recorder: Option<points::Recorder>,
    /// What it has to tell the user.
    told: mpsc::Receiver<Vec<String>>,
    /// The MCP calls that go out without a question, once their line is in the conversation.
    unasked: mpsc::Receiver<Unasked>,
    /// Why that failed the last time. Said once, not after every turn.
    not_brought: Option<NotBrought>,
    /// Go with the prompt that the next step sends.
    images: Vec<Image>,
    /// Every image that the model still has, also from earlier runs of the session.
    sent: Vec<attached::Sent>,
    /// Those of them whose message pi has not reported yet.
    unseen: Vec<String>,
    logged: usize,
}

/// Runs the session on a thread of its own, so that a flood from inside holds up nothing else. The
/// task returns when nothing of the session is left; [`Turn::Ended`] shows from then on. Call it
/// inside the runtime that the proxy lives on, and end the session before that runtime goes: a
/// runtime that is dropped waits for the end.
pub fn open(started: Started) -> (Handle, JoinHandle<Ended>) {
    begin(started, Session::default(), |_| None)
}

/// The same for a conversation that goes on, and for UIs in other processes.
fn begin(
    mut started: Started,
    session: Session,
    served: impl FnOnce(Handle) -> Option<Served>,
) -> (Handle, JoinHandle<Ended>) {
    let (commands_in, commands) = mpsc::channel(8);
    let (records_in, records) = mpsc::channel(WAITING_READS);
    let (to_harness, writes) = mpsc::channel(WAITING_WRITES);
    // Once is enough for a conversation that goes on.
    let known = |line: &String| {
        let mut items = session.transcript().iter();
        items.any(|(_, item)| matches!(item, Item::Announcement(text) if text.as_str() == line))
    };
    let without_git = started.without_git().map(WithoutGit::to_string);
    let large_files = started.uses_lfs.then(|| LARGE_FILES.to_owned());
    let about_git = without_git.or(large_files).filter(|line| !known(line));
    // Each process compares with the one before it, so this is said once for a change.
    let changed = started.instructions().announcement();
    let no_memory = started.no_memory.clone().filter(|line| !known(line));
    let slow_end = started.slow_end().then(|| SLOW_END.to_owned());
    let slow_end = slow_end.filter(|line| !known(line));
    // At every start: what an earlier one said may have changed since.
    let no_hooks = started.hooks().at_start().map(str::to_owned);
    // As long as it is so.
    let no_model = started
        .model
        .as_ref()
        .err()
        .map(|why| format!("모델을 고르기 전에는 대화를 아무 데도 보내지 않습니다. {why}"));
    let (session, seen) = watch::channel(session);
    let (stderr_in, said) = oneshot::channel();
    if let Some(stdout) = started.stdout.take() {
        thread::spawn(move || read_records(stdout, &records_in));
    }
    if let Some(stdin) = started.stdin.take() {
        thread::spawn(move || write_lines(stdin, writes));
    }
    if let Some(stderr) = started.stderr.take() {
        // Nobody waits for it when the session was ended from outside.
        thread::spawn(move || drop(stderr_in.send(last_words(stderr))));
    }
    let none = started
        .without_git()
        .map_or_else(String::new, WithoutGit::to_string);
    // The queue is empty, so there is room. pi goes on with the last model of its own record, and in
    // a conversation that was cut that may be an earlier one than the user has chosen.
    let model = started.model.as_ref().ok().filter(|_| started.chosen);
    let model = model.map(|model| encode(&Effect::Order(Order::Model(model.clone()))));
    let questions = [
        Question::Models,
        Question::Uses,
        Question::Usage,
        Question::Commands,
    ];
    let questions = questions.map(|question| encode(&Effect::Ask(question)));
    let first = [model.unwrap_or_default(), questions.concat()].concat();
    drop(to_harness.try_send(first));
    let (tell, told) = mpsc::channel(1);
    #[cfg(unix)]
    let recorder = started.points().map(|points| {
        let session = seen.borrow();
        let mut items = session.transcript().iter();
        let knows = items.any(|(_, item)| matches!(item, Item::User(_)));
        points::Recorder::new(points, !knows, tell)
    });
    #[cfg(not(unix))]
    drop(tell);
    let (coming_in, coming) = watch::channel(0);
    let side = Side::default();
    let handle = Handle {
        approvals: started.approvals.clone(),
        commits: started.commits().ok_or(none),
        surroundings: started.surroundings(),
        files: started.files(),
        #[cfg(unix)]
        kept: None,
        #[cfg(unix)]
        team: None,
        #[cfg(unix)]
        recorder: recorder.clone(),
        notes: started.notes(),
        instructions: Arc::new(started.instructions().clone()),
        attachments: started.attachments(),
        terminal: started.terminal(),
        servers: started.servers(),
        browser: started.panel(),
        hooks: started.hooks(),
        commands: commands_in,
        coming: Coming(Arc::new(coming_in)),
        side: side.clone(),
        session: seen,
    };
    let mut running = Loop {
        approvals: started.approvals.clone(),
        costs: started.costs.take(),
        early: None,
        chosen: started.model.clone().into_iter().collect(),
        model: started.model.clone().ok(),
        opening: None,
        opening_search: None,
        opening_images: None,
        readying: None,
        coming,
        side,
        undecided: Vec::new(),
        // The other one is closed.
        before_push: std::mem::replace(&mut started.brought, mpsc::channel(1).1),
        #[cfg(unix)]
        recorder,
        told,
        unasked: std::mem::replace(&mut started.unasked, mpsc::channel(1).1),
        served: served(handle.clone()),
        session,
        commands,
        records,
        to_harness,
        hooks: started.hooks().secret().map(str::to_owned),
        aborted: Settle::New,
        rested: None,
        bringing: None,
        not_brought: None,
        logged: 0,
        images: Vec::new(),
        sent: Vec::new(),
        unseen: Vec::new(),
    };
    if let Some(served) = &running.served {
        running.sent = served.images();
    }
    running.show_costs();
    let damaged = running.session.borrow().cost().problem().map(str::to_owned);
    let earlier = started.earlier.iter().flat_map(Left::lines).chain(damaged);
    let cost = running.session.borrow().cost().clone();
    let model = running.chosen.first();
    let at_start = about_git
        .into_iter()
        .chain(changed)
        .chain(no_memory)
        .chain(slow_end)
        .chain(no_model)
        .chain(no_hooks)
        .chain(model.and_then(|model| cost.warning(model)));
    running.explain_all(at_start.chain(earlier));
    let runtime = tokio::runtime::Handle::current();
    let ended = spawn_blocking(move || runtime.block_on(running.run(started, said)));
    (handle, ended)
}

impl Loop {
    async fn run(mut self, started: Started, said: oneshot::Receiver<String>) -> Ended {
        let mut news = News::new(self.approvals.clone(), &self.session.borrow().clone()).await;
        // A session that goes on planning. pi has been told nothing yet.
        if self.session.borrow().plans() {
            self.plan(&started, true).await;
        }
        if self.session.borrow().cost().advice {
            self.advice(&started, true).await;
        }
        let reason = tokio::select! {
            biased;
            () = started.way_out_lost() => Reason::WayOutLost,
            reason = self.until_over(&started, &mut news) => reason,
        };
        self.explain_early();

        if let Some(served) = &mut self.served {
            served.close();
        }
        self.side.close();
        // The one end of a session. It blocks for as long as the killing takes.
        self.records.close();
        let ending = spawn_blocking(move || started.end());
        if self.bringing.is_some() {
            let commits = finished(&mut self.bringing).await;
            self.tell(commits);
        }
        let ended = ending.await;
        // A next run of a goal that waits for the files is not asked any more, so it would keep
        // its place before the recording below, and the session would never end.
        self.readying = None;
        // Of a run that the end has cut short, and of one that is not done with it yet. The user
        // need not wait for that, and a prompt that holds it up gets its answer only below.
        #[cfg(unix)]
        let recorder = self.recorder.clone();
        let recorded = tokio::spawn(async move {
            #[cfg(unix)]
            if let Some(recorder) = recorder {
                recorder.end(u64::MAX).await;
            }
        });
        while let Ok(commits) = self.before_push.try_recv() {
            self.tell(commits);
        }
        // Those that are there already.
        while let Ok(Some(lines)) = timeout(Duration::ZERO, news.next()).await {
            self.explain_all(lines);
        }
        // With what the last answer has cost.
        self.show_costs();
        let (ended, left) = ended.unwrap_or((Ended::SurvivorsPossible, Left::default()));
        self.explain_all(left.lines());
        match reason {
            Reason::Asked => {}
            Reason::HarnessGone => {
                // Whoever wrote to it is dead. A survivor could hold it open for ever.
                let said = timeout(Duration::from_secs(1), said).await;
                let said = said.ok().and_then(Result::ok).unwrap_or_default();
                self.explain("pi가 스스로 끝났습니다.".to_owned());
                if !said.is_empty() {
                    drop(self.step(Event::HarnessStderr(said)));
                }
            }
            Reason::IgnoredAbort => {
                self.explain("pi가 제때 멈추지 않아 세션을 끝냈습니다.".to_owned());
            }
            Reason::DoesNotRead => {
                self.explain("pi가 더는 입력을 받지 않아 세션을 끝냈습니다.".to_owned());
            }
            Reason::Unwatched => {
                self.explain(
                    "샌드박스를 지켜보는 프로세스가 응답하지 않아 세션을 끝냈습니다.".to_owned(),
                );
            }
            Reason::WayOutLost => {
                self.explain("샌드박스의 연결을 더 받을 수 없어 세션을 끝냈습니다.".to_owned());
            }
        }
        if ended == Ended::SurvivorsPossible {
            self.explain(
                "샌드박스 안에 아직 실행 중인 것이 있을 수 있습니다. 워크스페이스와 정책의 loopback \
                 포트에는 닿지만, 밖으로 나가는 길은 끊겼습니다."
                    .to_owned(),
            );
        }
        // Nobody is left to tell what follows from it.
        drop(self.step(Event::HarnessExited));
        // Prompts that were on their way go back to who wrote them.
        self.commands.close();
        while let Some(command) = self.commands.recv().await {
            if let Command::Submit(text, .., answer) | Command::Shell(text, answer) = command {
                drop(answer.send(Err(text)));
            }
        }
        match self.served.take() {
            Some(served) => {
                let session = self.session.borrow().clone();
                served.finish(session, recorded).await;
            }
            None => drop(recorded.await),
        }
        ended
    }

    /// Leaves a line of PieCrust's own in the transcript.
    fn explain(&mut self, text: String) {
        self.explain_all([text]);
    }

    /// The same for a line about a request. The proxy and pi's output are two ways out of the
    /// sandbox, so it may be here before the prompt that the request was for.
    fn explain_request(&mut self, line: String) {
        if self.session.borrow().is_unsure() {
            let wait = || (Instant::now() + PROMPT_PATIENCE, Vec::new());
            self.early.get_or_insert_with(wait).1.push(line);
        } else {
            self.explain(line);
        }
    }

    fn explain_early(&mut self) {
        let lines = self.early.take().map(|(_, lines)| lines);
        self.explain_all(lines.unwrap_or_default());
    }

    /// The same for several, in one message: a UI that is slow has room for few when the session
    /// ends.
    fn explain_all(&mut self, lines: impl IntoIterator<Item = String>) {
        let decoded: Vec<_> = lines
            .into_iter()
            .map(|line| Ok(Event::Announced(line)))
            .collect();
        if !decoded.is_empty() {
            drop(self.take(Records {
                decoded,
                large: false,
            }));
        }
    }

    /// Whether this line is the last thing in the conversation.
    fn said_last(&self, line: &str) -> bool {
        let session = self.session.borrow();
        let last = session.transcript().iter().next_back();
        let is_line =
            |item: &Item| matches!(item, Item::Announcement(text) if text.as_str() == line);
        last.is_some_and(|(_, item)| is_line(item))
    }

    /// Leaves a line about commits that came out, or did not.
    fn tell(&mut self, commits: Commits) {
        match commits {
            Ok(brought) => {
                self.not_brought = None;
                self.explain_all(brought.iter().map(Brought::to_string));
            }
            Err(why) if self.not_brought.as_ref() != Some(&why) => {
                self.explain(format!(
                    "이 세션의 새 커밋을 아직 저장소로 옮기지 못했습니다: {why}. turn이 끝날 \
                     때마다, 그리고 세션이 끝날 때 다시 옮깁니다."
                ));
                self.not_brought = Some(why);
            }
            Err(_) => {}
        }
    }

    async fn until_over(&mut self, started: &Started, news: &mut News) -> Reason {
        let surroundings = started.surroundings();
        // Set when the session begins to stop, and never moved while it does.
        let mut stopping = None;
        // Working through one large record can take seconds. A command that has waited for that goes
        // before the next one, or an end could wait for any number of them.
        let mut after_records = false;
        loop {
            // Before the next command, and also after a choice that has come to nothing.
            self.decide(started);
            self.further();
            let is_over = |(until, _): &(Instant, _)| *until <= Instant::now();
            if !self.session.borrow().is_unsure() || self.early.as_ref().is_some_and(is_over) {
                self.explain_early();
            }
            let turn = self.session.borrow().turn();
            stopping = match turn {
                Turn::Stopping => stopping.or_else(|| Some(Instant::now() + STOP_PATIENCE)),
                Turn::Idle | Turn::Waiting | Turn::Running | Turn::Ended => None,
            };
            let alone = || self.served.as_ref()?.alone_until(turn);
            let deadline = stopping.or_else(alone);
            // `timeout_at` looks at the clock only now and then while pi keeps the queue full.
            if deadline.is_some_and(|deadline| deadline <= Instant::now()) {
                match turn {
                    Turn::Stopping => return Reason::IgnoredAbort,
                    Turn::Idle | Turn::Ended => return Reason::Asked,
                    Turn::Waiting | Turn::Running => {
                        self.explain("화면 없이 너무 오래 실행되어 작업을 멈췄습니다.".to_owned());
                        let told = self.abort().await;
                        if self.to_harness.try_send(told).is_err() {
                            return Reason::DoesNotRead;
                        }
                        continue;
                    }
                }
            }
            let asks_again = self.asks_again();
            let Self {
                served,
                session,
                commands,
                records,
                bringing,
                before_push,
                told: point_news,
                unasked,
                costs,
                early,
                opening,
                opening_search,
                opening_images,
                readying,
                coming,
                ..
            } = self;
            let waited_enough = async {
                match early {
                    Some((until, _)) => sleep_until(*until).await,
                    None => pending().await,
                }
            };
            let came_or_left = async {
                match served {
                    Some(served) => served.change(session).await,
                    None => pending().await,
                }
            };
            let waiting = if after_records {
                commands.try_recv().ok()
            } else {
                None
            };
            let next = async {
                if let Some(command) = waiting {
                    return Some(Next::Command(Some(command)));
                }
                tokio::select! {
                    // First, so that no flood keeps a UI out. A UI comes once and leaves once.
                    biased;
                    () = came_or_left => None,
                    () = waited_enough => None,
                    // No order: neither a flood from inside nor one from a UI may hold up the
                    // other.
                    next = async {
                        tokio::select! {
                            command = commands.recv() => Next::Command(command),
                            records = records.recv() => Next::Records(records),
                            commits = finished(bringing) => Next::Commits(commits),
                            Some(commits) = before_push.recv() => Next::Commits(commits),
                            Some(call) = unasked.recv() => Next::Unasked(call),
                            news = told(costs) => Next::Costs(news),
                            lines = news.next() => Next::News(lines),
                            Some(lines) = point_news.recv() => Next::News(Some(lines)),
                            chosen = opened(opening) => chosen,
                            switched = opened(opening_search) => switched,
                            switched = opened(opening_images) => switched,
                            ready = opened(readying) => ready,
                            name = surroundings.sign_ins().late(), if asks_again => {
                                Next::Late(name.to_string())
                            }
                        }
                    } => Some(next),
                    // One less may be the last that a goal waited for.
                    Ok(()) = coming.changed() => None,
                }
            };
            let next = match deadline {
                Some(deadline) => timeout_at(deadline, next).await.ok().flatten(),
                None => next.await,
            };
            // A UI came or left, or it is time for something: all of that is looked at above.
            let Some(next) = next else {
                continue;
            };
            after_records = matches!(next, Next::Records(_));
            let told = match next {
                Next::Command(None | Some(Command::End)) => return Reason::Asked,
                Next::Records(None) => return Reason::HarnessGone,
                Next::Commits(commits) => {
                    self.tell(commits);
                    continue;
                }
                Next::Unasked(Unasked { line, kept }) => {
                    self.explain(line);
                    // Whoever waits for it may be gone.
                    kept.send(()).ok();
                    continue;
                }
                Next::Costs(news) => {
                    match news {
                        CostNews::Changed => self.show_costs(),
                        CostNews::Line(line) => self.explain_request(line),
                        CostNews::Asked(model) if !self.chosen.contains(&model) => {
                            self.explain_request(not_chosen(&model));
                        }
                        CostNews::Asked(_) => {}
                    }
                    continue;
                }
                Next::News(lines) => {
                    self.explain_all(lines.unwrap_or_else(|| vec![OVER.to_owned()]));
                    continue;
                }
                // The conversation stays with the model that it had.
                Next::NotOpened(why) => {
                    self.explain(why);
                    continue;
                }
                Next::NotSearching(why) => {
                    self.search(started, None);
                    self.explain(format!("웹 검색을 켜지 못했습니다. {why}"));
                    continue;
                }
                Next::NotPicturing(why) => {
                    self.picture(started, None);
                    self.explain(format!("이미지 만들기를 켜지 못했습니다. {why}"));
                    continue;
                }
                Next::GoalReady(held) => {
                    self.show_costs();
                    let runs = self.session.borrow().goal_next() == Some(goal::Next::Run);
                    if runs && self.is_clear() && self.is_watched() {
                        // The files stay taken until the run has begun.
                        let _taken = held;
                        self.step(Event::GoalNext)
                    } else {
                        #[cfg(unix)]
                        if let (Some(recorder), Some(held)) = (&self.recorder, held) {
                            recorder.unused(held);
                        }
                        continue;
                    }
                }
                Next::Late(server) => reconnect(&server),
                Next::Command(Some(Command::Abort(run))) => {
                    // A command of the user is no run: stopping it leaves what runs have left.
                    let (now, compacts, goes) = {
                        let session = self.session.borrow();
                        let compacts = session.status().compacting.is_some();
                        let goes = session.goal().is_some_and(goal::Goal::goes);
                        (session.run(), compacts || session.shell_runs(), goes)
                    };
                    match turn {
                        // Whichever run of the goal the user has seen, no other may follow.
                        Turn::Idle if goes => self.aborted = Settle::New,
                        // The run that it was for has ended by itself.
                        Turn::Idle if run != now => continue,
                        // The user means that and not what an earlier run left.
                        Turn::Idle if compacts => self.aborted = Settle::New,
                        Turn::Idle => self.aborted = Settle::All,
                        Turn::Waiting | Turn::Running => self.aborted = Settle::New,
                        Turn::Stopping | Turn::Ended => {}
                    }
                    self.abort().await
                }
                // What only takes something back is never refused for want of room, and it cannot
                // fill the queue: it means something that is there, and does so once.
                Next::Command(Some(Command::Unqueue)) => {
                    if self.session.borrow().queue().waiting().next().is_none() {
                        continue;
                    }
                    self.step(Event::Unqueue)
                }
                Next::Command(Some(Command::Shell(command, answer))) => {
                    let takes = self.has_room() && self.session.borrow().takes_shell();
                    if !takes {
                        drop(answer.send(Err(command)));
                        continue;
                    }
                    drop(answer.send(Ok(())));
                    self.step(Event::Shell(command))
                }
                #[cfg(unix)]
                Next::Command(Some(Command::Decided(answer))) => {
                    self.undecided.push(answer);
                    continue;
                }
                Next::Command(Some(Command::Aside(ask, answer))) => {
                    let puts = matches!(ask, AsideAsk::Put { .. });
                    if puts && !self.has_room() {
                        drop(answer.send(Err(NO_ROOM.to_owned())));
                        continue;
                    }
                    let asked = self.side.asked(&ask, &self.session.borrow());
                    if matches!(&asked, Ok(told) if !told.is_empty())
                        && let Some(costs) = &self.costs
                    {
                        if puts {
                            // Do not clear over/busy that a running goal still has to inspect.
                            if !self.session.borrow().goal().is_some_and(goal::Goal::goes) {
                                costs.asked_again();
                                self.show_costs();
                            }
                        } else {
                            costs.stopped_aside();
                        }
                    }
                    let (told, asked) = match asked {
                        Ok(told) => (told, Ok(())),
                        Err(why) => (Vec::new(), Err(why)),
                    };
                    drop(answer.send(asked));
                    told
                }
                Next::Command(Some(Command::Reply(id, answer))) => {
                    self.step(Event::Reply { id, answer })
                }
                Next::Command(Some(Command::Submit(text, steers, images, answer))) => {
                    // The stop of a job takes something back too. No more of them wait than of all
                    // prompts.
                    let fits = text.starts_with(STOP_JOB) || self.has_room();
                    let mut takes = fits && self.session.borrow().takes_prompts();
                    if takes && attached::full(&self.sent, &images) {
                        takes = false;
                        self.explain_all([attached::FULL.to_owned()]);
                    }
                    if takes {
                        self.approvals.prompted().await;
                    }
                    if let Some(costs) = self.costs.as_ref().filter(|_| takes) {
                        costs.asked_again();
                        // Before the prompt shows, so that nobody takes the old state for its own.
                        self.show_costs();
                    }
                    let (told, answered) = if takes {
                        if !images.is_empty() {
                            // A command of pi may write the message anew, without the list.
                            if !text.starts_with('/') {
                                let paths = images.iter().map(|(path, _)| path.clone());
                                self.unseen.extend(paths);
                            }
                            let sizes = images.iter();
                            let sizes = sizes.map(|(path, image)| (path.clone(), image.data.len()));
                            self.sent.extend(sizes);
                            self.keep_sent();
                        }
                        self.images = images.into_iter().map(|(_, image)| image).collect();
                        let event = if steers {
                            Event::Steer(text)
                        } else {
                            Event::Submit(text)
                        };
                        (self.step(event), Ok(()))
                    } else {
                        (Vec::new(), Err(text))
                    };
                    drop(answer.send(answered));
                    told
                }
                Next::Command(Some(Command::Order(order))) => {
                    if !self.session.borrow().takes(&order) {
                        if matches!(order, Order::Goal { .. }) {
                            self.explain(NO_GOAL.to_owned());
                        }
                        continue;
                    }
                    // One act of the user, like a prompt. The runs that follow from it are none.
                    if matches!(order, Order::Goal { .. }) {
                        self.approvals.prompted().await;
                    }
                    // pi is told nothing of the others, so they hold whether it reads or not: the
                    // plan mode, for example, and a lower limit.
                    let tells =
                        matches!(order, Order::Model(_) | Order::Effort(_) | Order::Compact);
                    if tells && !self.has_room() {
                        // Once until something else is said: each press of a key comes here.
                        if !self.said_last(NO_ROOM) {
                            self.explain(NO_ROOM.to_owned());
                        }
                        continue;
                    }
                    // Only here is a maker opened and the search turned on: a choice of the
                    // user's comes this way, and nothing that pi says does.
                    if let Order::Model(model) = &order {
                        let opens = started.opening(model);
                        self.opening = opens.map(|opens| then(opens, &order, Next::NotOpened));
                        if self.opening.is_some() {
                            continue;
                        }
                    }
                    // Before pi and any screen hear of it: pi may take it late or not at all, and
                    // the next process and a branch go on with what is written.
                    if let Order::Model(model) = &order {
                        let written = self.served.as_mut().map(|served| served.choose(model));
                        if let Some(Err(error)) = written {
                            self.explain(format!(
                                "고른 모델을 적어 두지 못해 바꾸지 않았습니다: {error}. 디스크에 \
                                 남은 공간을 확인하고 다시 고르세요."
                            ));
                            continue;
                        }
                        self.chosen.insert(model.clone());
                        let before = self.model.replace(model.clone());
                        self.decide(started);
                        let before = before.as_deref().and_then(makers::of);
                        let maker = makers::of(model);
                        if let Some(maker) = maker.filter(|_| maker != before) {
                            self.explain(goes_to(maker));
                        }
                        self.ask_again(started, maker);
                    }
                    if let Order::Search(by) = &order {
                        let by = by.as_deref().and_then(search::named);
                        let opens = by.and_then(|by| started.opening_search(by));
                        let opens = opens.map(|opens| then(opens, &order, Next::NotSearching));
                        self.opening_search = opens;
                        if let Some(by) = by.filter(|_| self.opening_search.is_some()) {
                            // Nothing leaves before the key is there. The user sees that it
                            // waits, and can turn it off again.
                            drop(self.step(Event::SearchAwaits(by.maker.name.to_owned())));
                        } else {
                            self.search(started, by);
                        }
                        continue;
                    }
                    // It stays as it is when the model changes: the user has chosen this company
                    // by its name.
                    if let Order::Images(by) = &order {
                        let by = by.as_deref().and_then(images::named);
                        let opens = by.and_then(|by| started.opening_images(by));
                        let opens = opens.map(|opens| then(opens, &order, Next::NotPicturing));
                        self.opening_images = opens;
                        if let Some(by) = by.filter(|_| self.opening_images.is_some()) {
                            // Nor to the company that it was before.
                            started.images(None);
                            drop(self.step(Event::ImagesAwait(by.maker.name.to_owned())));
                        } else {
                            self.picture(started, by);
                        }
                        continue;
                    }
                    // Before any screen says that it plans, and after all say that it does not.
                    if let Order::Plan(true) = order {
                        self.plan(started, true).await;
                    }
                    if let Order::Advice(on) = order {
                        self.advice(started, on).await;
                    }
                    if let Some(costs) = &self.costs {
                        costs.order(&order);
                    }
                    if matches!(order, Order::Limit(_) | Order::Model(_)) {
                        self.show_costs();
                        self.warn();
                    }
                    let told = self.step(Event::Ordered(order.clone()));
                    if let Order::Plan(false) = order {
                        self.plan(started, false).await;
                    }
                    told
                }
                Next::Records(Some(records)) => self.take(records),
            };
            if !told.is_empty() && self.to_harness.try_send(told).is_err() {
                return Reason::DoesNotRead;
            }
            // Before the next command is taken, so that nothing of a run that was asked for is hit.
            if let Some(ends) = self.rested.take() {
                if started.settle(ends).await.is_err() {
                    return Reason::Unwatched;
                }
                #[cfg(unix)]
                if let Some(recorder) = &self.recorder {
                    recorder.after(self.session.borrow().run());
                }
                // If the last time still goes on, the next one brings these too.
                if self.bringing.is_none()
                    && let Some(commits) = started.commits()
                {
                    self.bringing = Some(spawn_blocking(move || commits.bring_out()));
                }
            }
        }
    }

    /// The conversation goes to the maker of the model that the user has chosen last, whatever pi
    /// has made of it, and nowhere while the key for that is being read.
    fn decide(&mut self, started: &Started) {
        let decided = self.opening.is_none();
        started.choose(self.model.as_deref().filter(|_| decided));
        if decided {
            for waits in self.undecided.drain(..) {
                // Whoever waits for it may be gone.
                waits.send(()).ok();
            }
        }
    }

    /// Ends the goal of the user, or gets its next run ready, once nothing else goes first.
    fn further(&mut self) {
        let rests = {
            let session = self.session.borrow();
            session.turn() == Turn::Idle && session.goal().is_some_and(goal::Goal::goes)
        };
        if !rests || self.readying.is_some() || !self.is_clear() {
            return;
        }
        // Before anybody decides by them.
        self.show_costs();
        let next = self.session.borrow().goal_next();
        match next {
            // It tells pi nothing.
            Some(goal::Next::End(_)) => drop(self.step(Event::GoalNext)),
            Some(goal::Next::Run) if self.is_watched() => {
                #[cfg(unix)]
                let recorder = self.recorder.clone();
                #[cfg(unix)]
                let session = self.session.subscribe();
                #[cfg(unix)]
                let goes_on = session.borrow().goal().is_some_and(|goal| goal.runs() > 0);
                self.readying = Some(Box::pin(async move {
                    #[cfg(unix)]
                    let held = match recorder {
                        Some(recorder) => recorder.before(&session, goes_on).await,
                        None => None,
                    };
                    #[cfg(not(unix))]
                    let held = None;
                    Next::GoalReady(held)
                }));
            }
            Some(goal::Next::Run) | None => {}
        }
    }

    /// Whether the user has sent nothing that the loop does not have yet.
    fn is_clear(&mut self) -> bool {
        *self.coming.borrow_and_update() == 0 && self.commands.is_empty()
    }

    /// Whoever holds only a [`Handle`] watches.
    fn is_watched(&self) -> bool {
        self.served.as_ref().is_none_or(Served::watched)
    }

    /// So that a session that is opened again knows what its model already has.
    fn keep_sent(&self) {
        if let Some(served) = &self.served {
            served.keep_images(&self.sent);
        }
    }

    /// A UI that sends without end must not fill the queue: pi would look as if it did not read.
    /// Whoever asks says so to the user where there is none.
    fn has_room(&self) -> bool {
        self.to_harness.capacity() > WAITING_WRITES / 2
    }

    /// Whether pi may ask a server for its tools again: while it has nothing to do, so that they do
    /// not change under a run, and not while it plans. Without the command the words would go to
    /// the model.
    fn asks_again(&self) -> bool {
        let session = self.session.borrow();
        let (status, waits) = (session.status(), session.queue().waiting().next().is_some());
        let is_mcp = |command: &status::Command| {
            command.name.as_str() == "mcp" && command.origin == CommandOrigin::Harness
        };
        let rests = session.turn() == Turn::Idle && !session.shell_runs() && !waits;
        rests
            && status.compacting.is_none()
            && !session.plans()
            && status.commands.iter().any(is_mcp)
            && self.has_room()
    }

    /// Stops the run. Before the screen says so, nothing that waits for an approval can start.
    async fn abort(&mut self) -> Vec<u8> {
        if let Some(costs) = &self.costs {
            costs.stopped();
        }
        self.approvals.abort().await;
        self.step(Event::Abort)
    }

    async fn advice(&mut self, started: &Started, on: bool) {
        if let Err(error) = started.advice(on).await {
            self.explain(format!(
                "조언을 켜거나 끈 것을 에이전트에게 알리지 못했습니다: {error}. 비용 한도는 그대로 \
                 적용됩니다."
            ));
        }
    }

    async fn plan(&mut self, started: &Started, plans: bool) {
        if let Err(error) = started.plan(plans).await {
            self.explain(format!(
                "에이전트에게 계획 모드를 알리지 못했습니다: {error}. push, 새 호스트, 호스트 명령에는 \
                 그대로 적용됩니다."
            ));
        }
    }

    /// The screen says that it searches for as long as a search can leave.
    fn search(&mut self, started: &Started, by: Option<&'static By>) {
        if by.is_none() {
            started.search(None);
        }
        drop(self.step(Event::Searches(by.map(|by| by.maker.name.to_owned()))));
        if by.is_some() {
            started.search(by);
        }
    }

    /// The same for the images.
    fn picture(&mut self, started: &Started, by: Option<&'static images::By>) {
        if by.is_none() {
            started.images(None);
        }
        drop(self.step(Event::Images(by.map(|by| by.maker.name.to_owned()))));
        if by.is_some() {
            started.images(by);
        }
    }

    /// Turns the web search off if another company does it beside a conversation with this one. The
    /// user has not read that the words go there.
    fn ask_again(&mut self, started: &Started, maker: Option<&Maker>) {
        let next = {
            let session = self.session.borrow();
            let Some(on) = session.searches() else {
                return;
            };
            let next = search::by(session.status(), maker);
            if next.is_some_and(|next| next.maker.name == on.as_str()) {
                return;
            }
            next
        };
        // Nor does one that still waits for its key.
        self.opening_search = None;
        self.search(started, None);
        let next = next.map_or_else(String::new, |next| {
            format!(" 다시 켜면 {}에서 검색합니다.", next.maker.name)
        });
        self.explain(format!("모델의 제공사가 바뀌어 웹 검색을 껐습니다.{next}"));
    }

    /// Says it if the limit may stop each request to the model that is used from now on.
    fn warn(&mut self) {
        let model = self.model.as_deref();
        let warning = model.and_then(|model| self.session.borrow().cost().warning(model));
        if let Some(warning) = warning {
            self.explain(warning);
        }
    }

    /// Shows how the costs stand now, if that is something new.
    fn show_costs(&mut self) {
        if let Some(cost) = self.costs.as_mut().map(Costs::now)
            && cost != *self.session.borrow().cost()
        {
            drop(self.step(Event::Costs(cost)));
        }
    }

    /// Changes the state by one event. Returns the bytes that pi must be told.
    fn step(&mut self, event: Event) -> Vec<u8> {
        self.take(Records {
            decoded: vec![Ok(event)],
            large: false,
        })
    }

    /// The one place where the state changes.
    fn take(&mut self, records: Records) -> Vec<u8> {
        let mut told = Vec::new();
        let understood = |record: Result<Event, Rejected>| {
            let logged = &mut self.logged;
            record.map_err(|rejected| log(logged, &rejected)).ok()
        };
        let events = records.decoded.into_iter().filter_map(understood);
        // Before the state and every screen, which know nothing of a side question.
        let side = &self.side;
        let events = events.filter(|event| match event {
            Event::Reported(Report::Note { key, text }) if key == aside::KEY => {
                side.said(text.as_deref().unwrap_or_default());
                false
            }
            _ => true,
        });
        let events: Vec<Event> = events.collect();
        let compacted = |event: &Event| {
            matches!(
                event,
                Event::Reported(Report::Compacted(Compacted::Done { .. }))
            )
        };
        let compacted = events.iter().any(compacted);
        attached::seen(&mut self.unseen, &events);
        // Of the prompt in this very step, if one is.
        let images = std::mem::take(&mut self.images);
        let (aborted, rested) = (self.aborted, &mut self.rested);
        let hooks = self.hooks.as_deref();
        let mut change = |session: &mut Session, events: Vec<Event>| {
            for event in events {
                let (before, ran) = (session.turn(), session.shell_runs());
                for effect in step(session, event) {
                    if let Some(secret) = hooks {
                        told.extend(release_hooks(&effect, secret));
                    }
                    told.extend(encode_with(&effect, &images));
                }
                // Here, because the next event may say that pi runs again. A command of the
                // user may also have committed.
                let done = ran && !session.shell_runs();
                if (before != Turn::Idle || done) && session.turn() == Turn::Idle {
                    let ends = if before == Turn::Stopping {
                        aborted
                    } else {
                        Settle::Nothing
                    };
                    *rested = (*rested).max(Some(ends));
                }
            }
        };
        let state = &self.session;
        let mut change = |events| {
            if records.large {
                // Aside, because whoever looks at the session waits while it is changed in place.
                let mut session = state.borrow().clone();
                change(&mut session, events);
                drop(state.send_replace(session));
            } else {
                state.send_modify(|session| change(session, events));
            }
        };
        match &mut self.served {
            Some(served) => served.send(events, change),
            None => change(events),
        }
        if let Some(served) = &mut self.served {
            served.keep(&self.session.borrow(), self.model.as_deref());
        }
        let session = self.session.borrow();
        let rests = session.turn() == Turn::Idle && session.queue().waiting().next().is_none();
        drop(session);
        // What no message has named by now was refused or taken back: the model never got it, and
        // it must not count against what the model can still take.
        if rests && !self.unseen.is_empty() {
            self.sent.retain(|(path, _)| !self.unseen.contains(path));
            self.unseen.clear();
            self.keep_sent();
        }
        if compacted && !self.sent.is_empty() {
            let session = self.session.borrow();
            let transcript = session.transcript().iter().map(|(_, item)| item);
            attached::compacted(&mut self.sent, transcript);
            drop(session);
            self.keep_sent();
        }
        told
    }
}

/// pi confirms an abort while a hook still looks at a message, and runs it when the hook is done.
/// It has no signal for most hooks. So the extension hears of what lets go of messages, and
/// answers for those that a hook has. `features/hooks` reads these lines.
fn release_hooks(effect: &Effect, secret: &str) -> Vec<u8> {
    let word = match effect {
        Effect::SendAbort => "stop",
        Effect::SendUnqueue => "back",
        _ => return Vec::new(),
    };
    to_extension(&format!("/piecrust-hooks-{word} {secret}"))
}

/// Waits for the next thing to tell about the costs.
async fn told(costs: &mut Option<Costs>) -> CostNews {
    match costs {
        Some(costs) => costs.next().await,
        None => pending().await,
    }
}

/// Waits until the commits are out, and for ever if none are on their way.
async fn finished(bringing: &mut Option<JoinHandle<Commits>>) -> Commits {
    let Some(task) = bringing else {
        return std::future::pending().await;
    };
    let commits = task.await;
    *bringing = None;
    commits.unwrap_or_else(|error| Err(NotBrought::Failed(error.to_string())))
}

/// Does what an order of the user needs, and gives the order again if that went well.
fn then(
    needs: impl Future<Output = Result<(), Refusal>> + Send + 'static,
    order: &Order,
    failed: fn(String) -> Next,
) -> Opening {
    let order = order.clone();
    Box::pin(async move {
        match needs.await {
            Ok(()) => Next::Command(Some(Command::Order(order))),
            Err(refusal) => failed(refusal.to_string()),
        }
    })
}

fn goes_to(maker: &Maker) -> String {
    let name = maker.name;
    match maker.own {
        Some(_) => format!(
            "여기부터 직접 적은 서버 {name}의 모델입니다. 다음 요청부터 지금까지의 대화도 함께 그 \
             서버로 갑니다. {OWN}"
        ),
        None => format!(
            "여기부터 {name}의 모델입니다. 다음 요청부터 지금까지의 대화도 함께 그 회사로 갑니다."
        ),
    }
}

/// Waits until the key of a maker is read, and for ever if none is asked for.
async fn opened(opening: &mut Option<Opening>) -> Next {
    let Some(opens) = opening else {
        return pending().await;
    };
    let next = opens.await;
    *opening = None;
    next
}

/// Tells the log about a record that was skipped. Its text is safe to show: `Rejected` holds
/// nothing of the record but a short name, and writes that with escapes.
fn log(logged: &mut usize, rejected: &Rejected) {
    *logged += 1;
    let end = match *logged {
        ..LOGGED => "",
        LOGGED => ". No more of these are logged",
        _ => return,
    };
    // A log that cannot be written must not stop the session.
    drop(writeln!(io::stderr(), "skipped {rejected}{end}"));
}

/// Reads until the pipe ends or the session does.
fn read_records(mut stdout: ChildStdout, records: &mpsc::Sender<Records>) {
    let mut decoder = Decoder::default();
    let mut silent = piecrust_boundary::steps::step("pi to its first word");
    let mut buffer = vec![0; READ];
    let mut taken = 0_usize;
    while let Some(read) = read_some(&mut stdout, &mut buffer) {
        drop(silent.take());
        taken = taken.saturating_add(read.len());
        let decoded = decoder.feed(read);
        if decoded.is_empty() {
            continue;
        }
        let large = std::mem::take(&mut taken) > READ;
        if records.blocking_send(Records { decoded, large }).is_err() {
            return;
        }
    }
}

/// What the pipe has. `None` at its end, and when it is broken.
fn read_some<'a>(pipe: &mut impl Read, buffer: &'a mut [u8]) -> Option<&'a [u8]> {
    loop {
        match pipe.read(buffer) {
            Ok(0) => return None,
            Ok(read) => return buffer.get(..read),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// Writes until the session ends or pi closes its stdin. The loop notices the latter when the
/// queue is gone.
fn write_lines(mut stdin: ChildStdin, mut writes: mpsc::Receiver<Vec<u8>>) {
    while let Some(lines) = writes.blocking_recv() {
        if stdin.write_all(&lines).is_err() {
            return;
        }
    }
}

/// Reads stderr to its end and returns the last of it.
fn last_words(mut stderr: ChildStderr) -> String {
    let mut buffer = vec![0; SHOWN_STDERR];
    let mut last = Vec::new();
    while let Some(read) = read_some(&mut stderr, &mut buffer) {
        last.extend_from_slice(read);
        last.drain(..last.len().saturating_sub(SHOWN_STDERR));
    }
    String::from_utf8_lossy(&last).into_owned()
}
