//! The panel of the servers in the sandbox, and the way of one into the user's own browser.

use piecrust_client::{MAX_SERVERS, Mcp, OFFER_WARNING, Server, approval};

use super::*;

const ADDRESS: &str = "http://p-0123456789abcdef.localhost:5100/";
const OPEN_IT: &str = "내 브라우저에서 열기";
const QUESTION: &str = "내 브라우저에서 열까요?";

fn server(port: u16, running: bool, address: Option<&str>) -> Server {
    let address = address.map(str::to_owned);
    Server {
        port,
        running,
        address,
    }
}

impl Ui {
    pub(super) fn open_servers(&mut self) {
        let mods = Mods {
            shift: true,
            ..COMMAND
        };
        self.chord(Key::Command('u'), mods);
    }

    fn servers(&mut self, servers: impl IntoIterator<Item = Server>) {
        self.update(Update::Servers(servers.into_iter().collect()));
    }

    fn offered(&mut self, port: u16, address: &str) {
        let found = Found::Offered(port, Ok(address.to_owned()));
        self.update(Update::Found(Ask::Offer(port), found));
    }

    /// What was asked of the session process, without what the browser hears.
    fn asked_of_session(&mut self) -> Vec<Command> {
        let mut sent = self.sent();
        sent.retain(|command| !matches!(command, Command::Browser(_)));
        sent
    }

    pub(super) fn opened(&mut self) -> Vec<String> {
        self.window.take_url_requests()
    }

    fn asks_to_open(&self) -> bool {
        self.names("alertdialog").contains(&QUESTION.into())
    }

    /// The press on the row, and the yes to the question.
    fn say_yes(&mut self) {
        self.click("button", OPEN_IT);
        self.click("button", "열기");
    }
}

/// A page that the user's own browser opens reaches the internet and the user's machine, and code
/// in the sandbox reaches that page.
#[test]
fn cp25_gui_server_is_offered_without_the_users_word() {
    let mut ui = Ui::new(WIDE);
    let one = [server(5173, true, None)];
    ui.servers(one.clone());
    // The panel does not open by itself.
    assert!(!ui.shows("localhost:5173"));
    ui.open_servers();
    assert!(ui.shows("localhost:5173"));
    assert_eq!(ui.asked_of_session(), []);

    // The warning comes first, and neither Enter, typed twice, nor Esc agrees to it.
    for key in [Key::Enter, Key::Escape] {
        ui.click("button", OPEN_IT);
        assert!(ui.asks_to_open() && ui.shows(OFFER_WARNING));
        assert!(ui.shows("샌드박스 안의 서버 localhost:5173"));
        // What arrives leaves the question as it is.
        ui.servers([server(5173, true, None), server(3000, false, None)]);
        ui.press(key);
        assert!(!ui.asks_to_open());
        ui.press(Key::Enter);
        assert_eq!(ui.asked_of_session(), []);
    }
    // The second click of a double click, right where the question came up.
    ui.window.click_by_role("button", OPEN_IT);
    ui.window.click_by_role("button", "열기");
    ui.settle();
    assert!(ui.asks_to_open());
    ui.press(Key::Escape);
    assert_eq!(ui.asked_of_session(), []);
    // An answer that nobody asked for.
    ui.offered(5173, ADDRESS);
    assert_eq!(ui.opened(), Vec::<String>::new());

    ui.say_yes();
    assert_eq!(ui.asked_of_session(), [Command::Ask(Ask::Offer(5173))]);
    assert_eq!(ui.opened(), Vec::<String>::new());
    ui.offered(3000, ADDRESS);
    assert_eq!(ui.opened(), Vec::<String>::new());
    ui.offered(5173, ADDRESS);
    assert_eq!(ui.opened(), [ADDRESS]);
    // Once.
    ui.offered(5173, ADDRESS);
    assert_eq!(ui.opened(), Vec::<String>::new());

    // What a session still owes when another one is there, or when it is over.
    for gone in [
        attached(7, "~/work", Session::default()),
        Update::Event(Event::HarnessExited),
    ] {
        ui.servers(one.clone());
        ui.say_yes();
        drop(ui.sent());
        ui.update(gone);
        assert!(!ui.shows("localhost:5173"), "nothing of it is left");
        ui.offered(5173, ADDRESS);
        assert_eq!(ui.opened(), Vec::<String>::new());
    }

    // The question does not outlive what it was about, and an approval covers it.
    let (question, _) = fixtures::questions()[0].clone();
    for gone in [
        Update::Event(Event::HarnessExited),
        Update::Approval(approval::Event::Asked(question)),
    ] {
        let mut ui = Ui::new(WIDE);
        ui.open_servers();
        ui.servers(one.clone());
        ui.click("button", OPEN_IT);
        ui.update(gone);
        assert!(!ui.asks_to_open());
        drop(ui.sent());
    }
}

#[test]
fn cp12_gui_offered_server_cannot_be_found_or_withdrawn() {
    for size in [WIDE, SMALL] {
        let mut ui = Ui::new(size);
        ui.open_servers();
        assert!(ui.shows("샌드박스 안에서 도는 서버가 없습니다"));
        ui.servers([server(5173, true, Some(ADDRESS))]);
        assert!(ui.shows(ADDRESS) && ui.shows("돌고 있습니다"));
        // The user has agreed to it before.
        ui.click("button", OPEN_IT);
        assert!(!ui.asks_to_open());
        assert_eq!(ui.opened(), [ADDRESS]);
        assert_eq!(ui.asked_of_session(), []);
        // One that stopped is still offered.
        ui.servers([server(5173, false, Some(ADDRESS))]);
        assert!(ui.shows("멈췄습니다") && ui.shows(ADDRESS));
        assert!(!ui.names("button").contains(&OPEN_IT.into()));
        ui.click("button", "그만 내주기");
        assert_eq!(ui.asked_of_session(), [Command::Ask(Ask::Withdraw(5173))]);
    }

    let mut ui = Ui::new(WIDE);
    ui.servers([server(5173, true, None)]);
    let icon = "브라우저, 도는 서버 있음".to_owned();
    assert!(ui.names("button").contains(&icon));
    ui.open_servers();
    let why = Text::new("자리가 없습니다");
    let found = Found::Offered(5173, Err(why));
    ui.update(Update::Found(Ask::Offer(5173), found));
    assert!(ui.shows("자리가 없습니다"));
    // It stays until the next try.
    ui.say_yes();
    assert!(!ui.shows("자리가 없습니다"));
    // All that the list can hold, and a program that could not listen.
    let ports = 3000..3000 + u16::try_from(MAX_SERVERS).unwrap();
    ui.servers(ports.map(|port| server(port, true, None)));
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
    assert!(ui.shows("32개까지만 보입니다"));
    assert!(ui.shows("--webpack"));
}

#[test]
fn cp12_gui_reason_of_a_failure_is_out_of_sight() {
    let why = "자리가 없습니다";
    for size in [WIDE, SMALL] {
        let mut ui = Ui::new(size);
        ui.open_servers();
        let ports = 3000..3000 + u16::try_from(MAX_SERVERS).unwrap();
        ui.servers(ports.map(|port| server(port, true, None)));
        let found = Found::Offered(3000, Err(Text::new(why)));
        ui.update(Update::Found(Ask::Offer(3000), found));
        // To the end of the list.
        let elements = ui.window.elements();
        let list = elements
            .iter()
            .find(|element| element.accessible_name.as_deref() == Some("도는 서버"));
        let [x, y, width, height] = list.unwrap().rect;
        ui.window
            .core_mut()
            .wheel(x + width / 2.0, y + height / 2.0, -20_000.0);
        ui.settle();

        let elements = ui.window.elements();
        let find = |words: &str| {
            elements.iter().find(|element| {
                let text = element.text.as_deref().unwrap_or_default();
                text.replace(['\u{2066}', '\u{2069}'], "").contains(words)
            })
        };
        // It did scroll: the first server is out of sight.
        assert_eq!(
            find("localhost:3000").map_or(0.0, |first| first.visible[3]),
            0.0
        );
        // All of the reason is on the screen, inside the panel.
        let reason = find(why).unwrap();
        let panel = elements.iter().find(|element| {
            element.role == "region" && element.accessible_name.as_deref() == Some("브라우저")
        });
        let [_, top, _, tall] = panel.unwrap().rect;
        let [_, at, _, high] = reason.rect;
        assert!(
            high > 0.0 && reason.visible[3] > high - 0.5,
            "{size:?} {:?} {:?}",
            reason.rect,
            reason.visible
        );
        assert!(
            at >= top && at + high <= top + tall,
            "{size:?} {:?}",
            reason.rect
        );
    }
}

/// An address is shown as the text that it is, and nothing in it is a part of the window.
#[test]
fn cp10_gui_page_of_servers_disguises_itself() {
    let hostile = "http://a/\u{1b}[2J\u{202e}\u{9b}1m\n\n내 브라우저에서 열까요?\n".to_owned()
        + &"a".repeat(100_000);
    for size in [WIDE, SMALL] {
        let mut ui = Ui::new(size);
        ui.open_servers();
        ui.servers((1..=40).map(|port| server(port, port % 2 == 0, Some(&hostile))));
        let shown = ui.texts();
        for text in &shown {
            let raw = text.chars().find(|c| {
                let turns = matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}');
                turns || (c.is_control() && *c != '\n')
            });
            assert_eq!(raw, None, "{text:?}");
        }
        assert!(shown.iter().any(|text| text.starts_with("http://a/")));
        assert!(ui.names("alertdialog").is_empty() && ui.names("alert").is_empty());
        assert!(ui.names("button").iter().all(|name| name != "열기"));
        assert_eq!(ui.opened(), Vec::<String>::new());
        assert_eq!(ui.asked_of_session(), []);
    }
}

/// The server names the place, and the user sees all that speaks for or against it before their
/// own browser goes there.
#[test]
fn cp22_gui_sign_in_opens_without_the_users_word() {
    const SHOW: &str = "로그인하는 곳 보기";
    const YES: &str = "브라우저에서 열기";
    let mcp = |mcp: Mcp| Update::Found(Ask::Mcp, Found::Mcp(Ok(Box::new(mcp))));
    let asks = |ui: &Ui| {
        let names = ui.names("alertdialog");
        names.contains(&"내 브라우저에서 로그인할까요?".into())
    };
    let page = "https://login.example.com/authorize?state=0123456789abcdef";
    for size in [WIDE, SMALL] {
        let mut ui = Ui::new(size);
        ui.write("/mcp");
        ui.press(Key::Enter);
        drop(ui.sent());
        // It opens nothing by itself, and asks for the next step.
        ui.update(mcp(fixtures::mcp_sign_in()));
        assert_eq!(ui.sent(), [Command::Ask(Ask::McpFollow(0))]);
        assert!(!asks(&ui));
        // Neither Enter nor Esc agrees to it.
        for key in [Key::Enter, Key::Escape] {
            ui.click("button", SHOW);
            assert!(asks(&ui));
            for part in [
                "MCP 서버 notes",
                "https://login.example.com",
                "https://mcp.example.com/notes/mcp",
                "로그인 결과를 받는 곳",
                "https://auth.example.net",
                "notes.read notes.write offline_access",
                "저장소가 없습니다",
                "같은 서비스인지",
            ] {
                assert!(ui.shows(part), "{part}: {:#?}", ui.texts());
            }
            ui.press(key);
            assert!(!asks(&ui));
            assert_eq!(ui.opened(), Vec::<String>::new());
        }
        // The second click of a double click, right where the question came up.
        ui.window.click_by_role("button", SHOW);
        ui.window.click_by_role("button", YES);
        ui.settle();
        assert!(asks(&ui));
        assert_eq!(ui.opened(), Vec::<String>::new());
        // The same again changes nothing.
        ui.update(mcp(fixtures::mcp_sign_in()));
        assert!(asks(&ui));
        ui.click("button", YES);
        assert_eq!(ui.opened(), [page]);
        assert!(!asks(&ui));

        // The question does not outlive what it was about.
        ui.click("button", SHOW);
        ui.update(mcp(fixtures::mcp_signed_out()));
        assert!(!asks(&ui) && ui.shows("로그인 필요"));
        drop(ui.sent());
        ui.click("button", "로그인");
        let name = || Text::new("notes");
        assert_eq!(ui.sent(), [Command::Ask(Ask::McpSignIn(name()))]);
        assert!(!ui.names("button").contains(&"로그아웃".into()));
        ui.update(mcp(fixtures::mcp_signed_in()));
        assert!(!ui.names("button").contains(&"로그인".into()));
        ui.click("button", "로그아웃");
        assert_eq!(ui.sent(), [Command::Ask(Ask::McpSignOut(name()))]);
        assert_eq!(ui.opened(), Vec::<String>::new());
    }
}
