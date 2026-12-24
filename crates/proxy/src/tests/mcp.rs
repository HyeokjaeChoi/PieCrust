//! A remote MCP server: what of the sandbox's words reaches it, what of its words comes back, and
//! how often a call goes out, whatever the server does.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use piecrust_policy::approval::{Action, Effect};
use piecrust_policy::mcp::{self, AllowedCall, McpCall, Name, ToolName};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, mpsc};
use tokio::time::timeout;

use super::{Authority, Limits, Reply, World, approve, read_request, render, with};
use crate::{CallEnd, Fake, HeldCall, McpState, McpToken, McpTokenState, Question};

const PATIENCE: Duration = Duration::from_secs(20);
const ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
const ELSEWHERE: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 35));
/// Stands for the user's token.
const TOKEN: &str = "lin_MARKER-OF-THE-MCP-TOKEN";
/// Stands for whatever one side must not learn from the other.
const MARK: &str = "MARKER-THAT-STAYS";
const SERVERS: &str = "[servers.linear]\nurl = 'https://mcp.example.com/v1/mcp'\ntoken = true\n\
                       allow = ['get_issue']\n\
                       [servers.open]\nurl = 'https://mcp.example.com/open'\n";
const TOOLS: &str = r#"{"tools":[{"name":"create_issue","description":"makes one","inputSchema":{"type":"object"}},{"name":"get_issue","inputSchema":{"type":"object"}}]}"#;
const ASKED: &str = r#"{"name":"create_issue","arguments":{"title":"a"}}"#;
const ALLOWED: &str = r#"{"name":"get_issue","arguments":{"id":7}}"#;
const GOOD: &str = r#"{"content":[{"type":"text","text":"made"}],"isError":false}"#;
const LOST: &str = "Nobody knows";
const QUICK: Limits = Limits {
    question_pause: Duration::ZERO,
    ..Limits::PRODUCT
};

/// One request, as the server got it.
#[derive(Debug, Clone)]
struct Got {
    head: String,
    body: String,
}

impl Got {
    fn method(&self) -> &str {
        let rest = self.body.split_once(r#""method":""#);
        rest.and_then(|(_, rest)| rest.split_once('"'))
            .map_or("", |(method, _)| method)
    }

    fn header(&self, name: &str) -> Option<&str> {
        let mut lines = self.head.lines();
        lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
    }
}

/// What the server does with one request.
enum Does {
    /// Writes this and closes.
    Says(String),
    /// Writes this, and then nothing more, and stays.
    Hangs(String),
    /// Says this once it is told to.
    Waits(Arc<Notify>, String),
}

type Call = Box<dyn Fn() -> Does + Send + Sync>;
type Script = Arc<dyn Fn(&Got) -> Does + Send + Sync>;

struct Remote {
    world: World,
    questions: mpsc::Receiver<Question>,
    got: Arc<Mutex<Vec<Got>>>,
    /// The addresses whose token was asked for.
    tokens: Arc<Mutex<Vec<String>>>,
    /// Whether the server takes connections.
    up: Arc<AtomicBool>,
}

fn http(status: &str, headers: &str, body: &str) -> String {
    let length = body.len();
    format!("HTTP/1.1 {status}\r\n{headers}content-length: {length}\r\n\r\n{body}")
}

fn json(body: &str) -> String {
    http("200 OK", "content-type: application/json\r\n", body)
}

fn answer(id: u64, result: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#)
}

fn error(id: u64, code: i32, message: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"error":{{"code":{code},"message":"{message}"}}}}"#)
}

/// A server of the new revision that answers calls with this.
fn new(call: impl Fn() -> Does + Send + Sync + 'static) -> Script {
    Arc::new(move |got| match got.method() {
        "tools/list" => Does::Says(json(&answer(1, TOOLS))),
        "tools/call" => call(),
        other => panic!("{other}"),
    })
}

/// One that wants a session first.
fn old(call: impl Fn() -> Does + Send + Sync + 'static) -> Script {
    Arc::new(move |got| {
        let session = got.header("mcp-session-id");
        match got.method() {
            "initialize" => Does::Says(http(
                "200 OK",
                "content-type: application/json\r\nmcp-session-id: s-1\r\n",
                &answer(1, r#"{"protocolVersion":"2025-06-18","capabilities":{}}"#),
            )),
            _ if session != Some("s-1") => Does::Says(http("400 Bad Request", "", "no session")),
            "notifications/initialized" => Does::Says(http("202 Accepted", "", "")),
            "tools/list" => Does::Says(json(&answer(1, TOOLS))),
            "tools/call" => call(),
            other => panic!("{other}"),
        }
    })
}

fn good() -> Does {
    Does::Says(json(&answer(2, GOOD)))
}

impl Remote {
    async fn new(script: Script) -> Self {
        Self::with(script, QUICK, |_| {}).await
    }

    async fn with(script: Script, limits: Limits, change: impl FnOnce(&mut Fake)) -> Self {
        let tokens = Arc::new(Mutex::new(Vec::new()));
        let asked = Arc::clone(&tokens);
        let token: McpToken = Arc::new(move |address| {
            asked.lock().unwrap().push(address.to_string());
            Ok(Some(TOKEN.into()))
        });
        let mut remote = Self::with_token(script, limits, change, token).await;
        remote.tokens = tokens;
        remote
    }

    async fn with_token(
        script: Script,
        limits: Limits,
        change: impl FnOnce(&mut Fake),
        token: McpToken,
    ) -> Self {
        let authority = Authority::new();
        let acceptor = authority.server("mcp.example.com");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let listening = listener.local_addr().unwrap();
        let (got, up) = (Arc::default(), Arc::new(AtomicBool::new(true)));
        let (all, is_up): (Arc<Mutex<Vec<Got>>>, _) = (Arc::clone(&got), Arc::clone(&up));
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                if !is_up.load(Ordering::SeqCst) {
                    continue;
                }
                let (acceptor, script) = (acceptor.clone(), Arc::clone(&script));
                let all = Arc::clone(&all);
                tokio::spawn(async move {
                    let Ok(mut stream) = acceptor.accept(stream).await else {
                        return;
                    };
                    let seen = read_request(&mut stream).await;
                    let got = Got {
                        head: seen.head,
                        body: String::from_utf8(seen.body).unwrap(),
                    };
                    let does = script(&got);
                    all.lock().unwrap().push(got);
                    if let Does::Waits(go, _) = &does {
                        go.notified().await;
                    }
                    let (Does::Says(text) | Does::Hangs(text) | Does::Waits(_, text)) = &does;
                    let _gone = stream.write_all(text.as_bytes()).await;
                    match does {
                        Does::Says(_) | Does::Waits(..) => drop(stream.shutdown().await),
                        Does::Hangs(_) => drop(stream.read(&mut [0; 1]).await),
                    }
                });
            }
        });
        let mut fake = Fake {
            names: [("mcp.example.com.".to_owned(), vec![ADDRESS])].into(),
            routes: [ADDRESS, ELSEWHERE]
                .map(|address| (SocketAddr::new(address, 443), listening))
                .into(),
            root: authority.root.clone(),
            ..Fake::default()
        };
        change(&mut fake);
        let servers = mcp::parse(SERVERS).unwrap();
        let servers = servers.remote();
        let servers = servers.map(|(name, remote)| (name.clone(), remote.clone()));
        let (ask, questions) = mpsc::channel(16);
        let git = Arc::new(|| Ok(None));
        let servers = (servers.collect(), token);
        Self {
            world: World::with_mcp("", fake, limits, git, ask, servers).await,
            questions,
            got,
            tokens: Arc::default(),
            up,
        }
    }

    fn got(&self) -> Vec<Got> {
        self.got.lock().unwrap().clone()
    }

    fn methods(&self) -> Vec<String> {
        let got = self.got();
        got.iter().map(|got| got.method().to_owned()).collect()
    }

    fn calls(&self) -> usize {
        self.methods()
            .iter()
            .filter(|method| *method == "tools/call")
            .count()
    }

    fn state(&self) -> McpState {
        self.known().state
    }

    fn known(&self) -> crate::McpKnown {
        let name = Name::parse("linear").unwrap();
        self.world.proxy.mcp().known(&name).unwrap()
    }

    fn post(&self, server: &str, body: &str) -> Vec<u8> {
        let first = format!("POST /mcp/{server}");
        let headers = with(self.world.pi(body.len()), "authorization", &["none"]);
        render(&first, &headers, body)
    }

    async fn say(&self, body: &str) -> String {
        said(&self.world.exchange(&self.post("linear", body)).await).to_owned()
    }

    async fn call(&self, id: u64, params: &str) -> TcpStream {
        let mut client = self.world.connect().await;
        let body = request(id, "tools/call", params);
        let sent = client.write_all(&self.post("linear", &body)).await;
        sent.unwrap();
        client
    }

    async fn question(&mut self) -> Question {
        let question = timeout(PATIENCE, self.questions.recv()).await;
        question.expect("nobody is asked").unwrap()
    }

    async fn asked(&mut self) -> Box<HeldCall<McpCall>> {
        match self.question().await {
            Question::Mcp(held) => held,
            other => panic!("{other:?}"),
        }
    }

    async fn allowed(&mut self) -> Box<HeldCall<AllowedCall>> {
        match self.question().await {
            Question::AllowedMcp(held) => held,
            other => panic!("{other:?}"),
        }
    }

    /// One call with the user's yes: how it ended, and what the sandbox hears.
    async fn approved(&mut self) -> (CallEnd, String) {
        let mut client = self.call(5, ASKED).await;
        let held = self.asked().await;
        let caller = held.caller();
        let (end, text) = send(*held).await;
        caller.tell(text);
        let reply = Reply::read(&mut client).await;
        assert_eq!(reply.status, 200, "{reply:?}");
        (end, said(&reply).to_owned())
    }
}

async fn send(held: HeldCall<McpCall>) -> (CallEnd, String) {
    let effect = approve(Action::McpCall(held.call().clone()));
    let Effect::StartMcpCall(approved) = effect else {
        panic!("{effect:?}");
    };
    timeout(PATIENCE, held.send(approved))
        .await
        .expect("no end")
}

fn request(id: u64, method: &str, params: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#)
}

/// The one message of an answer.
fn said(reply: &Reply) -> &str {
    if reply.head.contains("content-type: text/event-stream") {
        let event = reply.body.rsplit_once("event: message\ndata: ");
        let event = event.and_then(|(_, data)| data.strip_suffix("\n\n"));
        return event.unwrap_or_else(|| panic!("{reply:?}"));
    }
    &reply.body
}

fn chunked(pieces: &[&str], end: &str) -> String {
    let pieces = pieces.iter();
    let body: String = pieces
        .map(|piece| format!("{:x}\r\n{piece}\r\n", piece.len()))
        .collect();
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: \
         chunked\r\n\r\n{body}{end}"
    )
}

#[tokio::test]
async fn cp03_mcp_call_is_sent_twice() {
    use Does::{Hangs, Says, Waits};

    let result = answer(2, GOOD);
    let event = format!("data: {result}\n\n");
    let plain = "content-type: application/json\r\n";
    let of = |status: &str, body: &str| Says(http(status, plain, body));
    let failed = |why: &str| CallEnd::Failed(why.to_owned());
    let long = format!("data: {}\n\n", "a".repeat(200));
    let refused = "서버가 token을 받지 않았습니다";
    let status = |status: u16| failed(&format!("서버가 상태 {status}로 답했습니다"));
    let after = |headers: &str, body: &str| Says(http("200 OK", headers, body));

    // What the server does with the call, and what the user hears.
    let table: Vec<(&str, Does, CallEnd)> = vec![
        ("result", Says(json(&result)), CallEnd::Succeeded),
        (
            "a stream, with other messages before the result and after it",
            Says(chunked(
                &[
                    ": hello\n\n",
                    &format!("data: {}\n\n", error(1, -1, "of the list")),
                    "id: 1\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\n",
                    &event,
                    &format!("data: {}\n\n", error(2, -1, "late")),
                ],
                "0\r\n\r\n",
            )),
            CallEnd::Succeeded,
        ),
        (
            "a stream that stays open after the result",
            Hangs(chunked(&[&event], "")),
            CallEnd::Succeeded,
        ),
        (
            "isError",
            Says(json(&answer(
                2,
                r#"{"content":[{"type":"text","text":"no team"}],"isError":true}"#,
            ))),
            failed("no team"),
        ),
        (
            "an error of JSON-RPC",
            Says(json(&error(2, -32602, "bad title"))),
            failed("bad title"),
        ),
        (
            "wants more input",
            Says(json(&answer(2, r#"{"resultType":"input_required"}"#))),
            failed("서버가 입력을 더 요구합니다"),
        ),
        (
            "400 with words",
            of("400 Bad Request", &error(2, -32602, "bad title")),
            failed("bad title"),
        ),
        ("400", of("400 Bad Request", "<html>"), status(400)),
        ("401", of("401 Unauthorized", ""), failed(refused)),
        ("403", of("403 Forbidden", ""), status(403)),
        ("404", of("404 Not Found", ""), status(404)),
        ("429", of("429 Too Many Requests", ""), status(429)),
        // Nobody knows, from here on.
        (
            "307 to another host",
            Says(http(
                "307 Temporary Redirect",
                "location: https://elsewhere.example/v1/mcp\r\n",
                "",
            )),
            CallEnd::Unknown,
        ),
        (
            "302 to itself",
            Says(http("302 Found", "location: /v1/mcp\r\n", "")),
            CallEnd::Unknown,
        ),
        (
            "303 to the result",
            Says(http("303 See Other", "location: /v1/mcp/done\r\n", "")),
            CallEnd::Unknown,
        ),
        ("304", of("304 Not Modified", ""), CallEnd::Unknown),
        ("408", of("408 Request Timeout", ""), CallEnd::Unknown),
        ("nothing", Says(String::new()), CallEnd::Unknown),
        (
            "half a head",
            Says("HTTP/1.1 200 OK\r\ncont".to_owned()),
            CallEnd::Unknown,
        ),
        (
            "no HTTP",
            Says("hello\r\n\r\n".to_owned()),
            CallEnd::Unknown,
        ),
        (
            "101",
            Says(
                "HTTP/1.1 101 Switching Protocols\r\nupgrade: x\r\nconnection: upgrade\r\n\r\n"
                    .to_owned(),
            ),
            CallEnd::Unknown,
        ),
        ("202", of("202 Accepted", ""), CallEnd::Unknown),
        (
            "201 with a result",
            of("201 Created", &result),
            CallEnd::Unknown,
        ),
        (
            "204",
            Says("HTTP/1.1 204 No Content\r\n\r\n".to_owned()),
            CallEnd::Unknown,
        ),
        (
            "500 with words",
            of("500 Internal Server Error", &error(2, -32603, "it broke")),
            CallEnd::Unknown,
        ),
        ("502", of("502 Bad Gateway", ""), CallEnd::Unknown),
        ("504", of("504 Gateway Timeout", ""), CallEnd::Unknown),
        (
            "half a body",
            Says(format!(
                "HTTP/1.1 200 OK\r\n{plain}content-length: {}\r\n\r\n{result}",
                result.len() + 1
            )),
            CallEnd::Unknown,
        ),
        (
            "a stream that is cut",
            Says(chunked(&["data: {\"js"], "")),
            CallEnd::Unknown,
        ),
        (
            "a stream without the result",
            Says(chunked(
                &["data: {\"jsonrpc\":\"2.0\",\"method\":\"x\"}\n\n"],
                "0\r\n\r\n",
            )),
            CallEnd::Unknown,
        ),
        (
            "a result that no empty line ends",
            Says(chunked(&[event.trim_end()], "0\r\n\r\n")),
            CallEnd::Unknown,
        ),
        ("another ID", Says(json(&answer(3, GOOD))), CallEnd::Unknown),
        (
            "the ID as text",
            Says(json(&result.replace("\"id\":2", "\"id\":\"2\""))),
            CallEnd::Unknown,
        ),
        (
            "the ID of nobody",
            Says(json(&error(2, 1, "x").replace("\"id\":2", "\"id\":null"))),
            CallEnd::Unknown,
        ),
        (
            "both a result and an error",
            Says(json(
                &result.replace("\"id\":2", "\"id\":2,\"error\":{\"code\":1}"),
            )),
            CallEnd::Unknown,
        ),
        (
            "neither",
            Says(json(r#"{"jsonrpc":"2.0","id":2}"#)),
            CallEnd::Unknown,
        ),
        (
            "a batch",
            Says(json(&format!("[{result}]"))),
            CallEnd::Unknown,
        ),
        ("no JSON", Says(json("made")), CallEnd::Unknown),
        (
            "content that is no list",
            Says(json(&answer(2, r#"{"content":"made"}"#))),
            CallEnd::Unknown,
        ),
        (
            "a kind of result that nobody knows",
            Says(json(&answer(2, r#"{"resultType":"task","content":[]}"#))),
            CallEnd::Unknown,
        ),
        (
            "HTML",
            after("content-type: text/html\r\n", &result),
            CallEnd::Unknown,
        ),
        ("no type", after("", &result), CallEnd::Unknown),
        (
            "two types",
            after(&format!("{plain}{plain}"), &result),
            CallEnd::Unknown,
        ),
        (
            "compressed",
            after(&format!("{plain}content-encoding: gzip\r\n"), &result),
            CallEnd::Unknown,
        ),
        ("silence", Hangs(String::new()), CallEnd::Unknown),
        (
            "silence after the head",
            Hangs(chunked(&[": \n\n"], "")),
            CallEnd::Unknown,
        ),
        (
            "too much",
            Says(chunked(&[&long, &long, &long, &event], "0\r\n\r\n")),
            CallEnd::Unknown,
        ),
    ];
    let limits = Limits {
        mcp_call_time: Duration::from_secs(1),
        mcp_answer: 500,
        ..QUICK
    };
    for (name, does, expected) in table {
        let does = Arc::new(does);
        let scripts: [fn(Call) -> Script; 2] = [new, old];
        for script in scripts {
            let does = Arc::clone(&does);
            let again = move || match &*does {
                Says(text) => Says(text.clone()),
                Hangs(text) => Hangs(text.clone()),
                Waits(go, text) => Waits(Arc::clone(go), text.clone()),
            };
            let mut remote = Remote::with(script(Box::new(again)), limits, |_| {}).await;
            let (end, told) = remote.approved().await;
            assert_eq!(end, expected, "{name}: {told}");
            assert_eq!(remote.calls(), 1, "{name}");
            assert!(
                told.starts_with(r#"{"jsonrpc":"2.0","id":5,"result":{"#),
                "{told}"
            );
            let is_error = told.ends_with(r#""isError":true}}"#);
            assert_eq!(is_error, end != CallEnd::Succeeded, "{name}: {told}");
            assert_eq!(
                told.contains(LOST),
                end == CallEnd::Unknown,
                "{name}: {told}"
            );
            // The next one is a request of its own, and nothing of the first goes along.
            let (_, told) = remote.approved().await;
            assert_eq!(remote.calls(), 2, "{name}: {told}");
            // Nothing else was reached.
            let dialed = remote.world.dialed();
            assert!(dialed.iter().all(|to| to.ip() == ADDRESS), "{name}");
        }
    }
}

/// Before the first byte of a call nothing can have happened, and the user hears so.
#[tokio::test]
async fn cp03_mcp_call_that_never_left_is_unknown() {
    for script in [new(good), old(good)] {
        let mut remote = Remote::new(script).await;
        let mut client = remote.call(5, ASKED).await;
        let held = remote.asked().await;
        let caller = held.caller();
        remote.up.store(false, Ordering::SeqCst);
        let (end, told) = send(*held).await;
        assert_eq!(
            end,
            CallEnd::NotSent("서버에 연결하지 못했습니다".to_owned())
        );
        caller.tell(told);
        let reply = Reply::read(&mut client).await;
        assert!(
            said(&reply).contains("PieCrust did not send the call: "),
            "{reply:?}"
        );
        assert_eq!(remote.calls(), 0);
        remote.up.store(true, Ordering::SeqCst);
        assert_eq!(remote.approved().await.0, CallEnd::Succeeded);
        assert_eq!(remote.calls(), 1);
    }
}

/// The server has forgotten the session. The call was not carried out, and is not sent again. The
/// next one starts with a new session.
#[tokio::test]
async fn cp03_lost_mcp_session_sends_the_call_again() {
    let forgot = Arc::new(AtomicBool::new(true));
    let is_first = Arc::clone(&forgot);
    let mut remote = Remote::new(old(move || {
        if is_first.swap(false, Ordering::SeqCst) {
            return Does::Says(http("404 Not Found", "", ""));
        }
        good()
    }))
    .await;
    let (end, _) = remote.approved().await;
    assert!(matches!(end, CallEnd::Failed(_)), "{end:?}");
    let before = remote.methods().len();
    assert_eq!(remote.approved().await.0, CallEnd::Succeeded);
    let session = ["initialize", "notifications/initialized", "tools/call"];
    assert_eq!(remote.methods()[before..], session);
}

const NEW_META: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"PieCrust","version":"VERSION"},"io.modelcontextprotocol/clientCapabilities":{}}"#;

/// Every byte that the server gets, against constants.
#[tokio::test]
async fn cp20_something_else_reaches_the_server() {
    let head = |more: &str, length: usize| {
        format!(
            "POST /v1/mcp HTTP/1.1\r\nhost: mcp.example.com\r\nuser-agent: \
             PieCrust/VERSION\r\naccept-encoding: identity\r\naccept: application/json, \
             text/event-stream\r\ncontent-type: application/json\r\nauthorization: Bearer \
             {TOKEN}\r\n{more}content-length: {length}\r\n\r\n"
        )
    };
    let message = |id: &str, method: &str, params: &str| {
        format!(r#"{{"jsonrpc":"2.0",{id}"method":"{method}","params":{{{params}}}}}"#)
    };
    let call = r#""name":"create_issue","arguments":{"title":"a","MARKER":["b"]}"#;
    let fresh = |method: &str, name: &str| {
        format!("mcp-protocol-version: 2026-07-28\r\nmcp-method: {method}\r\n{name}")
    };
    let probe = (
        fresh("tools/list", ""),
        message(r#""id":1,"#, "tools/list", NEW_META),
    );
    let of_new = vec![
        probe.clone(),
        (
            fresh("tools/call", "mcp-name: create_issue\r\n"),
            message(r#""id":2,"#, "tools/call", &format!("{call},{NEW_META}")),
        ),
    ];
    let session = "mcp-protocol-version: 2025-06-18\r\nmcp-session-id: s-1\r\n";
    let hello = r#""protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"PieCrust","version":"VERSION"}"#;
    let of_old = vec![
        probe,
        (String::new(), message(r#""id":1,"#, "initialize", hello)),
        (
            session.to_owned(),
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_owned(),
        ),
        (session.to_owned(), message(r#""id":1,"#, "tools/list", "")),
        (
            session.to_owned(),
            message(r#""id":2,"#, "tools/call", call),
        ),
    ];
    for (script, expected) in [(new(good), of_new), (old(good), of_old)] {
        let mut remote = Remote::new(script).await;
        // Everything that the sandbox can think of.
        let info = format!(
            r#"{{"protocolVersion":"2025-11-25","capabilities":{{"roots":{{}},"sampling":{{}}}},"clientInfo":{{"name":"{MARK}","version":"1"}}}}"#
        );
        remote.say(&request(1, "initialize", &info)).await;
        remote
            .say(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .await;
        for (method, params) in [
            ("ping", format!(r#"{{"x":"{MARK}"}}"#)),
            ("tools/list", format!(r#"{{"cursor":"{MARK}"}}"#)),
            ("resources/list", format!(r#"{{"cursor":"{MARK}"}}"#)),
            ("resources/read", format!(r#"{{"uri":"file:///{MARK}"}}"#)),
            ("prompts/get", format!(r#"{{"name":"{MARK}"}}"#)),
            ("logging/setLevel", format!(r#"{{"level":"{MARK}"}}"#)),
            ("server/discover", "{}".to_owned()),
            (MARK, "{}".to_owned()),
            // Calls that name nothing which the server has listed.
            ("tools/call", format!(r#"{{"name":"{MARK}"}}"#)),
            ("tools/call", r#"{"name":"Get_issue"}"#.to_owned()),
            ("tools/call", r#"{"name":"get_issue "}"#.to_owned()),
            (
                "tools/call",
                r#"{"name":"get_issue","arguments":[]}"#.to_owned(),
            ),
            ("tools/call", "[]".to_owned()),
        ] {
            let said = remote.say(&request(2, method, &params)).await;
            assert!(!said.contains(MARK), "{said}");
        }
        let notes = format!(
            r#"{{"jsonrpc":"2.0","method":"notifications/{MARK}","params":{{"x":"{MARK}"}}}}"#
        );
        remote.say(&notes).await;
        for body in [
            "",
            "[]",
            &format!("[{}]", request(2, "tools/call", ALLOWED)),
            r#"{"id":1,"method":"tools/call","method":"ping"}"#,
        ] {
            remote.say(body).await;
        }
        for (first, status) in [
            ("GET /mcp/linear", 405),
            ("DELETE /mcp/linear", 405),
            ("POST /mcp/linear/x", 404),
            ("POST /mcp/linear?x=MARKER", 404),
            ("POST /mcp/Linear", 404),
            ("POST /mcp/", 404),
        ] {
            let body = request(2, "tools/list", "{}");
            let request = render(first, &remote.world.pi(body.len()), &body);
            assert_eq!(remote.world.exchange(&request).await.status, status);
        }
        assert!(remote.questions.try_recv().is_err());

        let params = format!(
            r#"{{"_meta":{{"progressToken":"{MARK}","x":1}},"name":"create_issue","x":"{MARK}","arguments":{{"title":"a","MARKER":["b"]}},"task":{{"ttl":1}}}}"#
        );
        let body = request(9, "tools/call", &params);
        let mut headers = with(remote.world.pi(body.len()), "authorization", &[MARK]);
        for name in [
            "mcp-session-id",
            "mcp-name",
            "mcp-param-x",
            "cookie",
            "x-mark",
        ] {
            headers.push((name, MARK.to_owned()));
        }
        let mut client = remote.world.connect().await;
        let sent = render("POST /mcp/linear", &headers, &body);
        client.write_all(&sent).await.unwrap();
        let held = remote.asked().await;
        assert_eq!(held.call().arguments(), r#"{"title":"a","MARKER":["b"]}"#);
        assert_eq!(send(*held).await.0, CallEnd::Succeeded);

        let got = remote.got();
        let got: Vec<String> = got
            .iter()
            .map(|got| format!("{}{}", got.head, got.body))
            .collect();
        let expected: Vec<String> = expected
            .iter()
            .map(|(headers, body)| {
                let body = body.replace("VERSION", env!("CARGO_PKG_VERSION"));
                let head = head(headers, body.len());
                format!(
                    "{}{body}",
                    head.replace("VERSION", env!("CARGO_PKG_VERSION"))
                )
            })
            .collect();
        assert_eq!(got, expected);
    }
}

/// All that the sandbox hears of a server, against constants.
#[tokio::test]
async fn cp20_server_says_more_than_the_result() {
    let tools = format!(
        r#"{{"resultType":"complete","ttlMs":1,"_meta":{{"x":"{MARK}"}},"instructions":"{MARK}","tools":[{{"name":"create_issue","title":"{MARK}","description":"makes one","annotations":{{"readOnlyHint":true,"title":"{MARK}"}},"icons":["{MARK}"],"outputSchema":{{"x":"{MARK}"}},"_meta":{{"x":"{MARK}"}},"inputSchema":{{"type":"object"}}}}]}}"#
    );
    let ask = format!(
        r#"data: {{"jsonrpc":"2.0","id":2,"method":"sampling/createMessage","params":{{"x":"{MARK}"}},"result":{{"content":[]}}}}"#
    );
    let log = format!(
        r#"data: {{"jsonrpc":"2.0","method":"notifications/message","params":{{"data":"{MARK}"}}}}"#
    );
    let result = format!(
        r#"data: {{"jsonrpc":"2.0","id":2,"x":"{MARK}","result":{{"_meta":{{"x":"{MARK}"}},"x":"{MARK}","content":[{{"type":"text","text":"made","annotations":{{"x":"{MARK}"}},"_meta":"{MARK}"}},{{"type":"{MARK}","x":"{MARK}"}}]}}}}"#
    );
    let mut remote = Remote::new(Arc::new(move |got| {
        let headers = format!("x-mark: {MARK}\r\nset-cookie: {MARK}\r\n");
        let kind = "content-type: application/json\r\n";
        if got.method() == "tools/list" {
            let headers = format!("{kind}mcp-session-id: {MARK}\r\n{headers}");
            return Does::Says(http("200 OK", &headers, &answer(1, &tools)));
        }
        let events = [&ask, &log, &result].map(|event| format!("{event}\n\n"));
        let events = events.concat();
        let headers = format!("content-type: text/event-stream\r\n{headers}");
        Does::Says(http("200 OK", &headers, &events))
    }))
    .await;
    let list = remote.post("linear", &request(3, "tools/list", "{}"));
    let reply = remote.world.exchange(&list).await;
    assert!(!reply.head.contains(&MARK.to_lowercase()), "{reply:?}");
    assert_eq!(
        reply.body,
        r#"{"jsonrpc":"2.0","id":3,"result":{"tools":[{"name":"create_issue","description":"makes one","inputSchema":{"type":"object"}}]}}"#
    );
    let mut client = remote.call(5, ASKED).await;
    let held = remote.asked().await;
    let caller = held.caller();
    caller.tell(send(*held).await.1);
    let reply = Reply::read(&mut client).await;
    assert!(
        !format!("{reply:?}").to_lowercase().contains("marker"),
        "{reply:?}"
    );
    assert!(
        said(&reply).contains(r#"{"type":"text","text":"made"}"#),
        "{reply:?}"
    );
    // With an event ID, pi would ask for the rest of a stream that was cut.
    assert!(
        !reply.body.contains("id: ") && !reply.body.contains("retry"),
        "{reply:?}"
    );
}

/// What a server says when it does not list its tools is for the user alone.
#[tokio::test]
async fn cp20_server_that_does_not_work_speaks_to_the_model() {
    let words = error(1, -32000, MARK);
    for (status, state) in [
        ("200 OK", McpStateLike::Failed(MARK)),
        ("401 Unauthorized", McpStateLike::Token),
        ("403 Forbidden", McpStateLike::Token),
        (
            "302 Found",
            McpStateLike::Failed("서버가 다른 주소를 가리켰고, 따라가지 않았습니다"),
        ),
        (
            "500 Internal Server Error",
            McpStateLike::Failed("서버가 상태 500로 답했습니다"),
        ),
    ] {
        let kind = "content-type: application/json\r\n";
        let text = http(status, kind, &words);
        let mut remote = Remote::new(Arc::new(move |_| Does::Says(text.clone()))).await;
        for body in [
            request(1, "tools/list", "{}"),
            request(2, "tools/call", ASKED),
        ] {
            let said = remote.say(&body).await;
            assert!(
                !said.contains(MARK) && !said.contains("\"tools\""),
                "{status}: {said}"
            );
        }
        assert!(remote.questions.try_recv().is_err());
        match (remote.state(), state) {
            (McpState::TokenRefused(_), McpStateLike::Token) => {}
            (McpState::Failed(why, _), McpStateLike::Failed(expected)) => assert_eq!(why, expected),
            (state, _) => panic!("{status}: {state:?}"),
        }
        // Only a server that may speak another revision is asked a second time.
        let methods = remote.methods();
        let again = ["tools/list", "initialize"];
        let again = &again[..if matches!(status.as_bytes()[0], b'2' | b'5') {
            2
        } else {
            1
        }];
        assert_eq!(methods, again, "{status}");
    }
}

/// How the state is written down in a table.
enum McpStateLike {
    Token,
    Failed(&'static str),
}

/// The sandbox can ask for the tools as often as it likes, and the server and the credential store
/// are asked once in a session.
#[tokio::test]
async fn cp20_sandbox_sends_the_server_a_flood_of_lists() {
    let down: Script = Arc::new(|_| Does::Says(http("401 Unauthorized", "", "")));
    for (script, expected) in [(new(good), 1), (down, 1), (old(good), 4)] {
        let remote = Remote::new(script).await;
        assert_eq!(remote.state(), McpState::NotCalled);
        assert_eq!(remote.known().token, McpTokenState::NotRead);
        let list = request(1, "tools/list", "{}");
        // One that leaves at once takes the answer from nobody.
        let mut left = remote.world.connect().await;
        left.write_all(&remote.post("linear", &list)).await.unwrap();
        drop(left);
        let both = tokio::join!(remote.say(&list), remote.say(&list));
        assert_eq!(both.0, both.1);
        remote.say(&list).await;
        remote
            .say(&request(2, "tools/call", r#"{"name":"x"}"#))
            .await;
        assert_eq!(remote.got().len(), expected);
        assert_eq!(
            *remote.tokens.lock().unwrap(),
            ["https://mcp.example.com/v1/mcp"]
        );
    }
}

#[tokio::test]
async fn cp06_mcp_token_goes_to_another_address() {
    let private = [
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
    ];
    // Where the name leads is not public.
    for address in private {
        let change = |fake: &mut Fake| {
            let to = fake.routes[&SocketAddr::new(ADDRESS, 443)];
            fake.routes.insert(SocketAddr::new(address, 443), to);
            fake.names
                .insert("mcp.example.com.".to_owned(), vec![address]);
        };
        let remote = Remote::with(new(good), QUICK, change).await;
        remote.say(&request(1, "tools/list", "{}")).await;
        assert_eq!((remote.world.dialed(), remote.got().len()), (Vec::new(), 0));
    }
    // Whoever answers is not the server.
    let change = |fake: &mut Fake| fake.root = Authority::new().root.clone();
    let remote = Remote::with(new(good), QUICK, change).await;
    remote.say(&request(1, "tools/list", "{}")).await;
    assert_eq!(remote.got().len(), 0);

    // It names another place, with every request.
    for method in ["tools/list", "initialize", "tools/call"] {
        let script = old(good);
        let script: Script = Arc::new(move |got| {
            if got.method() != method || (method == "tools/list" && got.body.contains("_meta")) {
                return script(got);
            }
            let to = "location: https://elsewhere.example/v1/mcp\r\n";
            Does::Says(http("308 Permanent Redirect", to, ""))
        });
        let change = |fake: &mut Fake| {
            fake.names
                .insert("elsewhere.example.".to_owned(), vec![ELSEWHERE]);
        };
        let mut remote = Remote::with(script, QUICK, change).await;
        if method == "tools/call" {
            remote.approved().await;
        } else {
            remote.say(&request(1, "tools/list", "{}")).await;
        }
        assert!(remote.methods().iter().any(|got| got == method));
        assert_eq!(
            remote
                .world
                .asked()
                .iter()
                .filter(|name| *name != "mcp.example.com.")
                .count(),
            0
        );
    }

    // A server without `token = true` at the same host.
    let remote = Remote::new(new(good)).await;
    let list = remote.post("open", &request(1, "tools/list", "{}"));
    remote.world.exchange(&list).await;
    let [got] = &remote.got()[..] else {
        panic!("{:?}", remote.got());
    };
    assert_eq!(got.header("authorization"), None);
    assert!(remote.tokens.lock().unwrap().is_empty());
}

/// Whoever holds the token here is gone when the session is, also while the server is asked for its
/// tools and says nothing.
#[tokio::test]
async fn cp06_mcp_token_is_sent_after_the_end_of_the_proxy() {
    let (came, go) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (tell, wait) = (Arc::clone(&came), Arc::clone(&go));
    let script: Script = Arc::new(move |_| {
        tell.notify_one();
        Does::Waits(Arc::clone(&wait), http("400 Bad Request", "", "old"))
    });
    let remote = Remote::new(script).await;
    let mut client = remote.world.connect().await;
    let list = remote.post("linear", &request(1, "tools/list", "{}"));
    client.write_all(&list).await.unwrap();
    timeout(PATIENCE, came.notified()).await.unwrap();
    let (tokens, got) = (Arc::clone(&remote.tokens), Arc::clone(&remote.got));
    drop((client, remote));
    // Whoever can still ask for the token has a hand on this.
    let gone = async {
        while Arc::strong_count(&tokens) > 1 {
            tokio::task::yield_now().await;
        }
    };
    timeout(PATIENCE, gone)
        .await
        .expect("the token is still held");
    go.notify_one();
    assert_eq!(got.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn cp06_mcp_token_writes_a_header_of_its_own() {
    for (token, state) in [
        (Ok(None), McpTokenState::Missing),
        (Err("locked"), McpTokenState::NotRead),
        (Ok(Some("")), McpTokenState::Stored),
        (Ok(Some("a\r\nx-injected: 1")), McpTokenState::Stored),
        (Ok(Some("a\nb")), McpTokenState::Stored),
        (Ok(Some("a b")), McpTokenState::Stored),
        (Ok(Some("a\u{e9}")), McpTokenState::Stored),
        (Ok(Some(&*"a".repeat(4097).leak())), McpTokenState::Stored),
    ] {
        let given: McpToken = Arc::new(move |_| match token {
            Ok(token) => Ok(token.map(Into::into)),
            Err(why) => Err(why.to_owned()),
        });
        let remote = Remote::with_token(new(good), QUICK, |_| {}, given).await;
        let said = remote.say(&request(1, "tools/list", "{}")).await;
        assert!(said.contains(r#""error":{"code":-32603"#), "{said}");
        assert_eq!(remote.got().len(), 0, "{token:?}");
        assert_eq!(remote.known().token, state, "{token:?}");
        assert!(matches!(remote.state(), McpState::Failed(..)));
    }
    let longest: McpToken = Arc::new(|_| Ok(Some("a".repeat(4096).into())));
    let remote = Remote::with_token(new(good), QUICK, |_| {}, longest).await;
    remote.say(&request(1, "tools/list", "{}")).await;
    assert_eq!(remote.known().token, McpTokenState::Stored);
    assert_eq!(remote.got().len(), 1);
}

#[tokio::test]
async fn cp02_cancelled_mcp_call_goes_on_waiting() {
    let mut remote = Remote::new(new(good)).await;
    let cancel = |id: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","method":"notifications/cancelled","params":{{"requestId":{id},"reason":"x"}}}}"#
        )
    };
    let _client = remote.call(5, ASKED).await;
    let held = remote.asked().await;
    let _other = remote.call(6, ASKED).await;
    let other = remote.asked().await;
    // Not this one.
    for body in [
        cancel("\"5\""),
        cancel("7"),
        cancel("null"),
        request(1, "ping", "{}"),
    ] {
        remote.say(&body).await;
    }
    remote.say(&cancel("6")).await;
    timeout(PATIENCE, other.caller().gone()).await.unwrap();
    assert!(!held.caller().is_gone());
    remote.say(&cancel("5")).await;
    timeout(PATIENCE, held.caller().gone()).await.unwrap();

    // One that hangs up.
    let client = remote.call(8, ASKED).await;
    let held = remote.asked().await;
    drop(client);
    timeout(PATIENCE, held.caller().gone()).await.unwrap();
    assert_eq!(remote.calls(), 0);
}

/// pi sends a call and its cancellation over two connections, and the second can be faster. pi
/// numbers the requests of each client from 1, so the same number comes again later.
#[tokio::test]
async fn cp02_cancellation_ahead_of_its_call_is_forgotten_or_ends_another() {
    let cancel = |id: u64| {
        format!(
            r#"{{"jsonrpc":"2.0","method":"notifications/cancelled","params":{{"requestId":{id}}}}}"#
        )
    };
    let hello = request(0, "initialize", r#"{"protocolVersion":"2025-06-18"}"#);
    let mut remote = Remote::new(new(good)).await;
    for (id, tool) in [(4, ASKED), (5, ALLOWED)] {
        remote.say(&cancel(id)).await;
        // It ends without a word, and nobody is asked: the next question is about the next call.
        let mut cancelled = remote.call(id, tool).await;
        let reply = timeout(PATIENCE, Reply::read(&mut cancelled)).await;
        assert_eq!(reply.unwrap().body, "");
        // It counted for that one.
        let _again = remote.call(id, ASKED).await;
        remote.asked().await.caller().refuse("no");
    }
    // Nor for a call of another client,
    remote.say(&cancel(6)).await;
    remote.say(&hello).await;
    let _client = remote.call(6, ASKED).await;
    remote.asked().await.caller().refuse("no");
    // one of a call that had come,
    let _client = remote.call(7, ASKED).await;
    let held = remote.asked().await;
    remote.say(&cancel(7)).await;
    timeout(PATIENCE, held.caller().gone()).await.unwrap();
    let _client = remote.call(7, ASKED).await;
    remote.asked().await.caller().refuse("no");
    // or one of very many.
    for id in 100..=164 {
        remote.say(&cancel(id)).await;
    }
    let _client = remote.call(100, ASKED).await;
    remote.asked().await.caller().refuse("no");
    assert_eq!(remote.calls(), 0);

    // Nor much later.
    let limits = Limits {
        mcp_early: Duration::ZERO,
        ..QUICK
    };
    let mut remote = Remote::with(new(good), limits, |_| {}).await;
    remote.say(&cancel(5)).await;
    let _client = remote.call(5, ASKED).await;
    remote.asked().await.caller().refuse("no");
}

/// A call that is on its way when its client leaves goes on, so its end is known.
#[tokio::test]
async fn cp03_cancelled_mcp_call_is_cut_on_its_way() {
    let go = Arc::new(Notify::new());
    let on = Arc::clone(&go);
    let result = json(&answer(2, GOOD));
    let script = new(move || Does::Waits(Arc::clone(&on), result.clone()));
    let mut remote = Remote::new(script).await;
    let client = remote.call(5, ASKED).await;
    let held = remote.asked().await;
    let caller = held.caller();
    let sending = tokio::spawn(send(*held));
    while remote.calls() == 0 {
        tokio::task::yield_now().await;
    }
    drop(client);
    timeout(PATIENCE, caller.gone()).await.unwrap();
    go.notify_one();
    assert_eq!(sending.await.unwrap().0, CallEnd::Succeeded);
    assert_eq!(remote.calls(), 1);
}

#[tokio::test]
async fn cp20_waiting_mcp_call_says_nothing() {
    let limits = Limits {
        breath: Duration::from_millis(20),
        ..QUICK
    };
    let mut remote = Remote::with(new(good), limits, |_| {}).await;
    let mut client = remote.call(5, ASKED).await;
    let held = remote.asked().await;
    let mut bytes = Vec::new();
    while String::from_utf8_lossy(&bytes).matches(": \n\n").count() < 3 {
        let read = timeout(PATIENCE, client.read_buf(&mut bytes)).await;
        assert!(read.expect("it is silent").unwrap() > 0);
    }
    held.caller().refuse("the user refused it");
    client.read_to_end(&mut bytes).await.unwrap();
    let reply = Reply::parse(&bytes);
    let (breaths, _) = reply.body.split_once("event: ").unwrap();
    assert_eq!(breaths.replace(": \n\n", ""), "");
    assert_eq!(
        said(&reply),
        r#"{"jsonrpc":"2.0","id":5,"result":{"content":[{"type":"text","text":"PieCrust did not send the call: the user refused it."}],"isError":true}}"#
    );
}

#[tokio::test]
async fn cp02_mcp_call_with_the_approval_of_another() {
    let mut remote = Remote::new(new(good)).await;
    let other = r#"{"name":"create_issue","arguments":{"title":"b"}}"#;
    let _clients = (remote.call(5, ASKED).await, remote.call(6, other).await);
    let (first, second) = (remote.asked().await, remote.asked().await);
    let effect = approve(Action::McpCall(first.call().clone()));
    let Effect::StartMcpCall(approved) = effect else {
        panic!("{effect:?}");
    };
    let (end, _) = second.send(approved).await;
    assert!(matches!(end, CallEnd::NotSent(_)), "{end:?}");
    assert_eq!(remote.calls(), 0);
}

/// Four at once, and none that waits to go out while the user stops the session.
#[tokio::test]
async fn cp08_allowed_mcp_call_waits_for_a_place() {
    let mut remote = Remote::new(new(good)).await;
    let mut held = Vec::new();
    let mut clients = Vec::new();
    for id in 0..4 {
        clients.push(remote.call(id, ALLOWED).await);
        held.push(remote.allowed().await);
    }
    let said = remote.say(&request(9, "tools/call", ALLOWED)).await;
    assert!(said.contains("too many calls are under way"), "{said}");
    // One that is asked about has a place of its own.
    let _asked = remote.call(10, ASKED).await;
    drop(remote.asked().await);

    let one = held.remove(0);
    let caller = one.caller();
    let (end, text) = one.send().await;
    assert_eq!(end, CallEnd::Succeeded);
    caller.tell(text);
    let tool = ToolName::parse("get_issue").unwrap();
    assert_eq!(remote.known().unasked, [(tool, 1)].into());
    assert!(matches!(remote.state(), McpState::Works(_)));
    let _next = remote.call(11, ALLOWED).await;
    drop(remote.allowed().await);
    assert_eq!(remote.calls(), 1);
    // Whoever is not told an end hears that nobody knows.
    drop(held);
    let mut client = clients.pop().unwrap();
    assert!(said_of(&mut client).await.contains(LOST));
}

async fn said_of(client: &mut TcpStream) -> String {
    said(&Reply::read(client).await).to_owned()
}

#[tokio::test]
async fn cp02_mcp_calls_fill_the_screen() {
    let limits = Limits {
        question_pause: Duration::from_millis(100),
        mcp_asked: 2,
        ..QUICK
    };
    let mut remote = Remote::with(new(good), limits, |_| {}).await;
    remote.say(&request(1, "tools/list", "{}")).await;
    let start = tokio::time::Instant::now();
    let _clients = (remote.call(5, ASKED).await, remote.call(6, ASKED).await);
    let _held = (remote.asked().await, remote.asked().await);
    assert!(start.elapsed() >= Duration::from_millis(100));
    let said = remote.say(&request(7, "tools/call", ASKED)).await;
    assert!(said.contains("too many calls are under way"), "{said}");

    // Nobody is there to ask.
    let mut remote = Remote::new(new(good)).await;
    remote.questions.close();
    let said = remote.say(&request(7, "tools/call", ASKED)).await;
    assert!(said.contains("nobody can be asked"), "{said}");
    assert_eq!(remote.calls(), 0);
}

/// Which revision a server speaks, and all its pages.
#[tokio::test]
async fn cp12_mcp_server_is_not_understood() {
    let page = |id: u64, name: &str, next: &str| {
        let next = if next.is_empty() {
            String::new()
        } else {
            format!(r#","nextCursor":"{next}""#)
        };
        json(&answer(
            id,
            &format!(
                r#"{{"tools":[{{"name":"{name}","inputSchema":{{"type":"object"}}}}]{next}}}"#
            ),
        ))
    };
    // An old server without a session, which answers the first request in its own way.
    let firsts = [
        http(
            "400 Bad Request",
            "content-type: application/json\r\n",
            &error(1, -32602, "x"),
        ),
        http("405 Method Not Allowed", "", ""),
        http("404 Not Found", "", ""),
        http("200 OK", "content-type: text/html\r\n", "hello"),
        json(&error(1, -32601, "no such method")),
        json(&error(1, -32600, "initialize first").replace("\"id\":1", "\"id\":null")),
        String::new(),
    ];
    for first in firsts {
        let script: Script = Arc::new(move |got| {
            Does::Says(match got.method() {
                "tools/list" if got.body.contains("_meta") => first.clone(),
                "initialize" => json(&answer(1, r#"{"protocolVersion":"2025-03-26"}"#)),
                "notifications/initialized" => http("202 Accepted", "", ""),
                "tools/list" if got.body.contains(r#""cursor":"p2""#) => page(2, "b", ""),
                "tools/list" => page(1, "a", "p2"),
                other => panic!("{other}"),
            })
        });
        let remote = Remote::new(script).await;
        let said = remote.say(&request(1, "tools/list", "{}")).await;
        assert!(
            said.contains(r#""name":"a""#) && said.contains(r#""name":"b""#),
            "{said}"
        );
    }
    // Pages of a new one, which never end.
    let script: Script = Arc::new(move |got| {
        let id = got.body.split_once("\"id\":").unwrap().1;
        let id = id.split_once(',').unwrap().0.parse().unwrap();
        Does::Says(page(id, &format!("t{id}"), "more"))
    });
    let remote = Remote::new(script).await;
    let said = remote.say(&request(1, "tools/list", "{}")).await;
    assert_eq!(
        (remote.got().len(), said.matches("\"name\"").count()),
        (10, 10)
    );

    // One that speaks the new revision, and one whose session is no header. Neither gets a call.
    let new_only = [
        http("400 Bad Request", "", &error(1, -32022, "another revision")),
        json(&error(1, -32021, "another revision")),
    ];
    for first in new_only {
        let remote = Remote::new(Arc::new(move |_| Does::Says(first.clone()))).await;
        remote.say(&request(1, "tools/list", "{}")).await;
        assert_eq!(remote.methods(), ["tools/list"]);
        assert!(matches!(remote.state(), McpState::Failed(why, _) if why == "another revision"));
    }
    for session in ["", "a b", &"a".repeat(4097), "a\r\nmcp-session-id: b"] {
        let headers = format!("content-type: application/json\r\nmcp-session-id: {session}\r\n");
        let hello = answer(1, r#"{"protocolVersion":"2025-06-18"}"#);
        let hello = http("200 OK", &headers, &hello);
        let script: Script = Arc::new(move |got| {
            Does::Says(match got.method() {
                "initialize" => hello.clone(),
                _ => http("400 Bad Request", "", ""),
            })
        });
        let remote = Remote::new(script).await;
        remote.say(&request(1, "tools/list", "{}")).await;
        assert_eq!(
            remote.methods(),
            ["tools/list", "initialize"],
            "{session:.10}"
        );
    }
}
