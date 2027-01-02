//! What may not grow with the length of a conversation, and what may not happen on a still
//! screen (plan, 7.4).

use std::cell::RefCell;
use std::io::{self, Write};
use std::sync::mpsc::{Receiver, Sender, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{Event as Input, KeyCode, KeyEvent, KeyEventKind};
use piecrust_client::approval::{Answer, Event as Approval};
use piecrust_client::{Ask, Command, Desk, Found, Open, Update};
use piecrust_core::{Block, Event, Session, step};
use piecrust_testkit::replay::{FarEnd, attached, id, link};
use piecrust_testkit::{CountingAllocator, fixtures, report_times};
use ratatui::Viewport;
use ratatui::layout::Rect;

use super::{CTRL, NONE, Ui};
use piecrust_client::attach::ReadFile;
use piecrust_testkit::HeldReads;

use crate::app::{App, Message, drive, read_inputs};

/// Allocations of one more piece of an open answer after `turns` turns, with the frame.
fn cost_of_one_piece(turns: usize, scrolled_up: bool) -> usize {
    let mut events = fixtures::long_session(turns);
    events.extend(fixtures::prompt("다음"));
    events.push(Event::MessageStarted);
    events.push(Event::BlockStarted {
        block: 0,
        content: Block::Answer("시작 ".into()),
    });
    let mut ui = Ui::after(80, 24, events);
    if scrolled_up {
        ui.key(KeyCode::PageUp, NONE);
    }
    let piece = |ui: &mut Ui| {
        ui.events([Event::BlockGrew {
            block: 0,
            text: "조각 ".into(),
        }]);
    };
    // The first ones may still grow a buffer that is kept.
    (0..20).for_each(|_| piece(&mut ui));
    let before = CountingAllocator::calls();
    (0..20).for_each(|_| piece(&mut ui));
    CountingAllocator::calls() - before
}

#[test]
fn budget_piece_of_text_costs_more_in_a_longer_conversation() {
    for scrolled_up in [false, true] {
        let short = cost_of_one_piece(20, scrolled_up);
        let long = cost_of_one_piece(200, scrolled_up);
        assert!(short > 0);
        assert!(long <= short, "{long} allocations instead of {short}");
    }
}

/// The transcript in core holds at most 16 MiB of text. Measured: 27.1 MB, because a text
/// that grew keeps the room it grew into.
#[test]
fn budget_long_conversation_fills_memory() {
    const LIMIT: isize = 28 << 20;
    let before = CountingAllocator::live();
    let mut ui = Ui::new(80, 24);
    for _ in 0..160 {
        ui.events([
            Event::MessageStarted,
            Event::BlockStarted {
                block: 0,
                content: Block::Answer(String::new()),
            },
        ]);
        // In pieces, so that the text keeps the room it grew into.
        ui.events((0..40).map(|_| Event::BlockGrew {
            block: 0,
            text: "긴 답의 한 줄입니다. ".repeat(100),
        }));
    }
    let live = CountingAllocator::live() - before;
    assert!(live > 16 << 20, "the transcript was not full: {live}");
    assert!(live < LIMIT, "{live} bytes are live");
}

#[test]
fn budget_running_work_draws_more_than_once_a_second() {
    let mut ui = Ui::after(80, 24, fixtures::prompt("시작"));
    let mut now = Instant::now() + Duration::from_secs(5);
    ui.app.tick(now);
    ui.draw();
    let mut frames = 0;
    for _ in 0..100 {
        now += Duration::from_millis(100);
        ui.app.tick(now);
        frames += u32::from(ui.app.needs_frame());
        ui.draw();
    }
    assert_eq!(frames, 10);
    assert!(ui.screen().contains("작업 중 15초"), "{}", ui.screen());
    // Nothing wakes the loop when the work is over or another page is open.
    ui.ctrl('t');
    assert_eq!(ui.app.next_change(), None);
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.app.next_change().is_some());
    ui.events([Event::Abort]);
    assert_eq!(ui.app.next_change(), None);
}

/// Takes frames, and can be told to stop taking them.
struct Output {
    frames: Sender<Vec<u8>>,
    /// Each frame waits for one of these, after it was given out.
    may_write: Receiver<()>,
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.frames.send(bytes.to_vec()).map_err(io::Error::other)?;
        self.may_write.recv().map_err(io::Error::other)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The real loop with its threads, without a terminal.
struct Running {
    messages: SyncSender<Message>,
    far: FarEnd,
    frames: Receiver<Vec<u8>>,
    may_write: SyncSender<()>,
    ui: thread::JoinHandle<u8>,
}

impl Running {
    fn start() -> Self {
        Self::start_reading(None)
    }

    /// The same, with another way to read the files that are named.
    fn start_reading(read: Option<ReadFile>) -> Self {
        let running = Self::opening(read);
        running.send(Message::Update(Box::new(attached(
            1,
            "",
            Session::default(),
        ))));
        running
    }

    /// The same before it has a session.
    fn opening(read: Option<ReadFile>) -> Self {
        let (messages, to_loop) = sync_channel(256);
        let (link, far) = link(16);
        #[expect(clippy::disallowed_methods, reason = "a test reads every frame")]
        let (frames, written) = std::sync::mpsc::channel();
        let (may_write, wait) = sync_channel(1000);
        let output = Output {
            frames,
            may_write: wait,
        };
        let sender = messages.clone();
        let ui = thread::spawn(move || {
            let viewport = Viewport::Fixed(Rect::new(0, 0, 80, 24));
            let commands = link.commands;
            let open = Some(Open::Existing(id(1)));
            let desk = Desk::new(Box::new(move |_| commands.clone()), open);
            let mut app = App::new(desk, true);
            if let Some(read) = read {
                app.reads_with(read);
            }
            drive(&mut app, &to_loop, sender, viewport, output).unwrap()
        });
        Self {
            messages,
            far,
            frames: written,
            may_write,
            ui,
        }
    }

    fn send(&self, message: Message) {
        assert!(self.messages.send(message).is_ok());
    }

    fn key(&self, code: KeyCode) {
        self.send(Message::Input(
            Instant::now(),
            Input::Key(KeyEvent::new(code, NONE)),
        ));
    }

    /// Waits for a frame that holds `text`, and returns how many came until then.
    fn frames_until(&self, text: &str) -> usize {
        let mut count = 1;
        while !self.frame().contains(text) {
            count += 1;
        }
        count
    }

    fn frame(&self) -> String {
        String::from_utf8(self.frames.recv().unwrap()).unwrap()
    }
}

#[test]
fn budget_screen_is_empty_until_the_session_is_there() {
    let running = Running::opening(None);
    let frame = running.frames.recv_timeout(Duration::from_secs(20));
    assert!(frame.is_ok(), "nothing was drawn");
}

#[test]
fn budget_still_screen_draws_frames() {
    let running = Running::start();
    (0..500).for_each(|_| running.may_write.send(()).unwrap());
    running.key(KeyCode::Char('1'));
    running.frames_until("1");
    // None of these changes anything that is on the screen.
    for _ in 0..50 {
        running.key(KeyCode::F(9));
        running.key(KeyCode::Down);
        running.key(KeyCode::PageUp);
        running.send(Message::Update(Box::new(Update::Sessions(Vec::new()))));
        running.send(Message::Input(Instant::now(), Input::FocusGained));
        running.send(Message::Input(
            Instant::now(),
            Input::Key(KeyEvent::new_with_kind(
                KeyCode::Char('x'),
                NONE,
                KeyEventKind::Release,
            )),
        ));
    }
    running.key(KeyCode::Char('2'));
    assert_eq!(running.frames_until("2"), 1);
    running.send(Message::Stop(0));
    assert_eq!(running.ui.join().unwrap(), 0);
}

/// The loop itself, with keys that say when they came.
#[test]
fn cp13_tui_loop_hears_a_key_as_if_it_was_pressed_only_then() {
    let mut running = Running::start();
    (0..500).for_each(|_| running.may_write.send(()).unwrap());
    let [(push, _), ..] = fixtures::questions();
    running.send(Message::Update(Box::new(Update::Approval(
        Approval::Asked(push.clone()),
    ))));
    // The title of the terminal, in the frame that has the card.
    running.frames_until("승인 대기");
    let shown = Instant::now();
    while shown.elapsed() < push.hold + Duration::from_millis(200) {
        thread::park_timeout(Duration::from_millis(50));
    }
    let key = |c| Input::Key(KeyEvent::new(KeyCode::Char(c), CTRL));
    running.send(Message::Input(shown, key('y')));
    running.send(Message::Input(Instant::now(), key('n')));
    let refusal = Command::Answer {
        id: push.id,
        unknown: push.unknown,
        answer: Answer::Deny,
    };
    assert_eq!(running.far.wait(), Some(refusal));
    running.send(Message::Stop(0));
    assert_eq!(running.ui.join().unwrap(), 0);
}

/// The loop takes all that waits at once, and that can take long. A frame that was written in the
/// middle of it was not on the screen when it began.
#[test]
fn cp13_tui_card_is_seen_before_it_was_written() {
    let mut running = Running::start();
    let [(push, _), ..] = fixtures::questions();
    running.send(Message::Update(Box::new(Update::Approval(
        Approval::Asked(push.clone()),
    ))));
    while !running.frame().contains("승인 대기") {
        running.may_write.send(()).unwrap();
    }
    // It is on its way, and the loop has a lot to do.
    for _ in 0..100 {
        running.send(Message::Update(Box::new(Update::Event(Event::Notice(
            "긴 알림입니다. ".repeat(500),
        )))));
    }
    thread::park_timeout(Duration::from_millis(20));
    let written = Instant::now();
    running.send(Message::Written);
    let key = |c| Input::Key(KeyEvent::new(KeyCode::Char(c), CTRL));
    let early = written + push.hold - Duration::from_millis(1);
    running.send(Message::Input(early, key('y')));
    let late = written + push.hold + Duration::from_mins(1);
    running.send(Message::Input(late, key('n')));
    let refusal = Command::Answer {
        id: push.id,
        unknown: push.unknown,
        answer: Answer::Deny,
    };
    assert_eq!(running.far.wait(), Some(refusal));
    (0..500).for_each(|_| running.may_write.send(()).unwrap());
    running.send(Message::Stop(0));
    assert_eq!(running.ui.join().unwrap(), 0);
}

/// The thread that reads may have been held up by the loop.
#[test]
fn cp13_tui_input_that_waited_looks_like_a_new_one() {
    let (to_loop, messages) = sync_channel(9);
    let waited = RefCell::new([false, true, true, false].into_iter());
    let waits = || {
        let next = waited.borrow_mut().next();
        next.ok_or_else(|| io::Error::other("the terminal is gone"))
    };
    let read = || {
        let begun = Instant::now();
        while begun.elapsed().is_zero() {}
        Ok(Input::FocusGained)
    };
    read_inputs(waits, read, &to_loop);
    let times: Vec<_> = messages
        .try_iter()
        .map(|message| match message {
            Message::Input(at, _) => Some(at),
            _ => None,
        })
        .collect();
    let [Some(first), second, third, Some(last), None] = times[..] else {
        panic!("{times:?}");
    };
    assert_eq!([second, third], [Some(first); 2]);
    assert!(last > first);
}

#[test]
fn cp08_stop_key_waits_for_a_terminal_that_takes_no_output() {
    let mut running = Running::start();
    for event in fixtures::prompt("시작") {
        running.send(Message::Update(Box::new(Update::Event(event))));
    }
    // More than the queue holds, while no frame can leave.
    for _ in 0..1000 {
        running.send(Message::Update(Box::new(Update::Event(Event::Notice(
            "쌓인다".into(),
        )))));
    }
    running.key(KeyCode::Esc);
    assert_eq!(running.far.wait(), Some(Command::Abort(0)));
    // Leaving gives up on the frame as well.
    running.send(Message::Stop(7));
    assert_eq!(running.ui.join().unwrap(), 7);
}

/// The reader wakes the loop: nothing else would show the file before the next key.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test prepares a file to name"
)]
fn budget_file_that_is_read_waits_for_the_next_key_to_show() {
    let path = std::env::temp_dir().join(format!("piecrust-tui-wake-{}", std::process::id()));
    // A size that nothing else on the screen has.
    std::fs::write(&path, [b'a'; 1023]).unwrap();
    let (read, reads) = HeldReads::new();
    let running = Running::start_reading(Some(read));
    (0..500).for_each(|_| running.may_write.send(()).unwrap());
    for c in format!("/첨부 {}", path.display()).chars() {
        running.key(KeyCode::Char(c));
    }
    running.key(KeyCode::Enter);
    let name = path.file_name().unwrap().to_string_lossy();
    let lets = reads.begins(&name).unwrap();
    // Until nothing else wakes the loop: the read ends only then.
    while running.frames.recv_timeout(Duration::from_secs(1)).is_ok() {}
    drop(lets);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut seen = String::new();
    while !seen.contains("1,023") {
        let left = deadline.saturating_duration_since(Instant::now());
        let frame = running.frames.recv_timeout(left);
        seen = String::from_utf8(frame.expect("no frame with the file")).unwrap();
    }
    running.send(Message::Stop(0));
    assert_eq!(running.ui.join().unwrap(), 0);
    std::fs::remove_file(path).unwrap();
}

/// A session with this many turns, a question, a tool call and an answer each, and an open answer
/// of this many bytes at its end.
fn streaming(turns: usize, open: usize) -> Session {
    let mut session = Session::default();
    let mut events = fixtures::long_session(turns);
    events.extend(fixtures::stream_without_breaks(1));
    let line = "문단의 한 줄과 `code`가 있습니다. Some words in English as well.\n\n";
    events.push(Event::BlockGrew {
        block: 0,
        text: line.repeat(open / line.len()),
    });
    for event in events {
        step(&mut session, event);
    }
    session
}

/// From an update to the cells of its frame, before they are written to a terminal.
#[test]
fn budget_report_tui_frames() {
    for (turns, open) in [
        (33, 0),
        (333, 0),
        (3333, 0),
        (20_000, 0),
        (33, 20_000),
        (33, 200_000),
    ] {
        let what = format!("TUI, {} items, open answer of {open} bytes", turns * 3);
        let mut ui = Ui::begin(200, 50, Some(Open::Existing(id(1))));
        let whole = attached(1, "~/work", streaming(turns, open));
        let begun = Instant::now();
        ui.update(whole);
        report_times(&format!("{what}: first frame"), vec![begun.elapsed()]);
        let calls = CountingAllocator::calls();
        let pieces = (0..200).map(|piece| {
            let grew = Event::BlockGrew {
                block: 0,
                text: format!("조각{piece} "),
            };
            let begun = Instant::now();
            ui.update(Update::Event(grew));
            begun.elapsed()
        });
        report_times(&format!("{what}: piece to frame"), pieces.collect());
        let calls = (CountingAllocator::calls() - calls) / 200;
        println!("measure: {what}: {calls} allocations for a piece");
        let keys = (0..200).map(|_| {
            let begun = Instant::now();
            ui.write("a");
            begun.elapsed()
        });
        report_times(&format!("{what}: key to frame"), keys.collect());
        let scrolled = (0..300).map(|_| {
            let begun = Instant::now();
            ui.key(KeyCode::PageUp, NONE);
            begun.elapsed()
        });
        report_times(&format!("{what}: page up"), scrolled.collect());
        for _ in 0..10 {
            ui.key(KeyCode::Home, CTRL);
        }
        let pieces = (0..200).map(|_| {
            let begun = Instant::now();
            ui.update(Update::Event(Event::BlockGrew {
                block: 0,
                text: "조각 ".into(),
            }));
            begun.elapsed()
        });
        report_times(&format!("{what}: piece while at the top"), pieces.collect());
    }
}

/// The second is the longest that a session sends.
#[test]
fn budget_report_tui_long_diff() {
    for bytes in [100_000, 1 << 20] {
        let what = format!("TUI, diff of {bytes} bytes");
        let mut ui = Ui::new(200, 50);
        ui.ctrl('t');
        let changes = fixtures::changes(&fixtures::long_diff(bytes));
        let begun = Instant::now();
        ui.update(Update::Found(Ask::Changes, Found::Changes(Ok(changes))));
        report_times(&format!("{what}: first frame"), vec![begun.elapsed()]);
        assert!(ui.screen().contains("value_0"));
        let scrolled = (0..300).map(|_| {
            let begun = Instant::now();
            ui.key(KeyCode::PageDown, NONE);
            begun.elapsed()
        });
        report_times(&format!("{what}: page down"), scrolled.collect());
    }
}
