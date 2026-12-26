//! The icons of the panels at the right, and the menu of those that are needed now and then.

use piecrust_client::memory::Remember;
use piecrust_core::cost::Cost;
use piecrust_testkit::replay::found;

use super::*;

/// What has no icon of its own in the rail.
const OTHERS: [(&str, char); 5] = [
    ("할 일", 'l'),
    ("지침과 기억", 'i'),
    ("MCP 서버", 'k'),
    ("비용", 'e'),
    ("실행 환경", 'g'),
];
const OFTEN: [(&str, char); 5] = [
    ("바뀐 내용", 'd'),
    ("파일", 'f'),
    ("브랜치", 'b'),
    ("작업", 'j'),
    ("브라우저", 'u'),
];
const MORE_PANELS: &str = "패널 더 보기";
const SHIFTED: Mods = Mods {
    shift: true,
    ..COMMAND
};

fn has_region(ui: &Ui, name: &str) -> bool {
    ui.window.elements().iter().any(|element| {
        element.role == "region"
            && !element.exiting
            && element.accessible_name.as_deref() == Some(name)
    })
}

/// The buttons of the rail, from the top.
fn rail(ui: &Ui) -> Vec<String> {
    let elements = ui.window.elements().into_iter();
    let icons = elements.filter(|element| {
        element.role == "button" && !element.exiting && element.path.contains("/rail/")
    });
    icons.filter_map(|icon| icon.accessible_name).collect()
}

/// Whether there is a dot on this button of the rail.
fn marked(ui: &Ui, name: &str) -> bool {
    let elements = ui.window.elements();
    let button = elements
        .iter()
        .find(|element| element.accessible_name.as_deref() == Some(name));
    let [left, top, width, height] = button.unwrap().rect;
    elements.iter().any(|element| {
        let [x, y, w, h] = element.rect;
        [w, h] == [crate::shared::kit::theme::DOT; 2]
            && x >= left
            && y >= top
            && x + w <= left + width
            && y + h <= top + height
    })
}

fn focused(ui: &Ui) -> Option<String> {
    let mut elements = ui.window.elements().into_iter();
    elements.find(|element| element.focused)?.accessible_name
}

/// Tab until it has the keyboard, and Enter.
fn enter_on(ui: &mut Ui, name: &str) {
    for _ in 0..200 {
        ui.press(Key::Tab);
        if focused(ui).as_deref() == Some(name) {
            return ui.press(Key::Enter);
        }
    }
    panic!("the keyboard does not reach {name}");
}

/// Every panel by the pointer, and by the keyboard alone.
fn opens_and_closes_each(size: (f32, f32)) {
    for (name, _) in OFTEN.into_iter().chain(OTHERS) {
        // A narrow window has the rail beside a panel, so that one is open.
        let mut ui = Ui::after(size, fixtures::planning_session());
        let first = if name == "바뀐 내용" { 'f' } else { 'd' };
        ui.chord(Key::Command(first), SHIFTED);
        ui.open_panel(name);
        assert!(has_region(&ui, name), "{name}");
        ui.click("button", name);
        assert!(!has_region(&ui, name), "{name}");

        // By key alone.
        let mut ui = Ui::after(size, fixtures::planning_session());
        ui.chord(Key::Command(first), SHIFTED);
        if OTHERS.iter().any(|(other, _)| *other == name) {
            enter_on(&mut ui, MORE_PANELS);
            for _ in 0..OTHERS.len() {
                if focused(&ui).as_deref() == Some(name) {
                    break;
                }
                ui.press(Key::Down);
            }
            assert_eq!(focused(&ui).as_deref(), Some(name));
            ui.press(Key::Enter);
        } else {
            enter_on(&mut ui, name);
        }
        assert!(has_region(&ui, name), "{name}");
        enter_on(&mut ui, name);
        assert!(!has_region(&ui, name), "{name}");
    }
}

// One for each size: together they take too long on a slow machine.
#[test]
fn cp12_gui_panel_of_the_rail_cannot_be_reached_or_closed_in_the_smallest_window() {
    opens_and_closes_each((480.0, 360.0));
}

#[test]
fn cp12_gui_panel_of_the_rail_cannot_be_reached_or_closed_in_a_narrow_window() {
    opens_and_closes_each(SMALL);
}

#[test]
fn cp12_gui_panel_of_the_rail_cannot_be_reached_or_closed_in_a_middle_window() {
    opens_and_closes_each((800.0, 700.0));
}

#[test]
fn cp12_gui_panel_of_the_rail_cannot_be_reached_or_closed_in_a_usual_window() {
    opens_and_closes_each(USUAL);
}

#[test]
fn cp12_gui_icon_moves_under_the_pointer_when_another_panel_opens() {
    let mut ui = Ui::new(USUAL);
    let closed = rail(&ui);
    ui.open_panel("비용");
    let open = rail(&ui);
    assert_eq!(open[..closed.len()], closed[..], "{open:?}");
    assert_eq!(open[closed.len()..], ["비용"]);
}

#[test]
fn cp12_gui_sign_of_a_panel_in_the_menu_is_not_seen() {
    let damaged = Cost {
        damaged: true,
        ..Cost::default()
    };
    let button = "패널 더 보기, 비용: 확인 필요";
    for size in [(480.0, 360.0), USUAL] {
        let mut ui = Ui::new(size);
        ui.chord(Key::Command('d'), SHIFTED);
        assert!(rail(&ui).contains(&MORE_PANELS.into()));
        ui.events([Event::Costs(damaged.clone())]);
        assert!(rail(&ui).contains(&button.into()), "{:?}", rail(&ui));
        assert!(marked(&ui, button), "{size:?}");
        // Another of the menu does not take it away.
        ui.open_panel("할 일");
        assert!(rail(&ui).contains(&button.into()), "{:?}", rail(&ui));
        ui.click("button", button);
        let line = ui.window.elements().into_iter().find(|element| {
            element.role == "menuitemradio" && element.accessible_name.as_deref() == Some("비용")
        });
        let line = line.unwrap();
        assert_eq!(line.description.as_deref(), Some("확인 필요"), "{line:#?}");
        ui.window.click_by_role("menuitemradio", "비용");
        ui.settle();
        // In sight it says it itself.
        let icons = rail(&ui);
        assert!(icons.contains(&MORE_PANELS.into()), "{icons:?}");
        assert!(!marked(&ui, MORE_PANELS), "{size:?}");
        assert!(icons.contains(&"비용, 확인 필요".into()), "{icons:?}");
        // With the problem the sign goes.
        ui.events([Event::Costs(Cost::default())]);
        let icons = rail(&ui);
        assert!(icons.contains(&"비용".into()), "{icons:?}");
        assert!(icons.contains(&MORE_PANELS.into()), "{icons:?}");
    }
}

#[test]
fn cp17_gui_proposal_is_kept_after_time_under_the_menu_of_the_rail() {
    let list = Ask::Memory(Remember::List);
    let save = "저장: 짧은 제안";
    let mut ui = Ui::after(USUAL, fixtures::remembering(&["짧은 제안"]));
    ui.chord(Key::Command('m'), SHIFTED);
    ui.click("button", MORE_PANELS);
    ui.update(Update::Found(list.clone(), found(&list)));
    ui.seconds(3);
    drop(ui.sent());
    ui.window.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::NONE,
    });
    ui.frame(PresentedOutcome::Presented(None));
    ui.window.click_by_role("button", save);
    for _ in 0..3 {
        ui.frame(PresentedOutcome::Presented(None));
    }
    assert_eq!(ui.sent(), []);
    ui.seconds(2);
    ui.click("button", save);
    let keep = Ask::Memory(Remember::Keep("짧은 제안".into()));
    assert_eq!(ui.sent(), [Command::Ask(keep)]);
}

#[test]
fn cp12_gui_menu_of_the_rail_leaves_the_smallest_window() {
    for size in [(480.0, 360.0), SMALL] {
        let mut ui = Ui::new(size);
        ui.chord(Key::Command('d'), SHIFTED);
        ui.click("button", MORE_PANELS);
        // The menu itself is kept inside by rune, which would scroll it: each line is to be seen.
        for element in ui.window.elements() {
            let [x, y, width, height] = element.rect;
            let inside = x >= 0.0 && y >= 0.0 && x + width <= size.0 && y + height <= size.1;
            let of_the_menu = matches!(element.role, "menu" | "menuitemradio");
            assert!(inside || !of_the_menu, "{size:?}: {:?}", element.rect);
        }
        assert_eq!(ui.names("menuitemradio").len(), OTHERS.len());
    }
}

#[test]
fn cp13_gui_menu_of_the_rail_stays_over_an_approval() {
    let mut ui = Ui::new(USUAL);
    ui.click("button", MORE_PANELS);
    assert!(!ui.names("menuitemradio").is_empty());
    ui.asks(&fixtures::questions()[0].0);
    ui.settle();
    assert_eq!(ui.names("menuitemradio"), [""; 0]);
}
