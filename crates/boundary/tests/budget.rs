//! What the list and the search of sessions do with hundreds of them (plan, 7.4).
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "clippy exempts test functions, but not the helpers they share"
)]

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use piecrust_boundary::{index, kept};
use piecrust_core::{Session, step};
use piecrust_protocol::{Places, SessionId};
use piecrust_testkit::{at_full_speed, fixtures, report_times};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("pc-budget-{name}-{}", std::process::id()));
        drop(fs::remove_dir_all(&home));
        fs::create_dir(&home).unwrap();
        Self(home)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn session(turns: usize) -> Session {
    let mut session = Session::default();
    for event in fixtures::long_session(turns) {
        step(&mut session, event);
    }
    session
}

#[test]
fn budget_report_list_and_search_of_sessions() {
    let home = Home::new("search");
    let places = Places::new(&home.0);
    let view = session(300);
    let bytes = serde_json::to_vec(&view).unwrap().len();
    for number in 0..at_full_speed(2000) as u64 {
        let held = index::hold(&places, &SessionId::new(number)).unwrap();
        let held = held.unwrap();
        let about = index::About {
            workspace: "/work/project".into(),
            first_prompt: format!("질문 {number}"),
            last_used: number,
            directory: None,
            choice: piecrust_boundary::Choice::default(),
            approvals: 0,
            from: None,
            apart: None,
            part: None,
        };
        held.write_about(&about).unwrap();
        held.write_view(&view).unwrap();
        if [400, 2000]
            .map(at_full_speed)
            .contains(&(number as usize + 1))
        {
            list_and_search(&places, number as usize + 1, bytes);
        }
    }
}

fn list_and_search(places: &Places, sessions: usize, bytes: usize) {
    let what = format!("{sessions} sessions of {bytes} bytes");
    let timed = |work: &dyn Fn()| -> Vec<Duration> {
        let once = |_| {
            let begun = Instant::now();
            work();
            begun.elapsed()
        };
        (0..9).map(once).collect()
    };
    let list = timed(&|| assert_eq!(index::list(places).unwrap().len(), sessions));
    report_times(&format!("list of {what}"), list);
    for (name, words, hits) in [
        ("Hangul that is nowhere", "없는낱말", 0),
        ("English that is nowhere", "nowhere", 0),
        ("words in every session", "답 299.11", sessions.min(200)),
        ("English in every session", "english", sessions.min(200)),
    ] {
        let search = timed(&|| {
            let until = Instant::now() + Duration::from_secs(60);
            let (found, _) = kept::search(places, words, until).unwrap();
            assert_eq!(found.len(), hits, "{words}");
        });
        report_times(&format!("search for {name} in {what}"), search);
    }
}

#[test]
fn budget_report_view_is_written() {
    let home = Home::new("view");
    let held = index::hold(&Places::new(&home.0), &SessionId::new(1));
    let held = held.unwrap().unwrap();
    for turns in [33, 333, 3333] {
        let view = session(turns);
        let once = |_| {
            let begun = Instant::now();
            held.write_view(&view).unwrap();
            begun.elapsed()
        };
        let bytes = serde_json::to_vec(&view).unwrap().len();
        let name = format!("view of {} items, {bytes} bytes, written", 3 * turns);
        report_times(&name, (0..20).map(once).collect());
    }
}
