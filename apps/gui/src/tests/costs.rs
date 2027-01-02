use piecrust_core::cost::{Cost, Switch};
use piecrust_core::status::{Effort, Model, Order, Report};

use super::pages::{faint, inputs, press_at};
use super::*;

const PANEL: &str = "비용";
/// The button of the menu, when the costs wait for the user.
const WAITS: &str = "패널 더 보기, 비용: 확인 필요";
const FIELD: &str = "한도(달러)";
const SET: &str = "정하기";
const WITHOUT: &str = "한도 없이 계속하기";
const WRONG: &str = "5나 0.5처럼 달러로 적으세요";
const FASTER: &str = "빠른 모드, 가격 2배";
/// High enough for all of the panel to be in sight.
const HIGH: (f32, f32) = (WIDE.0, 2000.0);

/// The panel, open over a session with these costs.
fn counted(size: (f32, f32), cost: Cost) -> Ui {
    let mut ui = Ui::after(size, [Event::Costs(cost)]);
    ui.chord(
        Key::Command('e'),
        Mods {
            shift: true,
            ..COMMAND
        },
    );
    // All of it comes with the session.
    assert_eq!(ui.sent(), []);
    ui
}

fn limit(amount: Option<u64>) -> [Command; 1] {
    [Command::Order(Order::Limit(amount))]
}

fn switches(cost: &Cost) -> Vec<Switch> {
    let groups = cost.groups().into_iter();
    groups.flat_map(|group| group.switches).collect()
}

/// Whether each checkbox is on, by its name, as a screen reader hears it.
/// What can be on or off, as a screen reader hears it.
pub(super) fn checks(ui: &Ui, role: &str) -> Vec<(String, bool)> {
    fn walk(node: &serde_json::Value, role: &str, found: &mut Vec<(String, bool)>) {
        if node["role"] == role {
            let states = node["states"].as_array().into_iter().flatten();
            let on = states.into_iter().any(|state| state == "checked");
            found.push((node["name"].as_str().unwrap().to_owned(), on));
        }
        for child in node["children"].as_array().into_iter().flatten() {
            walk(child, role, found);
        }
    }
    let tree = ui.window.accessibility_json().to_string();
    let mut found = Vec::new();
    walk(&serde_json::from_str(&tree).unwrap(), role, &mut found);
    found
}

/// What a screen reader says of things besides their names.
fn heard(ui: &Ui) -> Vec<String> {
    fn walk(node: &serde_json::Value, found: &mut Vec<String>) {
        found.extend(node["description"].as_str().map(str::to_owned));
        for child in node["children"].as_array().into_iter().flatten() {
            walk(child, found);
        }
    }
    let tree = ui.window.accessibility_json().to_string();
    let mut found = Vec::new();
    walk(&serde_json::from_str(&tree).unwrap(), &mut found);
    found
}

#[test]
fn cp26_gui_costs_panel_leaves_out_a_number_a_note_or_a_switch() {
    let cost = fixtures::costs();
    let mut ui = counted(HIGH, cost.clone());
    // That it is an estimate is said where the sum is.
    assert!(ui.shows("지금까지 쓴 금액 (추정)"));
    // What is good to know besides waits at the end.
    ui.click("button", "자세히");
    let mut words = vec![cost.sum(), Cost::note()];
    for (name, value) in cost.facts() {
        words.extend([name.to_owned(), value]);
    }
    for group in cost.groups() {
        words.extend([group.title.to_owned(), group.note, group.more.to_owned()]);
    }
    for switch in switches(&cost) {
        // Each price stands for itself, and a screen reader hears all of them as sentences.
        assert!(heard(&ui).contains(&switch.about), "{}", switch.about);
        words.push(switch.name);
        for (what, price) in switch.prices {
            assert!(switch.about.contains(&price), "{price}: {}", switch.about);
            words.extend([what, price]);
        }
        words.extend((!switch.note.is_empty()).then_some(switch.note));
    }
    let seen = ui.texts();
    for words in words {
        assert!(seen.contains(&words), "{words}: {seen:#?}");
    }
    assert!(ui.shows("샌드박스 밖에서 확인한"));
    let shown: Vec<_> = switches(&cost)
        .into_iter()
        .map(|switch| (switch.name, switch.on))
        .collect();
    assert_eq!(checks(&ui, "check-box"), shown);
    // Nothing is wrong, so the icon has no sign.
    assert!(ui.names("button").contains(&PANEL.into()));
}

#[test]
fn cp26_gui_switch_of_the_costs_sends_another_order_or_shows_its_own_state() {
    let cost = fixtures::costs();
    let mut ui = counted(HIGH, cost.clone());
    let shown = checks(&ui, "check-box");
    for switch in switches(&cost) {
        ui.click("checkbox", &switch.name);
        assert_eq!(ui.sent(), [Command::Order(switch.order)], "{}", switch.name);
    }
    // Only the session process turns one, and says so with the next costs.
    assert_eq!(checks(&ui, "check-box"), shown);
    ui.events([Event::Costs(Cost {
        fast: Vec::new(),
        ..cost
    })]);
    assert!(!checks(&ui, "check-box").contains(&("Opus 5.5".into(), true)));
    assert!(checks(&ui, "check-box").contains(&("Opus 5".into(), true)));
}

#[test]
fn cp26_gui_typed_limit_is_lost_or_wrong_words_are_sent() {
    let mut ui = counted(HIGH, Cost::default());
    // There is no limit to take away.
    assert!(!ui.names("button").contains(&WITHOUT.into()));
    ui.click("textbox", FIELD);
    ui.write("7.25");
    assert!(ui.shows("7.25"));
    ui.click("button", SET);
    assert_eq!(ui.sent(), limit(Some(7_250_000)));
    assert!(!ui.shows("7.25") && !ui.shows(WRONG));
    ui.click("textbox", FIELD);
    ui.write("0.5");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), limit(Some(500_000)));
    assert!(!ui.shows("0.5"));

    ui.write("다섯");
    for by_key in [false, true] {
        if by_key {
            ui.click("textbox", FIELD);
            ui.press(Key::Enter);
        } else {
            ui.click("button", SET);
        }
        assert_eq!(ui.sent(), []);
        assert!(ui.shows(WRONG) && ui.shows("다섯"), "{:#?}", ui.texts());
    }
    ui.click("textbox", FIELD);
    ui.chord(Key::Command('a'), COMMAND);
    ui.write("$3");
    assert!(!ui.shows(WRONG));
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), limit(Some(3_000_000)));

    ui.events([Event::Costs(fixtures::costs())]);
    ui.click("button", WITHOUT);
    assert_eq!(ui.sent(), limit(None));
}

#[test]
fn cp26_gui_damaged_record_shows_no_way_on_or_sends_another_order() {
    let damaged = Cost {
        damaged: true,
        ..Cost::default()
    };
    let mut ui = Ui::after(HIGH, [Event::Costs(damaged.clone())]);
    // The icon says so while the panel is closed.
    assert!(ui.names("button").contains(&WAITS.into()));
    ui.open_panel(PANEL);
    assert!(ui.shows(damaged.problem().unwrap()) && ui.shows("모릅니다"));
    ui.click("button", WITHOUT);
    assert_eq!(ui.sent(), limit(None));
    ui.click("textbox", FIELD);
    ui.write("2");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), limit(Some(2_000_000)));
    ui.events([Event::Costs(Cost::default())]);
    assert!(!ui.shows("손상") && ui.names("button").contains(&PANEL.into()));
}

#[test]
fn cp26_gui_trouble_with_the_costs_is_unseen_or_cannot_be_read() {
    let (unkept, over, busy) = (
        Cost {
            unkept: true,
            ..fixtures::costs()
        },
        Cost {
            over: true,
            ..fixtures::costs()
        },
        Cost {
            busy: true,
            ..fixtures::costs()
        },
    );
    for dark in [false, true] {
        for cost in [&unkept, &over, &busy] {
            let mut ui = Ui::with(HIGH, dark, Session::default());
            ui.events([Event::Costs(cost.clone())]);
            assert!(ui.names("button").contains(&WAITS.into()));
            ui.open_panel(PANEL);
            assert!(ui.shows(cost.problem().unwrap()));
            // With what is said below the field.
            ui.click("button", SET);
            assert!(ui.shows(WRONG));
            assert_eq!(faint(&ui), [""; 0], "dark {dark}");
        }
    }
}

#[test]
fn cp26_gui_model_runs_at_twice_the_price_without_saying_so() {
    let model = |id: &str, name: &str| Model {
        id: Text::new(id),
        name: Text::new(name),
    };
    let opus = Report::Uses {
        model: Some(model("claude-opus-5-5", "Claude Opus 5.5")),
        effort: Effort::Medium,
    };
    for size in [USUAL, SMALL] {
        let mut ui = Ui::new(size);
        ui.events(fixtures::status());
        ui.events([Event::Costs(fixtures::costs())]);
        // Only another model is fast.
        let plain = "모델, Claude Sonnet 4.6";
        assert!(ui.names("button").contains(&plain.into()));
        ui.events([Event::Reported(opus.clone())]);
        let fast = "모델, Claude Opus 5.5 · 빠른 모드";
        assert!(ui.names("button").contains(&fast.into()));
        let elements = ui.window.elements();
        let words = elements.iter().find(|element| {
            let text = element.text.as_deref().unwrap_or_default();
            text.contains("· 빠른 모드")
        });
        assert!(!words.unwrap().text_cut, "{size:?}: {words:#?}");
        ui.click("button", fast);
        let marked = ui.texts().into_iter().filter(|text| text == FASTER);
        assert_eq!(marked.count(), 1);
        ui.press(Key::Escape);

        ui.events([Event::Costs(Cost {
            fast: Vec::new(),
            ..fixtures::costs()
        })]);
        let plain = "모델, Claude Opus 5.5";
        assert!(ui.names("button").contains(&plain.into()));
        ui.click("button", plain);
        assert!(!ui.shows("빠른 모드"));
    }
}

#[test]
fn cp26_gui_costs_panel_does_not_fit_a_narrow_window() {
    let mut cost = fixtures::costs();
    cost.damaged = true;
    let mut ui = counted((SMALL.0, 2000.0), cost);
    assert!(inputs(&ui).is_empty());
    ui.click("button", SET);
    assert!(ui.shows(WRONG));
    for element in ui.window.elements() {
        let [x, _, width, _] = element.rect;
        let inside = x >= -0.5 && x + width <= SMALL.0 + 0.5;
        assert!(inside && !element.text_cut, "{element:#?}");
    }
    ui.click("button", "돌아가기");
    assert_eq!(inputs(&ui), ["메시지"]);
}

#[test]
fn cp26_gui_page_keys_in_a_side_panel_scroll_the_conversation() {
    // What lies where under this part of the window.
    let lies = |ui: &Ui, part: &str| -> Vec<(String, f32)> {
        let elements = ui.window.elements().into_iter();
        let inside = elements.filter(|element| element.path.contains(part));
        inside
            .map(|element| (element.path, element.rect[1]))
            .collect()
    };
    // Beside the conversation, and over it in a window that has no room for both.
    for size in [(WIDE.0, SMALL.1), SMALL] {
        let mut events = fixtures::stream_without_breaks(8);
        events.push(Event::Costs(fixtures::costs()));
        let mut ui = Ui::after(size, events);
        let open = Mods {
            shift: true,
            ..COMMAND
        };
        let conversation = lies(&ui, "/transcript/");
        ui.chord(Key::Command('e'), open);
        // Beside the conversation the panel leaves it the keyboard, until a press in the panel.
        let mut elements = ui.window.elements().into_iter();
        let words = elements.find(|element| element.path.ends_with("/이 세션의 한도/#0"));
        press_at(&mut ui, words.unwrap().rect);
        let panel = lies(&ui, "/panel body/");
        ui.press(Key::PageDown);
        assert_ne!(lies(&ui, "/panel body/"), panel, "{size:?}");
        ui.press(Key::PageUp);
        assert_eq!(lies(&ui, "/panel body/"), panel, "{size:?}");
        // At the top of the panel it goes no further, and neither does anything else.
        ui.press(Key::PageUp);
        ui.press(Key::Escape);
        assert!(!conversation.is_empty());
        assert_eq!(lies(&ui, "/transcript/"), conversation, "{size:?}");
    }
}

#[test]
fn cp26_gui_switch_for_advice_says_no_price_or_sends_another_order() {
    const NAME: &str = "더 강한 모델에게 조언받기";
    let off = fixtures::costs();
    let switch = off.groups()[2].switches[0].clone();
    assert!(switch.about.contains("Opus 5.5에게 약 $"), "{switch:?}");
    let mut ui = counted(HIGH, off.clone());
    assert!(heard(&ui).contains(&switch.about), "{:#?}", heard(&ui));
    let texts = ui.texts();
    for (who, price) in &switch.prices {
        let at = texts.iter().position(|text| text == who);
        assert_eq!(texts.get(at.unwrap() + 1), Some(price), "{texts:#?}");
    }
    assert!(switch.prices[1].0.contains("→ Opus 5.5") && switch.prices[1].1.contains('$'));
    assert!(texts.contains(&switch.note), "{texts:#?}");
    assert!(checks(&ui, "check-box").contains(&(NAME.into(), false)));
    ui.click("checkbox", NAME);
    assert_eq!(ui.sent(), [Command::Order(Order::Advice(true))]);
    ui.events([Event::Costs(Cost {
        advice: true,
        ..off
    })]);
    assert!(checks(&ui, "check-box").contains(&(NAME.into(), true)));
    ui.click("checkbox", NAME);
    assert_eq!(ui.sent(), [Command::Order(Order::Advice(false))]);
}

#[test]
fn cp26_gui_wait_for_money_is_hidden_or_cannot_be_stopped() {
    const LINE: &str = "다른 요청이 남은 금액을 잡고 있어 끝나기를 기다립니다";
    let waits = |busy| {
        Event::Costs(Cost {
            busy,
            ..fixtures::costs()
        })
    };
    for size in [WIDE, SMALL] {
        let mut ui = Ui::after(size, [Event::RunStarted, waits(true)]);
        assert!(ui.shows(LINE));
        ui.events([waits(false)]);
        assert!(!ui.shows(LINE));
        ui.events([waits(true)]);
        ui.click("button", "작업 중단");
        assert!(matches!(ui.sent()[..], [Command::Abort(_)]));
    }
}
