//! What both UIs need to know about their link, so that they show the same states and send
//! nothing by accident.

use std::path::PathBuf;

use piecrust_core::status::Order;
use piecrust_core::{Session, Text, Turn};

use crate::asked::here;
use crate::{Command, Commands, Open, SessionEntry, Update};

/// Makes a link that begins with this session, passes its updates to the UI and gives back its
/// commands. A UI must not mix up the updates of two links: this is only called when the last one
/// has ended.
pub type Dial = Box<dyn FnMut(Option<Open>) -> Commands>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The link opens its first session. That can take as long as the user needs to unlock the
    /// credential store.
    Opening,
    /// The link is there, and no session is.
    Choosing,
    Attached,
    /// The session runs in a process of another build. [`Command::Restart`] ends everything in it,
    /// so ask first.
    OtherBuild,
    /// The link has ended. What the UI shows stays, and [`Desk::open_again`] makes a new one.
    Lost,
}

/// The place from which a UI speaks to sessions. It follows the updates and knows what may be sent
/// now. Each refusal is a sentence for the user.
pub struct Desk {
    dial: Dial,
    commands: Commands,
    state: State,
    /// The session of this UI, once there is one.
    id: Option<String>,
    /// What was asked for and is not there yet.
    opening: Option<Open>,
    /// What [`open_again`](Self::open_again) opens.
    again: Option<Open>,
    /// Where a new session starts: beside the last one, or where the UI was started.
    folder: Option<PathBuf>,
    /// If the session has a folder of its own.
    branch: Option<Text>,
    /// The session was made by this UI.
    new: bool,
    /// The run that was asked to stop.
    stopping: Option<u64>,
}

type Sent = Result<(), &'static str>;

impl Desk {
    pub fn new(mut dial: Dial, open: Option<Open>) -> Self {
        let folder = match &open {
            Some(Open::New(folder) | Open::Apart(folder) | Open::Last(folder)) => {
                Some(folder.clone())
            }
            _ => here(),
        };
        Self {
            folder,
            branch: None,
            commands: dial(open.clone()),
            dial,
            state: opening(open.as_ref()),
            id: None,
            opening: open.clone(),
            again: open,
            new: false,
            stopping: None,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// The id of the session that the UI shows, also after the link was lost.
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// Whether a session was asked for and is not there yet.
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// Where [`open_new`](Self::open_new) starts a session, for the screen.
    pub fn folder(&self) -> Option<Text> {
        let folder = self.folder.as_ref()?;
        Some(Text::new(&folder.to_string_lossy()))
    }

    /// The branch that the session has to itself, if it has a folder of its own.
    pub fn branch(&self) -> Option<&Text> {
        self.branch.as_ref()
    }

    /// Merges that branch, for the user to run. It goes into a shell, so there is one only for a
    /// branch of the form that `PieCrust` makes.
    pub fn merge_command(&self) -> Option<String> {
        let branch = self.branch.as_ref()?.as_str();
        let id = branch.strip_prefix("piecrust/")?;
        let own = id.len() == 8 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
        own.then(|| format!("git merge {branch}"))
    }

    /// Whether the session began with this UI.
    pub fn is_new(&self) -> bool {
        self.new
    }

    /// Whether another session runs in this workspace, or in the folder that this session has. Two
    /// agents in one folder undo each other's work.
    pub fn has_neighbour(&self, entries: &[SessionEntry], workspace: &Text) -> bool {
        entries.iter().any(|entry| {
            entry.running
                && entry.branch == self.branch
                && (self.branch.is_some() || entry.workspace == *workspace)
                && Some(entry.id.as_str()) != self.id.as_deref()
        })
    }

    /// Call it with each update, before the UI uses it.
    pub fn take(&mut self, update: &Update) {
        match update {
            Update::Attached { id, folder, .. } => {
                // The link attaches by itself again when the UI was slow.
                if self.id.as_ref() != Some(id) {
                    self.new = matches!(self.opening, Some(Open::New(_) | Open::Apart(_)));
                }
                self.folder = Some(folder.chosen.clone());
                self.branch.clone_from(&folder.branch);
                self.id = Some(id.clone());
                self.again = Some(Open::Existing(id.clone()));
                self.arrived(State::Attached);
            }
            Update::OtherBuild => {
                self.again = self.opening.take().or(self.again.take());
                self.id = match &self.again {
                    Some(Open::Existing(id)) => Some(id.clone()),
                    _ => None,
                };
                // It is not said.
                self.branch = None;
                self.arrived(State::OtherBuild);
            }
            Update::Problem(_) if self.state != State::Opening => {
                // The other build has ended, and nothing came in its place.
                if self.opening.take().is_some() && self.state == State::OtherBuild {
                    self.state = State::Choosing;
                }
            }
            Update::Problem(_)
            | Update::Event(_)
            | Update::Returned(_)
            | Update::Approval(_)
            | Update::Found(..)
            | Update::Servers(_)
            | Update::Browser(_)
            | Update::Picture(_)
            | Update::Copied(_)
            | Update::Taken(_)
            | Update::Kept(..)
            | Update::Diagnosis(_)
            | Update::PartOpened(..)
            | Update::Sessions(_) => {}
        }
    }

    fn arrived(&mut self, state: State) {
        (self.state, self.opening, self.stopping) = (state, None, None);
    }

    /// Call it when the updates have ended.
    pub fn lost(&mut self) {
        self.arrived(State::Lost);
    }

    /// Never waits.
    pub fn send(&mut self, command: Command) -> Sent {
        match (self.state, &command) {
            (State::Lost, _) => return Err("연결이 끊겼습니다. 다시 연결하면 보낼 수 있습니다"),
            // It is about this machine, and is needed most when no session comes.
            (_, Command::Diagnose(_)) => {}
            (State::Opening, _) => return Err("아직 세션에 연결하는 중입니다"),
            (_, Command::Open(_) | Command::Restart) if self.opening.is_some() => {
                return Err("세션을 여는 중입니다");
            }
            (_, Command::ListSessions | Command::Kept(_) | Command::Open(_))
            | (State::Attached, _) => {}
            (State::OtherBuild, Command::Restart) => {}
            (State::OtherBuild, _) => {
                return Err("다른 빌드의 세션입니다. 다시 시작한 뒤에 쓸 수 있습니다");
            }
            (State::Choosing, _) => return Err("열린 세션이 없습니다. 먼저 세션을 고르세요"),
        }
        let opening = match &command {
            Command::Open(open) => Some(open.clone()),
            Command::Restart => self.again.clone(),
            _ => None,
        };
        let stops = match command {
            Command::Abort(run) => Some(run),
            _ => None,
        };
        if self.commands.try_send(command).is_err() {
            return Err(if self.commands.is_closed() {
                "세션 프로세스와 연결이 끊겼습니다"
            } else {
                "세션 프로세스가 응답하지 않습니다. 다시 시도하세요"
            });
        }
        self.stopping = stops.or(self.stopping);
        self.opening = opening.or(self.opening.take());
        Ok(())
    }

    /// Stops what goes on. While nothing does an abort would end what earlier runs left running, a
    /// server for example, so nothing is sent then.
    pub fn stop(&mut self, session: &Session) -> Sent {
        let run = session.run();
        match session.turn() {
            _ if session.works() && self.stopping != Some(run) => self.send(Command::Abort(run)),
            Turn::Idle if !session.works() => Err("멈출 작업이 없습니다"),
            Turn::Ended => Err("끝난 세션입니다"),
            Turn::Idle | Turn::Waiting | Turn::Running | Turn::Stopping => Err("멈추는 중입니다"),
        }
    }

    /// Tells the harness something beside a prompt. The session would drop without a word what does
    /// not fit now.
    pub fn order(&mut self, session: &Session, order: Order) -> Sent {
        if self.state == State::Attached && !session.takes(&order) {
            return Err(match session.turn() {
                Turn::Ended => "끝난 세션입니다",
                _ => "지금은 할 수 없습니다. 작업이 끝난 뒤에 다시 하세요",
            });
        }
        self.send(Command::Order(order))
    }

    /// Asks for the list, over a new link if there is none.
    pub fn list(&mut self) -> Sent {
        if self.state == State::Lost {
            self.dial(None);
        }
        self.send(Command::ListSessions)
    }

    /// Asks what would stop a session, over a new link if there is none.
    pub fn diagnose(&mut self, folder: &str) -> Sent {
        if self.state == State::Lost {
            self.dial(None);
        }
        self.send(Command::Diagnose(folder.to_owned()))
    }

    pub fn open(&mut self, open: Open) -> Sent {
        if self.state == State::Lost {
            self.dial(Some(open));
            return Ok(());
        }
        self.send(Command::Open(open))
    }

    /// Starts another session in the folder of this one.
    pub fn open_new(&mut self) -> Sent {
        match self.folder.clone() {
            Some(folder) => self.open(Open::New(folder)),
            None => Err("새 세션은 프로젝트 폴더에서 실행했을 때 시작할 수 있습니다"),
        }
    }

    /// The same, with a folder of its own.
    pub fn open_apart(&mut self) -> Sent {
        match self.folder.clone() {
            Some(folder) => self.open(Open::Apart(folder)),
            None => Err("새 세션은 프로젝트 폴더에서 실행했을 때 시작할 수 있습니다"),
        }
    }

    /// Call it when a session was deleted. If the UI shows that one, another begins in its folder.
    pub fn deleted(&mut self, id: &str) -> Option<Sent> {
        let shown = self.id() == Some(id) && !self.is_opening();
        shown.then(|| self.open_new())
    }

    /// Opens the session of this UI again, after the link was lost or the session has ended.
    pub fn open_again(&mut self) -> Sent {
        match self.again.clone() {
            Some(open) => self.open(open),
            None => self.list(),
        }
    }

    fn dial(&mut self, open: Option<Open>) {
        self.commands = (self.dial)(open.clone());
        self.state = opening(open.as_ref());
        self.opening = open;
    }
}

fn opening(open: Option<&Open>) -> State {
    if open.is_some() {
        State::Opening
    } else {
        State::Choosing
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use piecrust_core::status::Effort;
    use piecrust_core::{Event, step};
    use tokio::sync::mpsc::{Receiver, channel};

    use super::*;

    type Dialled = Rc<RefCell<Vec<(Option<Open>, Receiver<Command>)>>>;

    fn desk(open: Option<Open>) -> (Desk, Dialled) {
        let dialled = Dialled::default();
        let to_test = Rc::clone(&dialled);
        let dial = move |open| {
            let (commands, from_ui) = channel(4);
            to_test.borrow_mut().push((open, from_ui));
            commands
        };
        (Desk::new(Box::new(dial), open), dialled)
    }

    fn attached(id: &str) -> Update {
        Update::Attached {
            id: id.into(),
            workspace: Text::new("/work"),
            folder: "/work".into(),
            session: Box::new(Session::default()),
        }
    }

    fn existing(id: &str) -> Open {
        Open::Existing(id.into())
    }

    /// What the last link was sent.
    fn sent(dialled: &Dialled) -> Vec<Command> {
        let mut dialled = dialled.borrow_mut();
        let (_, commands) = dialled.last_mut().unwrap();
        std::iter::from_fn(|| commands.try_recv().ok()).collect()
    }

    #[test]
    fn cp08_abort_is_sent_for_a_run_that_is_over() {
        let (mut desk, dialled) = desk(Some(existing("a")));
        desk.take(&attached("a"));
        let after = |events: &[Event]| {
            let mut session = Session::default();
            for event in events {
                drop(step(&mut session, event.clone()));
            }
            session
        };
        let over = [Event::RunStarted, Event::RunSettled];
        let aborted = [Event::RunStarted, Event::Abort];
        for session in [&[][..], &over, &aborted, &[Event::HarnessExited]] {
            assert!(desk.stop(&after(session)).is_err());
        }
        // The second press comes before the answer to the first.
        let first = after(&over[..1]);
        assert!(desk.stop(&first).is_ok());
        assert!(desk.stop(&first).is_err());
        assert_eq!(sent(&dialled), [Command::Abort(0)]);
        // The next run can be stopped again, also if the first ended before the abort came.
        let next = after(&[&over[..], &over[..1]].concat());
        assert!(desk.stop(&next).is_ok());
        assert_eq!(sent(&dialled), [Command::Abort(1)]);
        // So can a compaction, which is no run. It is ordered only when nothing goes on.
        assert!(desk.order(&next, Order::Compact).is_err());
        let mut rests = after(&[&over[..], &over].concat());
        assert!(desk.order(&rests, Order::Effort(Effort::Max)).is_err());
        assert!(desk.order(&rests, Order::Compact).is_ok());
        drop(step(&mut rests, Event::Ordered(Order::Compact)));
        assert!(desk.stop(&rests).is_ok());
        assert_eq!(
            sent(&dialled),
            [Command::Order(Order::Compact), Command::Abort(2)]
        );
    }

    #[test]
    fn cp12_lost_link_cannot_be_made_anew_or_opens_another_session() {
        let (mut desk, dialled) = desk(Some(Open::New("/work".into())));
        assert!(desk.send(Command::Submit("early".into())).is_err());
        // It never came, so the same is tried again.
        desk.lost();
        assert!(desk.open_again().is_ok());
        assert_eq!(desk.state(), State::Opening);
        desk.take(&attached("a"));
        assert!(desk.is_new());
        desk.lost();
        assert_eq!((desk.state(), desk.id()), (State::Lost, Some("a")));
        assert!(desk.send(Command::Submit("late".into())).is_err());
        assert!(desk.open_again().is_ok());
        // Only the list, and then another session over the same link.
        desk.lost();
        assert!(desk.list().is_ok());
        assert_eq!(desk.state(), State::Choosing);
        assert!(desk.open(existing("b")).is_ok());
        assert!(desk.open(existing("c")).is_err(), "one at a time");
        assert_eq!(
            sent(&dialled),
            [Command::ListSessions, Command::Open(existing("b"))]
        );
        let opened: Vec<_> = dialled
            .borrow()
            .iter()
            .map(|(open, _)| open.clone())
            .collect();
        let new = Some(Open::New("/work".into()));
        assert_eq!(opened, [new.clone(), new, Some(existing("a")), None]);
    }

    #[test]
    fn cp12_new_session_starts_in_another_folder_or_twice() {
        let (mut desk, dialled) = desk(Some(Open::New("/first".into())));
        assert!(desk.open_new().is_err(), "the first is on its way");
        desk.take(&attached("a"));
        assert!(desk.open_new().is_ok());
        assert!(desk.open_new().is_err());
        // The folder of the session on the screen, not the one that the UI was started with.
        assert_eq!(sent(&dialled), [Command::Open(Open::New("/work".into()))]);
    }

    #[test]
    fn cp04_deleted_session_is_kept_open_or_another_one_is_left() {
        let (mut desk, dialled) = desk(Some(existing("a")));
        desk.take(&attached("a"));
        assert!(desk.deleted("b").is_none());
        assert!(desk.deleted("a").is_some_and(|sent| sent.is_ok()));
        assert!(desk.deleted("a").is_none(), "another one is on its way");
        assert_eq!(sent(&dialled), [Command::Open(Open::New("/work".into()))]);
    }

    #[test]
    fn cp12_branch_of_the_last_session_is_shown_for_one_of_another_build() {
        let (mut desk, _) = desk(Some(existing("a")));
        let mut one = attached("a");
        if let Update::Attached { folder, .. } = &mut one {
            folder.branch = Some(Text::new("piecrust/1a2b3c4d"));
        }
        desk.take(&one);
        assert!(desk.branch().is_some());
        desk.open(existing("b")).unwrap();
        desk.take(&Update::OtherBuild);
        assert_eq!(desk.branch(), None);
    }

    #[test]
    fn cp11_other_build_is_restarted_unasked_or_never() {
        let (mut desk, dialled) = desk(Some(existing("a")));
        desk.take(&attached("a"));
        assert!(desk.open(existing("b")).is_ok());
        desk.take(&Update::OtherBuild);
        assert_eq!((desk.state(), desk.id()), (State::OtherBuild, Some("b")));
        assert_eq!(sent(&dialled), [Command::Open(existing("b"))]);
        assert!(desk.send(Command::Submit("x".into())).is_err());
        assert!(desk.send(Command::Restart).is_ok());
        // It ended, and the new process does not start.
        desk.take(&Update::Problem(Text::new("no key")));
        assert_eq!(desk.state(), State::Choosing);
        assert!(desk.open_again().is_ok());
        assert_eq!(
            sent(&dialled),
            [Command::Restart, Command::Open(existing("b"))]
        );
    }
}
