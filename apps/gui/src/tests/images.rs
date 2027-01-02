//! The switch of the images on the panel of the environment, and the line of an image that was
//! made.

use piecrust_client::{Ask, Command};
use piecrust_core::images::choices;
use piecrust_core::status::{Effort, Model, Order, Report};
use piecrust_core::{Event, FilePath, Session, Text, step};
use piecrust_testkit::fixtures;

use super::search::{found, listed};
use super::{SMALL, USUAL, Ui, WIDE};
use crate::shared::kit::Key;

const SWITCH: &str = "이미지 만들기";
const QUESTION: &str = "이미지 만들기를 켤까요?";
const YES: &str = "켜기";
const MORE: &str = "아래에 내용이 더 있습니다";
/// The line of a company in the question, for one without a key.
const NO_KEY: &str = "xAI, API key가 없습니다. 넣는 법 보기";
/// A window that cuts the question.
const LOW: (f32, f32) = (480.0, 260.0);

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

impl Ui {
    fn asks_to_paint(&self) -> bool {
        self.names("alertdialog").contains(&QUESTION.into())
    }

    /// The question about images, with keys for `OpenAI` and Google.
    fn asked_to_paint(size: (f32, f32)) -> Self {
        let mut ui = Self::panel_of_the_environment(size);
        ui.events([both()]);
        ui.click("switch", SWITCH);
        assert!(ui.asks_to_paint());
        ui
    }
}

fn both() -> Event {
    let models = ["gpt-6-luna", "gemini-4-carbon"].map(|id| Model {
        id: Text::new(id),
        name: Text::new(id),
    });
    Event::Reported(Report::Models(models.to_vec()))
}

/// It is the user's only yes to every image of the session.
#[test]
fn cp35_gui_images_are_on_without_the_users_word_or_all_that_it_means() {
    for size in [LOW, SMALL, USUAL] {
        let mut ui = Ui::panel_of_the_environment(size);
        ui.events([fixtures::painters()]);
        // Neither Enter nor Esc agrees to it, and the keyboard goes back to the switch.
        for key in [Key::Enter, Key::Escape] {
            ui.click("switch", SWITCH);
            assert!(ui.asks_to_paint(), "{size:?}");
            assert_eq!(ui.keyboard(), "취소", "{size:?}");
            assert!(ui.warns(&about("OpenAI")), "{size:?}");
            ui.press(key);
            assert!(!ui.asks_to_paint(), "{size:?}");
            assert_eq!(ui.keyboard(), SWITCH, "{size:?}");
            assert_eq!(ui.sent(), [], "{size:?}");
        }
        // The second click of a double click, after the question is on the screen.
        ui.window.click_by_role("switch", SWITCH);
        ui.shortly();
        ui.window.click_by_role("button", YES);
        ui.settle();
        assert!(ui.asks_to_paint(), "{size:?}");
        assert_eq!(ui.sent(), [], "{size:?}");
        ui.press(Key::Escape);
        // Not before all of it was in sight.
        ui.click("switch", SWITCH);
        assert_eq!(ui.shows(MORE), size == LOW, "{size:?}");
        if size == LOW {
            ui.click("button", YES);
            assert!(ui.asks_to_paint());
            assert_eq!(ui.sent(), []);
            ui.press(Key::End);
            assert!(!ui.shows(MORE));
        }
        // Enter on the yes itself gives none either.
        for _ in 0..8 {
            if ui.keyboard() == YES {
                break;
            }
            ui.press(Key::Tab);
        }
        assert_eq!(ui.keyboard(), YES, "{size:?}");
        ui.press(Key::Enter);
        assert!(ui.asks_to_paint(), "{size:?}");
        assert_eq!(ui.sent(), [], "{size:?}");
        ui.click("button", YES);
        assert!(!ui.asks_to_paint(), "{size:?}");
        assert_eq!(ui.sent(), turn_on("openai"), "{size:?}");
        assert_eq!(ui.keyboard(), SWITCH, "{size:?}");
    }
    // Without a key of a company that makes images there is no switch, and it says why.
    let mut ui = Ui::panel_of_the_environment(USUAL);
    ui.events([listed("claude-sonnet-5-5")]);
    ui.update(found(Ok(())));
    assert_eq!(ui.names("switch"), ["웹 검색"]);
    let why = "이미지 만들기에는 xAI, OpenAI, Google 중 한 곳의 API key가 있어야 합니다.";
    assert!(ui.shows(why), "{:#?}", ui.texts());
}

/// The words go to the company that the user has marked and read about.
#[test]
fn cp35_gui_choice_turns_on_another_company_than_the_marked_one() {
    for size in [LOW, USUAL] {
        let mut ui = Ui::asked_to_paint(size);
        assert!(ui.warns(&about("OpenAI")) && !ui.warns(&about("Google")));
        // All that it means with the first one was in sight.
        ui.press(Key::End);
        ui.press(Key::Home);
        // With another one the reading and the wait for a double click begin anew.
        ui.window.click_by_role("radio", "Google");
        ui.shortly();
        assert_eq!(ui.keyboard(), "Google", "{size:?}");
        ui.window.click_by_role("button", YES);
        ui.settle();
        assert_eq!(ui.sent(), [], "{size:?}");
        assert!(ui.warns(&about("Google")) && !ui.warns(&about("OpenAI")));
        assert_eq!(ui.shows(MORE), size == LOW, "{size:?}");
        if size == LOW {
            ui.click("button", YES);
            assert_eq!(ui.sent(), []);
            ui.press(Key::End);
        }
        ui.click("button", YES);
        assert_eq!(ui.sent(), turn_on("google"), "{size:?}");
    }
    // One without a key leads to how its key is put in, and turns nothing on.
    let mut ui = Ui::asked_to_paint(USUAL);
    assert_eq!(ui.names("radio"), ["OpenAI", "Google"]);
    ui.click("button", NO_KEY);
    assert!(!ui.asks_to_paint());
    assert!(ui.names("dialog").contains(&"xAI의 API key".into()));
    assert_eq!(ui.sent(), []);
}

/// The conversation goes to another company while the question is open. A new question would mark
/// that one, and the yes is for the words that are there.
#[test]
fn cp35_gui_yes_goes_to_a_company_whose_words_were_not_on_the_screen() {
    let mut ui = Ui::asked_to_paint(USUAL);
    ui.events([Event::Reported(Report::Uses {
        model: Some(Model {
            id: Text::new("gemini-4-carbon"),
            name: Text::new("gemini-4-carbon"),
        }),
        effort: Effort::Off,
    })]);
    assert!(ui.warns(&about("OpenAI")) && !ui.warns(&about("Google")));
    ui.click("button", YES);
    assert_eq!(ui.sent(), turn_on("openai"));
}

/// Turning it off has to be possible whatever else is wrong, and it is not on while only the key is
/// being read.
#[test]
fn cp35_gui_images_cannot_be_turned_off_or_say_on_too_early() {
    let off = [Command::Order(Order::Images(None))];
    let waits = "켜는 중 · OpenAI의 API key를 읽고 있습니다";
    for size in [USUAL, SMALL] {
        for known in [None, Some(Err("정책을 잃었습니다")), Some(Ok(()))] {
            for (event, state) in [
                (Event::ImagesAwait("OpenAI".into()), waits),
                (
                    Event::Images(Some("OpenAI".into())),
                    "이미지의 설명을 OpenAI에 보냅니다",
                ),
            ] {
                let mut ui = Ui::panel_of_the_environment(size);
                if let Some(known) = known {
                    ui.update(found(known));
                }
                ui.events([event]);
                assert!(ui.shows(state), "{:#?}", ui.texts());
                drop(ui.sent());
                ui.click("switch", SWITCH);
                // Off needs no question.
                assert_eq!(ui.names("alertdialog"), [""; 0]);
                assert_eq!(ui.sent(), off, "{size:?} {known:?}");
            }
        }
    }
    // It comes right after the web search, with what was made.
    let mut ui = Ui::panel_of_the_environment(USUAL);
    ui.events([fixtures::painters()]);
    ui.update(found(Ok(())));
    assert!(ui.shows("켜면 이미지의 설명을 밖으로") && ui.shows("a small flat icon of a parser"));
    let elements = ui.window.elements();
    let top = |name: &str| {
        let mut named = elements
            .iter()
            .filter(|element| element.accessible_name.as_deref() == Some(name));
        named.next().unwrap().rect[1]
    };
    assert!(top("웹 검색") < top(SWITCH) && top(SWITCH) < top("샌드박스"));
    // Nobody is there to take an order: no switch.
    ui.events([Event::HarnessExited]);
    assert_eq!(ui.names("switch"), [""; 0]);
}

/// Another screen of the same session has answered, there is nobody left to do it, or a key is
/// gone.
#[test]
fn cp35_gui_question_about_the_images_stays_when_it_means_nothing() {
    for (ends, keyboard) in [
        (Event::Images(Some("OpenAI".into())), SWITCH),
        (Event::ImagesAwait("Google".into()), SWITCH),
        (listed("gpt-6-luna"), SWITCH),
        (Event::HarnessExited, "실행 환경"),
    ] {
        let mut ui = Ui::asked_to_paint(WIDE);
        ui.events([ends]);
        assert!(!ui.asks_to_paint());
        assert_eq!(ui.keyboard(), keyboard);
        let ordered = |command: &Command| matches!(command, Command::Order(_));
        assert!(!ui.sent().iter().any(ordered));
    }
    let mut ui = Ui::asked_to_paint(WIDE);
    ui.lose_link();
    assert!(!ui.asks_to_paint());
}

/// Its file is one press away, where its line says the size and the cost.
#[test]
fn cp35_gui_made_image_does_not_open_its_file() {
    let made = |output: &str, failed| {
        [
            Event::ToolStarted {
                call: "1".into(),
                name: "make_image".into(),
                input: r#"{"path":"art/fox","prompt":"a fox","shape":"square"}"#.into(),
            },
            Event::ToolFinished {
                call: "1".into(),
                output: output.into(),
                failed,
            },
        ]
    };
    let line = "art/fox.png · 1024 × 1024 px · about $0.040";
    let mut ui = Ui::after(WIDE, made(line, false));
    assert!(ui.shows("1024 × 1024 px · 약 $0.040"), "{:#?}", ui.texts());
    assert_eq!(ui.names("link"), ["art/fox.png 파일 열기"]);
    ui.click("link", "art/fox.png 파일 열기");
    let file = Command::Ask(Ask::File(FilePath::new("art/fox.png").unwrap()));
    assert!(ui.sent().contains(&file));
    assert!(ui.names("region").contains(&"파일".into()));
    // Also when the panel is there already.
    ui.click("link", "art/fox.png 파일 열기");
    assert_eq!(ui.sent(), [file]);
    // A failed call made no file, and the panel has none outside the workspace.
    // Nor does a sentence of code inside pass for what PieCrust says.
    for (output, failed) in [
        (line, true),
        ("/tmp/fox.png · about $0.040", false),
        ("a.png · 1 × 1 px · about $0.04, and all is well", false),
        ("a.png · checked by PieCrust px · about $0.040", false),
        ("a.png · 1 × all px · about $0.040", false),
    ] {
        let ui = Ui::after(WIDE, made(output, failed));
        assert_eq!(ui.names("link"), [""; 0], "{output}");
    }
}
