//! The terminal itself: its state, the threads around it, and the loop.
//!
//! One thread reads keys, one reads updates, one writes to the terminal. They meet in one
//! bounded channel, and the loop never waits for anything but that channel. So a terminal that
//! does not take output holds up frames and nothing else: a key still reaches the session.

use std::cell::RefCell;
use std::io::{self, Write};
use std::panic;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::clipboard::CopyToClipboard;
use crossterm::cursor::Show;
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, EnableBracketedPaste, EnableFocusChange,
    Event as Input,
};
use crossterm::style::{Print, ResetColor};
use crossterm::terminal::{
    BeginSynchronizedUpdate, DisableLineWrap, EnableLineWrap, EndSynchronizedUpdate,
    EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode,
};
use crossterm::{execute, queue};
use piecrust_client::voice::Dictation;
use piecrust_client::{Desk, Link, Notice, Open, SettingsFile, State, Update, open_address};
use ratatui::backend::CrosstermBackend;
use ratatui::{Terminal, TerminalOptions, Viewport};

use crate::app::App;

/// Messages that wait for the loop. It handles all of them before it draws once.
const WAITING: usize = 256;
/// How long leaving waits for the last frame to be written, and then for the last command.
const LAST_FRAME: Duration = Duration::from_secs(1);

pub(crate) enum Message {
    /// And when it came.
    Input(Instant, Input),
    Update(Box<Update>),
    /// The link has ended.
    Lost,
    /// The frame is written.
    Written,
    /// Code has its colours.
    Coloured,
    /// A file that was named is read. The turn before each message takes it in.
    Read,
    /// Leave with this exit status: a signal, a panic, or a terminal that is gone.
    Stop(u8),
}

/// Makes the wheel send arrows on the alternate screen (mode 1007). Many terminals do so anyway,
/// so leaving puts back what was set before, and does not turn it off.
const WHEEL_SENDS_ARROWS: &str = "\u{1b}[?1007s\u{1b}[?1007h";
const WHEEL_AS_BEFORE: &str = "\u{1b}[?1007r";

const BELL: &str = "\u{7}";

/// A notification of the system, in terminals that have it (OSC 9). The others ignore it. The
/// words are PieCrust's own.
///
/// ponytail: tmux and screen keep it for themselves; the bell goes through them.
fn notification(notice: Notice) -> String {
    format!("\u{1b}]9;PieCrust: {}\u{7}", notice.words())
}
/// Keeps the title of the window, and puts it back. A terminal that cannot ignores both.
const KEEP_TITLE: &str = "\u{1b}[22;2t";
const TITLE_AS_BEFORE: &str = "\u{1b}[23;2t";

/// Whether the terminal is ours to write to, and to restore.
static ENTERED: AtomicBool = AtomicBool::new(false);

/// Shows the UI until the user leaves, and returns the exit status for the process. `connect` makes
/// a link that begins with a session, as `piecrust_client::connect` does: with `open` at first, and
/// again after a link was lost. `settings` is the user's file of them, if there is one.
///
/// The terminal is as it was when this returns, also after an error, a panic in any thread, or
/// SIGTERM, SIGINT, SIGHUP and SIGQUIT.
pub fn run(
    connect: impl Fn(Option<Open>) -> Link + 'static,
    open: Option<Open>,
    settings: Option<SettingsFile>,
) -> io::Result<u8> {
    let (sender, messages) = sync_channel(WAITING);
    #[cfg(unix)]
    stop_on_signals(sender.clone())?;
    restore_on_panic(sender.clone());
    let restore = Restore;
    enter()?;

    // On this thread the screen is drawn, so code is coloured beside it from here on.
    let to_loop = sender.clone();
    piecrust_colour::work_beside(move || drop(to_loop.send(Message::Coloured)));

    let to_loop = sender.clone();
    thread::spawn(move || {
        let waits = || crossterm::event::poll(Duration::ZERO);
        read_inputs(waits, crossterm::event::read, &to_loop);
    });
    let to_loop = sender.clone();
    let dial = move |open| {
        let Link { updates, commands } = connect(open);
        let to_loop = to_loop.clone();
        thread::spawn(move || {
            for update in updates {
                if to_loop.send(Message::Update(Box::new(update))).is_err() {
                    return;
                }
            }
            drop(to_loop.send(Message::Lost));
        });
        commands
    };

    #[expect(clippy::disallowed_methods, reason = "the one place that reads it")]
    let colour = std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty());
    let mut app = App::new(Desk::new(Box::new(dial), open), colour);
    if let Some(settings) = settings {
        app.settings_from(settings);
    }
    app.listens(std::env::home_dir().map(|home| Dictation::new(&home)));
    let status = drive(&mut app, &messages, sender, Viewport::Fullscreen, Screen);
    // Otherwise the terminal takes no output, or a panic has restored it.
    let ours = ENTERED.load(Ordering::SeqCst);
    drop(restore);
    let farewell = app.farewell().filter(|_| ours);
    let linked = app.link() != State::Lost;
    drop(app);
    // An abort or a prompt may still be on its way. The link ends when all of it is written.
    let deadline = Instant::now() + LAST_FRAME;
    while linked
        && let Ok(message) =
            messages.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        && !matches!(message, Message::Lost)
    {}
    if let Some(farewell) = farewell {
        writeln!(io::stdout(), "{farewell}")?;
    }
    status
}

/// Reads until the terminal is gone or the loop is.
pub(crate) fn read_inputs(
    waits: impl Fn() -> io::Result<bool>,
    read: impl Fn() -> io::Result<Input>,
    to_loop: &SyncSender<Message>,
) {
    let mut at = Instant::now();
    while let Ok(waited) = waits()
        && let Ok(input) = read()
    {
        // Sending may have waited for the loop, and nothing says when that came which has waited for
        // this thread meanwhile. It was after the last one that did not.
        if !waited {
            at = Instant::now();
        }
        if to_loop.send(Message::Input(at, input)).is_err() {
            return;
        }
    }
    // The terminal is gone. If the loop is too, nobody is left to tell.
    drop(to_loop.send(Message::Stop(1)));
}

/// The loop. Returns when the app is done or a message says so.
pub(crate) fn drive(
    app: &mut App,
    messages: &Receiver<Message>,
    sender: SyncSender<Message>,
    viewport: Viewport,
    mut output: impl Write + Send + 'static,
) -> io::Result<u8> {
    let to_loop = sender.clone();
    app.wakes(Arc::new(move || drop(to_loop.send(Message::Read))));
    let (to_writer, frames) = sync_channel::<Vec<u8>>(1);
    thread::spawn(move || {
        for frame in frames {
            // A terminal that is gone also ends the thread that reads it.
            drop(output.write_all(&frame).and_then(|()| output.flush()));
            if sender.send(Message::Written).is_err() {
                return;
            }
        }
    });
    let bytes = Bytes::default();
    let backend = CrosstermBackend::new(bytes.clone());
    let mut terminal = Terminal::with_options(backend, TerminalOptions { viewport })?;
    let mut writing = false;
    let mut status = None;
    while status.is_none() && !app.is_done() {
        let first = match app.next_change() {
            // The first frame, which does not wait for the session.
            _ if app.needs_frame() && !writing => None,
            Some(at) => match messages.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Err(RecvTimeoutError::Disconnected) => break,
                first => first.ok(),
            },
            None => match messages.recv() {
                Err(_) => break,
                first => first.ok(),
            },
        };
        app.tick(Instant::now());
        for message in first.into_iter().chain(messages.try_iter().take(WAITING)) {
            // The ones before may have taken long, and a frame may have been written since.
            app.tick(Instant::now());
            match message {
                Message::Input(at, input) => app.input_at(at, input),
                Message::Update(update) => app.update(*update),
                Message::Lost => app.link_lost(),
                Message::Written => {
                    writing = false;
                    app.written();
                }
                Message::Coloured => app.coloured(),
                Message::Read => {}
                Message::Stop(code) => status = Some(code),
            }
        }
        // Here and nowhere else.
        if let Some(address) = app.take_to_open()
            && let Err(why) = open_address(&address)
        {
            app.could_not_open(&why);
        }
        if writing || !app.needs_frame() || status.is_some() || app.is_done() {
            continue;
        }
        queue!(bytes.clone(), BeginSynchronizedUpdate)?;
        if app.take_repaint() {
            // Not `clear`, which asks the terminal for the cursor and waits for the answer.
            let area = terminal.get_frame().area();
            terminal.resize(area)?;
        }
        terminal.draw(|frame| app.draw(frame))?;
        if let Some(text) = app.take_copied() {
            queue!(bytes.clone(), CopyToClipboard::to_clipboard_from(text))?;
        }
        // The title has no word of the request: the system may show it anywhere.
        match app.take_news() {
            Some(true) => {
                queue!(bytes.clone(), SetTitle("승인 대기 - PieCrust"))?;
                if app.rings_blind() {
                    queue!(bytes.clone(), Print(BELL))?;
                }
            }
            Some(false) => queue!(bytes.clone(), SetTitle("PieCrust"))?,
            None => {}
        }
        if let Some(notice) = app.take_notice() {
            queue!(bytes.clone(), Print(notification(notice)), Print(BELL))?;
        }
        queue!(bytes.clone(), EndSynchronizedUpdate)?;
        // There is room: the last frame is written.
        writing = to_writer.try_send(bytes.take()).is_ok();
    }
    let deadline = Instant::now() + LAST_FRAME;
    while writing {
        match messages.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Message::Written) => writing = false,
            Ok(_) => {}
            Err(_) => {
                // The terminal takes no output. Writing to it to restore the screen would hang.
                if ENTERED.swap(false, Ordering::SeqCst) {
                    disable_raw_mode()?;
                }
                break;
            }
        }
    }
    Ok(status.unwrap_or(0))
}

/// Collects one frame. ratatui flushes several times in each, so a flush says nothing.
#[derive(Clone, Default)]
struct Bytes(Rc<RefCell<Vec<u8>>>);

impl Bytes {
    fn take(&self) -> Vec<u8> {
        self.0.take()
    }
}

impl Write for Bytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn enter() -> io::Result<()> {
    enable_raw_mode()?;
    ENTERED.store(true, Ordering::SeqCst);
    execute!(
        io::stdout(),
        EnterAlternateScreen,
        EnableBracketedPaste,
        // Whether it is in front, for notifications.
        EnableFocusChange,
        // A terminal may draw a character wider than we count. It then stays in its row, and
        // cannot reach the columns of the next one that are ours.
        DisableLineWrap,
        Print(KEEP_TITLE),
        Print(WHEEL_SENDS_ARROWS)
    )
}

/// Writes to the terminal while it is ours. After that, a frame that was on its way is lost.
struct Screen;

impl Write for Screen {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut output = io::stdout().lock();
        if ENTERED.load(Ordering::SeqCst) {
            output.write_all(bytes)?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stdout().flush()
    }
}

/// Gives the terminal back, once.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        restore();
    }
}

fn restore() {
    let mut output = io::stdout().lock();
    if !ENTERED.swap(false, Ordering::SeqCst) {
        return;
    }
    // Nothing can be done about an error, and the second step is worth a try after the first.
    drop(execute!(
        output,
        EndSynchronizedUpdate,
        ResetColor,
        DisableBracketedPaste,
        DisableFocusChange,
        Print(WHEEL_AS_BEFORE),
        Print(TITLE_AS_BEFORE),
        EnableLineWrap,
        Show,
        LeaveAlternateScreen
    ));
    drop(disable_raw_mode());
}

/// Restores before the message is printed, so that it lands on the normal screen, and ends the
/// loop when the panic was in another thread.
pub(crate) fn restore_on_panic(sender: SyncSender<Message>) {
    let print = panic::take_hook();
    let the_loop = thread::current().id();
    panic::set_hook(Box::new(move |info| {
        // Caught inside `piecrust_colour::colour`: the screen goes on, and the code stays plain.
        if piecrust_colour::is_lexing() {
            return;
        }
        restore();
        print(info);
        // The loop still empties the channel, unless it is what panicked.
        if thread::current().id() != the_loop {
            drop(sender.send(Message::Stop(101)));
        }
    }));
}

#[cfg(unix)]
fn stop_on_signals(sender: SyncSender<Message>) -> io::Result<()> {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
    let mut signals = signal_hook::iterator::Signals::new([SIGTERM, SIGINT, SIGHUP, SIGQUIT])?;
    thread::spawn(move || {
        for signal in signals.forever() {
            // As a shell reports a process that a signal ended.
            let status = u8::try_from(128 + signal).unwrap_or(1);
            if sender.send(Message::Stop(status)).is_err() {
                return;
            }
        }
    });
    Ok(())
}
