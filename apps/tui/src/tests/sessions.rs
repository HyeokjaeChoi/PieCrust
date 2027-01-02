//! Names, deletion and search in the list of sessions, and words in the conversation.

use crossterm::event::KeyCode;
use piecrust_client::{Command, Hit, Kept, KeptAnswer, Open, SessionEntry, SessionId, Update};
use piecrust_core::{Block, Event, MessageEnd, Session, Text, step};
use piecrust_testkit::replay::{attached, entry, id};

use super::{NONE, Ui};

fn of(n: u64) -> SessionId {
    id(n).parse().unwrap()
}

fn list() -> Vec<SessionEntry> {
    let entry = |n| entry(n, "~/work", &format!("질문 {n}"), n, n == 1);
    (1..=4).map(entry).collect()
}

/// In the list, with the mark on the session `n` of [`list`].
fn at(n: u64) -> Ui {
    let mut ui = Ui::new(80, 24);
    ui.ctrl('s');
    ui.update(Update::Sessions(list()));
    for _ in 1..n {
        ui.key(KeyCode::Down, NONE);
    }
    ui.sent();
    ui
}

fn delete(n: u64) -> Ui {
    let mut ui = at(n);
    for key in [KeyCode::Tab, KeyCode::Right, KeyCode::Right, KeyCode::Enter] {
        ui.key(key, NONE);
    }
    assert_eq!(ui.sent(), [Command::Kept(Kept::Weigh(of(n)))]);
    ui
}

fn weighed(n: u64, count: Option<u32>) -> Update {
    Update::Kept(Kept::Weigh(of(n)), KeptAnswer::Weighed(count.into()))
}

#[test]
fn cp04_session_is_deleted_without_saying_what_is_lost() {
    let mut ui = delete(3);
    ui.update(weighed(3, Some(2)));
    let screen = ui.screen();
    for said in ["질문 3", "2개", "대화", "승인 기록", "되돌릴 수 없습니다"] {
        assert!(screen.contains(said), "{said}:\n{screen}");
    }
    // A key that was held down deletes nothing.
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    assert!(ui.screen().contains("질문 4"), "{}", ui.screen());

    let mut ui = delete(3);
    ui.update(weighed(3, Some(0)));
    assert!(!ui.screen().contains("commit"), "{}", ui.screen());
    let agree = |ui: &mut Ui, told| {
        ui.wait();
        ui.key(KeyCode::Down, NONE);
        ui.key(KeyCode::Enter, NONE);
        let kept = Kept::Delete {
            id: of(3),
            told: Option::into(told),
        };
        assert_eq!(ui.sent(), [Command::Kept(kept.clone())]);
        kept
    };
    // There is more by now, and it is asked again.
    let kept = agree(&mut ui, Some(0));
    ui.update(Update::Kept(kept, KeptAnswer::Weighed(None.into())));
    assert!(
        ui.screen().contains("확인하지 못했습니다"),
        "{}",
        ui.screen()
    );
    let kept = agree(&mut ui, None);
    let line = Text::new("남은 파일이 있습니다");
    ui.update(Update::Kept(kept, KeptAnswer::Deleted(vec![line])));
    assert_eq!(ui.sent(), [Command::ListSessions]);
    let mut left = list();
    left.remove(2);
    ui.update(Update::Sessions(left));
    let screen = ui.screen();
    assert!(
        !screen.contains("질문 3") && screen.contains("남은 파일이"),
        "{screen}"
    );
    // The mark is on the next one, and that one is what Enter opens.
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Open(Open::Existing(id(4)))]);
}

#[test]
fn cp04_session_that_was_deleted_stays_on_the_screen() {
    let mut ui = at(3);
    ui.update(attached(3, "~/work", Session::default()));
    ui.sent();
    let kept = Kept::Delete {
        id: of(3),
        told: Some(0).into(),
    };
    let line = Text::new("남은 파일이 있습니다");
    ui.update(Update::Kept(kept, KeptAnswer::Deleted(vec![line])));
    let new = Command::Open(Open::New("~/work".into()));
    assert_eq!(ui.sent(), [Command::ListSessions, new]);
    // What there is to say of the old one is there with the new one.
    ui.update(attached(4, "~/work", Session::default()));
    assert!(ui.screen().contains("남은 파일이"), "{}", ui.screen());
}

#[test]
fn cp04_question_whether_to_delete_comes_over_something_else() {
    let mut ui = delete(3);
    ui.key(KeyCode::Esc, NONE);
    ui.write("쓰던 글");
    ui.update(weighed(3, Some(0)));
    assert!(ui.screen().contains("쓰던 글"), "{}", ui.screen());
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Submit("쓰던 글".into())]);

    let mut ui = delete(1);
    let why = KeptAnswer::Refused(Text::new("실행 중인 세션은 지울 수 없습니다"));
    ui.update(Update::Kept(Kept::Weigh(of(1)), why));
    assert!(ui.screen().contains("실행 중인 세션은"), "{}", ui.screen());
}

#[test]
fn cp12_name_is_given_to_another_session_or_is_not_shown() {
    let mut ui = at(3);
    ui.key(KeyCode::Tab, NONE);
    ui.key(KeyCode::Enter, NONE);
    // What it is called now is there to be changed.
    ui.ctrl('u');
    ui.paste("새\n이름");
    ui.key(KeyCode::Enter, NONE);
    let name = "새 이름".to_owned();
    let kept = Kept::Rename { id: of(3), name };
    assert_eq!(ui.sent(), [Command::Kept(kept.clone())]);
    ui.update(Update::Kept(kept, KeptAnswer::Renamed));
    assert_eq!(ui.sent(), [Command::ListSessions]);
    let mut entries = list();
    entries[2].name = Some(Text::new("새 이름"));
    ui.update(Update::Sessions(entries));
    let screen = ui.screen();
    assert!(
        screen.contains("새 이름") && !screen.contains("질문 3"),
        "{screen}"
    );
    // Esc leaves the name, and not the page.
    ui.key(KeyCode::Tab, NONE);
    ui.key(KeyCode::Enter, NONE);
    ui.write("x");
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), []);
    assert!(ui.screen().contains("질문 4"), "{}", ui.screen());
}

/// A conversation in which "바늘" is in three places, one of them folded away.
fn haystack() -> Session {
    let mut session = Session::default();
    let answer = |text: &str| Event::MessageFinished {
        blocks: vec![Block::Answer(text.into())],
        end: MessageEnd::Complete,
    };
    let filler = "건초\n".repeat(40);
    let tool = Block::Tool {
        call: "1".into(),
        name: "bash".into(),
        input: "{}".into(),
    };
    for event in [
        Event::RunStarted,
        Event::MessageStarted,
        answer(&format!("첫 바늘\n{filler}")),
        Event::MessageStarted,
        Event::MessageFinished {
            blocks: vec![tool],
            end: MessageEnd::Complete,
        },
        Event::ToolOutput {
            call: "1".into(),
            output: format!("둘째 바늘\n{filler}"),
        },
        Event::MessageStarted,
        answer(&format!("셋째 바늘\n{filler}")),
        Event::RunSettled,
    ] {
        drop(step(&mut session, event));
    }
    session
}

#[test]
fn cp12_search_opens_another_session_or_another_place() {
    let mut ui = at(1);
    ui.write("바늘");
    ui.key(KeyCode::Enter, NONE);
    let search = Kept::Search("바늘".into());
    assert_eq!(ui.sent(), [Command::Kept(search.clone())]);
    let hits = |lines: &[(u64, Option<&str>)], unread| {
        let hit = |(n, line): &(u64, Option<&str>)| Hit {
            id: of(*n),
            line: line.map(Text::new),
        };
        let hits = lines.iter().map(hit).collect();
        KeptAnswer::Hits { hits, unread }
    };
    // The answer to other words is late.
    let other = Kept::Search("바".into());
    ui.update(Update::Kept(other, hits(&[(4, None)], 0)));
    assert!(ui.screen().contains("찾는 중"), "{}", ui.screen());
    let found = hits(&[(2, None), (3, Some("셋째 바늘"))], 5);
    ui.update(Update::Kept(search, found));
    let screen = ui.screen();
    for said in [
        "질문 2",
        "이름에 있습니다",
        "질문 3",
        "셋째 바늘",
        "5개는 끝까지",
    ] {
        assert!(screen.contains(said), "{said}:\n{screen}");
    }
    assert!(
        !screen.contains("질문 4") && !screen.contains("새 세션"),
        "{screen}"
    );
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Open(Open::Existing(id(3)))]);
    ui.update(attached(3, "~/work", haystack()));

    // From the last place up, unfolding what hides one, and around.
    let shows = |ui: &Ui, words: &str, number: &str| {
        let screen = ui.screen();
        assert!(
            screen.contains(words) && screen.contains(number),
            "{screen}"
        );
    };
    shows(&ui, "셋째 바늘", "3개 중 3번째");
    ui.key(KeyCode::Enter, NONE);
    shows(&ui, "둘째 바늘", "3개 중 2번째");
    ui.key(KeyCode::Up, NONE);
    shows(&ui, "첫 바늘", "3개 중 1번째");
    ui.key(KeyCode::Up, NONE);
    shows(&ui, "셋째 바늘", "3개 중 3번째");
    ui.key(KeyCode::Down, NONE);
    shows(&ui, "첫 바늘", "3개 중 1번째");
    ui.write("?");
    shows(&ui, "바늘?", "없습니다");
    // Esc closes it and stops nothing.
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), []);
    ui.write("/찾기");
    ui.key(KeyCode::Enter, NONE);
    ui.write("둘째");
    shows(&ui, "둘째 바늘", "1개 중 1번째");
}

#[test]
fn cp12_search_without_a_hit_starts_a_session() {
    let mut ui = at(1);
    ui.write("없는 말");
    ui.key(KeyCode::Enter, NONE);
    let search = Kept::Search("없는 말".into());
    assert_eq!(ui.sent(), [Command::Kept(search.clone())]);
    let hits = Vec::new();
    ui.update(Update::Kept(search, KeptAnswer::Hits { hits, unread: 0 }));
    assert!(
        ui.screen().contains("맞는 세션이 없습니다"),
        "{}",
        ui.screen()
    );
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.screen().contains("질문 4"), "{}", ui.screen());

    // With sessions that were not read to their end, the result still comes first, and both
    // sentences fit in 80 columns, however many there are.
    ui.write("다른 말");
    ui.key(KeyCode::Enter, NONE);
    let search = Kept::Search("다른 말".into());
    assert_eq!(ui.sent(), [Command::Kept(search.clone())]);
    let (hits, unread) = (Vec::new(), u32::MAX);
    ui.update(Update::Kept(search, KeptAnswer::Hits { hits, unread }));
    let both = "맞는 세션이 없습니다. 세션 4294967295개는 끝까지 찾아보지 못했습니다";
    assert!(ui.screen().contains(both), "{}", ui.screen());
}

/// Writes a path into the field that is open, over what stands there.
fn write_path(ui: &mut Ui, path: &str) {
    ui.ctrl('u');
    ui.write(path);
    ui.key(KeyCode::Enter, NONE);
}

fn export(n: u64, file: &str) -> Command {
    let file = file.to_owned();
    Command::Kept(Kept::Export { id: of(n), file })
}

#[test]
fn cp04_tui_export_is_written_without_saying_what_it_may_hold() {
    let mut ui = at(3);
    for key in [KeyCode::Tab, KeyCode::Right, KeyCode::Enter] {
        ui.key(key, NONE);
    }
    let screen = ui.screen();
    for said in ["~/질문 3.md", "비밀이 들어 있을 수 있습니다"] {
        assert!(screen.contains(said), "{said}:\n{screen}");
    }
    // Nothing is written before the user says where.
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [export(3, "~/질문 3.md")]);
    let kept = Kept::Export {
        id: of(3),
        file: "~/질문 3.md".into(),
    };
    let saved = KeptAnswer::Exported(Text::new("/Users/a/질문 3.md"));
    ui.update(Update::Kept(kept, saved));
    let screen = ui.screen();
    assert!(screen.contains("/Users/a/질문 3.md"), "{screen}");
    assert!(screen.contains("비밀"), "{screen}");
}

#[test]
fn cp12_tui_session_cannot_be_exported_or_imported_by_the_menu() {
    let mut ui = Ui::new(80, 24);
    ui.update(attached(2, "/work/project", Session::default()));
    ui.sent();
    ui.write("/export");
    ui.key(KeyCode::Enter, NONE);
    ui.update(Update::Sessions(list()));
    assert!(ui.screen().contains("~/질문 2.md"), "{}", ui.screen());
    ui.sent();
    write_path(&mut ui, "/tmp/a");
    assert_eq!(ui.sent(), [export(2, "/tmp/a")]);

    ui.key(KeyCode::Esc, NONE);
    ui.write("/import");
    ui.key(KeyCode::Enter, NONE);
    ui.update(Update::Sessions(list()));
    let screen = ui.screen();
    assert!(screen.contains("다시 실행하지 않고"), "{screen}");
    ui.sent();
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    write_path(&mut ui, "~/rollout.jsonl");
    let kept = Kept::Import {
        workspace: "/work/project".into(),
        file: "~/rollout.jsonl".into(),
    };
    assert_eq!(ui.sent(), [Command::Kept(kept.clone())]);
    ui.update(Update::Kept(kept, KeptAnswer::Imported(of(7))));
    let open = Command::Open(Open::Existing(id(7)));
    assert!(ui.sent().contains(&open), "{}", ui.screen());
}

/// The question comes by itself, while the user goes through the list with the same keys.
#[test]
fn cp04_keys_from_before_the_question_delete_a_session() {
    let mut ui = delete(3);
    ui.update(weighed(3, Some(2)));
    ui.key(KeyCode::Down, NONE);
    ui.press_too_early(KeyCode::Enter);
    ui.key(KeyCode::Enter, NONE);
    let kept = Kept::Delete {
        id: of(3),
        told: Some(2).into(),
    };
    assert_eq!(ui.sent(), [Command::Kept(kept)]);
}

/// Attached to a session with a folder of its own, on this branch.
fn apart(width: u16, branch: &str) -> Ui {
    let mut ui = Ui::begin(width, 24, Some(Open::Existing(id(1))));
    let workspace = "~/.piecrust-work/project-00000001";
    let mut update = attached(1, workspace, Session::default());
    if let Update::Attached { folder, .. } = &mut update {
        folder.branch = Some(Text::new(branch));
    }
    ui.update(update);
    ui
}

fn merge(ui: &mut Ui) -> Option<String> {
    ui.write("/merge");
    ui.key(KeyCode::Enter, NONE);
    ui.app.take_copied()
}

#[test]
fn cp12_folder_of_its_own_is_not_offered_or_starts_in_the_users_folder() {
    for command in ["/전용 폴더", "/worktree"] {
        let mut ui = Ui::new(80, 24);
        ui.write(command);
        ui.key(KeyCode::Enter, NONE);
        let open = Command::Open(Open::Apart("~/work".into()));
        assert_eq!(ui.sent(), [open], "{command}");
    }
}

#[test]
fn cp12_merge_command_is_not_copied_or_nothing_is_said_without_a_branch() {
    let mut ui = apart(80, "piecrust/1a2b3c4d");
    let copied = merge(&mut ui);
    assert_eq!(copied.as_deref(), Some("git merge piecrust/1a2b3c4d"));
    assert!(
        ui.screen().contains("복사를 요청했습니다"),
        "{}",
        ui.screen()
    );
    assert_eq!(ui.sent(), []);

    let mut ui = Ui::new(80, 24);
    assert_eq!(merge(&mut ui), None);
    let said = "전용 폴더를 쓰지 않습니다";
    assert!(ui.screen().contains(said), "{}", ui.screen());
}

#[test]
fn cp21_branch_that_a_shell_reads_as_more_than_a_name_is_copied() {
    for branch in [
        "piecrust/1a2b3c4d;id",
        "piecrust/$(id)123",
        "piecrust/1a2b",
        "main",
    ] {
        let mut ui = apart(80, branch);
        assert_eq!(merge(&mut ui), None, "{branch}");
        assert!(ui.screen().contains("아니어서"), "{}", ui.screen());
    }
}

#[test]
fn cp12_branch_of_the_session_is_not_seen_beside_its_folder() {
    for (width, shown) in [
        (100, "~/.piecrust-work/project-00000001 · piecrust/1a2b3c4d"),
        // The path is shortened, and then it goes.
        (60, "00000001 · piecrust/1a2b3c4d"),
        (40, "piecrust/1a2b3c4d"),
    ] {
        let ui = apart(width, "piecrust/1a2b3c4d");
        let header = &ui.rows()[0];
        assert!(header.contains(shown), "{header}");
        assert!(header.ends_with("샌드박스 안"), "{header}");
    }
}

#[test]
fn cp12_list_of_sessions_does_not_tell_the_branch_of_one() {
    for width in [100, 40] {
        let mut ui = Ui::new(width, 24);
        ui.ctrl('s');
        let mut own = entry(2, "~/.piecrust-work/project-00000002", "질문", 2, false);
        own.branch = Some(Text::new("piecrust/1a2b3c4d"));
        ui.update(Update::Sessions(vec![own]));
        let screen = ui.screen();
        assert!(screen.contains("piecrust/1a2b3c4d · "), "{screen}");
    }
}

/// Of another session only its process is known, and the open one may wait for its user.
#[test]
fn cp12_tui_idle_session_reads_as_if_it_worked() {
    let mut ui = Ui::new(80, 24);
    ui.ctrl('s');
    let entry = |n| entry(n, "~/work", &format!("질문 {n}"), n, true);
    ui.update(Update::Sessions((0..3).map(entry).collect()));
    assert!(!ui.screen().contains("실행 중"), "{}", ui.screen());
    assert_eq!(ui.screen().matches("열려 있음").count(), 2);
    ui.events([Event::RunStarted]);
    let rows = ui.rows();
    let works: Vec<_> = rows.iter().filter(|row| row.contains("실행 중")).collect();
    assert_eq!(works.len(), 1, "{rows:#?}");
    assert!(works[0].contains("지금 열린 세션"), "{rows:#?}");
}
