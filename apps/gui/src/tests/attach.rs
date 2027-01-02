//! Files that are read beside the window: it goes on, nothing is sent without them, and a yes to a
//! secret stays the user's own. A read is held by the test, never slept for.

use piecrust_client::attach::STILL_READING;
use piecrust_testkit::HeldReads;

use crate::shared::kit::theme;

use super::chat::{attached_names, beside, drops, remove, to_attach};
use super::*;

const ALLOW: &str = "비밀로 보이지만 보내기: server.pem";
const SECRET: &str = "비밀로 보입니다";

/// Reads of the window wait for the test from here on.
fn held(ui: &mut Ui) -> HeldReads {
    let (read, held) = HeldReads::new();
    ui.window.state.chat().reads_with(read);
    held
}

/// Names files and does not wait for them.
fn names(ui: &mut Ui, files: &[std::path::PathBuf]) {
    ui.window.drop_files(files.to_vec(), Some((600.0, 300.0)));
    ui.frame(PresentedOutcome::Presented(None));
}

#[test]
fn cp12_gui_window_stands_still_or_a_file_that_was_given_up_comes() {
    let folder = to_attach("held");
    let mut ui = beside(&folder);
    let held = held(&mut ui);
    names(&mut ui, &[folder.join("note.txt"), folder.join("shot.png")]);
    let hangs = held.begins("note.txt").unwrap();
    ui.settle();
    assert!(
        ui.shows("note.txt · 읽는 중") && ui.shows("shot.png · 읽는 중"),
        "{:#?}",
        ui.texts()
    );
    // The window takes keys while the read hangs.
    ui.write("이거 봐");
    assert_eq!(ui.window.state.draft(), "이거 봐");
    ui.click("button", "첨부 그만두기: note.txt");
    assert!(!ui.shows("note.txt"), "{:#?}", ui.texts());
    // The one that hangs does not keep the next one out.
    drop(held.begins("shot.png").unwrap());
    ui.read();
    assert!(ui.shows("shot.png · 67바이트"), "{:#?}", ui.texts());
    drop(hangs);
    ui.read();
    assert!(!ui.shows("note.txt"), "{:#?}", ui.texts());
    remove(folder);
}

#[test]
fn budget_gui_file_that_comes_at_once_flickers_as_one_that_is_read() {
    let folder = to_attach("quick");
    let mut ui = beside(&folder);
    let held = held(&mut ui);
    names(&mut ui, &[folder.join("note.txt")]);
    let lets = held.begins("note.txt").unwrap();
    // Under 0.2 s.
    for _ in 0..8 {
        ui.frame(PresentedOutcome::Presented(None));
        assert!(!ui.shows("note.txt"), "{:#?}", ui.texts());
    }
    for _ in 0..8 {
        ui.frame(PresentedOutcome::Presented(None));
    }
    assert!(ui.shows("note.txt · 읽는 중"), "{:#?}", ui.texts());
    drop(lets);
    ui.read();
    remove(folder);
}

#[test]
fn cp07_gui_prompt_goes_without_a_file_that_is_still_being_read() {
    let folder = to_attach("early");
    for during in [vec![], vec![Event::RunStarted]] {
        let mut ui = beside(&folder);
        ui.events(during.clone());
        drop(ui.sent());
        let held = held(&mut ui);
        names(&mut ui, &[folder.join("note.txt")]);
        let lets = held.begins("note.txt").unwrap();
        ui.write("이거 봐");
        ui.press(Key::Enter);
        // Steering.
        ui.chord(Key::Enter, COMMAND);
        assert_eq!(ui.sent(), [], "{during:?}");
        assert!(ui.shows(STILL_READING), "{:#?}", ui.texts());
        assert_eq!(ui.window.state.draft(), "이거 봐");
        drop(lets);
        ui.read();
        ui.press(Key::Enter);
        assert_eq!(attached_names(&ui.sent()[0]), ["note.txt"]);
    }

    // Nor as the answer to a question of the model: a file makes it a message of its own.
    let mut ui = beside(&folder);
    ui.events([
        Event::RunStarted,
        Event::Asked {
            id: "q1".into(),
            question: "지울까요?".into(),
            choices: vec!["예".into()],
        },
    ]);
    drop(ui.sent());
    let held = held(&mut ui);
    names(&mut ui, &[folder.join("note.txt")]);
    let lets = held.begins("note.txt").unwrap();
    ui.write("예");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    drop(lets);
    ui.read();
    remove(folder);
}

#[test]
fn cp07_gui_file_read_for_one_workspace_reaches_another_session() {
    let folder = to_attach("switched");
    let work = folder.join("work").display().to_string();
    let other = folder.join("other").display().to_string();
    let mut ui = beside(&folder);
    let held = held(&mut ui);
    names(&mut ui, &[folder.join("note.txt")]);
    let lets = held.begins("note.txt").unwrap();
    // With the same folder the reading goes on.
    ui.update(attached(9, &work, Session::default()));
    assert!(ui.shows("note.txt · 읽는 중"), "{:#?}", ui.texts());
    ui.update(attached(8, &other, Session::default()));
    let hint = "워크스페이스가 바뀌어 첨부를 뺐습니다: note.txt";
    assert!(ui.shows(hint) && !ui.shows("읽는 중"), "{:#?}", ui.texts());
    drop(lets);
    ui.read();
    assert!(!ui.shows("note.txt · 6바이트"), "{:#?}", ui.texts());
    drop(ui.sent());
    ui.write("이거 봐");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit("이거 봐".into())]);
    remove(folder);
}

#[test]
fn cp07_gui_naming_a_slow_secret_twice_is_a_yes_to_it() {
    let folder = to_attach("twice");
    let pem = folder.join("server.pem");
    let mut ui = beside(&folder);
    let reads = held(&mut ui);
    names(&mut ui, std::slice::from_ref(&pem));
    let first = reads.begins("server.pem").unwrap();
    // Nothing has come, so the user names it again, and much later it comes.
    ui.settle();
    names(&mut ui, std::slice::from_ref(&pem));
    drop(first);
    drop(reads);
    ui.read();
    assert!(ui.shows(SECRET), "{:#?}", ui.texts());

    // Named again before it could be seen, and read long after.
    let mut ui = beside(&folder);
    let reads = held(&mut ui);
    names(&mut ui, std::slice::from_ref(&pem));
    drop(reads.begins("server.pem").unwrap());
    ui.taken();
    names(&mut ui, std::slice::from_ref(&pem));
    let second = reads.begins("server.pem").unwrap();
    ui.settle();
    drop(second);
    ui.read();
    assert!(ui.shows(SECRET), "{:#?}", ui.texts());
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    // Now it has been in sight.
    drop(reads);
    drops(&mut ui, std::slice::from_ref(&pem));
    assert!(!ui.shows(SECRET), "{:#?}", ui.texts());
    remove(folder);
}

#[test]
fn cp07_gui_press_that_was_meant_for_something_else_sends_a_secret() {
    let folder = to_attach("press");
    let mut ui = beside(&folder);
    let reads = held(&mut ui);
    names(&mut ui, &[folder.join("server.pem")]);
    let lets = reads.begins("server.pem").unwrap();
    ui.settle();
    assert!(ui.shows("첨부 그만두기: server.pem"), "{:#?}", ui.texts());
    // It comes just as the user presses where the button to stop was.
    drop(lets);
    ui.taken();
    ui.click("button", ALLOW);
    assert!(ui.shows(SECRET), "{:#?}", ui.texts());

    // It has been in sight now. Then another one goes, and this one may stand elsewhere.
    drop(reads);
    drops(&mut ui, &[folder.join("note.txt")]);
    ui.window.click_by_role("button", "첨부 빼기: note.txt");
    ui.frame(PresentedOutcome::Presented(None));
    ui.click("button", ALLOW);
    assert!(ui.shows(SECRET), "{:#?}", ui.texts());

    ui.click("button", ALLOW);
    assert!(!ui.shows(SECRET), "{:#?}", ui.texts());
    ui.press(Key::Enter);
    assert_eq!(attached_names(&ui.sent()[0]), ["server.pem"]);
    remove(folder);
}

#[test]
fn cp12_gui_file_that_cannot_be_read_hides_another() {
    let folder = to_attach("gone");
    let mut ui = beside(&folder);
    names(&mut ui, &[folder.join("gone.txt"), folder.join("lost.txt")]);
    ui.read();
    assert!(
        ui.shows("gone.txt") && ui.shows("lost.txt"),
        "{:#?}",
        ui.texts()
    );
    remove(folder);
}

#[test]
fn cp12_gui_words_of_the_start_lie_over_the_bar() {
    let folder = to_attach("start");
    let mut ui = beside(&folder);
    let heading = ui.names("heading").swap_remove(0);
    assert!(heading.ends_with("에서 무엇을 할까요?"), "{heading}");
    ui.window.set_viewport(SMALLEST, 1.0);
    ui.settle();
    assert!(ui.names("heading").contains(&heading));
    names(
        &mut ui,
        &[
            folder.join("gone.txt"),
            folder.join("server.pem"),
            folder.join("note.txt"),
            folder.join("shot.png"),
        ],
    );
    ui.read();
    ui.window.click_by_role("textbox", "메시지");
    for _ in 0..6 {
        ui.write("한 줄");
        let shift = Mods {
            shift: true,
            ..Mods::NONE
        };
        ui.chord(Key::Enter, shift);
    }
    ui.settle();
    let mut elements = ui.window.elements().into_iter();
    let heading = elements.find(|element| element.accessible_name.as_ref() == Some(&heading));
    let over = heading.is_some_and(|heading| heading.rect[1] < theme::BAR);
    assert!(!over, "{:#?}", ui.texts());
    remove(folder);
}
