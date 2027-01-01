//! Sign-in at a remote MCP server (ADR 0014), all of it outside the sandbox: from the user's press
//! to the token that goes with a request, and to the moment when nothing of it is left.
//!
//! Nothing that the sandbox sends starts a sign-in. A token goes to the server that it was made
//! for, a refresh token to the login server that gave it, and neither is in a text that somebody
//! gets to see.

use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{
    ACCEPT, ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_SECURITY_POLICY,
    CONTENT_TYPE, HOST, HeaderValue, REFERRER_POLICY, USER_AGENT, X_CONTENT_TYPE_OPTIONS,
};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use piecrust_policy::domain::HostDenial;
use piecrust_policy::mcp::oauth::{
    self, Answer, Attempt, Challenge, Entry, INVALID_GRANT, MAX_ANSWER, OAuth, Refused, Scope, Url,
};
use piecrust_policy::mcp::{Address, Name};
use secrecy::{ExposeSecret, SecretString};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::timeout;
use tokio_rustls::rustls::SupportedCipherSuite;
use tokio_rustls::rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256;

use super::{Server, Token, lock, upstream};
use crate::{Shared, base64, random, same, sole, tunnel};

/// Where sign-ins are kept, for all sessions of the user: the credential store. Each is called on
/// a thread of its own, because the system may put a question before the user.
///
/// What is kept is one text for each address, up to
/// [`MAX_ENTRY`](piecrust_policy::mcp::oauth::MAX_ENTRY) bytes long.
pub trait SignIns: Send + Sync {
    /// Whether an entry is still there after this session. If not, `write` fails.
    fn lasts(&self) -> bool;
    /// Another number after each entry that some session has written or deleted.
    fn version(&self) -> u64;
    /// As long as what it returns lives, no other session writes, deletes or refreshes. It waits
    /// for a while, and not for ever.
    fn lock(&self) -> Result<Box<dyn Send>, String>;
    fn read(&self, address: &Address) -> Result<Option<SecretString>, String>;
    fn write(&self, address: &Address, entry: &SecretString) -> Result<(), String>;
    /// Without an entry there is nothing to do.
    fn forget(&self, address: &Address) -> Result<(), String>;
}

/// A token that ends in less than this is replaced before a request.
const MARGIN: Duration = Duration::from_secs(60);
/// How often [`Limits::refresh_pause`](crate::Limits::refresh_pause) can double.
const DOUBLED: u32 = 4;
/// Browsers and programs that may be connected at once to the place where an answer is awaited.
const VISITORS: usize = 16;

// For the user.
const OVER: &str = "로그인이 끝났습니다. 다시 로그인하세요";
const NOT_KEPT: &str = "이 컴퓨터의 저장소에 쓰지 못해 이 세션에서만 로그인되어 있습니다";
const OLD_KEPT: &str = "이 컴퓨터의 저장소에 쓰지 못해 이 세션에서만 로그인되어 있습니다. 저장소에는 \
                        전에 한 로그인이 남아 있을 수 있고, 다른 세션은 그것을 씁니다";
const NOT_REVOKED: &str = "이 컴퓨터에서는 지웠습니다. 서버에서는 아직 쓸 수 있으니 그 서비스의 \
                           설정에서 끊으세요";
const NOT_DELETED: &str = "저장소에서 지우지 못했습니다. 이 세션은 더 쓰지 않지만 다음 세션은 이 \
                           로그인을 다시 쓸 수 있습니다. 다음 세션에서 다시 로그아웃하세요";
const BUSY: &str = "다른 세션이 로그인을 바꾸는 중입니다. 잠시 뒤에 다시 하세요";
/// For the model.
const NO_NEW: &str = "the login server gave no new token for the user's sign-in";
const NO_RANDOM: &str = "시스템이 난수를 주지 않았습니다";

/// Where a sign-in stands that the user has started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    FindingOut,
    /// Everything that the user has to see before their browser opens.
    Ready(Box<Ready>),
}

/// All of it is visible ASCII.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    /// The host where the user signs in.
    pub at: String,
    /// The host that gets what the browser comes back with, if it is another one.
    pub result_to: Option<String>,
    pub scope: String,
    /// The whole host for which the token is good, if it is good for more than the one address.
    pub whole_host: Option<String>,
    /// Whether the sign-in is still there after this session.
    pub lasts: bool,
    /// What the user's browser opens. It has no token in it.
    pub page: String,
}

/// The sign-in at one server, as far as this session has it.
pub(super) struct Account {
    config: OAuth,
    /// One at a time looks for the token or changes it.
    turn: Arc<Semaphore>,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    entry: Option<Entry>,
    /// What the user has done here last is not in the store. What is there is older, and this
    /// session does not use it.
    apart: bool,
    /// The last time that this session has asked a login server for a token.
    asked: Option<Asked>,
    /// What the store said when it was read last. `None` before the first time.
    version: Option<u64>,
    /// The header that the server did not take.
    refused: Option<HeaderValue>,
    /// What the server has asked for beyond the scope of the token.
    missing: Option<Scope>,
}

struct Asked {
    at: Instant,
    /// How many times in a row it was in vain: there was no token, or one that the server refuses
    /// like the one before.
    in_vain: u32,
    /// What the user was told, if there was no token.
    said: Option<String>,
}

impl Asked {
    fn now(in_vain: u32, said: Option<String>) -> Option<Self> {
        let at = Instant::now();
        Some(Self { at, in_vain, said })
    }

    /// Whether it is too early to ask again. Otherwise code in the sandbox could have the login
    /// server asked as often as it likes.
    fn is_fresh(&self, pause: Duration) -> bool {
        let doubled = self.in_vain.saturating_sub(1).min(DOUBLED);
        self.at.elapsed() < pause * (1 << doubled)
    }
}

impl Account {
    pub(super) fn new(config: OAuth) -> Self {
        Self {
            config,
            turn: Arc::new(Semaphore::new(1)),
            held: Mutex::default(),
        }
    }

    /// The server has not taken what was sent.
    pub(super) fn refused(&self, status: u16, challenge: &Challenge, sent: Option<&HeaderValue>) {
        let mut held = lock(&self.held);
        if status == 401 {
            held.refused = sent.cloned();
        } else if status == 403 && challenge.wants_more {
            held.missing = Some(challenge.scope.clone().unwrap_or_default());
        }
    }

    /// The server has taken what was sent.
    pub(super) fn accepted(&self, sent: &HeaderValue) {
        let mut held = lock(&self.held);
        if held.is_refused(sent) {
            held.refused = None;
        }
        if let Some(asked) = held.asked.as_mut().filter(|asked| asked.said.is_none()) {
            asked.in_vain = 0;
        }
    }

    /// What the panel shows of it.
    pub(super) fn token(&self) -> Token {
        lock(&self.held).token()
    }
}

impl Held {
    fn token(&self) -> Token {
        match &self.entry {
            Some(entry) => Token::SignedIn {
                at: entry.issuer.as_str().to_owned(),
                scope: entry.scope.to_string(),
                kept: !self.apart,
                missing: self.missing.as_ref().map(Scope::to_string),
            },
            None => Token::SignedOut,
        }
    }

    fn is_refused(&self, value: &HeaderValue) -> bool {
        self.refused.as_ref() == Some(value)
    }

    /// The header, unless the token has really ended. One that was refused may have been refused
    /// for what code in the sandbox had sent with it.
    fn usable(&self) -> Option<HeaderValue> {
        let entry = self.entry.as_ref()?;
        header(entry).filter(|_| !entry.ends_before(seconds()))
    }
}

/// Why there is no token to send.
pub(super) struct NoToken {
    pub(super) token: Token,
    pub(super) user: String,
    pub(super) model: &'static str,
}

pub(crate) fn seconds() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

/// The header for a token, which nothing shows.
fn header(entry: &Entry) -> Option<HeaderValue> {
    let bearer: SecretString = format!("Bearer {}", entry.access()).into();
    let mut value = HeaderValue::from_str(bearer.expose_secret()).ok()?;
    value.set_sensitive(true);
    Some(value)
}

/// Asks the store on a thread of its own.
async fn ask_store<T: Send + 'static>(
    shared: &Shared,
    ask: impl FnOnce(&dyn SignIns) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let store = Arc::clone(&shared.sign_ins);
    let done = spawn_blocking(move || ask(&*store)).await;
    done.unwrap_or_else(|_| Err("the credential store could not be asked".to_owned()))
}

/// The header for a request to the server, with a new token if the old one ends soon or was
/// refused. Whoever asks may leave meanwhile: a refresh token that was used up has to be replaced
/// in the store in any case.
pub(super) async fn authorization(
    shared: &Arc<Shared>,
    server: &Arc<Server>,
) -> Result<Option<HeaderValue>, NoToken> {
    let task = {
        let (shared, server) = (Arc::clone(shared), Arc::clone(server));
        async move {
            let account = server.account.as_ref()?;
            let _turn = account.turn.acquire().await.ok()?;
            let found = find(&shared, &server, account).await;
            server.known().token = match &found {
                Ok(_) => account.token(),
                Err(none) => none.token.clone(),
            };
            Some(found)
        }
    };
    match tokio::spawn(task).await {
        Ok(Some(found)) => found.map(Some),
        Ok(None) => Ok(None),
        Err(_) => Err(unread("로그인을 읽다가 멈췄습니다")),
    }
}

fn unread(user: &str) -> NoToken {
    NoToken {
        token: Token::NotRead,
        user: user.to_owned(),
        model: "the user's sign-in at this server could not be read",
    }
}

fn signed_out() -> NoToken {
    NoToken {
        token: Token::SignedOut,
        user: "이 서버에 로그인하지 않았습니다".to_owned(),
        model: "the user is not signed in at this server. Only the user can do that, in the MCP \
                panel of PieCrust",
    }
}

/// Takes over what the store has, if another session has changed it.
fn take_over(
    server: &Server,
    account: &Account,
    version: u64,
    text: Option<&SecretString>,
) -> bool {
    let entry = match text {
        Some(text) => match Entry::read(text.expose_secret(), &server.remote.address) {
            Some(entry) => Some(entry),
            None => return false,
        },
        None => None,
    };
    let mut held = lock(&account.held);
    held.version = Some(version);
    let is_same = match (&held.entry, &entry) {
        (Some(old), Some(new)) => old.access() == new.access(),
        (None, None) => true,
        _ => false,
    };
    if !is_same {
        held.missing = None;
        lock(&server.speech).forget_session();
    }
    held.entry = entry;
    true
}

/// Reads the store if it has changed since the last time.
async fn look(shared: &Shared, server: &Server, account: &Account) -> Result<(), NoToken> {
    let (seen, has_one) = {
        let held = lock(&account.held);
        if held.apart {
            return Ok(());
        }
        (held.version, held.entry.is_some())
    };
    let address = server.remote.address.clone();
    let looked = ask_store(shared, move |store| {
        // First, so that what changes meanwhile is read the next time.
        let version = store.version();
        if seen == Some(version) {
            return Ok(None);
        }
        let text = store.read(&address)?;
        // Nobody has answered. That does not say that the entry is gone.
        if text.is_none() && has_one && !store.lasts() {
            return Err("the credential store does not answer".to_owned());
        }
        Ok(Some((version, text)))
    });
    match looked.await {
        Ok(None) => Ok(()),
        Ok(Some((version, text))) if take_over(server, account, version, text.as_ref()) => Ok(()),
        Ok(Some(_)) => Err(unread(
            "저장된 로그인을 이해하지 못했습니다. 다시 로그인하세요",
        )),
        Err(_) => Err(unread("저장된 로그인을 읽지 못했습니다")),
    }
}

async fn find(shared: &Shared, server: &Server, account: &Account) -> Result<HeaderValue, NoToken> {
    look(shared, server, account).await?;
    let value = {
        let held = lock(&account.held);
        let entry = held.entry.as_ref().ok_or_else(signed_out)?;
        let value = header(entry).ok_or_else(unfit)?;
        if !held.is_refused(&value) && !entry.ends_before(soon()) {
            return Ok(value);
        }
        if let Some(asked) = held
            .asked
            .as_ref()
            .filter(|asked| asked.is_fresh(shared.limits.refresh_pause))
        {
            return held.usable().ok_or_else(|| no_other(held.token(), asked));
        }
        value
    };
    let refreshed = refresh(shared, server, account, &value).await;
    // Until it has really ended, the old one will do.
    if let Some(value) = lock(&account.held).usable() {
        return Ok(value);
    }
    Err(refreshed.err().unwrap_or_else(unfit))
}

/// The token has ended, and it is too early to ask for another.
fn no_other(token: Token, asked: &Asked) -> NoToken {
    let ended = "로그인 서버가 준 token이 벌써 끝났습니다. 잠시 뒤에 다시 하세요";
    NoToken {
        token,
        user: asked.said.as_deref().unwrap_or(ended).to_owned(),
        model: NO_NEW,
    }
}

fn unfit() -> NoToken {
    unread("저장된 로그인을 이해하지 못했습니다. 다시 로그인하세요")
}

fn soon() -> u64 {
    seconds().saturating_add(MARGIN.as_secs())
}

/// Gives the refresh token for a new pair, in one session at a time: a login server may take the
/// same one coming twice for a theft, and end everything. `old` is the header that is of no use.
async fn refresh(
    shared: &Shared,
    server: &Server,
    account: &Account,
    old: &HeaderValue,
) -> Result<(), NoToken> {
    let (is_apart, is_refused, before) = {
        let held = lock(&account.held);
        let before = held.asked.as_ref().map_or(0, |asked| asked.in_vain);
        (held.apart, held.is_refused(old), before)
    };
    let none = |user: String| NoToken {
        token: account.token(),
        user,
        model: NO_NEW,
    };
    let in_vain = |user: String| {
        lock(&account.held).asked = Asked::now(before + 1, Some(user.clone()));
        none(user)
    };
    let locked = if is_apart {
        None
    } else {
        let locked = ask_store(shared, |store| store.lock()).await;
        let locked = locked.map_err(|_| none(BUSY.to_owned()))?;
        // Whatever its number says: a session may have died between an entry and the number.
        lock(&account.held).version = None;
        look(shared, server, account).await?;
        Some(locked)
    };
    let entry = lock(&account.held).entry.clone().ok_or_else(signed_out)?;
    // Another session was faster.
    if header(&entry).is_some_and(|value| value != *old) && !entry.ends_before(soon()) {
        return Ok(());
    }
    let address = server.remote.address.clone();
    if let Some(body) = entry.refresh() {
        let answered = send(shared, &entry.token, Body::Form(body.into())).await;
        let (status, body) = answered.map_err(in_vain)?;
        if status == 200 {
            let granted = oauth::granted(body.expose_secret());
            let granted = granted.map_err(|refused| in_vain(refused.to_string()))?;
            let new = entry.renewed(granted, seconds());
            // Before anybody uses it: if this process dies now, the next one finds it.
            let version = match locked {
                Some(locked) => save(shared, address, &new, locked).await,
                None => None,
            };
            // One that ends in time is no reason to wait longer.
            let in_vain = if is_refused { before + 1 } else { 0 };
            take(account, new, version, in_vain);
            return Ok(());
        }
        let code = oauth::error_code(body.expose_secret());
        if code.as_deref() != Some(INVALID_GRANT) {
            let why = said("로그인 서버가 새 token을 주지 않았습니다", code);
            return Err(in_vain(why));
        }
    } else if !entry.ends_before(seconds()) {
        // Maybe it was refused for what code in the sandbox had called. That ends no sign-in.
        return Err(in_vain(OVER.to_owned()));
    }
    // Nothing gets a new token any more. If the entry stays there, the next session gets to the
    // same point.
    if let Some(_locked) = locked {
        let _tried = ask_store(shared, move |store| store.forget(&address)).await;
    }
    let ended = signed_out();
    let mut held = lock(&account.held);
    // For the case that the entry could not be deleted.
    let asked = Asked::now(before + 1, Some(OVER.to_owned()));
    *held = Held {
        apart: held.apart,
        asked,
        ..Held::default()
    };
    Err(ended)
}

/// Holds a token that a login server has just given. `version` is that of the store, if it has it.
fn take(account: &Account, entry: Entry, version: Option<u64>, in_vain: u32) {
    let mut held = lock(&account.held);
    held.entry = Some(entry);
    held.apart = version.is_none();
    held.version = version;
    held.asked = Asked::now(in_vain, None);
    held.refused = None;
}

/// Writes the entry and looks whether it is there. `None` if it is not, and then an old one is not
/// there either: its refresh token counts no more. The lock goes along, so that nobody else has it
/// before this is done, also if whoever asked has left.
async fn save(
    shared: &Shared,
    address: Address,
    entry: &Entry,
    locked: Box<dyn Send>,
) -> Option<u64> {
    let text: Option<SecretString> = entry.write().map(Into::into);
    let saved = ask_store(shared, move |store| {
        let written = text.ok_or_else(String::new).and_then(|text| {
            store.write(&address, &text)?;
            let back = store.read(&address)?;
            let is_there = back.is_some_and(|back| back.expose_secret() == text.expose_secret());
            is_there.then(|| store.version()).ok_or_else(String::new)
        });
        if written.is_err() {
            let _tried = store.forget(&address);
        }
        drop(locked);
        written
    });
    saved.await.ok()
}

fn said(what: &str, code: Option<String>) -> String {
    match code {
        Some(code) => format!("{what} ({code})"),
        None => what.to_owned(),
    }
}

// ---------------------------------------------------------------------------------------
// Requests to a login server
// ---------------------------------------------------------------------------------------

enum Body {
    None,
    Json(String),
    Form(SecretString),
}

/// Whether the user has closed this host in their policy.
fn allowed(shared: &Shared, url: &Url) -> Result<(), String> {
    let policy = shared.policy.lock();
    let checked = policy.map(|policy| policy.check_host(url.host()));
    match checked {
        Ok(Ok(()) | Err(HostDenial::NotListed | HostDenial::RefusedThisSession)) => Ok(()),
        Ok(Err(HostDenial::DeniedByPolicy)) | Err(_) => Err(format!(
            "정책의 denied_domains에 있는 host라서 로그인하지 않습니다: {}",
            url.host()
        )),
    }
}

/// One request over a connection of its own: to port 443 of a public address that has proved its
/// name. What it answers is secret until somebody has read what it is. An error is for the user.
async fn send(shared: &Shared, url: &Url, body: Body) -> Result<(u16, SecretString), String> {
    allowed(shared, url)?;
    let host = url.host().to_string();
    let unanswered = || format!("https://{host}에서 답을 받지 못했습니다");
    let fixed = HeaderValue::from_static;
    let (method, kind, body) = match body {
        Body::None => (Method::GET, None, Bytes::new()),
        Body::Json(text) => (Method::POST, Some("application/json"), text.into()),
        Body::Form(text) => (
            Method::POST,
            Some("application/x-www-form-urlencoded"),
            text.expose_secret().to_owned().into(),
        ),
    };
    let mut request = Request::new(Full::new(body));
    *request.method_mut() = method;
    *request.uri_mut() = url.target().parse().map_err(|_| unanswered())?;
    let headers = request.headers_mut();
    let named = HeaderValue::from_str(&host).map_err(|_| unanswered())?;
    headers.insert(HOST, named);
    let agent = concat!("PieCrust/", env!("CARGO_PKG_VERSION"));
    headers.insert(USER_AGENT, fixed(agent));
    headers.insert(ACCEPT, fixed("application/json"));
    headers.insert(ACCEPT_ENCODING, fixed("identity"));
    if let Some(kind) = kind {
        headers.insert(CONTENT_TYPE, fixed(kind));
    }
    let answered = async {
        let connected = tunnel::https::<Full<Bytes>>(shared, &host).await;
        let (mut sender, _connection) = connected.map_err(|_| {
            format!("https://{host}에 연결하지 못했습니다. 공인 주소의 443번 port에만 연결합니다")
        })?;
        let answer = sender
            .send_request(request)
            .await
            .map_err(|_| unanswered())?;
        let (head, body) = answer.into_parts();
        let status = head.status.as_u16();
        if head.status.is_redirection() {
            return Err(format!(
                "https://{host}가 다른 주소를 가리켰고, 따라가지 않았습니다"
            ));
        }
        let body = Limited::new(body, MAX_ANSWER).collect().await;
        let body = body.map_err(|_| format!("https://{host}의 답이 끊겼거나 너무 깁니다"))?;
        let is_plain = !head.headers.contains_key(CONTENT_ENCODING);
        let body = String::from_utf8(body.to_bytes().to_vec()).ok();
        let body = body.filter(|_| is_plain);
        Ok((status, body.unwrap_or_default().into()))
    };
    let in_time = timeout(shared.limits.sign_in_request, answered).await;
    in_time.unwrap_or_else(|_| Err(unanswered()))
}

/// The first of these documents that is there. One that is wrong is not passed over.
async fn first<T>(
    shared: &Shared,
    places: Vec<Url>,
    none: &str,
    read: impl Fn(&str, &Url) -> Result<T, Refused>,
) -> Result<T, String> {
    for place in places {
        let (status, body) = send(shared, &place, Body::None).await?;
        match status {
            200 => {
                let read = read(body.expose_secret(), &place);
                return read.map_err(|refused| refused.to_string());
            }
            400..=499 => {}
            status => return Err(format!("{place}: 상태 {status}로 답했습니다")),
        }
    }
    Err(none.to_owned())
}

// ---------------------------------------------------------------------------------------
// The sign-in
// ---------------------------------------------------------------------------------------

/// The one sign-in of the session that may be under way.
pub(crate) struct Desk {
    running: Mutex<Option<Running>>,
    /// Another number whenever a [`Step`] has changed.
    changes: watch::Sender<u64>,
}

struct Running {
    number: u64,
    name: Name,
    /// Dropping it stops the task.
    _task: JoinSet<()>,
}

impl Desk {
    pub(crate) fn new() -> Self {
        Self {
            running: Mutex::default(),
            changes: watch::channel(0).0,
        }
    }

    pub(super) fn version(&self) -> u64 {
        *self.changes.borrow()
    }

    pub(super) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    fn changed(&self) {
        self.changes.send_modify(|version| *version += 1);
    }

    /// Returns once something else is to be seen than at `version`: at once if that is so
    /// already, or if nothing is under way.
    pub(super) async fn follow(&self, shared: &Shared, version: u64) {
        let is_under_way = || {
            let running = lock(&self.running);
            let server = running.as_ref().and_then(|now| shared.mcp.get(&now.name));
            server.is_some_and(|server| server.known().step.is_some())
        };
        let mut changes = self.changes.subscribe();
        if is_under_way() {
            let _gone = changes.wait_for(|now| *now != version).await;
        }
    }

    /// Tells where the sign-in with this number stands. One that was given up says nothing more.
    fn tell(&self, number: u64, server: &Server, step: Option<Step>, said: Option<String>) {
        let running = lock(&self.running);
        if running.as_ref().is_some_and(|now| now.number == number) {
            let mut known = server.known();
            known.step = step;
            known.said = said;
            drop(known);
            self.changed();
        }
    }

    fn runs(&self, number: u64) -> bool {
        lock(&self.running)
            .as_ref()
            .is_some_and(|now| now.number == number)
    }

    /// The user has pressed. A sign-in at this server that is under way goes on, and one at
    /// another server is given up, unless its code is out already.
    pub(super) fn sign_in(&self, shared: &Arc<Shared>, server: &Arc<Server>) {
        let mut running = lock(&self.running);
        if let Some(now) = &*running {
            if now.name == server.name && server.known().step.is_some() {
                return;
            }
            if let Some(other) = shared.mcp.get(&now.name) {
                other.known().step = None;
            }
        }
        let number = running.as_ref().map_or(0, |now| now.number + 1);
        {
            let mut known = server.known();
            known.step = Some(Step::FindingOut);
            known.said = None;
        }
        let mut task = JoinSet::new();
        let (of, at) = (Arc::clone(shared), Arc::clone(server));
        task.spawn(async move {
            let mut proxy = of.proxy.clone();
            let attempt = timeout(of.limits.sign_in, attempt(&of, &at, number));
            let won = tokio::select! {
                won = attempt => won,
                // The session is over.
                _ = proxy.changed() => return,
            };
            let late = "제때 로그인하지 않아 그만두었습니다. 다시 누르세요";
            let ended = match won {
                Ok(Ok(won)) => finish(&of, &at, number, won).await,
                Ok(Err(said)) => Err(said),
                Err(_) => Err(late.to_owned()),
            };
            of.desk.tell(number, &at, None, ended.err());
        });
        *running = Some(Running {
            number,
            name: server.name.clone(),
            _task: task,
        });
        self.changed();
    }

    fn give_up(&self, server: &Server) {
        let mut running = lock(&self.running);
        if running.as_ref().is_some_and(|now| now.name == server.name) {
            // Without the task, but with its number: the next one gets another.
            if let Some(now) = running.as_mut() {
                now._task = JoinSet::new();
                now.number += 1;
            }
            server.known().step = None;
            drop(running);
            self.changed();
        }
    }
}

/// The browser has come back with a code for this sign-in.
struct Won {
    attempt: Arc<Attempt>,
    code: SecretString,
    verifier: SecretString,
    lasts: bool,
}

async fn attempt(shared: &Arc<Shared>, server: &Arc<Server>, number: u64) -> Result<Won, String> {
    let account = server.account.as_ref();
    let account = account.ok_or("이 서버는 로그인을 쓰지 않습니다")?;
    let address = &server.remote.address;
    let own = account.config.client.as_ref();
    let challenge = upstream::probe(shared, server).await?;
    let resource = first(
        shared,
        oauth::resource_places(address, &challenge),
        "서버가 로그인하는 곳을 알리지 않습니다. 로그인이 필요 없는 서버이거나 이 방식을 모르는 \
         서버입니다",
        |body, place| oauth::resource(body, address, place, own),
    );
    let resource = resource.await?;
    let login = first(
        shared,
        oauth::server_places(&resource.issuer),
        "로그인 서버가 자기를 알리는 문서를 내주지 않습니다",
        |body, _| oauth::server(body, &resource.issuer),
    );
    let login = login.await?;
    // The user's browser goes there, and no request of this process that would look.
    allowed(shared, &login.authorization)?;

    let before = {
        let held = lock(&account.held);
        let of = held.entry.as_ref().map(|entry| entry.scope.clone());
        let missing = held.missing.clone().unwrap_or_default();
        of.unwrap_or_default().with(&missing)
    };
    let written = account.config.scope.as_ref();
    let scope = oauth::wanted(written, &challenge, &resource, &login, &before);
    let deaf = |_| "답을 받을 자리를 열지 못했습니다".to_owned();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(deaf)?;
    let port = listener.local_addr().map_err(deaf)?.port();
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let client = match own {
        Some(own) => own.id.clone(),
        None => {
            let refused = |refused: Refused| refused.to_string();
            let at = login.registration.as_ref();
            let at = at.ok_or_else(|| refused(Refused::NoRegistration))?;
            let body = Body::Json(oauth::registration(&redirect, &scope));
            let (status, body) = send(shared, at, body).await?;
            if !matches!(status, 200 | 201) {
                let code = oauth::error_code(body.expose_secret());
                return Err(said("로그인 서버가 프로그램 등록을 거절했습니다", code));
            }
            oauth::registered(body.expose_secret()).map_err(refused)?
        }
    };
    let attempt = Arc::new(Attempt {
        server: login,
        resource,
        client,
        redirect,
        scope,
    });

    let secret = || random::<32>().map_err(|_| NO_RANDOM.to_owned());
    let (state, verifier): (String, SecretString) = (secret()?, secret()?.into());
    let page = attempt.page(&state, &hashed(verifier.expose_secret()).ok_or(NO_RANDOM)?);
    let page = page.ok_or("로그인 서버의 주소를 그대로 쓸 수 없습니다")?;
    let lasts = ask_store(shared, |store| Ok(store.lasts())).await?;
    let (at, to) = (
        attempt.server.authorization.host(),
        attempt.server.token.host(),
    );
    let ready = Ready {
        at: format!("https://{at}"),
        result_to: (at != to).then(|| format!("https://{to}")),
        scope: attempt.scope.to_string(),
        whole_host: (attempt.resource.whole_host).then(|| format!("https://{}", address.host())),
        lasts,
        page,
    };
    let step = Some(Step::Ready(Box::new(ready)));
    shared.desk.tell(number, server, step, None);

    let code = answered(shared, listener, port, &attempt, state.into()).await?;
    Ok(Won {
        attempt,
        code,
        verifier,
        lasts,
    })
}

/// Gives the code for a token. Once the code is out, this goes on to its end, also if the user has
/// given the sign-in up: a sign-out waits for its turn, and then finds what it has to end.
async fn finish(
    shared: &Arc<Shared>,
    server: &Arc<Server>,
    number: u64,
    won: Won,
) -> Result<(), String> {
    let account = server.account.as_ref().ok_or_else(String::new)?;
    let turn = Arc::clone(&account.turn).acquire_owned().await;
    let turn = turn.map_err(|_| "세션이 끝났습니다".to_owned())?;
    // A sign-out may have had the turn just before.
    if !shared.desk.runs(number) {
        return Err(String::new());
    }
    let (of, at) = (Arc::clone(shared), Arc::clone(server));
    let task = async move {
        let _turn = turn;
        let redeemed = redeem(&of, &at, won).await;
        of.desk.changed();
        redeemed
    };
    let done = tokio::spawn(task).await;
    done.unwrap_or_else(|_| Err("로그인하다가 멈췄습니다".to_owned()))
}

/// Whoever calls this has the turn: in the middle of a refresh of the entry before, that one would
/// win.
async fn redeem(shared: &Shared, server: &Server, won: Won) -> Result<(), String> {
    let account = server.account.as_ref().ok_or_else(String::new)?;
    let address = &server.remote.address;
    let attempt = &won.attempt;
    let body = attempt.redeem(won.code.expose_secret(), won.verifier.expose_secret());
    let (status, body) = send(shared, &attempt.server.token, Body::Form(body.into())).await?;
    if status != 200 {
        let code = oauth::error_code(body.expose_secret());
        return Err(said("로그인 서버가 token을 주지 않았습니다", code));
    }
    let granted = oauth::granted(body.expose_secret()).map_err(|refused| refused.to_string())?;
    let entry = Entry::new(attempt, granted, seconds());
    let locked = match won.lasts {
        true => ask_store(shared, |store| store.lock()).await.ok(),
        false => None,
    };
    let version = match locked {
        Some(locked) => save(shared, address.clone(), &entry, locked).await,
        None => None,
    };
    take(account, entry, version, 0);
    lock(&account.held).missing = None;
    server.signed_in(account.token());
    if won.lasts && version.is_none() {
        let address = address.clone();
        let old = ask_store(shared, move |store| store.read(&address)).await;
        let is_gone = matches!(old, Ok(None));
        return Err(if is_gone { NOT_KEPT } else { OLD_KEPT }.to_owned());
    }
    Ok(())
}

/// The S256 of a verifier. RFC 7636, 4.2.
pub(crate) fn hashed(verifier: &str) -> Option<String> {
    let SupportedCipherSuite::Tls13(suite) = TLS13_AES_128_GCM_SHA256 else {
        return None;
    };
    let hash = suite.common.hash_provider.hash(verifier.as_bytes());
    let text = base64(hash.as_ref()).replace('+', "-").replace('/', "_");
    Some(text.trim_end_matches('=').to_owned())
}

/// Waits for the browser to come back with an answer to this sign-in. Any program and any page on
/// this machine can knock here, and nothing that they say ends the wait.
async fn answered(
    shared: &Shared,
    listener: TcpListener,
    port: u16,
    attempt: &Arc<Attempt>,
    state: SecretString,
) -> Result<SecretString, String> {
    let door = Arc::new(Door {
        host: format!("127.0.0.1:{port}"),
        attempt: Arc::clone(attempt),
        state,
        taken: AtomicBool::new(false),
    });
    let mut visitors = JoinSet::new();
    let mut again = tokio::time::interval(Duration::from_millis(50));
    loop {
        tokio::select! {
            arrived = listener.accept(), if visitors.len() < VISITORS => match arrived {
                Ok((stream, _)) => {
                    let (door, limit) = (Arc::clone(&door), shared.limits.head_time);
                    visitors.spawn(async move { door.open(stream, limit).await });
                }
                // No descriptor is left. One may come back.
                Err(_) => drop(again.tick().await),
            },
            Some(left) = visitors.join_next() => match left {
                Ok(Some(Answer::Code(code))) => return Ok(code.into()),
                Ok(Some(Answer::Error(code))) if code.as_deref() == Some("access_denied") => {
                    return Err("로그인하는 곳에서 거절했습니다".to_owned());
                }
                Ok(Some(Answer::Error(code))) => {
                    return Err(said("로그인 서버가 로그인을 거절했습니다", code));
                }
                Ok(Some(Answer::NotOurs) | None) | Err(_) => {}
            },
        }
    }
}

struct Door {
    host: String,
    attempt: Arc<Attempt>,
    state: SecretString,
    /// Whether the answer has come. There is only one.
    taken: AtomicBool,
}

impl Door {
    /// One connection, one request. The answer counts once the browser has its page.
    async fn open(&self, stream: TcpStream, limit: Duration) -> Option<Answer> {
        let found = Mutex::new(None);
        let service = service_fn(|request: Request<Incoming>| {
            let answer = self.read(&request);
            let page = page(answer.is_some());
            *lock(&found) = answer;
            async move { Ok::<_, Infallible>(page) }
        });
        let connection = http1::Builder::new()
            .keep_alive(false)
            .max_buf_size(16 << 10)
            .max_headers(100)
            .timer(TokioTimer::new())
            .header_read_timeout(limit)
            .serve_connection(TokioIo::new(stream), service);
        let _left = timeout(limit * 2, connection).await;
        found.into_inner().ok().flatten()
    }

    fn read(&self, request: &Request<Incoming>) -> Option<Answer> {
        let uri = request.uri();
        // A page whose own name leads to this machine names itself here.
        let is_here = sole(request.headers(), HOST.as_str()) == Some(self.host.as_bytes());
        let is_plain = request.method() == Method::GET && uri.authority().is_none();
        if !is_here || !is_plain || uri.path() != "/callback" {
            return None;
        }
        let state = self.state.expose_secret().as_bytes();
        let is_state = |given: &str| same(given.as_bytes(), state);
        match self.attempt.answer(uri.query()?, is_state) {
            Answer::NotOurs => None,
            answer => (!self.taken.swap(true, Ordering::SeqCst)).then_some(answer),
        }
    }
}

/// What the browser gets: one of two constant pages, without a word of whoever asked.
fn page(is_ours: bool) -> Response<Full<Bytes>> {
    let (status, words) = if is_ours {
        let words = "<h1>PieCrust로 돌아가세요</h1><p>로그인의 결과는 MCP 패널에 나옵니다. 이 창은 \
                     닫아도 됩니다.</p>";
        (StatusCode::OK, words)
    } else {
        let words = "<h1>받지 않았습니다</h1><p>PieCrust가 기다리는 답이 아닙니다. 로그인하던 \
                     중이면 MCP 패널에서 다시 여세요.</p>";
        (StatusCode::BAD_REQUEST, words)
    };
    let text = format!(
        "<!doctype html><html lang=\"ko\"><meta charset=\"utf-8\"><title>PieCrust</title>{words}</html>"
    );
    let mut answer = Response::new(Full::from(text));
    *answer.status_mut() = status;
    let headers = answer.headers_mut();
    for (name, value) in [
        (CONTENT_TYPE, "text/html; charset=utf-8"),
        (CONTENT_SECURITY_POLICY, "default-src 'none'"),
        (REFERRER_POLICY, "no-referrer"),
        (CACHE_CONTROL, "no-store"),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    answer
}

// ---------------------------------------------------------------------------------------
// The end of a sign-in
// ---------------------------------------------------------------------------------------

/// Forgets the sign-in here, and asks the login server to end it there too. Without one there is
/// nothing to do. What the user has to know of it is in [`Known::said`](super::Known::said).
pub(super) async fn sign_out(shared: &Arc<Shared>, server: &Arc<Server>) {
    shared.desk.give_up(server);
    let task = {
        let (shared, server) = (Arc::clone(shared), Arc::clone(server));
        async move {
            let Some(account) = &server.account else {
                return;
            };
            let said = end(&shared, &server, account).await.err();
            let mut known = server.known();
            known.token = account.token();
            known.said = said.map(str::to_owned);
            drop(known);
            shared.desk.changed();
        }
    };
    // Whoever asked may leave: it is not left half done.
    let _done = tokio::spawn(task).await;
}

async fn end(shared: &Shared, server: &Server, account: &Account) -> Result<(), &'static str> {
    let _turn = account.turn.acquire().await.map_err(|_| BUSY)?;
    // A refresh of another session that ends after this would bring everything back.
    let _locked = ask_store(shared, |store| store.lock())
        .await
        .map_err(|_| BUSY)?;
    let mut looked = look(shared, server, account).await;
    let own = std::mem::take(&mut *lock(&account.held));
    let was_kept = own.entry.is_some() && !own.apart;
    let mut older = None;
    if own.apart {
        // The store may still have the one before.
        looked = look(shared, server, account).await;
        older = std::mem::take(&mut *lock(&account.held)).entry;
    }
    lock(&server.speech).forget_session();
    let mut is_revoked = true;
    for entry in own.entry.iter().chain(&older) {
        is_revoked &= entry.revocation.is_some();
        if let Some(at) = &entry.revocation {
            for body in entry.revocations() {
                let answered = send(shared, at, Body::Form(body.into())).await;
                is_revoked &= matches!(answered, Ok((200, _)));
            }
        }
    }
    let address = server.remote.address.clone();
    let forgotten = ask_store(shared, move |store| {
        store.forget(&address)?;
        match store.read(&address)? {
            None => Ok(()),
            Some(_) => Err(String::new()),
        }
    });
    // Without a store there was nothing in it. One that had the entry only does not answer.
    if forgotten.await.is_err() {
        lock(&account.held).apart = true;
        if was_kept || ask_store(shared, |store| Ok(store.lasts())).await != Ok(false) {
            return Err(NOT_DELETED);
        }
    }
    // What could not be read could not be taken back either.
    if !is_revoked || looked.is_err() {
        return Err(NOT_REVOKED);
    }
    Ok(())
}
