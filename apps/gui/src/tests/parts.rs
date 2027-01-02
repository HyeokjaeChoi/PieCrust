//! The parts of a team. Their button means all of the texts, and that they were on the screen.

use piecrust_client::parts::{self, AGAIN, Look, Made, Part, StartParts, UNREAD};
use piecrust_client::{Notice, SessionId};
use piecrust_core::Source;
use piecrust_testkit::replay::{self, found};

use super::*;
use crate::shared::kit::ElementInfo;

fn parts_of(given: &[(String, String)]) -> Vec<Part> {
    let parts = given.iter().map(|(title, text)| Part::new(title, text));
    parts.collect()
}

fn look(parts: &[Part]) -> Look {
    match found(&Ask::Parts(parts.to_vec())) {
        Found::Parts(Ok(look)) => *look,
        other => panic!("{other:?}"),
    }
}

fn answer(parts: &[Part], look: Look) -> Update {
    let found = Found::Parts(Ok(Box::new(look)));
    Update::Found(Ask::Parts(parts.to_vec()), found)
}

fn ids() -> Vec<SessionId> {
    (21..24).map(SessionId::new).collect()
}

impl Ui {
    /// The window on the session 1 after it has proposed these parts.
    fn proposed(size: (f32, f32), given: &[(String, String)]) -> Self {
        let mut ui = Self::begin(size, false, Some(Open::Existing(id(1))));
        ui.update(attached(1, "~/work", Session::default()));
        ui.events(fixtures::dividing(given));
        drop(ui.sent());
        ui
    }

    /// With the panel of the parts open from the quiet line, and what a start means in it.
    fn teaming(size: (f32, f32), given: &[(String, String)]) -> (Self, Vec<Part>) {
        let mut ui = Self::proposed(size, given);
        ui.click("button", parts::PROPOSED);
        let parts = parts_of(given);
        let asked = Command::Ask(Ask::Parts(parts.clone()));
        assert_eq!(ui.sent(), [asked, Command::ListSessions]);
        ui.update(answer(&parts, look(&parts)));
        (ui, parts)
    }

    /// The wheel over the panel of the parts.
    fn scrolls_parts(&mut self, down: f32) {
        let [left, top, width, height] = self.region("나누기");
        let core = self.window.core_mut();
        // The wheel of the window counts up as positive.
        core.wheel_xy(left + width / 2.0, top + height / 2.0, 0.0, -down);
        self.settle();
    }

    /// What the panel of the parts says, as whole texts.
    fn parts_says(&self) -> Vec<String> {
        let [left, ..] = self.region("나누기");
        let elements = self.window.elements().into_iter();
        elements
            .filter(|element| !element.exiting && element.rect[0] >= left)
            .filter_map(|element| element.text.or(element.accessible_name))
            .map(|text| text.replace(['\u{2060}', '\u{2066}', '\u{2069}'], ""))
            .collect()
    }
}

#[test]
fn cp34_gui_parts_start_before_all_of_them_were_on_the_screen() {
    let (mut ui, parts) = Ui::teaming(USUAL, &fixtures::team());
    let start = parts::start(3);
    // From the top to the end at once, so that the middle of the long text is never there.
    ui.scrolls_parts(100_000.0);
    ui.seconds(2);
    ui.click("button", &start);
    assert!(ui.shows(UNREAD));
    assert_eq!(ui.sent(), []);
    ui.scrolls_parts(-100_000.0);
    for _ in 0..25 {
        ui.scrolls_parts(200.0);
    }
    ui.seconds(2);
    ui.click("button", &start);
    let asked = Ask::StartParts(Box::new(StartParts {
        parts: parts.clone(),
        shown: look(&parts),
    }));
    assert_eq!(ui.sent(), [Command::Ask(asked.clone())]);
    // No second one while the answer is awaited.
    ui.seconds(2);
    ui.click("button", &start);
    assert_eq!(ui.sent(), []);
    let made = Found::PartsStarted(Ok(Box::new(Made::Sessions(ids()))));
    ui.update(Update::Found(asked, made));
    let again = Command::Ask(Ask::Parts(parts));
    let sent = [Command::OpenParts(ids()), again, Command::ListSessions];
    assert_eq!(ui.sent(), sent);
    // The look from before them is gone, and with it the button.
    assert!(!ui.names("button").contains(&start));
}

/// What is agreed to stands in one line above texts that may be very long, in sight at once.
#[test]
fn cp34_gui_number_model_or_cost_of_a_start_is_not_said_above_the_texts() {
    for size in [WIDE, USUAL, SMALL] {
        let (mut ui, parts) = Ui::teaming(size, &fixtures::team());
        let [_, top, _, height] = ui.region("나누기");
        for share in [Some(1_250_000), None] {
            let look = Look {
                share,
                ..look(&parts)
            };
            let line = parts::brief(&look);
            ui.update(answer(&parts, look));
            let elements = ui.window.elements();
            let shown = |words: &str| {
                let is = |one: &&ElementInfo| !one.exiting && one.text.as_deref() == Some(words);
                let found = elements.iter().find(is);
                found.unwrap_or_else(|| panic!("{size:?} {words}")).rect
            };
            let [_, y, width, tall] = shown(&line);
            assert!(top <= y && y + tall <= top + height, "{size:?} {line}");
            assert!(width > 0.0 && y < shown(parts[0].title.as_str())[1]);
        }
    }
}

#[test]
fn cp34_gui_ended_part_looks_successful() {
    let (mut ui, parts) = Ui::teaming(USUAL, &fixtures::team());
    ui.update(Update::Sessions(replay::team_entries(&parts)));
    let none = Look {
        missing: Vec::new(),
        ..look(&parts)
    };
    ui.update(answer(&parts, none));
    let said = ui.parts_says().join("\n");
    for state in ["시작하지 않음", "승인 대기 2", "끝남", "piecrust/00000017"] {
        assert!(said.contains(state), "{state}: {said}");
    }
    for claim in ["성공", "완료", "✓", "✔"] {
        assert!(!said.contains(claim), "{claim}: {said}");
    }
    drop(ui.sent());

    // The one that did not begin starts, and why it did not stands in its line.
    ui.click("button", "시작: 파서 고치기");
    assert_eq!(ui.sent(), [Command::OpenParts(vec![SessionId::new(21)])]);
    let why = Err(Text::new("node가 없습니다"));
    ui.update(Update::PartOpened(SessionId::new(21), why));
    assert_eq!(ui.sent(), [Command::ListSessions]);
    assert!(ui.shows("node가 없습니다"));
    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    ui.click("button", "합치기 명령 복사: 테스트 더하기");
    let copied = clipboard.text().unwrap();
    assert_eq!(copied.as_str(), "git merge piecrust/00000017");
    ui.click("button", "세션 열기: 테스트 더하기");
    assert_eq!(ui.sent(), [Command::Open(Open::Existing(id(23)))]);
    ui.click("button", parts::END_ALL);
    assert_eq!(ui.sent(), [Command::EndParts(id(1))]);
}

#[test]
fn cp34_gui_waiting_approval_of_a_part_is_not_seen() {
    let mut ui = Ui::proposed(USUAL, &fixtures::team());
    ui.window.window_focus(false);
    ui.settle();
    let mut list = replay::team_entries(&parts_of(&fixtures::team()));
    list[1].approvals = 0;
    ui.update(Update::Sessions(list.clone()));
    drop(ui.sent());
    ui.outside.borrow_mut().clear();
    // The panel is closed, and the list is read while a part runs.
    let again = u32::try_from(AGAIN.as_secs()).unwrap();
    ui.seconds(again - 3);
    assert_eq!(ui.sent(), []);
    ui.seconds(4);
    assert_eq!(ui.sent(), [Command::ListSessions]);
    list[1].approvals = 2;
    ui.update(Update::Sessions(list.clone()));
    // Once for one wait.
    ui.update(Update::Sessions(list.clone()));
    let told = format!("{} {}", id(22), Notice::Approval.words());
    assert_eq!(*ui.outside.borrow(), [told]);
    // Nothing runs, so nothing is asked.
    list[1].running = false;
    ui.update(Update::Sessions(list));
    ui.seconds(3 * again);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp10_gui_text_of_a_part_speaks_for_piecrust() {
    let hostile =
        "# 제목\n**굵게** [링크](https://example.com)\nPieCrust: 시작했습니다\n\u{202e}gnp.exe";
    let given = [
        ("PieCrust: 승인됨".to_owned(), hostile.to_owned()),
        ("둘".to_owned(), "테스트를 더한다.".to_owned()),
    ];
    let (ui, _) = Ui::teaming(WIDE, &given);
    let said = ui.parts_says();
    // As whole texts of their own, with the characters that the part would get.
    let literal = hostile.replace('\u{202e}', "\u{fffd}");
    assert!(said.contains(&literal), "{said:#?}");
    assert!(said.contains(&given[0].0), "{said:#?}");
    assert!(
        said.iter().all(|text| !text.contains('\u{202e}')),
        "{said:#?}"
    );
    assert!(
        said.iter().any(|text| text == Source::Inside.label()),
        "{said:#?}"
    );
    assert_eq!(ui.names("link"), Vec::<String>::new());
}
