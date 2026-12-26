//! The UI in a real terminal: its own process with a PTY, read through a terminal emulator.
//!
//! The process is the `replay` example, which runs the whole UI and makes up the other end of
//! the link. `real.rs` runs the product with a real session.
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "clippy exempts test functions, but not the helpers they share"
)]

use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::Path;

use piecrust_testkit::{Shell, Signal};

const ESC: &str = "\u{1b}";

fn replay(arguments: &[&str]) -> Shell {
    with_colour(arguments, true)
}

fn with_colour(arguments: &[&str], colour: bool) -> Shell {
    // Cargo builds the examples with the tests, unless told which targets to build.
    let program = Path::new(env!("CARGO_BIN_EXE_piecrust"));
    let program = program.with_file_name("examples").join("replay");
    let colour = OsStr::new(if colour { "" } else { "1" });
    Shell::run(&program, arguments, Path::new("/"), &[("NO_COLOR", colour)])
}

#[test]
fn cp12_conversation_in_a_real_terminal_breaks() {
    let mut shell = replay(&["empty"]);
    shell.until("the input", |screen| {
        screen.alternate_screen() && screen.contents().contains("새 세션입니다")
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
    shell.until_shows("파서의 줄 나누기를 다시 살펴보겠습니다.\n\n  지금 코드는");
    shell.until_shows("작업 중");
    shell.write(ESC);
    shell.until("stopped", |screen| {
        let text = screen.contents();
        text.contains("여기서 끊겼습니다") && !text.contains("작업 중")
    });

    shell.resize(16, 30);
    shell.until("the new size", |screen| {
        let rows: Vec<String> = screen.rows(0, 30).collect();
        rows[13] == "─".repeat(30) && rows[14].starts_with('▸')
    });

    shell.write("\u{13}");
    shell.until_shows("질문 0");
    shell.write(&format!("{ESC}[B\r"));
    shell.until_shows("답 499.11");
    shell.write("\u{14}");
    shell.until_shows("diff --git a/src/parser.rs");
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
        let mut shell = replay(&["short"]);
        shell.until_shows("이제 테스트 셋이");
        shell.kill(signal);
        assert_eq!(shell.ended().0, status);
    }

    let mut shell = replay(&["short"]);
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
    let mut shell = replay(&["short"]);
    shell.until_shows("이제 테스트 셋이");
    shell.write("quit\r");
    shell.until_shows("연결 끊김");
    assert!(shell.text().contains("이제 테스트 셋이"));
    // Enter connects again, and what was typed is still there to send.
    shell.write("다음\r");
    shell.until("connected again", |screen| {
        let text = screen.contents();
        text.contains("샌드박스 안") && text.contains("▸ 다음")
    });
    shell.write("\r");
    shell.until_shows("파서의 줄 나누기를 다시 살펴보겠습니다.");
    shell.write("\u{3}");
    shell.until_shows("여기서 끊겼습니다");
    shell.write("\u{3}\u{3}");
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

/// Colours, places, clearing, and setting, keeping and restoring modes and the title. Nothing
/// carries text.
const HARMLESS: [&str; 8] = [
    "CSI H", "CSI J", "CSI h", "CSI l", "CSI m", "CSI r", "CSI s", "CSI t",
];

#[test]
#[expect(clippy::disallowed_types, reason = "counts who connects")]
fn cp10_link_or_image_is_fetched_or_becomes_an_escape_sequence() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    let mut shell = replay(&["links", &address]);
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
    let mut shell = replay(&["hostile"]);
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
fn cp13_waiting_approval_is_not_announced_or_its_title_says_what_it_is() {
    let mut shell = replay(&["approval"]);
    shell.until("the question", |screen| {
        let rows: Vec<String> = screen.rows(0, 80).collect();
        rows[0].starts_with(" PieCrust 승인 · git push") && screen.cell(0, 79).unwrap().inverse()
    });
    // Every question gets its own. A key that comes with the first frame is not for it.
    let refuse = |shell: &mut Shell, text| {
        shell.until("a question that can be answered", |screen| {
            let rows: Vec<String> = screen.rows(0, 80).collect();
            let at = rows.iter().position(|row| row.starts_with("  Ctrl+Y"));
            let opened = |at| !screen.cell(u16::try_from(at).unwrap(), 2).unwrap().dim();
            screen.contents().contains(text) && at.is_some_and(opened)
        });
        shell.write("\u{e}");
    };
    for text in ["48,213", "new.example.net"] {
        refuse(&mut shell, text);
    }
    // The longest one goes on below the screen.
    shell.until_shows("/opt/example-docker/2.4.1/bin/docker");
    shell.write("\u{1b}[6~\u{1b}[6~");
    refuse(&mut shell, "한 번만 실행합니다");
    shell.until_shows("create_issue");
    shell.write("\u{1b}[6~\u{1b}[6~\u{1b}[6~");
    refuse(&mut shell, "한 번만 보냅니다");
    shell.until("no question", |screen| {
        let text = screen.contents();
        // A command that was refused may say the words of the title. Only the card stands first.
        let card = screen
            .rows(0, 80)
            .next()
            .is_some_and(|row| row.starts_with(" PieCrust 승인"));
        text.matches("거부함 · ").count() == 4 && !card
    });
    shell.write("\u{4}");
    let (status, raw) = shell.ended();
    assert_eq!(status, "0");
    let raw = String::from_utf8(raw).unwrap();
    let count = |text: &str| raw.matches(text).count();
    assert_eq!(count("\u{1b}]0;승인 대기 - PieCrust\u{7}\u{7}"), 4);
    // The title of before comes back.
    assert_eq!((count("\u{1b}[22;2t"), count("\u{1b}[23;2t")), (1, 1));
}

#[test]
fn cp12_copied_text_does_not_reach_the_clipboard_of_the_terminal() {
    let mut shell = replay(&["empty"]);
    shell.until_shows("새 세션입니다");
    shell.write("안녕\r");
    // The prompt itself is on the screen before it is in the conversation.
    shell.until_shows("파서의 줄 나누기를");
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
        let mut shell = with_colour(&["short"], colour);
        shell.until_shows("이제 테스트 셋이");
        let cells = (0..24).flat_map(|row| (0..80).map(move |column| (row, column)));
        let screen = shell.screen().clone();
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
