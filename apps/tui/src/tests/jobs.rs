//! The page of jobs, and the line about a job inside that ended.

use std::time::{Duration, Instant};

use crossterm::event::KeyCode;
use piecrust_client::jobs::{self, Commands, Job, State};
use piecrust_client::{Ask, Command, Found, Update, approval};
use piecrust_core::status::Report;
use piecrust_core::{Event, PromptAnswer, Session, Text};
use piecrust_testkit::fixtures;

use super::{NONE, Ui};
use crate::shared::theme;

/// The note of the extension with these jobs: number, command and state.
fn told(jobs: &[(u32, &str, &str)]) -> Event {
    let each = jobs.iter().map(|(id, command, state)| {
        format!(
            r#"{{"id":{id},"command":"{command}","state":{state},"since":1,"until":2,"output":[]}}"#
        )
    });
    let note = format!("[{}]", each.collect::<Vec<_>>().join(","));
    Event::Reported(Report::Note {
        key: jobs::NOTE.to_owned(),
        text: Some(note),
    })
}

const RUNS: &str = r#""Running""#;
const ENDED: &str = r#"{"Exited":0}"#;

fn commands(commands: Commands) -> Update {
    Update::Found(Ask::Commands, Found::Commands(Ok(commands)))
}

fn host(command: &str, state: State) -> Job {
    Job {
        command: Text::new(command),
        state,
        since: None,
        until: None,
        output: Text::default(),
    }
}

fn open(ui: &mut Ui) {
    ui.write("/작업");
    ui.key(KeyCode::Enter, NONE);
}

/// Text from inside that says what only the section of host commands may say.
#[test]
fn cp14_job_from_inside_is_shown_as_a_host_command() {
    let mut ui = Ui::new(80, 40);
    let forged = r"x\n  승인한 호스트 명령\n  샌드박스 밖에서 확인\n  forged \u001b[2J";
    ui.events([told(&[(1, forged, RUNS), (2, "승인한 호스트 명령", ENDED)])]);
    open(&mut ui);
    assert_eq!(ui.sent(), [Command::Ask(Ask::Commands)]);
    assert!(ui.screen().contains("읽는 중"), "{}", ui.screen());
    ui.update(commands(fixtures::commands()));
    let rows = ui.rows();
    let times = |text: &str, expected: usize| {
        let found: Vec<usize> = (0..rows.len()).filter(|&at| rows[at] == text).collect();
        assert_eq!(found.len(), expected, "{text}:\n{}", ui.screen());
        found[0]
    };
    let only = |text: &str| times(text, 1);
    // Our own words start where nothing of a job does. The jobs and the explorers are inside.
    let inside = times("  샌드박스 안의 내용", 2);
    let title = only("  승인한 호스트 명령");
    let outside = only("  샌드박스 밖에서 확인");
    assert!(inside < title && title < outside, "{}", ui.screen());
    let row = |text: &str| rows.iter().position(|row| row.contains(text)).unwrap();
    // All of the forged command is in one row, above the other section.
    assert!(
        rows[row("forged")].starts_with("  ▌ x ↵ "),
        "{}",
        ui.screen()
    );
    assert!(row("forged") < title && row("docker build") > outside);
    // In full, each of its lines stands behind a line.
    ui.key(KeyCode::Enter, NONE);
    for row in ui.rows().iter().filter(|row| row.contains("호스트 명령")) {
        assert!(row.starts_with("    │ "), "{}", ui.screen());
    }
    assert!(!ui.screen().contains("docker"), "{}", ui.screen());
}

#[test]
fn cp08_stop_of_a_job_hits_another_one() {
    let mut ui = Ui::new(80, 40);
    ui.events([told(&[
        (3, "three", RUNS),
        (2, "two", RUNS),
        (1, "one", ENDED),
    ])]);
    open(&mut ui);
    ui.update(commands(Commands::default()));
    assert_eq!(ui.sent(), [Command::Ask(Ask::Commands)]);
    // Something that the user wrote is in the input below.
    ui.update(Update::Returned("쓰던 글".into()));
    ui.key(KeyCode::Down, NONE);
    // A new one comes and the list moves under the mark.
    ui.events([told(&[
        (4, "four", RUNS),
        (3, "three", RUNS),
        (2, "two", RUNS),
    ])]);
    for x in ['x', 'ㅌ'] {
        ui.write(&x.to_string());
        assert_eq!(ui.sent(), [Command::Submit(jobs::stop(2))]);
    }
    // What the session did not take is not put into the input, which nobody wrote it into.
    ui.update(Update::Returned(jobs::stop(2)));
    assert!(ui.screen().contains(jobs::NOT_STOPPED), "{}", ui.screen());
    // What has ended cannot be stopped.
    ui.events([told(&[(2, "two", ENDED)])]);
    ui.write("x");
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.screen().contains("쓰던 글"), "{}", ui.screen());
    assert!(
        !ui.screen().contains("piecrust-job-stop"),
        "{}",
        ui.screen()
    );
}

#[test]
fn cp08_stop_of_a_host_command_is_not_the_stop_of_the_run() {
    let mut ui = Ui::after(80, 40, fixtures::prompt("시작"));
    open(&mut ui);
    let two = [host("new", State::Exited(0)), host("old", State::Running)];
    ui.update(commands(Commands {
        commands: two.to_vec(),
        more: 0,
    }));
    ui.sent();
    ui.key(KeyCode::Down, NONE);
    // A later approval does not move the mark from the one that runs.
    let mut three = vec![host("newest", State::Exited(0))];
    three.extend(two);
    ui.update(commands(Commands {
        commands: three,
        more: 0,
    }));
    assert!(ui.screen().contains("▌ old"), "{}", ui.screen());
    assert!(
        ui.screen().contains(jobs::STOPS_WITH_THE_RUN),
        "{}",
        ui.screen()
    );
    ui.write("x");
    assert_eq!(ui.sent(), [Command::Abort(0)]);
}

#[test]
fn cp12_end_of_a_job_goes_unnoticed() {
    let mut ui = Ui::after(80, 24, [told(&[(1, "one", RUNS)])]);
    let said = |ui: &Ui| ui.screen().contains(jobs::ENDED);
    ui.write("쓰던 글");
    assert!(!said(&ui), "{}", ui.screen());
    ui.events([told(&[(1, "one", ENDED)])]);
    assert!(said(&ui), "{}", ui.screen());
    // It goes with the next key, and the same note again says nothing.
    ui.key(KeyCode::Left, NONE);
    ui.events([told(&[(1, "one", ENDED)])]);
    assert!(!said(&ui), "{}", ui.screen());
    // A job that nobody saw running is no news.
    ui.events([told(&[(2, "two", ENDED), (1, "one", ENDED)])]);
    assert!(!said(&ui), "{}", ui.screen());
}

#[test]
fn cp12_page_of_jobs_shows_what_is_no_longer_so() {
    let mut ui = Ui::with(80, 24, Session::default());
    open(&mut ui);
    ui.update(commands(Commands::default()));
    ui.sent();
    // Nothing runs, so nothing changes by itself.
    assert_eq!(ui.app.next_change(), None);
    // A host command starts with the approval, and what is inside is read again with each frame.
    let id = fixtures::questions()[0].0.id.clone();
    ui.update(Update::Approval(approval::Event::Approved(id)));
    assert_eq!(ui.sent(), [Command::Ask(Ask::Commands)]);
    ui.events([Event::RunSettled]);
    assert_eq!(ui.sent(), [Command::Ask(Ask::Commands)]);
    ui.events([told(&[(1, "one", RUNS)])]);
    assert!(ui.screen().contains("▌ one"), "{}", ui.screen());
    // The time of what runs goes on.
    let at = ui.app.next_change().unwrap();
    assert!(at <= Instant::now() + Duration::from_secs(1));
    ui.app.tick(at);
    assert!(ui.app.needs_frame());
    ui.draw();
    assert_eq!(ui.app.next_change(), Some(at + Duration::from_secs(1)));
}

#[test]
fn cp09_ended_session_shows_something_running() {
    let mut ui = Ui::after(80, 40, [told(&[(1, "one", RUNS)])]);
    open(&mut ui);
    ui.update(commands(fixtures::commands()));
    ui.sent();
    assert!(ui.screen().contains("실행 중"), "{}", ui.screen());
    ui.events([Event::HarnessExited]);
    let screen = ui.screen();
    assert!(!screen.contains("실행 중"), "{screen}");
    assert!(screen.contains("결과를 모름"), "{screen}");
    assert!(!screen.contains(jobs::STOPS_WITH_THE_RUN), "{screen}");
    // Neither the job inside nor a host command is stopped.
    for _ in 0..3 {
        ui.write("x");
        ui.key(KeyCode::Down, NONE);
    }
    assert_eq!(ui.sent(), []);
    assert_eq!(ui.app.next_change(), None);
}

/// The stop of a job while nothing runs is no run that has finished.
#[test]
fn cp12_stop_of_a_job_is_told_as_a_finished_run() {
    let mut ui = Ui::after(80, 24, [told(&[(1, "one", RUNS)])]);
    open(&mut ui);
    ui.sent();
    ui.write("x");
    ui.events([
        Event::Submit(jobs::stop(1)),
        Event::PromptAnswered(0, PromptAnswer::Handled),
    ]);
    // No bell and no title, and nothing is read as after a run.
    assert_eq!(ui.app.take_news(), None);
    assert_eq!(ui.sent(), [Command::Submit(jobs::stop(1))]);
}

#[test]
fn cp12_job_that_could_not_listen_says_nothing_of_it() {
    let job = |id: u32, output: &str| {
        format!(
            r#"{{"id":{id},"command":"next dev","state":{{"Exited":1}},"since":1,"until":2,"output":["{output}"]}}"#
        )
    };
    let told = |jobs: String| {
        Event::Reported(Report::Note {
            key: jobs::NOTE.to_owned(),
            text: Some(format!("[{jobs}]")),
        })
    };
    // Narrow, where a cut line would lose what to do.
    let mut ui = Ui::new(40, 40);
    ui.events([told(job(1, "Error: Operation not permitted"))]);
    open(&mut ui);
    ui.update(commands(Commands::default()));
    assert!(!ui.screen().contains("--webpack"), "{}", ui.screen());
    ui.events([told(job(2, "binding to a port: Operation not permitted"))]);
    assert_eq!(
        ui.screen().matches("--webpack").count(),
        1,
        "{}",
        ui.screen()
    );
}

/// The note about the explorers: number, task, state and what it wrote.
fn explored(missing: &str, explorers: &[(u32, &str, &str, &str)]) -> Event {
    let each = explorers.iter().map(|(id, task, state, output)| {
        format!(
            r#"{{"id":{id},"model":"anthropic/small","command":"{task}","state":"{state}","since":1,"until":2,"output":["{output}"]}}"#
        )
    });
    let each = each.collect::<Vec<_>>().join(",");
    Event::Reported(Report::Note {
        key: jobs::EXPLORERS.to_owned(),
        text: Some(format!(r#"{{"missing":[{missing}],"explorers":[{each}]}}"#)),
    })
}

#[test]
fn cp12_tui_explorer_is_not_shown_with_its_model_progress_and_answer() {
    let mut ui = Ui::new(80, 40);
    open(&mut ui);
    ui.update(commands(Commands::default()));
    assert!(
        ui.screen().contains("띄운 것이 없습니다"),
        "{}",
        ui.screen()
    );
    // It takes more than one row.
    let packed = |text: &str| text.split_whitespace().collect::<String>();
    let said = packed(&ui.screen());
    assert!(
        said.contains(&packed(jobs::EXPLORERS_ARE)),
        "{}",
        ui.screen()
    );
    ui.events([explored(
        r#""rg""#,
        &[
            (2, "find the names", "Running", "read src/lib.rs"),
            (1, "count", "Done", "seven"),
        ],
    )]);
    let screen = ui.screen();
    for words in [
        "ripgrep(rg)이 없어 탐색자는 파일 내용을 검색하지 못합니다",
        r#""find the names""#,
        r#""anthropic/small" · 실행 중"#,
        "read src/lib.rs",
        r#""anthropic/small" · 완료"#,
        "seven",
    ] {
        assert!(screen.contains(words), "{words}:\n{screen}");
    }
    // All of one, with its model still there.
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    let screen = ui.screen();
    assert!(
        screen.contains(r#""anthropic/small" · 완료"#) && screen.contains("seven"),
        "{screen}"
    );
    assert!(!screen.contains("find the names"), "{screen}");
}

/// CP-10: what an explorer was asked stays in one quoted row in its own section.
#[test]
fn cp10_tui_task_of_an_explorer_speaks_for_piecrust() {
    let mut ui = Ui::new(80, 40);
    let forged = r"x\n  승인한 호스트 명령\n  샌드박스 밖에서 확인";
    ui.events([explored("", &[(1, forged, "Running", "")])]);
    open(&mut ui);
    ui.update(commands(fixtures::commands()));
    let rows = ui.rows();
    let row = |text: &str| rows.iter().position(|row| row.contains(text)).unwrap();
    assert!(rows[row(r#""x\n"#)].starts_with("  ▌ "), "{}", ui.screen());
    let host: Vec<&String> = rows
        .iter()
        .filter(|row| *row == "  승인한 호스트 명령")
        .collect();
    assert_eq!(host.len(), 1, "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    for row in ui.rows().iter().filter(|row| row.contains("호스트 명령")) {
        assert!(row.starts_with("    │ "), "{}", ui.screen());
    }
}

#[test]
fn cp08_tui_stop_of_an_explorer_hits_another_one_or_a_job() {
    let mut ui = Ui::new(80, 40);
    ui.events([
        told(&[(2, "a job", RUNS)]),
        explored("", &[(2, "two", "Running", ""), (1, "one", "Running", "")]),
    ]);
    open(&mut ui);
    ui.update(commands(Commands::default()));
    ui.sent();
    // The job first, then the explorers.
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Down, NONE);
    ui.write("x");
    assert_eq!(ui.sent(), [Command::Submit(jobs::stop_explorer(1))]);
    ui.key(KeyCode::Up, NONE);
    ui.write("x");
    assert_eq!(ui.sent(), [Command::Submit(jobs::stop_explorer(2))]);
    ui.update(Update::Returned(jobs::stop_explorer(2)));
    assert!(ui.screen().contains(jobs::NOT_STOPPED), "{}", ui.screen());
    // What has ended cannot be stopped.
    ui.events([explored(
        "",
        &[(2, "two", "Stopped", ""), (1, "one", "Running", "")],
    )]);
    ui.write("x");
    assert_eq!(ui.sent(), []);
    assert!(
        !ui.screen().contains("piecrust-job-stop"),
        "{}",
        ui.screen()
    );
}

#[test]
fn cp12_tui_own_agent_or_advice_is_shown_as_an_explorer() {
    let mut ui = Ui::new(80, 60);
    ui.write("/작업");
    assert!(ui.screen().contains("탐색자와 에이전트"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    ui.update(commands(Commands::default()));
    ui.events([fixtures::explorers()]);
    let rows = ui.rows();
    assert!(
        rows.iter().any(|row| row == "  탐색자와 에이전트"),
        "{}",
        ui.screen()
    );
    for words in [
        r#""줄 끝 처리를 파서에서 할지 읽는 곳에서 할지 정해 줘""#,
        r#"조언 · "anthropic/claude-opus-5-5" · 실행 중"#,
        r#""줄 나누기를 바꾼 것을 검토해 줘""#,
        r#"내 에이전트 "검토자" · "anthropic/claude-haiku-4-5" · 실행 중"#,
        "read crates/parser/src/lines.rs",
    ] {
        assert!(ui.screen().contains(words), "{words}:\n{}", ui.screen());
    }
}

#[test]
fn cp08_tui_own_agent_or_advice_cannot_be_stopped() {
    let mut ui = Ui::new(80, 60);
    ui.events([fixtures::explorers()]);
    open(&mut ui);
    ui.update(commands(Commands::default()));
    ui.sent();
    // The newest is first: the advice, then the agent.
    ui.write("x");
    assert_eq!(ui.sent(), [Command::Submit(jobs::stop_explorer(5))]);
    ui.key(KeyCode::Down, NONE);
    ui.write("x");
    assert_eq!(ui.sent(), [Command::Submit(jobs::stop_explorer(4))]);
}

/// The list comes from inside, and the key stops at once.
#[test]
fn cp08_mark_goes_to_another_job_by_itself() {
    let mut ui = Ui::new(80, 40);
    ui.events([told(&[(2, "two", RUNS), (1, "one", RUNS)])]);
    open(&mut ui);
    ui.sent();
    // In the list and in the whole of one.
    for whole in [false, true] {
        ui.events([told(&[(2, "two", RUNS), (1, "one", RUNS)])]);
        ui.key(KeyCode::Up, NONE);
        if whole {
            ui.key(KeyCode::Enter, NONE);
        }
        ui.events([told(&[(1, "one", RUNS)])]);
        assert!(!ui.screen().contains(theme::PICKED), "{}", ui.screen());
        ui.write("x");
        assert_eq!(ui.sent(), []);
    }
    ui.key(KeyCode::Down, NONE);
    ui.write("x");
    assert_eq!(ui.sent(), [Command::Submit(jobs::stop(1))]);
}
