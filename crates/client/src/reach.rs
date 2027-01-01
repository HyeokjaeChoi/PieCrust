//! Finds the process of a session, or starts it, and attaches.
//!
//! The lock decides. While a process holds it, the socket and the token beside it are that
//! process's. Otherwise they are leftovers and nobody trusts them: a new process is started. Two
//! UIs that start one at the same time are fine, because only one of the two gets the lock and
//! both UIs attach to that one.

use std::fs::{self, File, TryLockError};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::thread;
use std::time::Duration;

use piecrust_core::Text;
use piecrust_protocol::{
    Attached, Hello, Incoming, MAX_PROMPT, MAX_SOCKET_PATH, MAX_TO_UI, PROTOCOL, Places, SessionId,
    TAKEN, ToSession, ToUi, Token, build, encode,
};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep, timeout};

use crate::attach::Folders;
use crate::{Config, Open, missing, shell};

/// Until a session process has answered. After that a UI waits for as long as the start takes: the
/// credential store may be asking the user.
const PATIENCE: Duration = Duration::from_secs(30);
/// Between two looks at the lock and the socket. Nothing tells when they change.
const TICK: Duration = Duration::from_millis(20);
/// One read of the socket.
const READ: usize = 64 << 10;
/// What a session process says before it gives up: one sentence, and then maybe a line for each thing
/// that it brought out of sessions that were cut short.
const MAX_REASON: u64 = 64 << 10;
/// A path and the beginning of a prompt.
const MAX_ABOUT: u64 = 64 << 10;

/// A connection to a session process that has accepted the token.
pub(crate) struct Connection {
    id: SessionId,
    stream: UnixStream,
    incoming: Incoming<ToUi>,
    /// What was read beyond the last message.
    left: Vec<u8>,
    /// What is not written yet. [`receive`](Self::receive) writes it while it waits: the other side
    /// may be waiting for this one to read.
    out: Vec<u8>,
}

pub(crate) struct Reached {
    pub(crate) connection: Connection,
    /// `None` if the process is of another build.
    pub(crate) whole: Option<Attached>,
}

pub(crate) struct Reach {
    config: Config,
    places: Places,
}

/// How a session process ended: its exit code, and what it said.
type Exit = (Option<i32>, String);

impl Reach {
    pub(crate) fn new(config: Config) -> Self {
        Self {
            places: Places::new(&config.home),
            config,
        }
    }

    pub(crate) fn config(&self) -> &Config {
        &self.config
    }

    /// The workspace of a session, as its process wrote it down, where no sandbox reaches, before
    /// it answered. If that folder was made for the session, with what it was made from.
    pub(crate) fn folder(&self, id: &SessionId) -> Option<Folders> {
        let mut about = String::new();
        let file = File::open(self.places.about(id)).ok()?;
        file.take(MAX_ABOUT).read_to_string(&mut about).ok()?;
        let about: serde_json::Value = serde_json::from_str(&about).ok()?;
        let workspace = about.get("workspace")?.as_str()?.into();
        let apart = about.get("apart").and_then(|apart| {
            let of = |name: &str| apart.get(name)?.as_str();
            Some((of("origin")?.into(), Text::new(of("branch")?)))
        });
        Some(Folders::new(&self.config.home, workspace, apart))
    }

    /// Attaches to the session, whose process is started if there is none.
    pub(crate) async fn open(&self, open: Open) -> Result<Reached, String> {
        let new = || SessionId::new(RandomState::new().hash_one(0_u8));
        let (id, workspace) = match open {
            Open::New(workspace) => (new(), Some((workspace, false))),
            Open::Apart(workspace) => (new(), Some((workspace, true))),
            Open::Existing(id) => {
                let unknown = |_| format!("{id}: 그런 세션이 없습니다");
                (id.parse().map_err(unknown)?, None)
            }
            Open::Last(_) => return Err("이어서 할 세션을 목록에서 찾지 않았습니다".to_owned()),
        };
        let socket = self.places.socket(&id);
        if socket.as_os_str().len() > MAX_SOCKET_PATH {
            return Err(format!(
                "홈 폴더의 경로가 길어서 세션을 열 수 없습니다. {}가 {MAX_SOCKET_PATH}바이트를 넘습니다",
                socket.display()
            ));
        }
        let hello = self.hello()?;
        let deadline = Instant::now() + PATIENCE;
        let mut child = None;
        loop {
            if self.is_held(&id) {
                if let Some(reached) = self.attach(&id, &hello).await? {
                    return Ok(reached);
                }
            } else if child.is_none() {
                child = Some(self.spawn(&id, workspace.as_ref())?);
            }
            if Instant::now() > deadline {
                return Err("세션 프로세스가 응답하지 않습니다".to_owned());
            }
            let ended = async {
                match &mut child {
                    Some(child) => child.await.unwrap_or_default(),
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                exit = ended => {
                    child = None;
                    match exit {
                        // It came second, or its session was ended before this UI got to it.
                        (Some(code), _) if code == 0 || code == i32::from(TAKEN) => {}
                        (_, reason) if reason.is_empty() => {
                            return Err("세션 프로세스가 시작하다가 죽었습니다".to_owned());
                        }
                        (_, reason) => return Err(reason),
                    }
                }
                () = tick() => {}
            }
        }
    }

    /// Attaches to a session process that is still there.
    pub(crate) async fn again(&self, id: &SessionId) -> Option<Reached> {
        let hello = self.hello().ok()?;
        let deadline = Instant::now() + PATIENCE;
        while self.is_held(id) && Instant::now() < deadline {
            if let Some(reached) = self.attach(id, &hello).await.ok()? {
                return Some(reached);
            }
            tick().await;
        }
        None
    }

    /// Returns when no process runs the session any more, or it does not end.
    pub(crate) async fn until_ended(&self, id: &SessionId) {
        let deadline = Instant::now() + PATIENCE;
        while self.is_held(id) && Instant::now() < deadline {
            tick().await;
        }
    }

    /// Whether no process runs the session, and the last one was neither killed nor broke: then its
    /// token would still lie there.
    pub(crate) fn ended_in_order(&self, id: &SessionId) -> bool {
        !self.is_held(id) && !self.places.token(id).exists()
    }

    /// Whether a session process has the lock. Asking takes it for a moment, together with others
    /// who ask. A process that starts in that moment ends with [`TAKEN`], and `open` starts
    /// another one.
    fn is_held(&self, id: &SessionId) -> bool {
        let lock = File::open(self.places.lock(id));
        lock.is_ok_and(|lock| matches!(lock.try_lock_shared(), Err(TryLockError::WouldBlock)))
    }

    /// Names the program that this UI would start.
    fn hello(&self) -> Result<Hello, String> {
        let program = fs::read(&self.config.program);
        Ok(Hello {
            protocol: PROTOCOL,
            build: build(&program.map_err(|_| missing(&self.config.program))?),
        })
    }

    /// `None` if the process does not answer, not yet or not any more. An error if it has no
    /// session to show.
    async fn attach(&self, id: &SessionId, hello: &Hello) -> Result<Option<Reached>, String> {
        let greeting = self.greet(id, hello.clone());
        let Ok(Some((mut connection, theirs))) = timeout(PATIENCE, greeting).await else {
            return Ok(None);
        };
        if theirs != *hello {
            return Ok(Some(Reached {
                connection,
                whole: None,
            }));
        }
        Ok(match connection.receive().await {
            Some(ToUi::Attached(whole)) => Some(Reached {
                connection,
                whole: Some(*whole),
            }),
            Some(ToUi::Refused(reason)) => return Err(reason.as_str().to_owned()),
            // It is ending.
            _ => None,
        })
    }

    /// Shows the token to whoever listens on the socket, if it is a process of this user.
    async fn greet(&self, id: &SessionId, hello: Hello) -> Option<(Connection, Hello)> {
        let token = fs::read_to_string(self.places.token(id)).ok()?;
        let token = Token::read(&token)?;
        let stream = UnixStream::connect(self.places.socket(id)).await.ok()?;
        let user = fs::metadata(self.places.running()).ok()?.uid();
        if stream.peer_cred().ok()?.uid() != user {
            return None;
        }
        let mut connection = Connection {
            id: id.clone(),
            stream,
            incoming: Incoming::new(MAX_TO_UI),
            left: Vec::new(),
            out: Vec::new(),
        };
        connection.send(&ToSession::Hello { hello, token });
        match connection.receive().await? {
            ToUi::Hello(theirs) => Some((connection, theirs)),
            _ => None,
        }
    }

    /// Starts a session process that lives on without this one: in a process group of its own, so
    /// that no key pressed in the terminal of the UI reaches it, and with no way back to the
    /// terminal.
    #[expect(
        clippy::disallowed_methods,
        reason = "this crate starts the session program and no other"
    )]
    fn spawn(
        &self,
        id: &SessionId,
        workspace: Option<&(PathBuf, bool)>,
    ) -> Result<oneshot::Receiver<Exit>, String> {
        let apart = workspace.is_some_and(|(_, apart)| *apart);
        let workspace = workspace
            .map(|(workspace, _)| std::path::absolute(workspace))
            .transpose()
            .map_err(|error| error.to_string())?;
        let mut child = std::process::Command::new(&self.config.program)
            .arg("serve")
            .arg(id.as_str())
            .args(&workspace)
            .args(apart.then_some("--apart"))
            .env("HOME", &self.config.home)
            .envs(shell::path_for(&self.config.program).map(|path| ("PATH", path)))
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => missing(&self.config.program),
                _ => format!("{}: {error}", self.config.program.display()),
            })?;
        let (exit_in, exit) = oneshot::channel();
        // Waits for as long as the UI lives, so that the process never stays behind as a zombie
        // and never waits for somebody to read its log.
        thread::spawn(move || {
            let mut said = Vec::new();
            if let Some(mut stderr) = child.stderr.take() {
                drop(stderr.by_ref().take(MAX_REASON).read_to_end(&mut said));
                drop(io::copy(&mut stderr, &mut io::sink()));
            }
            let code = child.wait().ok().and_then(|status| status.code());
            let said = String::from_utf8_lossy(&said).trim().to_owned();
            // Nobody asks any more once the UI is attached.
            drop(exit_in.send((code, said)));
        });
        Ok(exit)
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "no event says that another process took a lock or opened a socket"
)]
async fn tick() {
    sleep(TICK).await;
}

impl Connection {
    pub(crate) fn id(&self) -> &SessionId {
        &self.id
    }

    /// The end of a connection that is broken is found by reading it.
    pub(crate) fn send(&mut self, message: &ToSession) {
        self.out.extend(encode(message).unwrap_or_default());
    }

    /// Whether the session process has not read what it was sent before.
    pub(crate) fn is_behind(&self) -> bool {
        self.out.len() > MAX_PROMPT
    }

    /// Writes what is left, for a UI that goes and reads no answer.
    pub(crate) async fn flush(&mut self) {
        drop(timeout(PATIENCE, self.stream.write_all(&self.out)).await);
        self.out.clear();
    }

    /// The next message, or `None` when the connection is closed or what comes is not
    /// understood. A call that is dropped loses nothing.
    pub(crate) async fn receive(&mut self) -> Option<ToUi> {
        loop {
            let mut read = &self.left[..];
            let message = self.incoming.next(&mut read).ok()?;
            let used = self.left.len() - read.len();
            self.left.drain(..used);
            if message.is_some() {
                return message;
            }
            self.left.reserve(READ);
            let (mut read, mut write) = self.stream.split();
            tokio::select! {
                read = read.read_buf(&mut self.left) => if read.ok()? == 0 {
                    return None;
                },
                written = write.write(&self.out), if !self.out.is_empty() => {
                    let written = written.unwrap_or(self.out.len());
                    self.out.drain(..written);
                }
            }
        }
    }

    /// Returns when the session process has closed the connection, or does not.
    pub(crate) async fn closed(&mut self) {
        let closed = async { while self.receive().await.is_some() {} };
        drop(timeout(PATIENCE, closed).await);
    }
}
