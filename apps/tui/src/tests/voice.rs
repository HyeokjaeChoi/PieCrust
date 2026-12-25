//! Voice input in the terminal, with shell scripts in the place of the recorder and whisper.

use std::thread;
use std::time::{Duration, Instant};

use piecrust_client::approval::Event as Decision;
use piecrust_testkit::{FakeVoice, fixtures};

use super::*;

impl Ui {
    /// Turns of the loop until the screen has it. What hears runs beside the UI.
    fn until(&mut self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.app.tick(Instant::now());
            self.draw();
            if self.screen().contains(text) {
                return;
            }
            assert!(Instant::now() < deadline, "{text}: {}", self.screen());
            thread::park_timeout(Duration::from_millis(10));
        }
    }

    fn dictate(&mut self) {
        self.write("/받아쓰기");
        self.key(KeyCode::Enter, NONE);
        self.listens();
    }

    /// Listening, and the recorder has had the time to write.
    fn listens(&mut self) {
        self.until("듣는 중");
        thread::park_timeout(Duration::from_millis(300));
    }

    /// Turns of the loop for this long.
    fn pass(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.app.tick(Instant::now());
            self.draw();
            thread::park_timeout(Duration::from_millis(10));
        }
    }
}

fn hearing(voice: &FakeVoice, events: impl IntoIterator<Item = Event>) -> Ui {
    let mut ui = Ui::after(80, 24, events);
    ui.app.listens(Some(voice.dictation()));
    ui
}

#[test]
fn issue_73_dictated_words_are_sent_or_cannot_be_taken_back() {
    let voice = FakeVoice::new("tui-words", "테스트를 돌려 줘");
    let mut ui = hearing(&voice, []);
    ui.dictate();
    // The input stays what it is while the recording runs.
    ui.write("cargo");
    // Enter ends the recording and sends nothing.
    ui.key(KeyCode::Enter, NONE);
    ui.until("▸ cargo 테스트를 돌려 줘");
    assert_eq!(ui.sent(), []);
    ui.ctrl('z');
    // There is nothing to fetch, and asking for it sends nothing either.
    ui.ctrl('c');
    ui.write("/받아쓰기 받기");
    ui.key(KeyCode::Enter, NONE);
    assert!(
        ui.screen().contains("받을 음성 모델이 없습니다"),
        "{}",
        ui.screen()
    );
    ui.ctrl('c');
    ui.write("cargo");
    assert!(ui.screen().contains("▸ cargo"));
    assert!(!ui.screen().contains("돌려"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
}

#[test]
fn issue_73_escape_stops_the_run_in_place_of_the_recording() {
    let voice = FakeVoice::new("tui-escape", "버릴 말");
    let mut ui = hearing(&voice, fixtures::stream_without_breaks(3));
    ui.dictate();
    ui.key(KeyCode::Esc, NONE);
    assert!(!ui.screen().contains("듣는 중"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), [Command::Abort(0)]);
}

#[test]
fn issue_73_recording_goes_on_behind_an_approval_or_another_page() {
    let voice = FakeVoice::new("tui-covered", "들은 데까지");
    let mut ui = hearing(&voice, []);
    ui.dictate();
    // The card takes the keys. What was said until then is not lost.
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    ui.app.tick(Instant::now());
    ui.update(Update::Approval(Decision::Approved(question.id)));
    ui.until("▸ 들은 데까지");
    // Going elsewhere throws a recording away.
    ui.ctrl('z');
    ui.dictate();
    ui.ctrl('s');
    ui.app.tick(Instant::now());
    assert_eq!(ui.app.next_change(), None);
}

#[test]
fn issue_73_question_that_comes_while_recording_is_answered_by_the_words() {
    let voice = FakeVoice::new("tui-asked", "테스트를 돌려 줘");
    let mut ui = hearing(&voice, fixtures::stream_without_breaks(1));
    ui.dictate();
    ui.events([Event::Asked {
        id: "q1".into(),
        question: "어느 쪽을 고칠까요?".into(),
        choices: Vec::new(),
    }]);
    ui.key(KeyCode::Enter, NONE);
    ui.until("▸ 테스트를 돌려 줘");
    ui.key(KeyCode::Enter, NONE);
    let sent = ui.sent();
    assert!(
        !matches!(sent.as_slice(), [Command::Reply { .. }]),
        "{sent:?}"
    );
}

#[test]
fn issue_73_enter_right_after_the_words_sends_nothing() {
    let voice = FakeVoice::new("tui-held", "rm -rf build 를 실행해 줘");
    let mut ui = hearing(&voice, []);
    ui.dictate();
    ui.key(KeyCode::Enter, NONE);
    ui.until("▸ rm -rf build");
    // Nobody has read them yet. Tab sends too while a run goes on.
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Tab, NONE);
    assert_eq!(ui.sent(), []);
    ui.pass(Duration::from_millis(1100));
    ui.key(KeyCode::Enter, NONE);
    let sent = ui.sent();
    assert!(
        matches!(sent.as_slice(), [Command::Submit { .. }]),
        "{sent:?}"
    );
}

#[test]
fn issue_73_words_that_came_under_an_approval_wait_for_enter() {
    let voice = FakeVoice::new("tui-card", "들은 데까지");
    let mut ui = hearing(&voice, []);
    ui.dictate();
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    // The card stays longer than the hold.
    ui.pass(Duration::from_millis(1500));
    ui.update(Update::Approval(Decision::Approved(question.id)));
    ui.until("▸ 들은 데까지");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    assert!(ui.screen().contains("저절로 끝났습니다"), "{}", ui.screen());
}

#[test]
fn issue_73_ctrl_c_ends_the_recording_first() {
    let voice = FakeVoice::new("tui-interrupt", "버릴 말");
    let mut ui = hearing(&voice, fixtures::stream_without_breaks(3));
    ui.dictate();
    ui.ctrl('c');
    assert!(!ui.screen().contains("듣는 중"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
    ui.ctrl('c');
    assert_eq!(ui.sent(), [Command::Abort(0)]);
}

#[test]
fn issue_73_a_recording_that_another_page_ends_is_told() {
    let voice = FakeVoice::new("tui-left", "버릴 말");
    let mut ui = hearing(&voice, []);
    ui.dictate();
    ui.ctrl('s');
    ui.pass(Duration::from_millis(100));
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.screen().contains("가려져"), "{}", ui.screen());
}
