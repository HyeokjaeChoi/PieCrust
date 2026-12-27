//! A made-up machine for each test, and the ways to look at a session from outside.

use std::fs::{self, File};
use std::future::Future;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use piecrust_boundary::{Ended, Refusal, SessionId, Start, UserEnvironment};
use piecrust_core::makers::ANTHROPIC;
use piecrust_core::{Item, Session, Turn};
use piecrust_proxy::{Fake, Shelf};
use piecrust_session::Handle;
use piecrust_testkit::{Block, FakeAnthropic, NO_MAINTENANCE, Reply};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::program::world;

/// A broken fixture fails the test through `?`.
pub(crate) type Tried<T = ()> = Result<T, String>;

/// Longer than anything here takes. Only a broken test waits this long.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

pub(crate) fn said(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// Fails with what was seen.
pub(crate) fn check(holds: bool, what: &str, seen: impl std::fmt::Debug) -> Tried {
    if holds {
        Ok(())
    } else {
        Err(format!("{what}: {seen:#?}"))
    }
}

pub(crate) fn same<T: PartialEq + std::fmt::Debug>(what: &str, seen: T, expected: T) -> Tried {
    let holds = seen == expected;
    check(holds, what, (seen, "expected", expected))
}

pub(crate) fn random() -> String {
    format!("{:012x}", RandomState::new().hash_one(0_u8) >> 16)
}

/// Runs a program of this machine outside the sandbox, in an environment of its own.
#[expect(
    clippy::disallowed_methods,
    reason = "the tests prepare and look at a real machine"
)]
pub(crate) fn outside(program: &str, arguments: &[&str], directory: &Path) -> Tried<String> {
    let output = Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/var/empty")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .envs(NO_MAINTENANCE)
        .stdin(Stdio::null())
        .output()
        .map_err(said)?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!("{program} {arguments:?}: {output:?}"))
    }
}

/// The arguments of all processes, with the environments of those that this user may look at.
pub(crate) fn processes() -> Tried<String> {
    let all = if cfg!(target_os = "macos") {
        "-axEww"
    } else {
        "axeww"
    };
    outside("/bin/ps", &[all, "-o", "command"], Path::new("/"))
}

/// Looks again until `free`, but not beyond `end`: what has been killed may still be closing.
#[expect(
    clippy::disallowed_methods,
    reason = "nothing says when a process has let go"
)]
pub(crate) fn until_free(end: Instant, what: &str, mut free: impl FnMut() -> Tried<bool>) -> Tried {
    while !free()? {
        if Instant::now() >= end {
            // Without their environments.
            let all = processes()?;
            let names = all.lines().map(|line| {
                let words = line.split_whitespace();
                let words = words.take_while(|word| !word.contains('=')).take(3);
                words.collect::<Vec<_>>().join(" ")
            });
            return Err(format!("{what}; running: {:#?}", names.collect::<Vec<_>>()));
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// False where the caller is itself sandboxed, so that no sandbox can be started: the tests
/// then have nothing to say and pass, outside CI only.
#[expect(
    clippy::disallowed_methods,
    reason = "the tests start real processes and read CI"
)]
pub(crate) fn can_sandbox() -> Tried<bool> {
    let (program, arguments, remedy) = if cfg!(target_os = "macos") {
        (
            "/usr/bin/sandbox-exec",
            &["-p", "(version 1)(allow default)"][..],
            "this process is itself sandboxed. Run scripts/gate.sh full outside a sandbox",
        )
    } else {
        (
            "/usr/bin/bwrap",
            &["--unshare-user", "--unshare-net", "--ro-bind", "/", "/"][..],
            "bwrap is missing or blocked. crates/sandbox/tests/restricted.rs shows what to install",
        )
    };
    let nested = Command::new(program)
        .args(arguments)
        .arg("/usr/bin/true")
        .stderr(Stdio::null())
        .status();
    if nested.is_ok_and(|status| status.success()) {
        return Ok(true);
    }
    if std::env::var_os("CI").is_some() {
        return Err(format!(
            "{program} cannot start a sandbox here, and CI must"
        ));
    }
    writeln!(
        io::stderr(),
        "\n!!! SESSION TESTS SKIPPED, NOTHING was tested: {remedy}. !!!\n"
    )
    .map_err(said)?;
    Ok(false)
}

/// Runs a test on a runtime like the product's.
pub(crate) fn on_runtime<T>(test: impl Future<Output = Tried<T>>) -> Tried<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(said)?;
    let done = runtime.block_on(test);
    // A read of a pipe that nobody closes must not hold up a test that has failed.
    runtime.shutdown_background();
    done
}

/// A directory that goes with the test.
pub(crate) struct Root(pub(crate) PathBuf);

impl Root {
    /// Its path is short, because a socket below it may have 104 bytes at most. On Linux it is
    /// not in `/tmp`: the sandbox has one of its own, which would hide a hole.
    pub(crate) fn new() -> Tried<Self> {
        let place = if cfg!(target_os = "linux") {
            "/var/tmp".into()
        } else {
            std::env::temp_dir()
        };
        let root = fs::canonicalize(place).map_err(said)?;
        let root = root.join(format!("pc{}", random().split_at(8).0));
        fs::create_dir(&root).map_err(said)?;
        Ok(Self(root))
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// Where one session lives, the model it talks to and the user's secrets.
pub(crate) struct Place {
    pub(crate) root: PathBuf,
    pub(crate) model: FakeAnthropic,
    pub(crate) key: String,
    pub(crate) git_token: String,
    pub(crate) mcp_token: String,
    pub(crate) sign_ins: Shelf,
}

/// What the user is told first in every session here, because no [`Place`] is a repository.
pub(crate) const NO_GIT: &str = "이 세션에서는 git을 쓸 수 없습니다: 폴더가 git 저장소의 뿌리가 아닙니다. \
    뿌리에서 시작하거나 여기서 먼저 `git init`을 하세요";

impl Place {
    pub(crate) fn new(
        root: &Root,
        name: &str,
        script: impl IntoIterator<Item = Reply>,
    ) -> Tried<Self> {
        let place = Self {
            root: root.0.join(name),
            model: FakeAnthropic::start_tls(script).map_err(said)?,
            // Of this run alone, so that a search of the whole machine finds only ours.
            key: format!("sk-ant-MARKER-{}", random()),
            git_token: format!("github_pat_MARKER-{}", random()),
            mcp_token: format!("lin_MARKER-{}", random()),
            sign_ins: Shelf::default(),
        };
        fs::create_dir_all(place.path("ws")).map_err(said)?;
        Ok(place)
    }

    pub(crate) fn path(&self, below: &str) -> PathBuf {
        self.root.join(below)
    }

    pub(crate) fn text(&self, below: &str) -> String {
        self.path(below).display().to_string()
    }

    pub(crate) fn policy(&self, text: &str) -> Tried {
        self.private("s")?;
        fs::write(self.path("s/policy.toml"), text).map_err(said)
    }

    /// Makes a directory that only this user can enter.
    pub(crate) fn private(&self, below: &str) -> Tried {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(self.path(below))
            .map_err(said)
    }

    /// The outside world of this session: the model, and the hosts of a test.
    pub(crate) fn world(&self) -> Fake {
        world(self.model.address(), self.model.root().to_vec())
    }

    pub(crate) fn inputs(&self) -> Tried<Start> {
        let own = std::env::current_exe().map_err(said)?;
        let (key, git_token) = (self.key.clone(), self.git_token.clone());
        let mcp_token = self.mcp_token.clone();
        Ok(Start {
            session: SessionId::new(1),
            workspace: self.path("ws"),
            apart: None,
            state_dir: self.path("s"),
            instructions: self.path("own-AGENTS.md"),
            // One for each session, like the product.
            journal: self.path(&format!("s/approvals-{}", random())),
            run_dir: self.path("r"),
            private: Vec::new(),
            record: None,
            places: None,
            choice: Default::default(),
            programs: piecrust_session::programs(own, Vec::new())?,
            environment: self.environment(),
            llm_key: Arc::new(move |_| Ok(key.clone().into())),
            has_llm_key: Box::new(|maker| Some(*maker == ANTHROPIC)),
            git_token: Arc::new(move || Ok(Some(git_token.clone().into()))),
            mcp_token: Arc::new(move |_| Ok(Some(mcp_token.clone().into()))),
            sign_ins: Arc::new(self.sign_ins.clone()),
            outside: self.world().into(),
        })
    }

    /// The user's programs are in `host`, behind a directory that the sandbox writes.
    fn environment(&self) -> UserEnvironment {
        let path = format!(
            "{}:{}:/usr/bin:/bin",
            self.text("ws/bin"),
            self.text("host")
        );
        UserEnvironment {
            path: path.into(),
            home: self.path("home"),
            config_home: None,
            language: Some("en_US.UTF-8".into()),
        }
    }

    pub(crate) async fn open(&self) -> Tried<Open> {
        self.open_with(self.inputs()?).await
    }

    pub(crate) async fn open_with(&self, start: Start) -> Tried<Open> {
        let before = self.session_directories()?;
        let started = piecrust_boundary::start(start)
            .await
            .map_err(|refusal| refusal.to_string())?;
        let (handle, ended) = piecrust_session::open(started);
        let mut new = self.session_directories()?;
        new.retain(|directory| !before.contains(directory));
        let [directory] = <[PathBuf; 1]>::try_from(new)
            .map_err(|other| format!("not one new session directory: {other:?}"))?;
        let models = fs::read_to_string(directory.join("agent/models.json")).map_err(said)?;
        let after = |start: &str, end: char| {
            let rest = models.split_once(start).map(|(_, rest)| rest)?;
            rest.split_once(end).map(|(value, _)| value.to_owned())
        };
        Ok(Open {
            handle,
            ended,
            directory,
            port: after("http://127.0.0.1:", '/')
                .and_then(|port| port.parse().ok())
                .ok_or("no port")?,
            token: after("\"apiKey\":\"", '"').ok_or("no token")?,
        })
    }

    /// The directories of all sessions, in order.
    pub(crate) fn session_directories(&self) -> Tried<Vec<PathBuf>> {
        let run_dir = self.path("r");
        if !run_dir.exists() {
            return Ok(Vec::new());
        }
        let mut found = entries(&run_dir)?;
        found.retain(|path| path.is_dir());
        found.sort();
        Ok(found)
    }

    /// The ports that no session may get, as PieCrust has written them down.
    pub(crate) fn ports(&self) -> Tried<String> {
        match fs::read_to_string(self.path("r/ports")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            text => text.map_err(said),
        }
    }

    /// Why this session does not start.
    pub(crate) async fn refusal(&self) -> Tried<Refusal> {
        match piecrust_boundary::start(self.inputs()?).await {
            Ok(_) => Err("the session started".to_owned()),
            Err(refused) => Ok(refused.refusal),
        }
    }
}

pub(crate) fn entries(directory: &Path) -> Tried<Vec<PathBuf>> {
    fs::read_dir(directory)
        .map_err(said)?
        .map(|entry| Ok(entry.map_err(said)?.path()))
        .collect()
}

/// A running session.
pub(crate) struct Open {
    pub(crate) handle: Handle,
    pub(crate) ended: JoinHandle<Ended>,
    pub(crate) directory: PathBuf,
    /// The proxy's port and token, as pi got them.
    pub(crate) port: u16,
    pub(crate) token: String,
}

impl Open {
    pub(crate) async fn submit(&self, text: &str) -> Tried {
        self.handle.submit(text.to_owned()).await
    }

    /// Waits until the session is in this state and returns it as it then is.
    pub(crate) async fn until(&self, turn: Turn) -> Tried<Session> {
        let mut session = self.handle.session();
        let waiting = session.wait_for(|session| session.turn() == turn);
        match timeout(PATIENCE, waiting).await {
            Ok(seen) => Ok(seen.map_err(said)?.clone()),
            Err(_) => Err(format!("never {turn:?}: {:#?}", self.handle.session())),
        }
    }

    /// One prompt and everything that follows from it.
    pub(crate) async fn turn(&self) -> Tried<Session> {
        self.submit("go on").await?;
        self.until(Turn::Idle).await
    }

    /// Ends the session and returns when nothing of it is left.
    pub(crate) async fn end(self) -> Tried<Ended> {
        self.handle.end().await;
        self.over().await
    }

    pub(crate) async fn over(self) -> Tried<Ended> {
        timeout(PATIENCE, self.ended)
            .await
            .map_err(said)?
            .map_err(said)
    }
}

/// What each tool call gave back, in order.
pub(crate) fn outputs(session: &Session) -> Vec<String> {
    let output = |item: &Item| match item {
        Item::Tool(tool) => Some(tool.output.as_str().trim_end().to_owned()),
        _ => None,
    };
    session
        .transcript()
        .iter()
        .filter_map(|(_, item)| output(item))
        .collect()
}

/// The output of the only tool call.
pub(crate) fn output(session: &Session) -> Tried<String> {
    match <[String; 1]>::try_from(outputs(session)) {
        Ok([one]) => Ok(one),
        Err(other) => Err(format!("not one tool call: {other:?} in {session:#?}")),
    }
}

/// The model asks for this command.
pub(crate) fn bash(command: &str) -> Reply {
    let command = command
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\t', "\\t")
        .replace('\n', "\\n");
    let input = format!("{{\"command\":\"{command}\"}}");
    Reply::Message(vec![Block::tool("bash", input)])
}

/// The model has no more to do.
pub(crate) fn done() -> Reply {
    Reply::Message(vec![Block::Text("done")])
}

pub(crate) fn named_pipe(path: &Path) -> Tried {
    let path = path.to_str().ok_or("not UTF-8")?;
    outside("/usr/bin/mkfifo", &[path], Path::new("/")).map(drop)
}

/// Opens a named pipe for reading, once somebody inside holds it for writing. Off the runtime,
/// which the proxy and the session need meanwhile.
pub(crate) async fn listen(pipe: PathBuf) -> Tried<File> {
    patiently("nobody inside holds the pipe", move || File::open(pipe)).await
}

/// What comes out of a named pipe until nobody holds it any more.
pub(crate) async fn hear(mut pipe: File) -> Tried<String> {
    let mut heard = String::new();
    patiently("a process still holds the pipe", move || {
        pipe.read_to_string(&mut heard).map(|_| heard)
    })
    .await
}

/// Runs what waits for another process on a thread of its own, and not for ever.
pub(crate) async fn patiently<T: Send + 'static>(
    otherwise: &str,
    waits: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Tried<T> {
    match timeout(PATIENCE, tokio::task::spawn_blocking(waits)).await {
        Ok(done) => done.map_err(said)?.map_err(said),
        Err(_) => Err(otherwise.to_owned()),
    }
}

/// Sends one request to a proxy from outside the sandbox and returns the status.
pub(crate) async fn ask(port: u16, token: &str) -> Tried<String> {
    let body = PASSING;
    let request = format!(
        "POST /llm/anthropic/v1/messages?beta=true HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\n\
         content-type: application/json\r\nanthropic-version: 2023-06-01\r\n\
         x-api-key: {token}\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    let answer = patiently("the proxy does not answer", move || {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        stream.write_all(request.as_bytes())?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer).map(|_| answer)
    })
    .await?;
    let status = answer.split(' ').nth(1).ok_or("no status")?;
    Ok(status.to_owned())
}

/// A request to the LLM that the policy accepts.
pub(crate) const PASSING: &str = r#"{"model":"claude-opus-5-5","max_tokens":1024,"messages":[{"role":"user","content":[{"type":"text","text":"hi"}]}],"stream":true}"#;

pub(crate) fn listener() -> Tried<(TcpListener, u16)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(said)?;
    let port = listener.local_addr().map_err(said)?.port();
    Ok((listener, port))
}

/// How many connections have arrived. One that the sandbox let out is in the queue by the time
/// the program's `connect` returned.
pub(crate) fn arrived(listener: &TcpListener) -> Tried<usize> {
    listener.set_nonblocking(true).map_err(said)?;
    let mut count = 0;
    loop {
        match listener.accept() {
            Ok(_) => count += 1,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(count),
            Err(error) => return Err(said(error)),
        }
    }
}

/// For a Perl script inside: `reach(port)` says whether a connection to loopback opened.
pub(crate) const REACH: &str = r#"sub reach { IO::Socket::INET->new(PeerAddr => "127.0.0.1", PeerPort => $_[0]) ? "reached" : "refused" }"#;
