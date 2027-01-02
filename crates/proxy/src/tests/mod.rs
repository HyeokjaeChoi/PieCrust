//! The proxy between a client that writes raw bytes and an outside that is all in the test.
//!
//! Expected values are constants, never output of the crate. Each name says what is
//! broken when the test fails.

mod ask;
mod browser;
mod budget;
mod decisions;
mod git;
mod host_command;
mod hostile;
mod images;
#[cfg(unix)]
mod listener;
mod llm;
mod makers;
mod mcp;
mod oauth;
mod pull;
mod push;
mod search;
mod serve;
mod spending;
mod spending_replay;
mod tunnel;

use std::hash::{BuildHasher, RandomState};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use piecrust_policy::Policy;
use piecrust_policy::approval::{Action, Answer, Approved, Effect, Event, UiId, step};
use piecrust_policy::cost::{Kept, Ledger};
use piecrust_policy::domain::Host;
use piecrust_policy::images::Pictured;
use piecrust_policy::makers::ANTHROPIC;
use piecrust_policy::mcp::{Address, Name, Remote};
use piecrust_policy::path::PathFlavor;
use piecrust_policy::recovery::{read, recover};
use piecrust_policy::search::Searched;
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use secrecy::ExposeSecret;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::CryptoProvider;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::server::TlsStream;

use crate::{
    Config, Fake, GitToken, Keep, Limits, Makers, McpToken, News, PageRequest, Pictures, Proxy,
    Question, Search, Shelf, Spending, provider,
};

/// Stands for the user's key. It must show up at the fake LLM API and nowhere else.
const KEY: &str = "sk-ant-MARKER-OF-THE-REAL-KEY";
/// A public address. Nothing is sent to it: the fake outside routes it to the test.
const LLM_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(160, 79, 104, 10));
const TARGET: &str = "POST /llm/anthropic/v1/messages?beta=true";

/// What a user's yes to this host gives. No other way leads to an `Approved`.
fn approved(name: &str) -> Approved<Host> {
    let effect = approve(Action::OpenHost(Host::parse(name).unwrap()));
    let Effect::AllowHost(approved) = effect else {
        panic!("not approved: {effect:?}");
    };
    approved
}

/// What the owner of the proxy has to do after a user's yes to this action.
fn approve(action: Action) -> Effect {
    let policy = Policy::parse("", PathFlavor::Linux, |_| None).unwrap();
    let mut approvals = recover(read(b"").unwrap(), &policy);
    let ui = UiId(1);
    step(&mut approvals, Event::UiAttached(ui)).for_each(drop);
    let shown = step(&mut approvals, Event::Submitted(action)).last();
    let Some(Effect::Show { id, unknown, .. }) = shown else {
        panic!("no question: {shown:?}");
    };
    let answer = Answer::Approve;
    let answered = Event::Answered {
        ui,
        id,
        unknown,
        answer,
    };
    step(&mut approvals, answered).for_each(drop);
    let effect = step(&mut approvals, Event::IntentRecorded(id)).next();
    effect.unwrap()
}

/// A certificate authority that lives for one test.
struct Authority {
    root: Vec<u8>,
    params: CertificateParams,
    key: KeyPair,
}

impl Authority {
    fn new() -> Self {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(Vec::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        // Its own name: OpenSSL takes a certificate whose issuer has its name for self-signed.
        let name = &mut params.distinguished_name;
        name.push(rcgen::DnType::CommonName, "authority of one test");
        let root = params.self_signed(&key).unwrap().der().to_vec();
        Self { root, params, key }
    }

    /// A server that proves to be `name` under this authority.
    fn server(&self, name: &str) -> TlsAcceptor {
        self.server_with(name, provider())
    }

    fn server_with(&self, name: &str, provider: Arc<CryptoProvider>) -> TlsAcceptor {
        let key = KeyPair::generate().unwrap();
        let issuer = Issuer::from_params(&self.params, &self.key);
        let certificate = CertificateParams::new(vec![name.to_owned()])
            .unwrap()
            .signed_by(&key, &issuer)
            .unwrap();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![certificate.der().clone()], key)
            .unwrap();
        TlsAcceptor::from(Arc::new(config))
    }
}

/// A policy from the text of its file, if the file is one. Only its hosts matter here.
fn parsed(text: &str) -> Option<Policy> {
    Policy::parse(text, PathFlavor::Linux, |path| Some(path.to_owned())).ok()
}

/// An outside in which the LLM host is the listener `llm` and trust comes from `authority`.
fn outside(authority: &Authority, llm: SocketAddr) -> Fake {
    Fake {
        names: [("api.anthropic.com.".to_owned(), vec![LLM_ADDRESS])].into(),
        routes: [(SocketAddr::new(LLM_ADDRESS, 443), llm)].into(),
        root: authority.root.clone(),
        ..Fake::default()
    }
}

struct World {
    proxy: Proxy,
    port: u16,
    token: String,
    policy: Arc<Mutex<Policy>>,
    asked: Arc<Mutex<Vec<String>>>,
    dialed: Arc<Mutex<Vec<SocketAddr>>>,
    /// What the agent asks of its browser.
    browser: mpsc::Receiver<PageRequest>,
    /// Where the packs of waiting pushes are stored. Of this world alone.
    packs: Packs,
    spending: Spending,
    news: mpsc::Receiver<News>,
    records: Records,
    search: Search,
    keeping: Keeping,
    images: Pictures,
    picturing: Picturing,
    makers: Makers,
}

/// What a test does when the list of searches is written.
type Keeping = Arc<Mutex<Box<dyn FnMut(&[Searched]) -> io::Result<()> + Send>>>;

/// The same for the images.
type Picturing = Arc<Mutex<Box<dyn FnMut(&[Pictured]) -> io::Result<()> + Send>>>;

/// What was written down of the costs, the last one last.
#[derive(Clone, Default)]
struct Records {
    all: Arc<Mutex<Vec<Kept>>>,
    /// While it holds, nothing can be written.
    full: Arc<AtomicBool>,
}

impl Records {
    fn keep(&self) -> Keep {
        let records = self.clone();
        Arc::new(move |kept| {
            if records.full.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::StorageFull.into());
            }
            records.all.lock().unwrap().push(kept.clone());
            Ok(())
        })
    }

    fn last(&self) -> Option<Kept> {
        self.all.lock().unwrap().last().cloned()
    }
}

struct Packs(PathBuf);

impl Drop for Packs {
    fn drop(&mut self) {
        let _removed = std::fs::remove_dir_all(&self.0);
    }
}

impl World {
    async fn new(policy: &str, fake: Fake) -> Self {
        Self::with(policy, fake, Limits::PRODUCT).await
    }

    /// Nobody can be asked for an approval.
    async fn with(policy: &str, fake: Fake, limits: Limits) -> Self {
        Self::asking(policy, fake, limits).await.0
    }

    async fn asking(policy: &str, fake: Fake, limits: Limits) -> (Self, mpsc::Receiver<Question>) {
        let (ask, questions) = mpsc::channel(4);
        let token: GitToken = Arc::new(|| Ok(Some(git::TOKEN.into())));
        (
            Self::start(policy, fake, limits, token, ask).await,
            questions,
        )
    }

    async fn with_git_token(policy: &str, fake: Fake, token: GitToken) -> Self {
        Self::start(policy, fake, Limits::PRODUCT, token, mpsc::channel(1).0).await
    }

    async fn start(
        policy: &str,
        fake: Fake,
        limits: Limits,
        git_token: GitToken,
        questions: mpsc::Sender<Question>,
    ) -> Self {
        let mcp = (Vec::new(), Arc::new(|_: &Address| Ok(None)) as McpToken);
        Self::with_mcp(policy, fake, limits, git_token, questions, mcp).await
    }

    async fn with_mcp(
        policy: &str,
        fake: Fake,
        limits: Limits,
        git_token: GitToken,
        questions: mpsc::Sender<Question>,
        (mcp, mcp_token): (Vec<(Name, Remote)>, McpToken),
    ) -> Self {
        let of_mcp = (mcp, mcp_token, Shelf::default());
        Self::with_sign_ins(policy, fake, limits, git_token, questions, of_mcp).await
    }

    async fn with_sign_ins(
        policy: &str,
        fake: Fake,
        limits: Limits,
        git_token: GitToken,
        questions: mpsc::Sender<Question>,
        (mcp, mcp_token, sign_ins): (Vec<(Name, Remote)>, McpToken, Shelf),
    ) -> Self {
        let (asked, dialed) = (fake.asked.clone(), fake.dialed.clone());
        let policy = Arc::new(Mutex::new(parsed(policy).unwrap()));
        let packs = format!("piecrust-packs-{:016x}", RandomState::new().hash_one(0_u8));
        let packs = std::env::temp_dir().join(packs);
        std::fs::create_dir(&packs).unwrap();
        let (ask, browser) = mpsc::channel(1);
        let records = Records::default();
        let (spending, news) = Spending::new(Ledger::default(), records.keep());
        let keeping: Keeping = Arc::new(Mutex::new(Box::new(|_| Ok(()))));
        let keep = Arc::clone(&keeping);
        let keep = move |listed: &[Searched]| keep.lock().unwrap()(listed);
        let search = Search::new(Some(Vec::new()), Arc::new(keep));
        search.keys().open(&ANTHROPIC, KEY.into()).unwrap();
        let picturing: Picturing = Arc::new(Mutex::new(Box::new(|_| Ok(()))));
        let keep = Arc::clone(&picturing);
        let keep = move |listed: &[Pictured]| keep.lock().unwrap()(listed);
        let images = Pictures::new(Some(Vec::new()), Arc::new(keep));
        let makers = Makers::default();
        makers.open(&ANTHROPIC, KEY.into()).unwrap();
        makers.choose(Some(&ANTHROPIC));
        let config = Config {
            makers: makers.clone(),
            git_token,
            mcp,
            mcp_token,
            sign_ins: Arc::new(sign_ins),
            policy: policy.clone(),
            packs: packs.clone(),
            questions,
            browser: ask,
            spending: spending.clone(),
            search: search.clone(),
            images: images.clone(),
            outside: fake.into(),
        };
        let proxy = Proxy::start_with(config, limits).await.unwrap();
        Self {
            port: proxy.port(),
            token: proxy.token().expose_secret().to_owned(),
            proxy,
            policy,
            asked,
            dialed,
            browser,
            packs: Packs(packs),
            spending,
            news,
            records,
            search,
            keeping,
            images,
            picturing,
            makers,
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    fn dialed(&self) -> Vec<SocketAddr> {
        self.dialed.lock().unwrap().clone()
    }

    /// The headers pi sends with a body of `length` bytes, as recorded from pi 1.10.0.
    fn pi(&self, length: usize) -> Vec<(&'static str, String)> {
        vec![
            ("host", format!("127.0.0.1:{}", self.port)),
            ("connection", "keep-alive".to_owned()),
            ("accept", "application/json".to_owned()),
            ("content-type", "application/json".to_owned()),
            (
                "user-agent",
                "pi/1.10.0 (darwin; node/v24.22.1; arm64)".to_owned(),
            ),
            ("x-api-key", self.token.clone()),
            ("anthropic-version", "2023-06-01".to_owned()),
            ("x-stainless-lang", "js".to_owned()),
            ("accept-language", "*".to_owned()),
            ("sec-fetch-mode", "cors".to_owned()),
            ("accept-encoding", "gzip, deflate".to_owned()),
            ("content-length", length.to_string()),
        ]
    }

    /// pi's request with `body`, as bytes.
    fn request(&self, body: &str) -> Vec<u8> {
        render(TARGET, &self.pi(body.len()), body)
    }

    async fn connect(&self) -> TcpStream {
        TcpStream::connect((Ipv4Addr::LOCALHOST, self.port))
            .await
            .unwrap()
    }

    /// One connection: writes `request` and reads until the proxy closes it.
    async fn exchange(&self, request: &[u8]) -> Reply {
        let mut stream = self.connect().await;
        // The proxy may answer and close before it has read everything.
        let _sent = stream.write_all(request).await;
        Reply::read(&mut stream).await
    }
}

fn render(first: &str, headers: &[(&str, String)], body: &str) -> Vec<u8> {
    let mut text = format!("{first} HTTP/1.1\r\n");
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    format!("{text}\r\n{body}").into_bytes()
}

/// `headers` with every `name` taken out and `values` put in.
fn with(
    mut headers: Vec<(&'static str, String)>,
    name: &'static str,
    values: &[&str],
) -> Vec<(&'static str, String)> {
    headers.retain(|(header, _)| *header != name);
    headers.extend(values.iter().map(|value| (name, (*value).to_owned())));
    headers
}

fn find(bytes: &[u8], part: &[u8]) -> Option<usize> {
    bytes.windows(part.len()).position(|window| window == part)
}

/// An answer as the client got it.
#[derive(Debug)]
struct Reply {
    status: u16,
    head: String,
    body: String,
}

impl Reply {
    /// Everything until the other side closes, or resets.
    async fn read(stream: &mut (impl AsyncRead + Unpin)) -> Self {
        let mut bytes = Vec::new();
        let mut buffer = [0; 4096];
        while let Ok(count @ 1..) = stream.read(&mut buffer).await {
            bytes.extend_from_slice(&buffer[..count]);
        }
        Self::parse(&bytes)
    }

    fn parse(bytes: &[u8]) -> Self {
        let Some(end) = find(bytes, b"\r\n\r\n") else {
            return Self {
                status: 0,
                head: String::from_utf8_lossy(bytes).into_owned(),
                body: String::new(),
            };
        };
        let head = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
        let mut body = &bytes[end + 4..];
        let mut whole = Vec::new();
        if head.contains("transfer-encoding: chunked") {
            // Sizes in hexadecimal, each followed by that many bytes.
            while let Some(line) = find(body, b"\r\n") {
                let size =
                    usize::from_str_radix(&String::from_utf8_lossy(&body[..line]), 16).unwrap();
                whole.extend_from_slice(&body[line + 2..line + 2 + size]);
                body = &body[(line + 4 + size).min(body.len())..];
            }
        } else {
            whole.extend_from_slice(body);
        }
        let status = head
            .split(' ')
            .nth(1)
            .and_then(|status| status.parse().ok())
            .unwrap_or(0);
        Self {
            status,
            head,
            body: String::from_utf8_lossy(&whole).into_owned(),
        }
    }

    /// The message of an error in the LLM API's form, which is what pi shows.
    fn error(&self) -> (u16, &str, &str) {
        let part = |before: &str| {
            let rest = self.body.split_once(before).map_or("", |(_, rest)| rest);
            rest.split_once('"').map_or("", |(part, _)| part)
        };
        assert!(
            self.body
                .starts_with(r#"{"type":"error","error":{"type":""#)
                && self.body.ends_with(r#""}}"#),
            "{self:?}"
        );
        assert!(
            self.head.contains("content-type: application/json"),
            "{self:?}"
        );
        (
            self.status,
            part(r#""error":{"type":""#),
            part(r#""message":""#),
        )
    }
}

/// What a fake server saw of one request, byte for byte.
#[derive(Debug)]
struct Seen {
    head: String,
    body: Vec<u8>,
}

async fn read_request(stream: &mut (impl AsyncRead + Unpin)) -> Seen {
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    let mut more = async |bytes: &mut Vec<u8>| {
        let count = stream.read(&mut buffer).await.unwrap();
        assert!(count > 0, "closed inside a request");
        bytes.extend_from_slice(&buffer[..count]);
    };
    let end = loop {
        match find(&bytes, b"\r\n\r\n") {
            Some(end) => break end + 4,
            None => more(&mut bytes).await,
        }
    };
    let head = String::from_utf8(bytes[..end].to_vec()).unwrap();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "));
    let length: usize = length.map_or(0, |length| length.parse().unwrap());
    while bytes.len() < end + length {
        more(&mut bytes).await;
    }
    Seen {
        head,
        body: bytes[end..].to_vec(),
    }
}

/// A TLS server for one test. Each connection goes to `serve` once its handshake is done.
async fn tls_server<Serving>(
    acceptor: TlsAcceptor,
    serve: impl Fn(TlsStream<TcpStream>) -> Serving + Send + 'static,
) -> SocketAddr
where
    Serving: Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            if let Ok(stream) = acceptor.accept(stream).await {
                tokio::spawn(serve(stream));
            }
        }
    });
    address
}

/// An LLM API that records every request and gives `answer` to it.
async fn llm(acceptor: TlsAcceptor, answer: &'static str) -> (SocketAddr, mpsc::Receiver<Seen>) {
    let (seen, requests) = mpsc::channel(16);
    let serve = move |mut stream: TlsStream<TcpStream>| {
        let seen = seen.clone();
        async move {
            let request = read_request(&mut stream).await;
            seen.send(request).await.unwrap();
            stream.write_all(answer.as_bytes()).await.unwrap();
            let _closed = stream.shutdown().await;
        }
    };
    (tls_server(acceptor, serve).await, requests)
}

/// The same without TLS, like a server of the user's own on this machine.
async fn plain_llm(answer: &'static str) -> (SocketAddr, mpsc::Receiver<Seen>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let (seen, requests) = mpsc::channel(16);
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            seen.send(read_request(&mut stream).await).await.unwrap();
            stream.write_all(answer.as_bytes()).await.unwrap();
        }
    });
    (address, requests)
}

/// A proxy whose LLM API gives `answer`.
async fn world_with_llm(answer: &'static str) -> (World, mpsc::Receiver<Seen>) {
    let authority = Authority::new();
    let (llm, requests) = llm(authority.server("api.anthropic.com"), answer).await;
    (World::new("", outside(&authority, llm)).await, requests)
}

const OK: &str = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\n\r\n{}";
const BODY: &str = r#"{"model":"claude-opus-5-5","max_tokens":1024,"messages":[{"role":"user","content":[{"type":"text","text":"hi"}]}],"stream":true}"#;
