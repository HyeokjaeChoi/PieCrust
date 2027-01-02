use piecrust_core::status::Report;

use super::*;

#[test]
fn budget_gui_idle_window_draws_frames() {
    let rests = |ui: &mut Ui, after: &str| {
        for _ in 0..600 {
            ui.window.frame(FRAME);
        }
        assert!(!ui.window.animating(), "{after}");
        assert_eq!(ui.window.next_wake(), None, "{after}");
    };
    let mut ui = Ui::after(USUAL, fixtures::planning_session());
    ui.open_all();
    rests(&mut ui, "the pages are open");

    ui.open_panel("할 일");
    rests(&mut ui, "a panel opened by the pointer");
    ui.events([Event::Reported(Report::Note {
        key: "todo".into(),
        text: Some("x 실패하는 테스트 확인\nx 줄 나누기 고치기\n> 테스트 다시 돌리기".into()),
    })]);
    rests(&mut ui, "a step is done");
    ui.events([fixtures::jobs()]);
    rests(&mut ui, "the sign of the jobs changed");

    ui.click("button", "브랜치");
    ui.update(motion::one_kept());
    ui.click("button", "가져오는 방법: 다른 방법을 시험한다");
    ui.click("button", "살펴보는 명령 복사");
    assert!(ui.window.next_wake().is_some());
    ui.window.frame(2.0);
    rests(&mut ui, "what was copied is said no more");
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
