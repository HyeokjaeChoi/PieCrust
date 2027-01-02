//! The window with the real session process, the real sandbox and the real pi. Only the home, the
//! key and the model are made up, and nothing is drawn on a display.
#![expect(
    clippy::disallowed_methods,
    reason = "the test looks at the files that the agent made, and the UI opens none"
)]

use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use piecrust_client::connect;
use piecrust_testkit::{RealHome, Reply, Shell};

use super::*;
use crate::app::real_desk;

type Tried = Result<(), Box<dyn Error>>;

/// What has not come by now never will.
const PATIENCE: Duration = Duration::from_secs(30);

struct Real {
    ui: Ui,
    /// The window sleeps until this comes.
    woken: Receiver<()>,
    ended: Receiver<()>,
}

impl Deref for Real {
    type Target = Ui;

    fn deref(&self) -> &Ui {
        &self.ui
    }
}

impl DerefMut for Real {
    fn deref_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }
}

impl Real {
    fn start(home: &RealHome, open: Option<Open>) -> Self {
        let config = home.config();
        let (inbox, forward) = Inbox::new();
        let (wake, woken) = sync_channel(1);
        // Before rune brings one that does nothing. A full channel is a window that is awake.
        inbox.open(Arc::new(move || _ = wake.try_send(())));
        let (desk, ended) = real_desk(forward, move |open| connect(config.clone(), open), open);
        let window = test_window(inbox, desk, None, Rc::new(|_| {}), None)
            .headless_runtime(USUAL, Env::new(false, 1.0));
        let ui = Ui {
            size: USUAL,
            window,
            updates: sync_channel(1).0,
            links: Links::default(),
            outside: Rc::default(),
            clicks: Box::new(|_| {}),
            keys: Arc::default(),
            answers: 0,
        };
        Self { ui, woken, ended }
    }

    fn new(home: &RealHome) -> Self {
        let mut ui = Self::start(home, Some(Open::New(home.workspace())));
        ui.until_shows("ws에서 무엇을 할까요?");
        ui
    }

    fn until(&mut self, what: &str, holds: impl Fn(&Ui) -> bool) {
        loop {
            self.ui.settle();
            if holds(&self.ui) {
                return;
            }
            let woken = self.woken.recv_timeout(PATIENCE);
            assert!(woken.is_ok(), "never: {what}\n{:#?}", self.ui.texts());
        }
    }

    fn until_shows(&mut self, text: &str) {
        self.until(text, |ui| ui.shows(text));
    }

    fn say(&mut self, prompt: &str) {
        self.write(prompt);
        self.press(Key::Enter);
    }

    fn end(&mut self) {
        self.choose("세션 끝내기…");
        self.click("button", "끝내기");
        self.until_shows("끝난 세션입니다");
    }

    /// Closes the window.
    fn leave(self) {
        let Self { ui, ended, .. } = self;
        drop(ui);
        let end = ended.recv_timeout(PATIENCE);
        assert_eq!(end, Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
    }
}

fn bash(command: &str) -> Reply {
    let input = format!("{{\"command\":\"{command}\"}}");
    Reply::Message(vec![piecrust_testkit::Block::tool("bash", input)])
}

fn says(words: &'static str) -> Reply {
    Reply::Message(vec![piecrust_testkit::Block::Text(words)])
}

#[test]
fn cp12_gui_user_cannot_work_with_the_agent_in_the_window() -> Tried {
    let home = RealHome::new([
        bash("echo made > made.txt && echo out-of-the-tool"),
        says("파일을 만들었습니다"),
        bash("echo busy; sleep 600"),
        says("다시 이어갑니다"),
    ])?;
    let Some(home) = home else { return Ok(()) };
    let mut ui = Real::new(&home);
    assert!(ui.shows("샌드박스 안"));
    ui.say("파일을 만들어 줘");
    ui.until_shows("파일을 만들었습니다");
    let made = fs::read_to_string(home.workspace().join("made.txt"))?;
    assert_eq!(made, "made\n");
    // A new file that git has never seen, compared by the real git in its sandbox.
    let icon = "바뀐 내용, 파일 1개";
    ui.until("the icon says so", |ui| {
        ui.names("button").iter().any(|name| name == icon)
    });
    ui.click("button", icon);
    ui.until_shows("파일 1개 · 추가 1줄 · 삭제 0줄");
    assert!(
        ui.names("listitem")
            .contains(&"1번째 줄, 추가: made".into())
    );
    ui.press(Key::Escape);

    ui.say("오래 걸리는 일");
    ui.until_shows("sleep 600");
    ui.until("it runs", |ui| {
        ui.names("button")
            .iter()
            .any(|name| name.contains("sleep 600") && name.contains("실행 중"))
    });
    ui.press(Key::Escape);
    ui.until("the run stopped", |ui| {
        !ui.shows("작업 중") && !ui.shows("멈추는 중")
    });
    // Nothing runs now, so the same key says so.
    ui.press(Key::Escape);
    assert!(ui.shows("멈출 작업이 없습니다"));
    ui.leave();

    // From the list, as one who does not know the id.
    let mut ui = Real::start(&home, None);
    let ours = |ui: &Ui| {
        let names = ui.names("button").into_iter();
        names
            .into_iter()
            .find(|name| name.starts_with("파일을 만들어 줘,"))
    };
    ui.until("the session is in the list", |ui| ours(ui).is_some());
    let name = ours(&ui).unwrap();
    ui.click("button", &name);
    ui.until_shows("파일을 만들었습니다");
    ui.say("계속");
    ui.until_shows("다시 이어갑니다");
    ui.end();
    ui.leave();
    assert_eq!(home.model.unused(), 0);
    Ok(())
}

#[test]
fn cp12_gui_closed_window_takes_the_run_with_it() -> Tried {
    let home = RealHome::new([
        bash("until [ -e go ]; do sleep 0.05; done; echo went-on"),
        says("끝까지 했습니다"),
    ])?;
    let Some(home) = home else { return Ok(()) };
    let mut ui = Real::new(&home);
    ui.say("기다렸다가 끝내 줘");
    ui.until_shows("until [ -e go ]");
    let id = ui.window.state.session().unwrap().to_owned();
    ui.leave();

    let mut ui = Real::start(&home, Some(Open::Existing(id)));
    ui.until_shows("작업 중");
    assert!(!ui.shows("끝까지 했습니다"));
    fs::write(home.workspace().join("go"), "")?;
    ui.until_shows("끝까지 했습니다");
    ui.end();
    Ok(())
}

#[test]
fn cp13_gui_push_or_host_command_does_not_wait_for_the_answer() -> Tried {
    let host = |program, arguments| {
        let input = format!(
            r#"{{"program":"{program}","arguments":[{arguments}],"directory":"workspace"}}"#
        );
        Reply::Message(vec![piecrust_testkit::Block::tool("host_command", input)])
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
    let mut ui = Real::new(&home);
    ui.say("push하고 나서 밖에서도 해 줘");
    ui.until_shows("원격 브랜치를 새 커밋으로 옮길까요?");
    let [server, new] = home.main()?;
    assert_eq!(server, old, "before the yes");
    assert!(ui.shows(old.trim()) && ui.shows(new.trim()));
    let answer = |ui: &mut Real, name: &str| {
        // To the end: where `sh` is a link, a question has a line more than the window shows.
        for _ in 0..4 {
            ui.press(Key::PageDown);
        }
        ui.seconds(3);
        ui.click("button", name);
    };
    answer(&mut ui, "push 보내기");

    ui.until("the next question", |ui| {
        ui.is_asking() && ui.shows("인수 2/2")
    });
    assert_eq!(home.main()?, [new.clone(), new]);
    assert!(!home.path().join("ran").exists(), "before the yes");
    answer(&mut ui, "밖에서 한 번 실행");
    ui.until("the next question", |ui| {
        ui.is_asking() && ui.shows("../refused")
    });
    assert!(home.path().join("ran").exists());
    assert!(home.workspace().join("a b").exists());
    answer(&mut ui, "거부");
    ui.until("the last question", |ui| {
        ui.is_asking() && ui.shows("sleep 600")
    });
    answer(&mut ui, "밖에서 한 번 실행");
    ui.until_shows("시간 제한이 없으니");
    home.until_there("running")?;
    ui.press(Key::Escape);
    ui.until_shows("끝내는 중 · 호스트 명령");
    ui.until("the run stopped", |ui| {
        !ui.shows("작업 중") && !ui.shows("멈추는 중")
    });
    assert!(!home.path().join("refused").exists());
    for text in ["승인함 · git push · main", "거부함 · 호스트 명령"] {
        assert!(ui.shows(text), "{:#?}", ui.texts());
    }
    ui.say("계속");
    ui.until_shows("다음 일을 합니다");
    ui.end();
    Ok(())
}

#[test]
fn cp13_gui_command_of_the_user_pushes_without_a_yes() -> Tried {
    let home = RealHome::new([])?;
    let Some(home) = home else { return Ok(()) };
    let _github = home.on_github()?;
    let [old, _] = home.main()?;
    let mut ui = Real::new(&home);
    // The quotes keep the last word apart from the one in the command on the screen.
    ui.say("!git commit -q --allow-empty -m typed && git push origin main && echo pu''shed");
    ui.until_shows("원격 브랜치를 새 커밋으로 옮길까요?");
    let [server, new] = home.main()?;
    assert_eq!(server, old, "before the yes");
    for _ in 0..4 {
        ui.press(Key::PageDown);
    }
    ui.seconds(3);
    ui.click("button", "push 보내기");
    ui.until_shows("pushed");
    assert_eq!(home.main()?, [new.clone(), new]);
    ui.end();
    Ok(())
}

#[test]
fn cp12_gui_crash_of_the_session_process_loses_the_conversation() -> Tried {
    let home = RealHome::new([says("첫 답입니다"), says("둘째 답입니다")])?;
    let Some(home) = home else { return Ok(()) };
    let mut ui = Real::new(&home);
    ui.say("첫 질문");
    ui.until_shows("첫 답입니다");
    ui.write("쓰던 글");
    home.kill_sessions("첫 답입니다")?;
    ui.until_shows("연결 끊김");
    ui.click("button", "다시 연결");
    ui.until("connected again", |ui| {
        ui.shows("샌드박스 안") && ui.shows("첫 답입니다")
    });
    assert_eq!(ui.window.state.draft(), "쓰던 글");
    ui.click("button", "보내기");
    ui.until_shows("둘째 답입니다");
    ui.end();
    Ok(())
}

#[test]
fn cp12_two_uis_of_one_session_differ_or_one_cannot_end_it() -> Tried {
    let home = RealHome::new([
        bash("echo out-of-the-tool"),
        says("창에서 물은 답"),
        says("터미널에서 물은 답"),
    ])?;
    let Some(home) = home else { return Ok(()) };
    let program = home.product("piecrust")?;
    let mut ui = Real::new(&home);
    let id = ui.window.state.session().unwrap().to_owned();
    let terminal = || {
        let environment = [("HOME", OsStr::new(home.path()))];
        let arguments = ["--resume", &id];
        Shell::run(&program, &arguments, &home.workspace(), &environment)
    };
    let mut shell = terminal();
    shell.until_shows("새 세션입니다");
    ui.say("창에서 묻습니다");
    for shown in ["▸ 창에서 묻습니다", "out-of-the-tool", "창에서 물은 답"] {
        shell.until_shows(shown);
    }
    ui.until_shows("창에서 물은 답");
    shell.write("터미널에서 묻습니다\r");
    shell.until_shows("터미널에서 물은 답");
    ui.until_shows("터미널에서 물은 답");
    assert!(ui.shows("터미널에서 묻습니다") && ui.shows("echo out-of-the-tool"));

    // The terminal ends it, and the window can go on with it.
    shell.write("/종료\r");
    shell.until_shows("이 세션을 끝낼까요?");
    shell.agree("세션 종료");
    shell.until_shows("끝난 세션입니다");
    ui.until_shows("끝난 세션입니다");
    shell.write("\u{4}");
    assert_eq!(shell.ended().0, "0");
    ui.click("button", "이어서 하기");
    ui.until_shows("샌드박스 안");
    assert!(ui.shows("터미널에서 물은 답"));

    // And the other way round.
    let mut shell = terminal();
    shell.until_shows("터미널에서 물은 답");
    shell.until_shows("샌드박스 안");
    ui.end();
    shell.until_shows("끝난 세션입니다");
    shell.write("\u{4}");
    assert_eq!(shell.ended().0, "0");
    assert_eq!(home.model.unused(), 0);
    Ok(())
}
