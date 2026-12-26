//! The keyboard in the panels at the right: where it lands, what it scrolls and what it never
//! frames.

use piecrust_client::Server;
use piecrust_testkit::replay::found;

use super::browser::rings;
use super::*;

/// Each panel at the right, with the letter of its shortcut.
const PANELS: [(&str, char); 10] = [
    ("바뀐 내용", 'd'),
    ("파일", 'f'),
    ("브랜치", 'b'),
    ("작업", 'j'),
    ("할 일", 'l'),
    ("지침과 기억", 'i'),
    ("MCP 서버", 'k'),
    ("브라우저", 'u'),
    ("비용", 'e'),
    ("실행 환경", 'g'),
];

impl Ui {
    /// A session with something for every panel.
    fn busy(size: (f32, f32)) -> Self {
        let mut events = fixtures::planning_session();
        events.extend(fixtures::status());
        events.extend([
            Event::Costs(fixtures::costs()),
            fixtures::jobs(),
            fixtures::explorers(),
        ]);
        let mut ui = Self::after(size, events);
        let server = |port| Server {
            port,
            running: true,
            address: None,
        };
        ui.update(Update::Servers((3000..3032).map(server).collect()));
        ui
    }

    /// The shortcut of a panel, which opens and closes it.
    fn panel(&mut self, letter: char) {
        let mods = Mods {
            shift: true,
            ..COMMAND
        };
        self.chord(Key::Command(letter), mods);
    }

    /// Answers what the panels asked for, as a session would.
    fn answer_panels(&mut self) {
        // One answer may bring another question, as that of the files does.
        for _ in 0..2 {
            for command in self.sent() {
                if let Command::Ask(ask) = command {
                    self.update(Update::Found(ask.clone(), found(&ask)));
                }
            }
        }
    }
}

/// The keyboard is on something of one line, with its ring, or in a field.
fn assert_held(ui: &Ui, case: &str) {
    let elements = ui.window.elements();
    let covers = elements
        .iter()
        .any(|element| element.accessible_name.as_deref() == Some("돌아가기"));
    let focused = elements.iter().find(|element| element.focused);
    let focused = focused.unwrap_or_else(|| panic!("{case}: nothing has the keyboard"));
    let name = focused.accessible_name.as_deref();
    if covers {
        assert_ne!(name, Some("돌아가기"), "{case}");
        // The conversation is not in sight.
        assert_ne!(name, Some("메시지"), "{case}");
    }
    if focused.role != "textbox" {
        assert!(
            focused.focus_visible && focused.rect[3] <= 60.0,
            "{case}: {focused:#?}"
        );
    }
}

#[test]
fn cp12_gui_panel_opened_by_its_key_is_framed_all_round_or_loses_the_keyboard() {
    for size in [SMALL, (900.0, 600.0), USUAL, WIDE] {
        for (name, letter) in PANELS {
            let case = format!("{name} {size:?}");
            let mut ui = Ui::busy(size);
            // While it still reads, after the answer, and opened again with all of it known.
            ui.panel(letter);
            assert_held(&ui, &case);
            ui.answer_panels();
            assert_held(&ui, &case);
            ui.panel(letter);
            ui.panel(letter);
            assert_held(&ui, &case);
        }
    }
}

/// Where each text of a panel is.
fn placed(ui: &Ui, name: &str) -> Vec<(String, f32)> {
    let elements = ui.window.elements();
    let region = elements.iter().find(|element| {
        element.role == "region" && element.accessible_name.as_deref() == Some(name)
    });
    let under = format!("{}/", region.unwrap().path);
    let inside = elements
        .iter()
        .filter(|element| element.path.starts_with(&under) && !element.exiting);
    inside
        .filter_map(|element| Some((element.text.clone()?, element.rect[1])))
        .collect()
}

#[test]
fn cp12_gui_panel_that_overflows_cannot_be_scrolled_by_the_keys() {
    for (name, letter) in PANELS {
        let mut ui = Ui::busy(SMALL);
        ui.panel(letter);
        ui.answer_panels();
        ui.panel(letter);
        ui.panel(letter);
        ui.answer_panels();
        if name == "파일" {
            open_a_file(&mut ui);
        }
        if name == "바뀐 내용" {
            ui.changes(&fixtures::large_diff(3, 40));
        }
        let before = placed(&ui, name);
        ui.press(Key::PageDown);
        assert_ne!(placed(&ui, name), before, "{name}");
    }
}

/// Opens the first file of the tree of the panel for files.
fn open_a_file(ui: &mut Ui) {
    for start in ["src,", "lib.rs"] {
        let names = ui.names("button");
        let row = names.iter().find(|name| name.starts_with(start));
        ui.click("button", &row.expect("the row is there").clone());
        ui.answer_panels();
    }
}

/// What scrolls is no stop of Tab, unless it has a caret or a cursor. Those draw no ring around
/// all of themselves.
#[test]
fn cp12_gui_scroll_area_or_title_is_a_stop_of_the_keyboard() {
    const POINTED: [&str; 3] = ["대화 기록", "바뀐 줄", "파일의 줄"];
    let mut reached = Vec::new();
    for size in [SMALL, WIDE] {
        for (name, letter) in PANELS {
            let mut ui = Ui::busy(size);
            ui.panel(letter);
            ui.answer_panels();
            if name == "파일" {
                open_a_file(&mut ui);
            }
            for _ in 0..60 {
                ui.press(Key::Tab);
                let elements = ui.window.elements();
                let focused = elements.iter().find(|element| element.focused);
                let focused = focused.expect("something has the keyboard");
                let said = focused.accessible_name.as_deref().unwrap_or_default();
                if let Some(pointed) = POINTED.iter().find(|pointed| **pointed == said) {
                    reached.push(*pointed);
                    assert_eq!(rings(&ui), [], "{name} {size:?}: {pointed}");
                } else {
                    assert!(
                        !["group", "log", "region", "list", "heading"].contains(&focused.role),
                        "{name} {size:?}: {focused:#?}"
                    );
                }
            }
        }
    }
    for pointed in POINTED {
        assert!(reached.contains(&pointed), "{pointed}");
    }
}

#[test]
fn cp12_gui_panel_opened_by_its_key_takes_the_keyboard_to_what_is_not_chosen() {
    let mut ui = Ui::busy(SMALL);
    ui.chord(
        Key::Command('m'),
        Mods {
            shift: true,
            ..COMMAND
        },
    );
    ui.answer_panels();
    let elements = ui.window.elements();
    let focused = elements.iter().find(|element| element.focused).unwrap();
    assert_eq!(focused.accessible_name.as_deref(), Some("기억"));
    assert!(focused.focus_visible, "{focused:#?}");
    // The list of the sessions, too.
    ui.update(Update::Sessions(sessions()));
    ui.chord(Key::Command('b'), COMMAND);
    let elements = ui.window.elements();
    let focused = elements.iter().find(|element| element.focused).unwrap();
    assert!(focused.focus_visible, "{focused:#?}");
}
