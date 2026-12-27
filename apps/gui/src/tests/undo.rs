//! Putting files back from the place where a session is branched, and undoing that.

use piecrust_client::points::{At, Effect, Listed, Look, Mark, Restore, WAY_BACK, WaysBack};
use piecrust_client::{Ask, Command, Found, Open, SessionId, Update};
use piecrust_core::{Event, FilePath, Source, Text};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::{attached, id};

use super::sessions::{answered, new_session_arrives, press_on_message, requested, three_prompts};
use super::*;

const FILES_TOO: &str = "파일도 되돌리기";
const ONLY: &str = "대화만으로 새 세션";
const THREE: &str = "파일 3개 되돌리고 새 세션";
const THREE_BACK: &str = "파일 3개를 되돌리기 전으로";
const TITLE: &str = "이전 대화에서 새 세션";
const PUTTING: &str = "되돌리는 중";
const UNDO: &str = "되돌리기 취소";
const WAY: &str = "1분 전 · 파일 3개 · 30일 남음";
const OTHERS: &str = "이전 내용으로 · Cargo.lock";
const STAYS: &str = "그대로 둡니다 · docs/latest";
const CHOSEN: [&str; 3] = ["src/parser.rs", "src/lines.rs", "tests/windows.txt"];
const CONFIRMS: [&str; 4] = [
    "에이전트가 일하는 동안 사용자가 고친 파일도 이 목록에 있을 수 있습니다.",
    "이 세션은 실행 중인 작업, 터미널과 함께 끝납니다.",
    "커밋과 이미 밖으로 나간 것은 되돌리지 않습니다.",
    "지금 파일은 30일 동안 남아, 되돌리기를 취소할 수 있습니다.",
];

fn asked_points(ui: &Ui) -> At {
    match &ui.sent()[..] {
        [Command::Ask(Ask::Points(at))] => *at,
        other => panic!("{other:?}"),
    }
}

fn looked(at: At, look: Result<Look, &str>) -> Update {
    let found = Found::Points(at, look.map_err(Text::new));
    Update::Found(Ask::Points(at), found)
}

fn ways(ways: WaysBack) -> Update {
    Update::Found(Ask::WaysBack, Found::WaysBack(Ok(ways)))
}

/// Opens the place on the second message and asks for its files.
fn list(ui: &mut Ui) -> At {
    press_on_message(ui, 1);
    ui.click("button", FILES_TOO);
    asked_points(ui)
}

/// The same, with the list there.
fn listed(ui: &mut Ui) -> At {
    let at = list(ui);
    ui.update(looked(at, Ok(fixtures::look())));
    at
}

/// The list of the way back that is used last.
fn listed_way(ui: &mut Ui) {
    press_on_message(ui, 1);
    ui.update(ways(fixtures::ways_back()));
    ui.click("button", WAY);
    let at = asked_points(ui);
    assert_eq!(at, At::Restore(4));
    ui.update(looked(at, Ok(fixtures::look())));
}

fn paths(files: &Restore) -> Vec<&str> {
    files.files.iter().map(FilePath::as_str).collect()
}

fn taken_back(ui: &Ui) -> (u64, Restore) {
    match &ui.sent()[..] {
        [Command::Ask(Ask::TakeBack { run, files })] => (*run, files.clone()),
        other => panic!("{other:?}"),
    }
}

fn take_back_answer(run: u64, files: Restore, session: u64) -> Update {
    let ask = Ask::TakeBack { run, files };
    let session = SessionId::new(session);
    Update::Found(ask, Found::TakeBack(Ok(session)))
}

fn open(session: impl ToString) -> Command {
    Command::Open(Open::Existing(session.to_string()))
}

#[test]
fn cp21_gui_file_that_the_tools_did_not_change_is_chosen_or_sent_unasked() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed(&mut ui);
    ui.click("button", THREE);
    let asked = requested(&ui);
    let files = asked.files.unwrap();
    assert_eq!(paths(&files), CHOSEN);
    let look = fixtures::look();
    assert_eq!((files.then, files.now), (look.then, look.now));

    // The user can choose it.
    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed(&mut ui);
    ui.click("checkbox", OTHERS);
    ui.click("button", "파일 4개 되돌리고 새 세션");
    let files = requested(&ui).files.unwrap();
    assert!(paths(&files).contains(&"Cargo.lock"), "{files:?}");
}

#[test]
fn cp21_gui_file_that_stays_can_be_chosen() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed(&mut ui);
    assert!(ui.shows("링크는 되돌리지 않습니다"));
    assert!(ui.shows("이름을 보일 수 없는 파일 1개는 그대로 둡니다"));
    ui.click("checkbox", STAYS);
    ui.click("button", THREE);
    assert_eq!(paths(&requested(&ui).files.unwrap()), CHOSEN);
}

#[test]
fn cp21_gui_putting_back_is_offered_with_nothing_chosen() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed(&mut ui);
    for path in ["이전 내용으로 · src/parser.rs", "지워집니다 · src/lines.rs"] {
        ui.click("checkbox", path);
    }
    ui.click("checkbox", "다시 생깁니다 · tests/windows.txt");
    let buttons = ui.names("button");
    assert!(
        !buttons.iter().any(|name| name.contains("되돌리고")),
        "{buttons:?}"
    );
    ui.click("button", ONLY);
    assert_eq!(requested(&ui).files, None);
}

#[test]
fn cp21_gui_list_that_is_read_refused_or_empty_is_not_said() {
    let why = "이 메시지의 파일은 담아 두지 못했습니다";
    let empty = Look {
        files: Vec::new(),
        nameless: 0,
        ..fixtures::look()
    };
    for (look, said) in [(Err(why), why), (Ok(empty), "되돌릴 파일이 없습니다")] {
        let mut ui = Ui::with(SMALL, false, three_prompts());
        let at = list(&mut ui);
        assert!(ui.shows("되돌릴 파일을 읽는 중입니다"), "{:?}", ui.texts());
        ui.update(looked(at, look));
        assert!(ui.shows(said), "{said}: {:?}", ui.texts());
        assert!(!ui.shows("읽는 중") && !ui.shows(CONFIRMS[0]));
        // Without the files it still works.
        ui.click("button", ONLY);
        assert_eq!(requested(&ui).files, None);
    }
}

#[test]
fn cp21_gui_old_session_is_not_ended_before_the_new_one_opens() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed(&mut ui);
    ui.click("button", THREE);
    let branch = requested(&ui);
    ui.update(answered(&branch, Ok("")));
    let order = [Command::ListSessions, Command::End, open(&branch.id)];
    assert_eq!(ui.sent(), order);
    new_session_arrives(&mut ui, &branch);
    assert_eq!(ui.window.state.draft(), "둘째 질문");
}

#[test]
fn cp21_gui_list_of_another_message_or_way_is_shown_as_this_one() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    let first = list(&mut ui);
    ui.click("button", "닫기");
    press_on_message(&mut ui, 2);
    ui.click("button", FILES_TOO);
    drop(ui.sent());
    ui.update(looked(first, Ok(fixtures::look())));
    assert!(ui.shows("읽는 중"), "{:?}", ui.texts());
    assert!(ui.names("checkbox").is_empty());

    ui.click("button", "닫기");
    press_on_message(&mut ui, 1);
    ui.update(ways(fixtures::ways_back()));
    ui.click("button", WAY);
    drop(ui.sent());
    ui.update(looked(At::Restore(2), Ok(fixtures::look())));
    ui.update(looked(first, Ok(fixtures::look())));
    assert!(ui.names("checkbox").is_empty());
}

#[test]
fn cp21_gui_closed_place_keeps_its_list() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    let at = listed(&mut ui);
    ui.click("button", "닫기");
    assert_eq!(list(&mut ui), at);
    assert!(ui.names("checkbox").is_empty() && ui.shows("읽는 중"));
}

#[test]
fn cp21_gui_confirmation_is_out_of_sight_when_its_button_is_there() {
    let mut long = fixtures::look();
    long.files = (0..40)
        .map(|number| Listed {
            path: FilePath::new(&format!("src/generated/module_{number}.rs")).unwrap(),
            effect: Effect::Changes,
            mark: Mark::Chosen,
        })
        .collect();
    for size in [SMALL, USUAL] {
        let mut ui = Ui::with(size, false, three_prompts());
        let at = list(&mut ui);
        ui.update(looked(at, Ok(long.clone())));
        // Nothing is left out without a word.
        assert_eq!(ui.names("checkbox").len(), 40);
        let elements = ui.window.elements();
        let is = |wanted: &str| {
            let found = elements.iter().find(|element| {
                let said = element.text.as_ref().or(element.accessible_name.as_ref());
                said.is_some_and(|said| said.replace('\u{2060}', "") == wanted)
            });
            found.unwrap_or_else(|| panic!("{wanted}")).rect
        };
        let [_, top, _, height] = elements
            .iter()
            .find(|element| element.role == "alertdialog")
            .unwrap()
            .rect;
        let confirm = "파일 40개 되돌리고 새 세션";
        for wanted in CONFIRMS.into_iter().chain([confirm, "닫기", ONLY]) {
            let [_, y, _, h] = is(wanted);
            let inside = y >= top && y + h <= top + height && y + h <= size.1;
            assert!(
                inside,
                "{wanted} at {y}+{h} of {size:?}, dialog {top}+{height}"
            );
        }
    }
}

#[test]
fn cp21_gui_way_back_cannot_be_taken() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 1);
    ui.update(ways(fixtures::ways_back()));
    for said in [
        UNDO,
        "되돌리기 전의 파일이 3.0 MiB를 씁니다",
        "2일 전 · 파일 1개",
    ] {
        assert!(ui.shows(said), "{said}: {:?}", ui.texts());
    }
    ui.click("button", "닫기");

    listed_way(&mut ui);
    assert!(CONFIRMS.iter().all(|said| ui.shows(said)));
    assert!(!ui.names("button").contains(&ONLY.into()));
    ui.click("button", THREE_BACK);
    let (run, files) = taken_back(&ui);
    assert_eq!((run, paths(&files)), (4, CHOSEN.to_vec()));
    ui.update(take_back_answer(run, files, 5));
    let order = [Command::ListSessions, Command::End, open(id(5))];
    assert_eq!(ui.sent(), order);
    ui.update(attached(5, "~/work", piecrust_core::Session::default()));
    assert_eq!(ui.window.state.draft(), "");
}

#[test]
fn cp21_gui_take_back_to_the_own_session_opens_instead_of_restarting() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed_way(&mut ui);
    ui.click("button", THREE_BACK);
    let (run, files) = taken_back(&ui);
    ui.update(take_back_answer(run, files, 9));
    assert_eq!(ui.sent(), [Command::ListSessions, Command::Restart]);
}

#[test]
fn cp21_gui_no_way_back_is_still_shown_as_a_place() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 1);
    ui.update(ways(WaysBack::default()));
    assert!(!ui.shows(UNDO) && !ui.shows("씁니다"), "{:?}", ui.texts());
}

#[test]
fn cp21_gui_way_back_of_a_conversation_without_messages_cannot_be_reached() {
    // As after putting back what the first message led to.
    let mut ui = Ui::new(USUAL);
    ui.choose("이전 대화에서 새 세션…");
    assert_eq!(ui.sent(), [Command::Ask(Ask::WaysBack)]);
    ui.update(ways(WaysBack::default()));
    assert!(ui.names("alertdialog").is_empty() && ui.shows("아직 보낸 메시지가 없습니다"));

    ui.choose("이전 대화에서 새 세션…");
    ui.update(ways(fixtures::ways_back()));
    assert_eq!(ui.names("alertdialog"), [UNDO]);
    ui.click("button", WAY);
    assert_eq!(
        ui.sent().last(),
        Some(&Command::Ask(Ask::Points(At::Restore(4))))
    );
}

#[test]
fn cp21_gui_second_confirm_puts_the_files_back_twice() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed(&mut ui);
    ui.click("button", THREE);
    requested(&ui);
    ui.click("button", PUTTING);
    ui.click("button", ONLY);
    assert_eq!(ui.sent(), []);

    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed_way(&mut ui);
    ui.click("button", THREE_BACK);
    taken_back(&ui);
    ui.click("button", PUTTING);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp21_gui_late_yes_ends_a_session_that_the_user_stayed_in() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed(&mut ui);
    ui.click("button", THREE);
    let branch = requested(&ui);
    ui.click("button", "닫기");
    ui.update(answered(&branch, Ok("")));
    assert_eq!(ui.sent(), [Command::ListSessions]);
    assert!(ui.shows("파일은 아직 그대로입니다"), "{:?}", ui.texts());

    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed_way(&mut ui);
    ui.click("button", THREE_BACK);
    let (run, files) = taken_back(&ui);
    ui.click("button", "닫기");
    ui.update(take_back_answer(run, files, 9));
    assert_eq!(ui.sent(), [Command::ListSessions]);
    assert!(ui.shows("파일은 아직 그대로입니다"), "{:?}", ui.texts());
}

#[test]
fn cp21_gui_list_of_files_stays_over_an_approval() {
    let mut ui = Ui::with(SMALL, false, three_prompts());
    listed(&mut ui);
    let (question, _) = &fixtures::questions()[0];
    ui.asks(question);
    assert!(!ui.names("alertdialog").contains(&TITLE.into()));
    assert!(ui.names("checkbox").is_empty() && !ui.shows(CONFIRMS[0]));
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp21_gui_list_of_files_agrees_to_something_with_enter_alone() {
    let mut ui = Ui::with(SMALL, false, three_prompts());
    press_on_message(&mut ui, 1);
    for _ in 0..10 {
        ui.press(Key::Tab);
        let elements = ui.window.elements().into_iter();
        let mut focused = elements.filter(|element| element.focused);
        if focused.any(|element| element.accessible_name.as_deref() == Some(FILES_TOO)) {
            break;
        }
    }
    ui.press(Key::Enter);
    let at = asked_points(&ui);
    ui.update(looked(at, Ok(fixtures::look())));
    ui.press(Key::Enter);
    assert!(ui.names("alertdialog").is_empty());
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp21_gui_lost_link_leaves_a_request_that_blocks_the_next() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 1);
    ui.click("button", ONLY);
    let branch = requested(&ui);
    ui.lose_link();
    assert!(ui.names("alertdialog").is_empty());
    assert!(ui.shows("세션 목록에 있습니다"), "{:?}", ui.texts());
    ui.click("button", "다시 연결");
    ui.update(attached(9, "~/work", three_prompts()));
    drop(ui.sent());
    // Nothing waits for the answer of before.
    ui.update(answered(&branch, Ok("")));
    assert_eq!(ui.sent(), []);
    press_on_message(&mut ui, 1);
    ui.click("button", ONLY);
    requested(&ui);
}

#[test]
fn cp21_gui_refusal_after_the_place_was_closed_is_not_seen() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 1);
    ui.click("button", ONLY);
    let branch = requested(&ui);
    ui.click("button", "닫기");
    let why = "작업 중에는 갈라낼 수 없습니다. 멈춘 뒤에 다시 하세요";
    ui.update(answered(&branch, Err(why)));
    assert!(ui.shows(why) && ui.names("alertdialog").is_empty());
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp21_gui_file_name_is_drawn_with_what_changes_how_it_reads() {
    // Code in the sandbox names files, and the user consents to a list of these names.
    let path = FilePath::new("src/a\u{202e}txt.\nrs").unwrap();
    let mut look = fixtures::look();
    look.files = vec![Listed {
        path: path.clone(),
        effect: Effect::Changes,
        mark: Mark::Chosen,
    }];
    let mut ui = Ui::with(USUAL, false, three_prompts());
    let at = list(&mut ui);
    ui.update(looked(at, Ok(look)));
    let elements = ui.window.elements();
    let said = elements
        .iter()
        .flat_map(|element| [&element.text, &element.accessible_name])
        .flatten();
    let names: Vec<_> = said.filter(|said| said.contains("src/a")).collect();
    assert!(!names.is_empty());
    for name in names {
        assert!(!name.contains(['\u{202e}', '\n']), "{name:?}");
    }
    ui.click("button", "파일 1개 되돌리고 새 세션");
    assert_eq!(requested(&ui).files.unwrap().files, [path]);
}

#[test]
fn cp21_gui_place_does_not_say_where_its_information_is_from() {
    let count = |ui: &Ui, source: Source| {
        let texts = ui.texts();
        texts.iter().filter(|text| *text == source.label()).count()
    };
    // The message is from inside, the lists are found outside.
    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 1);
    assert_eq!(
        (count(&ui, Source::Inside), count(&ui, Source::Outside)),
        (1, 0)
    );
    ui.update(ways(fixtures::ways_back()));
    assert_eq!(
        (count(&ui, Source::Inside), count(&ui, Source::Outside)),
        (1, 1)
    );
    // The mark of the panels, which tells all of it to who asks.
    let notes = ui.names("note");
    for source in [Source::Inside, Source::Outside] {
        assert!(notes.iter().any(|note| note == source.words()), "{notes:?}");
    }
    ui.click("button", FILES_TOO);
    let at = asked_points(&ui);
    ui.update(looked(at, Ok(fixtures::look())));
    assert_eq!(
        (count(&ui, Source::Inside), count(&ui, Source::Outside)),
        (1, 1)
    );
    ui.click("button", "닫기");

    listed_way(&mut ui);
    assert_eq!(
        (count(&ui, Source::Inside), count(&ui, Source::Outside)),
        (0, 1)
    );
}

#[test]
fn cp21_gui_way_back_reads_as_a_title_in_the_middle_of_a_button() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 1);
    ui.update(ways(fixtures::ways_back()));
    ui.settle();
    let elements = ui.window.elements();
    let row = elements
        .iter()
        .find(|element| element.accessible_name.as_deref() == Some(WAY))
        .unwrap();
    let under = format!("{}/", row.path);
    let words = elements
        .iter()
        .find(|element| element.path.starts_with(&under) && element.text.is_some())
        .unwrap();
    let left = words.rect[0] - row.rect[0];
    assert!((left - crate::shared::kit::theme::S2).abs() < 0.5, "{left}");
}

#[test]
fn cp21_gui_files_below_the_edge_of_the_list_are_missed() {
    let mut long = fixtures::look();
    long.files = (0..40)
        .map(|number| Listed {
            path: FilePath::new(&format!("src/generated/module_{number}.rs")).unwrap(),
            effect: Effect::Changes,
            mark: Mark::Chosen,
        })
        .collect();
    for size in [SMALL, USUAL] {
        let mut ui = Ui::with(size, false, three_prompts());
        let at = list(&mut ui);
        ui.update(looked(at, Ok(long.clone())));
        ui.settle();
        let elements = ui.window.elements();
        let list = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("files"))
            .unwrap();
        let [x, y, width, height] = list.rect;
        // A thumb at the right edge of the list, without a pointer or a turn of the wheel.
        let bar = ui.window.instances.iter().any(|instance| {
            let [left, top, wide, tall] = instance.rect;
            let edge = left >= x + width - 14.0 && left + wide <= x + width + 0.5;
            edge && wide <= 10.0 && tall >= 16.0 && top >= y - 0.5 && top + tall <= y + height + 0.5
        });
        assert!(bar, "{size:?}: no bar in {:?}", list.rect);
    }
}

/// The list of the newest message, whose button is in sight in a low window too.
fn list_newest(ui: &mut Ui) -> At {
    press_on_message(ui, 2);
    ui.click("button", FILES_TOO);
    asked_points(ui)
}

fn long_look(files: usize, effect: Effect) -> Look {
    let mut long = fixtures::look();
    long.files = (0..files)
        .map(|number| Listed {
            path: FilePath::new(&format!("src/generated/module_{number}.rs")).unwrap(),
            effect,
            mark: Mark::Chosen,
        })
        .collect();
    long
}

/// The whole of a text or a name is one of these.
fn said(ui: &Ui, words: &str) -> usize {
    let elements = ui.window.elements();
    let shown = elements.iter().filter(|element| !element.exiting);
    shown
        .filter(|element| {
            let text = element.text.as_ref().or(element.accessible_name.as_ref());
            text.is_some_and(|text| text.replace('\u{2060}', "").contains(words))
        })
        .count()
}

#[test]
fn cp21_gui_row_says_what_was_done_and_not_what_will_happen() {
    let checks = |ui: &mut Ui, at: At| {
        ui.update(looked(at, Ok(fixtures::look())));
        for past in ["고침", "지움", "되살림"] {
            assert_eq!(said(ui, past), 0, "{past}: {:?}", ui.texts());
        }
        let changes = match at {
            At::Message(_) => "이전 내용으로",
            At::Restore(_) => "되돌리기 전 내용으로",
        };
        let names = ui.names("checkbox");
        for wanted in [
            format!("{changes} · src/parser.rs"),
            "지워집니다 · src/lines.rs".to_owned(),
            "다시 생깁니다 · tests/windows.txt".to_owned(),
            // Nobody can choose it, so nothing will happen to it.
            "그대로 둡니다 · docs/latest".to_owned(),
        ] {
            assert!(names.contains(&wanted), "{wanted}: {names:?}");
        }
        assert!(ui.shows(at.heading()), "{:?}", ui.texts());
    };
    let mut ui = Ui::with(USUAL, false, three_prompts());
    let at = list(&mut ui);
    checks(&mut ui, at);

    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 1);
    ui.update(ways(fixtures::ways_back()));
    ui.click("button", WAY);
    let at = asked_points(&ui);
    checks(&mut ui, at);
}

#[test]
fn cp21_gui_yes_deletes_files_without_saying_so() {
    const ONE: &str = "파일 1개가 지워집니다";
    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed(&mut ui);
    assert!(ui.shows(ONE), "{:?}", ui.texts());
    // Only chosen files count.
    ui.click("checkbox", "지워집니다 · src/lines.rs");
    assert_eq!(said(&ui, "개가 지워집니다"), 0, "{:?}", ui.texts());
    ui.click("checkbox", "지워집니다 · src/lines.rs");
    assert!(ui.shows(ONE));

    // It stays in sight with the yes, however long the list is.
    for size in [(480.0, 360.0), SMALL] {
        let mut ui = Ui::with(size, false, three_prompts());
        let at = list_newest(&mut ui);
        ui.update(looked(at, Ok(long_look(40, Effect::Goes))));
        let elements = ui.window.elements();
        let dialog = elements
            .iter()
            .find(|element| element.role == "alertdialog")
            .unwrap()
            .rect;
        let warning = elements
            .iter()
            .find(|element| element.text.as_deref() == Some("파일 40개가 지워집니다"))
            .unwrap()
            .rect;
        let bottom = warning[1] + warning[3];
        assert!(
            warning[1] >= dialog[1] && bottom <= dialog[1] + dialog[3] && bottom <= size.1,
            "{size:?}: {warning:?} in {dialog:?}"
        );
    }
}

fn focused(ui: &Ui) -> Vec<String> {
    let elements = ui.window.elements().into_iter();
    let focused = elements.filter(|element| element.focused && !element.exiting);
    focused
        .filter_map(|element| element.accessible_name)
        .collect()
}

/// The newest one button that the announcement of files put back offers.
#[test]
fn cp21_gui_way_back_is_not_offered_where_it_was_said() {
    let done = format!("파일 3개를 되돌렸습니다\n{WAY_BACK}");
    let offers = |ui: &Ui| {
        let buttons = ui.names("button");
        buttons.iter().filter(|name| *name == UNDO).count()
    };
    let mut ui = Ui::with(USUAL, false, three_prompts());
    ui.events([Event::Announced(
        "에이전트의 커밋 1개를 저장소로 꺼냈습니다.".into(),
    )]);
    assert_eq!(offers(&ui), 0);
    ui.events([Event::Announced(done.clone())]);
    // The count is the one of the announcement, which alone says it.
    let counts = ui.texts().into_iter();
    let counts: Vec<_> = counts
        .filter(|text| text.contains("개를 되돌렸습니다"))
        .collect();
    assert_eq!(counts, std::slice::from_ref(&done));
    ui.events([Event::Announced(done)]);
    assert_eq!(offers(&ui), 1);
    drop(ui.sent());

    // With one way back, its files at once.
    ui.click("button", UNDO);
    assert_eq!(ui.sent(), [Command::Ask(Ask::WaysBack)]);
    let mut one = fixtures::ways_back();
    one.ways.truncate(1);
    ui.update(ways(one));
    let at = asked_points(&ui);
    assert_eq!(at, At::Restore(4));
    assert_eq!(ui.names("alertdialog"), [UNDO]);
    ui.click("button", "닫기");

    // With more, the times.
    ui.click("button", UNDO);
    drop(ui.sent());
    ui.update(ways(fixtures::ways_back()));
    assert_eq!(ui.sent(), []);
    assert!(ui.names("button").contains(&WAY.into()));
    ui.click("button", "닫기");

    // Not while something is being branched.
    press_on_message(&mut ui, 1);
    ui.click("button", ONLY);
    requested(&ui);
    ui.click("button", "닫기");
    ui.click("button", UNDO);
    assert_eq!(ui.sent(), []);
    assert!(ui.names("alertdialog").is_empty());
}

#[test]
fn cp21_gui_undo_dialog_gives_the_keyboard_to_more_than_leaving() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 1);
    assert_eq!(focused(&ui), ["닫기"]);
    ui.update(ways(fixtures::ways_back()));
    assert_eq!(focused(&ui), ["닫기"]);
    ui.click("button", WAY);
    let at = asked_points(&ui);
    ui.update(looked(at, Ok(fixtures::look())));
    assert_eq!(focused(&ui), ["닫기"]);
    ui.click("button", "닫기");
    listed(&mut ui);
    assert_eq!(focused(&ui), ["닫기"]);
}

#[test]
fn cp21_gui_list_ends_between_two_rows_as_if_it_were_whole() {
    // Heights a quarter of a row apart, so that no height is right by chance.
    let heights = |(width, height): (f32, f32)| {
        let apart = [0.0, 7.0, 14.0, 21.0];
        apart.map(|more| (width, height + more))
    };
    let sizes = heights(SMALL).into_iter().chain(heights(USUAL));
    for size in sizes.chain([(480.0, 360.0)]) {
        let mut ui = Ui::with(size, false, three_prompts());
        let at = list_newest(&mut ui);
        ui.update(looked(at, Ok(long_look(40, Effect::Changes))));
        ui.settle();
        let elements = ui.window.elements();
        let view = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("files"))
            .unwrap()
            .rect;
        let edge = view[1] + view[3];
        let rows: Vec<[f32; 4]> = elements
            .iter()
            .filter(|element| element.role == "checkbox")
            .map(|element| element.rect)
            .collect();
        let whole = rows.iter().filter(|row| row[1] + row[3] <= edge).count();
        let cut = rows
            .iter()
            .any(|row| row[1] + 5.0 < edge && edge < row[1] + row[3] - 5.0);
        assert!(
            cut && whole >= 1,
            "{size:?}: edge {edge}, view {view:?}, rows {:?}",
            &rows[..rows.len().min(16)]
        );
    }
}
