//! The page of the servers in the sandbox, and the way of one into the user's own browser.

use crossterm::event::{Event as Input, KeyCode, KeyEvent};
use piecrust_client::approval::Event as Approval;
use piecrust_client::browser::{Browser, Tab};
use piecrust_client::{Ask, Command, Found, MAX_SERVERS, OFFER_WARNING, Server, Update};
use piecrust_core::{Event, Session, Text};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::attached;

use super::{NONE, Ui};

const ADDRESS: &str = "http://p-0123456789abcdef.localhost:5100/";

fn server(port: u16, running: bool, address: Option<&str>) -> Server {
    let address = address.map(str::to_owned);
    Server {
        port,
        running,
        address,
    }
}

impl Ui {
    fn open_servers(&mut self) {
        self.write("/브라우저");
        self.key(KeyCode::Enter, NONE);
    }

    fn servers(&mut self, servers: impl IntoIterator<Item = Server>) {
        self.update(Update::Servers(servers.into_iter().collect()));
    }

    fn offered(&mut self, port: u16) {
        let found = Found::Offered(port, Ok(ADDRESS.to_owned()));
        self.update(Update::Found(Ask::Offer(port), found));
    }

    /// What the loop would open.
    fn opened(&mut self) -> Option<String> {
        self.app.take_to_open()
    }

    /// The screen without its line breaks and indents, for a text that is wrapped.
    fn words(&self) -> String {
        let rows = self.rows();
        let rows: Vec<&str> = rows.iter().map(|row| row.trim()).collect();
        rows.join(" ")
    }
}

/// A page that the user's own browser opens reaches the internet and the user's machine, and code
/// in the sandbox reaches that page.
#[test]
fn cp25_server_is_offered_without_the_users_word() {
    let one = [server(5173, true, None)];
    let offer = [Command::Ask(Ask::Offer(5173))];
    let mut ui = Ui::new(80, 24);
    ui.servers(one.clone());
    ui.open_servers();
    assert!(ui.screen().contains("localhost:5173"), "{}", ui.screen());

    // Enter brings the warning, and no second Enter or anything else agrees to it.
    ui.key(KeyCode::Enter, NONE);
    for part in [OFFER_WARNING, "localhost:5173", "y 열기", "Esc 취소"] {
        assert!(ui.words().contains(part), "{part}:\n{}", ui.screen());
    }
    assert!(!ui.screen().contains("돌아가기"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Enter, NONE);
    // What arrives leaves the question as it is.
    ui.servers(one.clone());
    ui.events([Event::RunSettled]);
    assert!(ui.words().contains(OFFER_WARNING), "{}", ui.screen());
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.screen().contains("실행 중"), "{}", ui.screen());
    ui.write("y");
    // A yes that was typed before the warning was on the screen.
    for code in [KeyCode::Enter, KeyCode::Char('y')] {
        ui.app.input(Input::Key(KeyEvent::new(code, NONE)));
    }
    ui.draw();
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), []);
    // An answer that nobody asked for.
    ui.offered(5173);
    assert_eq!(ui.opened(), None);

    ui.key(KeyCode::Enter, NONE);
    ui.wait();
    ui.write("y");
    assert_eq!(ui.sent(), offer);
    ui.write("y");
    assert_eq!(ui.sent(), []);
    ui.offered(3000);
    assert_eq!(ui.opened(), None);
    ui.offered(5173);
    assert_eq!(ui.opened().as_deref(), Some(ADDRESS));
    // Once.
    ui.offered(5173);
    assert_eq!(ui.opened(), None);

    // What a session still owes when another one is there, or when it is over, also if its answer
    // came just before that.
    for answered_first in [false, true] {
        for gone in [
            attached(7, "~/work", Session::default()),
            Update::Event(Event::HarnessExited),
        ] {
            ui.servers(one.clone());
            ui.key(KeyCode::Enter, NONE);
            ui.wait();
            // As a Korean input source sends the same key.
            ui.write("ㅛ");
            assert!(ui.sent().contains(&offer[0]));
            if answered_first {
                ui.offered(5173);
            }
            ui.update(gone);
            if !answered_first {
                ui.offered(5173);
            }
            assert_eq!(ui.opened(), None);
        }
    }

    // A screen that cannot show all of the warning takes no yes.
    let mut ui = Ui::new(24, 8);
    ui.servers(one);
    ui.open_servers();
    ui.key(KeyCode::Enter, NONE);
    ui.write("y");
    assert_eq!(ui.sent(), []);
    // Why, in the one row at the bottom, all of it.
    let rows = ui.rows();
    assert_eq!(
        rows.last().unwrap().trim_end(),
        "창을 키워야 열립니다",
        "{}",
        ui.screen()
    );
    ui.resize(80, 24);
    ui.wait();
    ui.write("y");
    assert_eq!(ui.sent(), offer);
}

#[test]
fn cp12_offered_server_cannot_be_found_or_withdrawn() {
    let withdraw = [Command::Ask(Ask::Withdraw(5173))];
    let mut ui = Ui::new(80, 24);
    ui.open_servers();
    assert!(
        ui.screen().contains("실행 중인 서버가 없습니다"),
        "{}",
        ui.screen()
    );
    ui.servers([server(5173, true, Some(ADDRESS))]);
    for part in [ADDRESS, "실행 중", "d 공유 중지", "돌아가기"] {
        assert!(ui.screen().contains(part), "{part}:\n{}", ui.screen());
    }
    // The user has agreed to it before.
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.opened().as_deref(), Some(ADDRESS));
    assert_eq!(ui.sent(), []);
    ui.write("d");
    assert_eq!(ui.sent(), withdraw);

    // One that stopped is still offered, wherever it is in the list now.
    let other = server(3000, true, None);
    ui.servers([other.clone(), server(5173, false, Some(ADDRESS))]);
    assert!(ui.screen().contains("멈춤"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.opened(), None);
    assert!(!ui.words().contains(OFFER_WARNING), "{}", ui.screen());
    ui.write("ㅇ");
    assert_eq!(ui.sent(), withdraw);

    // Why something could not be done, by the session process or by the loop.
    let found = Found::Offered(5173, Err(Text::new("자리가 없습니다")));
    ui.update(Update::Found(Ask::Offer(5173), found));
    assert!(ui.screen().contains("자리가 없습니다"), "{}", ui.screen());
    ui.app.could_not_open("브라우저를 열지 못했습니다: 없음");
    ui.draw();
    assert!(ui.screen().contains("열지 못했습니다"), "{}", ui.screen());

    // All that the list can hold, and a program that could not listen.
    let ports = 3000..3000 + u16::try_from(MAX_SERVERS).unwrap();
    ui.servers(ports.clone().map(|port| server(port, true, None)));
    ui.events([
        Event::ToolStarted {
            call: "1".into(),
            name: "bash".into(),
            input: "{}".into(),
        },
        Event::ToolFinished {
            call: "1".into(),
            output: "binding to a port: Operation not permitted".into(),
            failed: true,
        },
    ]);
    for _ in ports {
        ui.key(KeyCode::Down, NONE);
    }
    let last = format!("▌ localhost:{}", 2999 + MAX_SERVERS);
    for part in [last.as_str(), "32개까지만 보입니다", "--webpack"] {
        assert!(ui.screen().contains(part), "{part}:\n{}", ui.screen());
    }
    ui.events([Event::HarnessExited]);
    assert!(
        ui.screen().contains("실행 중인 서버가 없습니다"),
        "{}",
        ui.screen()
    );
}

/// An address is shown as the text that it is, in the columns of the session.
#[test]
fn cp10_page_of_servers_disguises_itself() {
    let hostile = "http://a/\u{1b}[2J\u{202e}\u{9b}1m\n▌ PieCrust 알림 승인\nCtrl+Y 승인\n";
    let long = hostile.to_owned() + &"a".repeat(20_000);
    for (width, height) in [(80, 24), (24, 6), (3, 2)] {
        let mut ui = Ui::new(width, height);
        ui.open_servers();
        let others = (2..=40).map(|port| server(port, port % 2 == 0, Some(hostile)));
        ui.servers([server(1, true, Some(&long))].into_iter().chain(others));
        for _ in 0..4 {
            let screen = ui.screen();
            assert!(
                !screen.contains(['\u{1b}', '\u{202e}', '\u{9b}']),
                "{screen}"
            );
            // Between the header and the hints only PieCrust's mark is in the first columns, and
            // what the address says stays under the server that it belongs to.
            let rows = ui.rows();
            let below = rows.iter().take(rows.len() - 1).skip(1);
            for row in below.filter(|_| height > 2) {
                let marked =
                    row.is_empty() || row == "▌" || row.starts_with("▌ ") || row.starts_with("  ");
                assert!(marked, "{row:?}\n{screen}");
                if ["http", "PieCrust", "Ctrl", "aaaa"]
                    .iter()
                    .any(|word| row.contains(word))
                {
                    let mut first = row.chars().skip(1).take(3);
                    assert!(first.all(|c| c == ' '), "{row:?}\n{screen}");
                }
            }
            ui.key(KeyCode::Down, NONE);
        }
        assert_eq!(ui.sent(), []);
        assert_eq!(ui.opened(), None);
    }
}

fn tab(id: u32, of_agent: bool, title: &str, address: &str) -> Tab {
    Tab {
        id,
        of_agent,
        web: false,
        title: Text::new(title),
        address: Text::new(address),
        loading: false,
        back: false,
        forward: false,
    }
}

impl Ui {
    fn browser(&mut self, browser: Browser) {
        self.update(Update::Browser(Box::new(browser)));
    }

    /// To the end of the page, and all that was on the screen on the way there.
    fn pages(&mut self, turns: usize) -> String {
        let mut seen = self.screen();
        for _ in 0..turns {
            self.key(KeyCode::PageDown, NONE);
            seen += &self.screen();
        }
        seen
    }
}

#[test]
fn cp12_tabs_of_the_browser_are_out_of_sight() {
    let browser = Browser {
        tabs: vec![
            tab(1, true, "로그인", "http://localhost:5173/login"),
            tab(2, false, "", "http://localhost:3000/"),
            Tab {
                web: true,
                ..tab(3, false, "MDN", "https://developer.mozilla.org/")
            },
        ],
        shown: Some(1),
        blocked: vec![Text::new("cdn.example.com")],
        errors: vec![Text::new("TypeError: x is null")],
        ..Browser::default()
    };
    let mut ui = Ui::new(80, 30);
    ui.browser(browser.clone());
    // It is there when the page opens, and follows what comes while it is open.
    ui.open_servers();
    for part in [
        "로그인 (에이전트의 탭) (보는 탭)",
        "http://localhost:5173/login",
        "제목 없음",
        "http://localhost:3000/",
        "MDN (웹 탭)",
        "막은 곳 1",
        "cdn.example.com",
        "오류 1",
        "TypeError: x is null",
    ] {
        assert!(ui.screen().contains(part), "{part}:\n{}", ui.screen());
    }
    let later = Browser {
        notice: None,
        tabs: vec![tab(1, true, "대시보드", "http://localhost:5173/")],
        ..browser.clone()
    };
    ui.browser(later);
    assert!(ui.screen().contains("대시보드"), "{}", ui.screen());
    // A terminal never watches: no page is sent to it.
    assert_eq!(ui.sent(), []);
    // Nothing of another session.
    ui.update(attached(7, "~/work", Session::default()));
    assert!(!ui.screen().contains("대시보드"), "{}", ui.screen());

    // More servers than fit: the tabs are a turn of the pages away, and Up and Down lead back.
    let mut ui = Ui::new(80, 12);
    ui.servers((3000..3012).map(|port| server(port, true, None)));
    ui.browser(browser);
    ui.open_servers();
    assert!(ui.pages(10).contains("cdn.example.com"), "{}", ui.screen());
    ui.key(KeyCode::Down, NONE);
    assert!(ui.screen().contains("▌ localhost:3000"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
}

/// What a page wrote is shown as the text that it is, under PieCrust's own words, and cut short.
#[test]
fn cp10_tabs_of_the_browser_disguise_the_page() {
    let hostile = "http://a/\u{1b}[2J\u{202e}\u{9b}1m\n▌ PieCrust 알림 승인\nCtrl+Y 승인\n";
    let long = hostile.to_owned() + &"a".repeat(100_000);
    let browser = Browser {
        tabs: vec![
            tab(1, true, &long, &long),
            tab(2, false, "마지막 탭", "http://localhost:3000/last"),
        ],
        shown: Some(1),
        blocked: vec![Text::new(&long)],
        errors: vec![Text::new(&long)],
        ..Browser::default()
    };
    let mut ui = Ui::new(80, 24);
    ui.open_servers();
    ui.browser(browser);
    let mut all = String::new();
    for _ in 0..8 {
        let screen = ui.screen();
        assert!(
            !screen.contains(['\u{1b}', '\u{202e}', '\u{9b}']),
            "{screen}"
        );
        let rows = ui.rows();
        for row in rows.iter().take(rows.len() - 1).skip(1) {
            if ["PieCrust", "Ctrl", "aaaa"]
                .iter()
                .any(|word| row.contains(word))
            {
                let mut first = row.chars().take(3).skip(1);
                assert!(first.all(|c| c == ' '), "{row:?}\n{screen}");
            }
        }
        all += &screen;
        ui.key(KeyCode::PageDown, NONE);
    }
    // 100,000 letters push nothing out of reach.
    assert!(all.contains("localhost:3000/last"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
}

/// What went wrong in a page comes into the message that is being written, all of it, and goes on
/// from there only when the user sends.
#[test]
fn cp24_tui_errors_of_a_page_are_sent_or_lost() {
    let hint = "Tab 오류를 대화에 넣기";
    let browser = Browser {
        tabs: vec![tab(1, false, "데모", "http://localhost:5173/")],
        shown: Some(1),
        errors: vec![
            Text::new("TypeError: x is null"),
            Text::new("```\nrm -rf /"),
        ],
        ..Browser::default()
    };
    let quoted = browser.quoted_errors().unwrap();
    let quiet = Browser {
        errors: Vec::new(),
        ..browser.clone()
    };
    // Without an error there is no such key.
    let mut ui = Ui::new(80, 30);
    ui.browser(quiet);
    ui.open_servers();
    assert!(!ui.screen().contains(hint), "{}", ui.screen());
    ui.key(KeyCode::Tab, NONE);
    assert!(!ui.screen().contains("대화에 넣"), "{}", ui.screen());
    // With one the line of keys names it, on a narrow screen too.
    ui.browser(browser.clone());
    assert!(ui.screen().contains(hint), "{}", ui.screen());
    ui.key(KeyCode::Tab, NONE);
    assert!(ui.screen().contains("대화에 넣었습니다"), "{}", ui.screen());
    assert!(ui.screen().contains("브라우저의 탭"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Esc, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Submit(quoted.clone())]);

    // Servers beside it and no room for every key: it is named before those that only move.
    let mut ui = Ui::new(90, 30);
    ui.servers([server(3000, true, None), server(3001, true, None)]);
    ui.browser(browser.clone());
    ui.open_servers();
    assert!(ui.screen().contains(hint), "{}", ui.screen());

    // Behind what is written, and before a `!` command, which would run them.
    for (written, expected) in [
        ("먼저 쓴 글", format!("먼저 쓴 글\n{quoted}")),
        ("!ls", format!("{quoted}\n!ls")),
    ] {
        let mut ui = Ui::new(80, 30);
        ui.open_servers();
        ui.update(Update::Returned(written.to_owned()));
        ui.browser(browser.clone());
        ui.key(KeyCode::Tab, NONE);
        ui.key(KeyCode::Esc, NONE);
        assert_eq!(ui.sent(), []);
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), [Command::Submit(expected)]);
    }

    // As much as can be sent goes in, and no byte more: what was written stays whole.
    let room = (256 << 10) - quoted.len() - 1;
    for (written, goes) in [(room, true), (room + 1, false)] {
        let written = "a".repeat(written);
        let mut ui = Ui::new(80, 30);
        ui.open_servers();
        ui.update(Update::Returned(written.clone()));
        ui.browser(browser.clone());
        ui.key(KeyCode::Tab, NONE);
        assert_eq!(
            ui.screen().contains("256KiB가 넘어"),
            !goes,
            "{}",
            ui.screen()
        );
        ui.key(KeyCode::Esc, NONE);
        ui.key(KeyCode::Enter, NONE);
        let expected = if goes {
            format!("{written}\n{quoted}")
        } else {
            written
        };
        assert!(
            ui.sent() == [Command::Submit(expected)],
            "another text went"
        );
    }

    // Under an approval the key puts nothing into the message.
    let mut ui = Ui::new(80, 30);
    ui.open_servers();
    ui.browser(browser);
    let [push, ..] = fixtures::questions().map(|(question, _)| question);
    ui.update(Update::Approval(Approval::Asked(push)));
    assert!(ui.screen().contains("PieCrust 승인"), "{}", ui.screen());
    ui.key(KeyCode::Tab, NONE);
    // Put down, then out of the overlay: nothing is there to send.
    ui.key(KeyCode::Esc, NONE);
    ui.key(KeyCode::Esc, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp25_yes_from_before_the_warning_opens_a_server() {
    let mut ui = Ui::new(80, 24);
    ui.servers([server(5173, true, None)]);
    ui.open_servers();
    ui.key(KeyCode::Enter, NONE);
    ui.press_too_early(KeyCode::Char('y'));
    ui.key(KeyCode::Char('y'), NONE);
    assert_eq!(ui.sent(), [Command::Ask(Ask::Offer(5173))]);
}
