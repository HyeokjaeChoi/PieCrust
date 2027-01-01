//! The switch of the web search on the page of the environment.

use crossterm::event::{Event as Input, KeyCode, KeyEvent};
use piecrust_client::approval::Event as Approval;
use piecrust_client::memory::HOLD;
use piecrust_client::{Ask, Command, Found, Update};
use piecrust_core::Event;
use piecrust_core::search::switch;
use piecrust_testkit::fixtures;

use super::{NONE, Ui};

fn on() -> Event {
    Event::Searches(Some("Anthropic".into()))
}

impl Ui {
    fn open_environment(&mut self) {
        self.ctrl('g');
        let known = Ok(Box::new(fixtures::environment()));
        self.update(Update::Found(Ask::Environment, Found::Environment(known)));
        self.sent();
    }

    /// Whether all of what the switch is about is on the screen, whatever its lines are.
    fn asks_to_search(&self) -> bool {
        let rows: String = self.rows().iter().map(|row| row.trim()).collect();
        let bare = |text: &str| text.replace(' ', "");
        bare(&rows).contains(&bare(&switch(false).about))
    }
}

/// It is the user's only yes to every search of the session.
#[test]
fn cp27_search_is_on_without_the_users_word_or_all_that_it_means() {
    let turn_on = [Command::Order(switch(false).order)];
    let mut ui = Ui::new(80, 24);
    ui.open_environment();
    let shown = ui.screen();
    assert!(
        shown.contains("웹 검색이 꺼져 있습니다") && shown.contains("Enter 웹 검색 켜기"),
        "{shown}"
    );
    // No letter alone, and no yes that was typed before the question was on the screen.
    ui.write("y");
    for code in [KeyCode::Enter, KeyCode::Char('y')] {
        ui.app.input(Input::Key(KeyEvent::new(code, NONE)));
    }
    ui.draw();
    assert!(
        ui.asks_to_search() && ui.screen().contains("y 켜기"),
        "{}",
        ui.screen()
    );
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Esc, NONE);
    assert!(!ui.asks_to_search(), "{}", ui.screen());
    // Not all of it is on the screen.
    ui.key(KeyCode::Enter, NONE);
    ui.resize(80, 6);
    ui.write("y");
    assert_eq!(ui.sent(), []);
    ui.resize(80, 24);

    // As a Korean input source sends the same key. What comes of it is in the chat.
    assert!(ui.asks_to_search(), "{}", ui.screen());
    ui.wait();
    ui.write("ㅛ");
    assert_eq!(ui.sent(), turn_on);
    assert!(!ui.screen().contains("켜져 있습니다"), "{}", ui.screen());
    ui.events([on()]);
    let (line, _) = ui.find("웹 검색 켜짐 (Anthropic)").unwrap();
    assert!(line < ui.cursor().0 && ui.find("/실행 환경").is_some());

    // Off needs no question, also before it is on.
    ui.events([Event::SearchAwaits("Anthropic".into())]);
    ui.open_environment();
    let shown = ui.screen();
    assert!(
        shown.contains("Anthropic의 API key를 읽고 있습니다")
            && shown.contains("Enter 웹 검색 끄기"),
        "{shown}"
    );
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Order(switch(true).order)]);
    ui.events([on()]);
    let shown = ui.screen();
    assert!(
        shown.contains("켜져 있습니다 (Anthropic)") && shown.contains("Enter 웹 검색 끄기"),
        "{shown}"
    );
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Order(switch(true).order)]);
    ui.events([Event::Searches(None)]);
    assert!(ui.screen().contains("꺼져 있습니다"), "{}", ui.screen());
}

/// Another screen of the same session has answered, or there is nobody left to do it.
#[test]
fn cp27_question_about_the_search_stays_when_it_means_nothing() {
    for ends in [on(), Event::HarnessExited] {
        let mut ui = Ui::new(80, 24);
        ui.open_environment();
        ui.key(KeyCode::Enter, NONE);
        assert!(ui.asks_to_search(), "{}", ui.screen());
        ui.events([ends]);
        ui.sent();
        assert!(!ui.asks_to_search(), "{}", ui.screen());
        ui.write("y");
        assert_eq!(ui.sent(), []);
    }
    let mut ui = Ui::new(80, 24);
    ui.open_environment();
    ui.events([Event::HarnessExited]);
    assert!(!ui.screen().contains("웹 검색 켜기"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert!(!ui.asks_to_search(), "{}", ui.screen());
}

/// The question has just come onto the screen.
fn asked_to_search() -> Ui {
    let mut ui = Ui::new(80, 24);
    ui.open_environment();
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.asks_to_search(), "{}", ui.screen());
    ui
}

/// Both keys were pressed in one go, and the app comes to the second one after the frame.
#[test]
fn cp27_yes_from_before_the_question_turns_the_search_on() {
    let turn_on = [Command::Order(switch(false).order)];
    let yes = KeyCode::Char('y');
    let mut ui = asked_to_search();
    ui.press_too_early(yes);
    ui.key(yes, NONE);
    assert_eq!(ui.sent(), turn_on);

    // Whoever takes longer to read does not press twice.
    let mut ui = asked_to_search();
    ui.at(ui.now);
    ui.at(ui.now + 9 * HOLD);
    ui.key(yes, NONE);
    assert_eq!(ui.sent(), turn_on);

    // Not all of it was there in the meantime.
    let mut ui = asked_to_search();
    ui.wait();
    ui.resize(80, 6);
    ui.resize(80, 24);
    ui.press_too_early(yes);
    ui.key(yes, NONE);
    assert_eq!(ui.sent(), turn_on);
}

/// The app stood still, so nobody knows when the key was pressed.
#[test]
fn cp27_yes_that_waited_for_a_screen_that_stood_still_turns_the_search_on() {
    let yes = KeyCode::Char('y');
    let mut ui = asked_to_search();
    ui.at(ui.now);
    let awake = ui.now + 9 * HOLD;
    ui.turn(awake);
    ui.pressed(awake, yes, NONE);
    assert_eq!(ui.sent(), []);
    ui.now = awake;
    ui.press_too_early(yes);
    ui.key(yes, NONE);
    assert_eq!(ui.sent(), [Command::Order(switch(false).order)]);
}

/// The card of an approval lay over the question, and nobody read it there.
#[test]
fn cp27_yes_right_after_an_approval_turns_the_search_on() {
    let mut ui = asked_to_search();
    ui.at(ui.now);
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Approval::Asked(question)));
    ui.wait();
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.asks_to_search(), "{}", ui.screen());
    ui.press_too_early(KeyCode::Char('y'));
    ui.key(KeyCode::Char('y'), NONE);
    assert_eq!(ui.sent(), [Command::Order(switch(false).order)]);
}
