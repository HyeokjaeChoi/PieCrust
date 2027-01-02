use piecrust_client::approval::{Ending, Event as Decision};
use piecrust_client::jobs::{self, Commands, Inside};
use piecrust_core::Sourced;
use piecrust_core::status::Report;

use super::*;

/// What the extension, or anything else inside, says about the jobs.
fn told(jobs: &[(u32, &str, &str)]) -> Event {
    let one = |(id, command, state): &(u32, &str, &str)| {
        format!(
            r#"{{"id":{id},"command":"{command}","state":{state},"since":0,"until":1,"output":[]}}"#
        )
    };
    let note: Vec<String> = jobs.iter().map(one).collect();
    Event::Reported(Report::Note {
        key: jobs::NOTE.into(),
        text: Some(format!("[{}]", note.join(","))),
    })
}

const RUNS: &str = r#""Running""#;
const OVER: &str = r#"{"Exited":0}"#;

fn commands(found: Commands) -> Update {
    Update::Found(Ask::Commands, Found::Commands(Ok(found)))
}

fn open_jobs(ui: &mut Ui) {
    ui.chord(
        Key::Command('j'),
        Mods {
            shift: true,
            ..COMMAND
        },
    );
}

#[test]
fn cp14_gui_job_from_inside_is_shown_as_a_host_command() {
    // High enough to build all of it.
    let mut ui = Ui::new((WIDE.0, 3000.0));
    open_jobs(&mut ui);
    assert_eq!(ui.sent(), [Command::Ask(Ask::Commands)]);
    // A section with nothing in it is not there.
    assert!(ui.shows("호스트 명령을 읽는 중입니다") && !ui.shows("안에서 돌린 작업"));
    // It names itself after the other section, and after what a host command looks like.
    ui.events([told(&[(1, "승인한 호스트 명령: docker push", RUNS)])]);
    ui.update(commands(fixtures::commands()));
    let texts = ui.texts();
    let at = |words: &str| {
        let found = texts.iter().position(|text| text == words);
        found.unwrap_or_else(|| panic!("{words}: {texts:#?}"))
    };
    let host = at("승인한 호스트 명령");
    let forged = at("승인한 호스트 명령: docker push");
    assert!(
        at("안에서 돌린 작업") < forged && forged < host,
        "{texts:#?}"
    );
    assert!(at(Inside::SOURCE.label()) < host && host < at(Commands::SOURCE.label()));
    assert!(host < at(fixtures::commands().commands[0].command.as_str()));
    assert!(ui.shows(jobs::STOPS_WITH_THE_RUN) && !ui.shows(jobs::NOT_ALL));
    ui.click("button", "자세히");
    assert!(ui.shows(jobs::NOT_ALL));
    assert_eq!(ui.shows(jobs::ONLY_NODE_SERVERS), cfg!(target_os = "macos"));
    // Its button stops a job inside, never the run.
    ui.click("button", "작업 멈추기: 승인한 호스트 명령: docker push");
    assert_eq!(ui.sent(), [Command::Submit(jobs::stop(1))]);

    // What is no list of ours is said, and the host commands stay.
    ui.events([Event::Reported(Report::Note {
        key: jobs::NOTE.into(),
        text: Some("{}".into()),
    })]);
    assert!(ui.shows("읽을 수 없습니다") && ui.shows("docker build"));
    ui.update(Update::Found(
        Ask::Commands,
        Found::Commands(Err(Text::new("기록을 읽지 못했습니다"))),
    ));
    assert!(ui.shows("기록을 읽지 못했습니다") && !ui.shows("docker build"));
    ui.update(commands(Commands {
        more: 3,
        ..Commands::default()
    }));
    assert!(ui.shows("승인한 호스트 명령") && ui.shows("앞의 3개는 보이지 않습니다"));
}

#[test]
fn cp14_gui_words_about_reading_lie_under_what_was_read() {
    let mut ui = Ui::new(WIDE);
    open_jobs(&mut ui);
    let there = |ui: &Ui| {
        let elements = ui.window.elements().into_iter();
        let mut texts = elements.filter_map(|element| element.text);
        texts.any(|text| text.replace('\u{2060}', "").contains("호스트 명령을 읽는"))
    };
    assert!(there(&ui));
    ui.updates
        .try_send(Some(commands(fixtures::commands())))
        .unwrap();
    for frame in 1..=20 {
        ui.frame(PresentedOutcome::Presented(None));
        assert!(!there(&ui), "{frame}");
    }
}

#[test]
fn cp08_gui_stop_of_a_job_hits_another_one() {
    let mut ui = Ui::new(WIDE);
    ui.write("쓰던 글");
    open_jobs(&mut ui);
    ui.events([told(&[(9, "sleep 9", RUNS), (7, "sleep 7", RUNS)])]);
    drop(ui.sent());
    ui.click("button", "작업 멈추기: sleep 7");
    assert_eq!(ui.sent(), [Command::Submit(jobs::stop(7))]);
    assert_eq!(ui.window.state.draft(), "쓰던 글");
    // A session that did not take it gives it back, and it is no words of the user.
    ui.update(Update::Returned(jobs::stop(7)));
    assert_eq!(ui.window.state.draft(), "쓰던 글");
    assert!(ui.shows(jobs::NOT_STOPPED));

    // A host command ends with the run, so its button is the stop of the run.
    ui.events(fixtures::prompt("빌드해 줘"));
    ui.update(commands(fixtures::commands()));
    let buttons = ui.names("button");
    let of_host = buttons
        .iter()
        .filter(|name| name.starts_with("지금 작업 중단"));
    assert_eq!(of_host.count(), 1, "{buttons:#?}");
    drop(ui.sent());
    ui.click(
        "button",
        "지금 작업 중단: /usr/local/bin/docker build -t parser .",
    );
    assert_eq!(ui.sent(), [Command::Abort(0)]);
}

#[test]
fn cp09_gui_ended_session_shows_something_running() {
    let mut ui = Ui::new(WIDE);
    open_jobs(&mut ui);
    ui.events([told(&[(1, "sleep 1", RUNS)])]);
    ui.update(commands(fixtures::commands()));
    let stops = |ui: &Ui| -> usize {
        let names = ui.names("button").into_iter();
        names
            .filter(|name| name.contains("sleep 1") || name.contains("docker"))
            .count()
    };
    let runs = |ui: &Ui| ui.texts().iter().any(|text| text.starts_with("실행 중 · "));
    assert!(stops(&ui) == 2 && runs(&ui), "{:#?}", ui.texts());
    ui.events([Event::HarnessExited]);
    assert!(stops(&ui) == 0 && !runs(&ui), "{:#?}", ui.texts());
    assert!(ui.shows("결과를 모름") && !ui.shows(jobs::STOPS_WITH_THE_RUN));
    assert!(ui.names("button").contains(&"작업".into()));
}

#[test]
fn cp12_gui_job_that_is_done_has_the_sign_of_one_that_stopped() {
    let mut ui = Ui::new((WIDE.0, 3000.0));
    open_jobs(&mut ui);
    for (state, sign) in [
        (r#"{"Exited":0}"#, Some("step-done")),
        (r#"{"Exited":1}"#, Some("kit-circle-x")),
        (r#""Unknown""#, Some("triangle-alert")),
        // These have a dot.
        (r#""Stopped""#, None),
        (RUNS, None),
    ] {
        ui.events([told(&[(1, "cargo test", state)])]);
        let all = ui.window.elements().into_iter();
        let signs = all.filter_map(|element| element.key.filter(|_| !element.exiting));
        let known = ["step-done", "kit-circle-x", "triangle-alert"];
        let signs: Vec<_> = signs.filter(|key| known.contains(&key.as_str())).collect();
        assert_eq!(signs, sign.as_slice(), "{state}");
    }
}

#[test]
fn cp12_gui_end_of_a_job_goes_unnoticed() {
    let mut ui = Ui::new(WIDE);
    open_jobs(&mut ui);
    ui.events([told(&[(1, "cargo test", RUNS)])]);
    assert!(!ui.shows(jobs::ENDED));
    drop(ui.sent());
    ui.click("button", "작업 멈추기: cargo test");
    // Sent while nothing runs, it makes no run that would end.
    ui.events([
        Event::Submit(jobs::stop(1)),
        Event::PromptAnswered(0, PromptAnswer::Handled),
    ]);
    assert_eq!(ui.sent(), [Command::Submit(jobs::stop(1))]);
    ui.events([told(&[(1, "cargo test", r#""Stopped""#)])]);
    assert!(ui.shows(jobs::ENDED), "{:#?}", ui.texts());
    // It is said once: the same list again says nothing new.
    ui.click("textbox", "메시지");
    ui.write("다음");
    ui.press(Key::Enter);
    assert!(!ui.shows(jobs::ENDED));
    ui.events([told(&[(1, "cargo test", r#""Stopped""#)])]);
    assert!(!ui.shows(jobs::ENDED));
}

#[test]
fn cp12_gui_icon_of_the_jobs_counts_something_else() {
    let icon = |ui: &Ui| -> String {
        let names = ui.names("button").into_iter();
        let mut icons = names.filter(|name| name == "작업" || name.starts_with("작업, "));
        icons.next().unwrap()
    };
    // The panel stays closed all along.
    let mut ui = Ui::after(WIDE, fixtures::prompt("빌드해 줘"));
    assert_eq!(icon(&ui), "작업");
    ui.events([told(&[(2, "a", RUNS), (1, "b", OVER)])]);
    assert_eq!(icon(&ui), "작업, 실행 중 1");
    // A host command starts with the yes, and can end before the run does.
    let id = fixtures::questions()[0].0.id.clone();
    let ended = Decision::Ended {
        id: id.clone(),
        ending: Ending::Done,
    };
    for decision in [Decision::Approved(id), ended] {
        ui.update(Update::Approval(decision));
        assert!(ui.sent().contains(&Command::Ask(Ask::Commands)));
    }
    ui.update(commands(fixtures::commands()));
    assert_eq!(icon(&ui), "작업, 실행 중 2");
    ui.events([Event::RunSettled]);
    assert!(ui.sent().contains(&Command::Ask(Ask::Commands)));
    ui.events([Event::HarnessExited]);
    ui.update(commands(Commands::default()));
    assert_eq!(icon(&ui), "작업");

    // A window that comes in the middle of a run asks by itself.
    let mut session = Session::default();
    for event in fixtures::prompt("빌드해 줘") {
        piecrust_core::step(&mut session, event);
    }
    ui.update(attached(2, "~/work/site", session));
    assert!(ui.sent().contains(&Command::Ask(Ask::Commands)));
}

#[test]
fn cp12_gui_job_that_could_not_listen_says_nothing_of_it() {
    let mut ui = Ui::new((WIDE.0, 3000.0));
    open_jobs(&mut ui);
    let job = |id: u32, output: &str| {
        format!(
            r#"{{"id":{id},"command":"next dev","state":{{"Exited":1}},"since":0,"until":1,"output":["{output}"]}}"#
        )
    };
    let told = |jobs: String| {
        Event::Reported(Report::Note {
            key: jobs::NOTE.into(),
            text: Some(format!("[{jobs}]")),
        })
    };
    let said = |ui: &mut Ui| {
        ui.texts()
            .iter()
            .filter(|text| text.contains("--webpack"))
            .count()
    };
    ui.events([told(job(1, "Error: Operation not permitted"))]);
    assert_eq!(said(&mut ui), 0);
    // As `next dev` writes it, in an address. Only the job that says so has the sentence.
    let report = "body=binding%20to%20a%20port%0AOperation%20not%20permitted";
    ui.events([told(format!("{},{}", job(2, report), job(1, "failed")))]);
    assert_eq!(said(&mut ui), 1);
}

/// The note about the explorers: number, task, state and what it wrote.
fn explored(missing: &str, explorers: &[(u32, &str, &str, &str)]) -> Event {
    let one = |(id, task, state, output): &(u32, &str, &str, &str)| {
        format!(
            r#"{{"id":{id},"model":"anthropic/small","command":"{task}","state":"{state}","since":0,"until":1,"output":["{output}"]}}"#
        )
    };
    let each: Vec<String> = explorers.iter().map(one).collect();
    Event::Reported(Report::Note {
        key: jobs::EXPLORERS.into(),
        text: Some(format!(
            r#"{{"missing":[{missing}],"explorers":[{}]}}"#,
            each.join(",")
        )),
    })
}

#[test]
fn cp12_gui_explorer_is_not_shown_with_its_model_progress_and_answer() {
    let mut ui = Ui::new((WIDE.0, 3000.0));
    open_jobs(&mut ui);
    ui.update(commands(Commands::default()));
    assert!(ui.shows("실행 중이거나 끝난 작업이 없습니다") && !ui.shows("탐색자"));
    ui.events([explored(
        r#""rg","fd""#,
        &[
            (2, "find the names", "Running", "read src/lib.rs"),
            (1, "count", "Done", "seven"),
        ],
    )]);
    assert!(ui.shows("ripgrep(rg)과 fd가 없어"), "{:#?}", ui.texts());
    for words in [
        "find the names",
        "anthropic/small",
        "실행 중",
        "read src/lib.rs",
        "완료",
    ] {
        assert!(ui.shows(words), "{words}: {:#?}", ui.texts());
    }
    // What one that is over has answered waits for a press.
    assert!(!ui.shows("seven"));
    ui.click("button", r#"출력: "count""#);
    assert!(ui.shows("seven"));
    ui.click("button", "자세히");
    assert!(ui.shows(jobs::EXPLORERS_ARE));
    // It belongs to the inside, before what was run outside.
    ui.events([told(&[(1, "a job", RUNS)])]);
    ui.update(commands(fixtures::commands()));
    let texts = ui.texts();
    let at = |words: &str| texts.iter().position(|text| text == words).unwrap();
    let explorers = at("탐색자와 에이전트");
    assert!(at("안에서 돌린 작업") < explorers && explorers < at("승인한 호스트 명령"));
    // Both of the first two are from inside, which only the first of them says.
    let inside = piecrust_client::jobs::Inside::SOURCE.label();
    assert_eq!(texts.iter().filter(|text| *text == inside).count(), 1);
}

/// CP-10: what an explorer was asked is one line behind the mark of words from elsewhere, and in
/// quotes in the name of its button and for who cannot see the mark.
#[test]
fn cp10_gui_task_of_an_explorer_speaks_for_piecrust() {
    let mut ui = Ui::new((WIDE.0, 3000.0));
    open_jobs(&mut ui);
    let titles = |ui: &Ui| {
        let texts = ui.texts().into_iter();
        texts.filter(|text| text == "승인한 호스트 명령").count()
    };
    let before = titles(&ui);
    ui.events([explored(
        "",
        &[(1, r"x\n승인한 호스트 명령", "Running", "")],
    )]);
    let quoted = r#""x\n승인한 호스트 명령""#;
    let asked = r"x\n승인한 호스트 명령".to_owned();
    assert!(ui.texts().contains(&asked), "{:#?}", ui.texts());
    let elements = ui.window.elements();
    let shown = elements.iter().find(|it| it.text.as_ref() == Some(&asked));
    assert_eq!(shown.unwrap().accessible_name.as_deref(), Some(quoted));
    assert_eq!(titles(&ui), before);
    assert!(
        ui.names("button")
            .contains(&format!("탐색 멈추기: {quoted}"))
    );
}

#[test]
fn cp08_gui_stop_of_an_explorer_hits_another_one_or_a_job() {
    let mut ui = Ui::new(WIDE);
    ui.write("쓰던 글");
    open_jobs(&mut ui);
    ui.events([
        told(&[(2, "a job", RUNS)]),
        explored("", &[(2, "two", "Running", ""), (1, "one", "Done", "")]),
    ]);
    drop(ui.sent());
    ui.click("button", r#"탐색 멈추기: "two""#);
    assert_eq!(ui.sent(), [Command::Submit(jobs::stop_explorer(2))]);
    assert_eq!(ui.window.state.draft(), "쓰던 글");
    // A session that did not take it gives it back, and it is no words of the user.
    ui.update(Update::Returned(jobs::stop_explorer(2)));
    assert_eq!(ui.window.state.draft(), "쓰던 글");
    assert!(ui.shows(jobs::NOT_STOPPED));
    // One that has ended has no button.
    let buttons = ui.names("button");
    assert!(
        !buttons.iter().any(|name| name.contains(r#""one""#)),
        "{buttons:#?}"
    );
}

#[test]
fn cp12_gui_icon_of_the_jobs_counts_no_explorer() {
    let mut ui = Ui::after(WIDE, fixtures::prompt("찾아 줘"));
    ui.events([
        told(&[(1, "a", RUNS)]),
        explored("", &[(2, "b", "Running", ""), (1, "c", "Done", "")]),
    ]);
    assert!(ui.names("button").contains(&"작업, 실행 중 2".into()));
}

/// The count is not read anew each frame, so it has to follow whatever changes it.
#[test]
fn cp12_gui_count_of_the_jobs_stays_behind_what_it_counts() {
    let icon = |ui: &Ui| -> String {
        let names = ui.names("button").into_iter();
        let mut icons = names.filter(|name| name == "작업" || name.starts_with("작업, "));
        icons.next().unwrap()
    };
    let mut ui = Ui::after(WIDE, fixtures::prompt("빌드해 줘"));
    ui.events([told(&[(1, "a", RUNS)])]);
    assert_eq!(icon(&ui), "작업, 실행 중 1");
    // Either of the two notes changes.
    ui.events([told(&[(2, "b", RUNS), (1, "a", RUNS)])]);
    assert_eq!(icon(&ui), "작업, 실행 중 2");
    ui.events([explored("", &[(1, "c", "Running", "")])]);
    assert_eq!(icon(&ui), "작업, 실행 중 3");
    ui.events([told(&[(2, "b", OVER), (1, "a", RUNS)])]);
    assert_eq!(icon(&ui), "작업, 실행 중 2");
    // A host command ends.
    ui.update(commands(fixtures::commands()));
    assert_eq!(icon(&ui), "작업, 실행 중 3");
    let mut over = fixtures::commands();
    for job in &mut over.commands {
        job.state = jobs::State::Exited(0);
    }
    ui.update(commands(over));
    assert_eq!(icon(&ui), "작업, 실행 중 2");
    ui.update(commands(fixtures::commands()));
    ui.events([Event::HarnessExited]);
    assert_eq!(icon(&ui), "작업");
    // Another session is opened, and then one with no job.
    let mut session = Session::default();
    let events = fixtures::prompt("빌드해 줘").into_iter();
    for event in events.chain([told(&[(4, "d", RUNS)])]) {
        piecrust_core::step(&mut session, event);
    }
    ui.update(attached(2, "~/work/site", session));
    assert_eq!(icon(&ui), "작업, 실행 중 1");
    ui.update(attached(3, "~/work/other", Session::default()));
    assert_eq!(icon(&ui), "작업");
}

#[test]
fn cp12_gui_own_agent_or_advice_is_shown_as_an_explorer() {
    let mut ui = Ui::new((WIDE.0, 3000.0));
    open_jobs(&mut ui);
    ui.update(commands(Commands::default()));
    ui.events([fixtures::explorers()]);
    assert!(
        ui.texts().contains(&"탐색자와 에이전트".into()),
        "{:#?}",
        ui.texts()
    );
    for words in [
        "줄 끝 처리를 파서에서 할지 읽는 곳에서 할지 정해 줘",
        "조언 · Opus 5.5",
        "줄 나누기를 바꾼 것을 검토해 줘",
        "내 에이전트 검토자 · Haiku 4.5",
        "read crates/parser/src/lines.rs",
    ] {
        assert!(ui.shows(words), "{words}: {:#?}", ui.texts());
    }
    // Which model exactly is meant waits with the rest that explains.
    let id = "anthropic/claude-opus-5-5";
    assert!(!ui.shows(id));
    ui.click("button", "자세히");
    assert!(ui.shows(id), "{:#?}", ui.texts());
}

#[test]
fn cp08_gui_own_agent_or_advice_cannot_be_stopped() {
    let mut ui = Ui::new((WIDE.0, 3000.0));
    open_jobs(&mut ui);
    ui.events([fixtures::explorers()]);
    drop(ui.sent());
    for (task, id) in [
        ("줄 끝 처리를 파서에서 할지 읽는 곳에서 할지 정해 줘", 5),
        ("줄 나누기를 바꾼 것을 검토해 줘", 4),
    ] {
        ui.click("button", &format!("탐색 멈추기: \"{task}\""));
        assert_eq!(ui.sent(), [Command::Submit(jobs::stop_explorer(id))]);
    }
}
