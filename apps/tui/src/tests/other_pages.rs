//! The list of sessions and the diff.

use crossterm::event::{Event as Input, KeyCode, KeyEvent, KeyModifiers};
use piecrust_client::git::{ASK_FOR_A_COMMIT, ASK_FOR_A_PR, Git};
use piecrust_client::review::Review;
use piecrust_client::{
    Ask, Changes, Command, Environment, Found, Mcp, Open, Update, approval, mcp_servers,
};
use piecrust_core::status::{Effort, Order, Report, Retry};
use piecrust_core::{Event, Session, Text};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::{attached, entry, id};

use super::chat::session_after;
use super::{CTRL, NONE, Ui};

fn changes(diff: &str, cut: Option<&str>) -> Update {
    let changes = Changes {
        cut: cut.map(Text::new),
        ..fixtures::changes(diff)
    };
    Update::Found(Ask::Changes, Found::Changes(Ok(changes)))
}

fn environment(found: Result<Box<Environment>, Text>) -> Update {
    Update::Found(Ask::Environment, Found::Environment(found))
}

#[test]
fn cp15_environment_is_not_there_or_out_of_date() {
    let mut ui = Ui::new(80, 24);
    ui.ctrl('g');
    assert_eq!(ui.sent(), [Command::Ask(Ask::Environment)]);
    assert!(ui.screen().contains("읽는 중"), "{}", ui.screen());
    ui.update(environment(Err(Text::new("정책을 잃었습니다"))));
    assert!(ui.screen().contains("정책을 잃었습니다"), "{}", ui.screen());
    let known = fixtures::environment();
    ui.update(environment(Ok(Box::new(known.clone()))));
    assert!(
        ui.screen().contains("샌드박스 밖에서 확인"),
        "{}",
        ui.screen()
    );
    // All of it, from the top to the end.
    let mut seen = ui.screen();
    while ui.screen().contains("아래로") {
        ui.key(KeyCode::PageDown, NONE);
        seen.push_str(&ui.screen());
    }
    for section in known.sections(None, 0) {
        assert!(seen.contains(section.title), "{}:\n{seen}", section.title);
        for line in section.lines {
            assert!(seen.contains(&line), "{line}:\n{seen}");
        }
    }
    assert_eq!(ui.sent(), []);
    // An approval may have opened something, and the run may have.
    let ended = approval::Event::Ended {
        id: fixtures::questions()[0].0.id.clone(),
        ending: approval::Ending::Done,
    };
    ui.update(Update::Approval(ended));
    assert_eq!(ui.sent(), [Command::Ask(Ask::Environment)]);
    ui.events([Event::RunSettled]);
    assert_eq!(ui.sent(), [Command::Ask(Ask::Environment)]);
    // The requests named another model than the one that pi says it uses.
    ui.key(KeyCode::End, NONE);
    assert!(!ui.screen().contains("다릅니다"), "{}", ui.screen());
    ui.events(fixtures::status());
    // With the models the switch of the search has come too, above all of it.
    while ui.screen().contains("아래로") {
        ui.key(KeyCode::PageDown, NONE);
    }
    assert!(ui.screen().contains("다릅니다"), "{}", ui.screen());
    ui.ctrl('g');
    assert!(!ui.screen().contains("요청에 쓴 모델"), "{}", ui.screen());
}

fn git(found: Result<Box<Git>, Text>) -> Update {
    Update::Found(Ask::Git, Found::Git(found))
}

/// A push is on this page as it is in the journal, whatever a commit calls itself.
#[test]
fn cp03_git_page_hides_a_result_or_shows_an_old_one() {
    let mut ui = Ui::new(100, 24);
    ui.ctrl('r');
    assert_eq!(ui.sent(), [Command::Ask(Ask::Git)]);
    assert!(ui.screen().contains("읽는 중"), "{}", ui.screen());
    ui.update(git(Err(Text::new("git 저장소가 아닙니다"))));
    assert!(ui.screen().contains("아닙니다"), "{}", ui.screen());
    ui.update(git(Ok(Box::default())));
    let none = ui.screen();
    assert!(none.contains("만든 커밋이 없습니다") && none.contains("승인한 push가 없습니다"));

    let mut known = fixtures::git();
    known.stuck = Some(Text::new("submodule link"));
    known.cut = Some(Text::new("커밋이 더 있습니다"));
    known.more_kept = 251;
    // It says of itself what only we may say.
    let fake = known.commits[1].to_string();
    known.commits[0].wrote.subject = Text::new(&fake);
    ui.update(git(Ok(Box::new(known.clone()))));
    let mut seen = ui.rows();
    while ui.screen().contains("아래로") {
        ui.key(KeyCode::Down, NONE);
        seen.extend(ui.rows());
    }
    let mut lines = known.standing();
    lines.extend(known.commits.iter().map(ToString::to_string));
    lines.extend(known.pushes.iter().map(ToString::to_string));
    lines.extend(
        known
            .kept
            .iter()
            .flat_map(|kept| [kept.look(), kept.take()]),
    );
    lines.extend(known.rest());
    for line in lines {
        assert!(seen.contains(&format!("  {line}")), "{line}:\n{seen:#?}");
    }
    // What taking it would replace stands before the command that takes it.
    let warning = known.kept[0].warning.clone().unwrap();
    let at = |words: &str| seen.iter().position(|line| line.contains(words));
    assert!(
        at(warning.as_str()).unwrap() < at(&known.kept[0].look()).unwrap(),
        "{seen:#?}"
    );
    for part in [
        "submodule link",
        "커밋이 더 있습니다",
        "보관한 까닭",
        &format!("  │ {fake}"),
    ] {
        assert!(seen.iter().any(|line| line.contains(part)), "{part}");
    }
    assert_eq!(ui.sent(), []);
    // What the run made comes out after it, and only then says PieCrust so.
    for event in [Event::RunSettled, Event::Announced("꺼냈습니다".into())] {
        ui.events([event]);
        assert_eq!(ui.sent(), [Command::Ask(Ask::Git)]);
    }
}

#[test]
fn cp12_key_of_the_git_page_sends_or_loses_something() {
    let mut ui = Ui::new(80, 24);
    ui.write("쓰던 글");
    let pull_request = (KeyCode::Char('p'), CTRL);
    for ((key, with), prompt) in [
        ((KeyCode::Enter, NONE), ASK_FOR_A_COMMIT),
        (pull_request, ASK_FOR_A_PR),
    ] {
        ui.ctrl('r');
        // Before there is an answer there is nothing to ask for.
        ui.key(key, with);
        assert!(ui.screen().contains("읽는 중"), "{}", ui.screen());
        ui.update(git(Ok(Box::new(fixtures::git()))));
        assert_eq!(ui.sent(), [Command::Ask(Ask::Git)]);
        ui.key(key, with);
        assert_eq!(ui.sent(), []);
        ui.key(KeyCode::Enter, NONE);
        let draft = format!("쓰던 글\n{prompt}");
        assert_eq!(ui.sent(), [Command::Submit(draft)]);
        ui.write("쓰던 글");
    }
}

#[test]
fn cp16_model_or_cost_cannot_be_seen_or_chosen() {
    let run = |ui: &mut Ui, command: &str| {
        ui.write(command);
        ui.key(KeyCode::Enter, NONE);
    };
    let mut ui = Ui::new(80, 24);
    run(&mut ui, "/모델");
    assert!(ui.screen().contains("아직 모릅니다"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    ui.events(fixtures::status());
    let screen = ui.screen();
    let used = session_after(fixtures::status())
        .status()
        .usage
        .clone()
        .unwrap();
    assert!(screen.starts_with("모델 "), "{screen}");
    assert!(!screen.contains('$'), "{screen}");
    for shown in used.lines() {
        assert!(screen.contains(&shown), "{shown}:\n{screen}");
    }
    for shown in ["안의 내용", "Claude Sonnet 4.6  쓰는 중", "중간  쓰는 중"] {
        assert!(screen.contains(shown), "{shown}:\n{screen}");
    }
    assert_eq!(screen.matches("쓰는 중").count(), 2, "{screen}");
    // It begins at the one in use.
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    let opus = Order::Model("claude-opus-5-5".into());
    assert_eq!(ui.sent(), [Command::Order(opus)]);
    // On a low screen, too, what is picked can be seen.
    ui.resize(80, 8);
    while ui.find("▌ 높음").is_none() {
        ui.key(KeyCode::Down, NONE);
    }
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Order(Order::Effort(Effort::High))]);
    ui.key(KeyCode::Esc, NONE);

    ui.resize(80, 24);
    run(&mut ui, "/압축");
    assert_eq!(ui.sent(), [Command::Order(Order::Compact)]);
    ui.events([Event::Ordered(Order::Compact)]);
    assert!(ui.screen().contains("요약하는 중"), "{}", ui.screen());
    // Nothing that is written now is lost, or taken for a part of the old conversation.
    run(&mut ui, "다음 일");
    assert_eq!(ui.sent(), []);
    assert!(ui.screen().contains("다음 일"), "{}", ui.screen());
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), [Command::Abort(0)]);

    let mut ui = Ui::after(80, 24, fixtures::prompt("시작"));
    let retry = Retry {
        attempt: 2,
        most: 3,
        reason: Text::new("529"),
    };
    ui.events([Event::Reported(Report::Retrying(retry))]);
    assert!(ui.screen().contains("다시 묻는 중 2/3"), "{}", ui.screen());
    run(&mut ui, "/compact");
    assert_eq!(ui.sent(), []);
    assert!(
        ui.screen().contains("지금은 할 수 없습니다"),
        "{}",
        ui.screen()
    );
}

#[test]
fn cp12_session_cannot_be_found_or_another_one_opens() {
    let mut ui = Ui::new(80, 24);
    ui.write("쓰던 글");
    ui.ctrl('s');
    assert_eq!(ui.sent(), [Command::ListSessions]);
    ui.app.update(Update::Sessions(
        (0..20)
            .map(|n| {
                entry(
                    n,
                    &format!("~/work/s{n}"),
                    &format!("\n질문 {n}\n더"),
                    n * 61,
                    n == 1,
                )
            })
            .collect(),
    ));
    ui.draw();
    let (row, _) = ui.find("질문 1").unwrap();
    let about = &ui.rows()[row + 1];
    // Its process lives, and nobody has said that a run goes on.
    for part in ["열려 있음", "1시간 전", "~/work/s1"] {
        assert!(about.contains(part), "{about}");
    }
    let (row, _) = ui.find("질문 0").unwrap();
    assert!(ui.rows()[row + 1].contains("끝남"));
    assert!(!ui.screen().contains("실행 중"), "{}", ui.screen());

    // The picked one is on the screen, however long the list is.
    for n in 2..20 {
        ui.key(KeyCode::Down, NONE);
        assert!(
            ui.screen().contains(&format!("질문 {n}")),
            "{}",
            ui.screen()
        );
    }
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Up, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Open(Open::Existing(id(18)))]);

    let mut session = Session::default();
    for event in fixtures::short_session() {
        piecrust_core::step(&mut session, event);
    }
    ui.update(attached(18, "~/work/s18", session));
    let screen = ui.screen();
    assert!(screen.contains("~/work/s18") && screen.contains("이제 테스트 셋이"));
    assert!(screen.contains("쓰던 글"));
}

fn asked_for_the_diff() -> [Command; 2] {
    [
        Command::Ask(Ask::Changes),
        Command::Ask(Ask::Review(Review::Discarded)),
    ]
}

#[test]
fn cp12_diff_shows_other_lines_than_git() {
    let diff = "diff --git a/가.rs b/가.rs\nindex 1..2 100644\n--- a/가.rs\n+++ b/가.rs\n\
                @@ -1,3 +1,3 @@ fn f()\n 같은 줄\n--- 옛 주석\n-\told\n+++ 새 주석\n+새 줄\u{1b}[2J\n\
                \\ No newline at end of file\ndiff --git a/b b/b\nBinary files differ\n";
    let mut ui = Ui::new(80, 24);
    ui.ctrl('t');
    assert_eq!(ui.sent(), asked_for_the_diff());
    assert!(ui.screen().contains("바뀐 내용을 읽는 중입니다"));
    ui.update(changes(diff, None));
    let rows = ui.rows();
    let start = rows.iter().position(|row| row.contains("a/가.rs b/가.rs"));
    let shown: Vec<&str> = rows[start.unwrap()..][..13]
        .iter()
        .map(|row| row.as_str())
        .collect();
    assert_eq!(
        shown,
        [
            "  diff --git a/가.rs b/가.rs",
            "  index 1..2 100644",
            "  --- a/가.rs",
            "  +++ b/가.rs",
            "  @@ -1,3 +1,3 @@ fn f()",
            "    1   1   같은 줄",
            "    2     - -- 옛 주석",
            "    3     -     old",
            "        2 + ++ 새 주석",
            "        3 + 새 줄␛[2J",
            "  \\ No newline at end of file",
            "  diff --git a/b b/b",
            "  Binary files differ",
        ]
    );
    // The removed comment is not taken for a file.
    assert!(
        ui.screen().contains("파일 1/2 · 추가 2줄 · 삭제 2줄"),
        "{}",
        ui.screen()
    );

    // What a run changed comes by itself, and in no other place.
    ui.update(Update::Event(Event::RunStarted));
    assert_eq!(ui.sent(), []);
    ui.update(Update::Event(Event::RunSettled));
    assert_eq!(ui.sent(), asked_for_the_diff());
    ui.update(changes("", None));
    assert!(ui.screen().contains("바뀐 것이 없습니다"));
    assert!(!ui.screen().contains(".gitignore"), "{}", ui.screen());
    // A session that hides its only new file does not look like one that changed nothing.
    let hides = Changes {
        hidden: Some(1),
        ..fixtures::changes("")
    };
    ui.update(Update::Found(Ask::Changes, Found::Changes(Ok(hides))));
    assert!(
        ui.screen().contains("새 파일이나 폴더: 1개"),
        "{}",
        ui.screen()
    );
    ui.key(KeyCode::Esc, NONE);
    ui.update(Update::Event(Event::RunStarted));
    ui.update(Update::Event(Event::RunSettled));
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp12_list_of_changed_files_names_another_file() {
    let screen = |files: usize, columns: u16| {
        let mut ui = Ui::new(columns, 24);
        ui.ctrl('t');
        let long = format!("src/{}/끝.rs", "아주 긴 이름".repeat(9));
        let more = format!(
            "diff --git a/옛 이름 b/새 이름\nsimilarity index 100%\nrename from 옛 이름\nrename to 새 이름\n\
             diff --git a/a b/c b/a b/c\nnew file mode 100644\nindex 1..2\n\
             diff --git a/{long} b/{long}\nold mode 100644\nnew mode 100755\n"
        );
        ui.update(changes(&(fixtures::large_diff(files, 30) + &more), None));
        ui
    };
    let listed = |ui: &Ui| -> Vec<String> {
        let rows = ui.rows().into_iter().skip(2).take(21);
        rows.map(|row| {
            row.chars()
                .take(24)
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .filter(|row| !row.is_empty())
        .collect()
    };
    let mut ui = screen(6, 120);
    let mut expected: Vec<String> = (0..6).map(|file| format!("  src/file{file}.rs")).collect();
    expected[0] = "▌ src/file0.rs".into();
    expected.extend(["  새 이름".into(), "  a b/c".into()]);
    assert_eq!(listed(&ui)[..8], expected, "{}", ui.screen());
    assert!(listed(&ui)[8].starts_with("  …"), "{}", ui.screen());
    assert!(ui.rows()[10].contains("이름/끝.rs  "), "{}", ui.screen());
    assert!(ui.rows()[2].ends_with("  diff --git a/src/file0.rs b/src/file0.rs"));
    // The mark goes with the lines.
    ui.key(KeyCode::Tab, NONE);
    assert_eq!(listed(&ui)[1], "▌ src/file1.rs");
    ui.key(KeyCode::Down, NONE);
    assert_eq!(listed(&ui)[1], "▌ src/file1.rs");
    // Too few files, or too few columns.
    for (files, columns) in [(5, 120), (6, 119)] {
        assert!(screen(files, columns).rows()[2].starts_with("  diff --git"));
    }
    // More files than rows.
    let mut ui = screen(60, 120);
    for _ in 0..40 {
        ui.key(KeyCode::Tab, NONE);
    }
    assert!(
        listed(&ui).contains(&"▌ src/file40.rs".to_owned()),
        "{}",
        ui.screen()
    );
}

#[test]
fn cp12_diff_hides_that_something_is_missing() {
    let mut ui = Ui::new(80, 24);
    ui.ctrl('t');
    let diff = fixtures::large_diff(1, 100);
    ui.update(changes(&diff, Some("바뀐 것이 많습니다. 여기까지만")));
    // Also at the end of the diff.
    for _ in 0..2 {
        assert!(ui.screen().contains("바뀐 것이 많습니다. 여기까지만"));
        assert!(ui.screen().contains("앞부분만 · 파일 1/1"));
        assert!(ui.screen().contains(Changes::LEFT_OUT));
        ui.key(KeyCode::End, NONE);
    }
    assert!(ui.screen().contains("+ 긴 줄 긴 줄"), "{}", ui.screen());
    // There is none, and that does not look like a workspace without a change.
    ui.update(Update::Found(
        Ask::Changes,
        Found::Changes(Err(Text::new("git이\u{1b}[2J 없습니다"))),
    ));
    assert!(ui.screen().contains("git이␛[2J 없습니다"));
    assert!(!ui.screen().contains("바뀐 것이 없습니다"));
    // Nobody can be asked.
    ui.app.link_lost();
    ui.key(KeyCode::Esc, NONE);
    ui.ctrl('t');
    assert!(ui.screen().contains("연결이 끊겼습니다"));
}

#[test]
fn cp12_large_diff_cannot_be_read_to_the_end_of_a_file_or_line() {
    let mut ui = Ui::new(80, 24);
    ui.ctrl('t');
    ui.update(changes(&fixtures::large_diff(5, 100), None));
    assert!(
        ui.screen().contains("파일 1/5 · 추가 510줄 · 삭제 510줄"),
        "{}",
        ui.screen()
    );
    for file in 1..5 {
        ui.key(KeyCode::Tab, NONE);
        assert!(ui.rows()[2].contains(&format!("a/src/file{file}.rs")));
    }
    ui.key(KeyCode::BackTab, KeyModifiers::SHIFT);
    assert!(ui.rows()[2].contains("a/src/file3.rs"));
    ui.key(KeyCode::End, CTRL);
    assert!(ui.screen().contains("짧은 끝 4"), "{}", ui.screen());
    // A line of 8,000 characters comes in two pieces, and both are part of the added line.
    let mut presses = 0;
    while !ui.screen().contains("끝4") {
        ui.key(KeyCode::Right, NONE);
        presses += 1;
        assert!(presses < 2000, "{}", ui.screen());
    }
    ui.key(KeyCode::Home, CTRL);
    assert!(ui.rows()[2].contains("a/src/file0.rs"));
    ui.write("]]");
    assert_eq!(ui.rows()[2].trim_start().find("@@ -"), Some(0));
    ui.write("[");
    assert!(ui.rows()[2].contains("@@ -"));

    ui.key(KeyCode::Esc, NONE);
    ui.events([Event::Notice("대화로 돌아옴".into())]);
    assert!(ui.screen().contains("대화로 돌아옴"));
}

#[test]
fn cp12_mcp_panel_leaves_out_a_server_or_what_became_of_it() {
    let mut ui = Ui::new(80, 24);
    ui.write("/mcp");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Ask(Ask::Mcp)]);
    assert!(ui.screen().contains("읽는 중"), "{}", ui.screen());
    let mcp = |mcp: Mcp| Update::Found(Ask::Mcp, Found::Mcp(Ok(Box::new(mcp))));
    let known = fixtures::mcp();
    ui.update(mcp(Mcp {
        servers: Vec::new(),
        not_read: Vec::new(),
        ..known.clone()
    }));
    assert!(
        ui.screen().contains("MCP 서버가 없습니다"),
        "{}",
        ui.screen()
    );
    ui.events(fixtures::status());
    ui.update(mcp(known.clone()));
    // All of it, from the top to the end.
    let mut seen = ui.screen();
    while ui.screen().contains("아래로") {
        ui.key(KeyCode::PageDown, NONE);
        seen.push_str(&ui.screen());
    }
    for server in mcp_servers(&known, session_after(fixtures::status()).status()) {
        for words in [&server.name, &server.state, &server.how] {
            assert!(seen.contains(words.as_str()), "{words}:\n{seen}");
        }
        for tool in &server.tools {
            assert!(seen.contains(&tool.name), "{}:\n{seen}", tool.name);
        }
    }
    assert!(seen.contains(".cursor/mcp.json"), "{seen}");
    assert!(seen.contains("EPERM"), "{seen}");
}

/// The server names the place, and the user sees all that speaks for or against it before their
/// own browser goes there.
#[test]
fn cp22_sign_in_opens_without_the_users_word() {
    let mcp = |mcp: Mcp| Update::Found(Ask::Mcp, Found::Mcp(Ok(Box::new(mcp))));
    let card = "내 브라우저에서 로그인할까요?";
    let page = "https://login.example.com/authorize?state=0123456789abcdef";
    let mut ui = Ui::new(80, 24);
    ui.write("/mcp");
    ui.key(KeyCode::Enter, NONE);
    drop(ui.sent());
    // It opens nothing by itself, and asks for the next step.
    ui.update(mcp(fixtures::mcp_sign_in()));
    assert_eq!(ui.sent(), [Command::Ask(Ask::McpFollow(0))]);
    assert_eq!(ui.app.take_to_open(), None);
    assert!(!ui.screen().contains(card), "{}", ui.screen());

    // A yes that was typed before the card was on the screen, and an Enter too many.
    for code in [KeyCode::Enter, KeyCode::Char('y')] {
        ui.app.input(Input::Key(KeyEvent::new(code, NONE)));
    }
    ui.draw();
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.app.take_to_open(), None);
    let screen = ui.screen();
    for part in [
        card,
        "MCP 서버 notes",
        "https://login.example.com",
        "https://mcp.example.com/notes/mcp",
        "로그인 결과를 받는 곳",
        "https://auth.example.net",
        "notes.read notes.write offline_access",
        "저장소가 없습니다",
        "같은 서비스인지",
        "y 열기",
        "Esc 취소",
    ] {
        assert!(screen.contains(part), "{part}:\n{screen}");
    }
    ui.key(KeyCode::Esc, NONE);
    ui.write("y");
    assert_eq!(ui.app.take_to_open(), None);
    ui.key(KeyCode::Enter, NONE);
    // The same again changes nothing.
    ui.wait();
    ui.update(mcp(fixtures::mcp_sign_in()));
    ui.write("y");
    assert_eq!(ui.app.take_to_open().as_deref(), Some(page));
    // For a browser that did not open.
    assert!(ui.screen().contains(page), "{}", ui.screen());

    // The question does not outlive what it was about.
    ui.key(KeyCode::Enter, NONE);
    ui.update(mcp(fixtures::mcp_signed_out()));
    assert!(!ui.screen().contains(card), "{}", ui.screen());
    ui.write("y");
    assert_eq!(ui.app.take_to_open(), None);
    drop(ui.sent());

    // One that a low screen cuts off agrees to nothing.
    let mut low = Ui::new(80, 12);
    low.write("/mcp");
    low.key(KeyCode::Enter, NONE);
    low.update(mcp(fixtures::mcp_sign_in()));
    low.key(KeyCode::Enter, NONE);
    low.write("y");
    assert_eq!(low.app.take_to_open(), None);
    assert!(low.screen().contains("창을 키워야"), "{}", low.screen());

    // Signed out: Enter begins, and there is nothing to end.
    assert!(ui.screen().contains("로그인 필요"), "{}", ui.screen());
    ui.write("d");
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    let name = || Text::new("notes");
    assert_eq!(ui.sent(), [Command::Ask(Ask::McpSignIn(name()))]);
    // Signed in: Enter does nothing, and `d` ends it.
    ui.update(mcp(fixtures::mcp_signed_in()));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    ui.write("d");
    assert_eq!(ui.sent(), [Command::Ask(Ask::McpSignOut(name()))]);
}

#[test]
fn cp22_yes_from_before_the_card_opens_a_sign_in() {
    let mut ui = Ui::new(80, 24);
    ui.command("/mcp");
    let mcp = Box::new(fixtures::mcp_sign_in());
    ui.update(Update::Found(Ask::Mcp, Found::Mcp(Ok(mcp))));
    ui.sent();
    ui.key(KeyCode::Enter, NONE);
    ui.press_too_early(KeyCode::Char('y'));
    ui.key(KeyCode::Char('y'), NONE);
    let page = "https://login.example.com/authorize?state=0123456789abcdef";
    assert_eq!(ui.app.take_to_open().as_deref(), Some(page));
}

/// The list comes from inside, and what the user writes goes to the maker of the chosen model.
#[test]
fn cp30_another_model_comes_under_the_mark() {
    let mut ui = Ui::after(80, 24, fixtures::status());
    ui.command("/모델");
    ui.key(KeyCode::Down, NONE);
    let mut models = session_after(fixtures::status()).status().models.clone();
    models.rotate_left(1);
    ui.events([Event::Reported(Report::Models(models.clone()))]);
    ui.key(KeyCode::Enter, NONE);
    let opus = Order::Model("claude-opus-5-5".into());
    assert_eq!(ui.sent(), [Command::Order(opus)]);
    // It is gone, and the mark is on the one in use again.
    models.retain(|model| model.id.as_str() != "claude-opus-5-5");
    ui.events([Event::Reported(Report::Models(models))]);
    ui.key(KeyCode::Enter, NONE);
    let sonnet = Order::Model("claude-sonnet-4-6".into());
    assert_eq!(ui.sent(), [Command::Order(sonnet)]);
}
