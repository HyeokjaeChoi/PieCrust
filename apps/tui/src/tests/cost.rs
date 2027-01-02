//! The panel of the costs, and where fast mode is said.

use crossterm::event::KeyCode;
use piecrust_client::{Command, Update};
use piecrust_core::cost::Cost;
use piecrust_core::status::{Effort, Model, Order, Report};
use piecrust_core::{Event, Sourced, Text};
use piecrust_testkit::fixtures;

use super::chat::session_after;
use super::{NONE, Ui};
use crate::shared::text::width;

fn open(width: u16, height: u16, cost: Cost) -> Ui {
    let mut ui = Ui::after(width, height, [Event::Costs(cost)]);
    ui.write("/비용");
    ui.key(KeyCode::Enter, NONE);
    ui
}

/// All words on the screen in one line, so that a wrapped text is found.
fn said(ui: &Ui) -> String {
    ui.screen().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn limit(limit: Option<u64>) -> [Command; 1] {
    [Command::Order(Order::Limit(limit))]
}

/// What the switches order, from the top.
fn orders(cost: &Cost) -> Vec<Order> {
    let switches = cost.groups().into_iter().flat_map(|group| group.switches);
    switches.map(|switch| switch.order).collect()
}

#[test]
fn cp26_cost_panel_leaves_out_a_line_a_note_or_a_switch() {
    let cost = fixtures::costs();
    let ui = open(100, 60, cost.clone());
    let header = &ui.rows()[0];
    assert!(header.starts_with("비용 "), "{header}");
    assert!(header.ends_with(Cost::SOURCE.label()), "{header}");
    let mut parts = vec!["지금까지".to_owned()];
    parts.push(format!("{} (추정)", cost.sum()));
    let facts = cost.facts().into_iter();
    parts.extend(facts.map(|(name, value)| format!("{name}: {value}")));
    parts.extend(["한도", "한도 정하기", "한도 없이 계속하기"].map(str::to_owned));
    for group in cost.groups() {
        parts.extend([group.title, &group.note, group.more].map(str::to_owned));
        for switch in group.switches {
            let state = if switch.on { "켜짐" } else { "꺼짐" };
            parts.push(format!("{} {state} {}", switch.name, switch.about));
        }
    }
    parts.push(Cost::note());
    // All of it, in this order.
    let mut rest = said(&ui);
    for part in parts {
        let at = rest.find(&part);
        let at = at.unwrap_or_else(|| panic!("{part}:\n{}", ui.screen()));
        rest = rest.split_off(at + part.len());
    }
}

#[test]
fn cp26_enter_sends_another_order_than_that_of_the_picked_line() {
    let cost = fixtures::costs();
    let mut ui = open(100, 60, cost.clone());
    assert_eq!(ui.sent(), []);
    ui.wait();
    let orders = std::iter::once(Order::Limit(None)).chain(orders(&cost));
    let mut last = None;
    for order in orders {
        ui.key(KeyCode::Down, NONE);
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), [Command::Order(order.clone())]);
        last = Some(order);
    }
    // There is nothing below the last one.
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Order(last.unwrap())]);
}

#[test]
fn cp26_panel_shows_an_old_state_or_the_mark_moves_to_another_choice() {
    let cost = fixtures::costs();
    let none = Cost {
        limit: None,
        ..cost.clone()
    };
    let mut ui = open(80, 40, cost.clone());
    ui.wait();
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), limit(None));
    ui.app.update(Update::Event(Event::Costs(none.clone())));
    assert!(ui.app.needs_frame());
    ui.draw();
    assert!(ui.screen().contains("한도: 없음"), "{}", ui.screen());
    assert!(!ui.screen().contains("한도 없이"), "{}", ui.screen());
    // A second Enter does not switch on what costs more.
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    assert!(ui.screen().contains("▌ 한도(달러):"), "{}", ui.screen());
    ui.key(KeyCode::Esc, NONE);

    // The mark stays on its switch while the choice above it comes and goes.
    ui.wait();
    ui.key(KeyCode::Down, NONE);
    let first = Command::Order(orders(&cost).remove(0));
    for cost in [none, cost.clone()] {
        ui.events([Event::Costs(cost)]);
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), std::slice::from_ref(&first));
    }
    let name = cost.groups()[0].switches[0].name.clone();
    let mut other = cost;
    other.fast = if other.fast.is_empty() {
        vec![Text::new("claude-opus-5-5")]
    } else {
        Vec::new()
    };
    let now = if other.fast.is_empty() {
        "꺼짐"
    } else {
        "켜짐"
    };
    ui.events([Event::Costs(other)]);
    let shown = format!("▌ {name}  {now}");
    assert!(ui.screen().contains(&shown), "{shown}:\n{}", ui.screen());
}

#[test]
fn cp26_typed_limit_is_lost_or_sent_without_being_an_amount() {
    const WRONG: &str = "5나 0.5처럼 달러로 적으세요";
    let mut ui = open(80, 24, fixtures::costs());
    ui.key(KeyCode::Enter, NONE);
    let (row, column) = ui.find("한도(달러):").unwrap();
    assert!(ui.rows()[row].starts_with('▌'), "{}", ui.screen());
    // The input method writes at the cursor.
    assert_eq!(ui.cursor(), (row, column + width("한도(달러): ")));
    let hints = ui.rows().pop().unwrap();
    assert_eq!(hints, "Enter 정하기  Esc 취소");

    for wrong in ["", "다섯"] {
        ui.write(wrong);
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), []);
        assert_eq!(ui.rows().pop().unwrap(), WRONG);
        let kept = format!("한도(달러): {wrong}");
        assert!(ui.screen().contains(kept.trim_end()), "{}", ui.screen());
    }
    ui.key(KeyCode::Backspace, NONE);
    ui.key(KeyCode::Backspace, NONE);
    ui.write("2.5");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), limit(Some(2_500_000)));
    assert!(ui.screen().contains("▌ 한도 정하기"), "{}", ui.screen());

    ui.key(KeyCode::Enter, NONE);
    ui.paste("$7\n");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), limit(Some(7_000_000)));

    // Esc leaves the input, and only the next one the page.
    ui.key(KeyCode::Enter, NONE);
    ui.write("3");
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.rows()[0].starts_with("비용 "), "{}", ui.screen());
    assert!(ui.screen().contains("▌ 한도 정하기"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert!(!ui.screen().contains("(달러): 3"), "{}", ui.screen());
    ui.key(KeyCode::Esc, NONE);
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.rows()[0].starts_with("PieCrust"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp26_damaged_record_hides_what_is_wrong_or_a_way_out() {
    let damaged = Cost {
        damaged: true,
        ..Cost::default()
    };
    let mut ui = open(80, 24, damaged.clone());
    let problem = damaged.problem().unwrap();
    assert!(said(&ui).contains(problem), "{}", ui.screen());
    assert!(ui.screen().contains("모릅니다"), "{}", ui.screen());
    assert!(ui.screen().contains("▌ 한도 정하기"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.screen().contains("▌ 한도(달러):"), "{}", ui.screen());
    ui.key(KeyCode::Esc, NONE);
    ui.key(KeyCode::Down, NONE);
    assert!(ui.screen().contains("▌ 한도 없이"), "{}", ui.screen());
    ui.wait();
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), limit(None));
}

#[test]
fn cp26_picked_line_or_text_beyond_it_cannot_be_seen_on_a_small_screen() {
    // What this one says is the longest.
    let cost = Cost {
        busy: true,
        ..fixtures::costs()
    };
    let switches = cost.groups().into_iter().flat_map(|group| group.switches);
    let mut names = vec!["한도 정하기".to_owned(), "한도 없이".to_owned()];
    names.extend(switches.map(|switch| switch.name));
    for (width, height) in [(80, 8), (40, 20), (40, 8)] {
        let mut ui = open(width, height, cost.clone());
        let picked = |ui: &Ui, name: &str| {
            let mark = format!("▌ {name}");
            assert!(ui.screen().contains(&mark), "{mark}:\n{}", ui.screen());
        };
        for name in &names {
            picked(&ui, name);
            ui.key(KeyCode::Down, NONE);
        }
        for _ in 0..30 {
            ui.key(KeyCode::Down, NONE);
        }
        assert!(said(&ui).contains("정하세요."), "{}", ui.screen());
        // Back up, the mark moves again with the first key.
        for name in names.iter().rev().skip(1) {
            ui.key(KeyCode::Up, NONE);
            picked(&ui, name);
        }
        for _ in 0..30 {
            ui.key(KeyCode::Up, NONE);
        }
        assert!(
            said(&ui).contains("지금 실행 중인 요청이"),
            "{}",
            ui.screen()
        );
        // Enter does nothing to a line that was scrolled away, and brings it back.
        if height == 8 {
            assert!(!ui.screen().contains('▌'), "{}", ui.screen());
            ui.key(KeyCode::Enter, NONE);
            picked(&ui, "한도 정하기");
        }
        ui.key(KeyCode::Enter, NONE);
        ui.write("12");
        picked(&ui, "한도(달러): 12");
        for (width, height) in [(1, 1), (10, 3), (width, height)] {
            ui.resize(width, height);
        }
        picked(&ui, "한도(달러): 12");
        assert_eq!(ui.sent(), []);
    }
}

#[test]
fn cp26_fast_mode_is_not_said_or_is_said_when_it_is_off() {
    let opus = Model {
        id: Text::new("claude-opus-5-5"),
        name: Text::new("Claude Opus 5.5"),
    };
    let uses = |model| {
        let effort = Effort::Medium;
        Event::Reported(Report::Uses { model, effort })
    };
    let mut events = fixtures::status();
    events.push(Event::Costs(fixtures::costs()));
    // The one in use is not fast.
    let ui = Ui::with(80, 24, session_after(events.clone()));
    assert!(!ui.screen().contains("빠른 모드"), "{}", ui.screen());

    events.push(uses(Some(opus)));
    let mut ui = Ui::with(80, 24, session_after(events));
    // The words of the row, with one space between them.
    let line = |ui: &Ui| {
        let (row, _) = ui.find("빠른 모드").unwrap();
        let words: Vec<String> = ui
            .rows()
            .swap_remove(row)
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        words.join(" ")
    };
    assert_eq!(line(&ui), "빠른 모드 /비용");
    ui.events([Event::Ordered(Order::Plan(true))]);
    assert_eq!(line(&ui), "빠른 모드 · 계획 모드 /할 일");

    ui.write("/모델");
    ui.key(KeyCode::Enter, NONE);
    let beside = "Claude Opus 5.5  쓰는 중  빠른 모드, 가격 2배";
    assert!(ui.screen().contains(beside), "{}", ui.screen());
    assert_eq!(ui.screen().matches("빠른 모드").count(), 1);
    ui.resize(40, 20);
    let (row, _) = ui.find("Claude Opus 5.5  쓰는 중").unwrap();
    assert_eq!(ui.rows()[row + 1].trim(), "빠른 모드, 가격 2배");

    let slow = Cost {
        fast: Vec::new(),
        ..fixtures::costs()
    };
    ui.app.update(Update::Event(Event::Costs(slow)));
    assert!(ui.app.needs_frame());
    ui.draw();
    assert!(!ui.screen().contains("빠른 모드"), "{}", ui.screen());
    ui.key(KeyCode::Esc, NONE);
    assert!(!ui.screen().contains("빠른 모드"), "{}", ui.screen());
    assert!(ui.screen().contains("계획 모드"), "{}", ui.screen());
}

#[test]
fn cp26_tui_switch_for_advice_says_no_price_or_sends_another_order() {
    const NAME: &str = "더 강한 모델에게 조언받기";
    let off = fixtures::costs();
    let on = Cost {
        advice: true,
        ..off.clone()
    };
    let at = orders(&off)
        .iter()
        .position(|order| *order == Order::Advice(true));
    let about = off.groups()[2].switches[0].about.clone();
    assert!(about.contains("Opus 5.5에게 약 $"), "{about}");
    let mut ui = open(100, 60, off);
    ui.wait();
    let shown = format!("{NAME} 꺼짐 {about}");
    assert!(said(&ui).contains(&shown), "{}", ui.screen());
    // Both choices about the limit stand above the switches.
    for _ in 0..at.unwrap() + 2 {
        ui.key(KeyCode::Down, NONE);
    }
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Order(Order::Advice(true))]);
    ui.events([Event::Costs(on)]);
    ui.wait();
    let shown = format!("{NAME} 켜짐");
    assert!(said(&ui).contains(&shown), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Order(Order::Advice(false))]);
}

#[test]
fn cp26_enter_from_before_the_panel_costs_more() {
    let cost = fixtures::costs();
    let mut ui = open(100, 60, cost.clone());
    ui.key(KeyCode::Down, NONE);
    ui.press_too_early(KeyCode::Enter);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), limit(None));
    // A second Enter does not undo the first: the switch does the opposite by now.
    ui.key(KeyCode::Down, NONE);
    let first = orders(&cost).remove(0);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Order(first.clone())]);
    let mut other = cost;
    let Order::Fast { model, on: true } = &first else {
        panic!("{first:?}");
    };
    other.fast.push(Text::new(model));
    let opposite = orders(&other).remove(0);
    assert_ne!(first, opposite);
    ui.events([Event::Costs(other)]);
    ui.press_too_early(KeyCode::Enter);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Order(opposite)]);
}

#[test]
fn issue_208_cost_same_batch_down_and_enter_sends_nothing() {
    use crossterm::event::{Event as Input, KeyEvent};

    let cost = fixtures::costs();
    let mut ui = open(100, 60, cost);
    ui.wait();
    ui.app.input(Input::Key(KeyEvent::new(KeyCode::Down, NONE)));
    ui.app
        .input(Input::Key(KeyEvent::new(KeyCode::Enter, NONE)));
    ui.draw();
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), limit(None));
}

#[test]
fn cp26_wait_for_money_is_hidden_or_cannot_be_stopped() {
    let waits = |busy| {
        Event::Costs(Cost {
            busy,
            ..fixtures::costs()
        })
    };
    for (width, height) in [(80, 24), (60, 12)] {
        let mut ui = Ui::after(width, height, [Event::RunStarted, waits(true)]);
        let screen = ui.screen();
        // What it waits for is there on a narrow screen too.
        let words = "다른 요청이 남은 금액을 잡고 있어";
        assert!(screen.contains(words), "{screen}");
        assert!(screen.contains("Esc 중단"), "{screen}");
        ui.events([waits(false)]);
        assert!(!ui.screen().contains("다른 요청"), "{}", ui.screen());
        ui.events([waits(true)]);
        ui.key(KeyCode::Esc, NONE);
        assert!(matches!(ui.sent()[..], [Command::Abort(_)]));
    }

    // It comes before all else that the line says, which a narrow screen cuts.
    let parts = [("하나", "첫째"), ("둘", "둘째")].map(|(a, b)| (a.to_owned(), b.to_owned()));
    let mut events = fixtures::dividing(&parts);
    let model = Model {
        id: Text::new("claude-opus-5-5"),
        name: Text::new("Claude Opus 5.5"),
    };
    let effort = Effort::Medium;
    let model = Some(model);
    events.push(Event::Reported(Report::Uses { model, effort }));
    events.extend([Event::RunStarted, waits(false)]);
    let mut ui = Ui::after(60, 24, events);
    assert!(
        ui.screen().contains("빠른 모드 · 에이전트가"),
        "{}",
        ui.screen()
    );
    ui.events([waits(true)]);
    let (row, _) = ui.find("다른 요청이 남은 금액을 잡고 있어").unwrap();
    let line = ui.rows().swap_remove(row);
    assert!(
        line.contains("/비용") && !line.contains("/나누기"),
        "{line}"
    );
}
