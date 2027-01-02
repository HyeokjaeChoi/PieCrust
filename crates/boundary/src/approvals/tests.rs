//! A real git client and git's own server, and between them the real proxy, the real journal and
//! this driver. Only TLS and the names of the hosts are fakes.

mod brought;
mod commands;
mod crash;
mod hosts;
mod mcp;
mod plan;
mod uis;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command as Program, Output, Stdio};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::{fs, thread};

use piecrust_policy::cost::Ledger;
use piecrust_policy::path::PathFlavor;
use piecrust_proxy::{Config, Fake, Makers, Pictures, Proxy, Search, Spending};
use piecrust_testkit::{FakeGitHub, Fate, GitRequest, Place, SERVER};
use secrecy::ExposeSecret;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::*;
use crate::UserEnvironment;

const TOKEN: &str = "github_pat_MARKER-OF-THE-GIT-TOKEN";
const POLICY: &str = "git_repositories = ['github.com/owner/name']\ndomains = ['open.example']";
const PUSH: [&str; 3] = ["push", "origin", "main"];
/// How the programs of this system begin.
const HERE: PathFlavor = if cfg!(target_os = "macos") {
    PathFlavor::MacOs
} else {
    PathFlavor::Linux
};
/// Longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(20);

/// What outlives a session process: the repositories, GitHub, and the directory of the session.
struct Outer {
    place: Place,
    github: FakeGitHub,
}

/// What ends with it, in this order.
struct Session {
    proxy: Proxy,
    driver: Driver,
    approvals: Approvals,
    journal: Arc<Mutex<Journal>>,
}

type Decide = Box<dyn Fn(&GitRequest) -> Fate + Send + Sync>;

/// GitHub answers every push.
fn at_once(_: &GitRequest) -> Fate {
    Fate::Answered
}

/// The user has every commit.
fn this_session() -> SessionId {
    SessionId::new(1)
}

fn there() -> BringOut {
    Arc::new(|_| true)
}

impl Outer {
    /// `decide` is asked about the pushes that arrive.
    fn new(name: &str, decide: impl Fn(&GitRequest) -> Fate + Send + Sync + 'static) -> Self {
        // Beside this test program, where cargo keeps what it builds.
        let own = std::env::current_exe().unwrap();
        let place = Place::new(own.with_file_name("approvals").join(name), "sha1");
        for directory in ["session", "session/packs"] {
            fs::create_dir(place.path(directory)).unwrap();
        }
        let decide = move |request: &GitRequest| match request.method == "POST" {
            true => decide(request),
            false => Fate::Answered,
        };
        let github = FakeGitHub::start(place.path("server"), decide).unwrap();
        Self { place, github }
    }

    fn directory(&self) -> PathBuf {
        self.place.path("session")
    }

    /// A new session process, as far as the journal can tell.
    async fn session(&self) -> Session {
        self.expiring(WAIT).await
    }

    async fn expiring(&self, wait: Duration) -> Session {
        let (questions, asked) = mpsc::channel(4);
        let github = (self.github.address(), self.github.root());
        start(&self.directory(), github, questions, asked, there(), wait).await
    }

    /// `bring_out` is asked before the user is.
    async fn bringing(&self, bring_out: BringOut) -> Session {
        let (questions, asked) = mpsc::channel(4);
        let github = (self.github.address(), self.github.root());
        start(&self.directory(), github, questions, asked, bring_out, WAIT).await
    }

    /// git as it runs in the sandbox, in a process group of its own.
    fn git(&self, arguments: &[&str]) -> Git {
        let mut git = self.place.git("work", arguments);
        git.env("GIT_CONFIG_GLOBAL", self.directory().join("gitconfig"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let child = git.spawn().unwrap();
        Git {
            group: child.id(),
            output: spawn_blocking(|| child.wait_with_output().unwrap()),
        }
    }

    /// How many pushes arrived at GitHub.
    fn sent(&self) -> usize {
        let requests = self.github.requests();
        requests.iter().filter(|r| r.method == "POST").count()
    }

    /// Where `main` is on the server.
    fn main(&self) -> String {
        self.place.done(SERVER, &["rev-parse", "main"])
    }

    /// Where `main` is in the sandbox.
    fn head(&self) -> String {
        self.place.done("work", &["rev-parse", "main"])
    }

    fn journal(&self) -> String {
        fs::read_to_string(self.directory().join("journal")).unwrap()
    }
}

/// Between the proxy and the driver, so that the test knows what the driver has.
struct Relay {
    from: mpsc::Receiver<Request>,
    to: mpsc::Sender<Request>,
}

impl Relay {
    async fn session(outer: &Outer) -> (Session, Self) {
        let (questions, from) = mpsc::channel(4);
        let (to, asked) = mpsc::channel(1);
        let github = (outer.github.address(), outer.github.root());
        let session = start(&outer.directory(), github, questions, asked, there(), WAIT).await;
        (session, Self { from, to })
    }

    /// Passes this many questions on, and returns when the driver has taken them in.
    async fn pass(&mut self, count: usize) {
        for _ in 0..count {
            let question = timeout(PATIENCE, self.from.recv()).await;
            let question = question.expect("the proxy does not ask").unwrap();
            self.to.send(question).await.unwrap();
            while self.to.capacity() == 0 {
                tokio::task::yield_now().await;
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.from.is_empty()
    }
}

/// `questions` is where the proxy asks, and `asked` where the driver hears it. The configuration
/// for git is in the directory when this returns.
async fn start(
    directory: &Path,
    (github, root): (SocketAddr, &[u8]),
    questions: mpsc::Sender<Request>,
    asked: mpsc::Receiver<Request>,
    bring_out: BringOut,
    wait: Duration,
) -> Session {
    let policy = Policy::parse(POLICY, PathFlavor::Linux, |_| None).unwrap();
    let (journal, state) = Journal::open(&directory.join("journal"), &policy).unwrap();
    let journal = Arc::new(Mutex::new(journal));
    let policy = Arc::new(Mutex::new(policy));
    let address = |last| [140, 82, 121, last].into();
    let hosts = [
        ("github.com.", 3),
        ("new.example.", 4),
        ("open.example.", 4),
    ];
    let outside = Fake {
        names: hosts
            .map(|(name, last)| (name.to_owned(), vec![address(last)]))
            .into(),
        // Nobody speaks to the others, so any listener will do.
        routes: [3, 4]
            .map(|last| ((address(last), 443).into(), github))
            .into(),
        root: root.to_vec(),
        ..Fake::default()
    };
    let config = Config {
        makers: Makers::default(),
        git_token: Arc::new(|| Ok(Some(TOKEN.into()))),
        mcp: Vec::new(),
        mcp_token: Arc::new(|_| Ok(None)),
        sign_ins: Arc::new(piecrust_proxy::Shelf::default()),
        policy: Arc::clone(&policy),
        packs: directory.join("packs"),
        questions,
        browser: mpsc::channel(1).0,
        spending: Spending::new(Ledger::default(), Arc::new(|_| Ok(()))).0,
        search: Search::new(None, Arc::new(|_| Ok(()))),
        images: Pictures::new(None, Arc::new(|_| Ok(()))),
        outside: outside.into(),
    };
    let proxy = Proxy::start(config).await.unwrap();
    let git_config = proxy.git_config().expose_secret();
    fs::write(directory.join("gitconfig"), git_config).unwrap();
    let hands = Hands::new(
        this_session(),
        Arc::clone(&journal),
        policy,
        (bring_out, mpsc::channel(1).0),
        commands(directory),
        wait,
    );
    let (approvals, driver) = drive(state, hands, asked);
    Session {
        proxy,
        driver,
        approvals,
        journal,
    }
}

/// The host of a session whose own directory this is. The workspace and the user's programs lie
/// beside it, and whatever would run a command only leaves a mark.
fn commands(directory: &Path) -> Commands {
    let at = |name: &str| {
        let path = directory.join(name);
        fs::create_dir_all(&path).unwrap();
        fs::canonicalize(path).unwrap()
    };
    let (state, workspace) = (at("state"), at("ws"));
    let helper = state.join("helper");
    program(
        &helper,
        &format!("echo \"$@\" >> '{}'", state.join("ran").display()),
    );
    let path = std::env::join_paths([at("ws/bin"), at("bin")]).unwrap();
    let environment = UserEnvironment {
        path,
        home: at("home"),
        config_home: None,
        language: None,
    };
    let policy = Policy::parse(POLICY, HERE, |_| None).unwrap();
    Commands::new(&policy, environment, helper, workspace, &[], state).unwrap()
}

/// A shell script that can be executed.
fn program(path: &Path, script: &str) {
    fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

struct Git {
    group: u32,
    output: JoinHandle<Output>,
}

impl Git {
    /// Whether it succeeded, and what it said.
    async fn end(self) -> (bool, String) {
        let output = timeout(PATIENCE, self.output).await;
        let output = output.expect("git waits on").unwrap();
        let said = [output.stdout, output.stderr].concat();
        (output.status.success(), String::from_utf8(said).unwrap())
    }

    /// Kills it with everything it started, as an abort in the sandbox does.
    async fn kill(self) {
        #[expect(clippy::disallowed_methods, reason = "std cannot kill a group")]
        let mut kill = Program::new("/bin/kill");
        let group = format!("-{}", self.group);
        assert!(
            kill.args(["-KILL", "--", &group])
                .status()
                .unwrap()
                .success()
        );
        self.output.await.unwrap();
    }
}

/// A tool in the sandbox that wants a tunnel to this host.
fn connect(session: &Session, host: &str) -> TcpStream {
    let proxy = ("127.0.0.1", session.proxy.port());
    let mut tool = TcpStream::connect(proxy).unwrap();
    tool.set_read_timeout(Some(PATIENCE)).unwrap();
    let config = session.proxy.git_config().expose_secret();
    let (_, credential) = config.split_once("Authorization: ").unwrap();
    let credential = credential.lines().next().unwrap().trim_end_matches('"');
    write!(
        tool,
        "CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\nProxy-Authorization: {credential}\r\n\r\n"
    )
    .unwrap();
    tool
}

/// What the proxy answered: `None` for a tunnel, or the reason why there is none.
async fn refusal(mut tool: TcpStream) -> Option<String> {
    let read = move || {
        let mut answer = Vec::new();
        while !answer.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            tool.read_exact(&mut byte).unwrap();
            answer.extend(byte);
        }
        if answer.starts_with(b"HTTP/1.1 200 ") {
            return None;
        }
        let mut reason = String::new();
        tool.read_to_string(&mut reason).unwrap();
        Some(reason)
    };
    spawn_blocking(read).await.unwrap()
}

async fn next(ui: &mut Ui) -> Event {
    let event = timeout(PATIENCE, ui.next()).await;
    event
        .expect("the UI hears nothing")
        .expect("the UI was cut off")
}

async fn asked(ui: &mut Ui) -> Question {
    match next(ui).await {
        Event::Asked(question) => question,
        other => panic!("no question but {other:?}"),
    }
}

/// How the next request ends that this UI hears of.
async fn ended(ui: &mut Ui) -> Ending {
    loop {
        if let Event::Ended { ending, .. } = next(ui).await {
            return ending;
        }
    }
}

/// Drops the session, and returns when nothing of it runs. A write to the journal cannot be cut
/// off. In a real session it ends with the process at the latest.
async fn over(session: Session, mut ui: Ui) {
    let journal = Arc::clone(&session.journal);
    drop(session);
    let over = async {
        while ui.next().await.is_some() {}
        while Arc::strong_count(&journal) > 1 {
            tokio::task::yield_now().await;
        }
    };
    timeout(PATIENCE, over).await.unwrap();
}

/// Everything that a UI has heard by the time an abort is done.
async fn heard(ui: &mut Ui, approvals: &Approvals) -> Vec<Event> {
    approvals.abort().await;
    std::iter::from_fn(|| ui.events.try_recv().ok()).collect()
}

/// Keeps the journal from writing until it is dropped.
struct Hold {
    _release: SyncSender<()>,
}

fn hold(journal: &Arc<Mutex<Journal>>) -> Hold {
    let (release, released) = sync_channel(1);
    let (tell, held) = sync_channel(1);
    let journal = Arc::clone(journal);
    thread::spawn(move || {
        let _journal = journal.lock().unwrap();
        tell.send(()).unwrap();
        released.recv().ok()
    });
    held.recv().unwrap();
    Hold { _release: release }
}

/// GitHub, which has a push and does nothing about it until it is told.
struct Gate {
    arrived: mpsc::Receiver<()>,
    go: SyncSender<Fate>,
}

impl Gate {
    fn new() -> (Self, Decide) {
        let (tell, arrived) = mpsc::channel(1);
        let (go, gone) = sync_channel(1);
        let gone: Mutex<Receiver<Fate>> = Mutex::new(gone);
        let decide = move |_: &GitRequest| {
            tell.blocking_send(()).unwrap();
            gone.lock().unwrap().recv().unwrap()
        };
        (Self { arrived, go }, Box::new(decide))
    }

    async fn arrived(&mut self) {
        let arrived = timeout(PATIENCE, self.arrived.recv()).await;
        arrived.expect("nothing arrives at GitHub").unwrap();
    }
}

/// The files that this process holds open and that have no name: the packs that wait. Every test
/// is a process of its own.
fn packs() -> usize {
    let is_pack = |path: PathBuf| {
        let file = fs::metadata(path).ok()?;
        (file.is_file() && file.nlink() == 0 && file.len() > 0).then_some(())
    };
    let open = fs::read_dir("/dev/fd").unwrap();
    open.filter_map(|file| is_pack(file.ok()?.path())).count()
}

/// The pictures and tests of the UIs draw cards with the warnings of the test kit.
#[test]
fn cp11_cards_that_are_looked_at_have_other_warnings_than_the_real_ones() {
    use piecrust_testkit::fixtures::{CALL_WARNINGS, COMMAND_WARNINGS, PUSH_WARNINGS};
    assert_eq!(PUSH_WARNINGS, [MAY_DROP, NOT_CHECKED, UNRELATED]);
    assert_eq!(COMMAND_WARNINGS, [RUNS_CODE, OUTSIDE, FILES, ENDS]);
    assert_eq!(CALL_WARNINGS, [WITH_TOKEN, ANYONE, ANSWER]);
}

/// The intent is on the disk, then the push goes out, then its result is on the disk, and then
/// somebody hears of it.
#[tokio::test]
async fn cp02_push_comes_before_its_intent_or_the_news_before_its_result() {
    let (mut gate, decide) = Gate::new();
    let outer = Outer::new("order", decide);
    let (old, new) = (outer.main(), outer.head());
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    let git = outer.git(&PUSH);

    let question = asked(&mut ui).await;
    let What::Push { bytes, .. } = question.what else {
        panic!("{question:?}");
    };
    let expected = Question {
        id: question.id.clone(),
        what: What::Push {
            repository: "github.com/owner/name".to_owned(),
            branch: "main".to_owned(),
            old: Some(old.clone()),
            new: new.clone(),
            bytes,
        },
        warnings: [MAY_DROP, NOT_CHECKED, UNRELATED].map(str::to_owned).into(),
        unknown: 0,
        unanswered: None,
        expires: question.expires,
        hold: Duration::from_secs(1),
    };
    assert_eq!(question, expected);
    // Nothing yet, neither at GitHub nor in the journal. The pack is there and has no name.
    assert_eq!((outer.sent(), outer.main()), (0, old));
    assert!(!outer.journal().contains(&new));
    let named = fs::read_dir(outer.directory().join("packs")).unwrap();
    assert_eq!((packs(), named.count()), (1, 0));

    ui.answer(question.id.clone(), 0, Answer::Approve).await;
    assert_eq!(next(&mut ui).await, Event::Approved(question.id.clone()));
    gate.arrived().await;
    let journal = outer.journal();
    assert!(journal.contains(&new), "sent without an intent: {journal}");
    assert!(!journal.contains("result"), "{journal}");

    // The result is on its way to the disk, and nobody hears of it before it is there.
    let hold = hold(&session.journal);
    gate.go.send(Fate::Answered).unwrap();
    let mut end = tokio::spawn(git.end());
    let early = timeout(Duration::from_millis(500), async {
        tokio::select! {
            event = ui.next() => format!("{event:?}"),
            said = &mut end => format!("{said:?}"),
        }
    });
    let early = early.await;
    assert!(early.is_err(), "the result is not on the disk: {early:?}");
    drop(hold);
    let (id, ending) = (question.id.clone(), Ending::Done);
    assert_eq!(next(&mut ui).await, Event::Ended { id, ending });
    assert!(outer.journal().trim_end().ends_with("succeeded"));

    let (succeeded, said) = end.await.unwrap();
    assert!(succeeded, "{said}");
    assert!(said.contains("this push waits for your approval"), "{said}");
    assert_eq!((outer.sent(), outer.main(), packs()), (1, new, 0));
    // The pack that went out is the one that was counted.
    let requests = outer.github.requests();
    let sent = requests.iter().find(|r| r.method == "POST").unwrap();
    let pack = sent.body.windows(4).position(|start| start == b"PACK");
    assert_eq!((sent.body.len() - pack.unwrap()) as u64, bytes);
}

/// Nothing can be lost by it, and the question must not say that something can.
#[tokio::test]
async fn cp01_push_of_a_new_branch_is_shown_as_the_move_of_one() {
    let outer = Outer::new("new-branch", at_once);
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    let git = outer.git(&["push", "origin", "main:topic/new"]);
    let question = asked(&mut ui).await;
    assert_eq!(question.warnings, [NOT_CHECKED, UNRELATED]);
    let What::Push { branch, old, .. } = question.what else {
        panic!("{:?}", question.what);
    };
    assert_eq!((&*branch, old), ("topic/new", None));
    ui.answer(question.id.clone(), 0, Answer::Approve).await;
    assert_eq!(ended(&mut ui).await, Ending::Done);
    assert!(git.end().await.0);
    let new = format!("{} refs/heads/topic/new", outer.head());
    assert!(outer.place.refs().contains(&new));
}

/// Each way to end before the start. git hears why, and nothing is left.
#[tokio::test]
async fn cp02_push_that_was_not_approved_is_sent_or_leaves_its_pack_or_says_no_reason() {
    for (expected, reason) in [
        (Ending::Refused, REFUSED),
        (Ending::Expired, EXPIRED),
        (Ending::Aborted, STOPPED),
        (Ending::Left, "nobody is there to hear it"),
    ] {
        let outer = Outer::new(&format!("no-{expected:?}"), at_once);
        let old = outer.main();
        let wait = match expected {
            Ending::Expired => Duration::from_millis(500),
            _ => WAIT,
        };
        let session = outer.expiring(wait).await;
        let mut ui = session.approvals.attach().await;
        let git = outer.git(&PUSH);
        let question = asked(&mut ui).await;
        let mut git = Some(git);
        match expected {
            Ending::Refused => ui.answer(question.id.clone(), 0, Answer::Deny).await,
            Ending::Aborted => session.approvals.abort().await,
            Ending::Left => git.take().unwrap().kill().await,
            _ => {}
        }
        assert_eq!(ended(&mut ui).await, expected);
        if let Some(git) = git {
            let (succeeded, said) = git.end().await;
            assert!(!succeeded, "{expected:?}: {said}");
            assert!(said.contains(reason), "{expected:?}: {said}");
        }
        // An answer that comes now is one to nothing.
        ui.answer(question.id.clone(), 0, Answer::Approve).await;
        assert_eq!(heard(&mut ui, &session.approvals).await, []);
        let left = (outer.sent(), outer.main(), packs());
        assert_eq!(left, (0, old, 0), "{expected:?}");
        assert!(!outer.journal().contains("intent"), "{expected:?}");
    }
}

/// The yes is on its way to the disk when the client leaves, or when the user stops the work.
#[tokio::test]
async fn cp02_push_starts_after_its_client_left_or_after_the_abort() {
    for expected in [Ending::Left, Ending::Aborted] {
        let outer = Outer::new(&format!("late-{expected:?}"), at_once);
        let session = outer.session().await;
        let mut ui = session.approvals.attach().await;
        let git = outer.git(&PUSH);
        let question = asked(&mut ui).await;
        let hold = hold(&session.journal);
        ui.answer(question.id.clone(), 0, Answer::Approve).await;
        assert_eq!(next(&mut ui).await, Event::Approved(question.id.clone()));
        if expected == Ending::Left {
            git.kill().await;
            assert_eq!(ended(&mut ui).await, expected);
        } else {
            session.approvals.abort().await;
            assert_eq!(ended(&mut ui).await, expected);
            let (succeeded, said) = git.end().await;
            assert!(!succeeded && said.contains(STOPPED), "{said}");
        }
        assert_eq!(packs(), 0);
        drop(hold);
        // The intent, and that it did not run. Else the next process would call it unknown.
        let written = async {
            while !outer.journal().contains("result") {
                tokio::task::yield_now().await;
            }
        };
        let written = timeout(PATIENCE, written).await;
        written.expect("the journal does not say that it did not run");
        assert_eq!(outer.sent(), 0);
        over(session, ui).await;
        let again = outer.session().await;
        let mut ui = again.approvals.attach().await;
        assert_eq!(heard(&mut ui, &again.approvals).await, []);
    }
}

/// Once it has started it goes on, without its client too, and an abort says so.
#[tokio::test]
async fn cp03_push_that_started_ends_with_its_client_or_the_abort() {
    let (mut gate, decide) = Gate::new();
    let outer = Outer::new("started", decide);
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    let git = outer.git(&PUSH);
    let question = asked(&mut ui).await;
    ui.answer(question.id.clone(), 0, Answer::Approve).await;
    gate.arrived().await;
    git.kill().await;
    let events = heard(&mut ui, &session.approvals).await;
    let (approved, late) = (
        Event::Approved(question.id.clone()),
        Event::TooLate(question.id.clone()),
    );
    assert_eq!(events, [approved, late]);
    gate.go.send(Fate::Answered).unwrap();
    assert_eq!(ended(&mut ui).await, Ending::Done);
    assert_eq!((outer.sent(), outer.main()), (1, outer.head()));
}

/// GitHub has done it, and its answer is lost.
#[tokio::test]
async fn cp03_push_with_a_lost_answer_is_called_failed_or_forgotten() {
    let outer = Outer::new("lost", |_| Fate::Lost);
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    let git = outer.git(&PUSH);
    let first = asked(&mut ui).await;
    ui.answer(first.id.clone(), 0, Answer::Approve).await;
    assert_eq!(ended(&mut ui).await, Ending::Unknown);
    let (succeeded, said) = git.end().await;
    assert!(!succeeded, "{said}");
    over(session, ui).await;

    // The next process says so before anything else, and does nothing by itself.
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    let unknown = Event::Unknown(vec![(first.id.clone(), first.what)]);
    assert_eq!(next(&mut ui).await, unknown);
    outer.place.commit("work", "four");
    let git = outer.git(&PUSH);
    let second = asked(&mut ui).await;
    assert_eq!(second.unknown, 1);
    // A screen that did not say so cannot approve.
    ui.answer(second.id.clone(), 0, Answer::Approve).await;
    let (id, ending) = (second.id, Ending::Aborted);
    let events = heard(&mut ui, &session.approvals).await;
    assert_eq!(events, [Event::Ended { id, ending }]);
    git.end().await;
    assert_eq!((outer.sent(), packs()), (1, 0));
}

/// GitHub's no is no unknown result, and its words are safe to draw.
#[tokio::test]
async fn cp03_refusal_of_github_is_called_done_or_unknown() {
    let outer = Outer::new("declined", at_once);
    let hook = "server/owner/name.git/hooks/pre-receive";
    outer
        .place
        .program(hook, "#!/bin/sh\necho not on a friday >&2\nexit 1\n");
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    let git = outer.git(&PUSH);
    let question = asked(&mut ui).await;
    ui.answer(question.id.clone(), 0, Answer::Approve).await;
    let reason = "pre-receive hook declined";
    let failed = Ending::Failed(reason.to_owned());
    assert_eq!(ended(&mut ui).await, failed);
    let (succeeded, said) = git.end().await;
    for words in [reason, "remote: not on a friday"] {
        assert!(!succeeded && said.contains(words), "{said}");
    }
    assert!(outer.journal().trim_end().ends_with("failed"));
}

/// Dropping the session cuts off a push that waits, and one that is on its way.
#[tokio::test]
async fn cp08_push_outlives_its_session() {
    let (mut gate, decide) = Gate::new();
    let outer = Outer::new("dropped", decide);
    for unknown in [false, true] {
        let session = outer.session().await;
        let mut ui = session.approvals.attach().await;
        let git = outer.git(&PUSH);
        let question = asked(&mut ui).await;
        assert_eq!(packs(), 1);
        if unknown {
            ui.answer(question.id.clone(), 0, Answer::Approve).await;
            gate.arrived().await;
        }
        over(session, ui).await;
        let (succeeded, said) = git.end().await;
        assert!(!succeeded, "{said}");
        assert_eq!((outer.sent(), packs()), (usize::from(unknown), 0));
    }
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    assert!(matches!(next(&mut ui).await, Event::Unknown(_)));
}

/// Neither a screen, nor git in the sandbox, nor any file has the user's token.
#[tokio::test]
async fn cp06_git_token_is_in_a_question_or_a_file_or_reaches_git() {
    let outer = Outer::new("token", at_once);
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    let git = outer.git(&PUSH);
    let question = asked(&mut ui).await;
    ui.answer(question.id.clone(), 0, Answer::Approve).await;
    let (approved, end) = (next(&mut ui).await, next(&mut ui).await);
    let (succeeded, said) = git.end().await;
    assert!(succeeded, "{said}");

    // GitHub did get it, with every request.
    let requests = outer.github.requests();
    let given = |request: &GitRequest| Some(request.header("authorization")?.to_owned());
    let given: Option<Vec<String>> = requests.iter().map(given).collect();
    let given = given.expect("a request without it").pop().unwrap();
    let encoded = given.strip_prefix("Basic ").unwrap();

    let Session {
        proxy,
        driver,
        approvals,
        journal,
    } = &session;
    let debug = format!("{question:?} {approved:?} {end:?} {proxy:?} {driver:?}");
    let mut seen = vec![said, debug, format!("{approvals:?} {journal:?}")];
    let mut directories = vec![outer.directory(), outer.place.path("work")];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).unwrap().map(Result::unwrap) {
            if entry.file_type().unwrap().is_dir() {
                directories.push(entry.path());
            } else {
                let content = fs::read(entry.path()).unwrap();
                seen.push(String::from_utf8_lossy(&content).into_owned());
            }
        }
    }
    assert!(seen.len() > 10, "no files were searched");
    for text in seen {
        assert!(!text.contains(TOKEN) && !text.contains(encoded), "{text}");
    }
}
