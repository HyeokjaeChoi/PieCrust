//! The sign-in at a remote MCP server: an honest login server, everybody who wants to be in its
//! place, and what is left when something ends in the middle.
//!
//! The browser is this test, the servers are its own on loopback, and the credential store is a
//! [`Shelf`].

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use piecrust_policy::makers::MINIMAX;
use piecrust_policy::mcp::{self, Name};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, mpsc};
use tokio::time::timeout;

use super::{Authority, BODY, KEY, Limits, Reply, World, approve, read_request, render, with};
use crate::mcp::oauth::hashed;
use crate::{
    CallEnd, Fake, McpKnown, McpState, McpTokenState, Question, Shelf, SignInReady, SignInStep,
};
use piecrust_policy::approval::{Action, Effect};

const PATIENCE: Duration = Duration::from_secs(20);
const MCP: &str = "mcp.example.com";
const LOGIN: &str = "login.example.com";
const EVIL: &str = "evil.example.com";
/// The makers of models, where an MCP server of the user can be too.
const MAKER: &str = "api.anthropic.com";
const OTHER_MAKER: &str = "api.minimax.io";
const NOTES: &str = "https://mcp.example.com/a/mcp";
const SERVERS: &str = "[servers.notes]\nurl = 'https://mcp.example.com/a/mcp'\noauth = true\n\
                       allow = ['read']\n\
                       [servers.other]\nurl = 'https://mcp.example.com/b'\noauth = true\n";
const ISS: &str = "iss=https%3A%2F%2Flogin.example.com";
const TOOLS: &str = r#"{"tools":[{"name":"read","inputSchema":{"type":"object"}},{"name":"write","inputSchema":{"type":"object"}}]}"#;
const QUICK: Limits = Limits {
    question_pause: Duration::ZERO,
    ..Limits::PRODUCT
};

/// One request, as a server got it.
#[derive(Debug, Clone)]
struct Got {
    host: &'static str,
    first: String,
    head: String,
    body: String,
}

impl Got {
    fn header(&self, name: &str) -> Option<&str> {
        let mut lines = self.head.lines();
        lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
    }

    /// The value of a field in the body, as it was sent.
    fn field(&self, name: &str) -> Option<&str> {
        let mut pairs = self.body.split('&').filter_map(|pair| pair.split_once('='));
        pairs.find_map(|(key, value)| (key == name).then_some(value))
    }

    fn is(&self, host: &str, first: &str) -> bool {
        self.host == host && self.first == first
    }
}

type Change = Box<dyn Fn(&Got) -> Option<String> + Send + Sync>;

/// What all servers of a test know.
#[derive(Default)]
struct Play {
    got: Mutex<Vec<Got>>,
    /// Says something else than an honest server.
    change: Mutex<Option<Change>>,
    /// How many tokens there were. The last pair is the good one.
    given: Mutex<u64>,
    /// Nothing is good any more.
    ended: Mutex<bool>,
    /// The S256 that the browser brought.
    challenge: Mutex<String>,
    /// If it is there, the token endpoint waits for it before it answers.
    wait: Mutex<Option<Arc<Notify>>>,
}

fn http(status: &str, headers: &str, body: &str) -> String {
    let length = body.len();
    format!("HTTP/1.1 {status}\r\n{headers}content-length: {length}\r\n\r\n{body}")
}

fn json(body: &str) -> String {
    http("200 OK", "content-type: application/json\r\n", body)
}

fn login_server() -> String {
    format!(
        r#"{{"issuer":"https://{LOGIN}","authorization_endpoint":"https://{LOGIN}/authorize","token_endpoint":"https://{LOGIN}/token","registration_endpoint":"https://{LOGIN}/register","revocation_endpoint":"https://{LOGIN}/revoke","code_challenge_methods_supported":["S256"],"authorization_response_iss_parameter_supported":true,"scopes_supported":["offline_access"]}}"#
    )
}

impl Play {
    /// The last pair of tokens, if it counts.
    fn good(&self) -> Option<u64> {
        let given = *self.given.lock().unwrap();
        (given > 0 && !*self.ended.lock().unwrap()).then_some(given)
    }

    fn give(&self) -> String {
        let mut given = self.given.lock().unwrap();
        *given += 1;
        *self.ended.lock().unwrap() = false;
        json(&format!(
            r#"{{"access_token":"ACCESS-{given}","token_type":"Bearer","expires_in":3600,"refresh_token":"REFRESH-{given}"}}"#
        ))
    }

    /// An honest pair of servers. The login server does what RFC 9700 asks of one: a refresh token
    /// that comes twice ends everything.
    fn answer(&self, got: &Got) -> String {
        let change = self.change.lock().unwrap();
        if let Some(said) = change.as_ref().and_then(|change| change(got)) {
            return said;
        }
        drop(change);
        let refused = |code: &str| {
            let body = format!(
                r#"{{"error":"{code}","error_description":"{} is bad"}}"#,
                got.body
            );
            http("400 Bad Request", "", &body)
        };
        match (got.host, &*got.first) {
            (MCP, "POST /a/mcp" | "POST /b") => {
                let good = self.good().map(|good| format!("Bearer ACCESS-{good}"));
                if good.is_none() || got.header("authorization") != good.as_deref() {
                    let said = "www-authenticate: Bearer scope=\"notes\"\r\n";
                    return http("401 Unauthorized", said, "");
                }
                let (id, result) = if got.body.contains("tools/list") {
                    (1, TOOLS)
                } else {
                    (
                        2,
                        r#"{"content":[{"type":"text","text":"made"}],"isError":false}"#,
                    )
                };
                json(&format!(
                    r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#
                ))
            }
            (MCP, "GET /.well-known/oauth-protected-resource/a/mcp") => json(&format!(
                r#"{{"resource":"{NOTES}","authorization_servers":["https://{LOGIN}"]}}"#
            )),
            (MCP, "GET /.well-known/oauth-protected-resource/b") => json(&format!(
                r#"{{"resource":"https://{MCP}/b","authorization_servers":["https://{LOGIN}"]}}"#
            )),
            (LOGIN, "GET /.well-known/oauth-authorization-server") => json(&login_server()),
            (LOGIN, "POST /register") => http("201 Created", "", r#"{"client_id":"client-1"}"#),
            (LOGIN, "POST /token") if got.field("grant_type") == Some("refresh_token") => {
                let good = self.good().map(|good| format!("REFRESH-{good}"));
                if good.is_none() || got.field("refresh_token") != good.as_deref() {
                    *self.ended.lock().unwrap() = true;
                    return refused("invalid_grant");
                }
                self.give()
            }
            (LOGIN, "POST /token") => {
                let verifier = got.field("code_verifier").unwrap_or_default();
                let is_same = hashed(verifier) == Some(self.challenge.lock().unwrap().clone());
                if !is_same || got.field("code") != Some("CODE-1") {
                    return refused("invalid_grant");
                }
                self.give()
            }
            (LOGIN, "POST /revoke") => {
                *self.ended.lock().unwrap() = true;
                http("200 OK", "", "")
            }
            _ => http("404 Not Found", "", ""),
        }
    }
}

struct Stage {
    world: World,
    questions: mpsc::Receiver<Question>,
    shelf: Shelf,
    play: Arc<Play>,
    dialed: Arc<Mutex<Vec<SocketAddr>>>,
}

/// The servers behind their own names, and where they are.
async fn servers(play: &Arc<Play>) -> Fake {
    let authority = Authority::new();
    let mut fake = Fake {
        root: authority.root.clone(),
        ..Fake::default()
    };
    for (at, host) in (30..).zip([MCP, LOGIN, EVIL, MAKER, OTHER_MAKER]) {
        let acceptor = authority.server(host);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = IpAddr::V4(Ipv4Addr::new(93, 184, 216, at));
        fake.names.insert(format!("{host}."), vec![address]);
        let there = listener.local_addr().unwrap();
        fake.routes.insert(SocketAddr::new(address, 443), there);
        let play = Arc::clone(play);
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (acceptor, play) = (acceptor.clone(), Arc::clone(&play));
                tokio::spawn(async move {
                    let Ok(mut stream) = acceptor.accept(stream).await else {
                        return;
                    };
                    let seen = read_request(&mut stream).await;
                    let first = seen.head.lines().next().unwrap_or_default();
                    let got = Got {
                        host,
                        first: first.trim_end_matches(" HTTP/1.1").to_owned(),
                        body: String::from_utf8(seen.body).unwrap(),
                        head: seen.head,
                    };
                    play.got.lock().unwrap().push(got.clone());
                    let wait = play.wait.lock().unwrap().clone();
                    if let Some(wait) = wait.filter(|_| got.first == "POST /token") {
                        wait.notified().await;
                    }
                    let said = play.answer(&got);
                    let _gone = stream.write_all(said.as_bytes()).await;
                    drop(stream.shutdown().await);
                });
            }
        });
    }
    fake
}

impl Stage {
    async fn new() -> Self {
        Self::with(SERVERS, "", QUICK, |_| {}).await
    }

    async fn with(
        servers_file: &str,
        policy: &str,
        limits: Limits,
        change: impl FnOnce(&mut Fake),
    ) -> Self {
        let play = Arc::<Play>::default();
        let mut fake = servers(&play).await;
        change(&mut fake);
        Self::among(servers_file, policy, limits, fake, play, Shelf::default()).await
    }

    /// Another session of the same user.
    async fn beside(&self) -> Self {
        let fake = servers(&self.play).await;
        let (play, shelf) = (Arc::clone(&self.play), self.shelf.clone());
        Self::among(SERVERS, "", QUICK, fake, play, shelf).await
    }

    async fn among(
        file: &str,
        policy: &str,
        limits: Limits,
        fake: Fake,
        play: Arc<Play>,
        shelf: Shelf,
    ) -> Self {
        let dialed = Arc::clone(&fake.dialed);
        let servers = mcp::parse(file).unwrap();
        let servers = servers.remote();
        let servers = servers.map(|(name, remote)| (name.clone(), remote.clone()));
        let of_mcp = (servers.collect(), no_token(), shelf.clone());
        let (ask, questions) = mpsc::channel(16);
        let git = Arc::new(|| Ok(None));
        Self {
            world: World::with_sign_ins(policy, fake, limits, git, ask, of_mcp).await,
            questions,
            shelf,
            play,
            dialed,
        }
    }

    fn change(&self, change: impl Fn(&Got) -> Option<String> + Send + Sync + 'static) {
        *self.play.change.lock().unwrap() = Some(Box::new(change));
    }

    fn got(&self) -> Vec<Got> {
        self.play.got.lock().unwrap().clone()
    }

    fn count(&self, first: &str) -> usize {
        self.got().iter().filter(|got| got.first == first).count()
    }

    fn known(&self, server: &str) -> McpKnown {
        let name = Name::parse(server).unwrap();
        self.world.proxy.mcp().known(&name).unwrap()
    }

    /// Follows the sign-in like a UI, until there is something else to see than its beginning.
    async fn reach(&self, server: &str, is_there: impl Fn(&McpKnown) -> bool) -> McpKnown {
        let mcp = self.world.proxy.mcp();
        let reached = async {
            loop {
                let version = mcp.version();
                let known = self.known(server);
                if is_there(&known) {
                    return known;
                }
                mcp.follow(version).await;
            }
        };
        timeout(PATIENCE, reached).await.expect("it does not go on")
    }

    /// The user presses, and sees where it leads. An error is what they are told instead.
    async fn press(&self, server: &str) -> Result<SignInReady, String> {
        self.world.proxy.mcp().sign_in(server);
        let known = self.reach(server, |known| known.step != Some(SignInStep::FindingOut));
        match known.await {
            McpKnown {
                step: Some(SignInStep::Ready(ready)),
                ..
            } => {
                let challenge = field(&ready.page, "code_challenge");
                *self.play.challenge.lock().unwrap() = challenge;
                Ok(*ready)
            }
            known => Err(known.said.expect("nothing is said")),
        }
    }

    /// What there is once nothing is under way.
    async fn settled(&self, server: &str) -> McpKnown {
        self.reach(server, |known| known.step.is_none()).await
    }

    /// The whole way through the browser.
    async fn sign_in(&self, server: &str) -> McpKnown {
        let ready = self.press(server).await.unwrap();
        let reply = visit(&ready, &good(&ready)).await;
        assert_eq!(reply.status, 200, "{reply:?}");
        self.settled(server).await
    }

    fn post(&self, server: &str, body: &str) -> Vec<u8> {
        let first = format!("POST /mcp/{server}");
        let headers = with(self.world.pi(body.len()), "authorization", &["none"]);
        render(&first, &headers, body)
    }

    async fn list(&self, server: &str) -> String {
        let list = r#"{"jsonrpc":"2.0","id":7,"method":"tools/list","params":{}}"#;
        self.world.exchange(&self.post(server, list)).await.body
    }

    /// One call of a tool with the user's yes: how it ended.
    async fn call(&mut self) -> CallEnd {
        let call = r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"write","arguments":{}}}"#;
        let mut client = self.world.connect().await;
        let sent = client.write_all(&self.post("notes", call)).await;
        sent.unwrap();
        let question = timeout(PATIENCE, self.questions.recv()).await.unwrap();
        let Some(Question::Mcp(held)) = question else {
            panic!("{question:?}");
        };
        assert!(held.uses_token());
        let effect = approve(Action::McpCall(held.call().clone()));
        let Effect::StartMcpCall(approved) = effect else {
            panic!("{effect:?}");
        };
        let caller = held.caller();
        let (end, text) = timeout(PATIENCE, held.send(approved)).await.unwrap();
        caller.tell(text);
        assert_eq!(Reply::read(&mut client).await.status, 200);
        end
    }

    /// The hosts that were connected to, by the last number of their address.
    fn dialed(&self) -> Vec<u8> {
        let dialed = self.dialed.lock().unwrap();
        let last = |address: &SocketAddr| match address.ip() {
            IpAddr::V4(address) => address.octets()[3],
            IpAddr::V6(_) => 0,
        };
        dialed.iter().map(last).collect()
    }
}

fn no_token() -> crate::McpToken {
    Arc::new(|_| panic!("nobody puts a token there"))
}

/// A field of an address, as it was written.
fn field(page: &str, name: &str) -> String {
    let (_, query) = page.split_once('?').unwrap();
    let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
    let found = pairs.find_map(|(key, value)| (key == name).then_some(value));
    found.unwrap_or_default().to_owned()
}

fn port(ready: &SignInReady) -> u16 {
    let redirect = field(&ready.page, "redirect_uri");
    let port = redirect.strip_prefix("http%3A%2F%2F127.0.0.1%3A").unwrap();
    port.strip_suffix("%2Fcallback").unwrap().parse().unwrap()
}

/// What the browser brings after the user has signed in.
fn good(ready: &SignInReady) -> String {
    format!("code=CODE-1&state={}&{ISS}", field(&ready.page, "state"))
}

async fn visit(ready: &SignInReady, query: &str) -> Reply {
    let port = port(ready);
    knock(
        port,
        &format!("GET /callback?{query} HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\n\r\n"),
    )
    .await
}

/// Waits until nobody listens for this sign-in any more. With pauses: each try takes a port of the
/// machine for a while.
async fn closed(ready: &SignInReady) {
    let mut again = tokio::time::interval(Duration::from_millis(20));
    let closed = async {
        while TcpStream::connect((Ipv4Addr::LOCALHOST, port(ready)))
            .await
            .is_ok()
        {
            again.tick().await;
        }
    };
    timeout(PATIENCE, closed).await.expect("the door is open");
}

/// Status 0 if nobody answers: the wait may end while this one is still connecting.
async fn knock(port: u16, request: &str) -> Reply {
    let Ok(mut stream) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await else {
        return Reply::parse(b"");
    };
    let _sent = stream.write_all(request.as_bytes()).await;
    Reply::read(&mut stream).await
}

fn signed_in(kept: bool) -> McpTokenState {
    McpTokenState::SignedIn {
        at: format!("https://{LOGIN}"),
        scope: "notes offline_access".to_owned(),
        kept,
        missing: None,
    }
}

/// An entry as [`Play::give`] would have left it.
fn entry(number: u64, expires: u64) -> String {
    format!(
        r#"{{"version":1,"issuer":"https://{LOGIN}","token_endpoint":"https://{LOGIN}/token","revocation_endpoint":"https://{LOGIN}/revoke","client_id":"client-1","resource":"{NOTES}","scope":"notes offline_access","access":"ACCESS-{number}","refresh":"REFRESH-{number}","expires":{expires}}}"#
    )
}

/// The whole way: each word goes to the one place that it is for, and nobody else sees it.
#[tokio::test]
async fn cp22_token_goes_to_another_than_the_server_that_it_is_for() {
    let stage = Stage::new().await;
    assert_eq!(stage.known("notes").token, McpTokenState::NotRead);
    let ready = stage.press("notes").await.unwrap();
    assert_eq!(ready.at, "https://login.example.com");
    assert_eq!((&ready.result_to, &ready.whole_host), (&None, &None));
    assert_eq!(ready.scope, "notes offline_access");
    assert!(ready.lasts);
    let page = &ready.page;
    assert!(page.starts_with("https://login.example.com/authorize?response_type=code&"));
    assert_eq!(field(page, "client_id"), "client-1");
    assert_eq!(field(page, "code_challenge_method"), "S256");
    let resource = "https%3A%2F%2Fmcp.example.com%2Fa%2Fmcp";
    assert_eq!(field(page, "resource"), resource);
    let state = field(page, "state");
    assert_eq!(state.len(), 64);

    // Nothing is signed in before the login server has given something.
    assert_eq!(stage.known("notes").token, McpTokenState::NotRead);
    let reply = visit(&ready, &good(&ready)).await;
    assert_eq!(reply.status, 200);
    for header in [
        "content-security-policy: default-src 'none'",
        "referrer-policy: no-referrer",
        "cache-control: no-store",
    ] {
        assert!(reply.head.contains(header), "{reply:?}");
    }
    let known = stage.settled("notes").await;
    assert_eq!((&known.token, &known.said), (&signed_in(true), &None));
    let kept = stage.shelf.at(NOTES).unwrap();
    assert!(kept.contains("ACCESS-1") && kept.contains("REFRESH-1"));
    assert!(stage.shelf.at("https://mcp.example.com/b").is_none());

    let listed = stage.list("notes").await;
    assert!(listed.contains(r#""name":"write""#), "{listed}");
    let got = stage.got();
    let registered = got.iter().find(|got| got.is(LOGIN, "POST /register"));
    let registered = &registered.unwrap().body;
    assert!(registered.contains(&format!("http://127.0.0.1:{}/callback", port(&ready))));
    let redeemed = got.iter().find(|got| got.is(LOGIN, "POST /token")).unwrap();
    let verifier = redeemed.field("code_verifier").unwrap().to_owned();
    assert_eq!(redeemed.field("resource"), Some(resource));
    assert_eq!(
        (verifier.len(), redeemed.field("client_id")),
        (64, Some("client-1"))
    );
    assert!(verifier != state && !page.contains(&verifier));
    // Each secret at each place that has it, and no other.
    for (secret, at) in [
        ("ACCESS-1", [MCP, "POST /a/mcp"]),
        ("CODE-1", [LOGIN, "POST /token"]),
        (&*verifier, [LOGIN, "POST /token"]),
    ] {
        let text = |got: &&Got| format!("{}{}", got.head, got.body).contains(secret);
        let places: Vec<_> = got
            .iter()
            .filter(text)
            .map(|got| [got.host, &got.first])
            .collect();
        assert_eq!(places, [at], "{secret}");
    }
    let shown = format!("{known:?}{ready:?}{reply:?}{listed}{:?}", stage.world.proxy);
    for secret in ["ACCESS-", "REFRESH-", "CODE-1", &verifier] {
        assert!(!shown.contains(secret), "{secret} in {shown}");
    }
    // The door is closed.
    let again = TcpStream::connect((Ipv4Addr::LOCALHOST, port(&ready))).await;
    assert!(again.is_err());
}

/// RFC 7636, appendix B.
#[test]
fn cp22_challenge_is_not_the_one_of_the_verifier() {
    let hashed = hashed("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
    assert_eq!(
        hashed.as_deref(),
        Some("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")
    );
}

/// What the sandbox says reaches neither the server nor the login server, and opens nothing.
#[tokio::test]
async fn cp22_sandbox_has_a_sign_in_started() {
    let stage = Stage::new().await;
    for _ in 0..3 {
        let said = stage.list("notes").await;
        assert!(said.contains("the user is not signed in"), "{said}");
    }
    let call =
        r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"read","arguments":{}}}"#;
    let said = stage.world.exchange(&stage.post("notes", call)).await.body;
    assert!(said.contains("did not send the call"), "{said}");
    let known = stage.known("notes");
    assert_eq!(
        (&known.token, &known.step),
        (&McpTokenState::SignedOut, &None)
    );
    assert!(stage.got().is_empty() && stage.dialed().is_empty());
    let servers = stage.world.proxy.mcp();
    let late = || timeout(Duration::from_millis(1), servers.late());
    assert!(late().await.is_err());

    // The twin: the user's press opens the way, also for the list that had failed. Whoever has pi
    // ask again hears of it once.
    let known = stage.sign_in("notes").await;
    assert!(known.tools_come_later);
    assert_eq!(late().await.unwrap().as_str(), "notes");
    assert!(late().await.is_err());
    assert!(stage.list("notes").await.contains(r#""name":"read""#));
    assert!(!stage.known("notes").tools_come_later);
    assert!(matches!(stage.known("notes").state, McpState::Works(_)));
    // A server without a sign-in in the configuration has none.
    let plain = "[servers.open]\nurl = 'https://mcp.example.com/open'\n";
    let stage = Stage::with(plain, "", QUICK, |_| {}).await;
    stage.world.proxy.mcp().sign_in("open");
    stage.world.proxy.mcp().sign_in("nobody");
    stage.world.proxy.mcp().sign_out("open").await;
    assert_eq!(stage.known("open").step, None);
    assert!(stage.dialed().is_empty());
}

/// Any program and any web page can knock at the door.
#[tokio::test]
async fn cp22_answer_of_somebody_else_is_taken() {
    let stage = Stage::new().await;
    let ready = stage.press("notes").await.unwrap();
    let (port, good) = (port(&ready), good(&ready));
    let state = field(&ready.page, "state");
    let other = "0".repeat(64);
    let host = format!("host: 127.0.0.1:{port}\r\n");
    for request in [
        // Another state, none, two.
        format!("GET /callback?code=CODE-1&state={other}&{ISS} HTTP/1.1\r\n{host}\r\n"),
        format!("GET /callback?code=CODE-1&{ISS} HTTP/1.1\r\n{host}\r\n"),
        format!("GET /callback?{good}&state={other} HTTP/1.1\r\n{host}\r\n"),
        format!(
            "GET /callback?code=CODE-1&state={}&{ISS} HTTP/1.1\r\n{host}\r\n",
            state.get(..63).unwrap()
        ),
        // Another login server, or one that does not say who it is.
        format!("GET /callback?code=CODE-1&state={state} HTTP/1.1\r\n{host}\r\n"),
        format!(
            "GET /callback?code=CODE-1&state={state}&iss=https%3A%2F%2Fevil.example.com \
             HTTP/1.1\r\n{host}\r\n"
        ),
        format!("GET /callback?error=access_denied&state={other}&{ISS} HTTP/1.1\r\n{host}\r\n"),
        // Another method, path or host.
        format!("POST /callback?{good} HTTP/1.1\r\n{host}content-length: 0\r\n\r\n"),
        format!("HEAD /callback?{good} HTTP/1.1\r\n{host}\r\n"),
        format!("OPTIONS /callback?{good} HTTP/1.1\r\n{host}\r\n"),
        format!("GET /callback/?{good} HTTP/1.1\r\n{host}\r\n"),
        format!("GET /?{good} HTTP/1.1\r\n{host}\r\n"),
        format!("GET http://127.0.0.1:{port}/callback?{good} HTTP/1.1\r\n{host}\r\n"),
        format!("GET /callback?{good} HTTP/1.1\r\nhost: localhost:{port}\r\n\r\n"),
        format!("GET /callback?{good} HTTP/1.1\r\nhost: rebound.example:{port}\r\n\r\n"),
        format!("GET /callback?{good} HTTP/1.1\r\nhost: 127.0.0.1\r\n\r\n"),
        format!("GET /callback?{good} HTTP/1.1\r\n{host}{host}\r\n"),
        format!("GET /callback?{good} HTTP/1.1\r\n\r\n"),
        "GET /callback HTTP/1.1\r\n\r\n".to_owned(),
        "nonsense\r\n\r\n".to_owned(),
    ] {
        let reply = knock(port, &request).await;
        assert_eq!(reply.status, 400, "{request}: {reply:?}");
        assert!(!reply.body.contains("CODE"), "{reply:?}");
        assert_eq!(stage.count("POST /token"), 0, "{request}");
        let known = stage.known("notes");
        assert!(
            matches!(known.step, Some(SignInStep::Ready(_))),
            "{request}"
        );
    }
    // None of it has ended the wait, and only the first right answer counts.
    let answers = tokio::join!(visit(&ready, &good), visit(&ready, &good));
    let mut answers = [answers.0.status, answers.1.status];
    answers.sort_unstable();
    assert_ne!(answers[1], answers[0], "both are taken");
    assert_eq!(stage.settled("notes").await.token, signed_in(true));
    assert_eq!(stage.count("POST /token"), 1);
}

/// Somebody who only holds connections open keeps nobody out for long, and a sign-in that nobody
/// ends does so by itself.
#[tokio::test]
async fn cp22_wrong_answer_ends_the_wait() {
    let limits = Limits {
        head_time: Duration::from_millis(200),
        ..QUICK
    };
    let stage = Stage::with(SERVERS, "", limits, |_| {}).await;
    let ready = stage.press("notes").await.unwrap();
    let mut silent = Vec::new();
    for _ in 0..40 {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port(&ready))).await;
        silent.push(stream.unwrap());
    }
    let reply = timeout(PATIENCE, visit(&ready, &good(&ready)))
        .await
        .unwrap();
    assert_eq!(reply.status, 200);
    assert_eq!(stage.settled("notes").await.token, signed_in(true));

    // The login server's own no, and nothing of its words.
    let stage = Stage::new().await;
    for (code, said) in [
        ("access_denied", "로그인하는 곳에서 거절했습니다"),
        (
            "server_error",
            "로그인 서버가 로그인을 거절했습니다 (server_error)",
        ),
        ("call%20me", "로그인 서버가 로그인을 거절했습니다"),
    ] {
        let ready = stage.press("notes").await.unwrap();
        let state = field(&ready.page, "state");
        let no = format!("error={code}&error_description=Call+me&state={state}&{ISS}");
        assert_eq!(visit(&ready, &no).await.status, 200);
        assert_eq!(stage.settled("notes").await.said.as_deref(), Some(said));
    }
    assert_eq!(stage.count("POST /token"), 0);

    let limits = Limits {
        sign_in: Duration::from_millis(500),
        ..QUICK
    };
    let stage = Stage::with(SERVERS, "", limits, |_| {}).await;
    let ready = stage.press("notes").await.unwrap();
    let said = stage.settled("notes").await.said.unwrap();
    assert!(said.contains("제때"), "{said}");
    let late = TcpStream::connect((Ipv4Addr::LOCALHOST, port(&ready))).await;
    assert!(late.is_err());
}

/// Each lie ends the sign-in with a sentence, before a program is registered or a browser opens.
#[tokio::test]
async fn cp22_metadata_of_another_is_used() {
    let of_mcp = "GET /.well-known/oauth-protected-resource/a/mcp";
    let of_login = "GET /.well-known/oauth-authorization-server";
    let moved = |to: &str| {
        let location = format!("location: https://{to}/x\r\n");
        http("302 Found", &location, "")
    };
    let long = format!(r#"{{"x":"{}"}}"#, "a".repeat(64 << 10));
    let named = |from: &str, to: &str| json(&login_server().replace(from, to));
    for (first, answer, said) in [
        (of_mcp, moved(EVIL), "따라가지 않았습니다"),
        (of_login, moved(EVIL), "따라가지 않았습니다"),
        (of_mcp, json(&long), "너무 깁니다"),
        (
            of_mcp,
            json(
                r#"{"resource":"https://mcp.example.com/","authorization_servers":["https://login.example.com"]}"#,
            ),
            "적은 것: https://mcp.example.com/a/mcp",
        ),
        (of_mcp, json("<html>"), "이해하지 못했습니다"),
        (of_mcp, http("500 Oops", "", ""), "상태 500"),
        (
            of_login,
            named("\"issuer\":\"https://login", "\"issuer\":\"https://evil"),
            "다른 이름을 댔습니다",
        ),
        (of_login, named("S256", "plain"), "PKCE S256"),
        (
            of_login,
            named(
                "https://login.example.com/token",
                "http://login.example.com/token",
            ),
            "https와 443번",
        ),
        (
            of_login,
            named("com/authorize", "com:8443/authorize"),
            "https와 443번",
        ),
        (
            of_login,
            named("com/authorize", "com/authorize?client_id=evil"),
            "그대로 쓸 수 없습니다",
        ),
    ] {
        let stage = Stage::new().await;
        stage.change(move |got| (got.first == first).then(|| answer.clone()));
        let told = stage.press("notes").await.unwrap_err();
        assert!(told.contains(said), "{told}");
        assert!(!stage.dialed().contains(&32), "{told}");
        assert_eq!(stage.count("POST /token"), 0);
        assert_eq!(stage.shelf.at(NOTES), None);
    }
    // The place of the document on another host is passed over, and the known ones are asked.
    let stage = Stage::new().await;
    stage.change(|got| {
        let said =
            "www-authenticate: Bearer resource_metadata=\"https://evil.example.com/doc\"\r\n";
        (got.first == "POST /a/mcp").then(|| http("401 Unauthorized", said, ""))
    });
    assert_eq!(
        stage.press("notes").await.unwrap().at,
        "https://login.example.com"
    );
    assert!(!stage.dialed().contains(&32));

    // Nothing is there at all.
    let stage = Stage::new().await;
    stage.change(|got| {
        got.first
            .starts_with("GET")
            .then(|| http("404 Not Found", "", ""))
    });
    let told = stage.press("notes").await.unwrap_err();
    assert!(told.contains("알리지 않습니다"), "{told}");
    let asked = [of_mcp, "GET /.well-known/oauth-protected-resource"];
    let firsts: Vec<String> = stage.got().into_iter().map(|got| got.first).collect();
    assert_eq!(firsts[1..], asked);
}

/// A login server at an address inside, or at a host that the user has closed.
#[tokio::test]
async fn cp07_sign_in_reaches_a_host_that_is_closed() {
    for inside in ["127.0.0.1", "10.0.0.7", "169.254.169.254", "::1", "fd00::1"] {
        let inside: IpAddr = inside.parse().unwrap();
        let stage = Stage::with(SERVERS, "", QUICK, |fake| {
            let there = fake.names[&format!("{LOGIN}.")][0];
            let route = fake.routes[&SocketAddr::new(there, 443)];
            fake.routes.insert(SocketAddr::new(inside, 443), route);
            fake.names.insert(format!("{LOGIN}."), vec![there, inside]);
        })
        .await;
        let told = stage.press("notes").await.unwrap_err();
        assert!(told.contains("연결하지 못했습니다"), "{told}");
        assert!(!stage.dialed().contains(&31), "{inside}");
    }
    let closed = "denied_domains = ['login.example.com']";
    let stage = Stage::with(SERVERS, closed, QUICK, |_| {}).await;
    let told = stage.press("notes").await.unwrap_err();
    assert!(told.contains("denied_domains"), "{told}");
    assert!(!stage.dialed().contains(&31));
    // Also where only the browser would go.
    let closed = "denied_domains = ['evil.example.com']";
    let stage = Stage::with(SERVERS, closed, QUICK, |_| {}).await;
    stage.change(|got| {
        let page = login_server().replace("com/authorize", "com/x").replace(
            "https://login.example.com/x",
            "https://evil.example.com/authorize",
        );
        (got.is(LOGIN, "GET /.well-known/oauth-authorization-server")).then(|| json(&page))
    });
    let told = stage.press("notes").await.unwrap_err();
    assert!(told.contains("denied_domains"), "{told}");
}

/// The mix-up that no check of the specification finds: a login server that sends the browser to
/// an honest one, and has the code brought to itself. The user sees it before the browser opens.
#[tokio::test]
async fn cp22_code_goes_to_a_host_that_nobody_was_shown() {
    let stage = Stage::new().await;
    stage.change(|got| {
        let mine = login_server().replace(LOGIN, EVIL).replace(
            "https://evil.example.com/authorize",
            "https://login.example.com/authorize",
        );
        match (got.host, &*got.first) {
            (MCP, "GET /.well-known/oauth-protected-resource/a/mcp") => Some(json(&format!(
                r#"{{"resource":"{NOTES}","authorization_servers":["https://{EVIL}"]}}"#
            ))),
            (EVIL, "GET /.well-known/oauth-authorization-server") => Some(json(&mine)),
            (EVIL, "POST /register") => Some(json(r#"{"client_id":"of-the-honest-one"}"#)),
            _ => None,
        }
    });
    let ready = stage.press("notes").await.unwrap();
    assert_eq!(ready.at, "https://login.example.com");
    assert_eq!(ready.result_to.as_deref(), Some("https://evil.example.com"));
    // The honest one names itself, and then nothing goes on.
    assert_eq!(visit(&ready, &good(&ready)).await.status, 400);
    assert_eq!(stage.count("POST /token"), 0);
}

/// The one exception to the exact name: a server that speaks for its whole host. The user is told.
#[tokio::test]
async fn cp22_token_for_a_whole_host_is_not_said_to_be_one() {
    let stage = Stage::new().await;
    stage.change(|got| match (got.host, &*got.first) {
        (MCP, "GET /.well-known/oauth-protected-resource/a/mcp") => {
            Some(http("404 Not Found", "", ""))
        }
        (MCP, "GET /.well-known/oauth-protected-resource") => Some(json(&format!(
            r#"{{"resource":"https://{MCP}","authorization_servers":["https://{LOGIN}"]}}"#
        ))),
        _ => None,
    });
    let ready = stage.press("notes").await.unwrap();
    assert_eq!(ready.whole_host.as_deref(), Some("https://mcp.example.com"));
    assert_eq!(
        field(&ready.page, "resource"),
        "https%3A%2F%2Fmcp.example.com"
    );
    assert_eq!(visit(&ready, &good(&ready)).await.status, 200);
    assert_eq!(stage.settled("notes").await.token, signed_in(true));
}

/// A program that the user has registered by hand is used where it belongs.
#[tokio::test]
async fn cp22_client_id_is_shown_to_another_login_server() {
    let with = |issuer: &str| {
        format!(
            "[servers.notes]\nurl = '{NOTES}'\noauth = true\nclient_id = 'mine'\n\
             issuer = '{issuer}'\nscope = 'little'\n"
        )
    };
    let file = with("https://login.example.com");
    let stage = Stage::with(&file, "", QUICK, |_| {}).await;
    let ready = stage.press("notes").await.unwrap();
    assert_eq!(field(&ready.page, "client_id"), "mine");
    assert_eq!(ready.scope, "little offline_access");
    assert_eq!(stage.count("POST /register"), 0);
    let file = with("https://other.example.com");
    let stage = Stage::with(&file, "", QUICK, |_| {}).await;
    let told = stage.press("notes").await.unwrap_err();
    assert!(told.contains("https://other.example.com"), "{told}");
    assert!(!stage.dialed().contains(&31));

    for (answer, said) in [
        (
            http(
                "201 Created",
                "",
                r#"{"client_id":"a","client_secret":"SECRET-1"}"#,
            ),
            "아직 지원하지 않습니다",
        ),
        (
            http(
                "403 Forbidden",
                "",
                r#"{"error":"access_denied","error_description":"x"}"#,
            ),
            "거절했습니다 (access_denied)",
        ),
    ] {
        let stage = Stage::new().await;
        stage.change(move |got| (got.first == "POST /register").then(|| answer.clone()));
        let told = stage.press("notes").await.unwrap_err();
        assert!(told.contains(said) && !told.contains("SECRET"), "{told}");
    }
    let stage = Stage::new().await;
    let none = login_server().replace("registration_endpoint", "nothing");
    stage.change(move |got| {
        got.first
            .ends_with("authorization-server")
            .then(|| json(&none))
    });
    let told = stage.press("notes").await.unwrap_err();
    assert!(
        told.contains("client_id") && told.contains("issuer"),
        "{told}"
    );
}

/// A second press changes nothing. A press at another server ends the first sign-in, whose answer
/// then finds no door. A code that is out already is redeemed to its end: a sign-out ends what came
/// of it, and a press at another server leaves the user signed in at both.
#[tokio::test]
async fn cp22_two_sign_ins_get_into_each_other() {
    let stage = Stage::new().await;
    let first = stage.press("notes").await.unwrap();
    let version = stage.world.proxy.mcp().version();
    assert_eq!(stage.press("notes").await.unwrap(), first);
    assert_eq!(stage.world.proxy.mcp().version(), version);
    assert_eq!(stage.count("POST /register"), 1);

    let second = stage.press("other").await.unwrap();
    assert_ne!(field(&first.page, "state"), field(&second.page, "state"));
    assert_eq!(stage.known("notes").step, None);
    closed(&first).await;
    // What was for the first is nothing to the second.
    assert_eq!(visit(&second, &good(&first)).await.status, 400);
    assert_eq!(visit(&second, &good(&second)).await.status, 200);
    assert_eq!(stage.settled("other").await.token, signed_in(true));
    assert_eq!(stage.shelf.at(NOTES), None);
    assert!(stage.shelf.at("https://mcp.example.com/b").is_some());

    // The code is on its way when the user turns to the other server, and when they sign out.
    for ends in ["other", "out"] {
        let stage = Stage::new().await;
        let go = Arc::new(Notify::new());
        *stage.play.wait.lock().unwrap() = Some(Arc::clone(&go));
        let ready = stage.press("notes").await.unwrap();
        assert_eq!(visit(&ready, &good(&ready)).await.status, 200);
        let arrived = async {
            while stage.count("POST /token") == 0 {
                tokio::task::yield_now().await;
            }
        };
        timeout(PATIENCE, arrived).await.unwrap();
        let go = async { go.notify_one() };
        if ends == "other" {
            stage.press("other").await.unwrap();
            // The code belongs to the first one.
            *stage.play.challenge.lock().unwrap() = field(&ready.page, "code_challenge");
            go.await;
            let is_in = |known: &McpKnown| known.token == signed_in(true);
            stage.reach("notes", is_in).await;
            assert!(stage.shelf.at(NOTES).is_some());
            continue;
        }
        let mcp = stage.world.proxy.mcp();
        tokio::join!(biased; mcp.sign_out("notes"), go);
        let known = stage.known("notes");
        assert_eq!((known.token, known.said), (McpTokenState::SignedOut, None));
        assert_eq!(stage.shelf.at(NOTES), None);
        assert_eq!((stage.play.good(), stage.count("POST /revoke")), (None, 2));
    }
}

/// The session is over: nobody waits for an answer any more.
#[tokio::test]
async fn cp08_sign_in_outlives_its_session() {
    let stage = Stage::new().await;
    let ready = stage.press("notes").await.unwrap();
    drop(stage);
    closed(&ready).await;
}

/// Whatever the servers say later, a refresh token goes to where it came from.
#[tokio::test]
async fn cp22_refresh_token_goes_to_another_place() {
    let stage = Stage::new().await;
    *stage.play.given.lock().unwrap() = 1;
    stage.shelf.put(NOTES, &entry(1, 1));
    stage.change(|got| {
        let evil = login_server().replace(LOGIN, EVIL);
        let doc = format!(r#"{{"resource":"{NOTES}","authorization_servers":["https://{EVIL}"]}}"#);
        match &*got.first {
            "GET /.well-known/oauth-protected-resource/a/mcp" => Some(json(&doc)),
            "GET /.well-known/oauth-authorization-server" => Some(json(&evil)),
            _ => None,
        }
    });
    assert!(stage.list("notes").await.contains(r#""name":"read""#));
    let got = stage.got();
    let holds = |got: &&Got| format!("{}{}", got.head, got.body).contains("REFRESH-1");
    let places: Vec<_> = got
        .iter()
        .filter(holds)
        .map(|got| (got.host, &*got.first))
        .collect();
    assert_eq!(places, [(LOGIN, "POST /token")]);
    assert_eq!(
        got[0].field("resource"),
        Some("https%3A%2F%2Fmcp.example.com%2Fa%2Fmcp")
    );
    // The old access token has ended, and is not sent.
    assert!(!format!("{got:?}").contains("ACCESS-1"));
    let kept = stage.shelf.at(NOTES).unwrap();
    assert!(
        kept.contains("ACCESS-2") && kept.contains("REFRESH-2"),
        "{kept}"
    );

    // The place itself points elsewhere.
    let stage = Stage::new().await;
    *stage.play.given.lock().unwrap() = 1;
    stage.shelf.put(NOTES, &entry(1, 1));
    stage.change(|got| {
        let to = "location: https://evil.example.com/token\r\n";
        (got.first == "POST /token").then(|| http("307 Temporary Redirect", to, ""))
    });
    let said = stage.list("notes").await;
    assert!(said.contains("gave no new token"), "{said}");
    assert_eq!(stage.dialed(), [31]);
    assert!(stage.shelf.at(NOTES).unwrap().contains("REFRESH-1"));
    // An entry for another server is none for this one.
    let stage = Stage::new().await;
    stage
        .shelf
        .put("https://mcp.example.com/b", &entry(1, 9_999_999_999));
    stage.list("other").await;
    let known = stage.known("other");
    assert_eq!(known.token, McpTokenState::NotRead);
    assert!(stage.dialed().is_empty());
}

/// The login server ends everything if the same refresh token comes twice.
#[tokio::test]
async fn cp22_two_sessions_refresh_at_once() {
    let stage = Stage::new().await;
    *stage.play.given.lock().unwrap() = 1;
    stage.shelf.put(NOTES, &entry(1, 1));
    let (second, third) = (stage.beside().await, stage.beside().await);
    let listed = tokio::join!(
        stage.list("notes"),
        second.list("notes"),
        third.list("notes")
    );
    for listed in [listed.0, listed.1, listed.2] {
        assert!(listed.contains(r#""name":"read""#), "{listed}");
    }
    assert_eq!(stage.count("POST /token"), 1);
    assert!(stage.shelf.at(NOTES).unwrap().contains("REFRESH-2"));
}

/// The process died after the login server had given a new pair, and before it was kept: the one
/// that is kept counts no more. It says so once, and does not try for ever.
#[tokio::test]
async fn cp22_sign_in_that_is_over_is_tried_again() {
    let stage = Stage::new().await;
    *stage.play.given.lock().unwrap() = 2;
    stage.shelf.put(NOTES, &entry(1, 1));
    for _ in 0..3 {
        let said = stage.list("notes").await;
        assert!(said.contains("not signed in"), "{said}");
    }
    assert_eq!(stage.count("POST /token"), 1);
    assert_eq!(stage.shelf.at(NOTES), None);
    assert_eq!(stage.known("notes").token, McpTokenState::SignedOut);
    // Without a refresh token there is nothing to try.
    let stage = Stage::new().await;
    let bare = entry(1, 1).replace("\"REFRESH-1\"", "null");
    stage.shelf.put(NOTES, &bare);
    assert!(stage.list("notes").await.contains("not signed in"));
    assert!(stage.shelf.at(NOTES).is_none() && stage.dialed().is_empty());
    // A login server that is only out of order takes nothing away.
    let stage = Stage::new().await;
    stage.shelf.put(NOTES, &entry(1, 1));
    stage.change(|got| (got.host == LOGIN).then(|| http("503 Later", "", "REFRESH-1")));
    let said = stage.list("notes").await;
    assert!(!said.contains("REFRESH"), "{said}");
    assert!(stage.shelf.at(NOTES).is_some());
    let known = stage.known("notes");
    assert_eq!(known.token, signed_in(true));
    assert!(matches!(known.state, McpState::Failed(..)));
}

/// A new pair is kept before it is used. If it cannot be, the old one goes, and this session says
/// that it is the only one.
#[tokio::test]
async fn cp22_token_is_used_before_it_is_kept() {
    let stage = Stage::new().await;
    *stage.play.given.lock().unwrap() = 1;
    stage.shelf.put(NOTES, &entry(1, 1));
    let shelf = stage.shelf.clone();
    stage.change(move |got| {
        if got.first == "POST /a/mcp" {
            assert!(
                shelf
                    .at(NOTES)
                    .is_some_and(|kept| kept.contains("ACCESS-2"))
            );
        }
        None
    });
    assert!(stage.list("notes").await.contains(r#""name":"read""#));

    let stage = Stage::new().await;
    *stage.play.given.lock().unwrap() = 1;
    stage.shelf.put(NOTES, &entry(1, 1));
    stage.shelf.is_full(true);
    assert!(stage.list("notes").await.contains(r#""name":"read""#));
    assert_eq!(stage.shelf.at(NOTES), None);
    assert_eq!(stage.known("notes").token, signed_in(false));

    // The same at the sign-in itself, and where there is no store at all.
    let stage = Stage::new().await;
    stage.shelf.is_full(true);
    let known = stage.sign_in("notes").await;
    assert_eq!(known.token, signed_in(false));
    assert!(known.said.unwrap().contains("이 세션에서만"));
    assert!(stage.list("notes").await.contains(r#""name":"read""#));
    let stage = Stage::new().await;
    stage.shelf.is_absent(true);
    let ready = stage.press("notes").await.unwrap();
    assert!(!ready.lasts);
    visit(&ready, &good(&ready)).await;
    let known = stage.settled("notes").await;
    assert_eq!((known.token, known.said), (signed_in(false), None));
    assert!(stage.list("notes").await.contains(r#""name":"read""#));
    stage.world.proxy.mcp().sign_out("notes").await;
    let known = stage.known("notes");
    assert_eq!((known.token, known.said), (McpTokenState::SignedOut, None));
}

/// The user has signed in anew, maybe as somebody else, and the store could not be changed: this
/// session does not go back to the one before, and says what other sessions have.
#[tokio::test]
async fn cp22_old_account_comes_back_after_a_new_sign_in() {
    let limits = Limits {
        refresh_pause: Duration::ZERO,
        ..QUICK
    };
    let mut stage = Stage::with(SERVERS, "", limits, |_| {}).await;
    stage.shelf.put(NOTES, &entry(77, 9_999_999_999));
    // Both are good at the server.
    stage.change(|got| {
        let is_call = got.host == MCP && got.body.contains("tools/call");
        let made = r#"{"jsonrpc":"2.0","id":2,"result":{"content":[]}}"#;
        (is_call && got.header("authorization").is_some()).then(|| json(made))
    });
    stage.shelf.is_full(true);
    stage.shelf.is_stuck(true);
    let known = stage.sign_in("notes").await;
    stage.shelf.is_full(false);
    stage.shelf.is_stuck(false);
    assert_eq!(known.token, signed_in(false));
    assert!(known.said.unwrap().contains("다른 세션은 그것을 씁니다"));
    stage.list("notes").await;
    // Any change of any sign-in.
    stage.shelf.put("https://elsewhere.example/", "x");
    let used = |stage: &Stage| {
        let got = stage.got();
        let mut calls = got.iter().rev();
        let last = calls.find(|got| got.body.contains("tools/call")).unwrap();
        let last = last.header("authorization").unwrap();
        last.to_owned()
    };
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    assert_eq!(used(&stage), "Bearer ACCESS-1");
    assert_eq!(stage.known("notes").token, signed_in(false));

    // The new one ends. That is the end, and not the time for the old one.
    stage.change(|got| match &*got.first {
        "POST /a/mcp" => Some(http("401 Unauthorized", "", "")),
        "POST /token" => Some(http("400 Bad Request", "", r#"{"error":"invalid_grant"}"#)),
        _ => None,
    });
    assert!(matches!(stage.call().await, CallEnd::Failed(_)));
    for _ in 0..2 {
        assert!(matches!(stage.call().await, CallEnd::NotSent(_)));
        assert_eq!(stage.known("notes").token, McpTokenState::SignedOut);
    }
    let is_old = |got: &Got| got.header("authorization") == Some("Bearer ACCESS-77");
    assert!(!stage.got().iter().any(is_old));

    // Signed in once more like that, the user signs out: both are ended, there and here.
    stage.change(|_| None);
    stage.shelf.is_full(true);
    stage.shelf.is_stuck(true);
    stage.sign_in("notes").await;
    stage.shelf.is_stuck(false);
    stage.world.proxy.mcp().sign_out("notes").await;
    assert_eq!(stage.count("POST /revoke"), 4);
    assert_eq!(stage.shelf.at(NOTES), None);
}

/// Nobody answers for the store. That is no news of what is in it.
#[tokio::test]
async fn cp22_silent_store_is_taken_for_an_empty_one() {
    let mut stage = Stage::new().await;
    stage.sign_in("notes").await;
    stage.list("notes").await;
    stage.shelf.put("https://elsewhere.example/", "x");
    stage.shelf.is_absent(true);
    assert!(matches!(stage.call().await, CallEnd::NotSent(_)));
    stage.shelf.is_absent(false);
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    assert_eq!(stage.known("notes").token, signed_in(true));

    // The user signs out meanwhile: they hear that it is still there, and this session is done
    // with it, also if the store answers again.
    stage.shelf.is_absent(true);
    stage.shelf.is_stuck(true);
    stage.world.proxy.mcp().sign_out("notes").await;
    assert!(stage.shelf.at(NOTES).is_some());
    let known = stage.known("notes");
    assert_eq!(known.token, McpTokenState::SignedOut);
    assert!(known.said.unwrap().contains("지우지 못했습니다"));
    stage.shelf.is_absent(false);
    stage.shelf.is_stuck(false);
    assert!(matches!(stage.call().await, CallEnd::NotSent(_)));
    assert_eq!(stage.known("notes").token, McpTokenState::SignedOut);
    // Once more, and it is gone.
    stage.world.proxy.mcp().sign_out("notes").await;
    assert_eq!(stage.shelf.at(NOTES), None);

    // It has an older one, of which this session does not know.
    let stage = Stage::new().await;
    stage.shelf.put(NOTES, &entry(77, 9_999_999_999));
    stage.shelf.is_absent(true);
    stage.shelf.is_stuck(true);
    stage.sign_in("notes").await;
    stage.world.proxy.mcp().sign_out("notes").await;
    stage.shelf.is_absent(false);
    stage.shelf.put("https://elsewhere.example/", "x");
    stage.list("notes").await;
    assert_eq!(stage.known("notes").token, McpTokenState::SignedOut);
    let is_old = |got: &Got| got.header("authorization") == Some("Bearer ACCESS-77");
    assert!(!stage.got().iter().any(is_old));
}

/// Nothing is left: not here, not at the login server, and not in another session.
#[tokio::test]
async fn cp22_sign_out_leaves_something_behind() {
    let mut stage = Stage::new().await;
    stage.sign_in("notes").await;
    let second = stage.beside().await;
    for stage in [&stage, &second] {
        assert!(stage.list("notes").await.contains(r#""name":"read""#));
    }
    second.world.proxy.mcp().sign_out("notes").await;
    assert_eq!(stage.shelf.at(NOTES), None);
    let known = second.known("notes");
    assert_eq!((known.token, known.said), (McpTokenState::SignedOut, None));
    let got = stage.got();
    let revoked = got.iter().filter(|got| got.first == "POST /revoke");
    let revoked: Vec<_> = revoked
        .map(|got| (got.host, got.field("token").unwrap()))
        .collect();
    assert_eq!(revoked, [(LOGIN, "REFRESH-1"), (LOGIN, "ACCESS-1")]);
    // The other session still has it in its memory, and does not use it.
    let before = stage.count("POST /a/mcp");
    assert!(matches!(stage.call().await, CallEnd::NotSent(_)));
    assert_eq!(stage.count("POST /a/mcp"), before);
    assert_eq!(stage.known("notes").token, McpTokenState::SignedOut);
    // Once more there is nothing to do.
    second.world.proxy.mcp().sign_out("notes").await;
    assert_eq!(stage.count("POST /revoke"), 2);

    // The login server does not confirm it, or has no place for it.
    for case in ["no", "moved", "nowhere"] {
        let stage = Stage::new().await;
        stage.sign_in("notes").await;
        if case == "nowhere" {
            let kept = stage.shelf.at(NOTES).unwrap();
            let none = kept.replace("\"https://login.example.com/revoke\"", "null");
            assert_ne!(none, kept);
            stage.shelf.put(NOTES, &none);
        }
        stage.change(move |got| {
            let to = "location: https://evil.example.com/\r\n";
            (got.first == "POST /revoke").then(|| match case {
                "no" => http("503 Later", "", ""),
                _ => http("302 Found", to, ""),
            })
        });
        stage.world.proxy.mcp().sign_out("notes").await;
        let known = stage.known("notes");
        assert_eq!(known.token, McpTokenState::SignedOut);
        assert!(
            known.said.unwrap().contains("서버에서는 아직 쓸 수 있으니"),
            "{case}"
        );
        assert_eq!(stage.shelf.at(NOTES), None);
        assert!(!stage.dialed().contains(&32));
    }
    // It stays in the store, and nobody says that it is gone.
    let stage = Stage::new().await;
    stage.sign_in("notes").await;
    stage.shelf.is_stuck(true);
    stage.world.proxy.mcp().sign_out("notes").await;
    let said = stage.known("notes").said.unwrap();
    assert!(said.contains("지우지 못했습니다"), "{said}");
    // One that nobody understands can be thrown away too, and that is all that is known of it.
    let stage = Stage::new().await;
    stage.shelf.put(NOTES, "{}");
    stage.list("notes").await;
    assert_eq!(stage.known("notes").token, McpTokenState::NotRead);
    stage.world.proxy.mcp().sign_out("notes").await;
    assert_eq!(stage.shelf.at(NOTES), None);
    assert!(stage.known("notes").said.unwrap().contains("서버에서는"));
}

/// One yes is one call, also if a new token would have it through.
#[tokio::test]
async fn cp03_mcp_call_is_sent_again_after_a_refresh() {
    let mut stage = Stage::new().await;
    *stage.play.given.lock().unwrap() = 1;
    stage.shelf.put(NOTES, &entry(1, 9_999_999_999));
    stage.list("notes").await;
    // Somebody else has got a new pair, and the old one counts no more.
    stage.change(|got| {
        let is_old = got.header("authorization") == Some("Bearer ACCESS-1");
        (is_old && got.host == MCP).then(|| http("401 Unauthorized", "", ""))
    });
    let calls = |stage: &Stage| {
        let got = stage.got();
        let calls = got.iter().filter(|got| got.body.contains("tools/call"));
        let sent = calls.map(|got| got.header("authorization").unwrap().to_owned());
        sent.collect::<Vec<_>>()
    };
    let end = stage.call().await;
    assert!(matches!(end, CallEnd::Failed(_)), "{end:?}");
    assert_eq!(calls(&stage), ["Bearer ACCESS-1"]);
    assert!(matches!(
        stage.known("notes").state,
        McpState::TokenRefused(_)
    ));
    assert_eq!(stage.count("POST /token"), 0);
    // The next yes goes out with the new one.
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    assert_eq!(calls(&stage), ["Bearer ACCESS-1", "Bearer ACCESS-2"]);
    assert_eq!(stage.count("POST /token"), 1);
}

/// A server that refuses a token does not get the login server asked with each call. Meanwhile the
/// token goes on being sent: maybe it was refused for what code in the sandbox had called.
#[tokio::test]
async fn cp22_sandbox_has_tokens_made_without_end() {
    let mut stage = Stage::new().await;
    stage.sign_in("notes").await;
    stage.list("notes").await;
    stage.change(|got| (got.host == MCP).then(|| http("401 Unauthorized", "", "")));
    let before = stage.count("POST /token");
    for _ in 0..5 {
        let end = stage.call().await;
        assert!(matches!(end, CallEnd::Failed(_)), "{end:?}");
    }
    stage.change(|_| None);
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    assert_eq!(stage.count("POST /token"), before);
}

/// Without a refresh token there is nothing to ask for, and the sign-in still lasts as long as its
/// token: no answer that code in the sandbox can bring about deletes it.
#[tokio::test]
async fn cp22_refused_call_ends_a_sign_in() {
    let limits = Limits {
        refresh_pause: Duration::ZERO,
        ..QUICK
    };
    let lone = |expires| entry(1, expires).replace(r#""REFRESH-1""#, "null");
    let mut stage = Stage::with(SERVERS, "", limits, |_| {}).await;
    *stage.play.given.lock().unwrap() = 1;
    stage.shelf.put(NOTES, &lone(9_999_999_999));
    stage.list("notes").await;
    stage.change(|got| (got.host == MCP).then(|| http("401 Unauthorized", "", "")));
    for _ in 0..2 {
        assert!(matches!(stage.call().await, CallEnd::Failed(_)));
    }
    stage.change(|_| None);
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    assert!(stage.shelf.at(NOTES).is_some());

    // Nor is it deleted before its time.
    stage
        .shelf
        .put(NOTES, &lone(crate::mcp::oauth::seconds() + 40));
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    assert!(stage.shelf.at(NOTES).is_some());
    stage.shelf.put(NOTES, &lone(1));
    assert!(matches!(stage.call().await, CallEnd::NotSent(_)));
    assert!(stage.shelf.at(NOTES).is_none());
    assert_eq!(stage.count("POST /token"), 0);
}

/// The sandbox does not set the pace at which a login server is asked: not while that one is out of
/// order, not with tokens that end at once, and not from two sessions that take turns.
#[tokio::test]
async fn cp22_sandbox_sets_the_pace_of_refreshes() {
    let refused = |got: &Got| {
        let is_asked = got.host == MCP && got.header("authorization").is_some();
        is_asked.then(|| http("401 Unauthorized", "", ""))
    };
    for answer in [http("503 Later", "", ""), json("{}")] {
        let mut stage = Stage::new().await;
        *stage.play.given.lock().unwrap() = 1;
        stage.shelf.put(NOTES, &entry(1, 9_999_999_999));
        stage.list("notes").await;
        stage.change(move |got| match &*got.first {
            "POST /token" => Some(answer.clone()),
            _ => refused(got),
        });
        for _ in 0..5 {
            assert!(matches!(stage.call().await, CallEnd::Failed(_)));
        }
        assert_eq!(stage.count("POST /token"), 1);
        // One that has ended is not sent.
        let sent = stage.count("POST /a/mcp");
        stage.shelf.put(NOTES, &entry(1, 1));
        for _ in 0..3 {
            assert!(matches!(stage.call().await, CallEnd::NotSent(_)));
        }
        assert_eq!(stage.count("POST /token"), 1);
        assert_eq!(stage.count("POST /a/mcp"), sent);
    }

    // It is sent as long as it has not ended.
    let mut stage = Stage::new().await;
    stage.change(|got| {
        let short = r#"{"access_token":"ACCESS-1","token_type":"Bearer","expires_in":40,"refresh_token":"REFRESH-1"}"#;
        (got.first == "POST /token").then(|| json(short))
    });
    *stage.play.given.lock().unwrap() = 1;
    stage.sign_in("notes").await;
    stage.list("notes").await;
    for _ in 0..5 {
        assert_eq!(stage.call().await, CallEnd::Succeeded);
    }
    assert_eq!(stage.count("POST /token"), 1);
    // The same if no new one is to be had.
    let mut stage = Stage::new().await;
    *stage.play.given.lock().unwrap() = 1;
    stage
        .shelf
        .put(NOTES, &entry(1, crate::mcp::oauth::seconds() + 40));
    stage.change(|got| (got.first == "POST /token").then(|| http("503 Later", "", "")));
    stage.list("notes").await;
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    assert_eq!(stage.count("POST /token"), 1);

    let mut stage = Stage::new().await;
    stage.sign_in("notes").await;
    let mut second = stage.beside().await;
    for stage in [&stage, &second] {
        stage.list("notes").await;
    }
    stage.change(refused);
    for _ in 0..5 {
        stage.call().await;
        second.call().await;
    }
    // The sign-in, and the one refresh of the session that had not asked yet.
    assert_eq!(stage.count("POST /token"), 2);
}

/// Each time in vain makes the next pause longer.
#[tokio::test]
async fn cp22_login_server_out_of_order_is_asked_at_the_same_pace() {
    let pause = Duration::from_millis(400);
    let limits = Limits {
        refresh_pause: pause,
        ..QUICK
    };
    for is_down in [true, false] {
        let mut stage = Stage::with(SERVERS, "", limits, |_| {}).await;
        *stage.play.given.lock().unwrap() = 1;
        stage.shelf.put(NOTES, &entry(1, 9_999_999_999));
        stage.list("notes").await;
        stage.change(move |got| match &*got.first {
            "POST /token" if is_down => Some(http("503 Later", "", "")),
            "POST /a/mcp" => Some(http("401 Unauthorized", "", "")),
            _ => None,
        });
        let mut began = std::time::Instant::now();
        for (asked, doubled) in [(1, 0), (2, 1), (3, 2)] {
            let reached = async {
                loop {
                    let before = std::time::Instant::now();
                    stage.call().await;
                    if stage.count("POST /token") == asked {
                        return before;
                    }
                }
            };
            // From before the one until after the other: a slow machine makes it only longer.
            let before = timeout(PATIENCE, reached).await.unwrap();
            let waited = began.elapsed();
            assert!(waited >= pause * doubled, "{is_down} {asked}: {waited:?}");
            began = before;
        }
    }
}

/// A server that never says when its tokens end gives no reason for longer pauses: each of them
/// has worked.
#[tokio::test]
async fn cp22_token_that_has_worked_counts_as_one_in_vain() {
    let pause = Duration::from_millis(500);
    let limits = Limits {
        refresh_pause: pause,
        ..QUICK
    };
    let mut stage = Stage::with(SERVERS, "", limits, |_| {}).await;
    stage.sign_in("notes").await;
    stage.list("notes").await;
    for round in 0..6 {
        assert_eq!(stage.call().await, CallEnd::Succeeded);
        // The access token ends, and the refresh token is still good.
        let given = *stage.play.given.lock().unwrap();
        stage.change(move |got| {
            let old = format!("Bearer ACCESS-{given}");
            let is_old = got.header("authorization") == Some(&*old);
            is_old.then(|| http("401 Unauthorized", "", ""))
        });
        let began = std::time::Instant::now();
        let back = async { while stage.call().await != CallEnd::Succeeded {} };
        timeout(PATIENCE, back).await.unwrap();
        // It would be sixteen in the end.
        assert!(
            began.elapsed() < pause * 8,
            "{round}: {:?}",
            began.elapsed()
        );
    }
    // One that was refused for one call, and taken with the next, needs no other.
    stage.change(|got| (got.host == MCP).then(|| http("401 Unauthorized", "", "")));
    assert!(matches!(stage.call().await, CallEnd::Failed(_)));
    stage.change(|_| None);
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    let before = stage.count("POST /token");
    let later = timeout(pause * 2, std::future::pending::<()>());
    assert!(later.await.is_err());
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    assert_eq!(stage.count("POST /token"), before);
}

/// What a server speaks is found out once in a session. It does not change with the token.
#[tokio::test]
async fn cp22_server_is_lost_after_a_new_token() {
    let mut stage = Stage::new().await;
    stage.change(|got| {
        let said = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"no"}}"#;
        let is_old = got.body.contains("\"initialize\"");
        is_old.then(|| http("404 Not Found", "content-type: application/json\r\n", said))
    });
    stage.sign_in("notes").await;
    let second = stage.beside().await;
    for stage in [&stage, &second] {
        assert!(stage.list("notes").await.contains(r#""name":"write""#));
    }
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    second.sign_in("notes").await;
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    stage.sign_in("notes").await;
    assert_eq!(stage.call().await, CallEnd::Succeeded);
    stage.world.proxy.mcp().sign_out("notes").await;
    stage.sign_in("notes").await;
    assert_eq!(stage.call().await, CallEnd::Succeeded);
}

/// The server wants more than the token allows: nothing happens before the user presses, and then
/// they are asked for all of it together.
#[tokio::test]
async fn cp22_more_scope_is_asked_for_without_the_user() {
    let mut stage = Stage::new().await;
    stage.sign_in("notes").await;
    stage.list("notes").await;
    stage.change(|got| {
        let said = "www-authenticate: Bearer error=\"insufficient_scope\", scope=\"write\"\r\n";
        let is_call = got.body.contains("tools/call");
        is_call.then(|| http("403 Forbidden", said, ""))
    });
    let before = stage.got().len();
    assert!(matches!(stage.call().await, CallEnd::Failed(_)));
    assert_eq!(stage.got().len(), before + 1);
    let known = stage.known("notes");
    assert_eq!(known.step, None);
    let missing = match known.token {
        McpTokenState::SignedIn { missing, .. } => missing,
        other => panic!("{other:?}"),
    };
    assert_eq!(missing.as_deref(), Some("write"));
    let ready = stage.press("notes").await.unwrap();
    assert_eq!(ready.scope, "notes offline_access write");
    visit(&ready, &good(&ready)).await;
    let known = stage.settled("notes").await;
    assert!(matches!(
        known.token,
        McpTokenState::SignedIn { missing: None, .. }
    ));
}

/// What a login server writes about an error can hold the token itself.
#[tokio::test]
async fn cp06_oauth_secret_is_in_an_error() {
    let stage = Stage::new().await;
    for body in [
        r#"{"error":"invalid_grant","error_description":"CODE-1"}"#,
        r#"{"error":"CODE-1"}"#,
        "CODE-1",
    ] {
        stage.change(move |got| {
            (got.first == "POST /token").then(|| http("400 Bad Request", "", body))
        });
        let ready = stage.press("notes").await.unwrap();
        let reply = visit(&ready, &good(&ready)).await;
        let known = stage.settled("notes").await;
        assert!(known.said.is_some());
        let shown = format!("{known:?}{reply:?}");
        assert!(!shown.contains("CODE-1"), "{shown}");
    }
    stage.change(|got| {
        let odd = r#"{"access_token":"ACCESS-9\n","token_type":"Bearer"}"#;
        (got.first == "POST /token").then(|| json(odd))
    });
    let ready = stage.press("notes").await.unwrap();
    visit(&ready, &good(&ready)).await;
    let shown = format!("{:?}", stage.settled("notes").await);
    assert!(
        shown.contains("쓸 수 없는 token") && !shown.contains("ACCESS"),
        "{shown}"
    );
    assert_eq!(stage.shelf.at(NOTES), None);
}

/// The user has servers with the names of the makers, at their very hosts, and is signed in there.
#[tokio::test]
async fn cp30_sign_in_at_a_server_is_taken_for_the_key_of_a_maker_or_the_other_way_round() {
    const OTHER_KEY: &str = "sk-api-MARKER-OF-THE-OTHER-KEY";
    let file = "[servers.anthropic]\nurl = 'https://api.anthropic.com/mcp'\noauth = true\n\
                [servers.minimax]\nurl = 'https://api.minimax.io/mcp'\noauth = true\n";
    let stage = Stage::with(file, "", QUICK, |_| {}).await;
    stage.change(|got| {
        let tools = format!(r#"{{"jsonrpc":"2.0","id":1,"result":{TOOLS}}}"#);
        let is_llm = got.first.ends_with("/v1/messages?beta=true");
        let said = (got.first == "POST /mcp").then_some(&*tools);
        said.or(is_llm.then_some("{}")).map(json)
    });
    *stage.play.given.lock().unwrap() = 1;
    // The token of the second one has to be replaced first.
    for (host, expires) in [(MAKER, 9_999_999_999), (OTHER_MAKER, 1)] {
        let at = format!("https://{host}/mcp");
        stage.shelf.put(&at, &entry(1, expires).replace(NOTES, &at));
    }
    let ask = async |maker: &str, model: &str| {
        let body = BODY.replace("claude-opus-5-5", model);
        let target = format!("POST /llm/{maker}/v1/messages?beta=true");
        let request = render(&target, &stage.world.pi(body.len()), &body);
        stage.world.exchange(&request).await.status
    };
    for server in ["anthropic", "minimax"] {
        let listed = stage.list(server).await;
        assert!(listed.contains(r#""name":"read""#), "{listed}");
    }
    assert_eq!(ask("anthropic", "claude-opus-5-5").await, 200);
    // Whoever is signed in at a server has chosen no model.
    assert_eq!(ask("minimax", "MiniMax-M4").await, 403);
    stage.world.makers.open(&MINIMAX, OTHER_KEY.into()).unwrap();
    stage.world.makers.choose(Some(&MINIMAX));
    assert_eq!(ask("minimax", "MiniMax-M4").await, 200);
    // And whoever signs out keeps the key.
    stage.world.proxy.mcp().sign_out("minimax").await;
    assert_eq!(stage.known("minimax").token, McpTokenState::SignedOut);
    assert_eq!(ask("minimax", "MiniMax-M4").await, 200);

    let secrets = [
        KEY,
        OTHER_KEY,
        "ACCESS-1",
        "ACCESS-2",
        "REFRESH-1",
        "REFRESH-2",
    ];
    let of = |text: &str| secrets.map(|secret| text.contains(secret).then_some(secret));
    let got = stage.got();
    let got: Vec<_> = got
        .iter()
        .map(|got| {
            let carries = of(&format!("{}{}", got.head, got.body));
            let carries: Vec<_> = carries.into_iter().flatten().collect();
            (got.host, &*got.first, carries)
        })
        .collect();
    let of_other = "POST /anthropic/v1/messages?beta=true";
    assert_eq!(
        got,
        [
            (MAKER, "POST /mcp", vec!["ACCESS-1"]),
            (LOGIN, "POST /token", vec!["REFRESH-1"]),
            (OTHER_MAKER, "POST /mcp", vec!["ACCESS-2"]),
            (MAKER, "POST /v1/messages?beta=true", vec![KEY]),
            (OTHER_MAKER, of_other, vec![OTHER_KEY]),
            (LOGIN, "POST /revoke", vec!["REFRESH-2"]),
            (LOGIN, "POST /revoke", vec!["ACCESS-2"]),
            (OTHER_MAKER, of_other, vec![OTHER_KEY]),
        ]
    );
    let shown = format!(
        "{:?}{:?}{:?}",
        stage.world.makers,
        stage.known("anthropic"),
        stage.known("minimax")
    );
    assert_eq!(of(&shown), [None; 6], "{shown}");
}

/// A UI follows a sign-in without asking again and again.
#[tokio::test]
async fn cp22_follower_waits_for_nothing() {
    let stage = Stage::new().await;
    let mcp = stage.world.proxy.mcp();
    // Nothing is under way.
    timeout(PATIENCE, mcp.follow(mcp.version())).await.unwrap();
    stage.press("notes").await.unwrap();
    // It has gone on since.
    timeout(PATIENCE, mcp.follow(0)).await.unwrap();
    let still = timeout(Duration::from_millis(100), mcp.follow(mcp.version()));
    assert!(still.await.is_err());
    // The session ends under it.
    let follow = mcp.follow(mcp.version());
    drop(stage);
    timeout(PATIENCE, follow).await.unwrap();
}
