//! Shows the window without a session process, for development and for the check of a real window
//! in CI.
//!
//! ```sh
//! REPLAY=short cargo run -p piecrust-gui --example gui-replay
//! ```
//!
//! `REPLAY` is `short`, `long`, `line`, `stream`, `links <address>`, `hostile` or
//! `empty`. The arguments belong to the window toolkit, such as `--snap picture.png` with the
//! feature `tooling`. A prompt gets a made-up answer, piece by piece, that Esc stops. The prompt `panic`
//! makes the thread that plays the session process panic, and `quit` makes it go away.
//! It prints `attached` when the window has taken in the session.
#![forbid(unsafe_code)]

use std::error::Error;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SendError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, SystemTime};

use piecrust_core::{Block, Effect, Event, MessageEnd, PromptAnswer, Session, Text, Turn, step};
use piecrust_gui::{Command, Link, SessionEntry, Update, run};
use piecrust_testkit::fixtures;

const PIECE_EVERY: Duration = Duration::from_millis(40);

fn main() -> Result<(), Box<dyn Error>> {
    #[expect(
        clippy::disallowed_methods,
        reason = "a development tool; the UI itself reads none"
    )]
    let replay = std::env::var("REPLAY").unwrap_or_else(|_| "short".into());
    let (name, address) = replay.split_once(' ').unwrap_or((&replay, ""));
    let events = match name {
        "short" => fixtures::short_session(),
        "long" => fixtures::long_session(500),
        "line" => fixtures::long_line(20_000),
        "stream" => fixtures::stream_without_breaks(20_000),
        "links" => fixtures::images_and_links(address),
        "hostile" => fixtures::hostile_session(),
        "empty" => Vec::new(),
        _ => return Err(format!("no such fixture: {name}").into()),
    };
    let mut session = Session::default();
    for event in events {
        step(&mut session, event);
    }
    let (to_ui, updates) = sync_channel(256);
    let (commands, from_ui) = sync_channel(16);
    let mut fake = Fake {
        session: Session::default(),
        to_ui,
        answer: Vec::new(),
        said: String::new(),
    };
    thread::spawn(move || {
        // It ends when the UI is gone.
        let _gone = fake.attach("~/work/parser", session);
        let _gone = fake.serve(&from_ui);
    });
    run(Link { updates, commands });
    Ok(())
}

/// A session process that makes everything up.
struct Fake {
    session: Session,
    to_ui: SyncSender<Update>,
    /// What is left of the answer, last piece first.
    answer: Vec<String>,
    said: String,
}

impl Fake {
    fn attach(&mut self, workspace: &str, session: Session) -> Result<(), SendError<Update>> {
        self.session = session.clone();
        self.to_ui.send(Update::Attached {
            workspace: Text::new(workspace),
            session: Box::new(session),
        })
    }

    fn event(&mut self, event: Event) -> Result<Vec<Effect>, SendError<Update>> {
        let effects = step(&mut self.session, event.clone());
        self.to_ui.send(Update::Event(event))?;
        Ok(effects)
    }

    #[expect(clippy::print_stdout, reason = "scripts/open-window.mjs waits for it")]
    fn serve(&mut self, from_ui: &Receiver<Command>) -> Result<(), SendError<Update>> {
        loop {
            let command = if self.answer.is_empty() {
                from_ui.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                from_ui.recv_timeout(PIECE_EVERY)
            };
            match command {
                Ok(Command::Submit(text)) if text == "quit" => return Ok(()),
                Ok(Command::Submit(text)) => {
                    assert_ne!(text, "panic", "asked to panic");
                    self.submit(text)?;
                }
                Ok(Command::Abort) => self.abort()?,
                Ok(Command::ListSessions) => {
                    println!("attached");
                    self.to_ui.send(Update::Sessions(sessions()))?;
                }
                Ok(Command::OpenSession(id)) => {
                    let mut session = Session::default();
                    let turns = if id == "long" { 500 } else { 1 };
                    for event in fixtures::long_session(turns) {
                        step(&mut session, event);
                    }
                    self.answer.clear();
                    self.attach(&format!("~/work/{id}"), session)?;
                }
                Ok(Command::ShowDiff) => {
                    let diff = Text::new(&fixtures::large_diff(12, 40));
                    self.to_ui.send(Update::Diff(diff))?;
                }
                Err(RecvTimeoutError::Timeout) => self.answer_on()?,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    }

    fn submit(&mut self, text: String) -> Result<(), SendError<Update>> {
        if self.event(Event::Submit(text.clone()))?.is_empty() {
            return Ok(());
        }
        self.event(Event::PromptAnswered(PromptAnswer::Started))?;
        self.event(Event::RunStarted)?;
        self.event(Event::UserMessage(text.clone()))?;
        self.event(Event::MessageStarted)?;
        self.event(Event::BlockStarted {
            block: 0,
            content: Block::Answer(String::new()),
        })?;
        let answer = format!(
            "보낸 글은 이렇습니다: {text}\n\n이 답은 지어낸 것이고 Esc로 멈출 수 있습니다. "
        )
        .repeat(4);
        let words: Vec<_> = answer
            .split_inclusive(' ')
            .rev()
            .map(str::to_owned)
            .collect();
        self.answer = words;
        Ok(())
    }

    fn answer_on(&mut self) -> Result<(), SendError<Update>> {
        if let Some(text) = self.answer.pop() {
            self.said += &text;
            self.event(Event::BlockGrew { block: 0, text })?;
        }
        if self.answer.is_empty() {
            let said = std::mem::take(&mut self.said);
            self.event(Event::MessageFinished {
                blocks: vec![Block::Answer(said)],
                end: MessageEnd::Complete,
            })?;
            self.event(Event::RunSettled)?;
        }
        Ok(())
    }

    fn abort(&mut self) -> Result<(), SendError<Update>> {
        self.event(Event::Abort)?;
        self.answer.clear();
        self.said.clear();
        self.event(Event::AbortConfirmed)?;
        self.event(Event::RunSettled)?;
        assert_eq!(self.session.turn(), Turn::Idle);
        Ok(())
    }
}

fn sessions() -> Vec<SessionEntry> {
    let entry = |id: &str, prompt: &str, minutes: u64, running| SessionEntry {
        id: id.into(),
        workspace: Text::new(&format!("~/work/{id}")),
        first_prompt: Text::new(prompt),
        last_used: SystemTime::now() - Duration::from_secs(minutes * 60),
        running,
    };
    let mut entries = vec![
        entry(
            "parser",
            "파서 테스트가 실패해. 원인을 찾아서 고쳐 줘.",
            0,
            true,
        ),
        entry("long", "긴 대화를 이어서 하자", 12, true),
        entry("site", "랜딩 페이지의 문구를 다듬어 줘", 190, false),
    ];
    entries.extend((0..12).map(|n| {
        let id = format!("old{n}");
        entry(&id, &format!("지난 작업 {n}"), 1440 * (n + 1), false)
    }));
    entries
}
