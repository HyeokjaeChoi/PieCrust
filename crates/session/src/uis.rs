//! The UIs of a served session: who is attached, what each is sent, and how long the session goes
//! on without any. It also keeps what the next process of the session needs.
//!
//! The loop in `lib.rs` is the only caller, and nothing here makes it wait. A UI has a task and a
//! bounded queue of its own. When the queue is full the UI is cut, and may attach again. So is one
//! that does not answer a ping: it is stopped or hangs, and nobody watches the session with it.

use std::collections::HashMap;
use std::future::pending;
use std::io;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use piecrust_boundary::Choice;
use piecrust_boundary::index::{About, Held};
use piecrust_core::status::Order;
use piecrust_core::{Event, Session, Text, Turn};
use piecrust_protocol::approval;
use piecrust_protocol::attach;
use piecrust_protocol::{
    Ask, Attached, Found, Incoming, MAX_PROMPT, MAX_TO_SESSION, SessionId, ToSession, ToUi, encode,
};
use tokio::io::AsyncWriteExt;
use tokio::net::UnixStream;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::{AbortHandle, Id, JoinHandle, JoinSet, spawn_blocking};
use tokio::time::{Instant, interval_at, timeout};

use crate::Handle;
use crate::door::{Arrival, Door, receive};

/// How long an idle session waits for a UI that is about to come.
const COMING_UI: Duration = Duration::from_secs(30);
/// UIs at once, and as many of another build.
const MAX_UIS: usize = 8;
/// Messages and bytes that wait for a UI. One message always may, however long it is.
const MAX_WAITING: usize = 1024;
/// Of these, the last are for what the UIs are told while the session ends: that some of it may
/// have survived, why it ended, and the end.
const FOR_THE_END: usize = 8;
const MAX_WAITING_BYTES: usize = 32 << 20;
/// How long the UIs get to read the end of the session.
const LAST_WORDS: Duration = Duration::from_secs(2);
/// Questions of one UI that are looked into at once.
const MAX_ASKS: usize = 8;
/// Characters of the first prompt that the list of sessions shows.
pub(crate) const SHOWN_PROMPT: usize = 200;

/// One attached UI.
struct Ui {
    queue: mpsc::Sender<Arc<[u8]>>,
    /// Bytes in `queue`.
    waiting: Arc<AtomicUsize>,
    task: AbortHandle,
}

pub(crate) struct Served {
    /// Goes before `held`: only who holds the lock may take the token away.
    door: Door,
    id: SessionId,
    about: About,
    /// Something happened that the kept view does not have.
    unsaved: bool,
    /// Whether the kept view has a prompt of which nobody knows yet whether pi took it.
    unsure: bool,
    /// Sends the text of a part. Until the session has it, it is not idle.
    task: Option<JoinHandle<()>>,
    /// Writes the view. There is one at a time.
    saving: Option<JoinHandle<io::Result<()>>>,
    /// For the tasks of the UIs. It also keeps the loop from ending for lack of handles.
    handle: Handle,
    uis: Vec<Ui>,
    /// The tasks of `uis`. A UI that has left is found here, with true if it was cut. Its
    /// connection closes when it is taken out: whoever sees that finds its place free.
    tasks: JoinSet<(bool, UnixStream)>,
    /// Other builds, which can only end the session. Their connections close in the same way.
    others: JoinSet<UnixStream>,
    /// How many requests wait for the user, for the list of sessions.
    waiting: watch::Receiver<usize>,
    /// The number of the next event.
    next: u64,
    /// When the last UI left, or when the session began.
    alone_since: Instant,
    /// Nobody has come yet, not even the UI that started this process.
    awaited: bool,
    /// A UI was cut, and may come back late. Nobody can tell which of those that come it is, so
    /// this stays.
    cut: bool,
    /// How long a run goes on without any UI.
    unattended: Duration,
    /// How long a UI may leave a ping without an answer.
    silence: Duration,
    /// Nobody comes in any more, and the last events are on their way.
    ending: bool,
    held: Arc<Held>,
}

impl Served {
    pub(crate) fn new(
        id: SessionId,
        about: About,
        held: Arc<Held>,
        door: Door,
        unattended: Duration,
        silence: Duration,
        handle: Handle,
    ) -> Self {
        Self {
            door,
            id,
            about,
            unsaved: false,
            unsure: false,
            task: None,
            saving: None,
            waiting: handle.approvals().waiting(),
            handle,
            uis: Vec::new(),
            tasks: JoinSet::new(),
            others: JoinSet::new(),
            next: 0,
            alone_since: Instant::now(),
            awaited: true,
            cut: false,
            unattended,
            silence,
            ending: false,
            held,
        }
    }

    /// Sends this as the first message, as a UI would.
    pub(crate) fn begin_with(&mut self, task: String) {
        let handle = self.handle.clone();
        // It comes back only from a session that ends.
        let send = async move { drop(handle.submit(task).await) };
        self.task = Some(tokio::spawn(send));
    }

    /// Waits until a UI came or left or another number of requests waits, and does what follows
    /// from it. It may be dropped anywhere.
    pub(crate) async fn change(&mut self, session: &watch::Sender<Session>) {
        tokio::select! {
            Some(arrival) = self.door.arrivals.recv() => self.welcome(arrival, session),
            Some(left) = self.tasks.join_next() => {
                self.uis.retain(|ui| !ui.task.is_finished());
                self.alone_since = Instant::now();
                self.cut |= left.is_ok_and(|(cut, _)| cut);
            }
            Ok(()) = self.waiting.changed() => {
                let waiting = *self.waiting.borrow_and_update();
                self.about.approvals = u32::try_from(waiting).unwrap_or(u32::MAX);
                drop(self.held.write_about(&self.about));
            }
            Some(_) = self.others.join_next() => {}
            () = async {
                match &mut self.task {
                    Some(task) => drop(task.await),
                    None => pending().await,
                }
            } => self.task = None,
            () = async {
                match &mut self.saving {
                    Some(save) => drop(save.await),
                    None => pending().await,
                }
            } => {
                self.saving = None;
                self.keep_view(&session.borrow());
            }
            // The door is closed and nobody is left.
            else => pending().await,
        }
    }

    fn welcome(&mut self, arrival: Arrival, session: &watch::Sender<Session>) {
        let Arrival {
            mut stream,
            same_build,
        } = arrival;
        if !same_build {
            if self.others.len() < MAX_UIS {
                let (handle, silence) = (self.handle.clone(), self.silence);
                let task = async move {
                    only_end(&mut stream, handle, silence).await;
                    stream
                };
                self.others.spawn_on(task, &self.door.sockets);
            }
            return;
        }
        if self.uis.len() >= MAX_UIS {
            let full = format!("이 세션에는 화면을 {MAX_UIS}개까지만 붙일 수 있습니다");
            let task = async move {
                refuse(&mut stream, &full).await;
                stream
            };
            self.others.spawn_on(task, &self.door.sockets);
            return;
        }
        // The state and the number belong together: nothing happens between the two lines.
        let whole = Attached {
            id: self.id.clone(),
            workspace: Text::new(&self.about.workspace.to_string_lossy()),
            next: self.next,
            session: session.borrow().clone(),
        };
        let (queue, queued) = mpsc::channel(MAX_WAITING);
        let waiting = Arc::new(AtomicUsize::new(0));
        let (handle, silence) = (self.handle.clone(), self.silence);
        let sent = Arc::clone(&waiting);
        let task = async move {
            let cut = converse(&mut stream, handle, whole, queued, sent, silence).await;
            (cut, stream)
        };
        self.uis.push(Ui {
            queue,
            waiting,
            task: self.tasks.spawn_on(task, &self.door.sockets),
        });
        self.awaited = false;
    }

    /// Whether somebody sees what goes on, and can stop it.
    pub(crate) fn watched(&self) -> bool {
        !self.uis.is_empty()
    }

    /// When a session in this state has gone on for long enough without any UI.
    pub(crate) fn alone_until(&self, turn: Turn) -> Option<Instant> {
        if !self.tasks.is_empty() || !self.door.arrivals.is_empty() {
            return None;
        }
        let patience = match turn {
            Turn::Waiting | Turn::Running | Turn::Stopping => self.unattended,
            Turn::Idle if self.task.is_some() => self.unattended,
            Turn::Idle | Turn::Ended if self.awaited || self.cut => COMING_UI,
            Turn::Idle | Turn::Ended => Duration::ZERO,
        };
        Some(self.alone_since + patience)
    }

    /// Lets `change` put the events into the state and sends them to every UI. A UI attached from
    /// now on finds them in the state.
    pub(crate) fn send(&mut self, events: Vec<Event>, change: impl FnOnce(Vec<Event>)) {
        for event in &events {
            match event {
                Event::Submit(text) | Event::Ordered(Order::Goal { text, .. }) => {
                    if self.about.first_prompt.is_empty() {
                        self.about.first_prompt = shown_prompt(text);
                    }
                    // The user has begun without it, so it would not be the first message.
                    if let Some(part) = &mut self.about.part {
                        part.task = None;
                    }
                    self.unsaved = true;
                    self.write_about();
                }
                Event::RunStarted => self.unsaved = true,
                _ => {}
            }
        }
        let first = self.next;
        self.next += events.len() as u64;
        let reserved = if self.ending { 0 } else { FOR_THE_END };
        self.cut |= tell(&mut self.uis, first, events, reserved, change);
    }

    /// Keeps the view whenever the session comes to rest, so that a killed process loses only
    /// what the last run showed, and before and after pi takes a prompt, so that its words are not
    /// lost and one that was taken does not look unsent. The next process begins with the model of this one, unless only
    /// pi says that it is that.
    pub(crate) fn keep(&mut self, session: &Session, chosen: Option<&str>) {
        let status = session.status();
        let model = status.model.as_ref().map(|model| model.id.as_str());
        let model = model.filter(|model| chosen == Some(*model));
        let choice = Choice {
            model: model
                .map(str::to_owned)
                .or_else(|| self.about.choice.model.clone()),
            effort: status.effort,
        };
        // pi says one after the other.
        if choice.model.is_some() && choice.effort.is_some() && choice != self.about.choice {
            self.about.choice = choice;
            drop(self.held.write_about(&self.about));
        }
        self.keep_view(session);
    }

    fn keep_view(&mut self, session: &Session) {
        // One that is skipped here is made up for when the write in flight ends, or by the end.
        let saving = self.saving.as_ref().is_some_and(|save| !save.is_finished());
        let unsure = session.is_unsure();
        let idle = session.turn() == Turn::Idle;
        let due = self.unsaved && idle || unsure != self.unsure;
        if due && !saving {
            // Only the view at rest has the finished turn; a save in between leaves it due.
            if idle {
                self.unsaved = false;
            }
            self.unsure = unsure;
            self.write_about();
            self.saving = Some(self.save(session.clone()));
        }
    }

    /// Writes down that the next process goes on with this model, whatever pi says of its own.
    pub(crate) fn choose(&mut self, model: &str) -> io::Result<()> {
        let earlier = self.about.choice.model.replace(model.to_owned());
        let written = self.held.write_about(&self.about);
        if written.is_err() {
            self.about.choice.model = earlier;
        }
        written
    }

    fn save(&self, session: Session) -> JoinHandle<io::Result<()>> {
        let held = Arc::clone(&self.held);
        spawn_blocking(move || held.write_view(&session))
    }

    pub(crate) fn images(&self) -> Vec<(String, usize)> {
        self.held.images()
    }

    /// A disk that is full must not end the session.
    pub(crate) fn keep_images(&self, images: &[(String, usize)]) {
        drop(self.held.write_images(images));
    }

    /// The list is a convenience: a disk that is full must not end the session.
    fn write_about(&mut self) {
        self.about.last_used = now();
        drop(self.held.write_about(&self.about));
    }

    /// From here on nobody new comes in. A UI that wants to waits for the lock.
    pub(crate) fn close(&mut self) {
        self.ending = true;
        self.door.close();
    }

    /// Returns when the UIs have read the end or had their time for it, everything is kept, the
    /// files after the last run are `recorded`, and another process may run the session.
    pub(crate) async fn finish(mut self, session: Session, recorded: JoinHandle<()>) {
        // Each task writes what is left in its queue and closes the connection.
        self.uis.clear();
        if let Some(saving) = self.saving.take() {
            drop(saving.await);
        }
        drop(self.save(session).await);
        self.about.directory = None;
        drop(self.held.write_about(&self.about));
        let read = async { while self.tasks.join_next().await.is_some() {} };
        drop(timeout(LAST_WORDS, read).await);
        drop(recorded.await);
    }
}

/// Lets `change` put the events into the state, and then sends them to these UIs. In this order,
/// because a UI may ask for something as soon as it hears that the agent rests. Returns whether one
/// was cut.
fn tell(
    uis: &mut Vec<Ui>,
    first: u64,
    events: Vec<Event>,
    reserved: usize,
    change: impl FnOnce(Vec<Event>),
) -> bool {
    if uis.is_empty() || events.is_empty() {
        change(events);
        return false;
    }
    let message = ToUi::Events { first, events };
    let bytes: Option<Arc<[u8]>> = encode(&message).ok().map(Arc::from);
    if let ToUi::Events { events, .. } = message {
        change(events);
    }
    let before = uis.len();
    uis.retain(|ui| {
        let room = ui.queue.capacity() > reserved;
        let takes = room && bytes.as_ref().is_some_and(|bytes| ui.takes(bytes));
        if !takes {
            ui.task.abort();
        }
        takes
    });
    uis.len() < before
}

/// What the list shows of a prompt: the beginning of what the user wrote, not of the list of the
/// files that came with it.
pub(crate) fn shown_prompt(text: &str) -> String {
    let written = match attach::written(text).trim() {
        "" => "첨부 파일",
        written => written,
    };
    written.chars().take(SHOWN_PROMPT).collect()
}

/// Seconds since 1970.
pub(crate) fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs())
}

impl Ui {
    /// False if the UI does not read what it is sent.
    fn takes(&self, bytes: &Arc<[u8]>) -> bool {
        let waiting = self.waiting.load(Ordering::Relaxed);
        if waiting > 0 && waiting + bytes.len() > MAX_WAITING_BYTES {
            return false;
        }
        self.waiting.fetch_add(bytes.len(), Ordering::Relaxed);
        self.queue.try_send(Arc::clone(bytes)).is_ok()
    }
}

/// What one UI has asked for and was not told yet.
struct Asks {
    handle: Handle,
    tasks: JoinSet<Found>,
    under_way: HashMap<Id, Ask>,
    /// Asked again meanwhile. Each of them is under way, so there are not more.
    again: Vec<Ask>,
}

impl Asks {
    fn new(handle: Handle) -> Self {
        Self {
            handle,
            tasks: JoinSet::new(),
            under_way: HashMap::new(),
            again: Vec::new(),
        }
    }

    /// The answer comes from [`next`](Self::next), unless there is one at once.
    fn take(&mut self, ask: Ask) -> Option<Found> {
        if self.under_way.values().any(|other| *other == ask) {
            if !self.again.contains(&ask) {
                self.again.push(ask);
            }
        } else if self.under_way.len() >= MAX_ASKS {
            let why = "한꺼번에 너무 많이 열었습니다. 잠시 뒤에 다시 여세요";
            return Some(Found::failed(&ask, Text::new(why)));
        } else {
            self.start(ask);
        }
        None
    }

    fn start(&mut self, ask: Ask) {
        let (handle, asked) = (self.handle.clone(), ask.clone());
        let task = self.tasks.spawn(async move { handle.find(&asked).await });
        self.under_way.insert(task.id(), ask);
    }

    /// Waits for ever if nothing is under way. It may be dropped anywhere.
    async fn next(&mut self) -> (Ask, Found) {
        loop {
            let Some(done) = self.tasks.join_next_with_id().await else {
                return pending().await;
            };
            let id = match &done {
                Ok((id, _)) => *id,
                Err(error) => error.id(),
            };
            let Some(ask) = self.under_way.remove(&id) else {
                continue;
            };
            let failed =
                |error: tokio::task::JoinError| Found::failed(&ask, Text::new(&error.to_string()));
            let found = done.map_or_else(failed, |(_, found)| found);
            if let Some(at) = self.again.iter().position(|other| *other == ask) {
                let again = self.again.swap_remove(at);
                self.start(again);
            }
            return (ask, found);
        }
    }
}

/// Talks to one UI until either side has had enough. True if the UI may come back: it was cut,
/// because it did not read what it was told of the approvals, or did not answer.
async fn converse(
    stream: &mut UnixStream,
    handle: Handle,
    whole: Attached,
    mut queued: mpsc::Receiver<Arc<[u8]>>,
    waiting: Arc<AtomicUsize>,
    silence: Duration,
) -> bool {
    let (mut read, mut write) = stream.split();
    let mut approvals = handle.approvals().attach().await;
    let answers = approvals.answers();
    let mut servers = handle.servers.news();
    let mut browser = handle.browser.viewer();
    let hands = browser.hands();
    let (back_in, mut back) = mpsc::channel(1);
    let (asked_in, mut asked) = mpsc::channel(1);
    let (ping, pong) = (Notify::new(), Notify::new());
    // While a prompt waits for the files to be taken, nobody reads what the UI says.
    let (busy, mut waits) = watch::channel(false);
    let reading = async {
        let mut incoming = Incoming::new(MAX_TO_SESSION);
        let mut left = Vec::new();
        while let Some(message) = receive(&mut read, &mut incoming, &mut left).await {
            match message {
                // Only the first message may be one.
                ToSession::Hello { .. } => return,
                ToSession::End => handle.end().await,
                ToSession::Abort(run) => handle.abort_run(run).await,
                ToSession::Answer {
                    id,
                    unknown,
                    answer,
                } => answers.answer(id, unknown, answer).await,
                ToSession::Order(order) => handle.order(order).await,
                ToSession::Ask(ask) => {
                    if asked_in.send(ask).await.is_err() {
                        return;
                    }
                }
                ToSession::Browser(order) => hands.obey(order),
                ToSession::Pong => pong.notify_one(),
                ToSession::Unqueue => handle.unqueue().await,
                ToSession::Shell(command) => {
                    let taken = if command.len() > MAX_PROMPT {
                        Err(command)
                    } else {
                        handle.shell(command).await
                    };
                    if let Err(command) = taken
                        && back_in
                            .send(ToUi::Returned(format!("!{command}")))
                            .await
                            .is_err()
                    {
                        return;
                    }
                }
                ToSession::Reply { id, answer } => {
                    let fits = answer.as_ref().is_none_or(|text| text.len() <= MAX_PROMPT);
                    if fits {
                        handle.reply(id, answer).await;
                    }
                }
                ToSession::Attach {
                    text,
                    steers,
                    files,
                } => {
                    busy.send_replace(true);
                    let taken = match () {
                        () if text.len() > MAX_PROMPT => Err(text),
                        () => handle.attach(text, steers, files).await,
                    };
                    busy.send_replace(false);
                    if let Err(text) = taken
                        && back_in.send(ToUi::Returned(text)).await.is_err()
                    {
                        return;
                    }
                }
                message @ (ToSession::Submit(_) | ToSession::Steer(_)) => {
                    let steers = matches!(message, ToSession::Steer(_));
                    let (ToSession::Submit(text) | ToSession::Steer(text)) = message else {
                        continue;
                    };
                    busy.send_replace(true);
                    let taken = match () {
                        () if text.len() > MAX_PROMPT => Err(text),
                        () if steers => handle.steer(text).await,
                        () => handle.submit(text).await,
                    };
                    busy.send_replace(false);
                    if let Err(text) = taken
                        && back_in.send(ToUi::Returned(text)).await.is_err()
                    {
                        return;
                    }
                }
            }
        }
    };
    let writing = async {
        // A full transcript takes a while, and the loop must not wait for it.
        let whole = spawn_blocking(move || encode(&ToUi::Attached(Box::new(whole))));
        let whole = whole.await.map_err(io::Error::other)?;
        write.write_all(&whole.map_err(io::Error::other)?).await?;
        let mut over = false;
        let mut asks = Asks::new(handle.clone());
        loop {
            tokio::select! {
                bytes = queued.recv() => match bytes {
                    Some(bytes) => {
                        write.write_all(&bytes).await?;
                        waiting.fetch_sub(bytes.len(), Ordering::Relaxed);
                    }
                    // The session is over. The last prompt that it did not take goes back first.
                    None => {
                        if let Ok(message) = back.try_recv() {
                            write.write_all(&encode(&message).map_err(io::Error::other)?).await?;
                        }
                        return write.shutdown().await.map(|()| false);
                    }
                },
                Some(message) = back.recv() => {
                    write.write_all(&encode(&message).map_err(io::Error::other)?).await?;
                }
                Some(ask) = asked.recv() => {
                    if let Some(found) = asks.take(ask.clone()) {
                        let message = encode(&ToUi::Found { ask, found });
                        write.write_all(&message.map_err(io::Error::other)?).await?;
                    }
                }
                (ask, found) = asks.next() => {
                    let message = encode(&ToUi::Found { ask, found });
                    write.write_all(&message.map_err(io::Error::other)?).await?;
                }
                servers = servers.next() => {
                    let message = encode(&ToUi::Servers(servers));
                    write.write_all(&message.map_err(io::Error::other)?).await?;
                }
                message = browser.next() => {
                    write.write_all(&encode(&message).map_err(io::Error::other)?).await?;
                }
                () = ping.notified() => {
                    write.write_all(&encode(&ToUi::Ping).map_err(io::Error::other)?).await?;
                }
                event = approvals.next(), if !over => {
                    over = event.is_none();
                    if over && !handle.approvals().are_over() {
                        return Ok(true);
                    }
                    let message = ToUi::Approval(event.unwrap_or(approval::Event::Over));
                    write.write_all(&encode(&message).map_err(io::Error::other)?).await?;
                }
            }
        }
    };
    // A stopped UI does not read either, so this is also the limit for everything written above.
    let silent = async {
        let mut due = interval_at(Instant::now() + silence, silence);
        loop {
            due.tick().await;
            ping.notify_one();
            while timeout(silence, pong.notified()).await.is_err() {
                // `reading` is looked at first, so what came before has been read if it is free.
                if !*waits.borrow() {
                    return;
                }
                drop(waits.wait_for(|waits| !waits).await);
            }
        }
    };
    let mut reading = pin!(reading);
    let written = tokio::select! {
        // Reading comes first, so that `back` has its message before the end is written.
        biased;
        () = &mut reading => return false,
        () = silent => return true,
        written = writing => written,
    };
    // The UI is gone. What it said last still counts: a prompt, or that the session shall end.
    if written.is_err() {
        drop(timeout(silence, reading).await);
    }
    written.unwrap_or_default()
}

/// Another build understands nothing but this, no ping either. So its connection closes when it
/// has not said it for a while, and it connects again if it still runs. After the end was said, the
/// connection closes when the session is over, so that the other side knows when it can start its
/// own.
async fn only_end(stream: &mut UnixStream, handle: Handle, silence: Duration) {
    let (mut incoming, mut left) = (Incoming::new(MAX_TO_SESSION), Vec::new());
    let said = timeout(silence, receive(stream, &mut incoming, &mut left)).await;
    if let Ok(Some(ToSession::End)) = said {
        handle.end().await;
        pending().await
    }
}

/// Tells a UI why it gets no session.
async fn refuse(stream: &mut UnixStream, reason: &str) {
    if let Ok(message) = encode(&ToUi::Refused(Text::new(reason))) {
        // It may be gone already.
        drop(timeout(LAST_WORDS, stream.write_all(&message)).await);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cp21_ui_hears_of_the_end_before_its_question_is_taken() {
        let (queue, mut queued) = mpsc::channel(2);
        let task = tokio::spawn(pending::<()>()).abort_handle();
        let ui = Ui {
            queue,
            waiting: Arc::default(),
            task,
        };
        let mut changed = 0;
        let cut = tell(&mut vec![ui], 0, vec![Event::Abort], 0, |events| {
            changed = events.len();
            assert!(queued.try_recv().is_err(), "told before the state changed");
        });
        assert_eq!((changed, cut), (1, false));
        assert!(queued.try_recv().is_ok(), "not told");
    }
}
