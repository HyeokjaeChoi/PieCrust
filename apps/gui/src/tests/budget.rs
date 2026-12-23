use super::*;

#[test]
fn budget_gui_idle_window_draws_frames() {
    let mut ui = Ui::after(USUAL, fixtures::short_session());
    ui.open_all();
    for _ in 0..600 {
        ui.window.frame(FRAME);
    }
    assert!(!ui.window.animating());
    assert_eq!(ui.window.next_wake(), None);
}

#[test]
fn budget_gui_working_window_draws_more_than_once_a_second() {
    let mut ui = Ui::after(USUAL, fixtures::stream_without_breaks(3));
    assert!(!ui.window.animating());
    let next = ui.window.next_wake().unwrap();
    ui.window.frame(next.as_secs_f64() + 0.001);
    let next = ui.window.next_wake().unwrap();
    assert!(next > Duration::from_millis(900), "{next:?}");
}

/// Allocations stand for work: they do not depend on the machine.
#[test]
fn budget_gui_piece_of_text_costs_more_in_a_longer_conversation() {
    let cost = |turns| {
        let mut ui = Ui::after(USUAL, fixtures::long_session(turns));
        ui.events(fixtures::stream_without_breaks(200));
        let before = CountingAllocator::calls();
        for piece in 0..50 {
            let grew = Event::BlockGrew {
                block: 0,
                text: format!("더{piece} "),
            };
            ui.updates.try_send(Some(Update::Event(grew))).unwrap();
            ui.window.frame(FRAME);
        }
        CountingAllocator::calls() - before
    };
    let (short, long) = (cost(20), cost(200));
    println!("{short} {long}");
    assert!(
        long < short + short / 5,
        "{short} in 20 turns, {long} in 200"
    );
}
