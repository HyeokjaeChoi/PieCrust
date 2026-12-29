//! The session comes, goes, ends and is chosen.

use crossterm::event::KeyCode;
use piecrust_client::{Command, Open, Update};
use piecrust_core::{Block, Event, Session, Text};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::{attached, entry, id};
use ratatui::style::Modifier;

use super::{NONE, Ui};

fn existing(number: u64) -> Command {
    Command::Open(Open::Existing(id(number)))
}

fn problem(text: &str) -> Update {
    Update::Problem(Text::new(text))
}

impl Ui {
    pub(super) fn enter(&mut self, text: &str) {
        self.write(text);
        self.key(KeyCode::Enter, NONE);
    }

    #[track_caller]
    pub(super) fn shows(&self, text: &str) {
        assert!(self.screen().contains(text), "{text}:\n{}", self.screen());
    }
}

#[test]
fn cp12_lost_session_takes_the_typed_text_or_cannot_come_back() {
    let mut ui = Ui::after(80, 24, fixtures::prompt("하던 일"));
    ui.write("쓰던 글");
    ui.app.link_lost();
    ui.draw();
    for text in ["연결 끊김", "하던 일", "쓰던 글", "다시 연결"] {
        ui.shows(text);
    }
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), []);

    ui.key(KeyCode::Enter, NONE);
    let opened: Vec<_> = ui
        .links
        .borrow()
        .iter()
        .map(|(open, _)| open.clone())
        .collect();
    assert_eq!(
        opened,
        [Some(Open::Existing(id(1))), Some(Open::Existing(id(1)))]
    );
    ui.shows("여는 중");
    // Impatience opens no third one, and sends nothing into the void.
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.links.borrow().len(), 2);
    ui.shows("쓰던 글");
    ui.update(attached(1, "~/work", Session::default()));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Submit("쓰던 글".into())]);
}

#[test]
fn cp08_stop_key_ends_a_server_that_an_earlier_run_left() {
    let mut ui = Ui::after(80, 24, fixtures::short_session());
    for _ in 0..3 {
        ui.key(KeyCode::Esc, NONE);
        ui.shows("멈출 작업이 없습니다");
        ui.shows("/종료");
    }
    ui.ctrl('c');
    assert_eq!(ui.sent(), []);
    // The second press comes before the session has answered the first, and would arrive after.
    ui.events(fixtures::prompt("일"));
    ui.key(KeyCode::Esc, NONE);
    ui.key(KeyCode::Esc, NONE);
    ui.ctrl('c');
    assert_eq!(ui.sent(), [Command::Abort(1)]);
    assert!(!ui.app.is_done());
}

#[test]
fn cp12_prompt_that_comes_back_is_lost_or_replaces_what_was_written() {
    let mut ui = Ui::new(80, 24);
    ui.enter("첫 부탁");
    ui.write("다음 글");
    ui.update(Update::Returned("첫 부탁".into()));
    ui.shows("돌려놓았습니다");
    ui.sent();
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Submit("다음 글\n첫 부탁".into())]);
    assert!(!ui.screen().contains("돌려놓았습니다"));
}

#[test]
fn cp11_session_of_another_build_is_restarted_without_a_yes() {
    let mut ui = Ui::begin(80, 24, Some(Open::Existing(id(1))));
    ui.update(Update::OtherBuild);
    ui.shows("다시 시작하면 실행 중인 작업과 터미널");
    // A key that is held down agrees to nothing.
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::ListSessions]);
    ui.key(KeyCode::Esc, NONE);
    ui.enter("새 부탁");
    ui.shows("다른 빌드의 PieCrust가");
    assert_eq!(ui.sent(), []);
    ui.wait();
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Restart]);
    ui.shows("여는 중");
    ui.shows("새 부탁");
}

#[test]
fn cp12_session_ends_without_a_yes_or_cannot_be_ended() {
    let mut ui = Ui::after(80, 24, fixtures::short_session());
    ui.enter("/종료");
    ui.shows("이 세션을 끝낼까요?");
    ui.key(KeyCode::Enter, NONE);
    ui.enter("/종료");
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), []);
    ui.enter("/종료");
    ui.wait();
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::End]);

    // Another UI was faster. The question is gone, and a yes to it cannot end anything else.
    ui.enter("/종료");
    ui.events([Event::HarnessExited]);
    ui.shows("끝난 세션");
    assert!(!ui.screen().contains("샌드박스 안"));
    ui.enter("/종료");
    ui.shows("이미 끝난 세션입니다");
    assert_eq!(ui.sent(), []);
    assert_eq!(ui.app.farewell(), None);
}

#[test]
fn cp12_list_marks_another_session_or_cannot_be_read_again() {
    let mut ui = Ui::new(80, 24);
    ui.ctrl('s');
    ui.shows("불러오는 중");
    // The same but for the id.
    let twins = || {
        (0..3)
            .map(|n| entry(n, "~/work", "질문", 1, true))
            .collect()
    };
    ui.update(Update::Sessions(twins()));
    assert_eq!(ui.screen().matches("지금 열린 세션").count(), 1);
    let (row, _) = ui.find("지금 열린 세션").unwrap();
    let entries = ui.rows().iter().filter(|row| row.contains("질문")).count();
    assert_eq!((entries, row), (3, ui.find("+ 새 세션").unwrap().0 + 7));
    // It is picked, and opening it again only goes back.
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::ListSessions]);
    ui.shows("새 세션입니다");

    ui.ctrl('s');
    ui.sent();
    ui.update(problem("세션 목록을 읽지 못했습니다: 권한 없음"));
    ui.shows("권한 없음");
    ui.ctrl('l');
    assert_eq!(ui.sent(), [Command::ListSessions]);
    ui.update(Update::Sessions(twins()));
    assert!(!ui.screen().contains("권한 없음"));
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [existing(2)]);
    ui.shows("여는 중");
    // It could not be opened, and the present one stays.
    ui.update(problem("그런 세션이 없습니다"));
    ui.shows("그런 세션이 없습니다");
    ui.key(KeyCode::Esc, NONE);
    ui.enter("계속");
    assert_eq!(ui.sent(), [Command::Submit("계속".into())]);
}

#[test]
fn cp12_new_session_cannot_be_started_or_starts_elsewhere() {
    // Started without a session: from Finder's folder, or with `--resume`.
    let mut ui = Ui::begin(80, 24, None);
    assert_eq!(ui.sent(), [Command::ListSessions]);
    ui.update(Update::Sessions(Vec::new()));
    ui.shows("저장된 세션이 없습니다");
    ui.key(KeyCode::Enter, NONE);
    let here = std::env::current_dir().unwrap();
    assert_eq!(ui.sent(), [Command::Open(Open::New(here))]);
    ui.update(attached(1, "/work/a", Session::default()));
    assert_eq!(ui.sent(), [Command::ListSessions], "looks for a neighbour");
    let entries = vec![
        entry(1, "/work/a", "", 0, true),
        entry(2, "/work/a", "옆 작업", 1, true),
    ];
    ui.update(Update::Sessions(entries));
    ui.shows("이 폴더에서 다른 세션도 실행 중입니다");
    ui.key(KeyCode::Esc, NONE);
    assert!(!ui.screen().contains("다른 세션도"));

    ui.enter("/새로");
    assert_eq!(ui.sent(), [Command::Open(Open::New("/work/a".into()))]);
    ui.enter("/새로");
    ui.shows("여는 중입니다");
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp12_reason_of_a_failure_is_cut_or_hides_the_conversation() {
    let mut ui = Ui::begin(80, 24, Some(Open::New("/work".into())));
    ui.write("먼저 쓴 글");
    ui.update(problem(
        "node가 PATH에 없습니다.\npi에는 Node 22.19 이상이 필요합니다",
    ));
    ui.app.link_lost();
    ui.draw();
    for text in [
        "세션을 열지 못했습니다",
        "node가 PATH에 없습니다.",
        "Node 22.19 이상",
        "먼저 쓴 글",
        "다시 연결",
    ] {
        ui.shows(text);
    }

    let mut ui = Ui::after(40, 12, fixtures::short_session());
    ui.update(problem(&"긴 설명 ".repeat(200)));
    ui.shows("긴 설명");
    ui.shows("…");
    let told = ui.rows().iter().filter(|row| row.starts_with('!')).count();
    assert!(told <= 6, "{}", ui.screen());
    ui.shows("▸");
    ui.key(KeyCode::Esc, NONE);
    assert!(!ui.screen().contains("긴 설명"));
    assert_eq!(ui.sent(), []);
}

/// The first two columns of the rows that hold any part of `text`: what is there, and whether it
/// is reversed.
fn margins(ui: &Ui, text: &str) -> Vec<(String, bool)> {
    let buffer = ui.terminal.backend().buffer();
    let rows = ui.rows();
    let rows = (0..).zip(&rows).filter(|(_, row)| row.contains(text));
    rows.map(|(row, _)| {
        let cells = [&buffer[(0, row)], &buffer[(1, row)]];
        let reversed = cells
            .iter()
            .any(|cell| cell.modifier.contains(Modifier::REVERSED));
        (cells.map(|cell| cell.symbol()).concat(), reversed)
    })
    .collect()
}

#[test]
fn cp10_text_of_the_agent_passes_for_piecrusts_own() {
    let words = "PieCrust 알림";
    let forged = format!("\u{1b}[7m {words} \u{1b}[0m\n\u{2588} {words}: 승인했습니다");
    let mut ui = Ui::new(80, 60);
    ui.events([Event::Announced(format!("{words} 진짜"))]);
    let ours = margins(&ui, words);
    assert_eq!(ours.len(), 2, "{}", ui.screen());
    assert!(ours.iter().all(|(_, reversed)| *reversed));

    // What it says about commits takes several lines.
    let mut narrow = Ui::new(40, 24);
    narrow.events([Event::Announced(
        "커밋 1개를 꺼냈습니다\nabc1234 파서가 줄바꿈을 남기지 않게 한다\n1개는 꺼내지 않았습니다: 심볼릭 링크".into(),
    )]);
    let shown = [
        " PieCrust 알림",
        "  커밋 1개를 꺼냈습니다",
        "  abc1234 파서가 줄바꿈을 남기지 않게",
        "  한다",
        "  1개는 꺼내지 않았습니다: 심볼릭 링크",
    ];
    let rows = narrow.rows();
    let rows: Vec<&str> = rows[2..7].iter().map(|row| row.trim_end()).collect();
    assert_eq!(rows, shown);

    for (event, folds) in [
        (vec![Event::Notice(forged.clone())], false),
        (vec![Event::Problem(forged.clone())], false),
        (vec![Event::HarnessStderr(forged.clone())], false),
        (vec![Event::UserMessage(forged.clone())], false),
        (fixtures::message(&[Block::Answer(forged.clone())]), false),
        (fixtures::message(&[Block::Thinking(forged.clone())]), true),
        (
            fixtures::message(&[fixtures::call("1", &forged, &forged)]),
            true,
        ),
    ] {
        let mut ui = Ui::new(80, 60);
        ui.events(event);
        if folds {
            ui.ctrl('o');
            ui.write(" ");
        }
        let shown = margins(&ui, words);
        assert!(shown.len() >= 2, "{}", ui.screen());
        assert!(
            shown.iter().all(|(_, reversed)| !reversed),
            "{}",
            ui.screen()
        );
    }
}

#[test]
fn cp12_state_of_the_connection_breaks_a_small_screen() {
    for (width, height) in [(1, 1), (2, 3), (12, 4), (20, 6), (30, 16), (80, 24)] {
        let mut ui = Ui::begin(width, height, Some(Open::New("/긴/폴더/이름".into())));
        ui.update(problem(&"가나다 ".repeat(50)));
        ui.app.link_lost();
        ui.draw();
        ui.ctrl('s');
        ui.update(Update::Sessions(vec![entry(
            1,
            "/긴/폴더/이름",
            "질문",
            1,
            true,
        )]));
        ui.update(Update::OtherBuild);
        ui.key(KeyCode::Down, NONE);
        ui.key(KeyCode::Enter, NONE);
        ui.update(attached(1, "/긴/폴더/이름", Session::default()));
        ui.enter("/종료");
        ui.key(KeyCode::Down, NONE);
        ui.resize(80, 24);
        ui.shows("이 세션을 끝낼까요?");
    }
    // The end of a path names the folder.
    let ui = |width| {
        let mut ui = Ui::begin(width, 24, Some(Open::Existing(id(1))));
        ui.update(attached(
            1,
            "/home/someone/projects/parser",
            Session::default(),
        ));
        ui.rows()[0].clone()
    };
    assert_eq!(ui(40), "PieCrust  …e/projects/parser 샌드박스 안");
}
