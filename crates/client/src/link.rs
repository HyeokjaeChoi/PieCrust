//! One UI's side of the conversation, on a thread of its own.

use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::mpsc::SyncSender;
use std::thread;

use piecrust_core::{Event, Text};
use piecrust_protocol::approval::{self, RequestId};
use piecrust_protocol::attach::written;
use piecrust_protocol::browser::{Input, Mouse, ToBrowser};
use piecrust_protocol::doctor::{Check, Health};
use piecrust_protocol::{
    Ask, Attached, Found, Kept, KeptAnswer, MAX_PROMPT, SessionEntry, SessionId, ToSession, ToUi,
};
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;

use crate::attach::Folders;
use crate::reach::{Connection, Reach, Reached};
use crate::{Command, Config, NOT_LISTED, Open, Update, parts};

/// Bytes of the list of sessions, or of what a search found. An entry has some hundred.
const MAX_ANSWER: u64 = 16 << 20;
/// Answers of the program that wait for the link.
const KEPT_WAITING: usize = 16;

/// The UI has gone, so there is nobody to work for.
struct Gone;

pub(crate) fn start(
    config: Config,
    open: Option<Open>,
    mut commands: mpsc::Receiver<Command>,
    updates: SyncSender<Update>,
) {
    thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let (answers_in, answers) = mpsc::channel(KEPT_WAITING);
        let mut link = Link {
            updates,
            answers_in,
            answers,
            reach: Reach::new(config),
            seat: None,
            last: None,
            stale: 0,
        };
        match runtime {
            Ok(runtime) => runtime.block_on(async {
                // Either the UI is gone, or it has been told why the link ends.
                drop(link.run(open, &mut commands).await);
                if let Some(seat) = &mut link.seat {
                    seat.connection.flush().await;
                }
                // From here on a command goes back to the UI when it sends it.
                commands.close();
                let mut left = Vec::new();
                while let Some(command) = commands.recv().await {
                    if let Command::Submit(text) | Command::Steer(text) = command {
                        left.push(text);
                    }
                }
                drop(link.give_back(left));
            }),
            Err(error) => drop(link.problem(&error.to_string())),
        }
    });
}

/// The session that the UI shows.
struct Seat {
    connection: Connection,
    /// The number of the event that must come next. `None` in a process of another build.
    next: Option<u64>,
    /// Prompts that were sent and have not come back in any form.
    sent: Vec<String>,
    /// An abort or an end that was sent and has not come back.
    asked: Option<ToSession>,
    /// The question that came over this connection and waits.
    question: Option<RequestId>,
    /// What was asked for and has not come.
    asks: Vec<Ask>,
    /// The end of the session was shown.
    over: bool,
}

struct Link {
    updates: SyncSender<Update>,
    /// What the program says when it is started for one thing: [`Update::Kept`] and
    /// [`Update::Diagnosis`].
    answers_in: mpsc::Sender<Update>,
    answers: mpsc::Receiver<Update>,
    reach: Reach,
    seat: Option<Seat>,
    /// The session of the last seat, which may have ended.
    last: Option<SessionId>,
    /// The commands that are next to come and were sent before the link was made anew, or while it
    /// was. The UI had not seen any question of the new connection then.
    stale: usize,
}

impl Link {
    async fn run(
        &mut self,
        open: Option<Open>,
        commands: &mut mpsc::Receiver<Command>,
    ) -> Result<(), Gone> {
        if let Some(open) = open {
            self.open(open).await?;
            if self.seat.is_none() {
                return Ok(());
            }
        }
        loop {
            let message = async {
                match &mut self.seat {
                    Some(seat) => seat.connection.receive().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                command = commands.recv() => {
                    let command = command.ok_or(Gone)?;
                    let moves = matches!(command, Command::Open(_) | Command::Restart);
                    self.command(command).await?;
                    if moves {
                        self.stale = commands.len();
                    }
                }
                Some(answer) = self.answers.recv() => self.tell(answer)?,
                message = message => {
                    let kept = match message {
                        Some(message) => self.message(message)?,
                        None => false,
                    };
                    if !kept {
                        if !self.lost().await? {
                            return Ok(());
                        }
                        self.stale = commands.len();
                    }
                }
            }
        }
    }

    /// Blocks while the UI is behind. Then the session process waits too, up to its limit.
    fn tell(&self, update: Update) -> Result<(), Gone> {
        self.updates.send(update).map_err(|_| Gone)
    }

    fn problem(&self, sentence: &str) -> Result<(), Gone> {
        self.tell(Update::Problem(Text::new(sentence)))
    }

    async fn command(&mut self, command: Command) -> Result<(), Gone> {
        let stale = self.stale > 0;
        self.stale = self.stale.saturating_sub(1);
        match command {
            Command::Submit(text) | Command::Steer(text) | Command::Attach { text, .. }
                if text.len() > MAX_PROMPT =>
            {
                self.tell(Update::Returned(text))?;
                let limit = MAX_PROMPT >> 10;
                self.problem(&format!("한 번에 {limit}KiB까지만 보낼 수 있습니다"))
            }
            command @ (Command::Submit(_) | Command::Steer(_) | Command::Attach { .. }) => {
                let (text, message) = match command {
                    Command::Submit(text) => (text.clone(), ToSession::Submit(text)),
                    Command::Steer(text) => (text.clone(), ToSession::Steer(text)),
                    Command::Attach {
                        text,
                        steers,
                        files,
                    } => {
                        let message = ToSession::Attach {
                            text: text.clone(),
                            steers,
                            files,
                        };
                        (text, message)
                    }
                    _ => return Ok(()),
                };
                let takes = |seat: &&mut Seat| seat.next.is_some() && !seat.connection.is_behind();
                let Some(seat) = self.seat.as_mut().filter(takes) else {
                    return self.tell(Update::Returned(text));
                };
                seat.sent.push(text);
                seat.connection.send(&message);
                Ok(())
            }
            Command::Reply { id, answer } => {
                if let Some(seat) = &mut self.seat {
                    seat.connection.send(&ToSession::Reply { id, answer });
                }
                Ok(())
            }
            Command::Shell(command) => {
                if command.len() > MAX_PROMPT {
                    self.tell(Update::Returned(format!("!{command}")))?;
                    let limit = MAX_PROMPT >> 10;
                    return self.problem(&format!("한 번에 {limit}KiB까지만 보낼 수 있습니다"));
                }
                self.ask(ToSession::Shell(command));
                Ok(())
            }
            Command::Browser(order) => {
                // Where the pointer was is of no use to a session process that is behind.
                let moves = matches!(
                    order,
                    ToBrowser::Input(Input::Mouse {
                        does: Mouse::Moves,
                        ..
                    })
                );
                if let Some(seat) = &mut self.seat
                    && !(moves && seat.connection.is_behind())
                {
                    seat.connection.send(&ToSession::Browser(order));
                }
                Ok(())
            }
            Command::Unqueue => {
                if let Some(seat) = &mut self.seat {
                    seat.connection.send(&ToSession::Unqueue);
                }
                Ok(())
            }
            Command::Abort(run) => {
                self.ask(ToSession::Abort(run));
                Ok(())
            }
            Command::Order(order) => {
                if let Some(seat) = &mut self.seat {
                    seat.connection.send(&ToSession::Order(order));
                }
                Ok(())
            }
            Command::Ask(ask) => {
                let Some(seat) = &mut self.seat else {
                    return self.not_found(vec![ask]);
                };
                seat.connection.send(&ToSession::Ask(ask.clone()));
                if !seat.asks.contains(&ask) {
                    seat.asks.push(ask);
                }
                Ok(())
            }
            Command::Answer {
                id,
                unknown,
                answer,
            } => {
                let asks = |seat: &&mut Seat| !stale && seat.question.as_ref() == Some(&id);
                if let Some(seat) = self.seat.as_mut().filter(asks) {
                    seat.connection.send(&ToSession::Answer {
                        id,
                        unknown,
                        answer,
                    });
                }
                Ok(())
            }
            Command::End => {
                self.ask(ToSession::End);
                // The other build shows no end of its own.
                match self.seat.take_if(|seat| seat.next.is_none()) {
                    Some(mut seat) => {
                        seat.connection.closed().await;
                        self.problem("세션을 끝냈습니다")
                    }
                    None => Ok(()),
                }
            }
            Command::Restart => {
                self.ask(ToSession::End);
                if let Some(mut seat) = self.seat.take() {
                    seat.connection.closed().await;
                    self.give_back(seat.sent)?;
                }
                match &self.last {
                    Some(id) => self.open(Open::Existing(id.to_string())).await,
                    None => Ok(()),
                }
            }
            Command::ListSessions => match list(self.reach.config()).await {
                Ok(entries) => self.tell(Update::Sessions(entries)),
                Err(problem) => self.problem(&problem),
            },
            Command::Kept(kept) => {
                let (config, answers) = (self.reach.config().clone(), self.answers_in.clone());
                // Not a task of this runtime, which would wait for it at the end of the link.
                thread::spawn(move || {
                    let answer = do_with_kept(&config, &kept);
                    let answer = answer.unwrap_or_else(|error| {
                        let why = format!("세션 파일을 다루지 못했습니다: {error}");
                        KeptAnswer::Refused(Text::new(&why))
                    });
                    drop(answers.blocking_send(Update::Kept(kept, answer)));
                });
                Ok(())
            }
            Command::Diagnose(folder) => {
                let (config, answers) = (self.reach.config().clone(), self.answers_in.clone());
                thread::spawn(move || {
                    let checks = diagnose(&config, folder.as_ref());
                    drop(answers.blocking_send(Update::Diagnosis(checks)));
                });
                Ok(())
            }
            Command::OpenParts(ids) => {
                self.aside(async move |reach, answers| {
                    for id in ids {
                        let opened = reach.open(Open::Existing(id.to_string())).await;
                        // Dropping the connection leaves the session.
                        let opened = opened.map(drop).map_err(|why| Text::new(&why));
                        drop(answers.send(Update::PartOpened(id, opened)).await);
                    }
                });
                Ok(())
            }
            Command::EndParts(lead) => {
                self.aside(async move |reach, answers| {
                    let listed = async |reach: &Reach| {
                        let entries = list(reach.config()).await;
                        entries.map_err(|problem| Update::Problem(Text::new(&problem)))
                    };
                    let entries = match listed(&reach).await {
                        Ok(entries) => entries,
                        Err(problem) => return drop(answers.send(problem).await),
                    };
                    // All are told first, so that none waits for another to end.
                    let mut ending = Vec::new();
                    for entry in parts::running(&entries, &lead) {
                        if let Some(mut reached) = reach.again(&entry.id).await {
                            reached.connection.send(&ToSession::End);
                            reached.connection.flush().await;
                            ending.push(reached.connection);
                        }
                    }
                    for mut connection in ending {
                        connection.closed().await;
                        reach.until_ended(connection.id()).await;
                    }
                    let now = listed(&reach).await;
                    drop(
                        answers
                            .send(now.map_or_else(|it| it, Update::Sessions))
                            .await,
                    );
                });
                Ok(())
            }
            Command::Open(open) => self.open(open).await,
        }
    }

    /// Does this on a thread of its own, while the link goes on. Not a task of this runtime, which
    /// would wait for it at the end of the link.
    fn aside<F: Future<Output = ()>>(
        &self,
        work: impl FnOnce(Reach, mpsc::Sender<Update>) -> F + Send + 'static,
    ) {
        let (config, answers) = (self.reach.config().clone(), self.answers_in.clone());
        thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match runtime {
                Ok(runtime) => runtime.block_on(work(Reach::new(config), answers)),
                Err(error) => {
                    let problem = Update::Problem(Text::new(&error.to_string()));
                    drop(answers.blocking_send(problem));
                }
            }
        });
    }

    fn ask(&mut self, message: ToSession) {
        if let Some(seat) = &mut self.seat {
            seat.connection.send(&message);
            seat.asked = Some(message);
        }
    }

    /// Shows this session, or says why not and leaves everything as it is.
    async fn open(&mut self, open: Open) -> Result<(), Gone> {
        let mut nothing_to_continue = false;
        let open = match open {
            Open::Last(folder) => match list(self.reach.config()).await {
                Ok(entries) => match crate::last_in(&entries, &folder) {
                    Some(entry) => Open::Existing(entry.id.to_string()),
                    None => {
                        nothing_to_continue = true;
                        Open::New(folder)
                    }
                },
                Err(problem) => return self.problem(&problem),
            },
            open => open,
        };
        match self.reach.open(open).await {
            Ok(reached) => self.sit(reached).await?,
            Err(problem) => return self.problem(&problem),
        }
        if nothing_to_continue {
            self.problem("이 폴더에는 이어서 할 세션이 없어 새로 시작합니다")?;
        }
        Ok(())
    }

    async fn sit(&mut self, reached: Reached) -> Result<(), Gone> {
        let Reached { connection, whole } = reached;
        if let Some(mut before) = self.seat.take() {
            // An abort may be among it.
            before.connection.flush().await;
            self.give_back(before.sent)?;
        }
        self.last = Some(connection.id().clone());
        let next = whole.as_ref().map(|whole| whole.next);
        self.seat = Some(Seat::new(connection, next));
        self.tell(match whole {
            None => Update::OtherBuild,
            Some(Attached {
                id,
                workspace,
                session,
                ..
            }) => Update::Attached {
                // Without the file the name for the screen is all there is. For most folders it is
                // the same, and for the others `pick` says that it cannot find the folder.
                folder: self.reach.folder(&id).unwrap_or_else(|| {
                    Folders::new(&self.reach.config().home, workspace.as_str().into(), None)
                }),
                id: id.to_string(),
                workspace,
                session: Box::new(session),
            },
        })
    }

    /// False if the connection has to be made anew.
    fn message(&mut self, message: ToUi) -> Result<bool, Gone> {
        let Some(seat) = &mut self.seat else {
            return Ok(true);
        };
        match message {
            ToUi::Events { first, events } => {
                if seat.next != Some(first) {
                    return Ok(false);
                }
                seat.next = Some(first + events.len() as u64);
                for event in &events {
                    match event {
                        // With files, the list of them follows what was sent.
                        Event::Submit(text) | Event::Steer(text) => seat.answered(written(text)),
                        Event::Abort if matches!(seat.asked, Some(ToSession::Abort(_))) => {
                            seat.asked = None;
                        }
                        Event::HarnessExited => seat.over = true,
                        _ => {}
                    }
                }
                for event in events {
                    self.tell(Update::Event(event))?;
                }
                Ok(true)
            }
            ToUi::Returned(text) => {
                seat.answered(&text);
                self.tell(Update::Returned(text))?;
                Ok(true)
            }
            ToUi::Approval(event) => {
                match &event {
                    approval::Event::Asked(question) => {
                        seat.question = Some(question.id.clone());
                    }
                    approval::Event::Approved(id) | approval::Event::Ended { id, .. }
                        if seat.question.as_ref() == Some(id) =>
                    {
                        seat.question = None;
                    }
                    _ => {}
                }
                self.tell(Update::Approval(event))?;
                Ok(true)
            }
            ToUi::Found { ask, found } => {
                seat.asks.retain(|other| *other != ask);
                self.tell(Update::Found(ask, found))?;
                Ok(true)
            }
            ToUi::Servers(servers) => {
                self.tell(Update::Servers(servers))?;
                Ok(true)
            }
            ToUi::Browser(browser) => {
                self.tell(Update::Browser(browser))?;
                Ok(true)
            }
            ToUi::Picture(picture) => {
                self.tell(Update::Picture(picture))?;
                Ok(true)
            }
            ToUi::Copied(text) => {
                self.tell(Update::Copied(text))?;
                Ok(true)
            }
            ToUi::Taken(taken) => {
                self.tell(Update::Taken(taken))?;
                Ok(true)
            }
            // Without the UI: whether its user does anything makes no difference.
            ToUi::Ping => {
                seat.connection.send(&ToSession::Pong);
                Ok(true)
            }
            ToUi::Hello(_) | ToUi::Attached(_) | ToUi::Refused(_) => Ok(false),
        }
    }

    /// The connection is closed or broken. False if the link ends with it.
    async fn lost(&mut self) -> Result<bool, Gone> {
        let Some(seat) = self.seat.take() else {
            return Ok(true);
        };
        self.give_back(seat.sent)?;
        self.not_found(seat.asks)?;
        if seat.over {
            return Ok(true);
        }
        // The process lives if it has only cut this UI, which did not read or answer for a while.
        let id = seat.connection.id().clone();
        drop(seat.connection);
        if let Some(reached) = self.reach.again(&id).await {
            let run = reached.whole.as_ref().map(|whole| whole.session.run());
            if seat.next.is_none() && reached.whole.is_none() {
                // A process of another build closes what says nothing. The UI knows of it already.
                self.seat = Some(Seat::new(reached.connection, None));
                return Ok(true);
            }
            self.sit(reached).await?;
            // An abort whose run is over would hit the next one.
            let stands = |asked: &ToSession| match asked {
                ToSession::Abort(meant) => Some(*meant) == run,
                _ => true,
            };
            if let Some(asked) = seat.asked.filter(stands) {
                self.ask(asked);
            }
            return Ok(true);
        }
        // It may have ended while this UI was cut, by itself or by the word of another UI. Only the
        // user starts it again: that may ask for the key. A process of another build has shown
        // nothing that could end on the screen.
        let ended = seat.next.is_some() && self.reach.ended_in_order(&id);
        if ended || seat.asked == Some(ToSession::End) {
            self.tell(Update::Approval(approval::Event::Over))?;
            self.tell(Update::Event(Event::HarnessExited))?;
            return Ok(true);
        }
        self.problem("세션 프로세스가 끝났습니다. 세션을 다시 열면 이어집니다")?;
        Ok(false)
    }

    /// So that nothing on the screen waits for ever.
    fn not_found(&self, asks: Vec<Ask>) -> Result<(), Gone> {
        for ask in asks {
            let why = "세션이 끝나서 읽을 수 없습니다. 세션을 다시 열면 볼 수 있습니다";
            let found = Found::failed(&ask, Text::new(why));
            self.tell(Update::Found(ask, found))?;
        }
        Ok(())
    }

    /// Nobody can tell whether the session process has read these. The user can, on the screen.
    fn give_back(&self, sent: Vec<String>) -> Result<(), Gone> {
        for text in sent {
            self.tell(Update::Returned(text))?;
        }
        Ok(())
    }
}

impl Seat {
    fn new(connection: Connection, next: Option<u64>) -> Self {
        Self {
            connection,
            next,
            sent: Vec::new(),
            asked: None,
            question: None,
            asks: Vec::new(),
            over: false,
        }
    }

    /// Another UI may have sent the same text. Then one of the two is settled, whichever it is.
    fn answered(&mut self, text: &str) {
        if let Some(at) = self.sent.iter().position(|sent| sent == text) {
            self.sent.remove(at);
        }
    }
}

/// Asks the program for the list. Only it knows what is kept of a session.
async fn list(config: &Config) -> Result<Vec<SessionEntry>, String> {
    let config = config.clone();
    let listing = spawn_blocking(move || ask_program(&config, "--list", b""));
    let json = listing.await.map_err(|error| error.to_string())?;
    let entries = json.and_then(|json| Ok(serde_json::from_slice(&json)?));
    entries.map_err(|error| format!("{NOT_LISTED}: {error}"))
}

fn do_with_kept(config: &Config, kept: &Kept) -> io::Result<KeptAnswer> {
    let answer = ask_program(config, "--kept", &serde_json::to_vec(kept)?)?;
    Ok(serde_json::from_slice(&answer)?)
}

/// What the program finds wrong with this machine, for a session in `folder`. It runs for some
/// seconds.
pub fn diagnose(config: &Config, folder: &Path) -> Vec<Check> {
    let folder = folder.as_os_str().as_encoded_bytes();
    let checks =
        ask_program(config, "--doctor", folder).and_then(|json| Ok(serde_json::from_slice(&json)?));
    checks.unwrap_or_else(|error| {
        vec![Check {
            name: Text::new("진단"),
            health: Health::Fail,
            said: Text::new(&format!("진단을 실행하지 못했습니다: {error}")),
            fix: None,
        }]
    })
}

/// What the program writes when it is started with this argument and reads this.
#[expect(
    clippy::disallowed_methods,
    reason = "this crate starts the session program and no other"
)]
fn ask_program(config: &Config, what: &str, told: &[u8]) -> io::Result<Vec<u8>> {
    let mut child = std::process::Command::new(&config.program)
        .arg(what)
        .env("HOME", &config.home)
        .envs(crate::shell::path_for(&config.program).map(|path| ("PATH", path)))
        // The Ctrl+C of a terminal is for the UI, and must not cut a deletion short.
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let written = child.stdin.take().map(|mut stdin| stdin.write_all(told));
    let mut answer = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        stdout.take(MAX_ANSWER).read_to_end(&mut answer)?;
    }
    child.wait()?;
    // One that has not read everything has not answered either.
    written.transpose()?;
    Ok(answer)
}
