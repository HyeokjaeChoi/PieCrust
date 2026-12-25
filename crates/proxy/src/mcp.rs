//! `POST /mcp/<server>`: a remote MCP server, as the sandbox sees it.
//!
//! PieCrust itself is the server that pi speaks to. `initialize` has a constant answer,
//! `tools/list` is what the real server listed once in this session, and a `tools/call` waits here
//! as a [`HeldCall`](held::HeldCall). The client of the real server is [`upstream`], and nothing but
//! the name and the arguments of a call that was approved or allowed by name goes from one side to
//! the other.

pub(crate) mod held;
pub(crate) mod upstream;

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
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
    opened: OnceLock<watch::Receiver<Option<Opened>>>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    NotUsed,
    NotRead,
    Missing,
    Stored,
}

/// The remote servers of the session. It goes on as the proxy does.
#[derive(Clone)]
pub struct Servers(Arc<BTreeMap<Name, Arc<Server>>>);

impl fmt::Debug for Servers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}

impl Servers {
    pub(crate) fn new(remote: Vec<(Name, Remote)>, allowed_at_once: usize) -> Self {
        let server = |(name, remote): (Name, Remote)| {
            let token = if remote.token {
                Token::NotRead
            } else {
                Token::NotUsed
            };
            let server = Server {
                name: name.clone(),
                remote,
                opened: OnceLock::new(),
                authorization: OnceLock::new(),
                speech: Mutex::default(),
                known: Mutex::new(Known {
                    state: State::NotCalled,
                    token,
                    tools: Arc::default(),
                    unasked: BTreeMap::new(),
                }),
                waiting: Mutex::default(),
                allowed: Arc::new(Semaphore::new(allowed_at_once)),
            };
            (name, Arc::new(server))
        };
        Self(Arc::new(remote.into_iter().map(server).collect()))
    }

    /// What is known of the server with this name.
    pub fn known(&self, name: &Name) -> Option<Known> {
        self.0.get(name).map(|server| server.known().clone())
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
        let opened = self.opened.get_or_init(|| {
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
                    server.known().tools = Arc::clone(tools);
                }
                tell.send_replace(Some(tools));
            });
            told
        });
        let mut opened = opened.clone();
        match opened.wait_for(Option::is_some).await.as_deref() {
            Ok(Some(opened)) => opened.clone(),
            Ok(None) | Err(_) => Err("the server could not be asked".to_owned()),
        }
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
    let server = name.and_then(|name| shared.mcp.0.get(name)).cloned();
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
