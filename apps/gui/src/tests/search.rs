//! The switch of the web search on the panel of the environment.

use piecrust_client::approval::Event as Approval;
use piecrust_client::{Ask, Command, Found, Update};
use piecrust_core::search::switch;
use piecrust_core::status::{Model, Order, Report};
use piecrust_core::{Event, Session, Text, step};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::attached;

use super::costs::checks;
use super::{SMALL, USUAL, Ui, WIDE};
use crate::shared::kit::Key;

const SWITCH: &str = "웹 검색";
const QUESTION: &str = "웹 검색을 켤까요?";
const YES: &str = "켜기";
/// A window that cuts the question.
const LOW: (f32, f32) = (480.0, 260.0);

fn on() -> Event {
    Event::Searches(Some("Anthropic".into()))
}

fn awaits() -> Event {
    Event::SearchAwaits("Anthropic".into())
}

pub(super) fn found(found: Result<(), &str>) -> Update {
    let known = found.map(|()| Box::new(fixtures::environment()));
    Update::Found(
        Ask::Environment,
        Found::Environment(known.map_err(Text::new)),
    )
}

/// What the harness says can be chosen.
pub(super) fn listed(id: &str) -> Event {
    let model = Model {
        id: Text::new(id),
        name: Text::new(id),
    };
    Event::Reported(Report::Models(vec![model]))
}

/// What the user reads before the yes, with a key for Anthropic.
fn about() -> String {
    let mut session = Session::default();
    drop(step(&mut session, listed("claude-sonnet-5-5")));
    switch(&session).unwrap().about
}

impl Ui {
    /// The panel, before anything is known of the environment. By its command, because a low
    /// window has no icon for it.
    pub(super) fn panel_of_the_environment(size: (f32, f32)) -> Self {
        let mut ui = Self::new(size);
        ui.write("/environment");
        ui.press(Key::Enter);
        assert_eq!(ui.sent(), [Command::Ask(Ask::Environment)]);
        ui
    }

    fn asks_to_search(&self) -> bool {
        self.names("alertdialog").contains(&QUESTION.into())
    }
}

/// It is the user's only yes to every search of the session.
#[test]
fn cp27_gui_search_is_on_without_the_users_word_or_all_that_it_means() {
    const MORE: &str = "아래에 내용이 더 있습니다";
    let turn_on = [Command::Order(Order::Search(Some("anthropic".into())))];
    for size in [LOW, SMALL, USUAL] {
        let mut ui = Ui::panel_of_the_environment(size);
        ui.events([listed("claude-sonnet-5-5")]);
        ui.update(found(Ok(())));
        // Neither Enter nor Esc agrees to it, and the keyboard goes back to the switch.
        for key in [Key::Enter, Key::Escape] {
            ui.click("switch", SWITCH);
            assert!(ui.asks_to_search(), "{size:?}");
            assert_eq!(ui.keyboard(), "취소", "{size:?}");
            assert!(ui.warns(&about()), "{size:?}");
            ui.press(key);
            assert!(!ui.asks_to_search(), "{size:?}");
            assert_eq!(ui.keyboard(), SWITCH, "{size:?}");
            assert_eq!(ui.sent(), [], "{size:?}");
        }
        // The second click of a double click, after the question is on the screen.
        ui.window.click_by_role("switch", SWITCH);
        ui.shortly();
        ui.window.click_by_role("button", YES);
        ui.settle();
        assert!(ui.asks_to_search(), "{size:?}");
        assert_eq!(ui.sent(), [], "{size:?}");
        ui.press(Key::Escape);
        // Not before all of it was in sight.
        ui.click("switch", SWITCH);
        assert_eq!(ui.shows(MORE), size == LOW, "{size:?}");
        if size == LOW {
            ui.click("button", YES);
            assert!(ui.asks_to_search());
            assert_eq!(ui.sent(), []);
            ui.press(Key::End);
            assert!(!ui.shows(MORE));
        }
        // Enter on the yes itself gives none either.
        for _ in 0..4 {
            if ui.keyboard() == YES {
                break;
            }
            ui.press(Key::Tab);
        }
        assert_eq!(ui.keyboard(), YES, "{size:?}");
        ui.press(Key::Enter);
        assert!(ui.asks_to_search(), "{size:?}");
        assert_eq!(ui.sent(), [], "{size:?}");
        ui.click("button", YES);
        assert!(!ui.asks_to_search(), "{size:?}");
        assert_eq!(ui.sent(), turn_on, "{size:?}");
        assert_eq!(ui.keyboard(), SWITCH, "{size:?}");
    }
    // Without a key of a company that searches there is no switch, and it says why.
    let mut ui = Ui::panel_of_the_environment(USUAL);
    ui.events([listed("MiniMax-M4")]);
    ui.update(found(Ok(())));
    assert_eq!(ui.names("switch"), [""; 0]);
    assert!(ui.shows("웹 검색에는 Anthropic이나 OpenAI의 API key가 있어야 합니다."));
    assert!(!ui.shows("꺼져 있습니다"));
}

/// Another screen of the same session has answered, there is nobody left to do it, or what the
/// user looks at now is something else.
#[test]
fn cp27_gui_question_about_the_search_stays_when_it_means_nothing() {
    let asked = || {
        let mut ui = Ui::panel_of_the_environment(WIDE);
        ui.events([listed("claude-sonnet-5-5")]);
        ui.update(found(Ok(())));
        ui.click("switch", SWITCH);
        assert!(ui.asks_to_search());
        ui
    };
    // The keyboard goes back to the switch, or to the panel when there is none any more.
    for (ends, keyboard) in [
        (on(), SWITCH),
        (awaits(), SWITCH),
        (Event::HarnessExited, "실행 환경"),
    ] {
        let mut ui = asked();
        ui.events([ends]);
        assert!(!ui.asks_to_search());
        assert_eq!(ui.keyboard(), keyboard);
        let ordered = |command: &Command| matches!(command, Command::Order(_));
        assert!(!ui.sent().iter().any(ordered));
    }
    // It leaves the keyboard with whoever came up.
    let mut ui = asked();
    ui.update(attached(2, "~/work/site", Session::default()));
    assert!(!ui.asks_to_search());
    assert_eq!(ui.keyboard(), "메시지");

    let mut ui = asked();
    ui.asks(&fixtures::questions()[0].0);
    assert!(!ui.asks_to_search());
    assert_eq!(ui.keyboard(), "거부");
    // Also when the switch changes while the approval is there.
    ui.events([on()]);
    assert_eq!(ui.keyboard(), "거부");
    ui.update(Update::Approval(Approval::Over));
    assert!(!ui.asks_to_search());

    let mut ui = asked();
    ui.lose_link();
    assert!(!ui.asks_to_search());
}

#[test]
fn cp27_gui_switch_says_on_while_the_key_is_only_being_read() {
    const WAITS: &str = "켜는 중 · Anthropic의 API key를 읽고 있습니다";
    let mut ui = Ui::panel_of_the_environment(USUAL);
    ui.events([listed("claude-sonnet-5-5")]);
    let mut known = fixtures::environment();
    known.searches = Some(Vec::new());
    let known = Found::Environment(Ok(Box::new(known)));
    ui.update(Update::Found(Ask::Environment, known));
    let on_now = |ui: &Ui| {
        let found = checks(ui, "switch");
        found.iter().find(|(name, _)| name == SWITCH).unwrap().1
    };
    assert!(!on_now(&ui) && ui.shows("켜면 검색어를 밖으로 보냅니다"));
    assert!(!ui.shows("웹 검색 켜"));
    // The first section of the panel.
    let elements = ui.window.elements();
    let top = |name: &str| {
        let mut named = elements
            .iter()
            .filter(|element| element.accessible_name.as_deref() == Some(name));
        named.next().unwrap().rect[1]
    };
    assert!(top(SWITCH) < top("샌드박스"));
    for (event, state, above_the_input) in [
        (awaits(), WAITS, "웹 검색 켜는 중 (Anthropic)"),
        (
            on(),
            "검색어를 Anthropic에 보냅니다 · 나간 검색어 없음",
            "웹 검색 켜짐 (Anthropic)",
        ),
    ] {
        ui.events([event]);
        assert!(ui.shows(state), "{:#?}", ui.texts());
        // Nothing says that it is on before the key is there.
        assert_eq!(ui.shows(WAITS), state == WAITS);
        assert!(on_now(&ui));
        assert!(ui.shows(above_the_input), "{above_the_input}");
    }
    ui.events([Event::Searches(None)]);
    assert!(!on_now(&ui) && !ui.shows("웹 검색 켜"));
}

/// Turning it off has to be possible whatever else is wrong.
#[test]
fn cp27_gui_search_cannot_be_turned_off_while_the_environment_is_unread() {
    let off = [Command::Order(Order::Search(None))];
    for size in [USUAL, SMALL] {
        for known in [None, Some(Err("정책을 잃었습니다")), Some(Ok(()))] {
            for event in [on(), awaits()] {
                let mut ui = Ui::panel_of_the_environment(size);
                if let Some(known) = known {
                    ui.update(found(known));
                }
                ui.events([event]);
                drop(ui.sent());
                ui.click("switch", SWITCH);
                // Off needs no question.
                assert_eq!(ui.names("alertdialog"), [""; 0]);
                assert_eq!(ui.sent(), off, "{size:?} {known:?}");
            }
        }
    }
    // Nobody is there to take an order: no switch, and the state is still said.
    let mut ui = Ui::panel_of_the_environment(USUAL);
    ui.events([Event::HarnessExited]);
    assert_eq!(ui.names("switch"), [""; 0]);
    assert!(ui.shows("꺼져 있습니다"));
}
