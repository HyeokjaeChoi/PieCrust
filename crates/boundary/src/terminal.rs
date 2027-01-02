//! The terminal of a session: a shell of the user in a second sandbox with the rules of pi's.
//!
//! What its programs write is hostile: the user may run there what the agent has written. It is
//! read here, outside, and escape sequences end here. What goes on to a UI is a [`Screen`]: signs
//! in their places, in the colours of the theme. Whatever else a terminal can be told is dropped:
//! titles, the clipboard, links, the bell, images. No question of a program is answered, because
//! an answer would be typed.
//!
//! One thread reads for as long as anything inside has the terminal open, also while it is being
//! ended: on macOS a process that has written cannot die before somebody has read it.

use std::fmt;
use std::fs;
use std::num::NonZeroU16;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use piecrust_core::Text;
use piecrust_policy::Policy;
use piecrust_policy::display::{DisplayText, composed};
use piecrust_protocol::terminal::{
    BOLD, COLORS, DIM, INVERSE, ITALIC, MAX_BACK, MAX_COLUMNS, MAX_ROWS, MAX_TYPED, Modes, Run,
    Screen, TerminalAsk, UNDERLINE,
};
use piecrust_sandbox::{Ended, Inputs, Running, Terminal as Device};
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::watch;
use tokio::task::spawn_blocking;
use tokio::time::{Instant, sleep, sleep_until, timeout};
use vt100::{Cell, Color, Parser};

/// The shell of the user, and how it reads no settings but ours. Those inside are where the agent
/// writes, and could take down what the user types.
#[cfg(target_os = "macos")]
const SHELL: (&str, &[&str]) = ("/bin/zsh", &["-d", "-i"]);
#[cfg(not(target_os = "macos"))]
const SHELL: (&str, &[&str]) = ("/bin/bash", &["--noprofile", "--norc", "-i"]);
/// Keys that `zsh` alone does not know: Home, End, Delete, and from word to word. Without the last
/// line it complains, for every job in the background, that it may not lower its priority.
const ZSHRC: &str = r"bindkey '\e[H' beginning-of-line '\e[F' end-of-line '\e[3~' delete-char
bindkey '\e[1;5D' backward-word '\e[1;5C' forward-word '\e[1;3D' backward-word '\e[1;3C' forward-word
unsetopt bg_nice
";
/// Beside the way out. A UI draws what this kind of terminal can do.
const SETTINGS: [(&str, &str); 7] = [
    ("TERM", "xterm"),
    (
        "PS1",
        if cfg!(target_os = "macos") {
            "%1~ %# "
        } else {
            "\\W \\$ "
        },
    ),
    // What was typed is kept nowhere, and no file inside gives a key another meaning.
    ("HISTFILE", ""),
    ("INPUTRC", "/dev/null"),
    // The same for what is typed at the programs that can be told so. Others keep it in the `HOME`
    // inside, where the agent reads.
    ("LESSHISTFILE", "-"),
    ("PYTHON_HISTORY", "/dev/null"),
    ("NODE_REPL_HISTORY", ""),
];
/// A smaller one is of no use, and programs do not expect it.
const MIN_ROWS: u16 = 2;
const MIN_COLUMNS: u16 = 10;
/// One read. The systems give less at once.
const READ: usize = 16 << 10;
/// So much is worked out before somebody else may look or type. Eight bytes can ask for 65,535
/// signs, which take the parser milliseconds.
const PIECE: usize = 32;
/// How long a look waits for something new.
const LOOK: Duration = Duration::from_secs(1);
/// From one answer to the next while programs write all the time.
const PACE: Duration = Duration::from_millis(50);
/// From the first change to the answer, so that it has the echo of a key in it, and all of a screen
/// that a program draws in several pieces.
const SETTLE: Duration = Duration::from_millis(8);
/// What a shell says of one that `SIGKILL` has ended.
const KILLED: i32 = 137;

const NOT_OPEN: &str = "터미널이 열려 있지 않습니다";
const BROKEN: &str = "터미널의 출력을 읽지 못해 끝냈습니다. 다시 열 수 있습니다";
const OVER: &str = "세션이 끝나서 터미널을 열 수 없습니다";

/// Starts a shell on a new terminal of this many rows and columns.
type Opens = Box<dyn Fn(u16, u16) -> Result<(Device, Running), String> + Send + Sync>;

/// Every clone is the same terminal. At most one shell runs there.
#[derive(Clone)]
pub struct Terminal(Arc<Shared>);

impl fmt::Debug for Terminal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Terminal").finish_non_exhaustive()
    }
}

struct Shared {
    opens: Opens,
    /// Runs when a shell has ended and the session goes on.
    closed: Box<dyn Fn() + Send + Sync>,
    /// Held by whoever opens or ends a shell, for all of it. So the end of the session waits for
    /// them, and none opens after it.
    gate: Mutex<Gate>,
    /// Held while `closed` runs, and taken while the gate is still held.
    closing: Mutex<()>,
    /// Never held for longer than one [`PIECE`] takes, or one answer. It goes to whoever has waited
    /// longest, so a program that writes without end does not keep it.
    shown: tokio::sync::Mutex<Option<Shown>>,
    /// [`Screen::version`]. Changes only while `shown` is held.
    version: watch::Sender<u64>,
    /// The next answer to a look comes no sooner.
    next: Mutex<Instant>,
}

#[derive(Default)]
struct Gate {
    /// The session ends.
    over: bool,
    /// Something of an earlier shell may live on.
    survivors: bool,
}

/// The last shell, whether it runs or not.
struct Shown {
    /// [`Screen::shell`].
    shell: u64,
    device: Arc<Device>,
    /// `None` when somebody ends it.
    running: Option<Running>,
    /// Somebody ends it. What it still writes is read, so that it can die, and not worked out.
    ends: bool,
    parser: Parser,
    /// The parser gave up. It is not used any more.
    broken: bool,
    typed: u64,
    ended: Option<i32>,
}

/// Nothing here panics but the parser, and that is caught. If it did all the same, what was there
/// is still whole.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell with what pi has: the same inputs, the same policy, the same way out.
pub(crate) fn shell(
    inputs: Inputs,
    policy: Arc<Mutex<Policy>>,
    way_out: Vec<(&'static str, SecretString)>,
) -> Opens {
    Box::new(move |rows, columns| {
        // The proxy asks it for every request, and the probe takes its time.
        let policy = policy.lock().map_err(|_| "정책을 잃었습니다")?.clone();
        let (outer, device) = Device::open(rows, columns).map_err(|error| error.to_string())?;
        let cleared = piecrust_sandbox::clear_for_terminal(&inputs, &policy, device);
        let cleared = cleared.map_err(|refusal| refusal.to_string())?;
        // Nothing inside writes there.
        let ours = inputs.session_dir.join("ro");
        fs::write(ours.join(".zshrc"), ZSHRC).map_err(|error| error.to_string())?;
        let ours = ours.to_str().ok_or("세션 폴더의 이름이 UTF-8이 아닙니다")?;
        let way_out = way_out
            .iter()
            .map(|(name, value)| (*name, value.expose_secret()));
        let environment = way_out.chain(SETTINGS);
        let environment: Vec<_> = environment.chain([("ZDOTDIR", ours)]).collect();
        let running = cleared.spawn(Path::new(SHELL.0), SHELL.1, &environment);
        Ok((outer, running.map_err(|error| error.to_string())?))
    })
}

impl Terminal {
    /// `closed` runs after every shell that ended while the session goes on.
    pub(crate) fn new(opens: Opens, closed: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(Shared {
            opens,
            closed: Box::new(closed),
            gate: Mutex::default(),
            closing: Mutex::default(),
            shown: tokio::sync::Mutex::default(),
            version: watch::Sender::new(0),
            next: Mutex::new(Instant::now()),
        }))
    }

    /// Does what was asked, and says how the terminal is then. The error is a sentence for the user.
    /// Call it inside the runtime. It never blocks the thread that it runs on: that one also brings
    /// the answers to approvals.
    pub async fn answer(&self, ask: &TerminalAsk) -> Result<Screen, String> {
        let shared = &self.0;
        let mut lines = 0;
        match *ask {
            TerminalAsk::Open { rows, columns } => {
                let target = Arc::clone(shared);
                let opened = spawn_blocking(move || target.open(size(rows, columns)));
                opened.await.map_err(|error| error.to_string())??;
            }
            TerminalAsk::Close => {
                let target = Arc::clone(shared);
                let closed = spawn_blocking(move || target.close());
                closed.await.map_err(|error| error.to_string())?;
            }
            TerminalAsk::Size { rows, columns } => {
                let mut shown = shared.shown.lock().await;
                shared.resize(&mut shown, size(rows, columns));
            }
            TerminalAsk::Look { seen, back } => {
                shared.changed(seen).await;
                lines = back;
            }
            TerminalAsk::Type {
                shell,
                at,
                ref keys,
            } => {
                if keys.len() > MAX_TYPED {
                    return Err("한 번에 넣기에는 너무 깁니다".to_owned());
                }
                let went = shared.types(&mut *shared.shown.lock().await, shell, at, keys);
                if !went {
                    // The program does not read. Whoever asks tries the rest again with the answer.
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "backs off for PACE when the PTY buffer is full before returning for retry"
                    )]
                    sleep(PACE).await;
                }
            }
        }
        shared.screen(&mut *shared.shown.lock().await, lines)
    }

    /// Ends the shell and all that it has started, and lets none start any more. Blocks for as long
    /// as that takes, so call it outside the runtime. What the shell has committed is not brought out
    /// here, and nobody brings out what an earlier one has committed after this. Says whether
    /// something of it, or of an earlier one, may live on.
    pub(crate) fn end(&self) -> bool {
        let mut gate = lock(&self.0.gate);
        gate.over = true;
        self.0.end_shell(&mut gate);
        drop(lock(&self.0.closing));
        gate.survivors
    }
}

/// Rows and columns that a terminal may have.
fn size(rows: u16, columns: u16) -> (NonZeroU16, NonZeroU16) {
    let within = |asked: u16, least, most| {
        NonZeroU16::new(asked.clamp(least, most)).unwrap_or(NonZeroU16::MIN)
    };
    (
        within(rows, MIN_ROWS, MAX_ROWS),
        within(columns, MIN_COLUMNS, MAX_COLUMNS),
    )
}

impl Shared {
    /// Changes what is shown, and tells whoever looks.
    fn change<T>(
        &self,
        shown: &mut Option<Shown>,
        change: impl FnOnce(&mut Shown) -> T,
    ) -> Option<T> {
        let changed = change(shown.as_mut()?);
        self.version.send_modify(|version| *version += 1);
        Some(changed)
    }

    fn open(self: &Arc<Self>, (rows, columns): (NonZeroU16, NonZeroU16)) -> Result<(), String> {
        let mut gate = lock(&self.gate);
        if gate.over {
            return Err(OVER.to_owned());
        }
        {
            let mut shown = self.shown.blocking_lock();
            if shown.as_ref().is_some_and(|shown| shown.ended.is_none()) {
                self.resize(&mut shown, (rows, columns));
                return Ok(());
            }
        }
        let (device, running) = (self.opens)(rows.get(), columns.get())?;
        let device = Arc::new(device);
        {
            let mut shown = self.shown.blocking_lock();
            let shell = shown.as_ref().map_or(1, |last| last.shell + 1);
            *shown = Some(Shown {
                shell,
                device: Arc::clone(&device),
                running: Some(running),
                ends: false,
                parser: Parser::new(rows, columns, usize::from(MAX_BACK)),
                broken: false,
                typed: 0,
                ended: None,
            });
            self.version.send_modify(|version| *version += 1);
        }
        let shared = Arc::clone(self);
        let reader = thread::Builder::new().name("piecrust-terminal".to_owned());
        if let Err(error) = reader.spawn(move || shared.read(&device)) {
            self.end_shell(&mut gate);
            return Err(error.to_string());
        }
        Ok(())
    }

    /// Reads until nothing has the terminal open any more.
    fn read(self: Arc<Self>, device: &Arc<Device>) {
        let mut buffer = vec![0; READ];
        // An error is no other end than that.
        while let Ok(read @ 1..) = device.read(&mut buffer) {
            for output in buffer.get(..read).unwrap_or_default().chunks(PIECE) {
                let broke = self.change(&mut self.shown.blocking_lock(), |shown| {
                    // ponytail: a survivor that is silent keeps this thread until the session ends.
                    if !Arc::ptr_eq(&shown.device, device) || shown.ended.is_some() {
                        return None;
                    }
                    if shown.broken || shown.ends {
                        return Some(false);
                    }
                    let parser = &mut shown.parser;
                    let parsed = catch_unwind(AssertUnwindSafe(|| parser.process(output)));
                    shown.broken = parsed.is_err();
                    Some(shown.broken)
                });
                match broke.flatten() {
                    None => return,
                    Some(false) => {}
                    Some(true) => {
                        // Beside this one, which has to go on until all is read.
                        let (shared, device) = (Arc::clone(&self), Arc::clone(device));
                        let end = thread::Builder::new().name("piecrust-terminal-end".to_owned());
                        drop(end.spawn(move || shared.close_the_one_at(&device)));
                    }
                }
            }
        }
        self.close_the_one_at(device);
    }

    fn close(&self) {
        self.close_if(|_| true);
    }

    /// Not the one that may have taken its place meanwhile.
    fn close_the_one_at(&self, device: &Arc<Device>) {
        self.close_if(|shown| Arc::ptr_eq(&shown.device, device));
    }

    fn close_if(&self, this: impl FnOnce(&Shown) -> bool) {
        let mut gate = lock(&self.gate);
        let this = self.shown.blocking_lock().as_ref().is_some_and(this);
        if this && self.end_shell(&mut gate) {
            self.tell(gate);
        }
    }

    /// Runs `closed`, which can take minutes. The next shell does not wait for it, and the end of the
    /// session does: the directory in which it works goes then.
    fn tell(&self, gate: MutexGuard<'_, Gate>) {
        let _closing = lock(&self.closing);
        drop(gate);
        (self.closed)();
    }

    /// Whether one was running. Whoever holds the gate waits here until it is gone.
    fn end_shell(&self, gate: &mut Gate) -> bool {
        let running = self.shown.blocking_lock().as_mut().and_then(|shown| {
            shown.ends = true;
            shown.running.take()
        });
        let Some(running) = running else {
            return false;
        };
        let status = match running.end() {
            Ok(Ended::Exited(status)) => status,
            Ok(Ended::SurvivorsPossible) | Err(_) => {
                gate.survivors = true;
                KILLED
            }
        };
        let mut shown = self.shown.blocking_lock();
        self.change(&mut shown, |shown| shown.ended = Some(status));
        true
    }

    fn resize(&self, shown: &mut Option<Shown>, (rows, columns): (NonZeroU16, NonZeroU16)) {
        self.change(shown, |shown| {
            if shown.broken || shown.parser.screen().size() == (rows, columns) {
                return;
            }
            let parser = &mut shown.parser;
            let resized = catch_unwind(AssertUnwindSafe(|| parser.set_size(rows, columns)));
            shown.broken = resized.is_err();
            // Where it does not work, the shell has ended.
            drop(shown.device.resize(rows.get(), columns.get()));
        });
    }

    /// Whether anything went in, or nothing had to.
    ///
    /// ponytail: if two UIs type at the same moment, the keys of one may be dropped, and it does not
    /// hear of it. They would need a count for each.
    fn types(&self, shown: &mut Option<Shown>, shell: u64, at: u64, keys: &[u8]) -> bool {
        let typed = self.change(shown, |shown| {
            if shown.ended.is_some() || (shell, at) != (shown.shell, shown.typed) {
                return true;
            }
            let written = shown.device.write(keys).unwrap_or(0);
            shown.typed += u64::try_from(written).unwrap_or(0);
            written > 0
        });
        typed.unwrap_or(true)
    }

    /// Waits until there is another version than this one, but not for long.
    async fn changed(&self, seen: u64) {
        if seen == 0 {
            return;
        }
        let mut version = self.version.subscribe();
        if timeout(LOOK, version.wait_for(|version| *version != seen))
            .await
            .is_err()
        {
            return;
        }
        let soon = Instant::now() + SETTLE;
        let at = soon.max(*lock(&self.next));
        sleep_until(at).await;
        *lock(&self.next) = at + PACE;
    }

    fn screen(&self, shown: &mut Option<Shown>, back: u16) -> Result<Screen, String> {
        let shown = shown.as_mut().ok_or(NOT_OPEN)?;
        if shown.broken {
            return Err(BROKEN.to_owned());
        }
        let screen = Screen {
            version: *self.version.borrow(),
            shell: shown.shell,
            typed: shown.typed,
            ended: shown.ended,
            ..drawn(&mut shown.parser, back)
        };
        Ok(screen)
    }
}

/// What the parser has at this moment, so many lines back.
fn drawn(parser: &mut Parser, back: u16) -> Screen {
    let screen = parser.screen_mut();
    screen.set_scrollback(usize::from(back));
    let back = u16::try_from(screen.scrollback()).unwrap_or(MAX_BACK);
    let (rows, columns) = screen.size();
    let row = |row| runs((0..columns.get()).filter_map(|column| screen.cell(row, column)));
    let drawn = (0..rows.get()).map(row).collect();
    let (row, column) = screen.cursor_position();
    // Behind the last sign of a full row it stands beside the screen.
    let cursor = (row, column.min(columns.get() - 1));
    let modes = Modes {
        arrows: screen.application_cursor(),
        paste: screen.bracketed_paste(),
    };
    let cursor = (back == 0 && !screen.hide_cursor()).then_some(cursor);
    screen.set_scrollback(0);
    Screen {
        columns: columns.get(),
        rows: drawn,
        cursor,
        modes,
        back,
        ..Screen::default()
    }
}

/// How a cell looks beside its sign.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    wide: bool,
    ink: u8,
    paper: u8,
    style: u8,
}

impl Look {
    const PLAIN: Self = Self {
        wide: false,
        ink: 0,
        paper: 0,
        style: 0,
    };

    fn of(cell: &Cell) -> Self {
        let style = [
            (cell.bold(), BOLD),
            (cell.dim(), DIM),
            (cell.italic(), ITALIC),
            (cell.underline(), UNDERLINE),
            (cell.inverse(), INVERSE),
        ];
        Self {
            wide: cell.is_wide(),
            ink: color(cell.fgcolor()),
            paper: color(cell.bgcolor()),
            style: style
                .iter()
                .filter(|(on, _)| *on)
                .map(|(_, style)| style)
                .sum(),
        }
    }
}

/// The sixteen of the theme, and no other: a program must not find those of an approval.
fn color(color: Color) -> u8 {
    match color {
        Color::Idx(color) if color < COLORS => color + 1,
        Color::Default | Color::Idx(_) | Color::Rgb(..) => 0,
    }
}

/// A row without the empty cells at its end.
fn runs<'a>(cells: impl Iterator<Item = &'a Cell>) -> Vec<Run> {
    let mut runs: Vec<(Look, String)> = Vec::new();
    let mut empty = 0;
    let mut cells = cells.peekable();
    while let Some(cell) = cells.next() {
        let paired = cell.is_wide() && cells.peek().is_some_and(|next| next.is_wide_continuation());
        let (mut look, mut sign) = (Look::of(cell), sign(cell.contents()));
        if paired {
            cells.next();
        } else if cell.is_wide() || cell.is_wide_continuation() {
            // A wide cell cut off by a resize, or an orphan continuation, takes one column.
            look.wide = false;
            sign = ' ';
        }
        if look == Look::PLAIN && sign == ' ' {
            empty += 1;
            continue;
        }
        let blanks = std::iter::repeat_n((Look::PLAIN, ' '), std::mem::take(&mut empty));
        for (look, sign) in blanks.chain([(look, sign)]) {
            match runs.last_mut() {
                Some((last, text)) if *last == look => text.push(sign),
                _ => runs.push((look, sign.to_string())),
            }
        }
    }
    let run = |(look, text): (Look, String)| Run {
        text: Text::new(&text),
        wide: look.wide,
        ink: look.ink,
        paper: look.paper,
        style: look.style,
    };
    runs.into_iter().map(run).collect()
}

/// The one character that is drawn in a cell.
///
/// ponytail: marks that do not become one with their letter are left out. A pile of them would be
/// drawn over the rows above.
fn sign(contents: &str) -> char {
    match contents.as_bytes() {
        [] => ' ',
        [one @ b' '..=b'~'] => char::from(*one),
        _ => {
            let shown = DisplayText::new(&composed(contents));
            // Some signs come out of it as a new line. What is copied from here and pasted into
            // another shell must not press Enter there.
            let sign = shown.as_str().chars().next();
            sign.filter(|sign| !sign.is_control()).unwrap_or(' ')
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{Read, Write};
    use std::pin::pin;
    use std::sync::mpsc::{RecvTimeoutError, sync_channel};
    use std::task::{Context, Waker};

    use proptest::collection::vec;
    use proptest::prelude::{Strategy, any};
    use proptest::test_runner::Config;
    use proptest::{prop_oneof, proptest};

    use super::*;

    fn parsed(output: &[u8]) -> Parser {
        let (rows, columns) = size(5, 20);
        let mut parser = Parser::new(rows, columns, usize::from(MAX_BACK));
        parser.process(output);
        parser
    }

    fn rows(output: &[u8]) -> Vec<String> {
        let words = |row: &Vec<Run>| row.iter().map(|run| run.text.as_str()).collect();
        drawn(&mut parsed(output), 0)
            .rows
            .iter()
            .map(words)
            .collect()
    }

    /// Every sign in its cells, and nothing else.
    fn check(parser: &mut Parser, back: u16) {
        let screen = drawn(parser, back);
        let (rows, columns) = parser.screen().size();
        assert_eq!(screen.rows.len(), usize::from(rows.get()));
        assert_eq!(screen.columns, columns.get());
        assert!(screen.back <= back.min(MAX_BACK));
        for row in &screen.rows {
            let taken = row.iter().map(|run| {
                let text = run.text.as_str();
                assert_eq!(DisplayText::verbatim(text).unwrap().as_str(), text);
                assert!(!text.contains('\n') && !text.is_empty(), "{text:?}");
                assert!(run.ink <= COLORS && run.paper <= COLORS && run.style < 2 * INVERSE);
                text.chars().count() * if run.wide { 2 } else { 1 }
            });
            assert!(
                taken.sum::<usize>() <= usize::from(columns.get()),
                "{row:?}"
            );
        }
        if let Some((row, column)) = screen.cursor {
            assert!(row < rows.get() && column < columns.get() && screen.back == 0);
        }
        assert_eq!(parser.screen().scrollback(), 0);
    }

    /// How fast the thread of the terminal works out what programs write.
    #[test]
    fn budget_report_terminal_takes_a_flood() {
        let lines = b"src/lexer.rs:41: some output of a build, with \x1b[31mcolour\x1b[0m here\r\n";
        for (name, piece) in [
            ("lines of a build", &lines[..]),
            ("yes", b"y\r\n"),
            ("Hangul", "한글 출력입니다\r\n".as_bytes()),
        ] {
            let flood = piece.repeat(piecrust_testkit::at_full_speed(16 << 20) / piece.len());
            let (rows, columns) = size(50, 200);
            let mut parser = Parser::new(rows, columns, usize::from(MAX_BACK));
            let begun = Instant::now();
            flood.chunks(READ).for_each(|read| parser.process(read));
            let alone = begun.elapsed();
            let terminal = Terminal::new(Box::new(|_, _| Err(String::new())), || {});
            let begun = Instant::now();
            let shown = tokio::sync::Mutex::new(parser);
            for output in flood.chunks(READ).flat_map(|read| read.chunks(PIECE)) {
                shown.blocking_lock().process(output);
                terminal.0.version.send_modify(|version| *version += 1);
            }
            let whole = begun.elapsed();
            let rate =
                |taken: Duration| flood.len() as f64 / f64::from(1 << 20) / taken.as_secs_f64();
            println!(
                "measure: terminal, {name}: {:.0} MiB/s, of the parser alone {:.0}",
                rate(whole),
                rate(alone)
            );
        }
    }

    /// What a reader or the clipboard may take for the end of a line.
    fn ends_a_line(sign: char) -> bool {
        matches!(
            sign,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'
                ..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    }

    #[test]
    fn cp23_sign_in_a_cell_ends_the_line() {
        for one in '\0'..=char::MAX {
            let shown = [sign(&one.to_string()), sign(&format!("a{one}"))];
            assert!(!shown.into_iter().any(ends_a_line), "{one:?}: {shown:?}");
        }
    }

    #[test]
    fn cp23_terminal_draws_outside_its_place() {
        for (output, shown) in [
            // What a terminal does beside drawing: titles, the clipboard, a link, an image, the
            // bell, questions, other sizes of the window.
            ("\x1b]0;t\x07\x1b]52;c;eA==\x07a", "a"),
            ("\x1b]8;;https://a.example\x1b\\a\x1b]8;;\x1b\\", "a"),
            ("\x1bPq#0;2;0;0;0~-\x1b\\a\x1b_Gf=100;eA==\x1b\\", "a"),
            ("\x07\x1b[c\x1b[>c\x1b[6n\x1b]11;?\x07a", "a"),
            ("\x1b[8;99;999t\x1b[?1049h\x1b[?1000ha", "a"),
            // Off the edges.
            ("\x1b[99;99Ha", ""),
            ("\x1b[1;1H\x1b[99A\x1b[99Da", "a"),
            // Signs that take no place, or another one.
            ("a\u{301}\u{301}\u{301}\u{302}b", "áb"),
            ("x\u{301}\u{301}b", "xb"),
            ("\u{301}b", "b"),
            ("\u{0903}b", "◌b"),
            ("a\u{202e}b\u{200b}c\u{2066}d", "abcd"),
            ("\u{1112}\u{1161}\u{11ab}글", "한글"),
            ("👩\u{200d}💻❤\u{fe0f}|", "👩💻❤|"),
            ("a\u{85}b\u{9b}31mc", "ab31mc"),
            ("a\u{2028}b\u{2029}c", "a b c"),
        ] {
            let mut parser = parsed(output.as_bytes());
            check(&mut parser, 0);
            assert_eq!(
                rows(output.as_bytes()).first().map(String::as_str),
                Some(shown),
                "{output:?}"
            );
        }
        // Not text at all.
        assert_eq!(
            rows(b"\xff\xfe\xc3(")
                .first()
                .map(String::as_str)
                .unwrap_or_default(),
            "("
        );
    }

    #[test]
    fn cp23_terminal_shows_a_colour_of_an_approval() {
        let look = |output: &str| {
            let row = drawn(&mut parsed(output.as_bytes()), 0).rows.swap_remove(0);
            let looks = row
                .iter()
                .map(|run| (run.text.as_str().to_owned(), run.ink, run.paper, run.style));
            looks.collect::<Vec<_>>()
        };
        let one = |ink, paper, style| vec![("a".to_owned(), ink, paper, style)];
        assert_eq!(look("a"), one(0, 0, 0));
        assert_eq!(look("\x1b[30;47ma"), one(1, 8, 0));
        assert_eq!(look("\x1b[97;100ma"), one(16, 9, 0));
        assert_eq!(look("\x1b[38;5;15;48;5;16ma"), one(16, 0, 0));
        assert_eq!(look("\x1b[38;2;1;2;3;48;2;4;5;6ma"), one(0, 0, 0));
        let all = BOLD | DIM | ITALIC | UNDERLINE | INVERSE;
        assert_eq!(look("\x1b[2;1;3;4;7ma"), one(0, 0, all & !DIM));
        assert_eq!(look("\x1b[1;2;3;4;7ma"), one(0, 0, all & !BOLD));
        // What looks the same is one run, and what is empty at the end is none.
        assert_eq!(
            look("\x1b[31mab\x1b[mc  "),
            [("ab".into(), 2, 0, 0), ("c".into(), 0, 0, 0)]
        );
        assert_eq!(
            look("  \x1b[41m "),
            [("  ".into(), 0, 0, 0), (" ".into(), 0, 2, 0)]
        );
        assert_eq!(look("가a").len(), 2);
    }

    #[test]
    fn cp23_terminal_goes_back_further_than_it_has() {
        let lines: String = (1..=9).map(|line| format!("{line}\r\n")).collect();
        let mut parser = parsed(lines.as_bytes());
        let mut first = |back| {
            check(&mut parser, back);
            let screen = drawn(&mut parser, back);
            let text = screen
                .rows
                .first()
                .and_then(|row| row.first())
                .map(|run| run.text.as_str().to_owned())
                .unwrap_or_default();
            (screen.back, text)
        };
        assert_eq!(first(0), (0, "6".into()));
        assert_eq!(first(2), (2, "4".into()));
        assert_eq!(first(99), (5, "1".into()));
        assert_eq!(first(0), (0, "6".into()));
        // The cursor is where the programs put it, unless they hide it.
        assert_eq!(drawn(&mut parser, 0).cursor, Some((4, 0)));
        assert_eq!(drawn(&mut parsed(b"\x1b[?25l"), 0).cursor, None);
        let full = "x".repeat(20);
        assert_eq!(drawn(&mut parsed(full.as_bytes()), 0).cursor, Some((0, 19)));
        let modes = drawn(&mut parsed(b"\x1b[?1h\x1b[?2004h"), 0).modes;
        assert!(modes.arrows && modes.paste);
    }

    proptest! {
        #![proptest_config(Config { max_shrink_iters: 400, ..Config::default() })]
        #[test]
        fn cp23_any_output_draws_outside_its_place(
            pieces in vec(
                prop_oneof![
                    vec(any::<u8>(), 0..20),
                    any::<char>().prop_map(|c| c.to_string().into_bytes()),
                    "\\PC{0,30}".prop_map(String::into_bytes),
                    "\x1b\\[[?>=!]?[0-9;]{0,8}[@-~]".prop_map(String::into_bytes),
                    "\x1b[ -/]?[0-~]".prop_map(String::into_bytes),
                    "\x1b\\](0|8|52|133);[ -~]{0,9}(\x07|\x1b\\\\)".prop_map(String::into_bytes),
                    "[\r\n\t\x08가漢👍❤\u{fe0f}\u{301}x]{1,30}".prop_map(String::into_bytes),
                ],
                0..40,
            ),
            sizes in vec((0_u16..70, 0_u16..210), 0..4),
            back in 0_u16..1200,
        ) {
            let mut parser = parsed(b"");
            for (at, piece) in pieces.iter().enumerate() {
                parser.process(piece);
                if let Some(&(rows, columns)) = sizes.get(at / 8).filter(|_| at % 8 == 7) {
                    let (rows, columns) = size(rows, columns);
                    parser.set_size(rows, columns);
                }
            }
            check(&mut parser, 0);
            check(&mut parser, back);
        }
    }

    /// A title that never ends, or anything else that is dropped at its end.
    #[test]
    fn cp23_string_without_an_end_fills_the_memory() {
        struct Longest(usize);
        impl vt100::Callbacks for Longest {
            fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
                self.0 = self.0.max(title.len());
            }
        }
        let (rows, columns) = size(5, 20);
        let mut parser = Parser::new_with_callbacks(rows, columns, 0, Longest(0));
        parser.process(b"\x1b]2;");
        for _ in 0..16 {
            parser.process(&[b'y'; 1 << 20]);
        }
        // What it has kept is what it gives when the end comes after all.
        parser.process(b"\x07");
        let kept = parser.callbacks().0;
        assert!((1..=1024).contains(&kept), "{kept}");
    }

    /// A terminal without a shell, and what a program would read and write.
    fn terminal() -> (Terminal, File) {
        let never = |_, _| Err("no shell here".to_owned());
        let terminal = Terminal::new(Box::new(never), || {});
        let (outer, inner) = Device::open(24, 80).unwrap();
        let (rows, columns) = size(24, 80);
        *terminal.0.shown.try_lock().unwrap() = Some(Shown {
            shell: 1,
            device: Arc::new(outer),
            running: None,
            ends: false,
            parser: Parser::new(rows, columns, 10),
            broken: false,
            typed: 0,
            ended: None,
        });
        terminal.0.version.send_modify(|version| *version += 1);
        (terminal, File::from(inner))
    }

    #[test]
    fn cp23_key_is_typed_twice_or_out_of_order_or_at_another_shell() {
        let (terminal, mut program) = terminal();
        let shared = &terminal.0;
        let typed = || shared.shown.blocking_lock().as_ref().unwrap().typed;
        let types = |shell, at, keys: &[u8]| {
            let mut shown = shared.shown.blocking_lock();
            shared.types(&mut shown, shell, at, keys)
        };
        assert!(types(1, 0, b"ab"));
        assert_eq!(typed(), 2);
        // Again, one that comes too early, and one that comes too late.
        assert!(types(1, 0, b"ab"));
        assert!(types(1, 3, b"X"));
        assert!(types(1, 1, b"X"));
        // For the one before, and for the one after.
        assert!(types(0, 2, b"X"));
        assert!(types(2, 2, b"X"));
        assert_eq!(typed(), 2);
        assert!(types(1, 2, "가\r".as_bytes()));
        assert_eq!(typed(), 6);
        let mut line = [0; 6];
        program.read_exact(&mut line).unwrap();
        assert_eq!(line, *"ab가\n".as_bytes());

        // Until there is no room. What did not go in is not counted.
        let line = [&[b'x'; 99][..], b"\r"].concat();
        let full = (0..10_000).find(|_| {
            let before = typed();
            let went = types(1, before, &line);
            assert_eq!(went, typed() > before);
            !went
        });
        assert!(full.unwrap() > 1);
        assert_eq!(shared.shown.blocking_lock().as_ref().unwrap().ended, None);
    }

    /// The runtime that answers has one thread, as in a session process, and approvals are answered
    /// there too. So nobody waits on it for the parser, and beside it for one piece at most. How
    /// long that is depends on the machine, so nothing here is a time.
    #[tokio::test]
    async fn cp23_answer_waits_for_all_that_a_program_repeats() {
        let (terminal, mut program) = terminal();
        let shared = Arc::clone(&terminal.0);
        let look = TerminalAsk::Look { seen: 0, back: 0 };
        let size = TerminalAsk::Size {
            rows: 30,
            columns: 90,
        };
        let types = TerminalAsk::Type {
            shell: 1,
            at: 0,
            keys: b"x".to_vec(),
        };
        // As long as somebody has the parser.
        let mut context = Context::from_waker(Waker::noop());
        {
            let _piece = shared.shown.lock().await;
            for ask in [&look, &size, &types] {
                let answer = pin!(terminal.answer(ask));
                assert!(answer.poll(&mut context).is_pending(), "{ask:?}");
            }
        }

        let device = Arc::clone(&shared.shown.lock().await.as_ref().unwrap().device);
        let reads = Arc::clone(&shared);
        let reader = thread::spawn(move || reads.read(&device));
        // Eight bytes for 65,535 signs, for as long as anybody reads.
        let writer = thread::spawn(move || {
            program.write_all("가".as_bytes()).unwrap();
            while program.write_all(&b"\x1b[65535b".repeat(100)).is_ok() {}
        });
        let mut looked = shared.version.subscribe();
        looked.wait_for(|version| *version > 3).await.unwrap();
        for _ in 0..4 {
            let mut answer = Box::pin(terminal.answer(&look));
            let before = {
                let _piece = shared.shown.lock().await;
                assert!(answer.as_mut().poll(&mut context).is_pending());
                *shared.version.borrow()
            };
            let screen = answer.await.unwrap();
            assert!(screen.version <= before + 1, "{before} {}", screen.version);
        }
        // The reader goes, and then the terminal, so the program cannot write any more.
        shared.shown.lock().await.as_mut().unwrap().ended = Some(0);
        reader.join().unwrap();
        drop((terminal, shared));
        writer.join().unwrap();
    }

    /// Reads all of this output. Says in how many pieces, and what is on the screen then.
    fn read(output: &[u8], ends: bool) -> (u64, Vec<Vec<Run>>) {
        let (terminal, mut program) = terminal();
        let shared = Arc::clone(&terminal.0);
        let device = {
            let mut shown = shared.shown.blocking_lock();
            let shown = shown.as_mut().unwrap();
            shown.ends = ends;
            Arc::clone(&shown.device)
        };
        let before = *shared.version.borrow();
        let reader = thread::spawn(move || shared.read(&device));
        program.write_all(output).unwrap();
        drop(program);
        reader.join().unwrap();
        let mut shown = terminal.0.shown.blocking_lock();
        let screen = terminal.0.screen(&mut shown, 0).unwrap();
        (screen.version - before, screen.rows)
    }

    /// Four times 65,535 signs are the most that somebody may have to wait for.
    #[test]
    fn cp23_piece_has_more_than_a_few_bytes() {
        let (pieces, rows) = read(&[b'x'; 3200], false);
        assert!(pieces >= 100, "{pieces}");
        assert!(rows.iter().any(|row| !row.is_empty()));
    }

    /// The end waits until all of it is read. To work it out as well can take minutes.
    #[test]
    fn cp23_end_waits_for_what_a_program_repeats() {
        let (pieces, rows) = read(&[b'x'; 3200], true);
        assert!(pieces > 0);
        assert!(rows.iter().all(Vec::is_empty), "{rows:?}");
    }

    /// `closed` brings out what was committed in the shell.
    #[test]
    fn cp04_next_shell_waits_for_commits_or_the_end_of_the_session_does_not() {
        let (began, begins) = sync_channel(9);
        let (goes_on, waits) = sync_channel::<()>(0);
        let waits = Mutex::new(waits);
        let terminal = Terminal::new(Box::new(|_, _| Err("no shell".to_owned())), move || {
            began.send(()).unwrap();
            assert!(lock(&waits).recv().is_err());
        });
        thread::scope(|scope| {
            scope.spawn(|| terminal.0.tell(lock(&terminal.0.gate)));
            begins.recv().unwrap();
            // Whoever opens the next one has got as far as to start it.
            let opened = terminal.0.open(size(24, 80));
            assert_eq!(opened, Err("no shell".to_owned()));
            let (ended, ends) = sync_channel(1);
            let ending = terminal.clone();
            scope.spawn(move || {
                ending.end();
                ended.send(()).unwrap();
            });
            let early = ends.recv_timeout(Duration::from_millis(200));
            drop(goes_on);
            assert_eq!(early, Err(RecvTimeoutError::Timeout));
            ends.recv().unwrap();
        });
    }

    #[test]
    fn cp23_broken_shell_takes_the_next_one_along() {
        let (terminal, _program) = terminal();
        let ends = || {
            let shown = terminal.0.shown.blocking_lock();
            shown.as_ref().unwrap().ends
        };
        let (last, _) = Device::open(24, 80).unwrap();
        terminal.0.close_the_one_at(&Arc::new(last));
        assert!(!ends());
        let device = Arc::clone(&terminal.0.shown.blocking_lock().as_ref().unwrap().device);
        terminal.0.close_the_one_at(&device);
        assert!(ends());
    }

    #[tokio::test]
    async fn cp23_terminal_answers_what_nobody_asked() {
        let (terminal, mut program) = terminal();
        let shared = Arc::clone(&terminal.0);
        let device = Arc::clone(&shared.shown.lock().await.as_ref().unwrap().device);
        let reader = thread::spawn(move || shared.read(&device));
        let look = |seen| {
            let ask = TerminalAsk::Look { seen, back: 0 };
            let terminal = &terminal;
            async move { terminal.answer(&ask).await }
        };
        let first = terminal
            .answer(&TerminalAsk::Look { seen: 0, back: 0 })
            .await;
        let first = first.unwrap();
        // Nothing is new, and nothing was typed for a program that asks.
        program.write_all(b"\x1b[c\x1b[5n\x1b[6nhi").unwrap();
        let mut seen = first.version;
        let screen = loop {
            let screen = look(seen).await.unwrap();
            assert!(screen.version > seen);
            if screen
                .rows
                .first()
                .and_then(|row| row.first())
                .is_some_and(|run| run.text.as_str() == "hi")
            {
                break screen;
            }
            seen = screen.version;
        };
        assert_eq!(screen.typed, 0);
        let begun = Instant::now();
        assert_eq!(look(screen.version).await.unwrap(), screen);
        assert!(begun.elapsed() >= LOOK);
        let long = vec![b'x'; MAX_TYPED + 1];
        let too_long = TerminalAsk::Type {
            shell: 1,
            at: 0,
            keys: long,
        };
        assert!(terminal.answer(&too_long).await.is_err());

        // The last one lets go.
        drop(program);
        reader.join().unwrap();
        // This one had no shell that could end, so another one opens, and does not.
        let another = terminal.clone();
        spawn_blocking(move || another.0.close()).await.unwrap();
        terminal.0.shown.lock().await.as_mut().unwrap().ended = Some(3);
        let open = TerminalAsk::Open {
            rows: 24,
            columns: 80,
        };
        assert_eq!(terminal.answer(&open).await.unwrap_err(), "no shell here");
        let another = terminal.clone();
        assert!(!spawn_blocking(move || another.end()).await.unwrap());
        assert_eq!(terminal.answer(&open).await.unwrap_err(), OVER);
    }
}
