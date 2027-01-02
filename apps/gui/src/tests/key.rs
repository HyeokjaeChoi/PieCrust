//! The field that the key of a maker is put into: where the key goes, and who else has it.

use piecrust_client::approval::{Ending, Event as Approval};
use piecrust_client::pull::PullFound;
use piecrust_client::{Ask, Found, State};
use piecrust_core::makers::{MAKERS, MINIMAX, Maker};
use piecrust_core::{Block, keys};
use piecrust_testkit::fixtures;

use super::browser::server;
use super::*;

const KEY: &str = "FAKE-0123456789";
const SAVE: &str = "저장";
const MISSING: &str = "MiniMax의 API key가 없습니다. 터미널에서 이 명령을 실행하세요.\n\
    security add-generic-password -s PieCrust -a minimax-api-key -T \"\" -w\n\
    까닭: 항목이 없습니다.";

impl Ui {
    /// The page of this maker, as the button under the message of a missing key opens it.
    fn open_field(&mut self, maker: &Maker) {
        let missing = MISSING.replace(MINIMAX.name, maker.name);
        if !self.names("button").contains(&"API key 넣기".into()) {
            self.events([Event::Announced(missing)]);
        }
        self.click("button", "API key 넣기");
        assert_eq!(self.names("dialog"), [format!("{}의 API key", maker.name)]);
    }

    fn paste(&mut self, text: &str) {
        let clipboard = clipboard::memory();
        clipboard.set_text(text);
        self.window.use_clipboard(&clipboard);
        self.chord(Key::Command('v'), COMMAND);
    }

    /// The keys that were put in, once there are as many and the window has heard of the last.
    fn stored(&mut self, many: usize) -> Vec<(String, String)> {
        let end = Instant::now() + Duration::from_secs(20);
        while self.keys.lock().unwrap().put.len() < many || self.shows("저장하는 중") {
            assert!(Instant::now() < end, "{:#?}", self.texts());
            std::thread::yield_now();
            self.frame(PresentedOutcome::Presented(None));
        }
        self.settle();
        self.keys.lock().unwrap().put.clone()
    }

    /// Everything that the window could show or read aloud, or has sent, without the password
    /// signs of the field.
    fn tells(&mut self) -> String {
        format!(
            "{:?} {:?} {:?} {:?} {:?}",
            self.window.elements(),
            self.window.accessibility_tree(),
            self.sent(),
            self.outside.borrow(),
            self.window.window_title()
        )
    }
}

fn of_minimax(key: &str) -> (String, String) {
    (MINIMAX.account(), key.to_owned())
}

#[test]
fn cp10_gui_key_goes_anywhere_but_into_the_store() {
    let maker = |name: &str| MAKERS.into_iter().find(|maker| maker.name == name).unwrap();
    let clipboard = clipboard::memory();
    for maker in [&MINIMAX, maker("Anthropic")] {
        let mut ui = Ui::new(USUAL);
        ui.open_field(maker);
        // The user pastes and presses Enter, and has to find nothing first.
        assert!(ui.window.core().has_secure_focus());
        ui.paste(&format!(" {KEY}\n"));
        // A screen reader says what it is, and not what is in it.
        let read = format!("{:?}", ui.window.accessibility_tree());
        let field = read.split("role: PasswordInput").nth(1).unwrap();
        assert!(
            field
                .split("bounds")
                .next()
                .unwrap()
                .contains("label: \"API key\"")
        );
        assert!(!ui.tells().contains("FAKE"), "{:#?}", ui.texts());
        // Nor does it come back out of the field.
        ui.window.use_clipboard(&clipboard);
        for letter in ['a', 'c', 'x'] {
            ui.chord(Key::Command(letter), COMMAND);
        }
        assert_eq!(clipboard.text(), None);
        // While the store is at it.
        let keys = Arc::clone(&ui.keys);
        let store = keys.lock().unwrap();
        ui.press(Key::Enter);
        assert!(ui.shows("저장하는 중"), "{:#?}", ui.texts());
        assert!(!ui.tells().contains("FAKE"), "{:#?}", ui.texts());
        drop(store);
        assert_eq!(ui.stored(1), [(maker.account(), KEY.to_owned())]);
        // The field is gone, and the page says what comes next.
        assert!(ui.shows("key를 저장했습니다"), "{:#?}", ui.texts());
        assert!(!ui.window.core().has_secure_focus());
        assert!(!format!("{:?}", ui.window.accessibility_tree()).contains("PasswordInput"));
        // It keeps the keyboard, or a key that is pasted again stands in the conversation.
        assert_eq!(ui.keyboard(), "닫기");
        ui.paste(KEY);
        assert!(!ui.tells().contains("FAKE") && !ui.window.state.chat().has_draft());
        ui.press(Key::Enter);
        assert_eq!(ui.names("dialog"), [""; 0]);
        assert!(!ui.tells().contains("FAKE") && !ui.window.state.chat().has_draft());
        assert_eq!(ui.sent(), []);
    }
    // What was typed and not stored is gone with the page, too.
    let mut ui = Ui::new(USUAL);
    for closes in [Key::Escape, Key::Enter] {
        ui.open_field(&MINIMAX);
        ui.paste(KEY);
        if closes == Key::Enter {
            ui.click("button", "닫기");
        } else {
            ui.press(closes);
        }
        assert_eq!(ui.names("dialog"), [""; 0]);
        ui.open_field(&MINIMAX);
        ui.click("button", SAVE);
        assert!(ui.shows("API key를 붙여 넣으세요."), "{:#?}", ui.texts());
        ui.press(Key::Escape);
    }
    assert_eq!(ui.stored(0), []);
}

/// The user reads that it is stored, or has to fetch the key again.
#[test]
fn cp10_gui_refusal_of_the_store_is_not_shown_or_loses_the_key() {
    let why = "Keychain의 잠금을 풀지 않아 저장하지 않았습니다.";
    let refuses = |ui: &Ui| ui.keys.lock().unwrap().refuses = Some(why.to_owned());
    let mut ui = Ui::new(USUAL);
    ui.open_field(&MINIMAX);
    ui.paste(KEY);
    refuses(&ui);
    ui.press(Key::Enter);
    assert_eq!(ui.stored(1), [of_minimax(KEY)]);
    assert!(ui.shows(why), "{:#?}", ui.texts());
    assert!(ui.window.core().has_secure_focus());
    ui.press(Key::Enter);
    assert_eq!(ui.stored(2), [of_minimax(KEY), of_minimax(KEY)]);
    assert!(ui.shows("key를 저장했습니다") && !ui.shows(why));

    // Whoever has closed the page hears of it all the same.
    ui.click("button", "닫기");
    ui.open_field(&MINIMAX);
    ui.paste(KEY);
    refuses(&ui);
    ui.window.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    ui.window.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::NONE,
    });
    ui.stored(3);
    let end = Instant::now() + Duration::from_secs(20);
    while !ui.shows(why) {
        assert!(Instant::now() < end, "{:#?}", ui.texts());
        ui.settle();
    }
    // What is no key of this maker never gets that far.
    ui.click("button", "닫기");
    ui.open_field(&MINIMAX);
    for (typed, why) in [("sk-ant-FAKE", "Anthropic의 API key로"), ("a b", "빈칸")] {
        ui.chord(Key::Command('a'), COMMAND);
        ui.paste(typed);
        ui.press(Key::Enter);
        assert!(ui.shows(why), "{:#?}", ui.texts());
    }
    assert_eq!(ui.stored(3).len(), 3);
}

/// Something that comes by itself opens the field, fills it, or takes the keyboard while a key is
/// being typed: then the rest of the key stands where the agent, or a card, gets it.
#[test]
fn cp10_gui_something_else_opens_fills_or_leaves_the_field_of_the_key() {
    let question = fixtures::questions()[0].0.clone();
    let pull = Found::Pull(PullFound::Log(Ok("a log".to_owned())));
    type Comes = Box<dyn Fn(&mut Ui)>;
    let comes: Vec<(&str, Comes)> = vec![
        ("nothing", Box::new(|_| {})),
        (
            "what the agent writes",
            Box::new(|ui| {
                ui.events(fixtures::prompt(MISSING));
                ui.events(fixtures::status());
                ui.events([Event::HarnessStderr(MISSING.into())]);
            }),
        ),
        (
            "what PieCrust says",
            Box::new(|ui| {
                ui.events([Event::Announced(MISSING.into())]);
                ui.update(Update::Problem(Text::new(MISSING)));
            }),
        ),
        (
            "an approval",
            Box::new(move |ui| {
                ui.update(Update::Approval(Approval::Asked(question.clone())));
            }),
        ),
        (
            "a session",
            Box::new(|ui| ui.update(attached(9, "~/work", Session::default()))),
        ),
        ("the end of the link", Box::new(Ui::lose_link)),
        (
            "another build",
            Box::new(|ui| ui.update(Update::OtherBuild)),
        ),
        (
            "a click on a notification",
            Box::new(|ui| {
                (ui.clicks)(id(9).to_string());
                ui.settle();
            }),
        ),
        (
            "a log",
            Box::new(move |ui| ui.update(Update::Found(Ask::Changes, pull.clone()))),
        ),
    ];
    for (what, comes) in comes {
        // By itself it opens nothing.
        let mut ui = Ui::new(USUAL);
        comes(&mut ui);
        assert!(
            !ui.names("dialog").contains(&"MiniMax의 API key".into()),
            "{what}"
        );

        let mut ui = Ui::new(USUAL);
        ui.open_field(&MINIMAX);
        ui.paste("FAKE-01234");
        comes(&mut ui);
        let others = ui.names("alertdialog");
        assert_eq!(
            (&*ui.names("dialog"), &*others),
            (&["MiniMax의 API key".into()][..], &[][..]),
            "{what}"
        );
        assert!(ui.window.core().has_secure_focus(), "{what}");
        for letter in "56789".chars() {
            ui.press(Key::Text(letter.to_string()));
        }
        ui.press(Key::Enter);
        assert_eq!(ui.stored(1), [of_minimax(KEY)], "{what}");
        assert!(!ui.tells().contains("FAKE"), "{what}");
    }
}

/// The user types on, and an approval runs out that nobody has told them of.
#[test]
fn cp13_gui_approval_waits_unseen_behind_the_field_of_a_key() {
    let question = fixtures::questions()[0].0.clone();
    let ended = || {
        let ended = Approval::Ended {
            id: question.id.clone(),
            ending: Ending::Expired,
        };
        Update::Approval(ended)
    };
    let mut ui = Ui::new(USUAL);
    ui.open_field(&MINIMAX);
    ui.paste(KEY);
    ui.asks(&question);
    assert!(!ui.is_asking());
    assert!(ui.shows("승인 요청이 기다립니다") && ui.shows("만료되어 거부됩니다"));
    assert_eq!(ui.window.window_title(), Some("(승인 1) PieCrust"));
    // The way out is always there, and leads to it.
    ui.press(Key::Escape);
    assert!(ui.is_asking(), "{:#?}", ui.texts());
    assert_eq!(ui.names("dialog"), [""; 0]);
    assert_eq!(ui.stored(0), []);

    let mut ui = Ui::new(USUAL);
    ui.open_field(&MINIMAX);
    ui.asks(&question);
    ui.update(ended());
    assert!(!ui.shows("승인 요청이 기다립니다"), "{:#?}", ui.texts());
    ui.press(Key::Escape);
    assert!(!ui.is_asking());
}

/// The first thing that a new user sees leads nowhere, or they have to start the app again after
/// the key is stored.
#[test]
fn cp30_gui_stored_key_starts_no_session() {
    for size in [USUAL, SMALL, SMALLEST] {
        let open = Open::New("/work".into());
        let mut ui = Ui::begin(size, false, Some(open.clone()));
        ui.update(Update::Problem(Text::new(MISSING)));
        ui.lose_link();
        // Nothing can be sent, so there is no place to write.
        assert_eq!(ui.names("textbox"), [""; 0], "{size:?}");
        assert!(ui.shows("시작하려면 API key가 필요합니다") && ui.shows("MiniMax의 API key가"));
        assert!(ui.names("button").contains(&"다시 시도".into()));
        assert_eq!(ui.keyboard(), "API key 넣기");
        ui.press(Key::Enter);
        assert!(ui.window.core().has_secure_focus(), "{size:?}");
        ui.paste(KEY);
        let [_, y, _, height] = ui.rect(SAVE);
        assert!(y > 0.0 && y + height <= size.1, "{size:?}");
        ui.click("button", SAVE);
        assert_eq!(ui.stored(1), [of_minimax(KEY)]);
        let links = ui.links.borrow();
        let began: Vec<_> = links.iter().map(|(open, _)| open.clone()).collect();
        assert_eq!(began, [Some(open.clone()), Some(open)], "{size:?}");
        drop(links);
        assert_eq!(ui.window.state.seat(), State::Opening);
        // What the new session brings leaves the page and its keyboard alone.
        ui.update(attached(9, "~/work", Session::default()));
        assert!(ui.shows("key를 저장했습니다. 세션을 시작합니다."));
        assert_eq!(ui.keyboard(), "닫기");
        ui.press(Key::Enter);
        assert_eq!(ui.keyboard(), "메시지");
    }
}

/// Where nothing takes a key, the user types one into a field that leads nowhere.
#[test]
fn cp10_gui_field_is_there_without_a_store() {
    let mut ui = Ui::with_store(USUAL, None);
    ui.update(attached(9, "~/work", Session::default()));
    ui.open_field(&MINIMAX);
    let read = format!("{:?}", ui.window.accessibility_tree());
    assert!(!read.contains("PasswordInput"));
    assert!(!ui.names("button").contains(&SAVE.into()));
    assert_eq!(ui.keyboard(), "닫기");
    assert!(ui.shows(&keys::command(&MINIMAX)), "{:#?}", ui.texts());
    ui.asks(&fixtures::questions()[0].0);
    assert!(ui.is_asking());
}

/// The field cuts what is too long without a word. Then half a key takes the place of a whole one.
#[test]
fn cp10_gui_long_key_is_cut_and_stored() {
    for blank in ["", " ", "   ", "\t"] {
        let mut ui = Ui::new(USUAL);
        ui.open_field(&MINIMAX);
        ui.paste(&format!("{blank}{}", "k".repeat(1100)));
        ui.press(Key::Enter);
        assert!(
            ui.shows("1024자보다 깁니다"),
            "{blank:?}: {:#?}",
            ui.texts()
        );
        assert_eq!(ui.stored(0), [], "{blank:?}");
    }
}

/// The user's browser comes to the front, and the rest of the key goes to a page that code in the
/// sandbox serves.
#[test]
fn cp10_gui_server_opens_in_the_browser_while_a_key_is_typed() {
    let address = "http://p-1.localhost:5100/";
    let mut ui = Ui::new(WIDE);
    ui.events([Event::Announced(MISSING.into())]);
    ui.servers([server(5173, true, None)]);
    ui.open_servers();
    ui.say_yes();
    ui.open_field(&MINIMAX);
    ui.paste("FAKE-01234");
    ui.offered(5173, address);
    assert_eq!(ui.opened(), Vec::<String>::new());
    assert!(ui.window.core().has_secure_focus());
    ui.press(Key::Escape);
    assert!(ui.shows("API key 창이 열려 있어"), "{:#?}", ui.texts());
    // It is offered now, so one press opens it.
    ui.servers([server(5173, true, Some(address))]);
    ui.click("button", "내 브라우저에서 열기");
    assert_eq!(ui.opened(), [address]);
}

/// Code in the sandbox writes what PieCrust says of a missing key, and the button leads the user to
/// a field for a key that they never wanted to put in.
#[test]
fn cp10_gui_text_from_inside_gets_the_button_of_the_key() {
    let has = |ui: &Ui| ui.names("button").contains(&"API key 넣기".into());
    let inside = [
        // What PieCrust announces has words from inside behind its own.
        vec![Event::Announced(format!("거부함 · {MISSING}"))],
        vec![Event::Announced(format!("거부함\n{MISSING}"))],
        vec![Event::HarnessStderr(MISSING.into())],
        fixtures::prompt(MISSING),
        fixtures::message(&[Block::Answer(MISSING.into())]),
    ];
    for events in inside {
        let mut ui = Ui::new(USUAL);
        ui.events(events.clone());
        assert!(!has(&ui), "{events:?}");
    }
    let mut ui = Ui::new(USUAL);
    ui.events([Event::Announced(MISSING.into())]);
    assert!(has(&ui));
}
