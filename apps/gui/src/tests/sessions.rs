//! Names, deletion and search in the list of sessions, and words in the conversation.

use piecrust_client::approval::{Ending, Event as Decision};
use piecrust_client::{Hit, Kept, KeptAnswer, SessionId};
use piecrust_testkit::fixtures::{call, message, prompt};

use super::*;
use crate::shared::kit::theme;
use crate::shared::kit::{
    DialogAnswer, ElementInfo, FileDialogKind, FileDialogOptions, SaveFileChoice,
};

fn of(n: u64) -> SessionId {
    id(n).parse().unwrap()
}

fn list() -> Vec<SessionEntry> {
    let entry = |n| entry(n, "~/work", &format!("질문 {n}"), n, n == 1);
    (1..=4).map(entry).collect()
}

fn listed(size: (f32, f32)) -> Ui {
    let mut ui = Ui::new(size);
    ui.update(Update::Sessions(list()));
    if size == SMALL {
        ui.chord(Key::Command('b'), COMMAND);
    }
    drop(ui.sent());
    ui
}

fn delete(ui: &mut Ui, n: u64) {
    ui.click("button", &format!("질문 {n} 메뉴"));
    ui.click("menuitem", "세션 지우기…");
    assert_eq!(ui.sent(), [Command::Kept(Kept::Weigh(of(n)))]);
}

fn weighed(n: u64, count: Option<u32>) -> Update {
    Update::Kept(Kept::Weigh(of(n)), KeptAnswer::Weighed(count))
}

#[test]
fn cp04_gui_session_is_deleted_without_saying_what_is_lost() {
    for size in [USUAL, SMALL] {
        let mut ui = listed(size);
        delete(&mut ui, 3);
        assert!(ui.shows("확인하는 중입니다"));
        ui.update(weighed(3, Some(2)));
        assert_eq!(ui.names("alertdialog"), ["이 세션을 지울까요?"]);
        let dialog = ui.texts().join("\n");
        for said in ["2개", "대화", "승인 기록", "되돌릴 수 없습니다"] {
            assert!(dialog.contains(said), "{said}: {dialog}");
        }
        // Enter agrees to nothing.
        ui.press(Key::Enter);
        assert!(ui.names("alertdialog").is_empty());
        assert_eq!(ui.sent(), []);

        delete(&mut ui, 3);
        ui.update(weighed(3, Some(0)));
        assert!(!ui.shows("commit"));
        ui.click("button", "지우기");
        let kept = |told| Kept::Delete { id: of(3), told };
        assert_eq!(ui.sent(), [Command::Kept(kept(Some(0)))]);
        // There is more by now, and it is asked again.
        ui.update(Update::Kept(kept(Some(0)), KeptAnswer::Weighed(None)));
        assert!(ui.shows("확인하지 못했습니다"));
        ui.click("button", "지우기");
        assert_eq!(ui.sent(), [Command::Kept(kept(None))]);
        let line = Text::new("남은 파일이 있습니다");
        ui.update(Update::Kept(kept(None), KeptAnswer::Deleted(vec![line])));
        assert_eq!(ui.sent(), [Command::ListSessions]);
        let mut left = list();
        left.remove(2);
        ui.update(Update::Sessions(left));
        assert!(!ui.shows("질문 3") && ui.shows("남은 파일이 있습니다"));
    }
}

#[test]
fn cp04_gui_session_that_was_deleted_stays_on_the_screen() {
    let mut ui = listed(WIDE);
    ui.update(attached(3, "~/work", Session::default()));
    drop(ui.sent());
    let kept = Kept::Delete {
        id: of(3),
        told: Some(0),
    };
    ui.update(Update::Kept(kept, KeptAnswer::Deleted(Vec::new())));
    let new = Command::Open(Open::New("~/work".into()));
    assert_eq!(ui.sent(), [Command::ListSessions, new]);
    ui.update(attached(4, "~/work", Session::default()));
    assert!(ui.shows("세션을 지웠습니다"));
}

#[test]
fn cp04_gui_question_whether_to_delete_comes_over_something_else() {
    let mut ui = listed(USUAL);
    delete(&mut ui, 3);
    ui.choose("도움말과 단축키");
    ui.update(weighed(3, Some(0)));
    assert!(ui.names("alertdialog").is_empty());
    ui.press(Key::Escape);
    assert!(ui.shows("세션을 지우지 않았습니다"));

    // The approval came first, and it came last.
    delete(&mut ui, 3);
    let (question, _) = &fixtures::questions()[0];
    ui.asks(question);
    ui.update(weighed(3, Some(0)));
    assert!(!ui.shows("이 세션을 지울까요?"));
    ui.update(Update::Approval(Decision::Ended {
        id: question.id.clone(),
        ending: Ending::Left,
    }));
    drop(ui.sent());
    delete(&mut ui, 3);
    ui.update(weighed(3, Some(0)));
    assert!(ui.shows("이 세션을 지울까요?"));
    ui.asks(question);
    assert!(!ui.shows("이 세션을 지울까요?"));
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp04_gui_refused_deletion_goes_unnoticed() {
    let mut ui = listed(SMALL);
    delete(&mut ui, 1);
    let why = KeptAnswer::Refused(Text::new("도는 세션은 지울 수 없습니다"));
    ui.update(Update::Kept(Kept::Weigh(of(1)), why));
    assert!(ui.shows("도는 세션은 지울 수 없습니다"));
    assert!(ui.names("alertdialog").is_empty());
}

#[test]
fn cp12_gui_name_is_given_to_another_session_or_is_not_shown() {
    let mut ui = listed(SMALL);
    // Without a mouse: the third session, its menu, and the first line there.
    ui.press(Key::Down);
    ui.press(Key::Down);
    ui.press(Key::Right);
    assert_eq!(
        ui.names("menuitem"),
        ["이름 바꾸기…", "내보내기…", "세션 지우기…"]
    );
    ui.press(Key::Enter);
    // What it is called now is there and is replaced.
    ui.write("새 이름");
    ui.press(Key::Enter);
    let name = "새 이름".to_owned();
    let kept = Kept::Rename { id: of(3), name };
    assert_eq!(ui.sent(), [Command::Kept(kept.clone())]);
    assert!(ui.names("dialog").is_empty());
    ui.update(Update::Kept(kept, KeptAnswer::Renamed));
    assert_eq!(ui.sent(), [Command::ListSessions]);
    let mut entries = list();
    entries[2].name = Some(Text::new("새 이름"));
    ui.update(Update::Sessions(entries));
    assert!(ui.shows("새 이름") && !ui.shows("질문 3"));

    // Esc leaves the name, and not the page. The keyboard is where it was.
    ui.press(Key::Right);
    ui.press(Key::Enter);
    ui.write("x");
    ui.press(Key::Escape);
    assert!(ui.names("dialog").is_empty() && ui.shows("질문 4"));
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Open(Open::Existing(id(3)))]);
}

/// A conversation in which "바늘" is in four places, two of them folded away and one of these in
/// a box that scrolls.
fn haystack() -> Session {
    let answer = |text: &str| message(&[Block::Answer(text.into())]);
    let filler = "건초\n\n".repeat(60);
    let mut events = prompt("찾아 줘");
    events.push(Event::RunStarted);
    events.extend(answer(&format!("첫 **바늘**\n\n{filler}")));
    let command = r#"{"command":"echo \"둘째 바늘\""}"#;
    events.extend(message(&[
        call("1", "bash", command),
        call("2", "bash", "{}"),
        call("3", "bash", "{}"),
    ]));
    for (call, output) in [
        ("1", format!("{filler}셋째 바늘\n{filler}")),
        ("2", String::new()),
        ("3", String::new()),
    ] {
        events.push(Event::ToolFinished {
            call: call.into(),
            output,
            failed: false,
        });
    }
    events.extend(answer(&format!("넷째 바늘\n\n{filler}")));
    events.push(Event::RunSettled);
    let mut session = Session::default();
    for event in events {
        drop(piecrust_core::step(&mut session, event));
    }
    session
}

/// The line with the place that the user is at. It has to be in sight.
fn here(ui: &Ui) -> Option<String> {
    let elements = ui.window.elements();
    let is_here = |element: &&ElementInfo| element.key.as_deref() == Some("found here");
    let mark = elements.iter().find(is_here)?;
    let [_, y, _, height] = mark.rect;
    // Below the bar of the window and above the input.
    assert!(y >= 48.0 && y + height <= ui.size.1 - 90.0, "{mark:#?}");
    let (path, _) = mark.path.rsplit_once('#')?;
    let around = elements.iter().find(|element| element.path == path)?;
    Some(around.text.as_ref()?.replace('\u{2060}', ""))
}

#[test]
fn cp12_gui_search_opens_another_session_or_another_place() {
    // A line that is the title is not said a second time.
    let mut ui = listed(USUAL);
    ui.click("textbox", "모든 세션에서 찾기");
    ui.write("질문");
    ui.press(Key::Enter);
    let hit = Hit {
        id: of(1),
        line: Some(Text::new("질문 1")),
    };
    let found = KeptAnswer::Hits {
        hits: vec![hit],
        unread: 0,
    };
    ui.update(Update::Kept(Kept::Search("질문".into()), found));
    let said = ui.texts().into_iter().filter(|text| text == "질문 1");
    assert_eq!(said.count(), 1, "{:#?}", ui.texts());

    let mut ui = listed(USUAL);
    ui.click("textbox", "모든 세션에서 찾기");
    ui.write("바늘");
    ui.press(Key::Enter);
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
    assert!(ui.shows("찾는 중") && ui.shows("질문 1"));
    let found = hits(&[(2, None), (3, Some("넷째 바늘"))], 5);
    ui.update(Update::Kept(search, found));
    for said in [
        "질문 2",
        "이름에 있습니다",
        "질문 3",
        "넷째 바늘",
        "5개는 끝까지",
    ] {
        assert!(ui.shows(said), "{said}: {:#?}", ui.texts());
    }
    assert!(!ui.shows("질문 4") && !ui.shows("질문 1"));
    // Enter goes on to the first one, and the arrow to the next.
    ui.press(Key::Enter);
    ui.press(Key::Down);
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Open(Open::Existing(id(3)))]);
    ui.update(attached(3, "~/work", haystack()));

    // From the last place up, unfolding what hides one, and around.
    let shows = |ui: &Ui, words: &str, number: &str| {
        let around = here(ui).unwrap_or_default();
        assert!(
            around.contains(words) && ui.shows(number),
            "{words}: {around}"
        );
    };
    shows(&ui, "넷째", "4개 중 4번째");
    ui.press(Key::Enter);
    shows(&ui, "셋째", "4개 중 3번째");
    ui.press(Key::Enter);
    shows(&ui, "둘째", "4개 중 2번째");
    ui.press(Key::Enter);
    shows(&ui, "첫", "4개 중 1번째");
    ui.press(Key::Enter);
    shows(&ui, "넷째", "4개 중 4번째");
    ui.chord(
        Key::Enter,
        Mods {
            shift: true,
            ..Mods::NONE
        },
    );
    shows(&ui, "첫", "4개 중 1번째");
    ui.write("?");
    assert!(ui.shows("없습니다") && here(&ui).is_none());
    // Esc closes it and stops nothing.
    drop(ui.sent());
    ui.press(Key::Escape);
    assert!(ui.names("search").is_empty());
    assert_eq!(ui.sent(), []);
    ui.chord(Key::Command('f'), COMMAND);
    ui.write("둘째");
    shows(&ui, "둘째", "1개 중 1번째");
    ui.press(Key::Escape);
    ui.write("/찾기");
    ui.press(Key::Enter);
    ui.write("셋째");
    shows(&ui, "셋째", "1개 중 1번째");
}

#[test]
fn cp12_gui_search_without_a_hit_has_no_way_back() {
    let mut ui = listed(USUAL);
    ui.click("textbox", "모든 세션에서 찾기");
    ui.write("없는 말");
    ui.press(Key::Enter);
    let search = Kept::Search("없는 말".into());
    assert_eq!(ui.sent(), [Command::Kept(search.clone())]);
    let hits = Vec::new();
    ui.update(Update::Kept(search, KeptAnswer::Hits { hits, unread: 0 }));
    assert!(ui.shows("맞는 세션이 없습니다") && !ui.shows("질문 4"));
    ui.press(Key::Escape);
    assert!(!ui.shows("맞는 세션이 없습니다") && ui.shows("질문 4"));
    assert_eq!(ui.sent(), []);

    // Nothing in those that were read through, and not all were.
    ui.click("textbox", "모든 세션에서 찾기");
    ui.write("없는 말");
    ui.press(Key::Enter);
    let search = Kept::Search("없는 말".into());
    let hits = Vec::new();
    ui.update(Update::Kept(search, KeptAnswer::Hits { hits, unread: 2 }));
    assert!(ui.shows("맞는 세션이 없습니다. 세션 2개는 끝까지 찾아보지 못했습니다"));
}

/// Plays the dialog of the system: says what it was asked for, and chooses this path or closes it.
fn dialog(ui: &mut Ui, chosen: Option<&str>) -> (FileDialogKind, FileDialogOptions) {
    let core = ui.window.core_mut();
    let (dialog, kind, _, options) = core.take_file_dialog().expect("a dialog");
    let path = chosen.map(std::path::PathBuf::from);
    let answer = match kind {
        FileDialogKind::Save => DialogAnswer::Saved(path.map(|path| SaveFileChoice {
            path,
            filter_index: None,
        })),
        _ => DialogAnswer::Single(path),
    };
    core.answer_file_dialog(dialog, Ok(answer));
    ui.settle();
    (kind, options)
}

#[test]
fn cp04_gui_export_is_written_where_the_user_did_not_say() {
    let mut ui = listed(WIDE);
    let ask = |ui: &mut Ui| {
        ui.click("button", "질문 3 메뉴");
        ui.click("menuitem", "내보내기…");
        assert_eq!(ui.sent(), []);
    };
    ask(&mut ui);
    let (kind, options) = dialog(&mut ui, None);
    assert_eq!(kind, FileDialogKind::Save);
    assert_eq!(options.file_name.as_deref(), Some("질문 3.md"));
    let message = options.message.unwrap_or_default();
    assert!(message.contains("비밀"), "{message}");
    assert_eq!(ui.sent(), []);

    ask(&mut ui);
    dialog(&mut ui, Some("/Users/a/x.md"));
    let kept = Kept::Export {
        id: of(3),
        file: "/Users/a/x.md".into(),
    };
    assert_eq!(ui.sent(), [Command::Kept(kept.clone())]);
    let saved = KeptAnswer::Exported(Text::new("/Users/a/x.md"));
    ui.update(Update::Kept(kept, saved));
    assert!(ui.shows("저장했습니다") && ui.shows("/Users/a/x.md"));
}

#[test]
fn cp12_gui_conversation_of_another_tool_is_imported_and_opened() {
    for size in [USUAL, SMALL] {
        let mut ui = Ui::new(size);
        ui.choose("대화 가져오기…");
        let (kind, _) = dialog(&mut ui, Some("/Users/a/rollout.jsonl"));
        assert_eq!(kind, FileDialogKind::Open);
        let kept = Kept::Import {
            workspace: "~/work".into(),
            file: "/Users/a/rollout.jsonl".into(),
        };
        assert_eq!(ui.sent(), [Command::Kept(kept.clone())]);
        ui.update(Update::Kept(kept.clone(), KeptAnswer::Imported(of(7))));
        let open = Command::Open(Open::Existing(id(7)));
        assert!(ui.sent().contains(&open));
        let refused = KeptAnswer::Refused(Text::new("대화를 찾지 못했습니다"));
        ui.update(Update::Kept(kept, refused));
        assert!(ui.shows("대화를 찾지 못했습니다"));
    }
}

/// The form of the sign and the words of the name tell it too.
#[test]
fn cp12_gui_state_of_a_session_is_told_by_colour_only() {
    let mut ui = Ui::new(WIDE);
    ui.update(attached(1, "~/work", Session::default()));
    let mut all = list();
    all[1].running = true;
    all[1].approvals = 2;
    ui.update(Update::Sessions(all));
    // The signs of one row: its size and its words.
    let signs = |ui: &Ui, state: &str| {
        let elements = ui.window.elements();
        let row = elements.iter().find(|element| {
            let name = element.accessible_name.as_deref();
            element.role == "button" && name.is_some_and(|name| name.contains(state))
        });
        let under = format!("{}/", row.expect(state).path);
        let inside = elements
            .into_iter()
            .filter(|element| element.path.starts_with(&under));
        inside
            .map(|element| (element.rect[2], element.rect[3], element.text))
            .collect::<Vec<_>>()
    };
    let dot = |(width, height, text): &(f32, f32, Option<String>)| {
        (*width, *height) == (theme::LIVE, theme::LIVE) && text.is_none()
    };
    let pill = |(width, height, text): &(f32, f32, Option<String>)| {
        *width >= theme::PILL && *height == theme::PILL && text.is_none()
    };
    let count = |(_, _, text): &(f32, f32, Option<String>)| text.as_deref() == Some("2");

    let running = signs(&ui, "질문 1, 지금 열린 세션, 실행 중");
    let waiting = signs(&ui, "질문 2, 승인 대기 2");
    let ended = signs(&ui, "질문 3, 끝남");
    assert!(
        running.iter().any(dot) && !running.iter().any(pill),
        "{running:?}"
    );
    assert!(
        waiting.iter().any(pill) && waiting.iter().any(count),
        "{waiting:?}"
    );
    assert!(!waiting.iter().any(dot), "{waiting:?}");
    assert!(
        !ended.iter().any(dot) && !ended.iter().any(pill),
        "{ended:?}"
    );
}
