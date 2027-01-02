//! Servers in the sandbox, seen without one of them listening outside.
//!
//! Nothing in the sandbox may listen where others reach it. So whoever has a server there calls
//! out instead: `GET /serve/<port>` with the session token, a few times. The answer is a `101`,
//! and the connection waits. A client that wants `localhost:<port>` is given one of those that
//! wait. The other end learns of it by one byte, [`JOINED`], and everything behind that byte is
//! the client's connection.
//!
//! Two kinds of client come to the table: code in the sandbox through the session's listener,
//! which shows the token, and the user's own browser through a listener that exists only for as
//! long as the user offers that one server, and that answers to one made-up name.
//!
//! **A port of the table never leads to the real loopback.** One that nobody serves is a 502,
//! whatever listens there outside. The one exception is the policy's `loopback_ports`, for code
//! in the sandbox only: it reaches them directly anyway, but a tool that reads `http_proxy`
//! comes here with `http://localhost:<port>`. Those ports cannot be served.
//!
//! Which program in the sandbox holds a port is its own word. It keeps two of them from sharing
//! one by accident and nothing else.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::io;
use std::net::Ipv4Addr;
use std::num::NonZeroU16;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use http_body_util::{BodyExt, Either, Full};
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http1;
use hyper::header::{
    CONNECTION, HOST, HeaderMap, HeaderName, HeaderValue, TRANSFER_ENCODING, UPGRADE,
};
use hyper::http::uri::PathAndQuery;
use hyper::{Method, Request, Response, StatusCode, Uri, Version};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::TcpStream;
use tokio::sync::{Notify, OwnedSemaphorePermit, oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until, timeout};

use crate::browser::{Pages, Reader, Way};
use crate::{
    Answer, Connection, Door, Limits, Listeners, Next, Shared, accept, admit, busy, git, listen,
    random, refusal, same, shows_proxy_token, sole,
};

/// What comes before the port in the request of a server that waits for clients.
pub(crate) const PREFIX: &str = "/serve/";
const PROTOCOL: &str = "piecrust-serve";
const OWNER: &str = "x-piecrust-owner";
/// Tells the other end of a waiting connection that a client is on it from now on.
const JOINED: u8 = 1;
/// The ports below belong to the system.
const FIRST_PORT: u16 = 1024;

/// A server in the sandbox, as a UI lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub port: u16,
    /// Whether it runs. One that was offered stays in the list when it stops.
    pub running: bool,
    /// Where the user's own browser finds it while it is offered. Whoever knows this address
    /// reaches the server.
    pub address: Option<String>,
}

/// A port that somebody in the sandbox serves.
struct Served {
    owner: Vec<u8>,
    /// Its connections that no client has yet. Each is asked for by sending it where to go.
    waiting: VecDeque<(u64, oneshot::Sender<oneshot::Sender<TcpStream>>)>,
    /// Set when a client took the last one: the port stays its owner's until then, and clients
    /// wait for the next connection.
    kept: Option<Instant>,
}

/// A server that the user has offered to their own browser.
#[derive(Debug, Clone)]
pub(crate) struct Offered {
    /// The port in the sandbox.
    port: u16,
    /// The port of the listener outside.
    at: u16,
    /// The one `Host` that the listener answers to. The name is made up anew for each offer.
    host: String,
}

impl Offered {
    fn address(&self) -> String {
        format!("http://{}/", self.host)
    }
}

#[derive(Default)]
struct Ports {
    served: BTreeMap<u16, Served>,
    offered: BTreeMap<u16, Offered>,
    /// The number of the last connection that came to wait.
    last: u64,
}

pub(crate) struct Table {
    ports: Mutex<Ports>,
    /// A connection has come to wait, or a port is free again.
    changed: Notify,
    servers: watch::Sender<Vec<Server>>,
    limits: Limits,
}

impl Table {
    pub(crate) fn new(limits: Limits) -> Self {
        Self {
            ports: Mutex::default(),
            changed: Notify::new(),
            servers: watch::Sender::default(),
            limits,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Ports> {
        self.ports.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells everybody who looks at the table of what has changed in it.
    fn publish(&self, ports: &Ports) {
        let all: BTreeSet<u16> = ports
            .served
            .keys()
            .chain(ports.offered.keys())
            .copied()
            .collect();
        let servers = all.into_iter().map(|port| Server {
            port,
            running: ports.served.contains_key(&port),
            address: ports.offered.get(&port).map(Offered::address),
        });
        let servers: Vec<Server> = servers.collect();
        self.servers.send_if_modified(|known| {
            let differs = *known != servers;
            if differs {
                *known = servers;
            }
            differs
        });
        self.changed.notify_waiters();
    }

    /// Enters one more connection that waits for a client of `port`.
    fn wait(self: &Arc<Self>, port: u16, owner: &[u8]) -> Result<Waiting, StatusCode> {
        let mut ports = self.lock();
        ports.last += 1;
        let id = ports.last;
        let full = ports.served.len() >= self.limits.served;
        let served = match ports.served.get_mut(&port) {
            Some(served) if served.owner != owner => return Err(StatusCode::CONFLICT),
            Some(served) => served,
            None if full => return Err(StatusCode::SERVICE_UNAVAILABLE),
            None => ports.served.entry(port).or_insert_with(|| Served {
                owner: owner.to_vec(),
                waiting: VecDeque::new(),
                kept: None,
            }),
        };
        if served.waiting.len() >= self.limits.waiting {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        let (ask, asked) = oneshot::channel();
        served.waiting.push_back((id, ask));
        served.kept = None;
        self.publish(&ports);
        Ok(Waiting {
            table: Arc::clone(self),
            port,
            id,
            asked,
        })
    }

    /// The other end of a connection to the server on `port`, or `None` if there is none. When
    /// clients have taken all that waited, this one waits for the next.
    pub(crate) async fn take(&self, port: u16) -> Option<TcpStream> {
        loop {
            // Before the look at the table, so that no change after it is missed.
            let changed = self.changed.notified();
            let next = {
                let mut ports = self.lock();
                let served = ports.served.get_mut(&port)?;
                let next = served.waiting.pop_front();
                if next.is_some() && served.waiting.is_empty() {
                    served.kept = Some(Instant::now() + self.limits.kept);
                }
                next
            };
            let Some((_, ask)) = next else {
                changed.await;
                continue;
            };
            let (give, given) = oneshot::channel();
            // Without an answer the server has just left with this one.
            if ask.send(give).is_ok()
                && let Ok(inside) = given.await
            {
                return Some(inside);
            }
        }
    }

    /// Frees a port that was kept for as long as it could be.
    async fn keep(&self, port: u16) {
        let kept = self.lock().served.get(&port).and_then(|served| served.kept);
        let Some(until) = kept else {
            return;
        };
        sleep_until(until).await;
        let mut ports = self.lock();
        let over = |served: &Served| served.kept.is_some_and(|until| until <= Instant::now());
        if ports.served.get(&port).is_some_and(over) {
            ports.served.remove(&port);
            self.publish(&ports);
        }
    }
}

/// A place in the table for one connection that waits. Dropping it gives the place up.
pub(crate) struct Waiting {
    table: Arc<Table>,
    port: u16,
    id: u64,
    asked: oneshot::Receiver<oneshot::Sender<TcpStream>>,
}

impl Waiting {
    /// Waits until a client asks for the connection and hands it over. `early` is what came
    /// behind the request. Nothing may come before a client is there.
    pub(crate) async fn carry(
        mut self,
        mut inside: TcpStream,
        early: &[u8],
        place: OwnedSemaphorePermit,
    ) {
        if !early.is_empty() {
            return;
        }
        let mut byte = [0];
        let client = tokio::select! {
            client = &mut self.asked => client,
            // The server has left, or does not keep to what was agreed.
            _ = inside.read(&mut byte) => return,
        };
        let Ok(client) = client else {
            return;
        };
        if inside.write_all(&[JOINED]).await.is_ok() {
            let _left = client.send(inside);
        }
        drop(place);
        self.table.keep(self.port).await;
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut ports = self.table.lock();
        let Some(served) = ports.served.get_mut(&self.port) else {
            return;
        };
        served.waiting.retain(|(id, _)| *id != self.id);
        if served.waiting.is_empty() && served.kept.is_none() {
            ports.served.remove(&self.port);
            self.table.publish(&ports);
        }
    }
}

/// A client's connection from the moment on which it is the server's.
pub(crate) struct Joined {
    inside: TcpStream,
    /// What the server has sent already.
    early: Bytes,
}

impl Joined {
    /// ponytail: a client and a server that both stay silent hold one of the places for as long
    /// as they like, as a page that waits for a changed file does. Loopback loses no connection.
    pub(crate) async fn carry(mut self, mut client: TcpStream, early: &[u8]) {
        if client.write_all(&self.early).await.is_ok() && self.inside.write_all(early).await.is_ok()
        {
            let _ended = copy_bidirectional(&mut client, &mut self.inside).await;
        }
    }
}

/// `GET /serve/<port>`, whose token has been checked.
pub(crate) async fn wait(
    shared: &Arc<Shared>,
    connection: &Mutex<Connection>,
    request: &Request<Incoming>,
) -> Result<Answer, Answer> {
    let no = |status, why| Err(refusal(status, why));
    let port = request
        .uri()
        .path_and_query()
        .and_then(|target| target.as_str().strip_prefix(PREFIX))
        .and_then(number);
    let owner = sole(request.headers(), OWNER)
        .filter(|owner| owner.len() == 32 && owner.iter().all(u8::is_ascii_hexdigit));
    let upgrade = sole(request.headers(), UPGRADE.as_str()) == Some(PROTOCOL.as_bytes());
    let (Some(port), Some(owner), &Method::GET, true) = (port, owner, request.method(), upgrade)
    else {
        return no(
            StatusCode::BAD_REQUEST,
            "PieCrust does not understand which server this is",
        );
    };
    let ours = |ports: &Ports| ports.offered.values().any(|offered| offered.at == port);
    if port < FIRST_PORT
        || port == shared.port
        || listed(shared, port)
        || ours(&shared.table.lock())
    {
        return no(
            StatusCode::FORBIDDEN,
            "PieCrust refused this port: it is not one for the sandbox",
        );
    }
    admit(shared, connection, &shared.waiting).await?;
    let waiting = match shared.table.wait(port, owner) {
        Ok(waiting) => waiting,
        Err(StatusCode::CONFLICT) => {
            return no(StatusCode::CONFLICT, "another program serves this port");
        }
        Err(_) => return Err(busy()),
    };
    connection.lock().map_err(|_| busy())?.next = Some(Next::Wait(waiting));
    let mut answer = Response::new(Either::Left(Full::default()));
    *answer.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let headers = answer.headers_mut();
    headers.insert(CONNECTION, HeaderValue::from_static("Upgrade"));
    headers.insert(UPGRADE, HeaderValue::from_static(PROTOCOL));
    Ok(answer)
}

/// A port written as a number and in no other way.
fn number(text: &str) -> Option<u16> {
    text.parse()
        .ok()
        .filter(|port: &u16| *port != 0 && port.to_string() == text)
}

/// Whether the policy lets the sandbox reach this port of the real loopback.
fn listed(shared: &Shared, port: u16) -> bool {
    let policy = shared.policy.lock();
    NonZeroU16::new(port)
        .is_some_and(|port| policy.is_ok_and(|policy| policy.loopback_ports().contains(&port)))
}

/// The port that a request to a proxy names, if it is about `localhost` and one that the table
/// or the policy could have. Everything else is not for this module.
pub(crate) fn target<Content>(shared: &Shared, request: &Request<Content>) -> Option<u16> {
    let uri = request.uri();
    let plain = uri.scheme_str() == Some("http");
    if request.method() != Method::CONNECT && !plain {
        return None;
    }
    let authority = uri.authority()?.as_str();
    let is_local = |name: &str| {
        let names = ["localhost", "127.0.0.1", "[::1]"];
        names.iter().any(|local| name.eq_ignore_ascii_case(local))
    };
    let port = match authority.rsplit_once(':') {
        Some((name, port)) if is_local(name) => number(port)?,
        _ if plain && is_local(authority) => 80,
        _ => return None,
    };
    (port != shared.port && (port >= FIRST_PORT || listed(shared, port))).then_some(port)
}

/// A client in the sandbox, with the port that [`target`] has found. It comes through the
/// session's own listener, so the token is still to be checked.
pub(crate) async fn from_inside(
    shared: &Arc<Shared>,
    connection: &Mutex<Connection>,
    request: Request<Incoming>,
    port: u16,
) -> Result<Answer, Answer> {
    shows_proxy_token(shared, request.headers())?;
    admit(shared, connection, &shared.joined).await?;
    let found = match shared.table.take(port).await {
        // The sandbox reaches this one without the proxy too.
        None if listed(shared, port) => {
            let real = TcpStream::connect((Ipv4Addr::LOCALHOST, port));
            let real = timeout(shared.limits.dial_time, real).await;
            real.ok().and_then(Result::ok)
        }
        found => found,
    };
    hand(connection, request, found).await
}

/// Hands a client of the table to the server that was found for it.
pub(crate) async fn hand(
    connection: &Mutex<Connection>,
    request: Request<Incoming>,
    found: Option<TcpStream>,
) -> Result<Answer, Answer> {
    let Some(inside) = found else {
        let message = "PieCrust found no server on this port in the sandbox";
        return Err(refusal(StatusCode::BAD_GATEWAY, message));
    };
    if request.method() == Method::CONNECT {
        let early = Bytes::new();
        let joined = Next::Join(Joined { inside, early });
        connection.lock().map_err(|_| busy())?.next = Some(joined);
        return Ok(Response::new(Either::Left(Full::default())));
    }
    let failed = || refusal(StatusCode::BAD_GATEWAY, "the server gave no answer");
    pass(connection, request, inside).await.ok_or_else(failed)
}

/// The user's own browser, through the listener of one offer.
pub(crate) async fn from_outside(
    shared: &Arc<Shared>,
    connection: &Mutex<Connection>,
    request: Request<Incoming>,
    offered: &Offered,
) -> Result<Answer, Answer> {
    // The name is the secret. It also keeps out a page whose own name resolves to loopback.
    let host = sole(request.headers(), HOST.as_str());
    let named = host.is_some_and(|host| same(host, offered.host.as_bytes()));
    if request.uri().authority().is_some() || !named {
        let reason = "이 주소로는 열 수 없습니다.";
        return Err(git::text(StatusCode::FORBIDDEN, reason));
    }
    admit(shared, connection, &shared.joined).await?;
    let gone = || {
        let reason = "이 서버가 지금은 실행 중이 아니거나 답하지 않았습니다.";
        git::text(StatusCode::BAD_GATEWAY, reason)
    };
    let inside = shared.table.take(offered.port).await.ok_or_else(gone)?;
    pass(connection, request, inside).await.ok_or_else(gone)
}

/// One request to the server and its answer. The connection is over with it, so that nothing
/// that the client sends later goes along: a second request to a proxy has the client's password
/// for the proxy in it. Only a server that answers with `101` gets the connection itself.
async fn pass(
    connection: &Mutex<Connection>,
    mut request: Request<Incoming>,
    inside: TcpStream,
) -> Option<Answer> {
    let path = request.uri().path_and_query().cloned();
    *request.uri_mut() = Uri::from(path.unwrap_or_else(|| PathAndQuery::from_static("/")));
    *request.version_mut() = Version::HTTP_11;
    let upgrades = request.headers().contains_key(UPGRADE);
    strip(request.headers_mut());
    let last = if upgrades { "Upgrade" } else { "close" };
    let headers = request.headers_mut();
    headers.insert(CONNECTION, HeaderValue::from_static(last));

    let (mut sender, exchange) = http1::handshake(TokioIo::new(inside)).await.ok()?;
    let mut driver = JoinSet::new();
    driver.spawn(async move {
        // How it ended shows in the answer or in its absence.
        let _ended = exchange.with_upgrades().await;
    });
    let mut answer = sender.send_request(request).await.ok()?;
    if answer.status() == StatusCode::SWITCHING_PROTOCOLS {
        let taken = hyper::upgrade::on(&mut answer).await.ok()?;
        let taken = taken.downcast::<TokioIo<TcpStream>>().ok()?;
        connection.lock().ok()?.next = Some(Next::Join(Joined {
            inside: taken.io.into_inner(),
            early: taken.read_buf,
        }));
        let (head, _) = answer.into_parts();
        return Some(Response::from_parts(head, Either::Left(Full::default())));
    }
    let (mut head, mut body) = answer.into_parts();
    strip(&mut head.headers);
    let streamed = git::stream("", move |mut to| async move {
        // The connection to the server lives until the last byte has gone out.
        let _driver = driver;
        while let Some(frame) = body.frame().await {
            match frame {
                Ok(frame) => {
                    if to.send(frame).await.is_err() {
                        return;
                    }
                }
                // The client sees an answer that was cut, not one that ended.
                Err(_) => return to.abort(io::ErrorKind::UnexpectedEof.into()),
            }
        }
    });
    Some(Response::from_parts(head, streamed.into_body()))
}

/// Takes out what concerns one connection only, and everything that is meant for a proxy.
fn strip(headers: &mut HeaderMap) {
    let own = |name: &HeaderName| {
        *name == CONNECTION
            || *name == TRANSFER_ENCODING
            || name.as_str() == "keep-alive"
            || name.as_str().starts_with("proxy-")
    };
    let own: Vec<HeaderName> = headers.keys().filter(|name| own(name)).cloned().collect();
    for name in own {
        headers.remove(name);
    }
}

/// Listens on a port that is neither one of the policy, nor served in the sandbox, nor `taken`.
pub(crate) fn listen_apart(
    shared: &Shared,
    taken: impl Fn(u16) -> io::Result<bool>,
) -> io::Result<(Listeners, u16)> {
    // They keep their ports until there is a better one, so that it is not one of theirs.
    let mut set_aside = Vec::new();
    loop {
        let (listeners, at) = listen()?;
        let served = shared.table.lock().served.contains_key(&at);
        if !served && !taken(at)? && !listed(shared, at) {
            return Ok((listeners, at));
        }
        set_aside.push(listeners);
    }
}

/// The servers in the sandbox, for whoever shows them to the user. It keeps nothing open: once
/// the proxy is gone, so is every offer.
#[derive(Debug, Clone)]
pub struct Servers {
    list: watch::Receiver<Vec<Server>>,
    offers: Weak<Offers>,
}

impl Servers {
    pub(crate) fn new(offers: &Arc<Offers>) -> Self {
        Self {
            list: offers.shared.table.servers.subscribe(),
            offers: Arc::downgrade(offers),
        }
    }

    /// Those that run and those that are offered. Their number is bounded, and that one runs is
    /// the word of code in the sandbox.
    pub fn list(&self) -> watch::Receiver<Vec<Server>> {
        self.list.clone()
    }

    /// Opens the server on this port of the sandbox to the user's own browser and says where.
    /// **Only the user may cause this**: a page in their browser reaches the internet and this
    /// machine, and code in the sandbox reaches the page.
    ///
    /// `taken` tells of ports that the new listener must not have. Must be called inside the
    /// runtime of the proxy. The error is [`NotFound`](io::ErrorKind::NotFound) if no server runs
    /// there, and [`QuotaExceeded`](io::ErrorKind::QuotaExceeded) if too many are offered.
    pub fn offer(&self, port: u16, taken: impl Fn(u16) -> io::Result<bool>) -> io::Result<String> {
        let offers = self.offers.upgrade().ok_or(io::ErrorKind::NotFound)?;
        offers.offer(port, taken)
    }

    /// Opens a way out for the pages of a browser. `reader` is for those of the project only.
    /// `taken` tells of ports that its listener must not have. Must be called inside the runtime
    /// of the proxy.
    pub fn pages(
        &self,
        way: Way,
        reader: Reader,
        taken: impl Fn(u16) -> io::Result<bool>,
    ) -> io::Result<Pages> {
        let offers = self.offers.upgrade().ok_or(io::ErrorKind::NotFound)?;
        let (shared, stalled) = (Arc::clone(&offers.shared), offers.stalled.clone());
        Pages::listen(shared, stalled, way, reader, taken)
    }

    /// Ends what [`offer`](Self::offer) began, and every connection that came of it.
    pub fn withdraw(&self, port: u16) {
        if let Some(offers) = self.offers.upgrade() {
            offers.withdraw(port);
        }
    }
}

/// The servers that the user has offered to their own browser. Each has a listener of its own,
/// and everything that came in through it ends when it is withdrawn.
pub(crate) struct Offers {
    shared: Arc<Shared>,
    stalled: watch::Sender<bool>,
    accepting: Mutex<BTreeMap<u16, JoinSet<()>>>,
}

impl fmt::Debug for Offers {
    /// What it shares with the proxy holds the secrets of the session.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Offers").finish_non_exhaustive()
    }
}

impl Offers {
    pub(crate) fn new(shared: Arc<Shared>, stalled: watch::Sender<bool>) -> Self {
        Self {
            shared,
            stalled,
            accepting: Mutex::default(),
        }
    }

    fn offer(&self, port: u16, taken: impl Fn(u16) -> io::Result<bool>) -> io::Result<String> {
        let mut accepting = self.accepting.lock();
        let accepting = accepting.as_mut().map_err(|_| io::ErrorKind::Other)?;
        if accepting.contains_key(&port)
            && let Some(offered) = self.shared.table.lock().offered.get(&port)
        {
            return Ok(offered.address());
        }
        if accepting.len() >= self.shared.limits.served {
            return Err(io::ErrorKind::QuotaExceeded.into());
        }
        let (listeners, at) = listen_apart(&self.shared, taken)?;
        let host = format!("p-{}.localhost:{at}", random::<8>()?);
        let offered = Offered { port, at, host };
        let address = offered.address();

        let mut ports = self.shared.table.lock();
        if !ports.served.contains_key(&port) {
            return Err(io::ErrorKind::NotFound.into());
        }
        ports.offered.insert(port, offered.clone());
        self.shared.table.publish(&ports);
        drop(ports);

        let mut listening = JoinSet::new();
        let (shared, stalled) = (Arc::clone(&self.shared), self.stalled.clone());
        let door = Door::Offered(Arc::new(offered));
        listening.spawn(accept(listeners, stalled, shared, door));
        accepting.insert(port, listening);
        Ok(address)
    }

    fn withdraw(&self, port: u16) {
        let mut accepting = self
            .accepting
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // Dropping the set closes the listener and every connection of it.
        drop(accepting.remove(&port));
        let mut ports = self.shared.table.lock();
        ports.offered.remove(&port);
        self.shared.table.publish(&ports);
    }
}
