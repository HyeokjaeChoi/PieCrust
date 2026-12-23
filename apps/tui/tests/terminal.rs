//! The UI in a real terminal: its own process with a PTY, read through a terminal emulator.
//!
//! The process is the `replay` example, which runs the whole UI and makes up the other end of
//! the link. The product's program has nothing to talk to before M2a.
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "clippy exempts test functions, but not the helpers they share"
)]

use std::io::{ErrorKind, Read, Write};
use std::num::NonZeroU16;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::thread;
use std::time::Duration;

use pty_process::blocking::{Command, Pty, open};
use rustix::process::{Pid, Signal, kill_process};

/// A frame that has not come by now never will.
const PATIENCE: Duration = Duration::from_secs(20);
/// Shows the terminal's settings before and after, and the exit status between them.
const SCRIPT: &str = r#"
echo "before=$(stty -g)."
sh -c 'echo "pid=$$."; exec "$0" "$@"' "$@"
echo "exit=$?."
echo "after=$(stty -g)."
"#;
const ESC: &str = "\u{1b}";

struct Shell {
    pty: Arc<Pty>,
    output: Receiver<Vec<u8>>,
    /// Everything that the terminal got.
    raw: Vec<u8>,
    terminal: vt100::Parser,
    child: std::process::Child,
}

fn cells(count: u16) -> NonZeroU16 {
    NonZeroU16::new(count).unwrap()
}

impl Shell {
    fn replay(arguments: &[&str]) -> Self {
        Self::with_colour(arguments, true)
    }

    fn with_colour(arguments: &[&str], colour: bool) -> Self {
        // Cargo builds the examples with the tests, unless told which targets to build.
        let program = Path::new(env!("CARGO_BIN_EXE_piecrust-tui"));
        let program = program.with_file_name("examples").join("replay");

        let (pty, pts) = open().unwrap();
        pty.resize(pty_process::Size::new(24, 80)).unwrap();
        let child = Command::new("/bin/sh")
            .args(["-c", SCRIPT, "sh"])
            .arg(program)
            .args(arguments)
            .env("TERM", "xterm-256color")
            .env("RUST_BACKTRACE", "0")
            .env("NO_COLOR", if colour { "" } else { "1" })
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

    fn write(&mut self, keys: &str) {
        (&*self.pty).write_all(keys.as_bytes()).unwrap();
    }

    fn screen(&self) -> String {
        self.terminal.screen().contents()
    }

    fn until(&mut self, what: &str, holds: impl Fn(&vt100::Screen) -> bool) {
        while !holds(self.terminal.screen()) {
            self.read(what);
        }
    }

    fn read(&mut self, what: &str) {
        let Ok(bytes) = self.output.recv_timeout(PATIENCE) else {
            panic!("never: {what}\n{}", self.screen());
        };
        self.terminal.process(&bytes);
        self.raw.extend(bytes);
    }

    fn until_shows(&mut self, text: &str) {
        self.until(text, |screen| screen.contents().contains(text));
    }

    /// What the shell printed as `name=value.`
    fn said(&self, name: &str) -> Option<String> {
        let raw = String::from_utf8_lossy(&self.raw);
        let (_, value) = raw.rsplit_once(&format!("{name}="))?;
        Some(value.split_once(".\r\n")?.0.to_owned())
    }

    /// Checks that the terminal is as it was, and returns the exit status.
    fn ended(mut self) -> (String, Vec<u8>) {
        while self.said("after").is_none() {
            self.read("the end");
        }
        assert!(self.child.wait().unwrap().success());
        let screen = self.terminal.screen();
        assert!(!screen.alternate_screen(), "the UI stays on the screen");
        assert!(!screen.hide_cursor(), "the cursor stays hidden");
        assert!(!screen.bracketed_paste(), "pasting stays marked");
        assert_eq!(screen.fgcolor(), vt100::Color::Default);
        let raw = String::from_utf8_lossy(&self.raw);
        let before = raw.split_once("before=").unwrap().1.split_once(".\r\n");
        assert_eq!(
            self.said("after").as_deref(),
            before.map(|(value, _)| value)
        );
        (self.said("exit").unwrap(), self.raw)
    }

    /// The process of the UI.
    fn pid(&self) -> Pid {
        Pid::from_raw(self.said("pid").unwrap().parse().unwrap()).unwrap()
    }
}

#[test]
fn cp12_conversation_in_a_real_terminal_breaks() {
    let mut shell = Shell::replay(&["empty"]);
    shell.until("the input", |screen| {
        screen.alternate_screen() && screen.contents().contains("새 대화입니다")
    });
    shell.write("안녕하세요");
    shell.until_shows("▸ 안녕하세요");
    // The input method draws at the cursor, so it must be right behind the text.
    shell.until("the cursor behind the text", |screen| {
        screen.cursor_position() == (22, 2 + 10)
    });
    shell.write("\u{7f}\u{7f}\n둘째 줄\r");
    shell.until("the prompt in the transcript", |screen| {
        let rows: Vec<String> = screen.rows(0, 80).collect();
        rows[2].trim_end() == "▸ 안녕하" && rows[3].trim_end() == "  둘째 줄"
    });
    shell.until_shows("보낸 글은 이렇습니다: 안녕하\n  둘째 줄\n\n  이 답은 지어낸 것이고");
    shell.until_shows("작업 중");
    shell.write(ESC);
    shell.until("stopped", |screen| {
        let text = screen.contents();
        text.contains("여기서 끊겼습니다") && !text.contains("작업 중")
    });

    shell.terminal.screen_mut().set_size(cells(16), cells(30));
    shell.pty.resize(pty_process::Size::new(16, 30)).unwrap();
    shell.until("the new size", |screen| {
        let rows: Vec<String> = screen.rows(0, 30).collect();
        rows[13] == "─".repeat(30) && rows[14].starts_with('▸')
    });

    shell.write("\u{13}");
    shell.until_shows("긴 대화를 이어서 하자");
    shell.write(&format!("{ESC}[B\r"));
    shell.until_shows("답 499.11");
    shell.write("\u{14}");
    shell.until_shows("diff --git a/src/file0.rs");
    shell.write(ESC);
    shell.until_shows("답 499.11");
    shell.write("\u{4}");
    assert_eq!(shell.ended().0, "0");
}

#[test]
fn cp12_signal_or_panic_leaves_the_terminal_broken() {
    for (signal, status) in [
        (Signal::TERM, "143"),
        (Signal::INT, "130"),
        (Signal::HUP, "129"),
        (Signal::QUIT, "131"),
    ] {
        let mut shell = Shell::replay(&["short"]);
        shell.until_shows("이제 테스트 셋이");
        kill_process(shell.pid(), signal).unwrap();
        assert_eq!(shell.ended().0, status);
    }

    let mut shell = Shell::replay(&["short"]);
    shell.until_shows("이제 테스트 셋이");
    shell.write("panic\r");
    // The message is on the normal screen, where it can be read.
    let (status, raw) = shell.ended();
    assert_eq!(status, "101");
    let raw = String::from_utf8(raw).unwrap();
    let after = raw.split_once("\u{1b}[?1049l").unwrap().1;
    assert!(after.contains("asked to panic"), "{after}");
}

#[test]
fn cp12_lost_session_process_goes_unnoticed_or_takes_the_text_with_it() {
    let mut shell = Shell::replay(&["short"]);
    shell.until_shows("이제 테스트 셋이");
    shell.write("quit\r");
    shell.until_shows("연결 끊김");
    assert!(shell.screen().contains("이제 테스트 셋이"));
    shell.write("다음\r");
    shell.until_shows("세션 프로세스와 연결이 끊겼습니다");
    assert!(shell.screen().contains("▸ 다음"));
    shell.write("\u{3}\u{3}\u{3}");
    assert_eq!(shell.ended().0, "0");
}

/// Every escape sequence that a program sent to the terminal, by its kind, and every other
/// control character.
fn sequences(raw: &[u8]) -> Vec<String> {
    let text = std::str::from_utf8(raw).unwrap();
    let mut found = Vec::new();
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        match c {
            '\u{1b}' => match rest.next() {
                Some('[') => {
                    let end = rest.find(|c| ('@'..='~').contains(c)).unwrap();
                    found.push(format!("CSI {end}"));
                }
                other => found.push(format!("ESC {other:?}")),
            },
            '\r' | '\n' => {}
            c if c.is_control() => found.push(format!("{c:?}")),
            _ => {}
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Colours, places, clearing, and setting, keeping and restoring modes. Nothing carries text.
const HARMLESS: [&str; 7] = [
    "CSI H", "CSI J", "CSI h", "CSI l", "CSI m", "CSI r", "CSI s",
];

#[test]
#[expect(clippy::disallowed_types, reason = "counts who connects")]
fn cp10_link_or_image_is_fetched_or_becomes_an_escape_sequence() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    let mut shell = Shell::replay(&["links", &address]);
    // All of it was on the screen, as text.
    for place in [
        "image.png",
        "link",
        "autolink",
        "bare",
        "html.png",
        "reference",
    ] {
        shell.until_shows(&format!("{address}/{place}"));
    }
    for place in ["hyperlink", "iterm", "kitty", "notice"] {
        shell.until_shows(&format!("{address}/{place}"));
    }
    shell.write("\u{f}\u{1b}[A\u{4}");
    let (status, raw) = shell.ended();
    assert_eq!(status, "0");
    assert_eq!(server.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    for sequence in sequences(&raw) {
        assert!(HARMLESS.contains(&sequence.as_str()), "{sequence}");
    }
}

#[test]
fn cp10_hostile_text_reaches_the_terminal_as_an_escape_sequence() {
    let mut shell = Shell::replay(&["hostile"]);
    shell.until_shows("가짜 입력");
    // Page through all of it, and unfold what is folded.
    shell.write("\u{1b}[1;5H");
    shell.until_shows("▸ ␛[2J␛[1;1H␛[?1049l화면을 지웠다␍덮어쓴다␈␈␇");
    shell.write("\u{f}");
    for _ in 0..8 {
        shell.write(" \u{1b}[A");
    }
    shell.write("\u{4}");
    let (status, raw) = shell.ended();
    assert_eq!(status, "0");
    for sequence in sequences(&raw) {
        assert!(HARMLESS.contains(&sequence.as_str()), "{sequence}");
    }
}

#[test]
fn cp12_copied_text_does_not_reach_the_clipboard_of_the_terminal() {
    let mut shell = Shell::replay(&["empty"]);
    shell.until_shows("새 대화입니다");
    shell.write("안녕\r");
    shell.until_shows("▸ 안녕");
    shell.write("\u{f}\u{1b}[A\r");
    shell.until_shows("터미널에 복사를 요청했습니다");
    shell.write("\u{4}");
    let (_, raw) = shell.ended();
    // `안녕` in Base64, by another program.
    let raw = String::from_utf8(raw).unwrap();
    assert!(raw.contains("\u{1b}]52;c;7JWI64WV\u{1b}\\"));
}

#[test]
fn cp12_no_color_is_ignored_or_takes_bold_with_it() {
    let styles = |colour| {
        let mut shell = Shell::with_colour(&["short"], colour);
        shell.until_shows("이제 테스트 셋이");
        let cells = (0..24).flat_map(|row| (0..80).map(move |column| (row, column)));
        let screen = shell.terminal.screen().clone();
        let cells = cells.filter_map(|(row, column)| screen.cell(row, column).cloned());
        let cells: Vec<_> = cells.collect();
        shell.write("\u{4}");
        assert_eq!(shell.ended().0, "0");
        let plain = vt100::Color::Default;
        let coloured = cells.iter().any(|cell| cell.fgcolor() != plain);
        let bold: String = cells
            .iter()
            .filter(|cell| cell.bold())
            .map(|cell| cell.contents())
            .collect();
        (coloured, bold)
    };
    let (coloured, bold) = styles(true);
    assert!(coloured);
    assert!(bold.contains("PieCrust") && bold.contains("실패"), "{bold}");
    assert_eq!(styles(false), (false, bold));
}
