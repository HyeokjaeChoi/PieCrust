//! The panel of the files. What it knows of them is tested with `Tree`.

use piecrust_client::approval::Event as Decision;
use piecrust_client::browser::{Browser, Engine, ToBrowser, Watched};
use piecrust_client::files::{Entry, File, Files, Folder, Kind};
use piecrust_core::FilePath;
use piecrust_testkit::replay::found;

use super::browser_page::{running, watches};
use super::*;

const VIEW: &str = "브라우저로 보기";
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

    /// The panel with this one file open, as it was read. `None` while it is being read.
    fn with_open(size: (f32, f32), name: &str, read: Option<Result<File, Text>>) -> Self {
        let mut ui = Self::with_files(size);
        let file = Entry {
            path: path(name),
            kind: Kind::File,
        };
        let folder = Folder {
            entries: vec![file],
            left_out: 0,
        };
        let found = Found::Folders(vec![(path(""), Ok(folder))]);
        ui.update(Update::Found(Ask::Folders(vec![path("")]), found));
        ui.click("button", name);
        if let Some(read) = read {
            ui.is_read(name, read);
        }
        ui
    }

    fn is_read(&mut self, name: &str, read: Result<File, Text>) {
        let found = Found::File(path(name), read);
        self.update(Update::Found(Ask::File(path(name)), found));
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
            "latest, 링크",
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
    // Two ways back, one above the other, would be told apart by nobody.
    assert!(!ui.names("button").contains(&"돌아가기".into()));
    ui.click("button", "파일 목록으로");
    assert!(ui.names("button").contains(&"돌아가기".into()));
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
    assert!(ui.shows("샌드박스 안의 내용"));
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

/// What was read as a page.
fn page() -> Option<Result<File, Text>> {
    let text = Text::new("<h1>표</h1>");
    Some(Ok(File::Text { text, cut: None }))
}

/// What of it asks for a file.
fn views(said: &[ToBrowser]) -> Vec<ToBrowser> {
    let view = |message: &&ToBrowser| matches!(message, ToBrowser::View(_));
    said.iter().filter(view).cloned().collect()
}

/// Nothing that the agent or a session does shows a file in the browser, and a press does it once,
/// for what is on the screen then.
#[test]
fn cp24_file_opens_without_a_press_of_the_user() {
    const FILE: &str = "report.html";
    let [push, ..] = fixtures::questions().map(|(question, _)| question);
    let view = ToBrowser::View(path(FILE));
    let one = std::slice::from_ref(&view);
    let nobody = Browser {
        watched: Watched::ByNobody,
        ..running()
    };

    // Not when it is read, not when a run has changed it, and not with what the browser says.
    let mut ui = Ui::with_open(WIDE, FILE, page());
    ui.events([Event::RunStarted, Event::RunSettled]);
    ui.is_read(FILE, page().unwrap());
    ui.state(&running());
    ui.seconds(1);
    assert_eq!(ui.said(), []);

    // One press: the panel comes, and the file is asked for once this window watches.
    ui.state(&nobody);
    ui.click("button", VIEW);
    ui.seconds(1);
    let said = ui.said();
    assert!(watches(&said), "{said:?}");
    ui.state(&running());
    assert_eq!(views(&ui.said()), one);
    ui.state(&running());
    ui.events([Event::RunStarted, Event::RunSettled]);
    ui.seconds(1);
    assert_eq!(views(&ui.said()), []);
    // Without Chrome the panel says why there is none.
    ui.state(&Browser {
        engine: Engine::Failed(Text::new("Chrome을 찾지 못했습니다")),
        watched: Watched::Here,
        ..Browser::default()
    });
    assert!(ui.shows("Chrome을 찾지 못했습니다"), "{:#?}", ui.texts());

    // The panel was closed: this window says that it watches before it asks, also where the last
    // word of the session is still that it does.
    for last in [nobody.clone(), running()] {
        ui.files();
        ui.state(&last);
        assert_eq!(views(&ui.said()), []);
        ui.click("button", VIEW);
        let mut said = ui.said();
        ui.state(&running());
        said.extend(ui.said());
        assert_eq!(views(&said), one, "{said:?}");
        let watch = |message: &ToBrowser| matches!(message, ToBrowser::Watch { .. });
        let watched = said.iter().position(watch);
        let asked = said.iter().position(|message| *message == view);
        assert!(watched.is_some() && watched < asked, "{said:?}");
    }

    // Closed, or hidden by a page in a narrow window, before this one watches.
    let shift = Mods {
        shift: true,
        ..COMMAND
    };
    for (size, letter, mods) in [(WIDE, 'u', shift), (SMALL, 'b', COMMAND)] {
        let mut ui = Ui::with_open(size, FILE, page());
        ui.click("button", VIEW);
        drop(ui.sent());
        ui.chord(Key::Command(letter), mods);
        ui.state(&running());
        ui.chord(Key::Command(letter), mods);
        ui.state(&running());
        ui.seconds(1);
        let said = ui.said();
        assert!(said.iter().any(|m| matches!(m, ToBrowser::Watch { .. })));
        assert_eq!(views(&said), [], "{size:?}");
    }

    // Under an open card the button does nothing, by no key and no click.
    let mut ui = Ui::with_open(WIDE, FILE, page());
    drop(ui.sent());
    let [x, y, w, h] = ui.rect_of("button", VIEW).unwrap();
    ui.window.focus_by_role("button", VIEW);
    ui.asks(&push);
    ui.seconds(1);
    ui.press(Key::Enter);
    ui.press(Key::Text(" ".into()));
    ui.press_at(x + w / 2.0, y + h / 2.0);
    ui.state(&running());
    assert_eq!(ui.said(), []);
    assert!(ui.is_asking());
    ui.click("button", "나중에");
    ui.state(&running());
    ui.seconds(1);
    assert_eq!(ui.said(), []);

    // A card that comes while the press waits ends it.
    let mut ui = Ui::with_open(WIDE, FILE, page());
    ui.click("button", VIEW);
    drop(ui.sent());
    ui.asks(&push);
    ui.state(&running());
    ui.seconds(1);
    ui.click("button", "나중에");
    ui.state(&running());
    ui.seconds(1);
    assert_eq!(views(&ui.said()), []);

    // Another session, one that is being opened, and the same one over a new link.
    for other in ["attached", "opening", "lost"] {
        let mut ui = Ui::with_open(WIDE, FILE, page());
        ui.click("button", VIEW);
        drop(ui.sent());
        match other {
            "attached" => ui.update(attached(2, "~/other", Session::default())),
            "opening" => ui.chord(Key::Command('n'), COMMAND),
            _ => {
                ui.lose_link();
                ui.update(attached(9, "~/work", Session::default()));
            }
        }
        ui.state(&running());
        ui.seconds(1);
        let said = ui.said();
        assert_eq!(views(&said), [], "{other}: {said:?}");
    }
}

#[test]
fn cp24_gui_button_is_missing_or_on_a_file_that_no_page_shows() {
    let binary = || Some(Ok(File::Binary(48_213)));
    let has = |ui: &Ui| ui.names("button").contains(&VIEW.into());
    let endings = [
        "html", "htm", "svg", "png", "jpg", "jpeg", "gif", "webp", "HTML", "Png",
    ];
    for ending in endings {
        let name = format!("a.{ending}");
        for read in [page(), binary()] {
            assert!(has(&Ui::with_open(SMALL, &name, read)), "{name}");
        }
    }
    let link = Some(Ok(File::Link(Text::new("a.html"))));
    let unread = Some(Err(Text::new("읽을 수 없습니다")));
    for (name, read) in [
        ("a.rs", page()),
        ("a.pdf", binary()),
        ("a.html.txt", page()),
        ("a.xhtml", page()),
        ("html", page()),
        ("Makefile", page()),
        ("x.html", link),
        ("x.html", Some(Ok(File::Other))),
        ("x.html", unread),
        ("x.png", None),
    ] {
        let ui = Ui::with_open(SMALL, name, read);
        assert!(!has(&ui), "{name}: {:#?}", ui.texts());
    }

    // It has its name for a screen reader, and Enter presses it.
    for size in [WIDE, SMALL] {
        let mut ui = Ui::with_open(size, "a.svg", page());
        drop(ui.sent());
        ui.window.focus_by_role("button", VIEW);
        assert_eq!(ui.keyboard(), VIEW);
        // Whoever presses it knows before what a page gets by it.
        let [x, y, w, h] = ui.rect_of("button", VIEW).unwrap();
        ui.window.pointer_move(x + w / 2.0, y + h / 2.0);
        ui.seconds(2);
        let tip = ui.window.help_tooltip().unwrap().0;
        assert!(tip.contains("파일을 읽을 수 있습니다"), "{tip}");
        ui.press(Key::Enter);
        ui.state(&running());
        let view = ToBrowser::View(path("a.svg"));
        assert_eq!(views(&ui.said()), [view], "{size:?}");
    }
}
