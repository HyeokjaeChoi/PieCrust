//! `piecrust` as the user starts it, in a real terminal, with the real session process, the real
//! sandbox and the real pi. Only the home, the key and the model are made up.
#![cfg(target_os = "macos")]
#![expect(
    clippy::unwrap_used,
    clippy::disallowed_methods,
    reason = "clippy exempts test functions, but not the helpers they share. The test looks at the \
              files that the agent made, and the UI opens none"
)]

use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use piecrust_testkit::{Block, RealHome, Reply, Shell, Signal};

type Tried = Result<(), Box<dyn Error>>;

const ESC: &str = "\u{1b}";
const CTRL_D: &str = "\u{4}";
const CTRL_S: &str = "\u{13}";
const CTRL_T: &str = "\u{14}";
const DOWN: &str = "\u{1b}[B";

fn bash(command: &str) -> Reply {
    let input = format!("{{\"command\":\"{command}\"}}");
    Reply::Message(vec![Block::tool("bash", input)])
}

fn says(words: &'static str) -> Reply {
    Reply::Message(vec![Block::Text(words)])
}

/// `piecrust` with these arguments, in the workspace.
fn start(home: &RealHome, arguments: &[&str]) -> std::io::Result<Shell> {
    start_in(home, arguments, &home.workspace(), &[])
}

fn start_in(
    home: &RealHome,
    arguments: &[&str],
    folder: &Path,
    environment: &[(&str, &OsStr)],
) -> std::io::Result<Shell> {
    let program = home.product("piecrust")?;
    let mut all = vec![("HOME", home.path().as_os_str())];
    all.extend_from_slice(environment);
    Ok(Shell::run(&program, arguments, folder, &all))
}

/// Asks for the end, says yes, and leaves.
fn end(mut shell: Shell) {
    shell.write("/종료\r");
    shell.until_shows("이 세션을 끝낼까요?");
    shell.write(&format!("{DOWN}\r"));
    shell.until_shows("끝난 세션입니다");
    shell.write(CTRL_D);
    assert_eq!(shell.ended().0, "0");
}

/// The id that the UI printed on the normal screen after it left.
fn id_after_leaving(mut shell: Shell) -> String {
    shell.write(CTRL_D);
    let (status, raw) = shell.ended();
    assert_eq!(status, "0");
    let raw = String::from_utf8_lossy(&raw).into_owned();
    let (_, after) = raw.rsplit_once("piecrust --resume ").unwrap();
    after.chars().take_while(char::is_ascii_hexdigit).collect()
}

#[test]
fn cp12_user_cannot_work_with_the_agent_in_the_terminal() -> Tried {
    let home = RealHome::new([
        bash("echo made > made.txt && echo out-of-the-tool"),
        says("파일을 만들었습니다"),
        bash("echo busy; sleep 600"),
        says("다시 이어갑니다"),
    ])?;
    let Some(home) = home else { return Ok(()) };
    let mut shell = start(&home, &[])?;
    shell.until_shows("새 대화입니다");
    shell.until_shows("샌드박스 안");
    shell.write("파일을 만들어 줘\r");
    shell.until_shows("파일을 만들었습니다");
    assert!(shell.text().contains("out-of-the-tool"), "{}", shell.text());
    let made = fs::read_to_string(home.workspace().join("made.txt"))?;
    assert_eq!(made, "made\n");
    // A new file that git has never seen, compared by the real git in its sandbox.
    shell.write(CTRL_T);
    shell.until_shows("made.txt b/made.txt");
    shell.until_shows("+ made");
    shell.write(ESC);
    shell.until_shows("파일을 만들었습니다");

    shell.write("오래 걸리는 일\r");
    shell.until_shows("busy");
    shell.until_shows("작업 중");
    shell.write(ESC);
    shell.until("the run stopped", |screen| {
        let text = screen.contents();
        !text.contains("작업 중") && !text.contains("멈추는 중")
    });
    // Nothing runs now, so the same key says so.
    shell.write(ESC);
    shell.until_shows("멈출 작업이 없습니다");

    // The session outlives the UI.
    let id = id_after_leaving(shell);
    let mut shell = start(&home, &["--resume", &id])?;
    shell.until_shows("파일을 만들었습니다");
    shell.write("계속\r");
    shell.until_shows("다시 이어갑니다");
    end(shell);
    assert_eq!(home.model.unused(), 0);
    Ok(())
}

#[test]
fn cp12_killed_ui_takes_the_run_with_it_or_cannot_be_reopened() -> Tried {
    let home = RealHome::new([
        bash("echo waits; until [ -e go ]; do sleep 0.05; done; echo went-on"),
        says("끝까지 했습니다"),
    ])?;
    let Some(home) = home else { return Ok(()) };
    let mut shell = start(&home, &[])?;
    shell.until_shows("새 대화입니다");
    shell.write("기다렸다가 끝내 줘\r");
    shell.until_shows("waits");
    shell.kill(Signal::KILL);
    assert_eq!(shell.over().0, "137");
    drop(shell);

    // From the list, as one who does not know the id. The new session is the first line.
    let mut shell = start(&home, &["--resume"])?;
    shell.until_shows("기다렸다가 끝내 줘");
    shell.until_shows("실행 중");
    shell.write("\r");
    shell.until_shows("작업 중");
    fs::write(home.workspace().join("go"), "")?;
    shell.until_shows("끝까지 했습니다");
    assert!(shell.text().contains("went-on"), "{}", shell.text());
    end(shell);
    Ok(())
}

#[test]
fn cp12_crash_of_the_session_process_loses_the_conversation() -> Tried {
    let home = RealHome::new([says("첫 답입니다"), says("둘째 답입니다")])?;
    let Some(home) = home else { return Ok(()) };
    let mut shell = start(&home, &[])?;
    shell.until_shows("새 대화입니다");
    shell.write("첫 질문\r");
    shell.until_shows("첫 답입니다");
    shell.write("쓰던 글");
    shell.until_shows("쓰던 글");
    home.kill_sessions()?;
    shell.until_shows("연결 끊김");
    // What was typed stays, and Enter only connects.
    shell.write("\r");
    shell.until("connected again", |screen| {
        let text = screen.contents();
        text.contains("샌드박스 안") && text.contains("첫 답입니다") && text.contains("▸ 쓰던 글")
    });
    shell.write("\r");
    shell.until_shows("둘째 답입니다");
    end(shell);
    Ok(())
}

#[test]
fn cp11_new_build_cannot_open_the_session_of_the_old_one() -> Tried {
    let home = RealHome::new([bash("echo old-build; sleep 600"), says("새 빌드의 답")])?;
    let Some(home) = home else { return Ok(()) };
    let mut shell = start(&home, &[])?;
    shell.until_shows("새 대화입니다");
    shell.write("질문\r");
    shell.until_shows("old-build");
    // The run goes on without a UI, in the old build.
    let id = id_after_leaving(shell);
    home.rebuild()?;

    let mut shell = start(&home, &["--resume", &id])?;
    shell.until_shows("다른 빌드의 PieCrust가 이 세션을 돌리고 있습니다");
    // The picked answer leaves it alone.
    shell.write("\r");
    shell.until_shows("실행 중");
    shell.write(ESC);
    shell.until_shows("Enter를 누르면 다시 시작할지 묻습니다");
    shell.write("\r");
    shell.until_shows("이 세션을 돌리고 있습니다");
    shell.write(&format!("{DOWN}\r"));
    shell.until_shows("▸ 질문");
    shell.write("또 질문\r");
    shell.until_shows("새 빌드의 답");
    end(shell);
    Ok(())
}

#[test]
fn cp12_reason_why_no_session_starts_is_not_said() -> Tried {
    let Some(home) = RealHome::new([])? else {
        return Ok(());
    };
    // No node.
    let path = [("PATH", OsStr::new("/usr/bin:/bin"))];
    let mut shell = start_in(&home, &[], &home.workspace(), &path)?;
    shell.until_shows("PATH에 node가 없습니다");
    shell.until_shows("세션을 열지 못했습니다");
    // The list needs no session process.
    shell.write(CTRL_S);
    shell.until_shows("저장된 세션이 없습니다");
    shell.write(CTRL_D);
    assert_eq!(shell.ended().0, "0");

    // An agent in the home would reach everything there.
    let mut shell = start_in(&home, &["."], home.path(), &[])?;
    shell.until_shows("세션을 열지 못했습니다");
    shell.write(CTRL_D);
    assert_eq!(shell.ended().0, "0");
    // Without a folder it opens the list there.
    let mut shell = start_in(&home, &[], home.path(), &[])?;
    shell.until_shows("저장된 세션이 없습니다");
    shell.write(CTRL_D);
    assert_eq!(shell.ended().0, "0");

    // What was typed on the command line is answered on the normal screen.
    let said = |arguments: &[&str]| -> std::io::Result<(String, String)> {
        let mut shell = start(&home, arguments)?;
        let (status, raw) = shell.over();
        let raw = String::from_utf8_lossy(&raw).into_owned();
        assert!(!raw.contains("[?1049h"), "{raw}");
        Ok((status, raw))
    };
    let (status, raw) = said(&["없는-폴더"])?;
    assert!(
        status == "1" && raw.contains("그런 폴더가 없습니다"),
        "{raw}"
    );
    let (status, raw) = said(&["--version"])?;
    let version = concat!("piecrust ", env!("CARGO_PKG_VERSION"));
    assert!(status == "0" && raw.contains(version), "{raw}");
    fs::remove_file(home.path().join("bin/piecrust-session"))?;
    let (status, raw) = said(&[])?;
    assert!(status == "1" && raw.contains("piecrust-session"), "{raw}");
    Ok(())
}
