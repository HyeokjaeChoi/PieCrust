//! `POST /mcp/<server>`: a remote MCP server, as the sandbox sees it.
//!
//! PieCrust itself is the server that pi speaks to. `initialize` has a constant answer,
//! `tools/list` is what the real server listed once in this session, and a `tools/call` waits here
//! as a [`HeldCall`](held::HeldCall). The client of the real server is [`upstream`], and nothing but
//! the name and the arguments of a call that was approved or allowed by name goes from one side to
//! the other.

pub(crate) mod held;
pub(crate) mod oauth;
pub(crate) mod upstream;

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::future::pending;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant, SystemTime};

use http_body_util::{BodyExt, Either, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use piecrust_policy::mcp::message::{self, Id, Inside, MAX_REQUEST, inside};
use piecrust_policy::mcp::{Address, Decision, Name, Remote, ToolName, Tools, decide};
use secrecy::SecretString;
use tokio::sync::{Semaphore, oneshot, watch};
use tokio::time::timeout;

use crate::{Answer, Question, Shared, refusal};
use held::HeldCall;
use oauth::{Account, Step};
use upstream::Speech;

/// The request target of a server is this and its name.
pub const PREFIX: &str = "/mcp/";

/// The user's token for the server at this address, `None` if there is none, or why it cannot be
/// read. It is sent to this address only.
///
/// Asked for once in a session and server, on a thread of its own: the system may put a question
/// before the user.
pub type McpToken = Arc<dyn Fn(&Address) -> Result<Option<SecretString>, String> + Send + Sync>;

/// A remote server for the length of a session.
pub(crate) struct Server {
    name: Name,
    remote: Remote,
    /// What the server listed, once somebody has asked for it.
    opened: Mutex<Option<watch::Receiver<Option<Opened>>>>,
    /// If the user signs in at it.
    account: Option<Account>,
    /// The value of the header, or that there is none, once it was looked for.
    authorization: OnceLock<Option<HeaderValue>>,
    speech: Mutex<Speech>,
    known: Mutex<Known>,
    waiting: Mutex<Waiting>,
    allowed: Arc<Semaphore>,
}

#[derive(Default)]
struct Waiting {
    /// The calls that somebody in the sandbox waits for. To drop a sender ends the waiting.
    calls: Vec<(Id, oneshot::Sender<()>)>,
    /// Cancellations of calls that have not come, and when they came. pi sends each message over a
    /// connection of its own, so one can be ahead of its call.
    early: VecDeque<(Id, Instant)>,
}

/// Cancellations of a server that are kept at most.
const MOST_EARLY: usize = 64;

/// The tools of the server in this session. An error is for the model.
type Opened = Result<Arc<Tools>, String>;

/// What the session has seen of a server.
#[derive(Debug, Clone)]
pub struct Known {
    pub state: State,
    pub token: Token,
    pub tools: Arc<Tools>,
    /// How many calls of each tool went out without a question.
    pub unasked: BTreeMap<ToolName, u64>,
    /// The sign-in that the user has started.
    pub step: Option<Step>,
    /// What came of the last sign-in or sign-out, if it is not what the user wanted. Safe to draw.
    pub said: Option<String>,
    /// The user has signed in after pi had asked for the tools in vain, and it has not asked again.
    pub tools_come_later: bool,
    /// The same, until [`Servers::late`] has told it.
    late: bool,
}

/// How the last contact went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    NotCalled,
    Works(SystemTime),
    TokenRefused(SystemTime),
    /// The text is for the user, and safe to draw.
    Failed(String, SystemTime),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    NotUsed,
    NotRead,
    Missing,
    Stored,
    SignedOut,
    SignedIn {
        /// The login server, as it calls itself.
        at: String,
        scope: String,
        /// Whether the credential store has it. If not, it ends with the session.
        kept: bool,
        /// What the server has asked for beyond it.
        missing: Option<String>,
    },
}

/// The remote servers of the session.
pub(crate) type Remotes = Arc<BTreeMap<Name, Arc<Server>>>;

/// The remote servers of the session, for its owner. What is known of them goes on as the proxy
/// does.
#[derive(Clone)]
pub struct Servers {
    all: Remotes,
    shared: Weak<Shared>,
}

impl fmt::Debug for Servers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.all.keys()).finish()
    }
}

pub(crate) fn remotes(remote: Vec<(Name, Remote)>, allowed_at_once: usize) -> Remotes {
    let server = |(name, remote): (Name, Remote)| {
        let token = if remote.token || remote.oauth.is_some() {
            Token::NotRead
        } else {
            Token::NotUsed
        };
        let server = Server {
            name: name.clone(),
            account: remote.oauth.clone().map(Account::new),
            remote,
            opened: Mutex::default(),
            authorization: OnceLock::new(),
            speech: Mutex::default(),
            known: Mutex::new(Known {
                state: State::NotCalled,
                token,
                tools: Arc::default(),
                unasked: BTreeMap::new(),
                step: None,
                said: None,
                tools_come_later: false,
                late: false,
            }),
            waiting: Mutex::default(),
            allowed: Arc::new(Semaphore::new(allowed_at_once)),
        };
        (name, Arc::new(server))
    };
    Arc::new(remote.into_iter().map(server).collect())
}

impl Servers {
    pub(crate) fn new(shared: &Arc<Shared>) -> Self {
        Self {
            all: Arc::clone(&shared.mcp),
            shared: Arc::downgrade(shared),
        }
    }

    /// What is known of the server with this name.
    pub fn known(&self, name: &Name) -> Option<Known> {
        self.all.get(name).map(|server| server.known().clone())
    }

    /// One that the user signs in at, as long as the session goes on.
    fn with_account(&self, name: &str) -> Option<(Arc<Shared>, Arc<Server>)> {
        let server = self.all.get(name)?;
        server.account.as_ref()?;
        Some((self.shared.upgrade()?, Arc::clone(server)))
    }

    /// Begins to sign in at the server with this name, and returns at once. **Only the user may
    /// cause this.** A second time it changes nothing as long as the first goes on.
    pub fn sign_in(&self, name: &str) {
        if let Some((shared, server)) = self.with_account(name) {
            shared.desk.sign_in(&shared, &server);
        }
    }

    /// Forgets the sign-in at the server with this name. **Only the user may cause this.** It
    /// returns when that is done, and a second time does nothing.
    pub async fn sign_out(&self, name: &str) {
        if let Some((shared, server)) = self.with_account(name) {
            oauth::sign_out(&shared, &server).await;
        }
    }

    /// Waits for a server that the user has signed in at after its tools had been asked for in
    /// vain, and tells each such sign-in once. Nothing inside can cause it.
    pub async fn late(&self) -> Name {
        // Before the first look, so that nothing falls between.
        let changes = self.shared.upgrade();
        let mut changes = changes.map(|shared| shared.desk.changes());
        loop {
            let late = |server: &&Arc<Server>| std::mem::take(&mut server.known().late);
            if let Some(server) = self.all.values().find(late) {
                return server.name.clone();
            }
            let Some(now) = &mut changes else {
                // The proxy is gone.
                return pending().await;
            };
            if now.changed().await.is_err() {
                return pending().await;
            }
        }
    }

    /// Another number whenever a sign-in has gone on.
    pub fn version(&self) -> u64 {
        let shared = self.shared.upgrade();
        shared.map_or(0, |shared| shared.desk.version())
    }

    /// Waits until a sign-in that is under way has gone on since `version`.
    pub async fn follow(&self, version: u64) {
        if let Some(shared) = self.shared.upgrade() {
            let mut proxy = shared.proxy.clone();
            tokio::select! {
                () = shared.desk.follow(&shared, version) => {}
                _ = proxy.changed() => {}
            }
        }
    }
}

/// After a panic the values are still whole: each write is one assignment.
fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Server {
    fn known(&self) -> MutexGuard<'_, Known> {
        lock(&self.known)
    }

    fn works(&self) {
        self.known().state = State::Works(SystemTime::now());
    }

    fn refused_token(&self) {
        self.known().state = State::TokenRefused(SystemTime::now());
    }

    fn failed(&self, why: &str) {
        self.known().state = State::Failed(why.to_owned(), SystemTime::now());
    }

    /// Returns once it is known which tools the server has. The first caller has it asked, and
    /// everybody gets that one answer for the whole session, whatever it is. If each asked, code in
    /// the sandbox could send the server a request with the user's token as often as it likes.
    async fn open(self: &Arc<Self>, shared: &Arc<Shared>) -> Opened {
        let mut opened = lock(&self.opened)
            .get_or_insert_with(|| {
                let (tell, told) = watch::channel(None);
                let (server, shared) = (Arc::clone(self), Arc::clone(shared));
                // A client that leaves meanwhile does not take the answer along.
                tokio::spawn(async move {
                    let mut proxy = shared.proxy.clone();
                    let tools = tokio::select! {
                        tools = upstream::list(&shared, &server) => tools.map(Arc::new),
                        // The proxy is gone, and the token goes nowhere any more.
                        _ = proxy.changed() => return,
                    };
                    if let Ok(tools) = &tools {
                        let mut known = server.known();
                        known.tools = Arc::clone(tools);
                        known.tools_come_later = false;
                    }
                    tell.send_replace(Some(tools));
                });
                told
            })
            .clone();
        match opened.wait_for(Option::is_some).await.as_deref() {
            Ok(Some(opened)) => opened.clone(),
            Ok(None) | Err(_) => Err("the server could not be asked".to_owned()),
        }
    }

    /// The user has just signed in. If the tools were asked for in vain, they may be asked for
    /// again: that is once for each press of the user, and not as often as the sandbox likes.
    fn signed_in(&self, token: Token) {
        let mut opened = lock(&self.opened);
        let in_vain = opened
            .as_ref()
            .is_some_and(|opened| matches!(&*opened.borrow(), Some(Err(_))));
        if in_vain {
            *opened = None;
        }
        drop(opened);
        lock(&self.speech).forget_session();
        let mut known = self.known();
        known.token = token;
        known.state = State::NotCalled;
        known.tools_come_later |= in_vain;
        known.late |= in_vain;
    }

    /// Ends the waiting for every call with this ID, as if its client had left. A call that is on
    /// its way goes on. Without such a call it counts for the next one, if that comes soon.
    fn cancel(&self, id: Id) {
        let mut waiting = lock(&self.waiting);
        let before = waiting.calls.len();
        waiting.calls.retain(|(of, _)| *of != id);
        if waiting.calls.len() == before {
            if waiting.early.len() == MOST_EARLY {
                waiting.early.pop_front();
            }
            waiting.early.push_back((id, Instant::now()));
        }
    }

    /// A client begins, and numbers its requests from 1 again: what the one before it cancelled
    /// says nothing of these.
    fn begins(&self) {
        lock(&self.waiting).early.clear();
    }

    /// Resolves when the call is cancelled: at once if that came within `early` before it.
    fn waits(&self, id: Id, early: Duration) -> oneshot::Receiver<()> {
        let (end, ended) = oneshot::channel();
        let mut waiting = lock(&self.waiting);
        waiting.calls.retain(|(_, end)| !end.is_closed());
        waiting.early.retain(|(_, came)| came.elapsed() < early);
        let before = waiting.early.len();
        waiting.early.retain(|(of, _)| *of != id);
        if waiting.early.len() == before {
            waiting.calls.push((id, end));
        }
        ended
    }
}

pub(crate) async fn serve(
    shared: &Arc<Shared>,
    request: Request<Incoming>,
) -> Result<Answer, Answer> {
    let target = request.uri().path_and_query();
    let name = target.and_then(|target| target.as_str().strip_prefix(PREFIX));
    let server = name.and_then(|name| shared.mcp.get(name)).cloned();
    let server = server.ok_or_else(|| {
        let message = "PieCrust knows no MCP server with this name";
        refusal(StatusCode::NOT_FOUND, message)
    })?;
    // A GET would wait for messages of the server, and PieCrust passes on none.
    if request.method() != Method::POST {
        let message = "PieCrust refused this request: MCP comes as POST";
        return Err(refusal(StatusCode::METHOD_NOT_ALLOWED, message));
    }
    // One byte more, so that the policy sees that it is too long.
    let body = Limited::new(request.into_body(), MAX_REQUEST + 1).collect();
    let body = timeout(shared.limits.body_time, body).await;
    let body = body.map_err(|_| {
        let message = "PieCrust did not get the whole request in time";
        refusal(StatusCode::REQUEST_TIMEOUT, message)
    })?;
    let body = body.map_err(|_| {
        let message = "PieCrust refused this request: it is too long";
        refusal(StatusCode::PAYLOAD_TOO_LARGE, message)
    })?;
    let body = body.to_bytes();
    // No text is no JSON either.
    let read = inside(std::str::from_utf8(&body).unwrap_or_default());
    Ok(match read {
        Err(error) => json(error),
        Ok(Inside::Initialize(id, revision)) => {
            server.begins();
            json(id.initialized(revision))
        }
        Ok(Inside::Ping(id)) => json(id.pong()),
        Ok(Inside::Notification) => accepted(),
        Ok(Inside::Cancelled(id)) => {
            server.cancel(id);
            accepted()
        }
        Ok(Inside::ListTools(id)) => json(match server.open(shared).await {
            Ok(tools) => id.tools(&tools),
            Err(reason) => id.failed(&reason),
        }),
        Ok(Inside::Call(id, params)) => {
            // Before anything waits, so that a cancellation of it finds it.
            let cancelled = server.waits(id.clone(), shared.limits.mcp_early);
            let opened = server.open(shared).await;
            let decided = opened.and_then(|tools| {
                let decided = decide(&server.name, &server.remote, &tools, params);
                decided.map_err(|refused| refused.to_string())
            });
            match decided {
                Err(reason) => json(id.called(&not_sent(&reason))),
                Ok(Decision::Ask(call)) => {
                    let held = HeldCall::new(shared, &server, call, &shared.mcp_asked);
                    held::answer(shared, id, held, cancelled, Question::Mcp)
                }
                Ok(Decision::Allowed(call)) => {
                    let held = HeldCall::new(shared, &server, call, &server.allowed);
                    held::answer(shared, id, held, cancelled, Question::AllowedMcp)
                }
            }
        }
    })
}

/// The result of a call that never went out.
fn not_sent(reason: &str) -> String {
    message::refusal(&format!("PieCrust did not send the call: {reason}."))
}

fn json(body: String) -> Answer {
    let mut answer = Response::new(Either::Left(Full::new(Bytes::from(body))));
    let kind = HeaderValue::from_static("application/json");
    answer.headers_mut().insert(CONTENT_TYPE, kind);
    answer
}

fn accepted() -> Answer {
    let mut answer = Response::new(Either::Left(Full::default()));
    *answer.status_mut() = StatusCode::ACCEPTED;
    answer
}
