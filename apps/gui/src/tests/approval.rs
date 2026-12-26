//! CP-11 and CP-13 on the approval card.

use piecrust_client::approval::{Answer, Ending, Event as Approval, Question, RequestId, What};
use piecrust_testkit::fixtures;

use super::*;
use crate::shared::kit::theme::S5;

const REFUSE: &str = "거부";
const WHOLE: &str = "내리기";

fn questions() -> [Question; 4] {
    fixtures::questions().map(|(question, _)| question)
}

fn answer(question: &Question, answer: Answer) -> Command {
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
    fn shortly(&mut self) {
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

    fn rect(&self, button: &str) -> [f32; 4] {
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
            if of_this > height {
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
                    ui.click_waits(name);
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
