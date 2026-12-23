//! Real UIs: `piecrust-client` starts this test program as the session process, in a made-up
//! home and before a fake model.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Child, Command as Program, ExitCode, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use piecrust_client::approval::{self, Answer, Question};
use piecrust_client::{Command, Config, Link, Open, Update, connect};
use piecrust_core::{Item, Session, Text, Turn, step};
use piecrust_protocol::{
    Attached, Hello, Incoming, MAX_TO_UI, PROTOCOL, Places, SessionEntry, SessionId, ToSession,
    ToUi, Token, build, encode,
};
use piecrust_session::World;
use piecrust_testkit::{FakeGitHub, Reply};
use tokio::sync::mpsc::Sender;

use super::fixture::{PATIENCE, Place, Root, Tried, said, same, with_github, world};

/// The first argument of a UI that a test kills.
pub(crate) const UI_PROCESS: &str = "be-a-ui";

/// A made-up home with one workspace, and the world that its session processes get.
pub(crate) struct Home {
    pub(crate) place: Place,
    pub(crate) places: Places,
    pub(crate) config: Config,
}

impl Home {
    /// The test's directory is the home, and `ws` in it the workspace.
    pub(crate) fn new(root: &Root, script: impl IntoIterator<Item = Reply>) -> Tried<Self> {
        let home = Self {
            place: Place::new(root, "", script)?,
            places: Places::new(&root.0),
            config: Config {
                program: std::env::current_exe().map_err(said)?,
                home: root.0.clone(),
            },
        };
        let certificate: String = home.place.model.root().iter().map(hex).collect();
        home.write(
            "world",
            &format!("{} {certificate}", home.place.model.address()),
        )?;
        Ok(home)
    }

    /// For a session process that starts from now on: this node, and this time without any UI.
    pub(crate) fn node(&self, node: &Path) -> Tried {
        self.write("world.node", &node.display().to_string())
    }

    pub(crate) fn unattended(&self, time: Duration) -> Tried {
        self.write("world.unattended", &time.as_millis().to_string())
    }

    /// And this long without an answer to a ping.
    pub(crate) fn silence(&self, time: Duration) -> Tried {
        self.write("world.silence", &time.as_millis().to_string())
    }

    /// And this server is GitHub. The session processes have a token for it.
    pub(crate) fn github(&self, github: &FakeGitHub) -> Tried {
        self.write("world.github", &github.address().to_string())
    }

    fn write(&self, name: &str, text: &str) -> Tried {
        fs::write(self.place.path(name), text).map_err(said)
    }

    pub(crate) fn new_session(&self) -> Open {
        Open::New(self.place.path("ws"))
    }

    pub(crate) fn open(&self, open: Open) -> Tried<Ui> {
        Ui::attached(connect(self.config.clone(), Some(open)))
    }

    /// A session process that is a child of the test, so that the test can wait for its end.
    #[expect(clippy::disallowed_methods, reason = "starts a real session process")]
    pub(crate) fn serve(&self, id: &SessionId, new: bool) -> Tried<Child> {
        Program::new(&self.config.program)
            .args(["serve", id.as_str()])
            .args(new.then(|| self.place.path("ws")))
            .env("HOME", &self.config.home)
            .stdin(Stdio::null())
            .spawn()
            .map_err(said)
    }

    /// Returns when no process runs the session any more.
    pub(crate) fn wait_for_the_end(&self, id: &str) -> Tried {
        let lock = self.places.lock(&id.parse().map_err(said)?);
        let lock = fs::File::open(lock).map_err(said)?;
        lock.lock_shared().map_err(said)
    }
}

fn hex(byte: &u8) -> String {
    format!("{byte:02x}")
}

/// What the program `piecrust-session` does, with the world that the test wrote down.
pub(crate) fn be_the_program(arguments: &[String]) -> Tried<ExitCode> {
    piecrust_boundary::harden().map_err(|refusal| refusal.to_string())?;
    let home = std::env::home_dir().ok_or("no home")?;
    let own = std::env::current_exe().map_err(said)?;
    let read = |name: &str| fs::read_to_string(home.join(name));
    let time = |name: &str, usual| match read(name) {
        Ok(millis) => millis.parse().map(Duration::from_millis).map_err(said),
        Err(_) => Ok(usual),
    };
    let node = read("world.node");
    let unattended = time("world.unattended", piecrust_session::UNATTENDED)?;
    let silence = time("world.silence", piecrust_session::SILENCE)?;
    let github = read("world.github").ok();
    let model = read("world").map_err(said)?;
    let world = move || {
        let (address, root) = model.split_once(' ').ok_or("no world")?;
        let byte = |at| u8::from_str_radix(root.get(at..at + 2)?, 16).ok();
        let mut programs = piecrust_session::programs(own, Vec::new())?;
        if let Ok(node) = node {
            programs.node = node.into();
        }
        let mut outside = world(
            address.parse().map_err(said)?,
            (0..root.len()).step_by(2).filter_map(byte).collect(),
        );
        if let Some(github) = &github {
            outside = with_github(outside, github.parse().map_err(said)?);
        }
        let token = github.map(|_| "github_pat_MARKER".to_owned());
        Ok(World {
            programs,
            environment: piecrust_session::environment()?,
            llm_key: Box::new(|| Ok("sk-ant-MARKER".to_owned().into())),
            git_token: std::sync::Arc::new(move || Ok(token.clone().map(Into::into))),
            outside: outside.into(),
            unattended,
            silence,
        })
    };
    piecrust_session::run(&Places::new(&home), arguments, world)
}

/// A UI that opens a new session, writes the id to stdout, sends a prompt and reads until it is
/// killed, or until it can say that the session has ended.
pub(crate) fn be_a_ui(home: &str, workspace: &str) -> Tried {
    let config = Config {
        program: std::env::current_exe().map_err(said)?,
        home: home.into(),
    };
    let mut ui = Ui::attached(connect(config, Some(Open::New(workspace.into()))))?;
    writeln!(std::io::stdout(), "{}", ui.id).map_err(said)?;
    ui.submit("go on")?;
    ui.until_turn(Turn::Ended)?;
    writeln!(std::io::stdout(), "ended").map_err(said)
}

/// What a real UI holds: the link, and its own copy of the session.
pub(crate) struct Ui {
    pub(crate) id: String,
    pub(crate) session: Session,
    pub(crate) updates: Receiver<Update>,
    pub(crate) commands: Sender<Command>,
}

impl Ui {
    pub(crate) fn attached(link: Link) -> Tried<Self> {
        let Link { updates, commands } = link;
        let mut ui = Self {
            id: String::new(),
            session: Session::default(),
            updates,
            commands,
        };
        match ui.next()? {
            Update::Attached { .. } => Ok(ui),
            other => Err(format!("not attached: {other:?}")),
        }
    }

    /// The next update. What changes the session is applied to the copy.
    pub(crate) fn next(&mut self) -> Tried<Update> {
        let update = self.updates.recv_timeout(PATIENCE).map_err(said)?;
        match &update {
            Update::Attached { id, session, .. } => {
                self.id.clone_from(id);
                self.session = (**session).clone();
            }
            Update::Event(event) => drop(step(&mut self.session, event.clone())),
            _ => {}
        }
        Ok(update)
    }

    /// Reads until the copy is like this.
    pub(crate) fn until(&mut self, holds: impl Fn(&Session) -> bool) -> Tried {
        while !holds(&self.session) {
            self.next()
                .map_err(|error| format!("{error}: {:#?}", self.session))?;
        }
        Ok(())
    }

    pub(crate) fn until_turn(&mut self, turn: Turn) -> Tried {
        self.until(|session| session.turn() == turn)
    }

    pub(crate) fn send(&self, command: Command) -> Tried {
        self.commands.try_send(command).map_err(said)
    }

    /// Sends a prompt and returns when the session has taken it.
    pub(crate) fn submit(&mut self, text: &str) -> Tried {
        self.send(Command::Submit(text.to_owned()))?;
        self.until(|session| session.turn() != Turn::Idle)
    }

    /// One prompt and everything that follows from it.
    pub(crate) fn turn(&mut self) -> Tried {
        self.submit("go on")?;
        self.until_turn(Turn::Idle)
    }

    /// Ends the session and returns when its process has said so.
    pub(crate) fn end(&mut self) -> Tried {
        self.send(Command::End)?;
        self.until_turn(Turn::Ended)
    }
}

impl Ui {
    /// The next event about an approval. What else comes is applied to the copy.
    pub(crate) fn approval(&mut self) -> Tried<approval::Event> {
        loop {
            if let Update::Approval(event) = self.next()? {
                return Ok(event);
            }
        }
    }

    pub(crate) fn asked(&mut self) -> Tried<Question> {
        match self.approval()? {
            approval::Event::Asked(question) => Ok(question),
            other => Err(format!("no question but {other:?}")),
        }
    }

    pub(crate) fn answer(&self, question: &Question, answer: Answer) -> Tried {
        self.send(Command::Answer {
            id: question.id.clone(),
            unknown: question.unknown,
            answer,
        })
    }

    /// Returns when the list says that this many requests of the session wait.
    pub(crate) fn until_listed(&mut self, id: &str, waiting: u32) -> Tried {
        let until = Instant::now() + PATIENCE;
        loop {
            let entries = list(self)?;
            let entry = entries.iter().find(|entry| entry.id.as_str() == id);
            match entry.map(|entry| entry.approvals) {
                Some(listed) if listed == waiting => return Ok(()),
                _ if Instant::now() < until => {}
                listed => return Err(format!("not {waiting} but {listed:?}")),
            }
        }
    }
}

/// What the transcript says, without the tools.
pub(crate) fn words(session: &Session) -> Vec<String> {
    let words = |item: &Item| match item {
        Item::User(text) => Some(format!("> {}", text.as_str())),
        Item::Answer(text, _) => Some(text.as_str().to_owned()),
        Item::Problem(text) => Some(format!("! {}", text.as_str())),
        Item::Announcement(text) => Some(format!("PieCrust: {}", text.as_str())),
        _ => None,
    };
    let items = session.transcript().iter();
    items.filter_map(|(_, item)| words(item)).collect()
}

/// The sentences that a link brings until it ends.
pub(crate) fn told(config: Config, open: Open) -> Tried<Vec<String>> {
    let link = connect(config, Some(open));
    let mut told = Vec::new();
    loop {
        match link.updates.recv_timeout(PATIENCE) {
            Ok(Update::Problem(sentence)) => told.push(sentence.as_str().to_owned()),
            Ok(other) => return Err(format!("not a problem: {other:?}")),
            Err(RecvTimeoutError::Disconnected) => return Ok(told),
            Err(RecvTimeoutError::Timeout) => return Err(format!("no end after {told:?}")),
        }
    }
}

/// A UI that is not ours, byte by byte.
pub(crate) struct Raw {
    pub(crate) stream: UnixStream,
    incoming: Incoming<ToUi>,
    left: Vec<u8>,
}

impl Raw {
    pub(crate) fn connect(home: &Home, id: &str) -> Tried<Self> {
        let socket = home.places.socket(&id.parse().map_err(said)?);
        Self::new(UnixStream::connect(socket).map_err(said)?)
    }

    /// Shows the token and reads the whole session.
    pub(crate) fn attach(home: &Home, id: &str) -> Tried<Self> {
        let (hello, token) = hello(home, id)?;
        let mut raw = Self::connect(home, id)?;
        raw.send(&ToSession::Hello { hello, token })?;
        match (raw.receive()?, raw.receive()?) {
            (Some(ToUi::Hello(_)), Some(ToUi::Attached(_))) => Ok(raw),
            other => Err(format!("not attached: {other:?}")),
        }
    }

    pub(crate) fn new(stream: UnixStream) -> Tried<Self> {
        stream.set_read_timeout(Some(PATIENCE)).map_err(said)?;
        Ok(Self {
            stream,
            incoming: Incoming::new(MAX_TO_UI),
            left: Vec::new(),
        })
    }

    pub(crate) fn send(&mut self, message: &ToSession) -> Tried {
        let bytes = encode(message).map_err(said)?;
        self.stream.write_all(&bytes).map_err(said)
    }

    /// The next message. `None` when the session process has closed the connection.
    pub(crate) fn receive(&mut self) -> Tried<Option<ToUi>> {
        loop {
            let mut read = &self.left[..];
            let message = self.incoming.next(&mut read).map_err(said)?;
            self.left = read.to_vec();
            if message.is_some() {
                return Ok(message);
            }
            let mut buffer = [0; 1 << 14];
            match self.stream.read(&mut buffer).map_err(said)? {
                0 => return Ok(None),
                read => self.left.extend(buffer.iter().take(read)),
            }
        }
    }
}

/// The test in the place of a session process: it holds the lock, and a token lies beside its
/// socket.
pub(crate) struct Played {
    id: SessionId,
    listener: UnixListener,
    hello: Hello,
    token: Token,
    _lock: fs::File,
}

impl Played {
    pub(crate) fn new(home: &Home, id: SessionId) -> Tried<Self> {
        let (lock, token) = (home.places.lock(&id), home.places.token(&id));
        for file in [&lock, &token] {
            fs::create_dir_all(file.parent().ok_or("no parent")?).map_err(said)?;
        }
        let lock = fs::File::create(lock).map_err(said)?;
        lock.lock().map_err(said)?;
        fs::write(token, Token::new([7; 32]).as_str()).map_err(said)?;
        let listener = UnixListener::bind(home.places.socket(&id)).map_err(said)?;
        let (hello, token) = hello(home, id.as_str())?;
        Ok(Self {
            id,
            listener,
            hello,
            token,
            _lock: lock,
        })
    }

    /// The next connection of a UI, which has shown the token and waits.
    pub(crate) fn accept(&self) -> Tried<Client> {
        self.accept_as(self.hello.clone())
    }

    /// The same, for a process that says this of itself.
    pub(crate) fn accept_as(&self, own: Hello) -> Tried<Client> {
        let (stream, _) = self.listener.accept().map_err(said)?;
        stream.set_read_timeout(Some(PATIENCE)).map_err(said)?;
        let mut client = Client(stream);
        client.expect(&ToSession::Hello {
            hello: self.hello.clone(),
            token: self.token.clone(),
        })?;
        client.send(&ToUi::Hello(own))?;
        Ok(client)
    }

    /// Ends in order. One that is only dropped was killed.
    pub(crate) fn end(self, home: &Home) -> Tried {
        fs::remove_file(home.places.socket(&self.id)).map_err(said)?;
        fs::remove_file(home.places.token(&self.id)).map_err(said)
    }

    pub(crate) fn whole(&self, next: u64, session: Session) -> ToUi {
        ToUi::Attached(Box::new(Attached {
            id: self.id.clone(),
            workspace: Text::new("ws"),
            next,
            session,
        }))
    }
}

/// A UI, as the session process that the test plays sees it.
pub(crate) struct Client(UnixStream);

impl Client {
    pub(crate) fn send(&mut self, message: &ToUi) -> Tried {
        self.0
            .write_all(&encode(message).map_err(said)?)
            .map_err(said)
    }

    /// Fails unless this is the next message.
    pub(crate) fn expect(&mut self, message: &ToSession) -> Tried {
        let expected = encode(message).map_err(said)?;
        let mut came = vec![0; expected.len()];
        self.0.read_exact(&mut came).map_err(said)?;
        let came = String::from_utf8_lossy(&came).into_owned();
        same(
            "message",
            came,
            String::from_utf8_lossy(&expected).into_owned(),
        )
    }
}

/// The hello that the session process of this home expects, with the token that lies there.
pub(crate) fn hello(home: &Home, id: &str) -> Tried<(Hello, Token)> {
    let token = home.places.token(&id.parse().map_err(said)?);
    let token = fs::read_to_string(token).map_err(said)?;
    let program = fs::read(&home.config.program).map_err(said)?;
    let hello = Hello {
        protocol: PROTOCOL,
        build: build(&program),
    };
    Ok((hello, Token::read(&token).ok_or("half a token")?))
}

pub(crate) fn list(ui: &mut Ui) -> Tried<Vec<SessionEntry>> {
    ui.send(Command::ListSessions)?;
    loop {
        if let Update::Sessions(entries) = ui.next()? {
            return Ok(entries);
        }
    }
}
