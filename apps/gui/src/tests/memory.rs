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

    /// The wheel over the panel on the right.
    fn wheel(&mut self, down: f32) {
        let (width, height) = self.size;
        let core = self.window.core_mut();
        core.wheel_xy(width - 100.0, height - 100.0, 0.0, down);
        self.settle();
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

/// The marks of inline code belong to what a yes is for, and to nothing else.
#[test]
fn cp17_gui_proposal_loses_its_backticks_or_a_saved_note_keeps_them() {
    let mut ui = Ui::after(WIDE, fixtures::remembering_session());
    for start in ["작업", "기억 제안 테스트는"] {
        let names = ui.names("button");
        if let Some(name) = names.iter().rfind(|name| name.starts_with(start)) {
            ui.click("button", name);
        }
    }
    let code = "테스트는 cargo test -p parser로 돌린다.";
    // In the row of the call and in what it unfolds.
    let shown = |ui: &Ui| ui.texts().iter().filter(|text| *text == code).count();
    assert_eq!(shown(&ui), 2, "{:#?}", ui.texts());
    ui.memory_key();
    ui.update(Update::Found(LIST, Found::Memory(Ok(fixtures::memory()))));
    // This one is saved already, and its proposal with it.
    assert_eq!(shown(&ui), 4, "{:#?}", ui.texts());
    assert!(ui.texts().contains(&fixtures::PROPOSALS[1].to_owned()));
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
fn cp17_gui_press_that_waited_for_a_window_that_stood_still_counts() {
    let proposal = "짧은 제안";
    let mut ui = Ui::noting(WIDE, &[proposal]);
    for (name, notes) in [("저장", Memory::default()), ("숨기기", fixtures::memory())] {
        // The list moves.
        ui.notes_now(Ok(notes));
        let name = format!("{name}: {proposal}");
        ui.click_waits("button", &name);
        ui.stood(Duration::from_secs(3));
    }
    assert_eq!(ui.asked(), []);
    let save = format!("저장: {proposal}");
    assert!(ui.names("button").contains(&save));
    ui.click_waits("button", &save);
    ui.stood(Duration::from_secs(1));
    assert_eq!(ui.asked(), [Remember::Keep(proposal.into())]);
}

/// In a narrow window the page of the sessions lies over the notes.
#[test]
fn cp17_gui_time_before_a_press_counts_runs_under_another_page() {
    let save = "저장: 짧은 제안";
    let mut ui = Ui::after((SMALL.0, 1400.0), fixtures::remembering(&["짧은 제안"]));
    ui.memory_key();
    ui.chord(Key::Command('b'), COMMAND);
    ui.update(Update::Found(LIST, found(&LIST)));
    ui.seconds(3);
    assert!(!ui.names("button").contains(&save.into()));
    drop(ui.asked());
    ui.window.key(KeyEvent {
        key: Key::Command('b'),
        mods: COMMAND,
    });
    ui.frame(PresentedOutcome::Presented(None));
    ui.click_quickly(save);
    assert_eq!(ui.asked(), []);
    ui.seconds(2);
    ui.click("button", save);
    assert_eq!(ui.asked(), [Remember::Keep("짧은 제안".into())]);
}

/// Tabs until the button with this name has the keyboard.
fn tab_to(ui: &mut Ui, name: &str) {
    for _ in 0..80 {
        ui.press(Key::Tab);
        let mut elements = ui.window.elements().into_iter();
        let focused = elements.find(|element| element.focused);
        if focused
            .and_then(|element| element.accessible_name)
            .as_deref()
            == Some(name)
        {
            return;
        }
    }
    panic!("no way to {name}");
}

#[test]
fn cp17_gui_proposal_is_kept_before_all_of_it_was_on_the_screen() {
    let tall = format!("HEAD{}\nTAIL", "\n.".repeat(80));
    let save = "저장: HEAD";
    let unread = "끝까지 읽어야 저장할 수 있습니다";
    let keep = [Remember::Keep(tall.clone())];
    for size in [WIDE, SMALL] {
        // The keyboard goes straight to the button, which brings only the end into sight.
        let mut ui = Ui::noting(size, &[&tall]);
        tab_to(&mut ui, save);
        ui.seconds(2);
        ui.press(Key::Enter);
        assert_eq!(ui.asked(), [], "{size:?}");
        assert!(ui.shows(unread), "{:#?}", ui.texts());
        ui.click("button", save);
        // Nor does a jump from the start to the end count.
        ui.press(Key::Home);
        ui.press(Key::End);
        ui.click("button", save);
        assert_eq!(ui.asked(), [], "{size:?}");
        // Read page by page it counts.
        ui.press(Key::Home);
        for _ in 0..30 {
            ui.press(Key::PageDown);
        }
        assert!(!ui.shows(unread), "{size:?}");
        ui.click("button", save);
        assert_eq!(ui.asked(), keep, "{size:?}");
        // So it does line by line, and with the wheel.
        for wheel in [false, true] {
            let mut ui = Ui::noting(size, &[&tall]);
            // Beside the conversation the keyboard stays there until it is moved.
            if !wheel {
                // Its button brings the end into sight, and Home goes back to the top.
                tab_to(&mut ui, save);
                ui.press(Key::Home);
            }
            for _ in 0..90 {
                if wheel {
                    ui.wheel(-120.0);
                } else {
                    ui.press(Key::Down);
                }
            }
            ui.click("button", save);
            assert_eq!(ui.asked(), keep, "{size:?} wheel {wheel}");
        }
    }
    // A short one that is all in sight can be kept at once.
    let mut ui = Ui::noting(WIDE, &["짧은 제안", &tall]);
    assert!(ui.shows(unread));
    ui.click("button", "저장: 짧은 제안");
    assert_eq!(ui.asked(), [Remember::Keep("짧은 제안".into())]);
}

#[test]
fn cp17_gui_proposals_put_away_block_the_later_ones() {
    let many: Vec<String> = (0..22).map(|at| format!("제안 {at}번")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let mut ui = Ui::noting(WIDE, &many);
    assert!(ui.shows("2개가 더 있습니다. 앞의 것을 저장하거나 숨기면 보입니다"));
    ui.click("button", "숨기기: 제안 0번");
    assert_eq!(ui.asked(), []);
    // The conversation still shows the calls, so the buttons tell what the panel holds.
    let save = |ui: &Ui, at: usize| ui.names("button").contains(&format!("저장: 제안 {at}번"));
    assert!(!save(&ui, 0), "{:#?}", ui.names("button"));
    assert!(save(&ui, 20) && !save(&ui, 21) && ui.shows("1개가 더"));
    // Nothing is taken just after the list has moved.
    ui.click_quickly("숨기기: 제안 1번");
    ui.click_quickly("숨기기: 제안 2번");
    assert!(!save(&ui, 1) && save(&ui, 2));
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
    // With one note of a session, what takes all of them away would say the same twice.
    let first = fixtures::PROPOSALS[0];
    let all = format!("이 세션에서 온 것 모두 지우기: {first}");
    assert!(!ui.names("button").contains(&all));
    let mut fewer = fixtures::memory();
    fewer.entries[1].session = fewer.entries[0].session.clone();
    ui.update(Update::Found(LIST, Found::Memory(Ok(fewer))));
    assert!(ui.shows("제안한 대화에는 남아 있습니다"));
    ui.seconds(2);
    ui.click("button", &all);
    let from = Remember::ForgetFrom(piecrust_client::SessionId::new(1));
    assert_eq!(ui.asked(), [from]);
    // A failure leaves the notes on the screen.
    let why = Found::failed(&LIST, Text::new("기억이 가득 차 저장하지 않았습니다"));
    ui.update(Update::Found(LIST, why));
    assert!(ui.shows("가득 차") && ui.shows(first));
    // Who wrote the words waits below.
    ui.wheel(2000.0);
    assert!(!ui.shows("글은 에이전트가 쓴 것"));
    ui.click("button", "자세히");
    assert!(ui.shows("글은 에이전트가 쓴 것") && ui.shows("남은 공간"));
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

#[test]
fn issue_208_gui_memory_arrival_and_put_away_reset_hold() {
    let mut ui = Ui::noting(WIDE, &fixtures::PROPOSALS);
    let second = fixtures::PROPOSALS[1].lines().next().unwrap();
    let save = format!("저장: {second}");
    // Queue an Ok(Memory) update and click immediately before any tick has laid out the new list.
    let mut fewer = fixtures::memory();
    fewer.entries.remove(0);
    let update = Update::Found(LIST, Found::Memory(Ok(fewer)));
    ui.updates.try_send(Some(update)).unwrap();
    ui.window.click_by_role("button", &save);
    ui.frame(PresentedOutcome::Presented(None));
    assert_eq!(ui.asked(), []);
    ui.seconds(2);
    ui.click("button", &save);
    assert_eq!(ui.asked(), [Remember::Keep(fixtures::PROPOSALS[1].into())]);

    // Putting away a proposal resets the hold before the next click in the same turn.
    let mut ui = Ui::noting(WIDE, &["첫 제안", "둘째 제안"]);
    ui.window.click_by_role("button", "숨기기: 첫 제안");
    ui.window.click_by_role("button", "저장: 둘째 제안");
    ui.frame(PresentedOutcome::Presented(None));
    assert_eq!(ui.asked(), []);
    ui.seconds(2);
    ui.click("button", "저장: 둘째 제안");
    assert_eq!(ui.asked(), [Remember::Keep("둘째 제안".into())]);
}
