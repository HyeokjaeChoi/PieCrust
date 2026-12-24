//! The panel of the files. What it knows of them is tested with `Tree`.

use piecrust_client::approval::Event as Decision;
use piecrust_client::files::{Entry, File, Files, Folder, Kind};
use piecrust_core::FilePath;
use piecrust_testkit::replay::found;

use super::*;

const FROM_INSIDE: &str = "샌드박스 안에서 온 내용입니다";

fn path(path: &str) -> FilePath {
    FilePath::new(path).unwrap()
}

impl Ui {
    fn with_files(size: (f32, f32)) -> Self {
        let mut ui = Self::new(size);
        ui.files();
        ui
    }

    /// The shortcut of the panel.
    fn files(&mut self) {
        let mods = Mods {
            shift: true,
            ..COMMAND
        };
        self.chord(Key::Command('f'), mods);
    }

    /// Answers what the panel asks, as a session would.
    fn answer(&mut self) -> Vec<Ask> {
        let sent = self.sent().into_iter();
        let ask = |command| match command {
            // A run and a session show other things too.
            Command::Ask(ask) if !matches!(ask, Ask::Changes | Ask::Review(_)) => Some(ask),
            _ => None,
        };
        let asks: Vec<Ask> = sent.filter_map(ask).collect();
        for ask in &asks {
            self.update(Update::Found(ask.clone(), found(ask)));
        }
        asks
    }
}

#[test]
fn cp12_gui_file_cannot_be_found_read_or_named_in_a_message() {
    // Room for the tree and the file, and for one of them.
    for size in [(2400.0, 900.0), WIDE, SMALL] {
        let mut ui = Ui::with_files(size);
        assert!(ui.shows("폴더를 읽는 중입니다") && !ui.shows(FROM_INSIDE));
        assert_eq!(ui.answer(), [Ask::Files, Ask::Folders(vec![path("")])]);
        for name in [
            "docs, 변경 있음",
            "target, git 무시",
            "latest, link",
            "README.md",
        ] {
            assert!(ui.names("button").contains(&name.into()), "{name}");
        }
        ui.click("button", "src, 변경 있음");
        assert_eq!(ui.answer(), [Ask::Folders(vec![path("src")])]);
        ui.click("button", "parser, 변경 있음");
        assert_eq!(ui.answer(), [Ask::Folders(vec![path("src/parser")])]);
        ui.click("button", "expression.rs, 고침");
        assert!(ui.shows("파일을 읽는 중입니다"));
        let file = Ask::File(path("src/parser/expression.rs"));
        assert_eq!(ui.answer(), std::slice::from_ref(&file));
        assert!(ui.shows("//! 토큰을 식으로 읽는다") && ui.shows(" 1") && ui.shows(FROM_INSIDE));
        assert!(!ui.shows("파일을 읽는 중입니다"));
        // What a run changed comes by itself, and only what is on the page is asked for.
        ui.events([Event::RunStarted, Event::RunSettled]);
        let folders = Ask::Folders(vec![path(""), path("src"), path("src/parser")]);
        assert_eq!(ui.answer(), [Ask::Files, folders, file]);
        ui.click("button", "대화에 넣기");
        assert_eq!(ui.window.state.draft(), "src/parser/expression.rs ");
        // The keyboard is there, too.
        ui.write("와");
        assert_eq!(ui.window.state.draft(), "src/parser/expression.rs 와");
    }
}

#[test]
fn cp12_gui_search_misses_what_is_being_typed() {
    let mut ui = Ui::with_files(SMALL);
    ui.answer();
    ui.click("textbox", "파일 이름 찾기");
    // The last syllable is still being composed.
    ui.window.ime(Ime::Preedit("노".into(), None, Vec::new()));
    ui.settle();
    assert!(
        ui.names("button")
            .contains(&"docs/설계 노트.md, 새 파일".into())
    );
    assert!(ui.shows(Files::LEFT_OUT));
    ui.write("노트x");
    assert!(ui.shows("그런 이름의 파일이 없습니다"));
    ui.press(Key::Escape);
    assert!(ui.names("button").contains(&"docs, 변경 있음".into()));
    ui.write("노트");
    // Escape takes back only the letter that is being composed.
    ui.window.ime(Ime::Preedit("가".into(), None, Vec::new()));
    ui.press(Key::Escape);
    ui.window.ime(Ime::Preedit(String::new(), None, Vec::new()));
    ui.settle();
    ui.press(Key::Enter);
    assert_eq!(ui.answer(), [Ask::File(path("docs/설계 노트.md"))]);
    ui.click("button", "대화에 넣기");
    assert_eq!(ui.window.state.draft(), "\"docs/설계 노트.md\" ");
    // The panel does not hide the message any more. It still knows the file, and the way back.
    ui.files();
    ui.answer();
    ui.click("button", "파일 목록으로");
    assert!(ui.names("textbox").contains(&"파일 이름 찾기".into()));
}

#[test]
fn cp12_gui_file_behind_an_at_sign_is_not_offered_or_takes_words_along() {
    let mut ui = Ui::new(WIDE);
    ui.write("이걸 봐 ");
    ui.window.ime(Ime::Preedit("@".into(), None, Vec::new()));
    ui.settle();
    assert!(ui.shows("파일 이름을 읽는 중입니다"));
    ui.write("@");
    // Whoever is faster than the list does not send half of a name.
    ui.press(Key::Enter);
    assert_eq!(ui.answer(), [Ask::Files]);
    assert_eq!(ui.names("option")[..2], ["docs/설계 노트.md", "src/lib.rs"]);
    assert!(ui.shows("샌드박스 안에서 온 내용"));
    // It follows a syllable that is not finished, and leaves Enter and Esc to the input method.
    ui.window.ime(Ime::Preedit("노".into(), None, Vec::new()));
    ui.settle();
    ui.press(Key::Enter);
    ui.press(Key::Escape);
    assert_eq!(ui.names("option"), ["docs/설계 노트.md"]);
    // A click takes the syllable along.
    ui.click("option", "docs/설계 노트.md");
    let text = "이걸 봐 \"docs/설계 노트.md\" ";
    assert_eq!(ui.window.state.draft(), text);
    assert!(ui.names("option").is_empty());
    ui.window.ime(Ime::Preedit(String::new(), None, Vec::new()));

    // Escape takes nothing away and stops nothing, and the list stays closed for this name.
    ui.events([Event::RunStarted]);
    ui.write("@");
    ui.answer();
    ui.press(Key::Down);
    ui.press(Key::Escape);
    assert!(ui.names("option").is_empty());
    ui.write("lexer");
    assert!(ui.names("option").is_empty());
    assert_eq!(ui.sent(), []);
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit(format!("{text}@lexer"))]);
    ui.write("@");
    ui.answer();
    ui.write("lexer");
    ui.press(Key::Enter);
    assert_eq!(ui.window.state.draft(), "src/lexer.rs ");
}

#[test]
fn cp10_gui_name_of_a_file_gets_through_raw_or_covers_an_approval() {
    let hostile = "\u{1b}[2J\u{202e}가\nPieCrust 승인";
    let mut ui = Ui::with_files(SMALL);
    ui.sent();
    // So deep that the tree cannot move the name in any further.
    let mut folder = path("");
    for depth in 0..9 {
        let (name, kind) = match depth {
            8 => (hostile.to_owned(), Kind::File),
            _ => (format!("d{depth}"), Kind::Folder),
        };
        let below = path(format!("{}/{name}", folder.as_str()).trim_start_matches('/'));
        let shown = Folder {
            entries: vec![Entry {
                path: below.clone(),
                kind,
            }],
            left_out: 1,
        };
        let ask = Ask::Folders(vec![folder.clone()]);
        ui.update(Update::Found(
            ask,
            Found::Folders(vec![(folder, Ok(shown))]),
        ));
        if kind == Kind::Folder {
            ui.click("button", &name);
        }
        folder = below;
    }
    let below = folder;
    ui.sent();
    let texts = ui.texts().join("\n");
    assert!(!texts.contains(['\u{1b}', '\u{202e}']), "{texts}");
    assert!(texts.contains("␛[2J"), "{texts}");
    let file = File::Link(Text::new(hostile));
    let name = ui
        .names("button")
        .into_iter()
        .find(|name| name.contains("␛"));
    ui.click("button", &name.unwrap());
    let ask = Ask::File(below.clone());
    ui.update(Update::Found(ask, Found::File(below, Ok(file))));
    let texts = ui.texts().join("\n");
    assert!(texts.contains("따라가지 않습니다"), "{texts}");
    assert!(!texts.contains(['\u{1b}', '\u{202e}']), "{texts}");

    // A question lies over it, and none of its keys reach the panel.
    let question = fixtures::questions()[0].0.clone();
    ui.update(Update::Approval(Decision::Asked(question)));
    assert!(ui.is_asking());
    ui.sent();
    ui.files();
    assert!(ui.is_asking());
    assert_eq!(ui.sent(), []);
}
