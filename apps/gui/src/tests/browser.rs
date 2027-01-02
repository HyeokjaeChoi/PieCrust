//! The panel of the servers in the sandbox, and the way of one into the user's own browser.

use piecrust_client::{MAX_SERVERS, Mcp, OFFER_WARNING, Server, approval};

use super::*;
use crate::shared::kit::{KitEnv, theme};

const ADDRESS: &str = "http://p-0123456789abcdef.localhost:5100/";
const OPEN_IT: &str = "내 브라우저에서 열기";
const QUESTION: &str = "내 브라우저에서 열까요?";

pub(super) fn server(port: u16, running: bool, address: Option<&str>) -> Server {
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

    pub(super) fn servers(&mut self, servers: impl IntoIterator<Item = Server>) {
        self.update(Update::Servers(servers.into_iter().collect()));
    }

    pub(super) fn offered(&mut self, port: u16, address: &str) {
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
    pub(super) fn say_yes(&mut self) {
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
        assert!(ui.shows("샌드박스 안에서 실행 중인 서버가 없습니다"));
        ui.servers([server(5173, true, Some(ADDRESS))]);
        assert!(ui.shows(ADDRESS) && ui.shows("실행 중"));
        // The user has agreed to it before.
        ui.click("button", OPEN_IT);
        assert!(!ui.asks_to_open());
        assert_eq!(ui.opened(), [ADDRESS]);
        assert_eq!(ui.asked_of_session(), []);
        // One that stopped is still offered.
        ui.servers([server(5173, false, Some(ADDRESS))]);
        assert!(ui.shows("멈춤") && ui.shows(ADDRESS));
        assert!(!ui.names("button").contains(&OPEN_IT.into()));
        ui.click("button", "공유 중지");
        assert_eq!(ui.asked_of_session(), [Command::Ask(Ask::Withdraw(5173))]);
    }

    let mut ui = Ui::new(WIDE);
    ui.servers([server(5173, true, None)]);
    let icon = "브라우저, 실행 중인 서버 있음".to_owned();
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
        ui.servers((3000..3003).map(|port| server(port, true, None)));
        let found = Found::Offered(3001, Err(Text::new(why)));
        ui.update(Update::Found(Ask::Offer(3001), found));
        let elements = ui.window.elements();
        let row = elements.iter().find(|element| {
            element.role == "group" && element.accessible_name.as_deref() == Some("localhost:3001")
        });
        let [_, top, _, tall] = row.unwrap().rect;
        let reason = elements.iter().find(|element| {
            let text = element.text.as_deref().unwrap_or_default();
            text.replace(['\u{2066}', '\u{2069}'], "").contains(why)
        });
        // All of it is on the screen, at the row of its server, and it says which that is.
        let reason = reason.unwrap();
        let [_, at, _, high] = reason.rect;
        assert!(reason.text.as_deref().unwrap().contains("localhost:3001"));
        assert!(high > 0.0 && reason.visible[3] > high - 0.5, "{size:?}");
        assert!(at >= top && at + high <= top + tall, "{size:?}");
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

/// The outlines in the colour of the ring: where each is drawn, and what of the window it may draw
/// in. Lines beside quotes are as wide.
pub(super) fn rings(ui: &Ui) -> Vec<([f32; 4], [f32; 4])> {
    let accent = theme::build(&KitEnv::new(false)).fg.accent;
    // An instance holds its colour as the screen takes it.
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let ring = |border: [f32; 4]| {
        let [r, g, b, a] = border;
        let off = [
            accent.r - linear(r),
            accent.g - linear(g),
            accent.b - linear(b),
        ];
        a > 0.99 && off.iter().all(|off| off.abs() < 0.01)
    };
    let instances = ui.window.instances.iter();
    let rings = instances.filter(|i| i.fill == [0.0; 4] && ring(i.border));
    rings.map(|i| (i.rect, i.clip)).collect()
}

/// Opened by a key, the keyboard is on a control of these pages, and by the mouse on their title.
/// Arrows then scroll them.
#[test]
fn cp12_gui_ring_of_a_page_is_cut_or_shows_for_the_mouse() {
    // A panel covers the conversation here, so that it gets the keyboard, and the rail is there.
    const COVERS: (f32, f32) = (900.0, 400.0);
    // With what has the keyboard when a key opens the panel.
    let pages = [
        ("브라우저", 'u', "localhost:3000 열기", "localhost:3000"),
        ("비용", 'e', "한도(달러)", "지금까지"),
        // It still reads when it opens, so its title has the keyboard.
        ("브랜치", 'b', "브랜치", "이 세션의 커밋"),
    ];
    let filled = || {
        let mut ui = Ui::after(COVERS, [Event::Costs(fixtures::costs())]);
        ui.servers((3000..3032).map(|port| server(port, true, None)));
        ui
    };
    // Only the page of the branch waits for an answer.
    let answer = |ui: &mut Ui| {
        let git = Found::Git(Ok(Box::new(fixtures::git())));
        ui.update(Update::Found(Ask::Git, git));
    };
    for (name, letter, control, first) in pages {
        let has_the_keyboard = |ui: &Ui, what: &str| {
            let mut elements = ui.window.elements().into_iter();
            let focused = elements.find(|element| element.focused).unwrap();
            assert_eq!(focused.accessible_name.as_deref(), Some(what), "{name}");
        };
        let at = |ui: &Ui| {
            let elements = ui.window.elements().into_iter();
            let mut found = elements.filter(|element| {
                let text = element.text.as_deref().unwrap_or_default();
                text.replace(['\u{2066}', '\u{2069}'], "").contains(first)
            });
            found.next().map_or(f32::MIN, |element| element.rect[1])
        };

        let mut ui = filled();
        let mods = Mods {
            shift: true,
            ..COMMAND
        };
        ui.chord(Key::Command(letter), mods);
        answer(&mut ui);
        has_the_keyboard(&ui, control);
        let drawn = rings(&ui);
        // A title is nothing to press.
        if control == name {
            assert_eq!(drawn, [], "{name}");
        } else {
            let [left, top, wide, tall] = ui.region(name);
            let [([x, y, width, height], [x0, y0, x1, y1])] = drawn[..] else {
                panic!("{name}: {drawn:?}");
            };
            assert!(
                x >= left && y >= top && x + width <= left + wide && y + height <= top + tall,
                "{name}: {drawn:?} in {:?}",
                ui.region(name)
            );
            assert!(
                x >= x0 && y >= y0 && x + width <= x1 && y + height <= y1,
                "{name}: {drawn:?}"
            );
        }

        let mut ui = filled();
        // The icon also says what waits there.
        let icon = ui.names("button").into_iter().find(|n| n.starts_with(name));
        ui.open_panel(icon.as_deref().unwrap_or(name));
        answer(&mut ui);
        has_the_keyboard(&ui, name);
        assert_eq!(rings(&ui), [], "{name}");
        let before = at(&ui);
        ui.press(Key::Down);
        assert!(at(&ui) < before, "{name}");
    }
}

/// The server names the place, and the user sees all that speaks for or against it before their
/// own browser goes there.
#[test]
fn cp22_gui_sign_in_opens_without_the_users_word() {
    const SHOW: &str = "로그인 계속";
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
        ui.press(Key::End);
        ui.settle();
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

/// Where the card is higher than the window, both answers are in sight, and the yes waits.
#[test]
fn cp22_gui_yes_counts_before_what_speaks_against_it_was_in_sight() {
    const YES: &str = "브라우저에서 열기";
    const MORE: &str = "아래에 내용이 더 있습니다";
    for size in [(480.0, 360.0), SMALL, USUAL] {
        let mut ui = Ui::new(size);
        ui.write("/mcp");
        ui.press(Key::Enter);
        let mcp = Found::Mcp(Ok(Box::new(fixtures::mcp_sign_in())));
        ui.update(Update::Found(Ask::Mcp, mcp));
        ui.click("button", "로그인 계속");
        ui.settle();
        let before = ["취소", YES].map(|name| ui.rect(name));
        for [_, y, _, height] in before {
            assert!(y > 0.0 && y + height < size.1, "{size:?}");
        }
        // There is something to wait for only where not all is in sight.
        if size == USUAL {
            assert!(!ui.shows(MORE));
        } else {
            assert!(ui.shows(MORE), "{size:?}");
            // At the end, Enter still agrees to nothing.
            ui.press(Key::End);
            ui.settle();
            assert!(!ui.shows(MORE), "{size:?}");
            ui.press(Key::Enter);
            assert!(!ui.names("button").contains(&YES.into()), "{size:?}");
            assert_eq!(ui.opened(), Vec::<String>::new());
            // Each time it is asked, it has to be read.
            ui.click("button", "로그인 계속");
            ui.click("button", YES);
            assert_eq!(ui.opened(), Vec::<String>::new());
            assert!(ui.shows(MORE), "{size:?}");
            ui.press(Key::End);
            ui.settle();
            assert!(!ui.shows(MORE), "{size:?}");
            // What was read stays read.
            ui.press(Key::Home);
            ui.settle();
            assert!(!ui.shows(MORE), "{size:?}");
        }
        assert_eq!(["취소", YES].map(|name| ui.rect(name)), before, "{size:?}");
        ui.click("button", YES);
        assert_eq!(ui.opened().len(), 1, "{size:?}");
    }
}
