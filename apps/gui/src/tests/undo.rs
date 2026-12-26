//! Putting files back from the place where a session is branched, and undoing that.

use piecrust_client::points::{At, Effect, Listed, Look, Mark, Restore, WaysBack};
use piecrust_client::{Ask, Command, Found, Open, SessionId, Update};
use piecrust_core::{FilePath, Source, Text};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::{attached, id};

use super::sessions::{answered, new_session_arrives, press_on_message, requested, three_prompts};
use super::*;

const FILES_TOO: &str = "파일도 되돌리기";
const ONLY: &str = "대화만 갈라내기";
const THREE: &str = "파일 3개 되돌리고 갈라내기";
const THREE_BACK: &str = "파일 3개를 되돌리기 전으로";
const PUTTING: &str = "되돌리는 중";
const UNDO: &str = "되돌리기 취소";
const WAY: &str = "1분 전 · 파일 3개 · 30일 남음";
const OTHERS: &str = "고침 · Cargo.lock";
const STAYS: &str = "고침 · docs/latest";
const CHOSEN: [&str; 3] = ["src/parser.rs", "src/lines.rs", "tests/windows.txt"];
const CONFIRMS: [&str; 4] = [
    "에이전트가 일하는 동안 사용자가 고친 파일도 이 목록에 있을 수 있습니다.",
    "이 세션은 끝나고, 실행 중인 작업도 함께 끝납니다.",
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
    ui.click("button", "파일 4개 되돌리고 갈라내기");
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
    for path in ["고침 · src/parser.rs", "지움 · src/lines.rs"] {
        ui.click("checkbox", path);
    }
    ui.click("checkbox", "되살림 · tests/windows.txt");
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
    ui.click("button", "취소");
    press_on_message(&mut ui, 2);
    ui.click("button", FILES_TOO);
    drop(ui.sent());
    ui.update(looked(first, Ok(fixtures::look())));
    assert!(ui.shows("읽는 중"), "{:?}", ui.texts());
    assert!(ui.names("checkbox").is_empty());

    ui.click("button", "취소");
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
    ui.click("button", "취소");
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
        let confirm = "파일 40개 되돌리고 갈라내기";
        for wanted in CONFIRMS.into_iter().chain([confirm, "취소", ONLY]) {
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
    ui.click("button", "취소");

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
    ui.choose("갈라내기…");
    assert_eq!(ui.sent(), [Command::Ask(Ask::WaysBack)]);
    ui.update(ways(WaysBack::default()));
    assert!(ui.names("alertdialog").is_empty() && ui.shows("아직 보낸 메시지가 없습니다"));

    ui.choose("갈라내기…");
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
    ui.click("button", "취소");
    ui.update(answered(&branch, Ok("")));
    assert_eq!(ui.sent(), [Command::ListSessions]);
    assert!(ui.shows("파일은 아직 그대로입니다"), "{:?}", ui.texts());

    let mut ui = Ui::with(USUAL, false, three_prompts());
    listed_way(&mut ui);
    ui.click("button", THREE_BACK);
    let (run, files) = taken_back(&ui);
    ui.click("button", "취소");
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
    assert!(!ui.names("alertdialog").contains(&"갈라내기".into()));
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
    ui.click("button", "취소");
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
    ui.click("button", "파일 1개 되돌리고 갈라내기");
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
    ui.click("button", "취소");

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
