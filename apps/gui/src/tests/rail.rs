//! The icons of the panels at the right, and the menu of those that are needed now and then.

use piecrust_client::memory::Remember;
use piecrust_core::cost::Cost;
use piecrust_testkit::replay::found;

use super::*;
use crate::shared::kit::{KitEnv, theme};

/// What has no icon of its own in the rail.
const OTHERS: [(&str, char); 8] = [
    ("할 일", 'l'),
    ("목표", 'o'),
    ("곁질문", 'y'),
    ("지침과 기억", 'i'),
    ("나누기", 'p'),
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

#[test]
fn cp12_gui_state_of_a_row_in_the_menu_of_the_rail_moves_its_shortcut() {
    let k = theme::build(&KitEnv::new(false));
    // As the system writes it.
    let before = if cfg!(target_os = "macos") {
        "⇧⌘"
    } else {
        "Ctrl+Shift+"
    };
    let [todo, guidance, mcp, costs, environment] =
        ["L", "I", "K", "E", "G"].map(|letter| format!("{before}{letter}"));
    let damaged = Cost {
        damaged: true,
        ..Cost::default()
    };
    for open in [false, true] {
        let mut ui = Ui::new(USUAL);
        ui.events([Event::Costs(damaged.clone())]);
        // The dot of the row of an open panel is at its right, too.
        ui.chord(Key::Command(if open { 'l' } else { 'd' }), SHIFTED);
        ui.click("button", "패널 더 보기, 비용: 확인 필요");
        let elements = ui.window.elements();
        let menu = elements.iter().find(|element| element.role == "menu");
        let menu = menu.unwrap();
        let [menu_left, _, menu_width, _] = menu.rect;
        // What the menu itself shows.
        let text = |words: &str| {
            let found = elements.iter().find(|element| {
                let [left, _, width, _] = element.rect;
                let inside = menu_left <= left && left + width <= menu_left + menu_width;
                inside && element.text.as_deref() == Some(words)
            });
            found.unwrap_or_else(|| panic!("no {words}: {:?}", ui.texts()))
        };
        // The shortcuts end where each other does.
        let ends: Vec<f32> = [&todo, &guidance, &mcp, &costs, &environment]
            .iter()
            .map(|shortcut| text(shortcut).rect[0] + text(shortcut).rect[2])
            .collect();
        let apart = ends.iter().any(|end| (end - ends[0]).abs() > 0.5);
        assert!(!apart, "{open}: {ends:?}");
        let starts = [text("할 일").rect[0], text("비용").rect[0]];
        assert!((starts[0] - starts[1]).abs() < 0.5, "{starts:?}");
        // What waits stands before the column: the dot of the rail, and words without a ground.
        let state = text("확인 필요");
        let [left, top, width, height] = state.rect;
        assert!(left + width <= text(&costs).rect[0], "{state:#?}");
        assert_eq!(state.text_color, Some(k.fg.muted), "{state:#?}");
        let (x, y) = (left + width / 2.0, top + height / 2.0);
        let line = elements.iter().find(|element| {
            element.role == "menuitemradio" && element.accessible_name.as_deref() == Some("비용")
        });
        let line = line.unwrap();
        assert_eq!(line.description.as_deref(), Some("확인 필요"), "{line:#?}");
        // Not of the panel that the menu lies over.
        let of_menu = elements.iter().filter(|e| e.path.starts_with(&menu.path));
        let grounds = of_menu.filter(|element| {
            let [l, t, w, h] = element.rect;
            let around = l <= x && x <= l + w && t <= y && y <= t + h;
            around && h < line.rect[3] - 1.0 && element.fill.a > 0.0
        });
        assert_eq!(grounds.count(), 0, "{open}");
        let dot = elements.iter().any(|element| {
            let [l, t, w, h] = element.rect;
            element.fill == k.fg.warning
                && (w, h) == (theme::DOT, theme::DOT)
                && l + w <= left
                && (t + h / 2.0 - y).abs() < 2.0
        });
        assert!(dot, "{open}: no dot");
    }
}

/// rune for macOS names a key with Cmd by the Hangul that it types.
#[test]
fn issue_15_gui_shortcut_is_lost_while_korean_is_typed() {
    let mut ui = Ui::new(USUAL);
    ui.click("textbox", "메시지");
    ui.write("안녕");
    // All of it goes, not the last letter.
    ui.chord(Key::Command('ㅁ'), COMMAND);
    ui.press(Key::Backspace);
    assert_eq!(ui.window.state.draft(), "");
    // Two of ours: a letter that Shift leaves alone, and one that it turns into another.
    for (hangul, name) in [('ㅇ', "바뀐 내용"), ('ㅆ', "터미널")] {
        ui.chord(Key::Command(hangul), SHIFTED);
        assert!(has_region(&ui, name), "{name}");
    }
}
