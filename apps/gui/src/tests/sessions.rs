//! Names, deletion and search in the list of sessions, and words in the conversation.

use piecrust_client::approval::{Ending, Event as Decision};
use piecrust_client::attach::ATTACHED_MARK;
use piecrust_client::branching::prompts;
use piecrust_client::{Branch, Hit, Kept, KeptAnswer, SessionId, Weighed};
use piecrust_core::step;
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
    Update::Kept(Kept::Weigh(of(n)), KeptAnswer::Weighed(count.into()))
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
        let kept = |told: Option<u32>| Kept::Delete {
            id: of(3),
            told: told.into(),
        };
        assert_eq!(ui.sent(), [Command::Kept(kept(Some(0)))]);
        // There is more by now, and it is asked again.
        ui.update(Update::Kept(
            kept(Some(0)),
            KeptAnswer::Weighed(None.into()),
        ));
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
        told: Some(0).into(),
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
    let why = KeptAnswer::Refused(Text::new("실행 중인 세션은 지울 수 없습니다"));
    ui.update(Update::Kept(Kept::Weigh(of(1)), why));
    assert!(ui.shows("실행 중인 세션은 지울 수 없습니다"));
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
    all[2].running = true;
    ui.update(Update::Sessions(all));
    // The words in the row of one session.
    let words = |ui: &Ui, n: u64| {
        let elements = ui.window.elements();
        let row = elements.iter().find(|element| {
            let name = element.accessible_name.as_deref();
            element.role == "button"
                && name.is_some_and(|name| name.starts_with(&format!("질문 {n},")))
        });
        let under = format!("{}/", row.unwrap().path);
        let inside = elements
            .into_iter()
            .filter(|element| element.path.starts_with(&under));
        inside
            .filter_map(|element| element.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(words(&ui, 2), ["질문 2", "승인 대기 2"]);
    // Its process lives, and nobody has said that a run goes on.
    assert_eq!(words(&ui, 3), ["질문 3", "열려 있음"]);
    let names = ui.names("button");
    assert!(
        !names.iter().any(|name| name.contains("실행 중")),
        "{names:?}"
    );
    assert_eq!(words(&ui, 4), ["질문 4", "4분 전"]);
    // The open one is at work only while its run goes on, and no word of the agent says so.
    assert_eq!(words(&ui, 1), ["질문 1", "1분 전"]);
    ui.events(prompt("승인 대기 9"));
    ui.settle();
    assert_eq!(words(&ui, 1), ["질문 1", "실행 중"]);
    ui.events(message(&[Block::Answer("승인 대기 3".into())]));
    ui.events([Event::RunSettled]);
    ui.settle();
    assert_eq!(words(&ui, 1), ["질문 1", "1분 전"]);
}

const ON_MESSAGE: &str = "여기서 새 세션";
const WAITS: &str = "여는 중";
const TITLE: &str = "이전 대화에서 새 세션";
const FILES_STAY: &str = "그때 첨부한 파일은 함께 오지 않습니다";

/// Three messages of the user, the second of them with a file.
pub(super) fn three_prompts() -> Session {
    let second = format!("둘째 질문{ATTACHED_MARK}\n- /s/ro/attached/0/shot.png");
    let mut session = Session::default();
    for text in ["첫 질문", &second, "셋째 질문"] {
        step(&mut session, Event::UserMessage(text.to_owned()));
        step(&mut session, Event::Notice("사이".into()));
    }
    session
}

/// The button of the message at this place from the top.
pub(super) fn press_on_message(ui: &mut Ui, nth: usize) {
    let elements = ui.window.elements().into_iter();
    let mut buttons = elements.filter(|element| {
        element.accessible_name.as_deref() == Some(ON_MESSAGE) && !element.exiting
    });
    let [x, y, width, height] = buttons.nth(nth).unwrap().rect;
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    ui.window.pointer_move(x, y);
    ui.window.pointer_down(x, y);
    ui.window.pointer_up(x, y);
    ui.settle();
    // The place also asks which times that files were put back can be undone.
    assert_eq!(ui.sent(), [Command::Ask(Ask::WaysBack)]);
}

pub(super) fn requested(ui: &Ui) -> Branch {
    match &ui.sent()[..] {
        [Command::Ask(Ask::Branch(branch))] => branch.clone(),
        other => panic!("{other:?}"),
    }
}

pub(super) fn answered(branch: &Branch, answer: Result<&str, &str>) -> Update {
    let answer = match answer {
        Ok(_) => Ok(branch.id.clone()),
        Err(why) => Err(Text::new(why)),
    };
    Update::Found(Ask::Branch(branch.clone()), Found::Branch(answer))
}

fn opens(branch: &Branch) -> [Command; 2] {
    let open = Open::Existing(branch.id.to_string());
    [Command::ListSessions, Command::Open(open)]
}

pub(super) fn new_session_arrives(ui: &mut Ui, branch: &Branch) {
    ui.update(Update::Attached {
        id: branch.id.to_string(),
        workspace: Text::new("~/work"),
        folder: "/work".into(),
        session: Box::default(),
    });
    drop(ui.sent());
}

#[test]
fn cp21_gui_branch_is_before_another_message_than_the_one_pressed() {
    for size in [USUAL, SMALL] {
        let session = three_prompts();
        let prompts = prompts(&session);
        let mut ui = Ui::with(size, false, session);
        press_on_message(&mut ui, 1);
        assert_eq!(ui.names("alertdialog"), [TITLE]);
        for said in ["새 세션", "이 세션은 그대로", "파일은 바뀌지 않습니다"] {
            assert!(ui.shows(said), "{said}: {:?}", ui.texts());
        }
        assert_eq!(ui.sent(), []);
        ui.click("button", "대화만으로 새 세션");
        let asked = requested(&ui);
        assert_eq!((asked.before, asked.files), (prompts[1].before, None));
    }
}

#[test]
fn cp21_gui_branch_from_menu_or_command_takes_another_message_than_the_newest() {
    let mut ui = Ui::new(USUAL);
    ui.write("/갈라내기");
    ui.press(Key::Enter);
    assert!(ui.shows("아직 보낸 메시지가 없습니다") && ui.names("alertdialog").is_empty());

    let session = three_prompts();
    let newest = prompts(&session)[0].before;
    for menu in [true, false] {
        let mut ui = Ui::with(USUAL, false, session.clone());
        if menu {
            ui.choose("이전 대화에서 새 세션…");
        } else {
            ui.write("/갈라내기");
            ui.press(Key::Enter);
        }
        assert_eq!(ui.sent(), [Command::Ask(Ask::WaysBack)]);
        ui.click("button", "대화만으로 새 세션");
        assert_eq!(requested(&ui).before, newest);
    }
}

#[test]
fn cp21_gui_branch_opens_no_session_or_loses_the_message() {
    for size in [USUAL, SMALL] {
        let mut ui = Ui::with(size, false, three_prompts());
        press_on_message(&mut ui, 1);
        ui.click("button", "대화만으로 새 세션");
        let branch = requested(&ui);
        ui.update(answered(&branch, Ok("")));
        assert_eq!(ui.sent(), opens(&branch));
        assert!(ui.names("alertdialog").is_empty());
        new_session_arrives(&mut ui, &branch);
        assert_eq!(ui.window.state.draft(), "둘째 질문");
        assert!(ui.shows(FILES_STAY));
        // The link attaches again. The message is in the input once.
        new_session_arrives(&mut ui, &branch);
        assert_eq!(ui.window.state.draft(), "둘째 질문");
    }
}

#[test]
fn cp21_gui_new_session_does_not_say_that_it_opened() {
    const OPENED: &str = "앞의 대화로 새 세션을 열었습니다";
    // The newest message came with no file, the one before it with one.
    for (nth, draft, said) in [
        (2, "", OPENED),
        (2, "쓰던 글", "입력란에 넣지"),
        (1, "", FILES_STAY),
    ] {
        let mut ui = Ui::with(USUAL, false, three_prompts());
        ui.write(draft);
        press_on_message(&mut ui, nth);
        ui.click("button", "대화만으로 새 세션");
        let branch = requested(&ui);
        ui.update(answered(&branch, Ok("")));
        drop(ui.sent());
        new_session_arrives(&mut ui, &branch);
        assert!(ui.shows(said), "{said}: {:?}", ui.texts());
        assert_eq!(ui.shows(OPENED), said == OPENED, "{:?}", ui.texts());
    }
}

#[test]
fn cp21_gui_branch_overwrites_what_is_in_the_input() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    ui.write("쓰던 글");
    press_on_message(&mut ui, 1);
    ui.click("button", "대화만으로 새 세션");
    let branch = requested(&ui);
    ui.update(answered(&branch, Ok("")));
    drop(ui.sent());
    new_session_arrives(&mut ui, &branch);
    assert_eq!(ui.window.state.draft(), "쓰던 글");
    assert!(ui.shows("메시지를 입력란에 넣지 않았습니다") && !ui.shows(FILES_STAY));
}

#[test]
fn cp21_gui_refused_branch_is_not_seen_or_opens_something() {
    let mut ui = Ui::with(SMALL, false, three_prompts());
    press_on_message(&mut ui, 1);
    ui.click("button", "대화만으로 새 세션");
    let branch = requested(&ui);
    let why = "작업 중에는 갈라낼 수 없습니다. 멈춘 뒤에 다시 하세요";
    ui.update(answered(&branch, Err(why)));
    assert_eq!(ui.names("alertdialog"), [TITLE]);
    assert!(ui.shows(why), "{:?}", ui.texts());
    assert_eq!(ui.sent(), []);
    // It can be asked once more.
    ui.click("button", "대화만으로 새 세션");
    requested(&ui);
    assert!(!ui.shows(why));
}

#[test]
fn cp21_gui_second_press_branches_twice() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 0);
    ui.click("button", "대화만으로 새 세션");
    let branch = requested(&ui);
    ui.click("button", WAITS);
    ui.click("button", "닫기");
    press_on_message(&mut ui, 0);
    ui.click("button", WAITS);
    assert_eq!(ui.sent(), []);
    // It is the same request, and its answer is taken.
    ui.update(answered(&branch, Ok("")));
    assert_eq!(ui.sent(), opens(&branch));
}

#[test]
fn cp21_gui_branch_opens_over_what_the_user_went_on_to() {
    const LISTED: &str = "세션 목록";
    let ask = |ui: &mut Ui| {
        press_on_message(ui, 0);
        ui.click("button", "대화만으로 새 세션");
        requested(ui)
    };
    // Cancelled.
    let mut ui = Ui::with(USUAL, false, three_prompts());
    let branch = ask(&mut ui);
    ui.click("button", "닫기");
    ui.update(answered(&branch, Ok("")));
    assert_eq!(ui.sent(), [Command::ListSessions]);
    assert!(ui.shows(LISTED), "{:?}", ui.texts());

    // An approval covers the dialog.
    let mut ui = Ui::with(USUAL, false, three_prompts());
    let branch = ask(&mut ui);
    let (question, _) = &fixtures::questions()[0];
    ui.asks(question);
    assert!(!ui.names("alertdialog").contains(&TITLE.into()));
    ui.update(answered(&branch, Ok("")));
    assert_eq!(ui.sent(), [Command::ListSessions]);

    // In another session by now, which may drop the answer.
    let mut ui = Ui::with(USUAL, false, three_prompts());
    ask(&mut ui);
    ui.click("button", "닫기");
    ui.chord(Key::Command('n'), COMMAND);
    drop(ui.sent());
    ui.update(attached(4, "~/work", three_prompts()));
    drop(ui.sent());
    assert!(ui.shows(LISTED), "{:?}", ui.texts());
    // Nothing waits for that answer any more.
    ask(&mut ui);
}

#[test]
fn cp21_gui_branch_cannot_be_done_with_the_keyboard() {
    let mut ui = Ui::with(SMALL, false, three_prompts());
    // It is read after the message that it is about.
    let elements = ui.window.elements();
    let of = |what: &dyn Fn(&ElementInfo) -> bool| elements.iter().position(what).unwrap();
    let last = elements
        .iter()
        .rposition(|element| element.accessible_name.as_deref() == Some(ON_MESSAGE));
    assert!(Some(of(&|element| element.text.as_deref() == Some("셋째 질문"))) < last);
    let open = |ui: &mut Ui| {
        for _ in 0..50 {
            ui.press(Key::Tab);
            let elements = ui.window.elements().into_iter();
            let mut focused = elements.filter(|element| element.focused);
            if focused.any(|element| element.accessible_name.as_deref() == Some(ON_MESSAGE)) {
                ui.press(Key::Enter);
                assert_eq!(ui.names("alertdialog"), [TITLE]);
                assert_eq!(ui.sent(), [Command::Ask(Ask::WaysBack)]);
                return;
            }
        }
        panic!("no message button has the keyboard");
    };
    open(&mut ui);
    ui.press(Key::Escape);
    assert!(ui.names("alertdialog").is_empty());
    // Enter alone agrees to nothing.
    open(&mut ui);
    ui.press(Key::Enter);
    assert!(ui.names("alertdialog").is_empty());
    assert_eq!(ui.sent(), []);
    // Past the files, to the conversation only.
    open(&mut ui);
    ui.press(Key::Tab);
    ui.press(Key::Tab);
    ui.press(Key::Enter);
    requested(&ui);
}

#[test]
fn cp12_gui_menu_of_a_row_stands_alone() {
    for size in [USUAL, SMALL] {
        let mut ui = listed(size);
        // What stands where the button of the menu shows: the age, the dot or the count.
        let under = |ui: &mut Ui, n: u64| {
            let elements = ui.window.elements();
            let menu = format!("질문 {n} 메뉴");
            let button = elements
                .iter()
                .find(|element| element.accessible_name.as_deref() == Some(&menu))
                .unwrap();
            let [x, y, width, height] = button.rect;
            let inside = |rect: [f32; 4]| {
                let (cx, cy) = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
                cx > x && cx < x + width && cy > y && cy < y + height
            };
            let seen = elements.iter().filter(|element| {
                element.path != button.path
                    && !element.path.starts_with(&format!("{}/", button.path))
                    && element.rect[2] < width
                    && inside(element.rect)
                    && element.opacity > 0.0
            });
            let seen: Vec<_> = seen.map(|element| element.path.clone()).collect();
            ((x + width / 2.0, y + height / 2.0), seen)
        };
        for n in 0..4 {
            let n = n + 1;
            let ((x, y), _) = under(&mut ui, n);
            ui.window.pointer_move(x, y);
            ui.settle();
            assert_eq!(under(&mut ui, n).1, Vec::<String>::new(), "pointer {n}");
        }
        ui.window.pointer_move(1.0, 1.0);
        // Tab goes to the list, the arrows go through it.
        let focused = |ui: &mut Ui| {
            let elements = ui.window.elements();
            let row = elements.into_iter().find(|element| element.focused)?;
            let name = row.accessible_name?;
            (1..=8).find(|n| name.starts_with(&format!("질문 {n}, ")))
        };
        for _ in 0..40 {
            if focused(&mut ui).is_some() {
                break;
            }
            ui.press(Key::Tab);
        }
        let mut reached = Vec::new();
        for _ in 0..4 {
            ui.press(Key::Down);
            ui.settle();
            let n = focused(&mut ui).unwrap();
            assert_eq!(under(&mut ui, n).1, Vec::<String>::new(), "keyboard {n}");
            reached.push(n);
        }
        reached.dedup();
        assert_eq!(reached.len(), 4, "{reached:?}");
    }
}

/// Attached to a session in a folder of its own, which was made from `~/work`.
fn apart(ui: &mut Ui, number: u64, branch: &str) {
    let mut update = attached(number, APART, Session::default());
    if let Update::Attached { folder, .. } = &mut update {
        folder.chosen = "~/work".into();
        folder.branch = Some(Text::new(branch));
    }
    ui.update(update);
    drop(ui.sent());
}

const APART: &str = "~/.piecrust-work/parser-1a2b3c4d";
const BRANCH: &str = "piecrust/1a2b3c4d";
const MERGE: &str = "합치기 명령 복사";

#[test]
fn cp12_gui_folder_of_its_own_is_not_offered_or_starts_in_another_folder() {
    let open = [Command::Open(Open::Apart("~/work".into()))];
    for command in ["/전용 폴더에서 새 세션", "/worktree"] {
        let mut ui = Ui::new(USUAL);
        ui.write(command);
        ui.press(Key::Enter);
        assert_eq!(ui.sent(), open, "{command}");

        // One that has a folder of its own already is not where the next one is made from.
        let mut ui = Ui::new(USUAL);
        apart(&mut ui, 1, BRANCH);
        ui.write(command);
        ui.press(Key::Enter);
        assert_eq!(ui.sent(), open, "{command}");
    }
}

/// As Finder starts it. nextest gives every test a process of its own, so this moves no other.
#[test]
fn cp12_gui_folder_of_its_own_is_started_without_a_folder_of_the_user() {
    std::env::set_current_dir("/").unwrap();
    let mut ui = Ui::begin(USUAL, false, None);
    ui.update(Update::Sessions(Vec::new()));
    ui.sent();
    ui.click("textbox", "메시지");
    ui.write("/worktree");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    ui.window.resolve_file_dialog(None).unwrap();
    ui.settle();
    assert_eq!(ui.sent(), []);

    ui.write("/worktree");
    ui.press(Key::Enter);
    ui.window
        .resolve_file_dialog(Some("/work/a".into()))
        .unwrap();
    ui.settle();
    assert_eq!(ui.sent(), [Command::Open(Open::Apart("/work/a".into()))]);
    assert!(ui.shows("세션을 여는 중입니다"));
}

/// The first element with this name or these words, without what rune and Korean put in.
fn found(ui: &Ui, wanted: &str) -> Option<ElementInfo> {
    let mut shown = ui.window.elements().into_iter();
    shown.find(|element| {
        let words = element.text.as_ref().or(element.accessible_name.as_ref());
        !element.exiting
            && words.is_some_and(|words| {
                words.replace(['\u{2060}', '\u{2066}', '\u{2069}'], "") == wanted
            })
    })
}

#[test]
fn cp12_gui_branch_of_the_session_is_not_seen_beside_its_folder() {
    // Longer than the bar of any of these windows.
    let asked = "줄 나누기가 Windows 줄바꿈을 남기는 까닭을 찾고 테스트를 더해 줘 ".repeat(4);
    for size in [USUAL, SMALL, (480.0, 360.0)] {
        let mut ui = Ui::after(size, prompt(&asked));
        assert!(!ui.shows(BRANCH) && found(&ui, MERGE).is_none());
        let before = found(&ui, "더 보기").unwrap().rect;

        let mut session = Session::default();
        for event in prompt(&asked) {
            step(&mut session, event);
        }
        let mut update = attached(1, &format!("/a/long/way/to/{APART}"), session);
        if let Update::Attached { folder, .. } = &mut update {
            folder.branch = Some(Text::new(BRANCH));
        }
        ui.update(update);

        let more = found(&ui, "더 보기").unwrap().rect;
        assert_eq!(more, before, "{size:?}");
        let branch = found(&ui, BRANCH).unwrap().rect;
        let copy = found(&ui, MERGE).unwrap().rect;
        let [x, y, width, height] = branch;
        // Whole, as it is where there is room for everything.
        assert!(width > 90.0, "{size:?} {branch:?}");
        assert!(y > 0.0 && y + height < theme::BAR, "{size:?} {branch:?}");
        assert!(x + width <= copy[0], "{size:?} {branch:?} {copy:?}");
        assert!(copy[0] + copy[2] <= more[0], "{size:?} {copy:?} {more:?}");
        let middle = |[_, y, _, height]: [f32; 4]| y + height / 2.0;
        assert!((middle(branch) - middle(copy)).abs() <= 1.0, "{size:?}");
        assert!((middle(more) - middle(copy)).abs() <= 1.0, "{size:?}");
    }

    // Where there is spare room, the branch stands right beside the folder instead of being
    // pushed to the end of the bar.
    let mut ui = Ui::after(USUAL, prompt("짧은 질문"));
    let mut session = Session::default();
    for event in prompt("짧은 질문") {
        step(&mut session, event);
    }
    let mut update = attached(1, APART, session);
    if let Update::Attached { folder, .. } = &mut update {
        folder.branch = Some(Text::new(BRANCH));
    }
    ui.update(update);
    let name = found(&ui, "parser-1a2b3c4d").unwrap().rect;
    let branch = found(&ui, BRANCH).unwrap().rect;
    let gap = branch[0] - (name[0] + name[2]);
    assert!(
        (0.0..=theme::S2 + 1.0).contains(&gap),
        "folder {name:?} branch {branch:?} gap {gap}"
    );
}

#[test]
fn cp12_gui_merge_command_is_not_copied_or_only_by_the_pointer() {
    let command = format!("git merge {BRANCH}");
    let mut ui = Ui::new(USUAL);
    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    apart(&mut ui, 1, BRANCH);
    ui.click("button", MERGE);
    assert_eq!(clipboard.text().unwrap().as_str(), command);
    assert_eq!(ui.names("button").iter().filter(|n| *n == MERGE).count(), 0);
    assert!(found(&ui, "복사했습니다").is_some());

    clipboard.set_text("다른 글");
    let mut ui = Ui::new(SMALL);
    ui.window.use_clipboard(&clipboard);
    apart(&mut ui, 1, BRANCH);
    let reached = (0..40).any(|_| {
        ui.press(Key::Tab);
        let mut elements = ui.window.elements().into_iter();
        elements.any(|element| {
            element.focused
                && element.focus_visible
                && element.accessible_name.as_deref() == Some(MERGE)
        })
    });
    assert!(reached);
    ui.press(Key::Enter);
    assert_eq!(clipboard.text().unwrap().as_str(), command);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp21_gui_branch_that_a_shell_reads_as_more_than_a_name_can_be_copied() {
    for branch in [
        "piecrust/1a2b3c4d;id",
        "piecrust/$(id)123",
        "piecrust/1a2b",
        "main",
    ] {
        let mut ui = Ui::new(USUAL);
        apart(&mut ui, 1, branch);
        assert!(found(&ui, branch).is_some(), "{branch}: {:#?}", ui.texts());
        assert!(found(&ui, MERGE).is_none(), "{branch}");
    }
}

#[test]
fn cp21_gui_folder_of_its_own_is_deleted_without_saying_what_goes_with_it() {
    for size in [USUAL, SMALL] {
        let mut ui = listed(size);
        delete(&mut ui, 3);
        let mut lost = Weighed::from(Some(0));
        let folder = lost.folder.get_or_insert_default();
        (folder.changes, folder.repositories, folder.is_unfinished) = (Some(3), 2, true);
        ui.update(Update::Kept(Kept::Weigh(of(3)), KeptAnswer::Weighed(lost)));
        assert_eq!(ui.names("alertdialog"), ["이 세션을 지울까요?"]);
        let dialog = ui.texts().join("\n").replace('\u{2060}', "");
        for said in [
            "전용 폴더도 지웁니다",
            "커밋하지 않은 파일 3개",
            "다른 git 저장소 2개",
            "끝나지 않은 rebase",
        ] {
            assert!(dialog.contains(said), "{said}: {dialog}");
        }
        // Enter agrees to nothing.
        ui.press(Key::Enter);
        assert!(ui.names("alertdialog").is_empty());
        assert_eq!(ui.sent(), []);
    }
}
