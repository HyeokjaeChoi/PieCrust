//! A program in a real terminal: its own process with a PTY, read through a terminal emulator.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::missing_panics_doc,
    reason = "a test helper: a terminal that does not work fails the test"
)]

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::thread;
use std::time::Duration;

use pty_process::blocking::{Command, Pty, open};
pub use rustix::process::Signal;
use rustix::process::{Pid, kill_process};

/// A frame that has not come by now never will.
const PATIENCE: Duration = Duration::from_secs(30);
/// Shows the terminal's settings before and after, and the exit status between them.
const SCRIPT: &str = r#"
echo "before=$(stty -g)."
sh -c 'echo "pid=$$."; exec "$0" "$@"' "$@"
echo "exit=$?."
echo "after=$(stty -g)."
"#;

pub struct Shell {
    pty: Arc<Pty>,
    output: Receiver<Vec<u8>>,
    /// Everything that the terminal got.
    raw: Vec<u8>,
    terminal: vt100::Parser,
    child: std::process::Child,
}

impl Shell {
    /// Starts the program from a shell in this folder, with 80 columns and 24 rows.
    pub fn run(
        program: &Path,
        arguments: &[&str],
        folder: &Path,
        environment: &[(&str, &OsStr)],
    ) -> Self {
        let (pty, pts) = open().unwrap();
        pty.resize(pty_process::Size::new(24, 80)).unwrap();
        let child = Command::new("/bin/sh")
            .args(["-c", SCRIPT, "sh"])
            .arg(program)
            .args(arguments)
            .current_dir(folder)
            .env("TERM", "xterm-256color")
            .env("RUST_BACKTRACE", "0")
            .env("NO_COLOR", "")
            .envs(environment.iter().copied())
            .spawn(pts)
            .unwrap();
        let pty = Arc::new(pty);
        let reader = Arc::clone(&pty);
        let (to_test, output) = sync_channel(1024);
        thread::spawn(move || {
            let mut buffer = [0; 4096];
            // Linux reports an error at the end and macOS nothing.
            while let Ok(length @ 1..) = (&*reader).read(&mut buffer) {
                if to_test.send(buffer[..length].to_vec()).is_err() {
                    return;
                }
            }
        });
        Self {
            pty,
            output,
            raw: Vec::new(),
            terminal: vt100::Parser::new(cells(24), cells(80), 0),
            child,
        }
    }

    pub fn write(&mut self, keys: &str) {
        (&*self.pty).write_all(keys.as_bytes()).unwrap();
    }

    pub fn resize(&mut self, rows: u16, columns: u16) {
        self.terminal
            .screen_mut()
            .set_size(cells(rows), cells(columns));
        self.pty
            .resize(pty_process::Size::new(rows, columns))
            .unwrap();
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.terminal.screen()
    }

    pub fn text(&self) -> String {
        self.screen().contents()
    }

    pub fn until(&mut self, what: &str, holds: impl Fn(&vt100::Screen) -> bool) {
        while !holds(self.terminal.screen()) {
            self.read(what);
        }
    }

    pub fn until_shows(&mut self, text: &str) {
        self.until(text, |screen| screen.contents().contains(text));
    }

    /// Whether the hint of this key is no longer dim: the key counts from then on.
    fn is_bright(&self, key: &str) -> bool {
        let screen = self.screen();
        let (rows, columns) = screen.size();
        let width = u16::try_from(key.len()).unwrap();
        let last = columns.get() - width;
        // The hints are the last row.
        let rows = (0..rows.get()).rev();
        let mut places = rows.flat_map(|row| (0..=last).map(move |at| (row, at)));
        let hint =
            places.find(|&(row, at)| screen.contents_between(row, at, row, at + width) == key);
        hint.is_some_and(|(row, at)| !screen.cell(row, at).unwrap().dim())
    }

    pub fn until_bright(&mut self, key: &str) {
        while !self.is_bright(key) {
            self.read(key);
        }
    }

    /// Goes from the no of a question down to this yes, and presses Enter once it counts.
    pub fn agree(&mut self, yes: &str) {
        self.write("\u{1b}[B");
        let marked = format!("▌ {yes}");
        self.until_shows(&marked);
        // The hint may come after the mark, and an Enter between them does nothing.
        let mut bright = false;
        while self.text().contains(&marked) {
            let before = std::mem::replace(&mut bright, self.is_bright("Enter"));
            if bright && !before {
                self.write("\r");
            }
            self.read(yes);
        }
    }

    fn read(&mut self, what: &str) {
        let Ok(bytes) = self.output.recv_timeout(PATIENCE) else {
            panic!("never: {what}\n{}", self.text());
        };
        self.terminal.process(&bytes);
        self.raw.extend(bytes);
    }

    /// What the shell printed as `name=value.`
    fn said(&self, name: &str) -> Option<String> {
        let raw = String::from_utf8_lossy(&self.raw);
        let (_, value) = raw.rsplit_once(&format!("{name}="))?;
        // The end of the line may be missing its return, if a killed program left raw mode on.
        Some(value.split_once('.')?.0.to_owned())
    }

    /// Sends a signal to the program.
    pub fn kill(&self, signal: Signal) {
        let pid = Pid::from_raw(self.said("pid").unwrap().parse().unwrap()).unwrap();
        kill_process(pid, signal).unwrap();
    }

    /// Waits until the program is gone, however it went, and returns its exit status and all that
    /// the terminal got.
    pub fn over(&mut self) -> (String, Vec<u8>) {
        while self.said("after").is_none() {
            self.read("the end");
        }
        assert!(self.child.wait().unwrap().success());
        (self.said("exit").unwrap(), self.raw.clone())
    }

    /// Like [`over`](Self::over), and checks that the terminal is as it was.
    pub fn ended(mut self) -> (String, Vec<u8>) {
        let over = self.over();
        let screen = self.terminal.screen();
        assert!(!screen.alternate_screen(), "the UI stays on the screen");
        assert!(!screen.hide_cursor(), "the cursor stays hidden");
        assert!(!screen.bracketed_paste(), "pasting stays marked");
        assert_eq!(screen.fgcolor(), vt100::Color::Default);
        let raw = String::from_utf8_lossy(&self.raw);
        let before = raw.split_once("before=").unwrap().1.split_once('.');
        let before = before.map(|(value, _)| value);
        assert_eq!(self.said("after").as_deref(), before);
        over
    }
}

fn cells(count: u16) -> NonZeroU16 {
    NonZeroU16::new(count).unwrap()
}
