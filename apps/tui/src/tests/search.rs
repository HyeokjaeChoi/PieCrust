//! The switch of the web search on the page of the environment.

use crossterm::event::{Event as Input, KeyCode, KeyEvent};
use piecrust_client::approval::Event as Approval;
use piecrust_client::memory::HOLD;
use piecrust_client::{Ask, Command, Found, Update};
use piecrust_core::status::{Effort, Model, Order, Report};
use piecrust_core::{Event, Text};
use piecrust_testkit::fixtures;

use super::{NONE, Ui};

/// Whom the words go to beside a Claude model, as the question says it.
const BY_ANTHROPIC: &str = "Anthropic과 미국의 검색 회사(Brave Search 등)";

/// The whole question, written here once more by hand.
fn question(goes_to: &str) -> String {
    format!(
        "에이전트가 정한 검색어가 묻지 않고 {goes_to}로 나갑니다. 검색어에는 이 폴더에서 읽은 \
         내용이 들어갈 수 있습니다. 1,000번에 $10이고 모델의 값이 조금 더 듭니다. 이 세션에서만 \
         켜지고, 나간 검색어는 모두 실행 환경에 남습니다."
    )
}

fn model(id: &str) -> Model {
    Model {
        id: Text::new(id),
        name: Text::new(id),
    }
}

/// What the harness says can be chosen.
pub(super) fn listed(ids: &[&str]) -> Event {
    Event::Reported(Report::Models(ids.iter().map(|id| model(id)).collect()))
}

fn turn_on(by: &str) -> [Command; 1] {
    [Command::Order(Order::Search(Some(by.to_owned())))]
}

fn on() -> Event {
    Event::Searches(Some("Anthropic".into()))
}

impl Ui {
    /// A session with a key for Anthropic.
    fn with_claude(width: u16, height: u16) -> Self {
        Self::after(width, height, [listed(&["claude-sonnet-5-5"])])
    }

    pub(super) fn open_environment(&mut self) {
        self.ctrl('g');
        let known = Ok(Box::new(fixtures::environment()));
        self.update(Update::Found(Ask::Environment, Found::Environment(known)));
        self.sent();
    }

    /// Whether all of this is on the screen, whatever its lines are.
    pub(super) fn has_whole(&self, text: &str) -> bool {
        let rows: String = self.rows().iter().map(|row| row.trim()).collect();
        let bare = |text: &str| text.replace(' ', "");
        bare(&rows).contains(&bare(text))
    }

    /// Whether all of what the switch is about is on the screen.
    fn asks_to_search(&self) -> bool {
        self.has_whole(&question(BY_ANTHROPIC))
    }
}

/// It is the user's only yes to every search of the session.
#[test]
fn cp27_search_is_on_without_the_users_word_or_all_that_it_means() {
    let mut ui = Ui::with_claude(80, 24);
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
    assert_eq!(ui.sent(), turn_on("anthropic"));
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
    assert_eq!(ui.sent(), [Command::Order(Order::Search(None))]);
    ui.events([on()]);
    let shown = ui.screen();
    assert!(
        shown.contains("켜져 있습니다 (Anthropic)") && shown.contains("Enter 웹 검색 끄기"),
        "{shown}"
    );
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Order(Order::Search(None))]);
    ui.events([Event::Searches(None)]);
    assert!(ui.screen().contains("꺼져 있습니다"), "{}", ui.screen());
}

/// Another screen of the same session has answered, or there is nobody left to do it.
#[test]
fn cp27_question_about_the_search_stays_when_it_means_nothing() {
    for ends in [on(), Event::HarnessExited] {
        let mut ui = Ui::with_claude(80, 24);
        ui.open_environment();
        ui.key(KeyCode::Enter, NONE);
        assert!(ui.asks_to_search(), "{}", ui.screen());
        ui.events([ends]);
        ui.sent();
        assert!(!ui.asks_to_search(), "{}", ui.screen());
        ui.write("y");
        assert_eq!(ui.sent(), []);
    }
    let mut ui = Ui::with_claude(80, 24);
    ui.open_environment();
    ui.events([Event::HarnessExited]);
    assert!(!ui.screen().contains("웹 검색 켜기"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert!(!ui.asks_to_search(), "{}", ui.screen());
}

/// The question has just come onto the screen.
fn asked_to_search() -> Ui {
    let mut ui = Ui::with_claude(80, 24);
    ui.open_environment();
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.asks_to_search(), "{}", ui.screen());
    ui
}

/// Both keys were pressed in one go, and the app comes to the second one after the frame.
#[test]
fn cp27_yes_from_before_the_question_turns_the_search_on() {
    let turn_on = turn_on("anthropic");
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
    assert_eq!(ui.sent(), turn_on("anthropic"));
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
    assert_eq!(ui.sent(), turn_on("anthropic"));
}

/// The yes is for the company that the user reads there.
#[test]
fn cp27_question_names_another_company_than_the_one_that_would_search() {
    let uses = Report::Uses {
        model: Some(model("gpt-6-luna")),
        effort: Effort::Off,
    };
    let both = listed(&["claude-sonnet-5-5", "gpt-6-luna"]);
    let mut ui = Ui::after(80, 24, [both, Event::Reported(uses)]);
    ui.open_environment();
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.has_whole(&question("OpenAI")), "{}", ui.screen());
    assert!(!ui.screen().contains("Anthropic"), "{}", ui.screen());
    ui.wait();
    ui.write("y");
    assert_eq!(ui.sent(), turn_on("openai"));
}

#[test]
fn cp27_search_without_its_key_is_offered_or_not_said_why() {
    let mut ui = Ui::after(80, 24, [listed(&["MiniMax-M4"])]);
    ui.open_environment();
    let why = "웹 검색에는 Anthropic이나 OpenAI의 API key가 있어야 합니다.";
    assert!(ui.has_whole(why), "{}", ui.screen());
    let shown = ui.screen();
    assert!(
        !shown.contains("웹 검색 켜기") && !shown.contains("꺼져 있습니다"),
        "{shown}"
    );
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
}

/// The company follows the model, and the model can be another one than a moment ago.
#[test]
fn cp27_yes_goes_to_a_company_whose_words_were_not_read() {
    let uses = |id| {
        Event::Reported(Report::Uses {
            model: Some(model(id)),
            effort: Effort::Off,
        })
    };
    let both = listed(&["claude-sonnet-5-5", "gpt-6-luna"]);
    let mut ui = Ui::after(80, 24, [both, uses("claude-sonnet-5-5")]);
    ui.open_environment();
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.asks_to_search(), "{}", ui.screen());
    ui.wait();
    ui.events([uses("gpt-6-luna")]);
    ui.sent();
    // The new words have only just come onto the screen.
    ui.press_too_early(KeyCode::Char('y'));
    assert_eq!(ui.sent(), []);
    assert!(ui.has_whole(&question("OpenAI")), "{}", ui.screen());
    ui.key(KeyCode::Char('y'), NONE);
    assert_eq!(ui.sent(), turn_on("openai"));
}
