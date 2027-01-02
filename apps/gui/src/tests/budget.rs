use piecrust_core::status::Report;
use piecrust_core::step;
use piecrust_testkit::report_times;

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

/// A session with this many turns, a question, a tool call and an answer each, and an open answer
/// of this many bytes at its end.
fn streaming(turns: usize, open: usize) -> Session {
    let mut session = Session::default();
    let mut events = fixtures::long_session(turns);
    events.extend(fixtures::stream_without_breaks(1));
    let line = "문단의 한 줄과 `code`가 있습니다. Some words in English as well.\n\n";
    events.push(Event::BlockGrew {
        block: 0,
        text: line.repeat(open / line.len()),
    });
    for event in events {
        step(&mut session, event);
    }
    session
}

/// From an update to the end of its frame, without the GPU. The window has the usual size.
#[test]
fn budget_report_gui_frames() {
    for (turns, open) in [(33, 0), (333, 0), (3333, 0), (33, 20_000), (33, 200_000)] {
        let what = format!("GUI, {} items, open answer of {open} bytes", turns * 3);
        let mut ui = Ui::begin(USUAL, false, Some(Open::Existing(id(9))));
        let held = CountingAllocator::live();
        let whole = attached(9, "~/work", streaming(turns, open));
        let of_session = CountingAllocator::live() - held;
        ui.updates.try_send(Some(whole)).unwrap();
        let begun = Instant::now();
        ui.window.frame(FRAME);
        report_times(&format!("{what}: first frame"), vec![begun.elapsed()]);
        ui.settle();
        let of_ui = CountingAllocator::live() - held - of_session;
        println!("measure: {what}: heap {of_session} bytes of the session, {of_ui} of the window");

        let calls = CountingAllocator::calls();
        let pieces = (0..200).map(|piece| {
            let grew = Event::BlockGrew {
                block: 0,
                text: format!("조각{piece} "),
            };
            let begun = Instant::now();
            ui.updates.try_send(Some(Update::Event(grew))).unwrap();
            ui.window.frame(FRAME);
            begun.elapsed()
        });
        report_times(&format!("{what}: piece to frame"), pieces.collect());
        let calls = (CountingAllocator::calls() - calls) / 200;
        println!("measure: {what}: {calls} allocations for a piece");

        let still = (0..200).map(|_| {
            let begun = Instant::now();
            ui.window.frame(FRAME);
            begun.elapsed()
        });
        report_times(&format!("{what}: frame without a change"), still.collect());
        let keys = (0..100).map(|_| {
            let begun = Instant::now();
            ui.window.ime(Ime::Commit("a".into()));
            ui.window.frame(FRAME);
            begun.elapsed()
        });
        report_times(&format!("{what}: key to frame"), keys.collect());
        let scrolled = (0..300).map(|_| {
            let begun = Instant::now();
            let core = ui.window.core_mut();
            core.wheel(USUAL.0 * 0.6, USUAL.1 / 3.0, 120.0);
            ui.window.frame(FRAME);
            begun.elapsed()
        });
        report_times(
            &format!("{what}: frame while scrolling"),
            scrolled.collect(),
        );
    }
}

/// The second is the longest that a session sends.
#[test]
fn budget_report_gui_long_diff() {
    for bytes in [100_000, 1 << 20] {
        let what = format!("GUI, diff of {bytes} bytes");
        let mut ui = Ui::new(WIDE);
        ui.click("button", "바뀐 내용");
        let changes = fixtures::changes(&fixtures::long_diff(bytes));
        let found = Update::Found(Ask::Changes, Found::Changes(Ok(changes)));
        let begun = Instant::now();
        ui.updates.try_send(Some(found)).unwrap();
        ui.window.frame(FRAME);
        report_times(&format!("{what}: first frame"), vec![begun.elapsed()]);
        ui.settle();
        let scrolled = (0..300).map(|_| {
            let begun = Instant::now();
            let core = ui.window.core_mut();
            core.wheel(WIDE.0 * 0.8, WIDE.1 / 2.0, -120.0);
            ui.window.frame(FRAME);
            begun.elapsed()
        });
        report_times(
            &format!("{what}: frame while scrolling"),
            scrolled.collect(),
        );
    }
}
