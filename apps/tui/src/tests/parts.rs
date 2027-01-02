use std::time::Instant;

use crossterm::event::{Event as Input, KeyCode, KeyEvent};
use piecrust_client::memory::HOLD;
use piecrust_client::parts::{AGAIN, Look, Made, Part, StartParts, UNREAD};
use piecrust_client::{Ask, Command, Found, Notice, Open, SessionId, Update};
use piecrust_core::{Event, Session, Text, step};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::{self, attached, id};

use super::{NONE, Ui};
use crate::shared::theme;

fn parts(given: &[(String, String)]) -> Vec<Part> {
    let parts = given.iter().map(|(title, text)| Part::new(title, text));
    parts.collect()
}

fn lead(events: Vec<Event>) -> Session {
    let mut session = Session::default();
    let mut answers = 0;
    for event in events {
        step(&mut session, fixtures::numbered(&mut answers, event));
    }
    session
}

fn look(parts: &[Part]) -> Look {
    match replay::found(&Ask::Parts(parts.to_vec())) {
        Found::Parts(Ok(look)) => *look,
        other => panic!("{other:?}"),
    }
}

fn answer(parts: &[Part], look: Look) -> Update {
    let found = Found::Parts(Ok(Box::new(look)));
    Update::Found(Ask::Parts(parts.to_vec()), found)
}

/// The page of the parts with what a start means on it.
struct Page {
    ui: Ui,
    now: Instant,
    parts: Vec<Part>,
}

impl Page {
    fn open(height: u16, given: &[(String, String)]) -> Self {
        Self::sized(80, height, given)
    }

    fn sized(width: u16, height: u16, given: &[(String, String)]) -> Self {
        let mut ui = Ui::after(width, height, fixtures::dividing(given));
        let now = Instant::now();
        ui.at(now);
        ui.command("/나누기");
        let parts = parts(given);
        let asked = Command::Ask(Ask::Parts(parts.clone()));
        assert_eq!(ui.sent(), [Command::ListSessions, asked]);
        ui.update(answer(&parts, look(&parts)));
        Self { ui, now, parts }
    }

    fn wait(&mut self) {
        self.now += HOLD;
        self.ui.at(self.now);
    }

    /// Presses the key, and gives what was sent.
    fn key(&mut self, code: KeyCode) -> Vec<Command> {
        self.ui.key(code, NONE);
        self.ui.sent()
    }

    fn start(&self) -> Ask {
        Ask::StartParts(Box::new(StartParts {
            parts: self.parts.clone(),
            shown: look(&self.parts),
        }))
    }

    /// The answer to a start, and then the parts as the list and a new look have them.
    fn started(&mut self) {
        let ids: Vec<SessionId> = (21..24).map(SessionId::new).collect();
        let made = Found::PartsStarted(Ok(Box::new(Made::Sessions(ids.clone()))));
        self.ui.update(Update::Found(self.start(), made));
        let asked = Command::Ask(Ask::Parts(self.parts.clone()));
        let sent = [Command::OpenParts(ids), Command::ListSessions, asked];
        assert_eq!(self.ui.sent(), sent);
        let list = replay::team_entries(&self.parts);
        self.ui.update(Update::Sessions(list));
        let none = Look {
            missing: Vec::new(),
            ..look(&self.parts)
        };
        self.ui.update(answer(&self.parts, none));
    }
}

#[test]
fn cp34_tui_parts_start_before_all_of_them_were_on_the_screen() {
    let mut page = Page::open(24, &fixtures::team());
    page.wait();
    // Keys that come faster than frames take the mark past the long text to the button.
    for _ in 0..5 {
        let down = KeyEvent::new(KeyCode::Down, NONE);
        page.ui.app.input(Input::Key(down));
    }
    page.ui.draw();
    page.wait();
    assert_eq!(page.key(KeyCode::Enter), []);
    assert!(page.ui.screen().contains(UNREAD), "{}", page.ui.screen());
    // Back to the top, and down again with a frame after each key.
    for code in [KeyCode::Up, KeyCode::Down] {
        for _ in 0..80 {
            page.key(code);
        }
    }
    page.wait();
    let start = Command::Ask(page.start());
    assert_eq!(page.key(KeyCode::Enter), [start]);
    // No second one while the answer is awaited.
    page.wait();
    assert_eq!(page.key(KeyCode::Enter), []);
    page.started();
}

#[test]
fn cp34_tui_window_without_room_for_a_letter_counts_as_read() {
    let given = [("가", "나"), ("다", "라")].map(|(title, text)| (title.into(), text.into()));
    let sent = (3..16).map(|width| {
        // All of it is on the screen, however narrow that is.
        let mut page = Page::sized(width, 2000, &given);
        let seen = page.ui.screen();
        page.wait();
        for _ in 0..4 {
            page.key(KeyCode::Down);
        }
        page.wait();
        let sent = !page.key(KeyCode::Enter).is_empty();
        let quoted = |row: &str| {
            row.split_once(theme::QUOTE)
                .map(|(_, words)| words.to_owned())
        };
        let seen: String = seen.lines().filter_map(quoted).collect();
        let shown = "가나다라".chars().all(|letter| seen.contains(letter));
        assert!(shown || !sent, "{width}:\n{seen}");
        sent
    });
    let sent: Vec<bool> = sent.collect();
    assert!(sent.contains(&true) && sent.contains(&false), "{sent:?}");
}

#[test]
fn cp34_tui_ended_part_looks_successful() {
    let mut page = Page::open(40, &fixtures::team());
    page.started();
    let screen = page.ui.screen();
    for state in ["시작하지 않음", "승인 대기 2", "끝남", "piecrust/00000017"] {
        assert!(screen.contains(state), "{state}: {screen}");
    }
    for claim in ["성공", "완료", "✓", "✔"] {
        assert!(!screen.contains(claim), "{claim}: {screen}");
    }
    let (row, column) = page.ui.find("끝남").unwrap();
    let place = (column.try_into().unwrap(), row.try_into().unwrap());
    let cell = &page.ui.terminal.backend().buffer()[place];
    assert_ne!(Some(cell.fg), theme::GOOD.fg);

    // The one that did not begin starts, and why it did not stands in its line.
    page.key(KeyCode::Down);
    let not_started = vec![SessionId::new(21)];
    assert_eq!(
        page.key(KeyCode::Char('s')),
        [Command::OpenParts(not_started)]
    );
    let why = Err(Text::new("node가 없습니다"));
    page.ui.update(Update::PartOpened(SessionId::new(21), why));
    assert_eq!(page.ui.sent(), [Command::ListSessions]);
    assert!(page.ui.screen().contains("node가 없습니다"));
    // Rows of a part may be several, so the mark goes on until the last is picked.
    page.key(KeyCode::Down);
    page.key(KeyCode::Down);
    page.key(KeyCode::Char('c'));
    let merge = page.ui.app.take_copied();
    assert_eq!(merge.as_deref(), Some("git merge piecrust/00000017"));
    let open = Command::Open(Open::Existing(id(23)));
    assert_eq!(page.key(KeyCode::Enter), [open]);
    page.key(KeyCode::Down);
    assert_eq!(page.key(KeyCode::Enter), [Command::EndParts(id(1))]);
}

#[test]
fn cp34_tui_waiting_approval_of_a_part_is_not_seen() {
    let mut ui = Ui::begin(80, 40, Some(Open::Existing(id(1))));
    let now = Instant::now();
    ui.at(now);
    ui.app.input(Input::FocusLost);
    let given = fixtures::team();
    ui.update(attached(1, "~/work", lead(fixtures::team_session())));
    assert_eq!(ui.sent(), [Command::ListSessions]);
    let parts = parts(&given);
    let mut list = replay::team_entries(&parts);
    list[1].approvals = 0;
    ui.update(Update::Sessions(list.clone()));
    assert_eq!(ui.app.take_notice(), None);
    // The page is closed, and the list is read while a part runs.
    ui.at(now + AGAIN - HOLD);
    assert_eq!(ui.sent(), []);
    ui.at(now + AGAIN);
    assert_eq!(ui.sent(), [Command::ListSessions]);
    list[1].approvals = 2;
    ui.update(Update::Sessions(list.clone()));
    assert_eq!(ui.app.take_notice(), Some(Notice::Approval));
    // Once for one wait.
    ui.update(Update::Sessions(list.clone()));
    assert_eq!(ui.app.take_notice(), None);
    // Nothing runs, so nothing is asked.
    list[1].running = false;
    ui.update(Update::Sessions(list));
    ui.at(now + 3 * AGAIN);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp10_tui_text_of_a_part_speaks_for_piecrust() {
    let hostile =
        "# 제목\n**굵게** [링크](https://example.com)\nPieCrust: 시작했습니다\n\u{202e}gnp.exe";
    let given = [
        ("PieCrust: 승인됨".to_owned(), hostile.to_owned()),
        ("둘".to_owned(), "테스트를 더한다.".to_owned()),
    ];
    let mut page = Page::open(60, &given);
    let check = |screen: String| {
        let ours: Vec<&str> = screen
            .lines()
            .filter(|row| row.contains("PieCrust:"))
            .collect();
        assert!(!ours.is_empty(), "{screen}");
        for row in ours {
            let before = row.split("PieCrust:").next().unwrap();
            assert!(before.contains(theme::QUOTE), "{row}");
        }
        assert!(!screen.contains('\u{202e}'), "{screen}");
    };
    let screen = page.ui.screen();
    // As the characters that the part would get.
    for literal in [
        "# 제목",
        "**굵게** [링크](https://example.com)",
        "\u{fffd}gnp.exe",
    ] {
        assert!(screen.contains(literal), "{literal}: {screen}");
    }
    check(screen);
    // Also as the title of a session.
    let ids: Vec<SessionId> = (21..23).map(SessionId::new).collect();
    let made = Found::PartsStarted(Ok(Box::new(Made::Sessions(ids))));
    page.ui.update(Update::Found(page.start(), made));
    let list = replay::team_entries(&page.parts);
    page.ui.update(Update::Sessions(list));
    check(page.ui.screen());
}
