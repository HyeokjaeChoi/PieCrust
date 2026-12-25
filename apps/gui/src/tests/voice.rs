//! Voice input in the window, with shell scripts in the place of the recorder and whisper.

use std::thread;
use std::time::Instant;

use piecrust_client::approval::Event as Decision;
use piecrust_client::voice::Dictation;
use piecrust_testkit::{FakeVoice, fixtures};

use super::*;

impl Ui {
    /// Frames until the window has it. What hears runs beside the window.
    fn until(&mut self, what: &str, has: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.settle();
            if has(self) {
                return;
            }
            assert!(Instant::now() < deadline, "{what}: {:#?}", self.texts());
            thread::park_timeout(Duration::from_millis(10));
        }
    }

    /// Listening, and the recorder has had the time to write.
    fn listens(&mut self) {
        self.until("listening", |ui| ui.shows("듣는 중"));
        thread::park_timeout(Duration::from_millis(300));
    }

    /// Frames for this long.
    fn pass(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.settle();
            thread::park_timeout(Duration::from_millis(10));
        }
    }
}

#[test]
fn issue_73_gui_dictated_words_are_sent_or_cannot_be_taken_back() {
    let voice = FakeVoice::new("gui-words", "테스트를 돌려 줘");
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.write("cargo");
    ui.click("button", "받아쓰기");
    ui.listens();
    // Enter ends the recording and sends nothing.
    ui.press(Key::Enter);
    ui.until("the words", |ui| ui.window.state.draft().contains("돌려"));
    assert_eq!(ui.window.state.draft(), "cargo 테스트를 돌려 줘 ");
    assert_eq!(ui.sent(), []);
    ui.chord(Key::Command('z'), COMMAND);
    assert_eq!(ui.window.state.draft(), "cargo");
}

#[test]
fn issue_73_gui_escape_stops_the_run_in_place_of_the_recording() {
    let voice = FakeVoice::new("gui-escape", "버릴 말");
    let mut ui = Ui::after(USUAL, fixtures::stream_without_breaks(3));
    ui.window.state.listens(Some(voice.dictation()));
    ui.chord(
        Key::Command('r'),
        Mods {
            shift: true,
            ..COMMAND
        },
    );
    ui.listens();
    ui.press(Key::Escape);
    assert!(!ui.shows("듣는 중"));
    assert_eq!(ui.sent(), []);
    assert_eq!(ui.window.state.draft(), "");
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), [Command::Abort(0)]);
}

#[test]
fn issue_73_gui_without_voice_input_does_not_say_why() {
    // Neither a helper beside the test program nor settings in this home.
    let mut ui = Ui::new(USUAL);
    let home = std::env::temp_dir().join("piecrust-no-voice");
    ui.window.state.listens(Some(Dictation::new(&home)));
    ui.click("button", "받아쓰기");
    assert!(ui.shows("음성 입력"));
    ui.click("button", "닫기");
    assert!(!ui.shows("음성 입력"));
}

#[test]
fn issue_73_gui_question_that_comes_while_recording_is_answered_by_the_words() {
    let voice = FakeVoice::new("gui-asked", "테스트를 돌려 줘");
    let mut ui = Ui::after(USUAL, fixtures::stream_without_breaks(1));
    ui.window.state.listens(Some(voice.dictation()));
    ui.click("button", "받아쓰기");
    ui.listens();
    ui.events([Event::Asked {
        id: "q1".into(),
        question: "어느 쪽을 고칠까요?".into(),
        choices: Vec::new(),
    }]);
    ui.press(Key::Enter);
    ui.until("the words", |ui| ui.window.state.draft().contains("돌려"));
    ui.press(Key::Enter);
    let sent = ui.sent();
    assert!(
        !matches!(sent.as_slice(), [Command::Reply { .. }]),
        "{sent:?}"
    );
}

#[test]
fn issue_73_gui_enter_right_after_the_words_sends_nothing() {
    let voice = FakeVoice::new("gui-held", "rm -rf build 를 실행해 줘");
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.click("button", "받아쓰기");
    ui.listens();
    ui.press(Key::Enter);
    ui.until("the words", |ui| ui.window.state.draft().contains("rm"));
    // Nobody has read them yet.
    let shift = Mods {
        shift: true,
        ..Mods::NONE
    };
    ui.press(Key::Enter);
    ui.chord(Key::Enter, COMMAND);
    ui.chord(
        Key::Enter,
        Mods {
            shift: true,
            ..COMMAND
        },
    );
    assert_eq!(ui.sent(), []);
    // A break of the line is no send.
    assert!(!ui.window.state.draft().contains('\n'));
    ui.chord(Key::Enter, shift);
    assert!(ui.window.state.draft().contains('\n'));
    assert_eq!(ui.sent(), []);
    ui.pass(Duration::from_millis(1100));
    ui.press(Key::Enter);
    let sent = ui.sent();
    assert!(
        matches!(sent.as_slice(), [Command::Submit { .. }]),
        "{sent:?}"
    );
}

#[test]
fn issue_73_gui_words_that_came_under_an_approval_wait_for_enter() {
    let voice = FakeVoice::new("gui-card", "들은 데까지");
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.click("button", "받아쓰기");
    ui.listens();
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    // The card stays longer than the hold.
    ui.pass(Duration::from_millis(1500));
    ui.update(Update::Approval(Decision::Approved(question.id)));
    ui.until("the words", |ui| ui.window.state.draft().contains("들은"));
    // The yes itself makes the window ask for the jobs.
    drop(ui.sent());
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("저절로 끝났습니다"), "{:#?}", ui.texts());
}

#[test]
fn issue_73_gui_recording_goes_when_a_page_covers_the_conversation() {
    let voice = FakeVoice::new("gui-hidden", "가려진 채 들은 말");
    let mut ui = Ui::new(SMALL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.click("button", "받아쓰기");
    ui.listens();
    ui.chord(Key::Command('b'), COMMAND);
    // Nothing starts where the conversation is not drawn.
    ui.chord(
        Key::Command('r'),
        Mods {
            shift: true,
            ..COMMAND
        },
    );
    ui.press(Key::Escape);
    ui.pass(Duration::from_millis(500));
    assert!(!ui.shows("듣는 중"), "{:#?}", ui.texts());
    assert!(ui.shows("가려져"), "{:#?}", ui.texts());
    assert_eq!(ui.window.state.draft(), "");
}

#[test]
fn issue_73_gui_recording_goes_when_a_dialog_covers_the_conversation() {
    let voice = FakeVoice::new("gui-dialog", "가려진 채 들은 말");
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.click("button", "받아쓰기");
    ui.listens();
    ui.chord(Key::Command('/'), COMMAND);
    ui.pass(Duration::from_millis(500));
    ui.press(Key::Escape);
    assert!(!ui.shows("듣는 중"), "{:#?}", ui.texts());
    assert!(ui.shows("가려져"), "{:#?}", ui.texts());
    assert_eq!(ui.window.state.draft(), "");
}
