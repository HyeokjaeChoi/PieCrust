//! Whose models can be chosen, and what the user reads of a maker without a key.

use crossterm::event::KeyCode;
use piecrust_client::Command;
use piecrust_core::makers::MINIMAX;
use piecrust_core::status::{Model, Order, Report};
use piecrust_core::{Event, Text, keys};
use piecrust_testkit::fixtures;

use super::{NONE, Ui};

/// A model of a maker without a key would answer nothing, and a user who puts a key in without
/// knowing who gets the conversation has not chosen that.
#[test]
fn cp30_maker_without_a_key_looks_usable() {
    let mut ui = Ui::after(80, 60, fixtures::status());
    ui.write("/모델");
    ui.key(KeyCode::Enter, NONE);
    ui.sent();
    let (models, _) = ui.find("Anthropic 모델").unwrap();
    let (without, _) = ui.find("API key가 없는 제공사").unwrap();
    let (maker, _) = ui.find("MiniMax").unwrap();
    assert!(models < without && without < maker, "{}", ui.screen());
    let untried = keys::UNTRIED;
    assert!(!ui.screen().contains(untried), "{}", ui.screen());

    while ui.find("▌ MiniMax").is_none() {
        ui.key(KeyCode::Down, NONE);
    }
    assert!(
        ui.screen().contains("Enter API key 넣는 법"),
        "{}",
        ui.screen()
    );
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    // PieCrust says it, and nobody inside.
    assert!(!ui.screen().contains("안에서 온 내용"), "{}", ui.screen());
    let bare = |text: &str| text.replace([' ', '\n'], "");
    let mut read = String::new();
    for _ in 0..60 {
        read.push_str(&bare(&ui.screen()));
        ui.key(KeyCode::Down, NONE);
    }
    for (title, words) in keys::page(&MINIMAX) {
        // No row of the screen is as wide as this, so a row of its own ends each of them.
        for word in [&*bare(title)].into_iter().chain(words.split_whitespace()) {
            assert!(word.len() > 60 || read.contains(word), "{title}: {word}");
        }
    }
    ui.key(KeyCode::Enter, NONE);
    let copied = ui.app.take_copied();
    assert_eq!(copied, Some(keys::command(&MINIMAX)));
    assert_eq!(ui.sent(), []);

    // Back to the list, which has its models once the key is there.
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.find("▌ MiniMax").is_some(), "{}", ui.screen());
    let model = |id: &str, name: &str| Model {
        id: Text::new(id),
        name: Text::new(name),
    };
    let models = vec![
        model("MiniMax-M4", "MiniMax M4"),
        model("claude-sonnet-4-6", "Claude Sonnet 4.6"),
    ];
    ui.events([Event::Reported(Report::Models(models))]);
    let title = format!("MiniMax 모델 ({untried})");
    assert!(ui.screen().contains(&title), "{}", ui.screen());
    let screen = ui.screen();
    let (_, without) = screen.split_once("API key가 없는 제공사").unwrap();
    assert!(!without.contains("MiniMax"), "{screen}");
    // Its old row is gone, so the mark returns to the model in use rather than another item.
    assert!(ui.find("▌ Claude Sonnet 4.6").is_some(), "{}", ui.screen());
    while ui.find("▌ MiniMax M4").is_none() {
        ui.key(KeyCode::Down, NONE);
    }
    ui.key(KeyCode::Enter, NONE);
    let order = Order::Model("MiniMax-M4".into());
    assert_eq!(ui.sent(), [Command::Order(order)]);
}

#[test]
fn issue_208_model_list_without_used_model_clears_mark_instead_of_jumping() {
    let mut ui = Ui::after(80, 60, fixtures::status());
    ui.command("/모델");
    ui.key(KeyCode::Down, NONE);
    let opus = ui.find("▌ Claude Opus 5.5");
    assert!(opus.is_some(), "{}", ui.screen());
    let model = |id: &str, name: &str| Model {
        id: Text::new(id),
        name: Text::new(name),
    };
    // Reported model in use is gone and the picked model is gone too.
    let models = vec![model("MiniMax-M4", "MiniMax M4")];
    ui.events([
        Event::Reported(Report::Uses {
            model: None,
            effort: piecrust_core::status::Effort::Medium,
        }),
        Event::Reported(Report::Models(models)),
    ]);
    assert!(!ui.screen().contains('▌'), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    // Moving explicitly picks the first item again.
    ui.key(KeyCode::Down, NONE);
    assert!(ui.find("▌ MiniMax M4").is_some(), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(
        ui.sent(),
        [Command::Order(Order::Model("MiniMax-M4".into()))]
    );
}
