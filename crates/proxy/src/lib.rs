//! The sandbox's only way out. One loopback listener per session, on a port the system
//! picks, with these routes:
//!
//! - **LLM**: `POST /llm/<maker>/v1/messages?beta=true`, as pi sends it with the session token as
//!   its API key. The maker must be that of the model that the user has chosen last ([`Makers`]).
//!   `piecrust_policy::llm` decides the request. What it accepts is sent to the API of that maker
//!   as a new request with its real key, and the answer is passed on as it arrives.
//!   What the answer costs is counted on the way ([`Spending`]), and a request that may cost more
//!   than the user allows is not sent.
//! - **`CONNECT`**: a tunnel to port 443 of a host that the policy opens. The name is
//!   resolved here, every address must be public, and the connection goes to an address
//!   that was checked. A host that nobody has decided about is a [`Question`] first. The LLM host is never tunnelled. A tunnel carries TLS and nothing
//!   else, and its hello must name the same host. Tools authenticate with
//!   `Proxy-Authorization`, which they take from [`Proxy::https_proxy`].
//! - **git**: fetch and push for the repositories that the policy lists, which
//!   `piecrust_policy::{git, push}` decide. git is led here by [`Proxy::git_config`]. A push is
//!   stored and is a [`Question`]. With the approval of that very push it is sent once, as a new
//!   request with the user's token.
//! - **Host commands**: `POST /host-command` with the session token as its API key. One that
//!   `piecrust_policy::host_command` understands is a [`Question`]. Nothing runs here: the owner
//!   finds the program, asks, runs it and tells the [`Requester`].
//! - **Web search**: `POST /search`, with the session token as its API key too. It is refused until
//!   the user has turned the search on for this session ([`Search`]). The sandbox gives the words
//!   alone. `piecrust_policy::search` writes a new request to the LLM API for them, and what comes
//!   back are titles, addresses and text.
//! - **Images**: `POST /image`, in the same way ([`Pictures`]). The sandbox gives a description and a
//!   shape. `piecrust_policy::images` writes the request to the image API of the company that the
//!   user has chosen for this, and what comes back is one image.
//! - **MCP**: `POST /mcp/<server>`, with the session token as its API key too. PieCrust speaks
//!   MCP here itself. A call of a tool is a [`Question`]. It goes to the server as a new request
//!   with the user's token once it is approved, or once the owner of the proxy lets one go whose
//!   tool the user has allowed by name.
//! - **The browser**: `POST /browser` in the same way brings a [`PageRequest`].
//!
//! Beside them is the table of the servers in the sandbox (`serve.rs`): `GET /serve/<port>`
//! enters one, and requests to this proxy for `http://localhost:<port>` or with
//! `CONNECT localhost:<port>` lead to it. [`Servers::offer`] shows one to the user's own browser,
//! on a listener of its own.
//!
//! Every request needs the session token and must be free of `Origin`, but for those to a server
//! in the sandbox, which may care about it. A request to
//! any route but `CONNECT` must name this listener in `Host`. Code in the sandbox knows the token; the
//! token keeps out everything else on this machine. The key of a maker never leaves this
//! process except inside TLS to the API of that maker, the git token except inside TLS to GitHub, and the
//! token of an MCP server except inside TLS to that server.
//!
//! With `HTTPS_PROXY` set, curl, cargo, npm, pnpm, pip, Python's urllib and Ruby's open-uri
//! send the token with their first `CONNECT`, and git sends it after the 407 that asks for
//! it. Node reads `HTTPS_PROXY` only with `NODE_USE_ENV_PROXY=1`. A tool that does not read
//! it connects directly, which the sandbox refuses. `docs/evidence/m1b-proxy.md` has what
//! each tool sent.
//!
//! # What a tunnel is checked for
//!
//! One address often serves many sites and picks one by the server name in the TLS hello.
//! `piecrust_policy::tls` reads that name before the host gets a byte, and again in the
//! second hello that a server may ask for. After that both sides are encrypted, and the
//! proxy cannot see:
//!
//! - an HTTP request inside whose `Host` names another site of the same server,
//! - a TLS 1.2 renegotiation that names another host.
//!
//! So a host in the policy opens what its server is willing to serve under that name.
//!
//! By then the client has its `200` and expects TLS, so a refusal is a TLS alert, not a
//! text: 110 for an Encrypted ClientHello, 112 for another name, 109 for none, 47 for one
//! that is repeated, 50 for what is not a hello.
//!
//! **Encrypted ClientHello (RFC 9849) is refused always.** It hides the real name, and a
//! made-up one (GREASE) looks the same. Browsers based on Chromium put one into every
//! hello, and Firefox does by default, so they cannot use this proxy unless it is turned
//! off in them. Chrome shows `ERR_SSL_PROTOCOL_ERROR`. No other tool that was measured
//! sends it.
//!
//! A tunnel ends ten seconds after either side has finished, after ten minutes without a
//! byte, and with the next byte once the user has refused its host.
//!
//! # When it runs out
//!
//! Connections without the token have places of their own, for three seconds each. So have
//! tunnels and requests to the LLM API: one too many waits as long, and gets a 503. When this
//! process has no descriptor left, new connections are closed at once, and [`Proxy::stalled`]
//! tells the owner.
//!
//! ```no_run
//! # async fn example(
//! #     policy: piecrust_policy::Policy,
//! #     private: std::path::PathBuf,
//! #     sign_ins: std::sync::Arc<dyn piecrust_proxy::SignIns>,
//! # ) -> std::io::Result<()> {
//! use std::sync::{Arc, Mutex};
//!
//! use piecrust_policy::cost::Ledger;
//! use piecrust_policy::makers::ANTHROPIC;
//! use piecrust_proxy::{Config, Makers, Outside, Pictures, Proxy, Search, Spending};
//! use secrecy::ExposeSecret;
//!
//! let (questions, mut asked) = tokio::sync::mpsc::channel(4);
//! // This session has no browser, and the agent is told so.
//! let (browser, _) = tokio::sync::mpsc::channel(1);
//! // Every change of what the session has cost is written down before a request is sent.
//! let (spending, news) = Spending::new(Ledger::default(), Arc::new(|kept| Ok(())));
//! // And every web search before it leaves. The user turns it on.
//! let search = Search::new(Some(Vec::new()), Arc::new(|listed| Ok(())));
//! // And every image.
//! let images = Pictures::new(Some(Vec::new()), Arc::new(|listed| Ok(())));
//! // The user has chosen a model of this maker. No other one is reached.
//! let makers = Makers::default();
//! makers.open(&ANTHROPIC, "the user's key".into())?;
//! makers.choose(Some(&ANTHROPIC));
//! let proxy = Proxy::start(Config {
//!     makers: makers.clone(),
//!     git_token: Arc::new(|| Ok(Some("the user's token".into()))),
//!     mcp: Vec::new(),
//!     mcp_token: Arc::new(|_address| Ok(None)),
//!     sign_ins,
//!     policy: Arc::new(Mutex::new(policy)),
//!     packs: private,
//!     questions,
//!     browser,
//!     spending,
//!     search: search.clone(),
//!     images: images.clone(),
//!     outside: Outside::real(),
//! })
//! .await?;
//!
//! // The sandbox may open this one loopback port and no other address.
//! let port = proxy.port();
//! // For pi: where the API of a maker is, and what it sends as its key.
//! let (base_url, api_key) = (proxy.base_url_of(&ANTHROPIC), proxy.token().expose_secret());
//! // For tools, as `HTTPS_PROXY` and `https_proxy`. It holds the token.
//! let https_proxy = proxy.https_proxy();
//! // For git, as a configuration file. It holds the token too.
//! let git_config = proxy.git_config();
//! # let _ = (port, base_url, api_key, https_proxy, git_config);
//!
//! // All the time: whoever drops a question refuses it.
//! while let Some(question) = asked.recv().await {
//!     // ... ask the user ...
//!     # drop(question);
//! }
//!
//! // Beside the session, for as long as it runs: the sandbox has lost its way out.
//! proxy.stalled().await;
//!
//! // Dropping the proxy closes the listener, every tunnel and every request in flight.
//! drop(proxy);
//! # Ok(())
//! # }
//! ```
//!
//! [`Proxy::start`] must be called inside a tokio runtime, and the proxy lives on it.
//!
//! A test of another crate replaces the network and the trusted roots with `Fake`, behind
//! the feature `fake-outside`. `scripts/arch-check.mjs` refuses that feature outside
//! dev-dependencies, a release build with it does not compile, and nothing else can point
//! the proxy at another LLM host.

#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

#[cfg(all(feature = "fake-outside", not(debug_assertions)))]
compile_error!("the feature fake-outside is for tests, and this is a release build");

mod browser;
mod git;
mod host_command;
mod images;
mod llm;
mod mcp;
mod outside;
mod pull;
mod search;
mod serve;
#[cfg(any(test, feature = "fake-outside"))]
mod shelf;
mod socket;
mod spending;
mod switched;
#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests;
mod tunnel;

use std::convert::Infallible;
use std::future::poll_fn;
use std::io;
use std::net::{self, Ipv4Addr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use http_body_util::{Either, Full};
use hyper::body::{Bytes, Incoming};
use hyper::header::{
    AUTHORIZATION, CONTENT_TYPE, HOST, HeaderMap, HeaderValue, ORIGIN, PROXY_AUTHENTICATE,
    PROXY_AUTHORIZATION,
};
use hyper::server::conn::http1::{self, Parts};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use piecrust_policy::Policy;
use piecrust_policy::git::Advertised;
use piecrust_policy::makers::{ANTHROPIC, Maker};
use piecrust_policy::mcp::{AllowedCall, McpCall, Name, Remote};
use secrecy::{ExposeSecret, SecretString};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, interval, timeout};
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::ClientConfig;
use tokio_rustls::rustls::crypto::{CryptoProvider, ring};

pub use crate::browser::{PageRequest, Pages, Reader, Way};
pub use crate::git::{Client, HeldPush};
pub use crate::host_command::{CommandQuestion, Requester};
pub use crate::images::{KeepPictures, Pictures};
pub use crate::llm::{Makers, Models};
pub use crate::mcp::held::{Caller, HeldCall};
pub use crate::mcp::oauth::{Ready as SignInReady, SignIns, Step as SignInStep};
pub use crate::mcp::upstream::CallEnd;
pub use crate::mcp::{
    Known as McpKnown, McpToken, PREFIX as MCP_PREFIX, Servers as McpServers, State as McpState,
    Token as McpTokenState,
};
pub use crate::outside::Outside;
#[cfg(any(test, feature = "fake-outside"))]
pub use crate::outside::{Clocks, Fake};
pub use crate::pull::{Form as PullForm, Looked, Opening, Pulls, Wanted as WantedPull};
pub use crate::search::{KeepSearches, Search};
pub use crate::serve::{Server, Servers};
#[cfg(any(test, feature = "fake-outside"))]
pub use crate::shelf::Shelf;
use crate::socket::Socket;
pub use crate::spending::{Account, Keep, News, Spending};
pub use crate::switched::{KeepList, Switch};
pub use crate::tunnel::HostQuestion;
use crate::tunnel::Tunnel;

/// The user's token for GitHub, `None` if there is none, or why it cannot be read. It is sent to
/// `github.com` with git's requests for a repository that the policy lists, and to
/// `api.github.com` with what the user causes in [`Pulls`]. Nowhere else.
///
/// The first such request of a session asks for it, once and on a thread of its own: the system
/// may put a question before the user.
pub type GitToken = Arc<dyn Fn() -> Result<Option<SecretString>, String> + Send + Sync>;

/// What one session's proxy works with. It has no `Debug`, so nothing can print its secrets.
pub struct Config {
    /// Whose models the user has chosen, with the user's keys.
    pub makers: Makers,
    pub git_token: GitToken,
    /// The remote MCP servers of the session. The request target of each is [`MCP_PREFIX`] and
    /// its name.
    pub mcp: Vec<(Name, Remote)>,
    pub mcp_token: McpToken,
    /// Where the user's sign-ins at MCP servers are kept.
    pub sign_ins: Arc<dyn SignIns>,
    /// The session's policy. The proxy reads it for every tunnel, so a host that the
    /// session approves or refuses later counts from then on.
    pub policy: Arc<Mutex<Policy>>,
    /// A directory that nothing in a sandbox can reach. The packs of waiting pushes are stored
    /// in it, two of at most 2 GiB.
    pub packs: PathBuf,
    /// Where the proxy asks. Once the other end is dropped, everything that would be asked
    /// about is refused.
    pub questions: mpsc::Sender<Question>,
    /// Where the agent's requests for its browser go. Once the other end is dropped, there is none.
    pub browser: mpsc::Sender<PageRequest>,
    /// What the user pays for, and what that has cost.
    pub spending: Spending,
    /// Whether the agent may search the web, and what it has searched for.
    pub search: Search,
    /// Whether the agent may have images made, and which ones it had.
    pub images: Pictures,
    pub outside: Outside,
}

/// Something that only the user can allow, or has allowed by name. The request in the sandbox waits for as long as
/// this lives, and is refused when it is dropped.
#[derive(Debug)]
#[must_use]
pub enum Question {
    Push(Box<HeldPush>),
    Command(CommandQuestion),
    Host(HostQuestion),
    Mcp(Box<HeldCall<McpCall>>),
    /// The user is not asked about this one: they have allowed its tool by name. Whoever takes it
    /// decides whether it goes out now, and tells the user of it.
    AllowedMcp(Box<HeldCall<AllowedCall>>),
}

/// A running proxy. Dropping it stops it.
#[derive(Debug)]
pub struct Proxy {
    port: u16,
    token: SecretString,
    git_config: SecretString,
    stalled: watch::Receiver<bool>,
    models: llm::Models,
    mcp: mcp::Servers,
    pulls: pull::Pulls,
    offers: Arc<serve::Offers>,
    /// The task that accepts connections. It owns every connection's task, and dropping
    /// a `JoinSet` stops its tasks.
    _accepting: JoinSet<()>,
    /// Its other end is [`Shared::proxy`].
    _here: watch::Sender<()>,
}

/// Bounds on what one session's sandbox can make this process hold.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// Connections that have not shown the token yet. More wait in the system's queue. Any
    /// program on this machine can take one of these places, for `head_time` at most, so
    /// there are as many as macOS lets wait in that queue: one round of them delays pi.
    pending: usize,
    /// Tunnels at once, and requests to the LLM API at once. They do not share their places,
    /// so that a tool with many connections cannot keep pi from the LLM. One more waits for
    /// `head_time` and is then refused.
    tunnels: usize,
    requests: usize,
    /// Requests of git at once, waiting pushes among them.
    git: usize,
    /// Pushes at once whose pack is stored. One more is refused.
    pushes: usize,
    /// The request line and all headers.
    head_bytes: usize,
    headers: usize,
    /// For the head to arrive, for a place, and for a client to leave after its answer.
    head_time: Duration,
    /// From the head to the last byte of the body, waiting for memory included.
    body_time: Duration,
    /// The same for a push: git packs while it sends, and a pack can have 2 GiB.
    push_time: Duration,
    /// From one question about a push or a host command to the next one, which waits for its
    /// turn. Each can be taken back and sent again at any time, and shows in every UI.
    question_pause: Duration,
    /// Host commands at once, waiting and running.
    commands: usize,
    /// Requests of MCP at once, waiting calls among them.
    mcp: usize,
    /// Calls at once that the user is asked about, until they end.
    mcp_asked: usize,
    /// Calls at once to one server that need no question. One more is refused, so none waits for
    /// a place while the user stops the session.
    mcp_allowed: usize,
    /// For a server to name its revision and all its tools.
    mcp_list_time: Duration,
    /// For a server to answer a call, and the bytes of the answer.
    mcp_call_time: Duration,
    mcp_answer: usize,
    /// For a request about a sign-in, its connection included.
    sign_in_request: Duration,
    /// After a login server was asked for a token, before a call can have it asked again. It grows
    /// while asking is in vain.
    refresh_pause: Duration,
    /// For a whole sign-in, from the user's press on.
    sign_in: Duration,
    /// For how long a cancellation is kept that came ahead of its call.
    mcp_early: Duration,
    /// Ports of servers in the sandbox, connections that wait for a client of one port, and
    /// clients with a server, wherever they come from. Servers wait and clients come from the
    /// sandbox too, so none of them shares a place with the tunnels or the LLM API.
    served: usize,
    waiting: usize,
    joined: usize,
    /// How long a port without a waiting connection is kept for the server that had it.
    kept: Duration,
    /// Connections to all offered servers together that have not named one yet.
    strangers: usize,
    /// Connections of the browser for the pages of one [`Way`].
    pages: usize,
    /// Files of the workspace that pages get at once, each held whole until it is sent, and how
    /// long one more waits for a place.
    files: usize,
    file_time: Duration,
    /// From one sign of life to the next while a host command or an MCP call waits or runs.
    breath: Duration,
    /// How long GitHub may take nothing or say nothing during a request.
    git_idle: Duration,
    /// For an answer of the API of GitHub, and its bytes. And the bytes of a log.
    api_time: Duration,
    api_answer: usize,
    log_answer: usize,
    /// From one reading of the same CI to the next, by itself and after a press of the user.
    ci_pause: Duration,
    ci_press: Duration,
    /// How long the LLM API may be silent from the moment in which a request goes out, and how long
    /// a client may not read its answer. pi has no such limit of its own, because a request can
    /// wait here before it goes out. An answer that goes on may take longer than that in all.
    api_silence: Duration,
    /// For the LLM API to answer a web search, and the bytes of the answer.
    search_time: Duration,
    search_answer: usize,
    /// The same for an image.
    image_time: Duration,
    image_answer: usize,
    /// Request bodies held at once, in KiB, read or about to be read.
    bodies_kib: usize,
    /// Resolving a name and connecting, and again for the TLS handshake.
    dial_time: Duration,
    /// How long a tunnel stays once one of its sides has finished. The other side may still
    /// have an answer on its way.
    tunnel_grace: Duration,
    /// How long a tunnel stays without a byte in either direction. A git server is silent
    /// while it packs, and tools keep connections for their next request.
    tunnel_idle: Duration,
    /// How long accepting may fail before the owner of the proxy hears of it.
    stall_time: Duration,
}

impl Limits {
    /// A connection takes one descriptor, and one more to the outside once it has a place:
    /// 128 + 2 * (128 + 32 + 16) = 480. A push has its pack too, and its connection to GitHub
    /// may outlive its client: 2 * 2 more. A host command has its connection and three for the
    /// program: 8 * 4 more. A request of MCP has its connection and one to the server: 32 * 2
    /// more. Servers in the sandbox wait with 32 * 8, their clients have two each, 2 * 128, and an
    /// offered one has three for its listener: 32 * 3, and 32 strangers. Pages of the project and
    /// of the web have two for each connection and three for their listener: 2 * (2 * 64 + 3). A
    /// sign-in has a listener, 16 visitors and one request: 18 more. The API of GitHub has one.
    /// That is 1,501 in all.
    /// macOS gives a process 256 for everything, so its
    /// owner has to raise that first, as `piecrust_sandbox::harden_process` does. With too few
    /// of them the proxy goes on as [`Proxy::stalled`] says.
    const PRODUCT: Self = Self {
        pending: 128,
        tunnels: 128,
        requests: 32,
        git: 16,
        pushes: 2,
        head_bytes: 16 << 10,
        headers: 64,
        head_time: Duration::from_secs(3),
        body_time: Duration::from_secs(60),
        push_time: Duration::from_secs(600),
        question_pause: Duration::from_secs(5),
        commands: 8,
        mcp: 32,
        mcp_asked: 8,
        mcp_allowed: 4,
        mcp_list_time: Duration::from_secs(60),
        mcp_call_time: Duration::from_secs(600),
        mcp_answer: 8 << 20,
        sign_in_request: Duration::from_secs(10),
        refresh_pause: Duration::from_secs(60),
        sign_in: Duration::from_secs(600),
        mcp_early: Duration::from_secs(10),
        served: 32,
        waiting: 8,
        joined: 128,
        kept: Duration::from_secs(1),
        strangers: 32,
        pages: 64,
        files: 8,
        file_time: Duration::from_secs(10),
        breath: Duration::from_secs(60),
        git_idle: Duration::from_secs(300),
        api_time: Duration::from_secs(10),
        api_answer: 2 << 20,
        log_answer: 8 << 20,
        ci_pause: Duration::from_secs(30),
        ci_press: Duration::from_secs(3),
        api_silence: Duration::from_secs(300),
        search_time: Duration::from_secs(120),
        search_answer: 4 << 20,
        image_time: Duration::from_secs(180),
        image_answer: 16 << 20,
        bodies_kib: 64 << 10,
        dial_time: Duration::from_secs(10),
        tunnel_grace: Duration::from_secs(10),
        tunnel_idle: Duration::from_secs(600),
        stall_time: Duration::from_secs(5),
    };

    /// How long an honest call of an MCP tool can take apart from the time in which the user
    /// thinks: until its turn to be asked about has come behind every other question, to start a
    /// session with the server again, and to be answered. Each contact also connects. For a new
    /// token another session may have to be done with its own first.
    const fn mcp_time(&self) -> Duration {
        let mut time = self.mcp_list_time.as_secs() + self.mcp_call_time.as_secs();
        time += 3 * self.sign_in_request.as_secs();
        time += 2 * 3 * self.dial_time.as_secs();
        let mut others = self.mcp_asked + self.commands + self.pushes;
        while others > 0 {
            time += self.question_pause.as_secs();
            others -= 1;
        }
        Duration::from_secs(time)
    }
}

/// How long pi has to wait for a call of an MCP tool beside the time that the user takes to
/// answer. With less, pi gives up on a call that was approved in the last moment.
pub const MCP_TIME: Duration = Limits::PRODUCT.mcp_time();

struct Shared {
    port: u16,
    token: SecretString,
    /// The one `Proxy-Authorization` that is accepted, and the one `Authorization` of git.
    proxy_authorization: SecretString,
    makers: Makers,
    git_token: GitToken,
    /// The token for GitHub, once somebody has asked for it.
    git_authorization: OnceLock<watch::Receiver<Option<git::Authorization>>>,
    policy: Arc<Mutex<Policy>>,
    models: llm::Models,
    outside: Outside,
    tls: TlsConnector,
    limits: Limits,
    tunnels: Arc<Semaphore>,
    requests: Arc<Semaphore>,
    bodies: Semaphore,
    git: Arc<Semaphore>,
    pushes: Arc<Semaphore>,
    commands: Arc<Semaphore>,
    mcp: mcp::Remotes,
    mcp_token: McpToken,
    sign_ins: Arc<dyn SignIns>,
    desk: mcp::oauth::Desk,
    mcp_places: Arc<Semaphore>,
    mcp_asked: Arc<Semaphore>,
    table: Arc<serve::Table>,
    waiting: Arc<Semaphore>,
    joined: Arc<Semaphore>,
    strangers: Arc<Semaphore>,
    /// When the next push or host command may be asked about.
    next_question: Mutex<Instant>,
    /// What GitHub listed in this session.
    advertised: Mutex<Advertised>,
    packs: PathBuf,
    questions: mpsc::Sender<Question>,
    browser: mpsc::Sender<PageRequest>,
    /// Closed once the [`Proxy`] is dropped, for what no connection's task owns.
    proxy: watch::Receiver<()>,
    spending: Spending,
    search: Search,
    images: Pictures,
}

/// What a connection holds while its one request is answered.
struct Connection {
    client: Socket,
    /// Its place among those that have yet to show the token, and then among the others.
    place: OwnedSemaphorePermit,
    /// Whether it has shown the token.
    known: bool,
    /// What it is for once it has its answer.
    next: Option<Next>,
}

enum Next {
    Tunnel(Tunnel),
    /// The same, unread.
    Relay(Tunnel),
    Wait(serve::Waiting),
    Join(serve::Joined),
}

/// Which listener a connection has come to.
#[derive(Clone)]
enum Door {
    /// The session's, the only one that the sandbox reaches.
    Session,
    /// One for the user's own browser, with one server behind it.
    Offered(Arc<serve::Offered>),
    /// One for the browser that shows pages.
    Pages(Arc<browser::Pass>),
}

/// An answer to the client: whole, or passed on as it comes.
type Answer = Response<Either<Full<Bytes>, git::Stream>>;

impl Proxy {
    /// Listens on a loopback port that the system picks, with a new session token.
    pub async fn start(config: Config) -> io::Result<Self> {
        Self::start_with(config, Limits::PRODUCT).await
    }

    async fn start_with(config: Config, limits: Limits) -> io::Result<Self> {
        let (listeners, port) = listen()?;
        let token = random::<32>()?;

        let tls =
            ClientConfig::builder_with_provider(provider()).with_safe_default_protocol_versions();
        let mut tls = tls
            .map_err(io::Error::other)?
            .with_root_certificates(config.outside.roots()?)
            .with_no_client_auth();
        tls.alpn_protocols = vec![b"http/1.1".to_vec()];

        let models = llm::Models::default();
        let (here, proxy) = watch::channel(());
        let shared = Arc::new(Shared {
            port,
            proxy_authorization: format!(
                "Basic {}",
                base64(format!("piecrust:{token}").as_bytes())
            )
            .into(),
            token: token.clone().into(),
            makers: config.makers,
            git_token: config.git_token,
            git_authorization: OnceLock::new(),
            policy: config.policy,
            models: models.clone(),
            outside: config.outside,
            tls: TlsConnector::from(Arc::new(tls)),
            limits,
            tunnels: Arc::new(Semaphore::new(limits.tunnels)),
            requests: Arc::new(Semaphore::new(limits.requests)),
            bodies: Semaphore::new(limits.bodies_kib),
            git: Arc::new(Semaphore::new(limits.git)),
            pushes: Arc::new(Semaphore::new(limits.pushes)),
            commands: Arc::new(Semaphore::new(limits.commands)),
            mcp: mcp::remotes(config.mcp, limits.mcp_allowed),
            mcp_token: config.mcp_token,
            sign_ins: config.sign_ins,
            desk: mcp::oauth::Desk::new(),
            mcp_places: Arc::new(Semaphore::new(limits.mcp)),
            mcp_asked: Arc::new(Semaphore::new(limits.mcp_asked)),
            table: Arc::new(serve::Table::new(limits)),
            waiting: Arc::new(Semaphore::new(limits.served * limits.waiting)),
            joined: Arc::new(Semaphore::new(limits.joined)),
            strangers: Arc::new(Semaphore::new(limits.strangers)),
            next_question: Mutex::new(Instant::now()),
            advertised: Mutex::default(),
            packs: config.packs,
            questions: config.questions,
            browser: config.browser,
            proxy,
            spending: config.spending,
            search: config.search,
            images: config.images,
        });
        let mcp = mcp::Servers::new(&shared);
        let pulls = pull::Pulls::new(&shared);
        let git_config = git::config(port, shared.proxy_authorization.expose_secret());
        let (tell, stalled) = watch::channel(false);
        let mut accepting = JoinSet::new();
        let offers = Arc::new(serve::Offers::new(Arc::clone(&shared), tell.clone()));
        accepting.spawn(accept(listeners, tell, shared, Door::Session));
        Ok(Self {
            port,
            token: token.into(),
            git_config,
            stalled,
            models,
            mcp,
            pulls,
            offers,
            _accepting: accepting,
            _here: here,
        })
    }

    /// The loopback port. It is the one address the sandbox may connect to.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The session token: what pi is given as its API key.
    pub fn token(&self) -> &SecretString {
        &self.token
    }

    /// Waits until connections could not be accepted for five seconds, which means that this
    /// process has run out of descriptors and the sandbox has lost its way out. Once that has
    /// happened, every later call returns at once.
    ///
    /// The owner decides what follows, and ending the session is the safe answer. Until the
    /// proxy is dropped it keeps its port, closes new connections at once instead of letting
    /// them wait, and serves again if descriptors come back.
    pub async fn stalled(&self) {
        let mut stalled = self.stalled.clone();
        // An error means that the task which accepts is gone. To the owner that is the same.
        let _told = stalled.wait_for(|stalled| *stalled).await;
    }

    /// The models that were asked. It goes on as the proxy does.
    pub fn models(&self) -> llm::Models {
        self.models.clone()
    }

    /// What is known of the remote MCP servers. It goes on as the proxy does.
    pub fn mcp(&self) -> mcp::Servers {
        self.mcp.clone()
    }

    /// Where the user opens pull requests and reads CI. It goes on as the proxy does.
    pub fn pulls(&self) -> Pulls {
        self.pulls.clone()
    }

    /// The servers in the sandbox.
    pub fn servers(&self) -> Servers {
        Servers::new(&self.offers)
    }

    /// Where code in the sandbox finds this proxy.
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The base URL of the API of this maker as pi must see it.
    pub fn base_url_of(&self, maker: &Maker) -> String {
        format!("{}{}{}", self.base_url(), llm::PREFIX, maker.id)
    }

    /// A git configuration file for the sandbox. It leads every address of GitHub to this
    /// proxy, with the session token. Without it git reaches GitHub in no way.
    pub fn git_config(&self) -> &SecretString {
        &self.git_config
    }

    /// The value of `HTTPS_PROXY` and `https_proxy` for tools in the sandbox. It holds
    /// the token, which tools send as `Proxy-Authorization`.
    pub fn https_proxy(&self) -> SecretString {
        format!(
            "http://piecrust:{}@127.0.0.1:{}",
            self.token.expose_secret(),
            self.port
        )
        .into()
    }
}

/// A listener and two copies of it.
type Listeners = (net::TcpListener, TcpListener, net::TcpListener);

/// Listens on a loopback port that the system picks.
fn listen() -> io::Result<(Listeners, u16)> {
    let listener = net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let incoming = listener.try_clone()?;
    // On Windows a copy does not take this over, and would block the whole thread.
    incoming.set_nonblocking(true)?;
    let incoming = TcpListener::from_std(incoming)?;
    let spare = listener.try_clone()?;
    Ok(((listener, incoming, spare), port))
}

/// This many bytes that nobody can guess, in hexadecimal.
fn random<const BYTES: usize>() -> io::Result<String> {
    let mut random = [0u8; BYTES];
    let filled = provider().secure_random.fill(&mut random);
    filled.map_err(|_| io::Error::other("the system gave no random bytes"))?;
    Ok(random.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Accepts connections for as long as the proxy lives. Without `listener` another program
/// could take the port, and would be sent the token. `incoming` and `spare` are copies of it.
async fn accept(
    (listener, incoming, spare): Listeners,
    stalled: watch::Sender<bool>,
    shared: Arc<Shared>,
    door: Door,
) {
    let places = match door {
        Door::Session => Arc::new(Semaphore::new(shared.limits.pending)),
        Door::Offered(_) => Arc::clone(&shared.strangers),
        Door::Pages(ref pass) => Arc::clone(&pass.places),
    };
    let mut connections = JoinSet::new();
    let mut spare = Some(spare);
    loop {
        // A place first: without one, a client waits in the system's queue and costs nothing.
        let Ok(place) = places.clone().acquire_owned().await else {
            return;
        };
        while connections.try_join_next().is_some() {}
        let stream = match incoming.accept().await {
            Ok((stream, _)) => stream,
            Err(_) => {
                let limit = shared.limits.stall_time;
                match shortage(&listener, &mut spare, &stalled, limit).await {
                    Some(stream) => stream,
                    None => continue,
                }
            }
        };
        drop(connections.spawn(serve(shared.clone(), stream, place, door.clone())));
    }
}

/// Runs from a failure to accept until accepting works again, and gives back the connection
/// that showed it, if one did. The failure is nearly always that this process has no
/// descriptor left. Nothing tells when one comes back, so it looks at intervals.
///
/// What arrives meanwhile would wait in the system's queue for an answer that nobody writes,
/// at least on Linux: macOS closes what it cannot accept. `spare` holds a descriptor for this
/// moment. It is given up to accept each one and close it, and taken back at once, because
/// the rest of the process wants it too.
async fn shortage(
    listener: &net::TcpListener,
    spare: &mut Option<net::TcpListener>,
    stalled: &watch::Sender<bool>,
    limit: Duration,
) -> Option<TcpStream> {
    let began = Instant::now();
    let mut look = interval(Duration::from_millis(50));
    loop {
        look.tick().await;
        // Room for the spare is not enough: a connection needs a descriptor too.
        *spare = spare.take().or_else(|| listener.try_clone().ok());
        let room = spare.is_some() && listener.try_clone().is_ok();
        if !room {
            *spare = None;
        }
        // As many as the system's queue holds, and then another look. Nothing here waits:
        // whether there is room must still be true for each connection.
        for _ in 0..128 {
            match listener.accept() {
                Ok((stream, _)) if room => {
                    stream.set_nonblocking(true).ok()?;
                    return TcpStream::from_std(stream).ok();
                }
                Ok(closed) => drop(closed),
                Err(error) if room && error.kind() == io::ErrorKind::WouldBlock => return None,
                Err(_) => break,
            }
        }
        *spare = spare.take().or_else(|| listener.try_clone().ok());
        if began.elapsed() >= limit {
            stalled.send_replace(true);
        }
    }
}

/// One connection, one request. A second request on the same connection is never read.
async fn serve(shared: Arc<Shared>, stream: TcpStream, place: OwnedSemaphorePermit, door: Door) {
    let client = Socket::new(stream);
    let state = Mutex::new(Connection {
        client: client.clone(),
        place,
        known: false,
        next: None,
    });
    let service = service_fn(|request| Box::pin(answer(&shared, &state, &door, request)));
    let mut connection = http1::Builder::new()
        .keep_alive(false)
        .max_buf_size(shared.limits.head_bytes)
        .max_headers(shared.limits.headers)
        .timer(TokioTimer::new())
        .header_read_timeout(shared.limits.head_time)
        .serve_connection(TokioIo::new(client), service);
    // hyper answers, well or not, and gives the socket back unclosed.
    let _answered = poll_fn(|context| connection.poll_without_shutdown(context)).await;
    let Parts { io, read_buf, .. } = connection.into_parts();
    drop(io);

    // The place is held until this function returns. A client without the token is not worth
    // waiting for: any program could sit on the places for asking.
    let Ok(state) = state.into_inner() else {
        return;
    };
    let Some(client) = state.client.into_inner() else {
        return;
    };
    match state.next {
        Some(Next::Tunnel(tunnel)) => tunnel.carry(&shared, client, &read_buf).await,
        Some(Next::Relay(tunnel)) => tunnel.carry_unread(&shared, client, &read_buf).await,
        // It gives the place back as soon as the connection is somebody else's.
        Some(Next::Wait(waiting)) => return waiting.carry(client, &read_buf, state.place).await,
        Some(Next::Join(joined)) => joined.carry(client, &read_buf).await,
        None if state.known => leave(&shared.limits, client).await,
        None => {}
    }
    drop(state.place);
}

/// Closing while the client still sends resets the connection, and the answer can be lost
/// with it. So the client is told that nothing more comes, and what it sends is read and
/// dropped until it leaves, for a bounded time.
async fn leave(limits: &Limits, mut client: TcpStream) {
    let leaving = async {
        client.shutdown().await?;
        tokio::io::copy(&mut client, &mut tokio::io::sink()).await
    };
    let _left = timeout(limits.head_time, leaving).await;
}

async fn answer(
    shared: &Arc<Shared>,
    connection: &Mutex<Connection>,
    door: &Door,
    request: Request<Incoming>,
) -> Result<Answer, Infallible> {
    let answer = match door {
        Door::Session => route(shared, connection, request).await,
        Door::Offered(offered) => serve::from_outside(shared, connection, request, offered).await,
        Door::Pages(pass) => browser::from_page(shared, connection, request, pass).await,
    };
    Ok(answer.unwrap_or_else(|refused| refused))
}

async fn route(
    shared: &Arc<Shared>,
    connection: &Mutex<Connection>,
    request: Request<Incoming>,
) -> Result<Answer, Answer> {
    if let Some(port) = serve::target(shared, &request) {
        return serve::from_inside(shared, connection, request, port).await;
    }
    // A browser adds `Origin` to what a page makes it send. Nothing in the sandbox does.
    if request.headers().contains_key(ORIGIN) {
        return Err(refusal(
            StatusCode::FORBIDDEN,
            "PieCrust refused this request: it has an Origin",
        ));
    }
    let other_host = || {
        refusal(
            StatusCode::FORBIDDEN,
            "PieCrust refused this request: its Host is another one",
        )
    };

    if request.method() == Method::CONNECT {
        let authority = request
            .uri()
            .authority()
            .map(|authority| authority.as_str().to_owned());
        let authority = authority.ok_or_else(other_host)?;
        // `Host` repeats the target, with the port or as Node's fetch does without it,
        // or is left out as in HTTP/1.0.
        let repeats = |host: &HeaderValue| {
            let without_port = authority.strip_suffix(":443");
            [Some(authority.as_str()), without_port]
                .into_iter()
                .flatten()
                .any(|target| host.as_bytes().eq_ignore_ascii_case(target.as_bytes()))
        };
        let mut hosts = request.headers().get_all(HOST).iter();
        let host = hosts.next();
        if hosts.next().is_some() || host.is_some_and(|host| !repeats(host)) {
            return Err(other_host());
        }
        shows_proxy_token(shared, request.headers())?;
        admit(shared, connection, &shared.tunnels).await?;
        let opened = tunnel::connect(shared, &authority).await?;
        // The tunnel runs on this connection once hyper has written the answer.
        connection.lock().map_err(|_| busy())?.next = Some(Next::Tunnel(opened));
        return Ok(Response::new(Either::Left(Full::default())));
    }

    // This listener by its address, as pi was told it. A name that resolves to it does
    // not count: that is how a page in a browser reaches loopback.
    let here = format!("127.0.0.1:{}", shared.port);
    if sole(request.headers(), HOST.as_str()) != Some(here.as_bytes()) {
        return Err(other_host());
    }
    let is_git = |path: &str| path.starts_with(piecrust_policy::git::PREFIX);
    if request.uri().authority().is_none() && is_git(request.uri().path()) {
        let given = sole(request.headers(), AUTHORIZATION.as_str());
        let expected = shared.proxy_authorization.expose_secret().as_bytes();
        // Not a 401, which would make git ask for a user name.
        if !given.is_some_and(|given| same(given, expected)) {
            let reason = "this needs the token of the session";
            return Err(git::text(StatusCode::FORBIDDEN, reason));
        }
        let place = admit(shared, connection, &shared.git).await;
        let busy = "too many git requests are open";
        place.map_err(|_| git::text(StatusCode::SERVICE_UNAVAILABLE, busy))?;
        return git::forward(shared, request).await;
    }
    // pi has a client for each kind of API, and not each sends its key like the one for Claude.
    let (name, start) =
        llm::asked(request.uri()).map_or(ANTHROPIC.key, |(maker, _)| maker.way.key_from_pi());
    let given = sole(request.headers(), name);
    let given = given.and_then(|given| given.strip_prefix(start.as_bytes()));
    if !given.is_some_and(|given| same(given, shared.token.expose_secret().as_bytes())) {
        return Err(refusal(
            StatusCode::UNAUTHORIZED,
            &format!("PieCrust needs the session token as {name}"),
        ));
    }
    if request.uri() == host_command::TARGET {
        admit(shared, connection, &shared.commands).await?;
        return host_command::ask(shared, request).await;
    }
    if request.uri() == browser::TARGET {
        admit(shared, connection, &shared.commands).await?;
        return browser::ask(shared, request).await;
    }
    if request.uri().path().starts_with(mcp::PREFIX) {
        admit(shared, connection, &shared.mcp_places).await?;
        return mcp::serve(shared, request).await;
    }
    if request.uri().path().starts_with(serve::PREFIX) {
        return serve::wait(shared, connection, &request).await;
    }
    admit(shared, connection, &shared.requests).await?;
    // They are requests to the API of a maker too.
    if request.uri() == search::TARGET {
        return search::ask(shared, request).await;
    }
    if request.uri() == images::TARGET {
        return images::ask(shared, request).await;
    }
    let client = connection.lock().map_err(|_| busy())?.client.clone();
    llm::forward(shared, &client, request).await
}

/// Whether a request to a proxy has the session token.
fn shows_proxy_token(shared: &Shared, headers: &HeaderMap) -> Result<(), Answer> {
    let given = sole(headers, PROXY_AUTHORIZATION.as_str());
    let expected = shared.proxy_authorization.expose_secret().as_bytes();
    if given.is_some_and(|given| same(given, expected)) {
        return Ok(());
    }
    // curl and git send the token only after this answer asks for it.
    let message = "PieCrust needs the session token as Proxy-Authorization";
    Err(refusal(StatusCode::PROXY_AUTHENTICATION_REQUIRED, message))
}

/// Moves a connection that has shown the token to one of `places`.
async fn admit(
    shared: &Shared,
    connection: &Mutex<Connection>,
    places: &Arc<Semaphore>,
) -> Result<(), Answer> {
    connection.lock().map_err(|_| busy())?.known = true;
    let place = timeout(shared.limits.head_time, places.clone().acquire_owned()).await;
    let place = place.map_err(|_| busy())?.map_err(|_| busy())?;
    connection.lock().map_err(|_| busy())?.place = place;
    Ok(())
}

fn busy() -> Answer {
    refusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "PieCrust refused this request: too many others are open",
    )
}

/// TLS and random bytes from ring.
#[expect(
    deprecated,
    reason = "rustls prefers aws-lc-rs for its post-quantum key exchange; ring needs no C library build"
)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}

/// The value of a header that is there exactly once.
fn sole<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a [u8]> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    values.next().is_none().then_some(value.as_bytes())
}

/// Whether two secrets are equal, in a time that depends on their lengths only.
fn same(given: &[u8], expected: &[u8]) -> bool {
    let differing = given
        .iter()
        .zip(expected)
        .fold(0, |differing, (a, b)| differing | (a ^ b));
    given.len() == expected.len() && differing == 0
}

/// Base64 with padding, as RFC 7617 has tools write `user:password` for a proxy.
fn base64(bytes: &[u8]) -> String {
    let symbol = |six: u32| match u8::try_from(six & 63) {
        Ok(upper @ 0..=25) => b'A' + upper,
        Ok(lower @ 26..=51) => b'a' + lower - 26,
        Ok(digit @ 52..=61) => b'0' + digit - 52,
        Ok(62) => b'+',
        _ => b'/',
    };
    let mut text = String::new();
    for group in bytes.chunks(3) {
        let bits = group
            .iter()
            .fold(0u32, |bits, byte| bits << 8 | u32::from(*byte));
        // Three bytes are four symbols. A short last group is filled up with zero bits,
        // and its symbols that hold no byte are written as `=`.
        let bits = bits << (8 * (3 - group.len()));
        for place in 0..4 {
            let padding = place > group.len();
            text.push(if padding {
                '='
            } else {
                char::from(symbol(bits >> (18 - 6 * place)))
            });
        }
    }
    text
}

/// An answer made here, in the form of the LLM API's own errors, which pi shows as they
/// are. `message` is this crate's text: no secret, no address and nothing from upstream.
fn refusal(status: StatusCode, message: &str) -> Answer {
    let kind = match status {
        StatusCode::BAD_REQUEST => "invalid_request_error",
        StatusCode::UNAUTHORIZED | StatusCode::PROXY_AUTHENTICATION_REQUIRED => {
            "authentication_error"
        }
        StatusCode::FORBIDDEN => "permission_error",
        StatusCode::NOT_FOUND => "not_found_error",
        StatusCode::PAYLOAD_TOO_LARGE => "request_too_large",
        StatusCode::TOO_MANY_REQUESTS => "rate_limit_error",
        _ => "api_error",
    };
    // A name from the request is in some messages. `policy::llm` cuts it down to letters,
    // digits and four signs; this keeps the JSON whole whatever a later message holds.
    let message: String = message
        .chars()
        .filter(|c| !matches!(c, '"' | '\\') && !c.is_control())
        .collect();
    let body = format!(r#"{{"type":"error","error":{{"type":"{kind}","message":"{message}"}}}}"#);
    let mut answer = Response::new(Either::Left(Full::new(Bytes::from(body))));
    *answer.status_mut() = status;
    answer
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    if status == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
        let basic = HeaderValue::from_static(r#"Basic realm="piecrust""#);
        answer.headers_mut().insert(PROXY_AUTHENTICATE, basic);
    }
    answer
}
