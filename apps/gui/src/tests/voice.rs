//! Voice input in the window, with shell scripts in the place of the recorder and whisper.

use std::thread;
use std::time::Instant;

use piecrust_client::voice::Dictation;
use piecrust_testkit::FakeVoice;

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
