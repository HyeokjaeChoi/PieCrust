//! The notes that the user keeps. A button of theirs means what was on the screen when the user
//! saw it.

use piecrust_client::memory::{Memory, Remember};
use piecrust_testkit::replay::found;

use super::*;

const LIST: Ask = Ask::Memory(Remember::List);

impl Ui {
    /// The window with the notes open over these proposals, long enough that a button counts.
    fn noting(size: (f32, f32), proposals: &[&str]) -> Self {
        let mut ui = Self::after(size, fixtures::remembering(proposals));
        ui.memory_key();
        assert!(ui.shows("기억을 읽는 중입니다"));
        assert_eq!(ui.asked(), [Remember::List]);
        ui.update(Update::Found(LIST, found(&LIST)));
        ui.seconds(2);
        ui
    }

    fn memory_key(&mut self) {
        let mods = Mods {
            shift: true,
            ..COMMAND
        };
        self.chord(Key::Command('m'), mods);
    }

    /// What was asked about the notes since the last time.
    fn asked(&self) -> Vec<Remember> {
        let sent = self.sent().into_iter();
        sent.filter_map(|command| match command {
            Command::Ask(Ask::Memory(asked)) => Some(asked),
            _ => None,
        })
        .collect()
    }

    /// The notes change, and only a tenth of a second goes by.
    fn notes_now(&mut self, found: Result<Memory, Text>) {
        let update = Update::Found(LIST, Found::Memory(found));
        self.updates.try_send(Some(update)).unwrap();
        for _ in 0..6 {
            self.frame(PresentedOutcome::Presented(None));
        }
    }

    fn click_quickly(&mut self, name: &str) {
        self.window.click_by_role("button", name);
        for _ in 0..3 {
            self.frame(PresentedOutcome::Presented(None));
        }
    }
}

#[test]
fn cp17_gui_kept_text_is_not_what_was_shown() {
    let link = "[문서](https://example.com) **굵게** <b>x</b>";
    // The transcript sees the JSON, so what it escapes is made safe to draw only here.
    let hidden = "a\u{200b}b";
    // The narrow one is high enough that both buttons are in sight.
    for size in [WIDE, (SMALL.0, 1400.0)] {
        let mut ui = Ui::noting(size, &[link, hidden]);
        // As a whole text of its own: the names of the buttons hold the words too.
        assert!(ui.texts().contains(&link.to_owned()));
        assert!(ui.texts().contains(&"a\u{fffd}b".to_owned()));
        assert_eq!(ui.names("link"), Vec::<String>::new());
        ui.click("button", &format!("저장: {link}"));
        assert_eq!(ui.asked(), [Remember::Keep(link.into())]);
        ui.click("button", "저장: a\u{fffd}b");
        assert_eq!(ui.asked(), [Remember::Keep("a\u{fffd}b".into())]);
    }
}

#[test]
fn cp17_gui_click_after_the_list_moved_keeps_another_proposal() {
    let mut ui = Ui::noting(WIDE, &fixtures::PROPOSALS);
    let second = fixtures::PROPOSALS[1].lines().next().unwrap();
    let save = format!("저장: {second}");
    let forget = "지우기: 이 저장소의 main에는 직접 push하지 않는다.";
    // Another window forgot a note, so everything below it moves.
    let mut fewer = fixtures::memory();
    fewer.entries.remove(0);
    ui.notes_now(Ok(fewer));
    ui.click_quickly(&save);
    ui.click_quickly(forget);
    assert_eq!(ui.asked(), []);
    ui.seconds(2);
    ui.click("button", &save);
    assert_eq!(ui.asked(), [Remember::Keep(fixtures::PROPOSALS[1].into())]);
    // The line about a failure moves the list, too.
    ui.notes_now(Err(Text::new("기억이 가득 차 저장하지 않았습니다")));
    ui.click_quickly(&save);
    assert_eq!(ui.asked(), []);
    // And it moves back when the next press takes the line away, before any answer.
    ui.seconds(2);
    ui.click_quickly(&save);
    ui.click_quickly(forget);
    assert_eq!(ui.asked(), [Remember::Keep(fixtures::PROPOSALS[1].into())]);
}

#[test]
fn cp17_gui_note_is_forgotten_without_a_press() {
    let mut ui = Ui::noting(WIDE, &fixtures::PROPOSALS);
    ui.update(Update::Sessions(sessions()));
    for text in [
        "파서를 고쳐 줘",
        "지워진 세션",
        "저장됨",
        "비밀은 넣지 마세요",
        "남은 공간 15.0 KiB",
    ] {
        assert!(ui.shows(text), "{text}");
    }
    ui.seconds(2);
    ui.click(
        "button",
        "지우기: 이 저장소의 main에는 직접 push하지 않는다.",
    );
    let gone = "이 저장소의 main에는 직접 push하지 않는다.";
    assert_eq!(ui.asked(), [Remember::Forget(gone.into())]);
    let mut fewer = fixtures::memory();
    fewer.entries.pop();
    ui.update(Update::Found(LIST, Found::Memory(Ok(fewer))));
    assert!(ui.shows("제안한 대화에는 남아 있습니다"));
    ui.seconds(2);
    let first = fixtures::PROPOSALS[0];
    ui.click("button", &format!("이 세션에서 온 것 모두 지우기: {first}"));
    let from = Remember::ForgetFrom(piecrust_client::SessionId::new(1));
    assert_eq!(ui.asked(), [from]);
    // A failure leaves the notes on the screen.
    let why = Found::failed(&LIST, Text::new("기억이 가득 차 저장하지 않았습니다"));
    ui.update(Update::Found(LIST, why));
    assert!(ui.shows("가득 차") && ui.shows(first));
}

#[test]
fn cp17_gui_key_of_the_notes_opens_something_else() {
    for size in [WIDE, SMALL] {
        let mut ui = Ui::new(size);
        ui.memory_key();
        assert_eq!(ui.asked(), [Remember::List]);
        assert!(ui.shows("저장한 기억"));
        assert!(!ui.shows("지침을 읽는 중입니다"));
        ui.click("tab", "지침");
        assert!(ui.shows("지침을 읽는 중입니다"));
        ui.click("tab", "기억");
        assert_eq!(ui.asked(), [Remember::List]);
        ui.memory_key();
        assert!(!ui.shows("저장한 기억"));
        ui.write("/기억");
        ui.press(Key::Enter);
        assert!(ui.shows("저장한 기억"));
    }
}
