//! `piecrust` as the user starts it, in a real terminal, with the real session process, the real
//! sandbox and the real pi. Only the home, the key and the model are made up.
#![cfg(unix)]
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
use std::time::{Duration, Instant};

use piecrust_testkit::{Block, RealHome, Reply, Shell, Signal, report_times};

type Tried = Result<(), Box<dyn Error>>;

const ESC: &str = "\u{1b}";
const CTRL_D: &str = "\u{4}";
const CTRL_N: &str = "\u{e}";
const CTRL_Y: &str = "\u{19}";
const CTRL_HOME: &str = "\u{1b}[1;5H";
const PAGE_DOWN: &str = "\u{1b}[6~";
const CTRL_S: &str = "\u{13}";
const CTRL_T: &str = "\u{14}";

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
    shell.agree("세션 종료");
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
    shell.until_shows("새 세션입니다");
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

/// Answers the question on the screen when it takes a yes. A key that comes with the first frame
/// is not for it.
fn answer(shell: &mut Shell, key: &str) {
    shell.until_bright("Ctrl+Y");
    shell.write(key);
}

#[test]
fn cp13_push_or_host_command_does_not_wait_for_the_answer_in_the_terminal() -> Tried {
    let host = |program, arguments| {
        let input = format!(
            r#"{{"program":"{program}","arguments":[{arguments}],"directory":"workspace"}}"#
        );
        Reply::Message(vec![Block::tool("host_command", input)])
    };
    let home = RealHome::new([
        bash("git commit -q --allow-empty -m next && git push origin main 2>&1"),
        host("touch", r#""../ran","a b""#),
        host("touch", r#""../refused""#),
        host("sh", r#""-c","echo > ../running; sleep 600""#),
        says("다음 일을 합니다"),
    ])?;
    let Some(home) = home else { return Ok(()) };
    let _github = home.on_github()?;
    let [old, _] = home.main()?;
    let mut shell = start(&home, &[])?;
    shell.until_shows("새 세션입니다");
    shell.write("push하고 나서 밖에서도 해 줘\r");
    shell.until_shows("원격 브랜치를 새 커밋으로 옮길까요?");
    let [server, new] = home.main()?;
    assert_eq!(server, old, "before the yes");
    for text in ["PieCrust 승인 · git push", old.trim(), new.trim()] {
        shell.until_shows(text);
    }
    answer(&mut shell, CTRL_Y);

    // The next question comes over the news of the last one.
    shell.until_shows("샌드박스 밖에서 이 명령을 실행할까요?");
    assert_eq!(home.main()?, [new.clone(), new]);
    shell.until_shows("인수 2/2");
    assert!(!home.path().join("ran").exists(), "before the yes");
    shell.write(PAGE_DOWN);
    answer(&mut shell, CTRL_Y);
    shell.until_shows("../refused");
    assert!(home.path().join("ran").exists());
    assert!(home.workspace().join("a b").exists());
    answer(&mut shell, CTRL_N);
    shell.until_shows("sleep 600");
    shell.write(PAGE_DOWN);
    answer(&mut shell, CTRL_Y);
    shell.until_shows("시간 제한이 없으니");
    home.until_there("running")?;
    shell.write(ESC);
    shell.until_shows("끝내는 중 · 호스트 명령");
    shell.until("the run stopped", |screen| {
        !screen.contents().contains("작업 중") && !screen.contents().contains("멈추는 중")
    });
    assert!(!home.path().join("refused").exists());
    shell.write(CTRL_HOME);
    shell.until_shows("승인함 · git push · main");
    shell.write(PAGE_DOWN);
    shell.until_shows("거부함 · 호스트 명령");
    shell.write("계속\r");
    shell.until_shows("다음 일을 합니다");
    end(shell);
    Ok(())
}

#[test]
fn cp13_command_of_the_user_pushes_without_a_yes_in_the_terminal() -> Tried {
    let home = RealHome::new([])?;
    let Some(home) = home else { return Ok(()) };
    let _github = home.on_github()?;
    let [old, _] = home.main()?;
    let mut shell = start(&home, &[])?;
    shell.until_shows("새 세션입니다");
    // The quotes keep the last word apart from the one in the command on the screen.
    shell.write("!git commit -q --allow-empty -m typed && git push origin main && echo pu''shed\r");
    shell.until_shows("PieCrust 승인 · git push");
    let [server, new] = home.main()?;
    assert_eq!(server, old, "before the yes");
    answer(&mut shell, CTRL_Y);
    shell.until_shows("pushed");
    assert_eq!(home.main()?, [new.clone(), new]);
    end(shell);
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
    shell.until_shows("새 세션입니다");
    shell.write("기다렸다가 끝내 줘\r");
    shell.until_shows("waits");
    shell.kill(Signal::KILL);
    assert_eq!(shell.over().0, "137");
    drop(shell);

    // From the list, as one who does not know the id. The new session is the first line.
    let mut shell = start(&home, &["--resume"])?;
    shell.until_shows("기다렸다가 끝내 줘");
    shell.until_shows("열려 있음");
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
    shell.until_shows("새 세션입니다");
    shell.write("첫 질문\r");
    shell.until_shows("첫 답입니다");
    shell.write("쓰던 글");
    shell.until_shows("쓰던 글");
    home.kill_sessions("첫 답입니다")?;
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
    shell.until_shows("새 세션입니다");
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
    shell.agree("세션을 끝내고 다시 시작");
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
    assert!(status == "0", "{raw}");
    // What the build was made of.
    for line in [
        concat!("piecrust ", env!("CARGO_PKG_VERSION")),
        "commit not recorded in a debug build",
        "protocol ",
        "pi 1.10.0",
        "rune 770d5997031ed8b092f0b4903035e06f94d26528",
    ] {
        assert!(raw.contains(line), "{line}: {raw}");
    }
    fs::remove_file(home.path().join("bin/piecrust-session"))?;
    let (status, raw) = said(&[])?;
    assert!(status == "1" && raw.contains("piecrust-session"), "{raw}");
    Ok(())
}

/// From the start of the program to what the user can work with.
#[test]
fn budget_report_start_and_attach() -> Tried {
    const TURNS: usize = 40;
    let line = "긴 답의 한 줄입니다. English as well.\n\n".repeat(200);
    let answer = |turn| says(Box::leak(format!("{line}끝 {turn}.").into_boxed_str()));
    let home = RealHome::new((0..TURNS).map(answer))?;
    let Some(home) = home else { return Ok(()) };
    let begin = |arguments: &[&str], shows: &[&str]| -> std::io::Result<(Shell, Vec<Duration>)> {
        let begun = Instant::now();
        let mut shell = start(&home, arguments)?;
        let mut times = Vec::new();
        for text in shows {
            shell.until_shows(text);
            times.push(begun.elapsed());
        }
        Ok((shell, times))
    };
    let mut alone = Vec::new();
    for _ in 0..10 {
        let begun = Instant::now();
        start(&home, &["--version"])?.over();
        alone.push(begun.elapsed());
    }
    report_times("TUI: --version, with the shell around it", alone);
    let (mut first, mut ready) = (Vec::new(), Vec::new());
    for _ in 0..8 {
        let (shell, times) = begin(&[], &["PieCrust", "샌드박스 안"])?;
        first.push(times[0]);
        ready.push(times[1]);
        end(shell);
    }
    report_times("TUI: start to the first frame", first);
    report_times("TUI: start to a new session", ready);
    let (mut shell, _) = begin(&[], &["샌드박스 안"])?;
    let mut answers = Vec::new();
    for turn in 0..TURNS {
        shell.write(&format!("질문 {turn}"));
        shell.until_shows(&format!("질문 {turn}"));
        let begun = Instant::now();
        shell.write("\r");
        shell.until_shows(&format!("끝 {turn}."));
        answers.push(begun.elapsed());
    }
    report_times("TUI: Enter to the end of an answer of 10 KB", answers);
    let last = format!("끝 {}.", TURNS - 1);
    let id = id_after_leaving(shell);
    let (mut again, mut attached) = (Vec::new(), Vec::new());
    // Its process ends when its last UI goes, and the next UI waits for that.
    for _ in 0..8 {
        let (shell, times) = begin(&["--resume", &id], &[&last])?;
        again.push(times[0]);
        id_after_leaving(shell);
    }
    report_times(
        "TUI: start to a session that was left just now, 40 turns",
        again,
    );
    let (stays, _) = begin(&["--resume", &id], &[&last])?;
    for _ in 0..8 {
        let (shell, times) = begin(&["--resume", &id], &[&last])?;
        attached.push(times[0]);
        id_after_leaving(shell);
    }
    report_times("TUI: start to a session that runs, 40 turns", attached);
    id_after_leaving(stays);
    let (mut shown, mut resumed) = (Vec::new(), Vec::new());
    for _ in 0..5 {
        end(begin(&["--resume", &id], &[&last])?.0);
        let (shell, times) = begin(&["--resume", &id], &[&last, "샌드박스 안"])?;
        shown.push(times[0]);
        resumed.push(times[1]);
        id_after_leaving(shell);
    }
    report_times(
        "TUI: start to the words of a session that was over, 40 turns",
        shown,
    );
    report_times("TUI: start to that session ready", resumed);
    Ok(())
}
