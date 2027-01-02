//! Calls of remote MCP tools: those that wait for a yes, and those that the user has allowed by
//! name. The sandbox is a plain HTTP client here, and the server a fake behind TLS.

use std::sync::mpsc::RecvTimeoutError;

use piecrust_policy::approval::SIZE_LIMIT;
use piecrust_policy::mcp::parse;
use piecrust_testkit::FakeMcp;

use super::*;

const MCP_TOKEN: &str = "lin_MARKER-OF-THE-MCP-TOKEN";
const SERVERS: &str = "[servers.linear]\nurl = 'https://mcp.example.com/mcp'\ntoken = true\n\
                       allow = ['get_issue']\n\
                       [servers.open]\nurl = 'https://mcp.example.com/open'\n";
const ASKED: (&str, &str) = ("create_issue", r#"{"title":"a"}"#);
const ALLOWED: (&str, &str) = ("get_issue", r#"{"id":7}"#);

/// What outlives a session process: the server, and the directory of the session.
struct Host {
    directory: PathBuf,
    server: FakeMcp,
    /// A word for each call that has arrived.
    arrived: mpsc::Receiver<()>,
    go: SyncSender<Fate>,
}

struct Running {
    session: Session,
    ui: Ui,
    unasked: mpsc::Receiver<Unasked>,
}

impl Host {
    /// Its server answers a call when it is told to.
    fn new(name: &str) -> Self {
        let own = std::env::current_exe().unwrap();
        let directory = own.with_file_name("approvals").join(name);
        fs::remove_dir_all(&directory).ok();
        fs::create_dir_all(directory.join("packs")).unwrap();
        let (tell, arrived) = mpsc::channel(256);
        let (go, gone) = sync_channel(256);
        let gone: Mutex<Receiver<Fate>> = Mutex::new(gone);
        let server = FakeMcp::start("mcp.example.com", false, move |_| {
            tell.try_send(()).ok();
            match gone.lock().unwrap().recv_timeout(PATIENCE) {
                Ok(fate) => fate,
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => Fate::Lost,
            }
        });
        Self {
            directory,
            server: server.unwrap(),
            arrived,
            go,
        }
    }

    async fn session(&self) -> Running {
        self.expiring(WAIT).await
    }

    async fn expiring(&self, wait: Duration) -> Running {
        let policy = Policy::parse("", PathFlavor::Linux, |_| None).unwrap();
        let (journal, state) = Journal::open(&self.directory.join("journal"), &policy).unwrap();
        let journal = Arc::new(Mutex::new(journal));
        let policy = Arc::new(Mutex::new(policy));
        let address = [93, 184, 216, 34].into();
        let outside = Fake {
            names: [("mcp.example.com.".to_owned(), vec![address])].into(),
            routes: [((address, 443).into(), self.server.address())].into(),
            root: self.server.root().to_vec(),
            ..Fake::default()
        };
        let servers = parse(SERVERS).unwrap();
        let servers = servers.remote();
        let (questions, asked) = mpsc::channel(4);
        let config = Config {
            makers: Makers::default(),
            git_token: Arc::new(|| Ok(None)),
            mcp: servers
                .map(|(name, remote)| (name.clone(), remote.clone()))
                .collect(),
            mcp_token: Arc::new(|_| Ok(Some(MCP_TOKEN.into()))),
            sign_ins: Arc::new(piecrust_proxy::Shelf::default()),
            policy: Arc::clone(&policy),
            packs: self.directory.join("packs"),
            questions,
            browser: mpsc::channel(1).0,
            spending: Spending::new(Ledger::default(), Arc::new(|_| Ok(()))).0,
            search: Search::new(None, Arc::new(|_| Ok(()))),
            images: Pictures::new(None, Arc::new(|_| Ok(()))),
            outside: outside.into(),
        };
        let proxy = Proxy::start(config).await.unwrap();
        let (tell, unasked) = mpsc::channel(4);
        let hands = Hands::new(
            this_session(),
            Arc::clone(&journal),
            policy,
            (there(), tell),
            commands(&self.directory),
            wait,
        );
        let (approvals, driver) = drive(state, hands, asked);
        let ui = approvals.attach().await;
        let session = Session {
            proxy,
            driver,
            approvals,
            journal,
        };
        Running {
            session,
            ui,
            unasked,
        }
    }

    async fn arrived(&mut self) {
        let arrived = timeout(PATIENCE, self.arrived.recv()).await;
        arrived.expect("nothing arrives at the server").unwrap();
    }

    fn sent(&self) -> usize {
        self.server.calls().len()
    }

    fn journal(&self) -> String {
        fs::read_to_string(self.directory.join("journal")).unwrap()
    }
}

/// A program in the sandbox that has sent this and waits.
fn call(running: &Running, server: &str, (tool, arguments): (&str, &str)) -> TcpStream {
    let params = format!(r#"{{"name":"{tool}","arguments":{arguments}}}"#);
    let body = format!(r#"{{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{params}}}"#);
    post(running, server, &body)
}

fn post(running: &Running, server: &str, body: &str) -> TcpStream {
    let proxy = &running.session.proxy;
    let mut tool = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
    tool.set_read_timeout(Some(PATIENCE)).unwrap();
    write!(
        tool,
        "POST /mcp/{server} HTTP/1.1\r\nhost: 127.0.0.1:{}\r\nx-api-key: {}\r\n\
         content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        proxy.port(),
        proxy.token().expose_secret(),
        body.len()
    )
    .unwrap();
    tool
}

/// The whole answer.
async fn answer(mut tool: TcpStream) -> String {
    let read = move || {
        let mut text = String::new();
        tool.read_to_string(&mut text).unwrap();
        text
    };
    spawn_blocking(read).await.unwrap()
}

impl Running {
    async fn line(&mut self) -> Unasked {
        let line = timeout(PATIENCE, self.unasked.recv()).await;
        line.expect("no line").unwrap()
    }

    async fn approve(&self, question: &Question) {
        let (id, unknown) = (question.id.clone(), question.unknown);
        self.ui.answer(id, unknown, Answer::Approve).await;
    }
}

/// What the user sees is what goes out, and nothing goes out before or without their yes.
#[tokio::test]
async fn cp02_mcp_call_without_an_approval() {
    let host = Host::new("mcp-approved");
    let mut running = host.session().await;
    let tool = call(&running, "linear", ASKED);
    let question = asked(&mut running.ui).await;
    let expected = What::McpCall {
        server: "linear".to_owned(),
        address: "https://mcp.example.com/mcp".to_owned(),
        tool: "create_issue".to_owned(),
        arguments: ASKED.1.to_owned(),
    };
    assert_eq!(question.what, expected);
    assert_eq!(question.warnings, [WITH_TOKEN, ANYONE, ANSWER]);
    assert_eq!(question.hold, Duration::from_secs(1));
    assert_eq!(host.sent(), 0);
    assert!(!host.journal().contains("create_issue"));

    host.go.send(Fate::Answered).unwrap();
    running.approve(&question).await;
    assert!(answer(tool).await.contains("done: create_issue"));
    assert_eq!(ended(&mut running.ui).await, Ending::Done);
    let sent = vec![(
        "create_issue".to_owned(),
        [("title", "a")].into_iter().collect(),
    )];
    assert_eq!(host.server.calls(), sent);
    let headers = host.server.requests();
    let token = headers.iter().map(|got| got.header("authorization"));
    let expected = format!("Bearer {MCP_TOKEN}");
    assert!(token.clone().count() > 1);
    assert!(token.into_iter().all(|token| token == Some(&expected)));
    assert!(!host.journal().contains(MCP_TOKEN));

    let tool = call(&running, "open", ASKED);
    let question = asked(&mut running.ui).await;
    assert_eq!(question.warnings, [WITHOUT_TOKEN, ANYONE, ANSWER]);
    let (id, unknown) = (question.id.clone(), question.unknown);
    running.ui.answer(id, unknown, Answer::Deny).await;
    assert!(answer(tool).await.contains(REFUSED));
    assert_eq!(ended(&mut running.ui).await, Ending::Refused);
    assert_eq!(host.sent(), 1);
}

/// Nobody has answered in time, or the arguments are too large to be shown, or too many wait.
#[tokio::test]
async fn cp02_mcp_call_that_nobody_approved_goes_out() {
    let host = Host::new("mcp-expired");
    let mut running = host.expiring(Duration::from_millis(1)).await;
    let tool = call(&running, "linear", ASKED);
    assert!(answer(tool).await.contains(EXPIRED));
    assert_eq!(ended(&mut running.ui).await, Ending::Expired);
    over(running.session, running.ui).await;

    let running = host.session().await;
    let long = format!(r#"{{"title":"{}"}}"#, "a".repeat(SIZE_LIMIT));
    let tool = call(&running, "linear", (ASKED.0, &long));
    assert!(answer(tool).await.contains(TOO_LARGE));
    assert_eq!(host.sent(), 0);
}

/// pi lets go of a call by a message of its own, whose connection says nothing about the other.
#[tokio::test]
async fn cp02_mcp_call_after_its_client_left() {
    let host = Host::new("mcp-left");
    let mut running = host.session().await;
    for by_message in [true, false] {
        let tool = call(&running, "linear", ASKED);
        let question = asked(&mut running.ui).await;
        if by_message {
            let cancelled =
                r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":5}}"#;
            let told = answer(post(&running, "linear", cancelled)).await;
            assert!(told.starts_with("HTTP/1.1 202 "), "{told}");
        }
        drop(tool);
        assert_eq!(ended(&mut running.ui).await, Ending::Left);
        running.approve(&question).await;
    }
    assert!(
        heard(&mut running.ui, &running.session.approvals)
            .await
            .is_empty()
    );
    assert_eq!(host.sent(), 0);
}

/// Without a record of the approval nothing goes out.
#[tokio::test]
async fn cp02_mcp_call_goes_out_before_its_approval_is_on_the_disk() {
    let host = Host::new("mcp-held-journal");
    let mut running = host.session().await;
    let tool = call(&running, "linear", ASKED);
    let question = asked(&mut running.ui).await;
    let held = hold(&running.session.journal);
    running.approve(&question).await;
    assert!(matches!(next(&mut running.ui).await, Event::Approved(_)));
    // Whatever goes out at once has gone out when this is answered.
    running.session.approvals.attach().await;
    assert_eq!(host.sent(), 0);
    host.go.send(Fate::Answered).unwrap();
    drop(held);
    assert!(answer(tool).await.contains("done: create_issue"));
}

/// The user reads the words of the server, and the next question does not speak of an unknown end.
#[tokio::test]
async fn cp03_failed_mcp_call_is_told_as_done() {
    let host = Host::new("mcp-failed");
    let mut running = host.session().await;
    host.go.send(Fate::Answered).unwrap();
    let tool = call(&running, "linear", (ASKED.0, "{}"));
    let question = asked(&mut running.ui).await;
    running.approve(&question).await;
    let told = answer(tool).await;
    assert!(told.contains("no title") && told.contains(r#""isError":true"#));
    let why = "no title: create_issue".to_owned();
    assert_eq!(ended(&mut running.ui).await, Ending::Failed(why));
    let _tool = call(&running, "linear", ASKED);
    assert_eq!(asked(&mut running.ui).await.unknown, 0);
}

/// The connection breaks after the call went out: nobody knows. So the next process of the
/// session asks about it, and does not send it again.
#[tokio::test]
async fn cp03_next_process_forgets_an_mcp_call() {
    let mut host = Host::new("mcp-unknown");
    let mut running = host.session().await;
    let tool = call(&running, "linear", ASKED);
    let question = asked(&mut running.ui).await;
    running.approve(&question).await;
    host.arrived().await;
    over(running.session, running.ui).await;
    drop(tool);

    let mut running = host.session().await;
    let unknown = vec![(question.id, question.what)];
    assert_eq!(next(&mut running.ui).await, Event::Unknown(unknown));
    let tool = call(&running, "linear", ASKED);
    let question = asked(&mut running.ui).await;
    assert_eq!(question.unknown, 1);
    host.go.send(Fate::Lost).unwrap();
    host.go.send(Fate::Lost).unwrap();
    running.approve(&question).await;
    assert!(answer(tool).await.contains("Nobody knows"));
    assert_eq!(ended(&mut running.ui).await, Ending::Unknown);
    assert_eq!(host.sent(), 2);
}

/// An abort ends what waits, with a question and without one.
#[tokio::test]
async fn cp08_mcp_call_starts_after_an_abort() {
    let host = Host::new("mcp-abort");
    let mut running = host.session().await;
    running.session.approvals.prompted().await;
    let asked_about = call(&running, "linear", ASKED);
    let question = asked(&mut running.ui).await;
    let allowed = call(&running, "linear", ALLOWED);
    let line = running.line().await;
    running.session.approvals.abort().await;
    // Both are answered too late.
    running.approve(&question).await;
    line.kept.send(()).ok();
    assert!(answer(asked_about).await.contains(STOPPED));
    assert!(answer(allowed).await.contains(STOPPED));
    // Until the user sends their next prompt.
    let tool = call(&running, "linear", ALLOWED);
    assert!(answer(tool).await.contains(SPENT));
    assert_eq!(host.sent(), 0);
}

/// A tool in `allow`: no question, but a line that is there before the call is.
#[tokio::test]
async fn cp20_allowed_mcp_call_goes_out_untold() {
    let mut host = Host::new("mcp-allowed");
    let mut running = host.session().await;
    // The user has not asked for anything yet.
    let tool = call(&running, "linear", ALLOWED);
    assert!(answer(tool).await.contains(SPENT));

    running.session.approvals.prompted().await;
    let tool = call(&running, "linear", ALLOWED);
    let line = running.line().await;
    assert_eq!(
        line.line,
        r#"묻지 않고 보냅니다 · MCP · linear · get_issue {"id":7}."#
    );
    running.session.approvals.attach().await;
    assert_eq!(host.sent(), 0);
    host.go.send(Fate::Answered).unwrap();
    line.kept.send(()).unwrap();
    assert!(answer(tool).await.contains("done: get_issue"));
    host.arrived().await;

    // The conversation does not take the line.
    let tool = call(&running, "linear", ALLOWED);
    drop(running.line().await);
    assert!(answer(tool).await.contains(NOT_TOLD));

    // The program has left before the line was there.
    let tool = call(&running, "linear", ALLOWED);
    let line = running.line().await;
    drop(tool);
    let cancelled =
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":5}}"#;
    answer(post(&running, "linear", cancelled)).await;
    line.kept.send(()).unwrap();

    // The same name at a server where the user has not allowed it is asked about.
    let tool = call(&running, "open", ALLOWED);
    asked(&mut running.ui).await;
    drop(tool);
    assert_eq!(ended(&mut running.ui).await, Ending::Left);
    assert_eq!(host.sent(), 1);
    assert!(!host.journal().contains("get_issue"));
}

/// The last call says that it is the last one.
#[tokio::test]
async fn cp20_allowed_mcp_calls_have_no_end() {
    let host = Host::new("mcp-spent");
    let mut running = host.session().await;
    running.session.approvals.prompted().await;
    let long = format!(r#"{{"id":"{}"}}"#, "가".repeat(SHOWN_ARGUMENTS));
    for at in 1..=UNASKED {
        let tool = call(&running, "linear", (ALLOWED.0, &long));
        let line = running.line().await;
        assert!(line.line.contains("가…."), "{}", line.line);
        assert_eq!(line.line.contains("다 썼습니다"), at == UNASKED);
        host.go.send(Fate::Answered).unwrap();
        line.kept.send(()).unwrap();
        assert!(answer(tool).await.contains("done: get_issue"));
    }
    let tool = call(&running, "linear", ALLOWED);
    assert!(answer(tool).await.contains(SPENT));
    assert_eq!(host.sent(), UNASKED);
    running.session.approvals.prompted().await;
    let tool = call(&running, "linear", ALLOWED);
    running.line().await;
    assert!(answer(tool).await.contains(NOT_TOLD));
}

/// Nor does one go out that the user has allowed by name: PieCrust cannot know that it only reads.
#[tokio::test]
async fn cp19_mcp_call_is_asked_about_while_the_session_only_plans() {
    let host = Host::new("mcp-plan");
    let mut running = host.session().await;
    let approvals = running.session.approvals.clone();
    approvals.prompted().await;
    // One waits for the user, and one for its line in the conversation.
    let waits = call(&running, "linear", ASKED);
    let question = asked(&mut running.ui).await;
    let untold = call(&running, "linear", ALLOWED);
    let line = running.line().await;
    approvals.plan(true).await;
    line.kept.send(()).ok();
    running.approve(&question).await;
    assert_eq!(ended(&mut running.ui).await, Ending::Aborted);
    assert!(answer(waits).await.contains(STOPPED));
    assert!(answer(untold).await.contains(PLANS));

    for (server, what) in [("linear", ASKED), ("linear", ALLOWED), ("open", ASKED)] {
        let said = answer(call(&running, server, what)).await;
        assert!(said.contains(PLANS), "{said}");
    }
    assert_eq!(heard(&mut running.ui, &approvals).await, []);
    assert!(running.unasked.try_recv().is_err());
    assert_eq!(host.sent(), 0);

    approvals.plan(false).await;
    // `heard` has aborted the work.
    approvals.prompted().await;
    host.go.send(Fate::Answered).unwrap();
    let goes = call(&running, "linear", ALLOWED);
    running.line().await.kept.send(()).unwrap();
    assert!(answer(goes).await.contains("done: get_issue"));
}
