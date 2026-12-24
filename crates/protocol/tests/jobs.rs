//! The jobs inside, as the panel reads them from a note that anybody inside can write.

use piecrust_core::status::Report;
use piecrust_core::{Event, Session, Source, Sourced, Text, step};
use piecrust_protocol::jobs::{Commands, Inside, Job, NOTE, State, stop, stops};

/// What `packages/pi-extension` writes. Its test compares it with the same file.
const WRITTEN: &str = include_str!("fixtures/jobs_note.json");

fn read(note: &str) -> Result<Inside, &'static str> {
    Inside::read(&told(note))
}

fn told(note: &str) -> Session {
    let mut session = Session::default();
    let report = Report::Note {
        key: NOTE.to_owned(),
        text: Some(note.to_owned()),
    };
    step(&mut session, Event::Reported(report));
    session
}

fn job(command: &str, state: State, since: u64, until: Option<u64>, output: &str) -> Job {
    Job {
        command: Text::new(command),
        state,
        since: Some(since),
        until,
        output: Text::new(output),
    }
}

#[test]
fn cp09_job_is_shown_with_another_state_than_the_extension_wrote() {
    let expected = vec![
        (6, job("npm run watch", State::Running, 5, None, "up")),
        (5, job("x", State::Unknown, 5, Some(5), "")),
        (4, job("x", State::NotStarted, 5, Some(5), "")),
        (3, job("x", State::Stopped, 5, Some(5), "")),
        (2, job("a\nb", State::Killed(9), 5, Some(5), "")),
        (
            1,
            job("npm test", State::Exited(1), 5, Some(70), "a\nred\n99%"),
        ),
    ];
    let inside = read(WRITTEN).unwrap();
    assert_eq!(inside.0, expected);
    assert_eq!(inside.running(), 1);
    assert_eq!(Inside::read(&Session::default()).unwrap().0, []);
    assert_eq!(read("[]").unwrap().0, []);
}

/// CP-14: what is inside says nothing about a host command, whatever it writes.
#[test]
fn cp14_note_from_inside_speaks_for_a_host_command_or_draws_over_the_screen() {
    let sources = [Inside::SOURCE, Commands::SOURCE];
    assert_eq!(sources, [Source::Inside, Source::Outside]);
    // JSON hides from the note what it spells.
    let forged = r#"[{"id":1,"command":"x\u001b[2J\u202e","state":"Running","since":9,"until":null,"output":["\u001b]0;t\u0007"]}]"#;
    let inside = read(forged).unwrap();
    let [(1, shown)] = &inside.0[..] else {
        panic!("{inside:?}");
    };
    assert_eq!(shown.command.as_str(), "x␛[2J\u{fffd}");
    assert_eq!(shown.output.as_str(), "␛]0;t␇");
    // It began in the future, if one believes it.
    assert_eq!(shown.standing(5), "실행 중 · 0초");
    for unreadable in [
        "",
        "null",
        "{}",
        "[{}]",
        r#"[{"id":1,"command":"x","state":"Approved","since":9,"until":null,"output":[]}]"#,
        r#"[{"id":1,"command":"x","state":"Running","since":9,"until":null,"output":[],"host":1}]"#,
        // Cut on its way.
        WRITTEN.get(..400).unwrap(),
    ] {
        assert!(read(unreadable).is_err(), "{unreadable}");
    }
}

#[test]
fn cp09_end_of_a_job_is_missed_or_told_twice() {
    let inside = |states: &[(u32, State)]| {
        let each = states.iter();
        Inside(
            each.map(|(id, state)| (*id, job("x", *state, 1, None, "")))
                .collect(),
        )
    };
    let runs = inside(&[(2, State::Running), (1, State::Running)]);
    let one = inside(&[(2, State::Running), (1, State::Exited(0))]);
    assert!(one.ended_since(&runs));
    assert!(!one.ended_since(&one));
    assert!(!runs.ended_since(&Inside::default()));
    // One that nobody saw run.
    assert!(!inside(&[(3, State::Stopped)]).ended_since(&runs));
}

/// Each line is one that a user acts on, so no two read alike.
#[test]
fn cp03_end_of_a_command_reads_like_another_one() {
    let until = Some(3_725);
    let standing = |state| job("x", state, 0, until, "").standing(9_000);
    for (state, expected, failed) in [
        (State::Running, "실행 중 · 2시간 30분", false),
        (State::Exited(0), "끝남 · 종료 코드 0 · 1시간 2분", false),
        (State::Exited(3), "실패 · 종료 코드 3 · 1시간 2분", true),
        (State::Killed(9), "강제로 끝남 · signal 9 · 1시간 2분", true),
        (State::Stopped, "멈춤 · 1시간 2분", false),
        (State::NotStarted, "시작하지 못함 · 1시간 2분", true),
        (State::Failed, "실패 · 1시간 2분", true),
        (State::Unknown, "결과를 모름 · 1시간 2분", false),
    ] {
        assert_eq!(standing(state), expected);
        let one = job("x", state, 0, until, "");
        assert_eq!(
            (one.failed(), one.runs()),
            (failed, state == State::Running)
        );
    }
    let mut earlier = job("x", State::Failed, 0, None, "");
    earlier.since = None;
    assert_eq!(earlier.standing(9), "실패");
    let took = |seconds: u64| job("x", State::Stopped, 1, Some(1 + seconds), "").standing(0);
    assert_eq!(took(59), "멈춤 · 59초");
    assert_eq!(took(60), "멈춤 · 1분 0초");
    assert_eq!(took(3_599), "멈춤 · 59분 59초");
    let commands = Commands {
        commands: vec![
            job("x", State::Running, 0, None, ""),
            job("x", State::Unknown, 0, None, ""),
        ],
        more: 0,
    };
    assert_eq!(commands.running(), 1);
}

#[test]
fn cp09_job_of_an_ended_session_is_still_running() {
    let mut session = told(WRITTEN);
    step(&mut session, Event::HarnessExited);
    let inside = Inside::read(&session).unwrap();
    assert_eq!(inside.running(), 0);
    let [(6, watch), rest @ ..] = &inside.0[..] else {
        panic!("{inside:?}");
    };
    assert_eq!((watch.state, watch.since), (State::Stopped, None));
    assert_eq!(watch.standing(9), "멈춤");
    // What had ended before stays as it was.
    assert_eq!(rest, &read(WRITTEN).unwrap().0[1..]);

    let commands = Commands {
        commands: vec![
            job("x", State::Running, 5, None, ""),
            job("x", State::Exited(0), 5, Some(9), ""),
        ],
        more: 2,
    };
    assert_eq!(*commands.now(&Session::default()), commands);
    let now = commands.now(&session);
    assert_eq!((now.running(), now.more), (0, 2));
    assert_eq!(now.commands[0].standing(9), "결과를 모름");
    assert_eq!(now.commands[1], commands.commands[1]);
}

/// What is taken for a stop is not put back into the input.
#[test]
fn cp08_words_of_the_user_are_taken_for_the_stop_of_a_job() {
    assert!(stops(&stop(0)) && stops(&stop(u32::MAX)));
    for words in [
        "",
        "1",
        "/piecrust-job-stop",
        "/piecrust-job-stop 01",
        "/piecrust-job-stop +1",
        "/piecrust-job-stop -1",
        "/piecrust-job-stop 1 ",
        "/piecrust-job-stop  1",
        "please /piecrust-job-stop 1",
    ] {
        assert!(!stops(words), "{words:?}");
    }
}
