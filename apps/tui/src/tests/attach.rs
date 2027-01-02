//! Files that are read beside the loop: keys go on, nothing is sent without them, and a yes to a
//! secret stays the user's own. A read is held by the test, never slept for.

use std::path::PathBuf;
use std::time::Duration;

use piecrust_client::attach::STILL_READING;
use piecrust_testkit::HeldReads;

use super::*;

const SECRET: &str = "비밀로 보입니다";

/// A folder of its own with a text, a key, and an empty workspace.
#[expect(clippy::disallowed_methods, reason = "the test prepares files to name")]
fn to_attach(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("piecrust-tui-{}-{name}", std::process::id()));
    drop(std::fs::remove_dir_all(&folder));
    std::fs::create_dir_all(folder.join("work")).unwrap();
    std::fs::write(folder.join("note.txt"), "a note").unwrap();
    std::fs::write(folder.join("server.pem"), "a key").unwrap();
    folder
}

#[expect(clippy::disallowed_methods, reason = "what the test prepared")]
fn remove(folder: PathBuf) {
    std::fs::remove_dir_all(folder).unwrap();
}

fn beside(folder: &std::path::Path) -> Ui {
    let mut ui = Ui::new(80, 24);
    let work = folder.join("work").display().to_string();
    ui.update(attached(1, &work, Session::default()));
    drop(ui.sent());
    ui
}

fn held(ui: &mut Ui) -> HeldReads {
    let (read, held) = HeldReads::new();
    ui.app.reads_with(read);
    held
}

/// Names a file and does not wait for it.
fn name(ui: &mut Ui, folder: &std::path::Path, file: &str) {
    ui.write(&format!("/첨부 {}", folder.join(file).display()));
    ui.key(KeyCode::Enter, NONE);
}

fn later(ui: &mut Ui, millis: u64) {
    ui.at(ui.now + Duration::from_millis(millis));
}

#[test]
fn cp12_tui_keys_stand_still_or_a_file_that_was_given_up_comes() {
    let folder = to_attach("held");
    let mut ui = beside(&folder);
    let reads = held(&mut ui);
    name(&mut ui, &folder, "note.txt");
    let lets = reads.begins("note.txt").unwrap();
    // The input is empty at once, and a file that comes quickly never has a line.
    assert!(!ui.screen().contains("note.txt"), "{}", ui.screen());
    later(&mut ui, 199);
    assert!(!ui.screen().contains("읽는 중"), "{}", ui.screen());
    later(&mut ui, 1);
    let screen = ui.screen();
    assert!(
        screen.contains("읽는 중 · note.txt") && screen.contains("/첨부 -: 첨부 빼기"),
        "{screen}"
    );
    ui.write("/첨부 -");
    ui.key(KeyCode::Enter, NONE);
    drop(lets);
    ui.read();
    assert!(!ui.screen().contains("note.txt"), "{}", ui.screen());
    remove(folder);
}

#[test]
fn cp12_tui_file_being_read_is_left_out_before_those_that_are_there() {
    let folder = to_attach("many");
    #[expect(clippy::disallowed_methods, reason = "the test prepares files to name")]
    for n in 0..4 {
        std::fs::write(folder.join(format!("{n}.png")), b"\x89PNG\r\n\x1a\n").unwrap();
    }
    let mut ui = beside(&folder);
    for n in 0..4 {
        name(&mut ui, &folder, &format!("{n}.png"));
        ui.read();
    }
    let reads = held(&mut ui);
    name(&mut ui, &folder, "note.txt");
    let lets = reads.begins("note.txt").unwrap();
    later(&mut ui, 300);
    let screen = ui.screen();
    assert!(
        screen.contains("읽는 중 · note.txt") && screen.contains("외 1개"),
        "{screen}"
    );
    drop(lets);
    ui.read();
    remove(folder);
}

#[test]
fn cp12_tui_words_about_a_file_are_cut_in_a_narrow_terminal() {
    let folder = to_attach("narrow");
    let mut ui = beside(&folder);
    name(&mut ui, &folder, "server.pem");
    ui.read();
    ui.resize(30, 24);
    // Without the gaps, for the words may go on in the next row.
    let words = |ui: &Ui| ui.screen().split_whitespace().collect::<String>();
    let way = "보내려면같은/첨부를한번더";
    assert!(words(&ui).contains(way), "{}", ui.screen());
    ui.write("/첨부 -");
    ui.key(KeyCode::Enter, NONE);
    let reads = held(&mut ui);
    name(&mut ui, &folder, "note.txt");
    let lets = reads.begins("note.txt").unwrap();
    ui.write("예");
    ui.key(KeyCode::Enter, NONE);
    let said: String = STILL_READING.split_whitespace().collect();
    assert!(words(&ui).contains(&said), "{}", ui.screen());
    drop(lets);
    ui.read();
    remove(folder);
}

#[test]
fn cp12_tui_files_take_the_input_off_a_low_terminal() {
    let folder = to_attach("low");
    let mut ui = beside(&folder);
    for n in 0..4 {
        let file = format!("server{n}.pem");
        #[expect(clippy::disallowed_methods, reason = "the test prepares files to name")]
        std::fs::write(folder.join(&file), file.as_bytes()).unwrap();
        name(&mut ui, &folder, &file);
        ui.read();
    }
    for columns in [30, 80] {
        for rows in 5..24 {
            ui.resize(columns, rows);
            let screen = ui.screen();
            assert!(
                screen.contains("메시지를 입력"),
                "{columns} x {rows}:\n{screen}"
            );
            // Each of them can be confirmed, for what to do is said.
            let words: String = screen.split_whitespace().collect();
            assert!(words.contains("한번더"), "{columns} x {rows}:\n{screen}");
        }
    }
    remove(folder);
}

#[test]
fn cp07_tui_prompt_goes_without_a_file_that_is_still_being_read() {
    let folder = to_attach("early");
    let asked = Event::Asked {
        id: "q1".into(),
        question: "지울까요?".into(),
        choices: vec!["예".into()],
    };
    for during in [
        vec![],
        vec![Event::RunStarted],
        vec![Event::RunStarted, asked],
    ] {
        let mut ui = beside(&folder);
        ui.events(during.clone());
        drop(ui.sent());
        let reads = held(&mut ui);
        name(&mut ui, &folder, "note.txt");
        let lets = reads.begins("note.txt").unwrap();
        ui.write("예");
        ui.key(KeyCode::Enter, NONE);
        assert!(ui.screen().contains(STILL_READING), "{}", ui.screen());
        // Steering.
        ui.key(KeyCode::Tab, NONE);
        assert_eq!(ui.sent(), [], "{during:?}");
        drop(lets);
        ui.read();
        // The draft was kept, and now it goes with the file.
        ui.key(KeyCode::Enter, NONE);
        let sent = ui.sent();
        assert!(
            matches!(&sent[..], [Command::Attach { text, files, .. }] if text == "예" && files.len() == 1),
            "{during:?} {sent:?}"
        );
    }
    remove(folder);
}

#[test]
fn cp07_tui_file_read_for_one_workspace_reaches_another_session() {
    let folder = to_attach("switched");
    let other = folder.join("other").display().to_string();
    let mut ui = beside(&folder);
    let reads = held(&mut ui);
    name(&mut ui, &folder, "note.txt");
    let lets = reads.begins("note.txt").unwrap();
    ui.update(attached(2, &other, Session::default()));
    let hint = "워크스페이스가 바뀌어 첨부를 뺐습니다: note.txt";
    assert!(ui.screen().contains(hint), "{}", ui.screen());
    drop(lets);
    ui.read();
    assert!(
        !ui.screen().contains("note.txt · 6바이트"),
        "{}",
        ui.screen()
    );
    drop(ui.sent());
    ui.write("이거 봐");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Submit("이거 봐".into())]);
    remove(folder);
}

#[test]
fn cp07_tui_naming_a_slow_secret_twice_is_a_yes_to_it() {
    let folder = to_attach("twice");
    let mut ui = beside(&folder);
    let reads = held(&mut ui);
    name(&mut ui, &folder, "server.pem");
    let first = reads.begins("server.pem").unwrap();
    // Nothing has come, so the user names it again, and much later it comes.
    later(&mut ui, 5_000);
    name(&mut ui, &folder, "server.pem");
    drop(first);
    drop(reads);
    ui.read_and_seen();
    assert!(ui.screen().contains(SECRET), "{}", ui.screen());

    // Named again before it could be seen, and read long after.
    let mut ui = beside(&folder);
    let reads = held(&mut ui);
    name(&mut ui, &folder, "server.pem");
    drop(reads.begins("server.pem").unwrap());
    ui.read();
    name(&mut ui, &folder, "server.pem");
    let second = reads.begins("server.pem").unwrap();
    later(&mut ui, 5_000);
    drop(second);
    ui.read_and_seen();
    assert!(ui.screen().contains(SECRET), "{}", ui.screen());
    ui.write("이거 봐");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    for _ in 0..5 {
        ui.key(KeyCode::Backspace, NONE);
    }
    // Now it has been in sight.
    drop(reads);
    name(&mut ui, &folder, "server.pem");
    ui.read();
    assert!(!ui.screen().contains(SECRET), "{}", ui.screen());
    remove(folder);
}

#[test]
fn cp12_tui_file_that_could_not_be_read_cannot_be_named_again() {
    let folder = to_attach("missing");
    let mut ui = beside(&folder);
    let command = format!("/첨부 {}", folder.join("gone").display());
    let why = "파일을 읽을 수 없습니다";
    name(&mut ui, &folder, "gone");
    ui.read();
    // It stands in the input again, to be corrected.
    assert!(ui.screen().contains(why), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    ui.read();
    // A long path takes several rows, each with the mark of the message.
    let joined = |text: &str| text.split([' ', '\n', '!']).collect::<String>();
    assert!(
        joined(&ui.screen()).contains(&joined(&command)),
        "{}",
        ui.screen()
    );
    ui.ctrl('c');
    // Something was written meanwhile: it stays, and the message names the path.
    let reads = held(&mut ui);
    name(&mut ui, &folder, "gone");
    let lets = reads.begins("gone").unwrap();
    ui.write("cargo");
    drop(lets);
    ui.read();
    let screen = ui.screen();
    assert!(
        screen.contains("▸ cargo") && joined(&screen).contains(&joined(&format!("gone: {why}"))),
        "{screen}"
    );
    remove(folder);
}
