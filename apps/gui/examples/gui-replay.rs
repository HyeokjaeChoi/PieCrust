//! Shows the window without a session process, for development and for the check of a real window
//! in CI.
//!
//! ```sh
//! REPLAY=short cargo run -p piecrust-gui --example gui-replay
//! ```
//!
//! `REPLAY` is `short`, `long`, `line`, `stream`, `links <address>`, `hostile`, `tools`, `problem`,
//! `empty`, `first` (no session was ever saved) or `connecting` (none ever comes). The arguments belong to the window toolkit, such as `--snap picture.png` with the
//! feature `tooling`. A prompt gets a made-up answer, piece by piece, that Esc stops. The prompt `panic`
//! makes the thread that plays the session process panic, and `quit` makes it go away.
//! It prints `attached` when the window has taken in the session.
#![forbid(unsafe_code)]

use std::collections::VecDeque;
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
        "tools" => tools(),
        "problem" => {
            let mut events = tools();
            events.push(Event::Problem("모델이 요청을 받지 않았습니다 (429)".into()));
            events.push(Event::RunSettled);
            events
        }
        "empty" | "first" | "connecting" => Vec::new(),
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
        queued: VecDeque::new(),
        said: String::new(),
        first: name == "first",
    };
    let connects = name != "connecting";
    thread::spawn(move || {
        // It ends when the UI is gone.
        if connects {
            let _gone = fake.attach("~/work/parser", session);
        }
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
    queued: VecDeque<String>,
    /// Nothing was ever saved or changed.
    first: bool,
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
                    let sessions = if self.first { Vec::new() } else { sessions() };
                    self.to_ui.send(Update::Sessions(sessions))?;
                }
                Ok(Command::OpenSession(id)) => {
                    let mut session = Session::default();
                    let entry = sessions().into_iter().find(|entry| entry.id == id);
                    let Some(entry) = entry else { continue };
                    let prompt = entry.first_prompt.as_str();
                    let events = match id.as_str() {
                        "short" => fixtures::short_session(),
                        "long" => fixtures::long_session(500),
                        "empty" => Vec::new(),
                        _ => {
                            let mut events = fixtures::prompt(prompt);
                            events
                                .extend(fixtures::message(&[Block::Answer("끝냈습니다.".into())]));
                            events.push(Event::RunSettled);
                            events
                        }
                    };
                    for event in events {
                        step(&mut session, event);
                    }
                    self.answer.clear();
                    self.attach(entry.workspace.as_str(), session)?;
                }
                Ok(Command::ShowDiff) => {
                    let files = if self.first { 0 } else { 12 };
                    let diff = Text::new(&fixtures::large_diff(files, 40));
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
        if !self.answer.is_empty() {
            self.queued.push_back(text);
            self.event(Event::PromptAnswered(PromptAnswer::Queued))?;
            return Ok(());
        }
        self.event(Event::PromptAnswered(PromptAnswer::Started))?;
        self.event(Event::RunStarted)?;
        self.answer_to(&text)
    }

    fn answer_to(&mut self, text: &str) -> Result<(), SendError<Update>> {
        self.event(Event::UserMessage(text.to_owned()))?;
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
            if let Some(next) = self.queued.pop_front() {
                return self.answer_to(&next);
            }
            self.event(Event::RunSettled)?;
        }
        Ok(())
    }

    fn abort(&mut self) -> Result<(), SendError<Update>> {
        self.event(Event::Abort)?;
        self.answer.clear();
        self.queued.clear();
        self.said.clear();
        self.event(Event::AbortConfirmed)?;
        self.event(Event::RunSettled)?;
        assert_eq!(self.session.turn(), Turn::Idle);
        Ok(())
    }
}

fn sessions() -> Vec<SessionEntry> {
    let entry = |id: &str, workspace: &str, prompt: &str, minutes: u64, running| SessionEntry {
        id: id.into(),
        workspace: Text::new(&format!("~/work/{workspace}")),
        first_prompt: Text::new(prompt),
        last_used: SystemTime::now() - Duration::from_secs(minutes * 60),
        running,
    };
    let day = 1440;
    vec![
        entry(
            "short",
            "parser",
            "파서 테스트가 실패해. 원인을 찾아서 고쳐 줘.",
            0,
            true,
        ),
        entry("long", "notes", "질문 0", 12, true),
        entry("site", "site", "랜딩 페이지의 문구를 다듬어 줘", 190, false),
        entry(
            "lines",
            "parser",
            "빈 줄이 있으면 줄 번호가 하나씩 밀려",
            day,
            false,
        ),
        entry(
            "bench",
            "parser",
            "큰 파일을 읽는 시간을 재 줘",
            2 * day,
            false,
        ),
        entry("dates", "notes", "날짜를 한국어로 보여 줘", 3 * day, false),
        entry("empty", "scratch", "", 4 * day, false),
        entry(
            "backup",
            "infra",
            "백업 스크립트가 조용히 실패하지 않게 해 줘",
            6 * day,
            false,
        ),
        entry(
            "logs",
            "infra",
            "로그를 하루에 한 번 돌려 줘",
            9 * day,
            false,
        ),
        entry("fonts", "site", "글꼴 파일을 줄여 줘", 12 * day, false),
        entry("search", "notes", "검색이 한글을 못 찾아", 15 * day, false),
        entry(
            "csv",
            "tools",
            "CSV를 JSON으로 바꾸는 도구를 만들어 줘",
            21 * day,
            false,
        ),
        entry(
            "license",
            "tools",
            "의존성의 라이선스를 모아 줘",
            30 * day,
            false,
        ),
    ]
}

/// A tool in every state, with arguments as pi's own tools have them, one tool that nobody knows,
/// and a problem at the end.
fn tools() -> Vec<Event> {
    let calls = [
        (
            "1",
            "read",
            r#"{"path":"src/parser.rs","offset":40}"#,
            "fn lines() {}",
            Some(false),
        ),
        (
            "2",
            "grep",
            r#"{"pattern":"split\\(","path":"src"}"#,
            "src/parser.rs:12",
            Some(false),
        ),
        (
            "3",
            "bash",
            r#"{"command":"cargo test -p parser\ncargo clippy","timeout":120}"#,
            "running 3 tests\ntest crlf ... FAILED\n",
            Some(true),
        ),
        (
            "4",
            "edit",
            r#"{"path":"src/parser.rs","edits":[{"oldText":"split('\\n')","newText":"lines()"},{"oldText":"3","newText":"4"}]}"#,
            "2곳을 바꿨습니다.",
            Some(false),
        ),
        ("5", "issue_tracker", r#"{"number":42}"#, "", Some(false)),
        (
            "6",
            "bash",
            r#"{"command":"cargo bench --bench read_large_file_with_many_lines -- --save-baseline before --measurement-time 30"}"#,
            "",
            None,
        ),
    ];
    let mut events = fixtures::prompt("파서가 Windows 줄바꿈을 못 읽어. 고치고 시간도 재 줘.");
    for (call, name, input, output, failed) in calls {
        let (call, name, input) = (call.to_owned(), name.to_owned(), input.to_owned());
        events.extend(fixtures::message(&[Block::Tool {
            call: call.clone(),
            name: name.clone(),
            input: input.clone(),
        }]));
        events.push(Event::ToolStarted {
            call: call.clone(),
            name,
            input,
        });
        events.extend(failed.map(|failed| Event::ToolFinished {
            call,
            output: output.into(),
            failed,
        }));
    }
    events
}
