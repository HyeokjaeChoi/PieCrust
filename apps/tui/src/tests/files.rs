//! The page of the files. What it knows of them is tested with `Tree`.

use crossterm::event::KeyCode;
use piecrust_client::files::{Entry, File, Files, Folder, Kind};
use piecrust_client::{Ask, Command, Found, Update};
use piecrust_core::{Event, FilePath, Text};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::found;

use super::{NONE, Ui};

fn path(path: &str) -> FilePath {
    FilePath::new(path).unwrap()
}

impl Ui {
    /// Answers what the page asks, as a session would.
    fn answer(&mut self) -> Vec<Ask> {
        let ask = |command| match command {
            Command::Ask(ask) => ask,
            other => panic!("{other:?}"),
        };
        let asks: Vec<Ask> = self.sent().into_iter().map(ask).collect();
        for ask in &asks {
            self.update(Update::Found(ask.clone(), found(ask)));
        }
        asks
    }

    fn with_files(width: u16, height: u16) -> Self {
        let mut ui = Self::new(width, height);
        ui.ctrl('f');
        ui
    }

    fn open(&mut self) {
        self.key(KeyCode::Enter, NONE);
    }

    /// The row that begins with the sign of what is picked.
    fn picked(&self) -> String {
        let rows = self.rows();
        let picked = rows.iter().find_map(|row| row.strip_prefix('▌'));
        picked.unwrap_or_default().trim().to_owned()
    }
}

#[test]
fn cp12_file_cannot_be_found_read_or_named_in_a_message() {
    let mut ui = Ui::with_files(80, 24);
    assert!(
        ui.screen().contains("폴더를 읽는 중입니다"),
        "{}",
        ui.screen()
    );
    assert!(!ui.screen().contains("안에서 온 내용"), "{}", ui.screen());
    let all = [Ask::Files, Ask::Folders(vec![path("")])];
    assert_eq!(ui.answer(), all);
    assert_eq!(ui.picked(), "▸ .github");
    let screen = ui.screen();
    assert!(screen.contains("안에서 온 내용"), "{screen}");
    for line in ["▸ src  변경 있음", ".env  git 무시", "latest  link"] {
        assert!(screen.contains(line), "{line}:\n{screen}");
    }
    // Down to `src/parser/expression.rs`, a folder at a time.
    while !ui.picked().contains("src") {
        ui.key(KeyCode::Down, NONE);
    }
    ui.open();
    assert_eq!(ui.answer(), [Ask::Folders(vec![path("src")])]);
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Right, NONE);
    assert_eq!(ui.answer(), [Ask::Folders(vec![path("src/parser")])]);
    // Once more does not close it.
    ui.key(KeyCode::Right, NONE);
    assert_eq!(ui.picked(), "▾ parser  변경 있음");
    ui.key(KeyCode::Down, NONE);
    assert_eq!(ui.picked(), "expression.rs  고침");
    ui.open();
    assert!(ui.screen().contains("파일을 읽는 중입니다"));
    assert_eq!(ui.answer(), [Ask::File(path("src/parser/expression.rs"))]);
    assert!(
        ui.screen()
            .contains(" 3  use crate::lexer::{Lexer, Token};")
    );
    // What a run changed comes by itself, and only what is on the page is asked for.
    ui.events([Event::RunStarted, Event::RunSettled]);
    let folders = Ask::Folders(vec![path(""), path("src"), path("src/parser")]);
    let file = Ask::File(path("src/parser/expression.rs"));
    assert_eq!(ui.answer(), [Ask::Files, folders, file]);
    // Back to the same line, and up to the folder that it is in.
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.picked(), "expression.rs  고침");
    ui.key(KeyCode::Left, NONE);
    assert_eq!(ui.picked(), "▾ parser  변경 있음");
    ui.key(KeyCode::Left, NONE);
    assert_eq!(ui.picked(), "▸ parser  변경 있음");

    ui.write("노트x");
    ui.key(KeyCode::Backspace, NONE);
    assert_eq!(ui.picked(), "docs/설계 노트.md  새 파일");
    assert!(ui.screen().contains(Files::LEFT_OUT));
    ui.key(KeyCode::Tab, NONE);
    assert!(
        ui.screen().contains("▸ \"docs/설계 노트.md\""),
        "{}",
        ui.screen()
    );
    // Behind what is written, and apart from it.
    ui.write("와");
    ui.ctrl('f');
    ui.answer();
    ui.write("lexer");
    ui.open();
    ui.key(KeyCode::Tab, NONE);
    ui.sent();
    ui.open();
    let prompt = "\"docs/설계 노트.md\" 와 src/lexer.rs ";
    let sent = ui.sent();
    assert!(
        matches!(&*sent, [Command::Submit(text)] if text.trim() == prompt.trim()),
        "{sent:?}"
    );
}

#[test]
fn cp12_escape_loses_the_search_or_the_tree() {
    let mut ui = Ui::with_files(80, 24);
    ui.answer();
    ui.write("main?");
    assert!(ui.screen().contains("그런 이름의 파일이 없습니다"));
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.picked(), "▸ .github");
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.screen().contains("새 대화입니다"), "{}", ui.screen());
    // Nobody can be asked.
    ui.app.link_lost();
    ui.ctrl('f');
    assert!(ui.screen().contains("연결이 끊겼습니다"), "{}", ui.screen());
}

#[test]
fn cp12_file_behind_an_at_sign_is_not_offered_or_takes_words_along() {
    let mut ui = Ui::new(80, 24);
    ui.write("이걸 봐 @");
    assert!(ui.screen().contains("파일 이름을 읽는 중입니다"));
    // Whoever is faster than the list does not send half of a name.
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.answer(), [Ask::Files]);
    // The changed ones come first.
    assert_eq!(
        ui.picked(),
        format!("docs/설계 노트.md{}새 파일", " ".repeat(54))
    );
    assert!(
        ui.screen().contains("샌드박스 안에서 온 내용"),
        "{}",
        ui.screen()
    );
    // Up and down belong to the list.
    ui.key(KeyCode::Down, NONE);
    assert!(ui.picked().starts_with("src/lib.rs"), "{}", ui.screen());
    ui.write("노");
    assert!(ui.picked().starts_with("docs/설계"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert!(
        ui.screen().contains("▸ 이걸 봐 \"docs/설계 노트.md\""),
        "{}",
        ui.screen()
    );
    assert!(ui.picked().is_empty());

    // Escape takes nothing away and stops nothing, and the list stays closed for this name.
    ui.events([Event::RunStarted]);
    ui.write("@lexer");
    ui.answer();
    assert!(ui.picked().starts_with("src/lexer.rs"), "{}", ui.screen());
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), []);
    ui.write(".r");
    assert!(ui.picked().is_empty(), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    let text = "이걸 봐 \"docs/설계 노트.md\" @lexer.r";
    assert_eq!(ui.sent(), [Command::Submit(text.into())]);

    // Something that is no file is sent as it is.
    ui.write("고마워 @없음");
    ui.answer();
    assert!(ui.screen().contains("그런 이름의 파일이 없습니다"));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Submit("고마워 @없음".into())]);
}

/// The agent makes files while the user goes through them.
#[test]
fn cp12_new_file_moves_another_one_under_the_mark() {
    let mut ui = Ui::with_files(80, 24);
    ui.answer();
    while ui.picked() != "Cargo.toml" {
        ui.key(KeyCode::Down, NONE);
    }
    let mut root = fixtures::folder(&path(""));
    let new = Entry {
        path: path("Alarm"),
        kind: Kind::File,
    };
    root.entries.insert(0, new);
    let ask = Ask::Folders(vec![path("")]);
    ui.update(Update::Found(
        ask,
        Found::Folders(vec![(path(""), Ok(root))]),
    ));
    assert!(ui.screen().contains("Alarm"));
    assert_eq!(ui.picked(), "Cargo.toml");
}

#[test]
fn cp12_long_tree_file_or_line_cannot_be_read_to_its_end() {
    let mut ui = Ui::with_files(80, 12);
    ui.sent();
    let entry = |n| Entry {
        path: path(&format!("f{n:03}")),
        kind: Kind::File,
    };
    let root = Folder {
        entries: (0..300).map(entry).collect(),
        left_out: 0,
    };
    let ask = Ask::Folders(vec![path("")]);
    ui.update(Update::Found(
        ask,
        Found::Folders(vec![(path(""), Ok(root))]),
    ));
    for _ in 0..40 {
        ui.key(KeyCode::Down, NONE);
        assert!(!ui.picked().is_empty(), "{}", ui.screen());
    }
    assert_eq!(ui.picked(), "f040");
    ui.key(KeyCode::End, NONE);
    assert_eq!(ui.picked(), "f299");
    ui.open();
    let lines: String = (1..=300).map(|n| format!("줄 {n}\n")).collect();
    let text = Text::new(&format!("{lines}{}끝", "가나다라마".repeat(50)));
    let cut = Some(Text::new("앞부분만 보입니다"));
    let file = Found::File(path("f299"), Ok(File::Text { text, cut }));
    ui.update(Update::Found(Ask::File(path("f299")), file));
    assert!(ui.screen().contains("  1  줄 1"), "{}", ui.screen());
    ui.key(KeyCode::PageDown, NONE);
    assert!(!ui.screen().contains("  1  줄 1"), "{}", ui.screen());
    ui.key(KeyCode::End, NONE);
    assert!(ui.screen().contains("301  가나다"), "{}", ui.screen());
    for _ in 0..40 {
        ui.key(KeyCode::Right, NONE);
    }
    let screen = ui.screen();
    assert!(
        screen.contains("끝") && screen.contains("앞부분만"),
        "{screen}"
    );
    // One key goes back at once, however often the other was pressed.
    ui.key(KeyCode::Up, NONE);
    ui.key(KeyCode::Home, NONE);
    assert!(ui.screen().contains("  1  "), "{}", ui.screen());
    // The next file begins at its beginning.
    ui.key(KeyCode::End, NONE);
    ui.key(KeyCode::Right, NONE);
    ui.key(KeyCode::Esc, NONE);
    ui.key(KeyCode::Up, NONE);
    ui.open();
    let text = Text::new(&lines);
    let file = Found::File(path("f298"), Ok(File::Text { text, cut: None }));
    ui.update(Update::Found(Ask::File(path("f298")), file));
    assert!(ui.screen().contains("  1  줄 1"), "{}", ui.screen());
}

#[test]
fn cp10_name_of_a_file_draws_over_the_screen_or_speaks_as_piecrust() {
    let hostile = "\u{1b}[2J\u{202e}가\n▌ PieCrust 알림 승인";
    for (width, height) in [(80, 24), (24, 6), (3, 2)] {
        let mut ui = Ui::with_files(width, height);
        ui.sent();
        let name = path(hostile);
        let deep = path(&vec!["d"; 500].join("/"));
        let below = deep.above().chain([deep.clone()]);
        for folder in below.collect::<Vec<_>>() {
            let next = match folder.as_str() {
                "" => path("d"),
                above if folder != deep => path(&format!("{above}/d")),
                _ => name.clone(),
            };
            let kind = if folder == deep {
                Kind::File
            } else {
                Kind::Folder
            };
            let folder_of = Folder {
                entries: vec![Entry { path: next, kind }],
                left_out: 0,
            };
            let ask = Ask::Folders(vec![folder.clone()]);
            ui.app.update(Update::Found(
                ask,
                Found::Folders(vec![(folder, Ok(folder_of))]),
            ));
        }
        for _ in 0..500 {
            ui.open();
            ui.key(KeyCode::Down, NONE);
            ui.sent();
        }
        let file = File::Text {
            text: Text::new(hostile),
            cut: None,
        };
        ui.open();
        ui.update(Update::Found(
            Ask::File(name.clone()),
            Found::File(name.clone(), Ok(file)),
        ));
        let screen = ui.screen();
        assert!(!screen.contains(['\u{1b}', '\u{202e}']), "{screen}");
        // The first columns are PieCrust's own, with its mark on the picked row.
        let ours = |row: &String| !row.is_empty() && !row.starts_with("  ") && row != "▌";
        let rows = ui.rows();
        let below = rows.iter().take(rows.len() - 1).skip(2);
        assert_eq!(below.filter(|row| ours(row)).count(), 0, "{screen}");
    }
}
