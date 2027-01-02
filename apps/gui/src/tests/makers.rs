//! Whose models can be chosen, and what the user reads of a maker without a key.

use piecrust_client::Command;
use piecrust_core::makers::{MAKERS, MINIMAX};
use piecrust_core::status::{Effort, Model, Order, Report};
use piecrust_core::{Event, Text, keys};
use piecrust_testkit::fixtures;

use super::pages::{contrast, named};
use super::{SMALL, USUAL, Ui, WIDE};
use crate::shared::kit::{Key, KeyEvent, KitEnv, Mods, clipboard, theme};

const MODEL: &str = "모델, Claude Sonnet 4.6";
const PAGE: &str = "MiniMax의 API key";
const REPLACE: &str = "API key 바꾸기";
const TERMINAL: &str = "터미널에서 넣기";

impl Ui {
    /// The page of the maker without a key, from the menu of the models.
    fn open_key_page(&mut self) {
        self.click("button", MODEL);
        // By the keyboard, which reaches a row that a small window has no room for.
        for name in [&without(), MINIMAX.name] {
            for _ in 0..40 {
                if self.keyboard() == name {
                    break;
                }
                self.press(Key::Down);
            }
            self.press(Key::Enter);
        }
        assert_eq!(self.names("dialog"), [PAGE]);
    }
}

/// The row behind which the makers without a key are, with a key of Anthropic alone.
fn without() -> String {
    without_of(0)
}

/// The same with so many keys more.
fn without_of(more: usize) -> String {
    format!("API key가 없는 제공사 {}곳", MAKERS.len() - 1 - more)
}

/// The names of the groups of the menu.
fn headings(ui: &Ui) -> Vec<String> {
    let mut names = ui.names("group");
    names.retain(|name| !name.is_empty());
    names
}

fn models(models: impl IntoIterator<Item = (String, String)>) -> Event {
    let models = models.into_iter().map(|(id, name)| Model {
        id: Text::new(&id),
        name: Text::new(&name),
    });
    Event::Reported(Report::Models(models.collect()))
}

#[test]
fn cp30_gui_chosen_model_has_no_mark_at_the_end_of_its_row() {
    for size in [USUAL, SMALL] {
        let mut ui = Ui::new(size);
        ui.events(fixtures::status());
        ui.click("button", MODEL);
        let all = ui.window.elements();
        let row = all.iter().find(|element| {
            let name = element.accessible_name.as_deref();
            element.role == "menuitemradio" && name == Some("Claude Sonnet 4.6")
        });
        let [x, y, width, height] = row.unwrap().rect;
        let marks = all.iter().filter(|element| {
            element.role == "icon" && element.rect[1] >= y && element.rect[1] < y + height
        });
        let inside = marks.filter(|mark| mark.rect[0] > x && mark.rect[0] < x + width);
        let ends: Vec<f32> = inside.map(|mark| mark.rect[0] + mark.rect[2]).collect();
        let [end] = ends[..] else { panic!("{ends:?}") };
        assert!(
            (x + width - end - 6.0).abs() < 1.0,
            "{end} of {}",
            x + width
        );
    }
}

/// A model of a maker without a key would answer nothing, and a user who puts a key in without
/// knowing who gets the conversation has not chosen that.
#[test]
fn cp30_gui_maker_without_a_key_looks_usable() {
    let k = theme::build(&KitEnv::new(false));
    let mut ui = Ui::new(USUAL);
    ui.events(fixtures::status());
    ui.click("button", MODEL);
    let offered = ui.names("menuitemradio");
    assert!(offered.contains(&"Claude Opus 5.5".into()), "{offered:?}");
    // Every maker but the one of the models has no key.
    let rest = MAKERS.iter().map(|maker| maker.name);
    let rest: Vec<_> = rest.filter(|name| *name != "Anthropic").collect();
    for name in &rest {
        assert!(!offered.contains(&name.to_string()), "{offered:?}");
    }
    assert_eq!(ui.names("menuitem"), [without(), REPLACE.into()]);
    assert_eq!(headings(&ui), ["Anthropic"]);
    ui.click("menuitem", &without());
    let mut listed = ui.names("menuitem");
    listed.retain(|name| *name != without() && name != REPLACE);
    assert_eq!(listed, rest);
    assert!(!ui.shows(keys::UNTRIED));
    // It can be chosen, and its ink is not that of a choice.
    let elements = ui.window.elements();
    let row = |role: &str, name: &str| {
        let mut rows = elements.iter().filter(|element| {
            element.role == role && element.accessible_name.as_deref() == Some(name)
        });
        rows.next().unwrap().clone()
    };
    let maker = row("menuitem", MINIMAX.name);
    assert!(maker.focusable && !maker.disabled, "{maker:#?}");
    let ink = |words: &str| {
        let mut texts = elements
            .iter()
            .filter(|element| element.text.as_deref() == Some(words));
        texts.next().unwrap().text_color.unwrap()
    };
    assert_eq!(ink(MINIMAX.name), k.fg.muted);
    let chosen = ink("Claude Opus 5.5");
    assert!(contrast(chosen, k.fg.muted) > 1.5, "{chosen:?}");

    // With its key the maker has its models, says that nobody has tried it, and is not below.
    ui.press(Key::Escape);
    ui.events([models([
        ("claude-sonnet-4-6".into(), "Claude Sonnet 4.6".into()),
        ("MiniMax-M4".into(), "MiniMax M4".into()),
        // A name that the code inside made up is not offered.
        ("another-model".into(), "Another Model".into()),
    ])]);
    ui.click("button", MODEL);
    let title = format!("MiniMax · {}", keys::UNTRIED);
    assert_eq!(headings(&ui), ["Anthropic", &title]);
    ui.click("menuitem", &without_of(1));
    assert!(!ui.names("menuitem").contains(&MINIMAX.name.into()));
    assert!(!ui.names("menuitemradio").contains(&"Another Model".into()));
    ui.click("menuitemradio", "MiniMax M4");
    let order = Order::Model("MiniMax-M4".into());
    assert_eq!(ui.sent(), [Command::Order(order)]);

    // A key that is wrong can be replaced, and only where there is one.
    ui.click("button", MODEL);
    ui.click("menuitem", REPLACE);
    let mut listed = ui.names("menuitem");
    listed.retain(|name| *name != without_of(1) && name != REPLACE);
    assert_eq!(listed, ["Anthropic", MINIMAX.name]);
    ui.click("menuitem", MINIMAX.name);
    assert_eq!(ui.names("dialog"), [PAGE]);
}

#[test]
fn cp30_gui_choice_of_a_maker_without_a_key_changes_the_model() {
    let mut ui = Ui::new(USUAL);
    ui.events(fixtures::status());
    ui.open_key_page();
    assert_eq!(ui.sent(), []);
    // The menu gives the keyboard back to its button, and the field shall have it.
    assert!(ui.window.core().has_secure_focus());
    // Nothing is in it yet.
    ui.press(Key::Enter);
    assert_eq!(ui.names("dialog"), [PAGE]);
    for closes in [
        |ui: &mut Ui| ui.press(Key::Escape),
        |ui: &mut Ui| ui.click("button", "닫기"),
    ] {
        closes(&mut ui);
        assert_eq!(ui.names("dialog"), [""; 0]);
        assert_eq!(ui.keyboard(), "메시지");
        assert!(ui.names("button").contains(&MODEL.into()));
        assert_eq!(ui.sent(), []);
        ui.open_key_page();
    }
}

/// It is what the user reads before they give a company their code.
#[test]
fn cp30_gui_key_page_leaves_a_part_out() {
    let squashed = |text: &str| {
        let text = text.split_whitespace().collect::<String>();
        text.replace('`', "")
    };
    for size in [USUAL, SMALL, (360.0, 480.0)] {
        let mut ui = Ui::new(size);
        ui.events(fixtures::status());
        ui.open_key_page();
        // First the step that the page is for.
        let [_, y, _, height] = ui.rect("저장");
        assert!(y > 0.0 && y + height <= size.1, "{size:?}");
        assert!(!ui.shows("security add") && !ui.shows("secret-tool store"));
        ui.tab_to(TERMINAL);
        ui.press(Key::Enter);
        // The keyboard has scrolled the card.
        let mut above = f32::MIN;
        let shown = squashed(&ui.texts().concat());
        for (title, words) in keys::page(&MINIMAX) {
            let elements = ui.window.elements();
            let head = elements
                .iter()
                .find(|element| element.text.as_deref() == Some(title));
            // That of the last part is the line that opens it.
            if title != "API key 넣기" {
                let [_, y, _, _] = head.unwrap_or_else(|| panic!("{title}")).rect;
                assert!(y > above, "{title}");
                above = y;
            }
            for line in words.lines() {
                assert!(shown.contains(&squashed(line)), "{title}: {line}");
            }
        }
        assert_eq!(ui.names("link"), [""; 0]);
        assert_eq!(ui.window.take_url_requests(), [""; 0]);
        // It scrolls inside the card, and the way out stays in sight.
        let [_, y, _, height] = ui.rect("닫기");
        assert!(y > 0.0 && y + height <= size.1, "{size:?}");
        let clipboard = clipboard::memory();
        ui.window.use_clipboard(&clipboard);
        ui.tab_to("명령 복사");
        ui.press(Key::Enter);
        assert_eq!(
            clipboard.text().map(|text| text.to_string()),
            Some(keys::command(&MINIMAX)),
            "{size:?}"
        );
    }
}

/// Many models of one maker, with the one at `chosen` in use.
pub(super) fn chosen_of(many: u32, chosen: u32) -> [Event; 3] {
    let name = |day: u32| format!("Sonnet {day}");
    let id = |day: u32| format!("claude-sonnet-4-6-202601{day:02}");
    let listed = models((1..=many).map(|day| (id(day), name(day))));
    let efforts = Event::Reported(Report::Efforts(vec![Effort::Medium, Effort::High]));
    let uses = Event::Reported(Report::Uses {
        model: Some(Model {
            id: Text::new(&id(chosen)),
            name: Text::new(&name(chosen)),
        }),
        effort: Effort::Medium,
    });
    [listed, efforts, uses]
}

impl Ui {
    /// Where a row of the menu is, and how much of its height can be seen.
    fn row(&self, name: &str) -> ([f32; 4], f32) {
        let mut rows = self.window.elements().into_iter().filter(|element| {
            element.role.starts_with("menuitem") && element.accessible_name.as_deref() == Some(name)
        });
        let row = rows.next().unwrap();
        (row.rect, row.visible[3])
    }
}

/// Whoever opens a long menu has to see what is chosen now.
#[test]
fn cp16_gui_chosen_model_is_out_of_sight_in_a_long_menu() {
    const CHOSEN: &str = "Sonnet 31";
    // By the pointer, by the keyboard on the button, and by the command.
    let ways: [fn(&mut Ui); 3] = [
        |ui| ui.window.click_by_role("button", "모델, Sonnet 31"),
        |ui| {
            ui.click("button", "모델, Sonnet 31");
            ui.press(Key::Escape);
            assert_eq!(ui.keyboard(), "모델, Sonnet 31");
            ui.window.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
        },
        |ui| {
            ui.write("/model");
            ui.window.key(KeyEvent {
                key: Key::Enter,
                mods: Mods::NONE,
            });
        },
    ];
    for size in [SMALL, USUAL] {
        for (nth, open) in ways.iter().enumerate() {
            let mut ui = Ui::new(size);
            ui.events(chosen_of(40, 31));
            open(&mut ui);
            // At once: nothing of the list moves on the screen after it has come.
            ui.shortly();
            let within = |ui: &Ui| ui.row(CHOSEN).0[1] - ui.row("Sonnet 30").0[1];
            let ([_, y, _, height], seen) = ui.row(CHOSEN);
            assert_eq!(seen, height, "{size:?}, way {nth}");
            assert!(y >= 0.0 && y + height <= size.1, "{size:?}, way {nth}: {y}");
            assert_eq!(within(&ui), height, "{size:?}, way {nth}");
            let at = ui.row(CHOSEN).0;
            ui.settle();
            assert_eq!(ui.row(CHOSEN).0, at, "{size:?}, way {nth}");
            assert_eq!(ui.keyboard(), CHOSEN, "{size:?}, way {nth}");
            // The list is longer than the window, or this has shown nothing.
            assert_eq!(ui.row("Sonnet 1").1, 0.0, "{size:?}, way {nth}");
        }
        // A list that fits stays where it is.
        let mut ui = Ui::new(size);
        ui.events(chosen_of(3, 3));
        ui.click("button", "모델, Sonnet 3");
        let ([_, _, _, height], seen) = ui.row("Sonnet 1");
        assert_eq!(seen, height, "{size:?}");
    }
}

/// rune gives the keyboard to what comes to lie under the pointer.
#[test]
fn cp12_gui_resting_pointer_picks_in_the_menu_of_the_models() {
    let mut ui = Ui::new(USUAL);
    ui.events(chosen_of(5, 2));
    let open = |ui: &mut Ui| {
        ui.write("/model");
        ui.press(Key::Enter);
    };
    open(&mut ui);
    let rows: Vec<_> = (1..=5)
        .map(|nth| (format!("Sonnet {nth}"), ui.row(&format!("Sonnet {nth}")).0))
        .collect();
    ui.press(Key::Escape);
    for (name, [x, y, width, height]) in rows {
        let (x, y) = (x + width / 2.0, y + height / 2.0);
        ui.window.pointer_move(x, y);
        open(&mut ui);
        assert_eq!(ui.keyboard(), "Sonnet 2", "at {name}");
        // The first arrow may only light up the row that has the keyboard.
        ui.press(Key::Down);
        if ui.keyboard() == "Sonnet 2" {
            ui.press(Key::Down);
        }
        assert_eq!(ui.keyboard(), "Sonnet 3", "at {name}");
        // One that moves picks.
        ui.window.pointer_move(x + 1.0, y);
        ui.settle();
        assert_eq!(ui.keyboard(), name);
        ui.press(Key::Escape);
        ui.press(Key::Escape);
        // A press is meant, also of one that has not moved.
        ui.window.pointer_move(x, y);
        open(&mut ui);
        drop(ui.sent());
        ui.window.pointer_down(x, y);
        ui.window.pointer_up(x, y);
        ui.settle();
        let sent = ui.sent();
        let id = format!(
            "claude-sonnet-4-6-202601{:0>2}",
            name.replace("Sonnet ", "")
        );
        assert_eq!(sent, [Command::Order(Order::Model(id))], "at {name}");
    }
    // So is the wheel, and the keys still go on from where they were.
    ui.events(chosen_of(40, 2));
    open(&mut ui);
    let ([x, y, width, height], _) = ui.row("Sonnet 4");
    ui.press(Key::Escape);
    ui.window.pointer_move(x + width / 2.0, y + height / 2.0);
    open(&mut ui);
    ui.window.wheel(x + width / 2.0, y + height / 2.0, -60.0);
    ui.settle();
    assert!(ui.row("Sonnet 4").0[1] < y - 30.0);
    assert_eq!(ui.keyboard(), "Sonnet 2");
}

/// A list that ends between two rows looks as if it were whole, and one over the input hides what
/// is written.
#[test]
fn cp12_gui_menu_of_the_models_hides_its_end_or_the_input() {
    let told = chosen_of(3, 1);
    for size in [SMALL, USUAL, WIDE] {
        for talks in [false, true] {
            let mut ui = Ui::new(size);
            if talks {
                ui.events(fixtures::prompt("질문"));
            }
            ui.events(told.clone());
            ui.click("button", "모델, Sonnet 1");
            ui.settle();
            let [_, menu, _, tall] = named(&ui, "menu", "모델").rect;
            let [_, input, _, height] = named(&ui, "textbox", "메시지").rect;
            let over = menu < input + height && input < menu + tall;
            assert!(!over, "{size:?}, {talks}: {menu} {tall} {input}");
            // At the start there is more room below the input.
            assert_eq!(menu > input, !talks, "{size:?}");
            let (row, seen) = ui.row(&without());
            assert!(seen >= row[3] / 2.0, "{size:?}, {talks}: {seen} of {row:?}");
            ui.click("menuitem", &without());
            ui.settle();
            let (row, seen) = ui.row("OpenRouter");
            assert_eq!(seen, row[3], "{size:?}, {talks}");
        }
    }
}
