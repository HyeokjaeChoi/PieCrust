//! The switch of the images on the page of the environment.

use crossterm::event::{Event as Input, KeyCode, KeyEvent};
use piecrust_client::{Command, Update};
use piecrust_core::images::choices;
use piecrust_core::status::{Effort, Model, Order, Report};
use piecrust_core::{Event, Session, Text, step};
use piecrust_testkit::fixtures;

use super::search::listed;
use super::{NONE, Ui};

fn turn_on(company: &str) -> [Command; 1] {
    [Command::Order(Order::Images(Some(company.to_owned())))]
}

/// What the user reads before the yes to this company.
fn about(company: &str) -> String {
    let mut session = Session::default();
    drop(step(&mut session, fixtures::painters()));
    let mut all = choices(&session).into_iter();
    let of = all.find(|choice| choice.by.maker.name == company);
    of.unwrap().about
}

/// The question has just come onto the screen, with keys for `OpenAI` and Google.
fn asked_to_paint() -> Ui {
    let mut ui = Ui::after(80, 24, [listed(&["gpt-6-luna", "gemini-4-carbon"])]);
    ui.open_environment();
    ui.key(KeyCode::Char('i'), NONE);
    assert!(ui.has_whole(&about("OpenAI")), "{}", ui.screen());
    ui
}

/// It is the user's only yes to every image of the session.
#[test]
fn cp35_images_are_on_without_the_users_word_or_all_that_it_means() {
    let mut ui = Ui::after(80, 24, [fixtures::painters()]);
    ui.open_environment();
    let shown = ui.screen();
    assert!(
        shown.contains("이미지 만들기가 꺼져 있습니다") && shown.contains("i 이미지 켜기"),
        "{shown}"
    );
    // No yes that was typed before the question was on the screen.
    ui.write("y");
    for code in [KeyCode::Char('i'), KeyCode::Char('y')] {
        ui.app.input(Input::Key(KeyEvent::new(code, NONE)));
    }
    ui.draw();
    let shown = ui.screen();
    assert!(
        ui.has_whole(&about("OpenAI")) && shown.contains("y 켜기"),
        "{shown}"
    );
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Esc, NONE);
    assert!(!ui.has_whole(&about("OpenAI")), "{}", ui.screen());
    // Not all of it is on the screen.
    ui.key(KeyCode::Char('i'), NONE);
    ui.resize(80, 8);
    ui.wait();
    ui.write("y");
    assert_eq!(ui.sent(), []);
    ui.resize(80, 24);
    ui.wait();
    // As a Korean input source sends the same key.
    ui.write("ㅛ");
    assert_eq!(ui.sent(), turn_on("openai"));

    // Off needs no question, also before it is on.
    for (event, state, key) in [
        (
            Event::ImagesAwait("OpenAI".into()),
            "OpenAI의 API key를 읽고 있습니다",
            'i',
        ),
        (
            Event::Images(Some("OpenAI".into())),
            "켜져 있습니다 (OpenAI)",
            'ㅑ',
        ),
    ] {
        ui.events([event]);
        ui.open_environment();
        let shown = ui.screen();
        assert!(
            shown.contains(state) && shown.contains("i 이미지 끄기"),
            "{shown}"
        );
        ui.key(KeyCode::Char(key), NONE);
        assert_eq!(ui.sent(), [Command::Order(Order::Images(None))]);
        ui.key(KeyCode::Esc, NONE);
    }
    // Without a key of a company that makes images, its key does nothing, and it says why.
    let mut ui = Ui::after(80, 24, [listed(&["claude-sonnet-5-5"])]);
    ui.open_environment();
    let why = "이미지 만들기에는 xAI, OpenAI, Google 중 한 곳의 API key가 있어야 합니다.";
    assert!(ui.has_whole(why), "{}", ui.screen());
    ui.key(KeyCode::Char('i'), NONE);
    ui.wait();
    ui.write("y");
    assert_eq!(ui.sent(), []);
}

/// The offer changes between the last picture and the press: the yes is for the words on it.
#[test]
fn cp35_yes_goes_to_a_company_whose_words_were_not_on_the_screen() {
    let gemini = Event::Reported(Report::Uses {
        model: Some(Model {
            id: Text::new("gemini-4-carbon"),
            name: Text::new("gemini-4-carbon"),
        }),
        effort: Effort::Off,
    });
    // The conversation goes to Google now, and a new question would mark that.
    for drawn in [false, true] {
        let mut ui = asked_to_paint();
        ui.wait();
        ui.app.update(Update::Event(gemini.clone()));
        if drawn {
            ui.draw();
            assert!(ui.has_whole(&about("OpenAI")), "{}", ui.screen());
        }
        ui.write("y");
        assert_eq!(ui.sent(), turn_on("openai"), "{drawn}");
    }
    // OpenAI has no key any more, or there is one more company to choose from.
    let more = &["grok-4.7", "gpt-6-luna", "gemini-4-carbon"][..];
    for (models, sent) in [(&["gemini-4-carbon"][..], false), (more, true)] {
        let mut ui = asked_to_paint();
        ui.wait();
        ui.app.update(Update::Event(listed(models)));
        // Without its key it is not sent at all. It never goes to another one.
        ui.write("y");
        let to_openai = turn_on("openai");
        assert_eq!(ui.sent(), to_openai.get(..usize::from(sent)).unwrap());
        let mut ui = asked_to_paint();
        ui.wait();
        ui.events([listed(models)]);
        ui.write("y");
        assert_eq!(ui.sent(), []);
    }
}

/// The words go to the company that the user has marked and read about.
#[test]
fn cp35_choice_turns_on_another_company_than_the_marked_one() {
    let mut ui = asked_to_paint();
    ui.wait();
    // With another one the wait begins anew.
    ui.key(KeyCode::Down, NONE);
    assert!(ui.has_whole(&about("Google")), "{}", ui.screen());
    assert!(!ui.has_whole(&about("OpenAI")), "{}", ui.screen());
    ui.write("y");
    assert_eq!(ui.sent(), []);
    ui.wait();
    ui.write("y");
    assert_eq!(ui.sent(), turn_on("google"));

    // One without a key leads to how its key is put in, and turns nothing on.
    let mut ui = asked_to_paint();
    ui.key(KeyCode::Up, NONE);
    let shown = ui.screen();
    assert!(
        shown.contains("xAI · API key 없음") && shown.contains("Enter API key 넣는 법"),
        "{shown}"
    );
    ui.wait();
    ui.write("y");
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.screen().contains("API key 넣기"), "{}", ui.screen());
    ui.key(KeyCode::Esc, NONE);
    assert!(
        ui.screen().contains("xAI · API key 없음"),
        "{}",
        ui.screen()
    );
    // Somebody else has turned it on.
    ui.events([Event::Images(Some("Google".into()))]);
    assert!(
        !ui.screen().contains("xAI · API key 없음"),
        "{}",
        ui.screen()
    );
}
