//! CP-11 and CP-13 on the approval card.

use std::collections::BTreeSet;

use piecrust_client::approval::{
    Answer, Directory, Ending, Event as Approval, Question, RequestId, What,
};
use piecrust_core::status::Report;
use piecrust_testkit::fixtures;

use super::*;
use crate::shared::kit::theme::{S2, S5};
use crate::shared::kit::{ElementInfo, gaps, not_ours};

const REFUSE: &str = "거부";
const WHOLE: &str = "나중에";
const DOWN: &str = "아래 내용 보기";
const UNSEEN: &str = "제대로 보이지 않을 수 있는 글자";

fn questions() -> [Question; 4] {
    fixtures::questions().map(|(question, _)| question)
}

pub(super) fn answer(question: &Question, answer: Answer) -> Command {
    Command::Answer {
        id: question.id.clone(),
        unknown: question.unknown,
        answer,
    }
}

fn question_yes(question: &Question) -> &'static str {
    match question.what {
        What::Push { .. } => "push 보내기",
        What::Host { .. } => "이 세션 동안 허용",
        What::Command { .. } => "밖에서 한 번 실행",
        What::McpCall { .. } => "한 번 보내기",
    }
}

fn squashed(text: &str) -> String {
    text.split_whitespace().collect()
}

impl Ui {
    /// It comes, and one frame shows it.
    pub(super) fn asks(&mut self, question: &Question) {
        let asked = Update::Approval(Approval::Asked(question.clone()));
        self.updates.try_send(Some(asked)).unwrap();
        self.shortly();
    }

    /// Long enough for frames to be shown, and far from the time that a yes takes.
    pub(super) fn shortly(&mut self) {
        for _ in 0..6 {
            self.frame(PresentedOutcome::Presented(None));
        }
    }

    fn reads_to_the_end(&mut self) {
        for _ in 0..4 {
            self.window.key(KeyEvent {
                key: Key::PageDown,
                mods: Mods::NONE,
            });
            self.window.frame(FRAME);
        }
    }

    pub(super) fn seconds(&mut self, seconds: u32) {
        for _ in 0..seconds * 60 {
            self.frame(PresentedOutcome::Presented(None));
        }
    }

    pub(super) fn is_asking(&self) -> bool {
        let dialogs = self.names("alertdialog");
        dialogs.iter().any(|name| name.starts_with("PieCrust 승인"))
    }

    fn quickly(&mut self, name: &str) {
        self.window.click_by_role("button", name);
        self.shortly();
    }

    fn card(&self) -> [f32; 4] {
        let mut elements = self.window.elements().into_iter();
        let card = elements.find(|element| element.role == "alertdialog");
        card.unwrap().rect
    }

    pub(super) fn rect(&self, button: &str) -> [f32; 4] {
        let mut elements = self.window.elements().into_iter();
        let found = elements.find(|element| {
            element.role == "button" && element.accessible_name.as_deref() == Some(button)
        });
        found.unwrap().rect
    }

    fn may_approve(&self, name: &str) -> bool {
        let elements = self.window.elements();
        let found = elements.into_iter().find(|element| {
            element.role == "button" && element.accessible_name.as_deref() == Some(name)
        });
        !found.unwrap().disabled
    }
}

#[test]
fn cp11_gui_approval_leaves_out_something_that_was_asked_for() {
    for (question, wanted) in fixtures::questions() {
        for size in [USUAL, SMALL] {
            let mut ui = Ui::new(size);
            ui.asks(&question);
            let shown = squashed(&ui.texts().concat());
            for text in wanted {
                assert!(
                    shown.contains(&squashed(text)),
                    "{text}:\n{:#?}",
                    ui.texts()
                );
            }
            assert_eq!(ui.window.window_title(), Some("(승인 1) PieCrust"));
            // All of it is on the card, and the card in the window.
            let [left, top, width, height] = ui.card();
            assert!(left >= 0.0 && top >= 0.0);
            assert!(left + width <= size.0 && top + height <= size.1);
            for name in ["거부하고 작업 중단", REFUSE, question_yes(&question)] {
                let [x, y, w, h] = ui.rect(name);
                let edge = left + width - S5 + 0.5;
                assert!(x > left && x + w < edge, "{name} {size:?}");
                assert!(y > top && y + h < top + height, "{name} {size:?}");
            }
        }
    }
}

/// The arguments are on the card to the last sign, each piece where it belongs. What is ours is a
/// text of its own.
#[test]
fn cp11_ui_hides_a_field_of_an_mcp_call() {
    let [.., call] = questions();
    for size in [USUAL, SMALL] {
        let mut ui = Ui::new(size);
        ui.asks(&call);
        let texts = ui.texts();
        let from = texts.iter().rposition(|text| text == "인수").unwrap() + 1;
        let to = texts.iter().position(|text| *text == call.warnings[0]);
        let shown = texts[from..to.unwrap()].iter();
        let of_the_value = shown.filter(|text| !["", "↳"].contains(&text.trim()));
        let value: String = of_the_value.map(String::as_str).collect();
        assert_eq!(value, fixtures::MCP_ARGUMENTS, "{texts:#?}");
    }
}

/// The window wraps a line without a sign that it goes on. What comes next would begin where a
/// member begins.
///
/// All of them are members of one argument: a window for each took 44 seconds in CI. Members of
/// the same name begin at the same column.
#[test]
fn cp11_gui_wraps_a_line_of_an_mcp_argument() {
    let long = |sign: &str| format!(r#""note":"{}""#, sign.repeat(400));
    // It breaks at the hyphen, and then looks like `"dry_run":true,`.
    let forged = "\u{2010}\u{2ba}\u{1d68d}\u{1d69b}\u{1d6a2}\u{2cd}\u{1d69b}\u{1d69e}\u{1d697}\u{2ba}\
                  \u{a789}\u{1d69d}\u{1d69b}\u{1d69e}\u{1d68e}\u{fe50}";
    let number = "-1.2345678901234567e-300";
    let mut all = [
        "a",
        "я",
        "α",
        "ก",
        "ا",
        "ａ",
        "가",
        "あ",
        "e\u{301}",
        "\u{301}",
        // The widest of all, and marks that do not go into the cell of the letter before them.
        "\u{fdfd}",
        "a\u{1063}\u{1063}\u{1063}\u{1063}",
        "a\u{11d8}\u{11d8}\u{11d8}\u{11d8}",
    ]
    .map(long)
    .to_vec();
    let forged = format!("{}{forged}", "я".repeat(38));
    all.push(format!(r#""note":"{forged}""#));
    // Letters that are nearly five columns wide, and behind them a place to break.
    for count in 1..=7 {
        let wide = "\u{102a}".repeat(count);
        all.push(format!(
            "\"note\":\"{wide} \u{2ba}dry_run\u{2ba}\u{a789}true\u{fe50}\""
        ));
    }
    all.push(format!(r#""{}":{number}"#, "k".repeat(36)));
    let below = r#""a":{"#.repeat(8);
    let deep = format!(r#"{below}"{}":{number}"#, "k".repeat(22));
    all.push(deep + &"}".repeat(8));
    let arguments = format!(r#"{{{},"dry":true}}"#, all.join(","));
    let mut wrapped = Vec::new();
    for size in [USUAL, SMALL] {
        let [.., mut call] = questions();
        if let What::McpCall { arguments: all, .. } = &mut call.what {
            all.clone_from(&arguments);
        }
        let mut ui = Ui::new(size);
        ui.asks(&call);
        let elements = ui.window.elements().into_iter();
        let elements = elements.filter(|element| !element.exiting);
        let mut texts = elements.filter_map(|element| Some((element.text?, element.rect[3])));
        assert!(texts.any(|(text, _)| text == "인수"));
        let mut rows = texts.take_while(|(text, _)| *text != call.warnings[0]);
        let (first, height) = rows.next().unwrap();
        assert_eq!(first, "{");
        let mut value = first;
        for (text, of_this) in rows {
            // What is said under the value ends it.
            if text.replace('\u{2060}', "").starts_with(UNSEEN) {
                break;
            }
            // A sign of another font makes its row a point higher. A second row is as high again.
            if of_this > 1.5 * height {
                wrapped.push(format!("{size:?}: {text}"));
            }
            if !["", "↳"].contains(&text.trim()) {
                value += &text;
            }
        }
        assert_eq!(value, arguments);
    }
    assert!(wrapped.is_empty(), "{wrapped:#?}");
}

#[test]
fn cp13_gui_key_or_press_from_before_the_question_answers_it() {
    let [push, host, command, _] = questions();
    let mut ui = Ui::new(USUAL);
    let asked = Update::Approval(Approval::Asked(push.clone()));
    ui.updates.try_send(Some(asked)).unwrap();
    // It is not drawn yet.
    ui.window.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    ui.shortly();
    assert!(ui.is_asking());
    ui.quickly("push 보내기");
    ui.quickly("push 보내기");
    assert_eq!(ui.sent(), []);
    ui.seconds(1);
    assert_eq!(ui.sent(), [], "a press was saved up");
    ui.quickly("push 보내기");
    ui.quickly("push 보내기");
    ui.quickly(REFUSE);
    assert_eq!(ui.sent(), [answer(&push, Answer::Approve)]);

    // The next one comes under the same pointer.
    ui.updates
        .try_send(Some(Update::Approval(Approval::Approved(push.id))))
        .unwrap();
    ui.asks(&host);
    ui.quickly("이 세션 동안 허용");
    // The yes may have started a command, so the panel of the jobs asks.
    assert_eq!(ui.sent(), [Command::Ask(Ask::Commands)]);
    ui.quickly(REFUSE);
    assert_eq!(ui.sent(), [answer(&host, Answer::Deny)]);

    ui.asks(&command);
    ui.reads_to_the_end();
    ui.seconds(1);
    ui.quickly("밖에서 한 번 실행");
    assert_eq!(ui.sent(), [], "a command waits for longer");
    ui.seconds(1);
    ui.quickly("밖에서 한 번 실행");
    assert_eq!(ui.sent(), [answer(&command, Answer::Approve)]);
}

#[test]
fn cp13_gui_press_that_waited_for_a_window_that_stood_still_answers() {
    for question in questions() {
        let yes = question_yes(&question);
        for click in [true, false] {
            let mut ui = Ui::new((USUAL.0, 1400.0));
            ui.asks(&question);
            ui.reads_to_the_end();
            let press = |ui: &mut Ui, name: &str| {
                if click {
                    ui.click_waits("button", name);
                } else {
                    ui.window.focus_by_role("button", name);
                    ui.window.key(KeyEvent {
                        key: Key::Enter,
                        mods: Mods::NONE,
                    });
                }
            };
            press(&mut ui, yes);
            ui.stood(3 * question.hold);
            assert_eq!(ui.sent(), [], "{question:?}");
            // Nor a no that was pressed before the card was there.
            press(&mut ui, REFUSE);
            ui.pressed(9 * question.hold);
            ui.shortly();
            assert_eq!(ui.sent(), [], "{question:?}");
            // What is pressed late enough counts, however late it is heard.
            press(&mut ui, yes);
            ui.stood(question.hold);
            assert_eq!(ui.sent(), [answer(&question, Answer::Approve)]);
        }
    }
}

/// Where the system does not say when something was pressed, the late turn of the window does.
#[test]
fn cp13_gui_window_that_stood_still_counts_the_time() {
    let [push, ..] = questions();
    let mut ui = Ui::new(USUAL);
    ui.asks(&push);
    let late = ui.window.clock() + 9.0;
    let turn = ui.window.poll.unwrap();
    ui.window
        .update(|app, tx| assert!(turn(app, late, tx), "drawn again"));
    // The clock of the window comes there too, for a press without a time of its own.
    ui.window.frame(9.0);
    ui.quickly("push 보내기");
    assert_eq!(ui.sent(), []);
    ui.seconds(1);
    ui.quickly("push 보내기");
    assert_eq!(ui.sent(), [answer(&push, Answer::Approve)]);
}

#[test]
fn cp13_gui_approval_counts_before_its_end_was_on_the_screen() {
    let [_, _, command, _] = questions();
    let mut ui = Ui::new(SMALL);
    ui.asks(&command);
    ui.seconds(5);
    ui.quickly("밖에서 한 번 실행");
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("끝까지 읽으면 승인할 수 있습니다"));
    for _ in 0..20 {
        ui.press(Key::PageDown);
    }
    ui.quickly("밖에서 한 번 실행");
    assert_eq!(ui.sent(), [answer(&command, Answer::Approve)]);
}

#[test]
fn cp13_gui_way_down_approves_or_moves_the_answers() {
    for (question, _) in fixtures::questions() {
        for size in [USUAL, SMALL, (480.0, 360.0)] {
            let mut ui = Ui::new(size);
            ui.asks(&question);
            ui.seconds(3);
            let yes = question_yes(&question);
            let before = [REFUSE, yes].map(|name| ui.rect(name));
            // The keyboard goes round the answers, and back to the one that it began with.
            let held = |ui: &Ui| {
                let mut elements = ui.window.elements().into_iter();
                let focused = elements.find(|element| element.focused);
                focused.and_then(|element| element.accessible_name)
            };
            loop {
                ui.press(Key::Tab);
                let name = held(&ui);
                assert_ne!(name.as_deref(), Some(DOWN));
                if name.as_deref() == Some(REFUSE) {
                    break;
                }
            }
            let mut pages = 0;
            while ui.names("button").iter().any(|name| name == DOWN) {
                assert!(!ui.may_approve(yes), "before its end");
                assert_eq!([REFUSE, yes].map(|name| ui.rect(name)), before);
                let way = ui.rect(DOWN);
                pages::press_at(&mut ui, way);
                pages += 1;
                assert!(pages < 60, "it does not scroll");
            }
            assert_eq!([REFUSE, yes].map(|name| ui.rect(name)), before);
            assert_eq!(ui.sent(), []);
            ui.press(Key::Enter);
            assert_eq!(ui.sent(), [answer(&question, Answer::Deny)]);
        }
    }
}

#[test]
fn cp13_gui_answers_are_covered_while_the_pointer_is_on_the_way_down() {
    for question in questions() {
        let mut ui = Ui::new((480.0, 360.0));
        ui.asks(&question);
        ui.seconds(3);
        let answers = format!("answers {} {}", question.id.process, question.id.number);
        let keys = ui.window.elements().into_iter().filter_map(|one| one.key);
        assert_eq!(keys.filter(|key| **key == *answers).count(), 1);
        let before = ui.window.drawn_above(&answers);
        let [x, y, width, height] = ui.rect(DOWN);
        ui.window.pointer_move(x + width / 2.0, y + height / 2.0);
        ui.seconds(2);
        assert_eq!(ui.window.drawn_above(&answers), before);
    }
}

#[test]
fn cp13_gui_enter_or_a_shortcut_approves() {
    let [push, host, ..] = questions();
    let mut ui = Ui::new(USUAL);
    ui.asks(&push);
    ui.seconds(3);
    for key in ['n', 'b', 'd', '/', 'y'] {
        ui.chord(Key::Command(key), COMMAND);
    }
    ui.write("y");
    assert_eq!(ui.sent(), []);
    assert!(ui.is_asking());
    // "거부" has the keyboard, for every question again.
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [answer(&push, Answer::Deny)]);
    ui.asks(&host);
    ui.seconds(3);
    ui.press(Key::Tab);
    ui.asks(&push);
    ui.seconds(3);
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [answer(&push, Answer::Deny)]);
}

#[test]
fn cp13_gui_question_takes_the_keyboard_from_somebody_who_writes() {
    let [push, ..] = questions();
    let mut ui = Ui::new(USUAL);
    // The first syllable is not finished.
    ui.window.ime(Ime::Preedit("쓰".into(), None, Vec::new()));
    ui.shortly();
    ui.asks(&push);
    assert!(!ui.is_asking());
    ui.write("쓰던 글");
    assert!(!ui.is_asking());
    assert!(ui.shows("PieCrust 승인 대기 · git push"));
    ui.write("도");
    assert_eq!(ui.window.state.draft(), "쓰던 글도");
    ui.seconds(3);
    ui.quickly("승인 보기");
    assert!(ui.is_asking());
    // It was not on the screen until now.
    ui.quickly("push 보내기");
    assert_eq!(ui.sent(), []);
    // Esc answers nothing.
    ui.press(Key::Escape);
    assert!(!ui.is_asking() && ui.shows("PieCrust 승인 대기"));
    ui.quickly("승인 보기");
    ui.quickly(WHOLE);
    assert!(!ui.is_asking() && ui.shows("PieCrust 승인 대기"));
    assert_eq!(ui.sent(), []);
    ui.write("!");
    assert_eq!(ui.window.state.draft(), "쓰던 글도!");
}

#[test]
fn cp13_gui_window_that_was_behind_counts_the_time() {
    let [push, ..] = questions();
    let mut ui = Ui::new(USUAL);
    ui.window.window_focus(true);
    ui.asks(&push);
    ui.window.window_focus(false);
    ui.seconds(5);
    assert!(!ui.may_approve("push 보내기"));
    ui.window.window_focus(true);
    ui.shortly();
    ui.quickly("push 보내기");
    assert_eq!(ui.sent(), []);
    ui.seconds(1);
    assert!(ui.may_approve("push 보내기"));
    ui.quickly("push 보내기");
    assert_eq!(ui.sent(), [answer(&push, Answer::Approve)]);
}

#[test]
fn cp13_gui_question_that_no_display_showed_can_be_approved() {
    let [push, ..] = questions();
    let mut ui = Ui::new(USUAL);
    let asked = Update::Approval(Approval::Asked(push.clone()));
    ui.updates.try_send(Some(asked)).unwrap();
    // The display sleeps.
    for _ in 0..5 * 60 {
        ui.frame(PresentedOutcome::Discarded);
    }
    ui.window.click_by_role("button", "push 보내기");
    ui.window.click_by_role("button", REFUSE);
    assert_eq!(ui.sent(), []);
    // It is awake again, and nobody has touched the window.
    ui.seconds(3);
    ui.quickly("push 보내기");
    assert_eq!(ui.sent(), [answer(&push, Answer::Approve)]);
}

/// A slow display says of the question before that it was shown, when the next one is there.
#[test]
fn cp13_gui_frame_of_the_question_before_shows_the_next_one() {
    let [push, host, ..] = questions();
    let mut ui = Ui::new(USUAL);
    let tell = |ui: &Ui, news| ui.updates.try_send(Some(Update::Approval(news))).unwrap();
    tell(&ui, Approval::Asked(push.clone()));
    ui.window.frame(FRAME);
    let before = ui.window.core_mut().take_after_presented();
    assert!(!before.is_empty());
    tell(&ui, Approval::Approved(push.id));
    tell(&ui, Approval::Asked(host.clone()));
    ui.window.frame(FRAME);
    let after = ui.window.core_mut().take_after_presented();
    for (frames, outcome) in [
        (before, PresentedOutcome::Presented(None)),
        (after, PresentedOutcome::Discarded),
    ] {
        for waiting in frames {
            let core = ui.window.core_mut();
            core.answer_after_presented(waiting, outcome);
        }
        ui.window.frame(FRAME);
    }
    for _ in 0..3 * 60 {
        ui.frame(PresentedOutcome::Discarded);
    }
    drop(ui.sent());
    ui.window.click_by_role("button", "이 세션 동안 허용");
    ui.window.click_by_role("button", REFUSE);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp13_gui_refusing_and_stopping_leaves_the_work_or_the_question() {
    let [push, ..] = questions();
    let mut ui = Ui::after(USUAL, fixtures::prompt("일"));
    ui.asks(&push);
    ui.quickly("거부하고 작업 중단");
    let sent = ui.sent();
    let [refusal, Command::Abort(_)] = &sent[..] else {
        panic!("{sent:?}");
    };
    assert_eq!(*refusal, answer(&push, Answer::Deny));
}

#[test]
fn cp11_gui_press_for_the_session_that_is_left_answers_its_question() {
    let [push, host, ..] = questions();
    let mut ui = Ui::new(USUAL);
    ui.update(Update::Sessions(sessions()));
    ui.asks(&push);
    ui.seconds(3);
    let [x, y, w, h] = ui.rect("push 보내기");
    let approve = (x + w / 2.0, y + h / 2.0);
    let nothing_counts = |ui: &mut Ui| {
        ui.seconds(3);
        assert!(
            !ui.is_asking() && !ui.shows("승인 대기"),
            "{:#?}",
            ui.texts()
        );
        ui.window.pointer_move(approve.0, approve.1);
        ui.window.pointer_down(approve.0, approve.1);
        ui.window.pointer_up(approve.0, approve.1);
        ui.press(Key::Enter);
        ui.press(Key::Escape);
        assert_eq!(ui.sent(), []);
    };
    let leave = |ui: &mut Ui| {
        ui.press(Key::Escape);
        ui.click("button", "새 세션");
        assert!(matches!(ui.sent()[..], [Command::Open(_)]));
    };
    leave(&mut ui);
    nothing_counts(&mut ui);
    // It was on its way while the other session was asked for.
    ui.asks(&host);
    nothing_counts(&mut ui);
    // The other session is there, without a question.
    ui.update(attached(2, "~/other", Session::default()));
    ui.sent();
    nothing_counts(&mut ui);

    // Nothing comes of it, so the old one goes on, and can be answered.
    ui.asks(&push);
    leave(&mut ui);
    ui.update(Update::Problem(Text::new("열지 못했습니다")));
    ui.quickly("승인 보기");
    ui.quickly("push 보내기");
    assert_eq!(ui.sent(), []);
    ui.seconds(1);
    ui.quickly("push 보내기");
    assert_eq!(ui.sent(), [answer(&push, Answer::Approve)]);
}

#[test]
fn cp11_gui_question_stays_when_it_is_settled_or_its_session_is_gone() {
    let [push, host, ..] = questions();
    let gone = [
        Update::Approval(Approval::Approved(push.id.clone())),
        Update::Approval(Approval::Ended {
            id: push.id.clone(),
            ending: Ending::Refused,
        }),
        Update::Approval(Approval::Over),
        attached(9, "~/work", Session::default()),
        attached(2, "~/other", Session::default()),
        Update::OtherBuild,
    ];
    for update in gone {
        let mut ui = Ui::new(USUAL);
        ui.asks(&push);
        ui.update(update);
        assert!(
            !ui.is_asking() && !ui.shows("승인 대기"),
            "{:#?}",
            ui.texts()
        );
        assert_eq!(ui.window.window_title(), Some("PieCrust"));
    }
    // Another request is no reason.
    let mut ui = Ui::new(USUAL);
    ui.asks(&push);
    ui.update(Update::Approval(Approval::Approved(RequestId {
        number: 9,
        ..push.id.clone()
    })));
    assert!(ui.is_asking());

    let mut ui = Ui::new(USUAL);
    ui.asks(&push);
    ui.lose_link();
    assert!(!ui.is_asking() && ui.shows("승인에 답할 수 없습니다"));

    // It says that this is not the one that was there before.
    let mut ui = Ui::new(USUAL);
    ui.asks(&push);
    ui.asks(&Question {
        unanswered: Some(Ending::Expired),
        unknown: 2,
        ..host
    });
    assert!(ui.shows("이것은 다른 요청입니다") && ui.shows("결과를 모르는 동작이 2건"));
}

/// A press that moves its button can end beside it, and a yes must not be taken by chance.
#[test]
fn cp13_gui_answer_moves_under_the_pointer() {
    let [push, ..] = questions();
    let mut ui = Ui::new(USUAL);
    ui.asks(&push);
    ui.seconds(3);
    let held = |ui: &mut Ui, name: &str| {
        let button = |ui: &Ui| {
            let found = ui.window.find_all_by_role("button", name);
            found.into_iter().next().unwrap()
        };
        let [x, y, width, height] = button(ui).rect;
        ui.window.pointer_move(x + width / 2.0, y + height / 2.0);
        ui.shortly();
        let at_rest = button(ui);
        ui.window.pointer_down(x + width / 2.0, y + height / 2.0);
        // Long enough for a shrinking button to arrive.
        ui.seconds(1);
        let pressed = button(ui);
        // Off the button, so that nothing is answered.
        ui.window.pointer_move(0.0, 0.0);
        ui.window.pointer_up(0.0, 0.0);
        ui.shortly();
        (at_rest, pressed)
    };
    for name in ["거부하고 작업 중단", REFUSE, question_yes(&push)] {
        let (at_rest, pressed) = held(&mut ui, name);
        assert!(pressed.press > 0.0, "{name} is not pressed");
        assert_eq!(pressed.rect, at_rest.rect, "{name}");
        assert_eq!(pressed.scale, at_rest.scale, "{name}");
    }
    // Another button shrinks, or this test shows nothing.
    let (at_rest, pressed) = held(&mut ui, WHOLE);
    assert!(pressed.scale < at_rest.scale);
    assert_eq!(ui.sent(), []);
}

/// The card is in its place from its first frame on, and so is the next question. Nothing of the
/// old one is left under it: a hand on its way to an answer must not find another one there, and
/// two questions over one another are none.
#[test]
fn cp12_gui_approval_moves_under_the_pointer() {
    let [push, host, command, _] = questions();
    let asked = |question: &Question| Update::Approval(Approval::Asked(question.clone()));
    let mut wrong = Vec::new();
    for size in [USUAL, SMALL] {
        let mut ui = Ui::new(size);
        let mut follow = |ui: &mut Ui, updates: Vec<Update>, case: &str, yes: &str| {
            for update in updates {
                ui.updates.try_send(Some(update)).unwrap();
            }
            // Something new in the conversation makes what comes with it move.
            let said = Update::Event(Event::Reported(Report::Note {
                key: "todo".into(),
                text: Some(case.into()),
            }));
            ui.updates.try_send(Some(said)).unwrap();
            let seen = |ui: &Ui| {
                let elements = ui.window.elements();
                let card = elements.iter().find(|one| one.role == "alertdialog");
                let card = card.map(|card| (card.path.clone(), card.rect));
                let inside = elements.into_iter().filter(|one| {
                    // The hint over the answers says something else once the end was on screen,
                    // and has its way down only then.
                    let hint = |text: &String| text.contains("승인할 수") || text.contains("Enter");
                    let texts = one.text.as_ref().is_some_and(|text| !hint(text));
                    let way_down = one.accessible_name.as_deref() == Some(DOWN);
                    let texts = texts || one.role == "button" && !way_down;
                    texts && card.iter().any(|(path, _)| one.path.starts_with(path))
                });
                let inside = inside
                    .map(|one| (one.text.or(one.accessible_name), one.rect, one.scale))
                    .collect::<Vec<_>>();
                (card.map(|(_, rect)| rect), inside)
            };
            let mut frames = Vec::new();
            for _ in 0..30 {
                ui.frame(PresentedOutcome::Presented(None));
                frames.push(seen(ui));
            }
            ui.seconds(1);
            let rest = seen(ui);
            let button = |name: &str| {
                rest.1
                    .iter()
                    .any(|(text, ..)| text.as_deref() == Some(name))
            };
            assert!(button(REFUSE) && button(yes), "{case}: {rest:#?}");
            for (frame, now) in frames.iter().enumerate().filter(|(_, now)| **now != rest) {
                let (card, inside) = now;
                let other = inside.iter().filter(|one| !rest.1.contains(one)).count();
                wrong.push(format!(
                    "{size:?} {case}, frame {}: {card:?} for {:?}, {other} of {} are not as they stay",
                    frame + 1,
                    rest.0,
                    inside.len()
                ));
            }
        };
        follow(&mut ui, vec![asked(&push)], "comes", question_yes(&push));
        ui.window.click_by_role("button", REFUSE);
        let ended = Update::Approval(Approval::Ended {
            id: push.id.clone(),
            ending: Ending::Refused,
        });
        let next = vec![ended, asked(&host)];
        follow(&mut ui, next, "next", question_yes(&host));
        let next = vec![asked(&command)];
        follow(&mut ui, next, "in its place", question_yes(&command));
        ui.quickly(WHOLE);
        assert!(!ui.is_asking());
        ui.window.click_by_role("button", "승인 보기");
        follow(&mut ui, Vec::new(), "shown again", question_yes(&command));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A press that slips off one answer must not land on another one, and none may lie on another.
#[test]
fn cp13_gui_answers_lie_on_or_close_to_one_another() {
    for question in questions() {
        for size in [USUAL, SMALL] {
            let mut ui = Ui::new(size);
            ui.asks(&question);
            let names = ["거부하고 작업 중단", REFUSE, question_yes(&question)];
            let [stop, refuse, yes] = names.map(|name| ui.rect(name));
            for (one, other) in [(stop, refuse), (refuse, yes), (stop, yes)] {
                let apart = |at: usize| {
                    (other[at] - one[at] - one[at + 2]).max(one[at] - other[at] - other[at + 2])
                };
                let apart = apart(0).max(apart(1));
                assert!(
                    apart >= S2 - 0.01,
                    "{size:?} {}: {one:?} {other:?}",
                    names[2]
                );
            }
            // On one line in the smallest window too: a second one takes the room of what is asked.
            assert!(
                refuse[1] == stop[1] && yes[1] == stop[1],
                "{size:?} {}: {stop:?} {refuse:?} {yes:?}",
                names[2]
            );
            // None is narrower than its words.
            let small = [stop, refuse, yes].iter().any(|rect| rect[2] < 80.0);
            assert!(!small, "{size:?}: {stop:?} {refuse:?} {yes:?}");
        }
    }
}

/// The panel was there and nothing of it was seen: its column stayed at the width it had.
#[test]
fn cp12_gui_panel_has_no_width_while_an_approval_waits() {
    let [push, ..] = questions();
    for by_key in [false, true] {
        // Wide enough for the panel to lie beside the conversation.
        let mut ui = Ui::new(WIDE);
        // With rows in it, the panel got no width.
        ui.changes(&piecrust_testkit::fixtures::large_diff(2, 3));
        ui.asks(&push);
        ui.quickly(WHOLE);
        if by_key {
            let shift = Mods {
                shift: true,
                ..COMMAND
            };
            ui.chord(Key::Command('d'), shift);
        } else {
            ui.click("button", "바뀐 내용, 파일 2개");
        }
        // The column has its width, and the panel in it its own and what it shows.
        let mut elements = ui.window.elements().into_iter();
        let column = elements.find(|element| element.key.as_deref() == Some("right"));
        let width = column.unwrap().rect[2];
        let [left, _, panel, _] = ui.region("바뀐 내용");
        // The panel is a sheet, and its column has the frame before it too.
        let frame = width - panel;
        assert!(
            width > 0.0 && (frame - S2).abs() < 2.0,
            "by key: {by_key}: {frame}"
        );
        assert!(left + panel <= WIDE.0, "by key: {by_key}: {left}");
        assert!(ui.shows("src/file0.rs"), "by key: {by_key}");
    }
}

/// A fallback would look like code too, so the widths are what tells.
#[test]
fn cp13_gui_code_font_is_not_ours_or_breaks_its_columns() {
    let [mut push, ..] = questions();
    if let What::Push { branch, .. } = &mut push.what {
        *branch = r"a\|b한글".into();
    }
    let mut ui = Ui::new(USUAL);
    ui.asks(&push);
    let elements = ui.window.elements();
    let width = |text: &str| {
        let value = elements
            .iter()
            .find(|element| element.text.as_deref() == Some(text));
        value.unwrap().text_size.unwrap()[0]
    };
    // 528 of 1000 units for a Latin character, and twice that for a Hangul one.
    let column = 0.528 * 14.0;
    for (text, columns) in [(r"a\|b한글", 8.0), ("github.com/example/shop-api", 27.0)] {
        assert!((width(text) - columns * column).abs() < 1.0, "{text}");
    }
}

/// Linux and WSL2 may have no font that could stand in, and then a sign is an empty box or nothing.
/// Letters of other scripts in a value are not in here: our files do not have them all.
#[test]
fn cp11_gui_approval_shows_an_empty_box_for_a_sign() {
    let hangul = '가'..='힣';
    // What the text of others is drawn with, for what would not show.
    let pictures = '\u{2400}'..='\u{2421}';
    let mut signs: BTreeSet<char> = ('!'..='~').chain(hangul).chain(pictures).collect();
    signs.extend(['\u{fffd}', '◌']);
    for question in questions() {
        for size in [USUAL, SMALL] {
            let mut ui = Ui::new(size);
            ui.asks(&question);
            let texts = ui.texts();
            assert!(texts.contains(&REFUSE.to_owned()));
            signs.extend(texts.iter().flat_map(|text| text.chars()));
        }
    }
    signs.retain(|sign| *sign != '\u{2060}');
    assert!(signs.len() > 11_172 + 94 + 34);
    let signs: String = signs.into_iter().collect();
    assert_eq!(not_ours(&signs), []);
}

/// The font of the text came with 9,053 characters that it only says it has: a name in Cyrillic, or
/// with a rare syllable, was white space wherever it stood.
#[test]
fn cp12_gui_letter_that_the_font_does_not_draw_is_a_gap() {
    // These draw nothing in any font.
    assert_eq!(gaps(), ['\u{ad}', '\u{200b}', '\u{3164}', '\u{feff}']);
    assert_eq!(not_ours("봤뵀 갂뷁 Привет"), []);
}

/// What the card says under the values that our fonts do not draw, in order.
fn unseen(ui: &Ui) -> Vec<String> {
    let texts = ui.texts().into_iter();
    let texts = texts.map(|text| text.replace('\u{2060}', ""));
    let ours = texts.filter(|text| text.starts_with(UNSEEN));
    ours.collect()
}

/// Two values that differ in letters which no font of ours has look the same where the system has
/// none either.
#[test]
fn cp11_gui_values_that_cannot_be_drawn_look_alike() {
    let asked = |what| {
        let [first, ..] = questions();
        Question { what, ..first }
    };
    let host = |host: &str| asked(What::Host(host.to_owned()));
    for size in [USUAL, SMALL, (480.0, 360.0)] {
        let says = |question: &Question| {
            let mut ui = Ui::new(size);
            ui.asks(question);
            (unseen(&ui), ui.texts())
        };
        // Nothing is said of what our fonts draw.
        for question in questions() {
            assert_eq!(says(&question).0, Vec::<String>::new());
        }
        // Each value has its own, in order, and each letter as often as it is there.
        let (said, texts) = says(&asked(What::Push {
            repository: "github.com/example/shop-api".into(),
            branch: "docs/漢字-정리-字".into(),
            old: None,
            new: "b81e47a2c95d30f6e7124b08d9a3c56f10e2747d".into(),
            bytes: 1,
        }));
        assert_eq!(
            said,
            ["제대로 보이지 않을 수 있는 글자 3개: U+6F22 U+5B57 U+5B57"]
        );
        let whole = |text: &String| text.replace('\u{2060}', "") == "docs/漢字-정리-字";
        assert!(texts.iter().any(whole), "{texts:#?}");
        let command = What::Command {
            program: "/opt/資料/run".into(),
            real: Some("/opt/日本/run".into()),
            arguments: vec!["값".into(), "漢\n字".into(), "🜁".into()],
            directory: Directory::Empty,
        };
        let (said, _) = says(&asked(command));
        let points = said.iter().filter_map(|said| said.split_once(": "));
        let points: Vec<_> = points.map(|(_, points)| points).collect();
        assert_eq!(
            points,
            ["U+8CC7 U+6599", "U+65E5 U+672C", "U+6F22 U+5B57", "U+1F701"]
        );
        let call = What::McpCall {
            server: "漢".into(),
            address: "https://mcp.example.com/mcp".into(),
            tool: "字".into(),
            arguments: r#"{"title":"資料","body":"정리"}"#.into(),
        };
        let (said, _) = says(&asked(call));
        assert_eq!(said.len(), 3, "{said:#?}");

        // Of many, some are left out. The words stay short, and two values never have the same.
        let many = |last: char, count: usize| {
            let (said, _) = says(&host(&format!("{}{last}", "漢".repeat(count))));
            let [said] = said.try_into().unwrap();
            said
        };
        let (one, other) = (many('字', 40), many('本', 40));
        assert_ne!(one, other);
        assert!(
            one.contains("글자 41개: U+6F22 ") && one.contains("그 밖에 25개."),
            "{one}"
        );
        assert_eq!(one.chars().count(), other.chars().count());
        assert!(many('字', 4000).chars().count() < one.chars().count() + 8);
        let digest = one.split_once("SHA-256\n").unwrap().1;
        assert_eq!(digest.len(), 64);
        // The last that is written out in full, and the first that is not.
        assert!(!many('字', 15).contains("SHA-256") && many('字', 16).contains("그 밖에 1개."));
    }
}

/// Where a link leads out of the workspace is said in a warning, and not among the values.
#[test]
fn cp11_gui_path_in_a_warning_that_cannot_be_drawn_looks_like_another() {
    let [_, _, question, _] = questions();
    let out = |name: &str| format!("1번째 인수는 워크스페이스 밖으로 이어집니다: /srv/{name}");
    for size in [USUAL, SMALL] {
        let said = |name: &str| {
            let mut ui = Ui::new(size);
            let warnings = vec!["앞의 경고".to_owned(), out(name), "뒤의 경고".to_owned()];
            ui.asks(&Question {
                warnings,
                ..question.clone()
            });
            // It is under its own warning.
            let texts = ui.texts();
            let at = |text: &str| texts.iter().position(|shown| shown == text);
            let said = texts[at(&out(name)).unwrap() + 1].clone();
            assert!(said.starts_with(UNSEEN), "{texts:#?}");
            assert_eq!(unseen(&ui).concat(), said);
            assert!(texts.contains(&"뒤의 경고".to_owned()));
            said
        };
        assert!(said("漢").ends_with("1개: U+6F22"));
        assert!(said("字").ends_with("1개: U+5B57"));
        let many = |last: &str| said(&format!("{}{last}", "漢".repeat(20)));
        assert!(many("漢").contains("그 밖에 5개. 경고 전체의 SHA-256\n"));
        assert_ne!(many("漢"), many("字"));
    }
}

/// The next question comes up in the place of the one before.
#[test]
fn cp11_gui_words_under_a_value_are_those_of_the_question_before() {
    let mut ui = Ui::new(USUAL);
    let mut said = Vec::new();
    for question in fixtures::letters() {
        ui.asks(&question);
        let words = unseen(&ui).concat();
        said.push(words.split_once(' ').unwrap().1.to_owned());
        ui.update(Update::Approval(Approval::Ended {
            id: question.id,
            ending: Ending::Refused,
        }));
    }
    let counts = ["글자 2개", "글자 2개", "글자 3개", "글자 34개"];
    for (said, count) in said.iter().zip(counts) {
        assert!(said.contains(count), "{said}");
    }
    assert_eq!(said.len(), counts.len());
}

/// A value could have the words of the card in it.
#[test]
fn cp11_gui_words_under_a_value_are_taken_for_a_part_of_it() {
    let words = "제대로 보이지 않을 수 있는 글자 1개: U+5B57";
    let [_, _, command, _] = questions();
    let what = What::Command {
        program: "/usr/local/bin/docker".into(),
        real: None,
        arguments: vec!["漢".into(), words.into()],
        directory: Directory::Workspace,
    };
    let mut ui = Ui::new(USUAL);
    ui.asks(&Question { what, ..command });
    let elements = ui.window.elements();
    let says = |words: &str| {
        let mut found = elements.iter().filter(|element| {
            let text = element.text.as_deref().unwrap_or_default();
            text.replace('\u{2060}', "") == words
        });
        let element = found.next().unwrap_or_else(|| panic!("no {words}"));
        assert!(found.next().is_none());
        element
    };
    let ours = says("제대로 보이지 않을 수 있는 글자 1개: U+6F22");
    let value = says(words);
    let font = |element: &ElementInfo| element.text_style.clone().unwrap().family;
    assert_ne!(font(ours), font(value));
    // It has a ground of its own, and a value has none but that of the card.
    assert_eq!(says("漢").effective_fill, value.effective_fill);
    assert_ne!(ours.effective_fill, value.effective_fill);
}

/// The mouse was used last, so the system shows no ring by itself.
#[test]
fn cp11_gui_answer_that_has_the_keyboard_is_not_seen() {
    for question in questions() {
        let mut ui = Ui::new(USUAL);
        ui.click("textbox", "메시지");
        ui.asks(&question);
        ui.seconds(3);
        assert_eq!(ui.keyboard(), REFUSE);
        let [x, y, w, h] = ui.rect(REFUSE);
        let rings = super::pages::outlines(&ui);
        let around = |[left, top, wide, high]: [f32; 4]| {
            left < x && top < y && left + wide > x + w && top + high > y + h && wide < w + 20.0
        };
        assert!(rings.iter().any(|(rect, _)| around(*rect)), "{rings:?}");
    }
}
