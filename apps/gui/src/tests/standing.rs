//! Keys and clicks that were given before what they agree to was on the screen, and the keyboard
//! that comes to rest by itself on a button that does something.

use piecrust_client::browser::ToBrowser;
use piecrust_client::jobs;
use piecrust_client::points::{At, Look};
use piecrust_client::review::{Discarded, Review};
use piecrust_client::{Kept, KeptAnswer, Mcp, Server, SessionId};
use piecrust_core::status::{Order, Report};
use piecrust_testkit::replay::found;

use piecrust_client::terminal::TerminalAsk;

use super::sessions::{press_on_message, three_prompts};
use super::terminal::{running, screen};
use super::*;

impl Ui {
    /// All of them before the window comes to any.
    fn keys(&mut self, keys: &[Key]) {
        for key in keys {
            let (key, mods) = (key.clone(), Mods::NONE);
            self.window.key(KeyEvent { key, mods });
        }
        self.settle();
    }

    fn arrives(&mut self, update: Update) {
        self.updates.try_send(Some(update)).unwrap();
    }

    fn focused(&self) -> String {
        let mut elements = self.window.elements().into_iter();
        let focused = elements.find(|element| element.focused && !element.exiting);
        focused
            .and_then(|element| element.accessible_name)
            .unwrap_or_default()
    }

    pub(super) fn tab_to(&mut self, name: &str) {
        for _ in 0..200 {
            if self.focused() == name {
                return;
            }
            self.press(Key::Tab);
        }
        panic!("{name}: {:#?}", self.names("button"));
    }

    fn shift_key(&mut self, letter: char) {
        let mods = Mods {
            shift: true,
            ..COMMAND
        };
        self.chord(Key::Command(letter), mods);
    }
}

fn job(id: u32, state: &str) -> String {
    format!(
        r#"{{"id":{id},"command":"sleep {id}","state":{state},"since":0,"until":1,"output":[]}}"#
    )
}

fn told(jobs: &[String]) -> Event {
    Event::Reported(Report::Note {
        key: jobs::NOTE.into(),
        text: Some(format!("[{}]", jobs.join(","))),
    })
}

const RUNS: &str = r#""Running""#;
const OVER: &str = r#"{"Exited":0}"#;

#[test]
fn cp13_gui_keys_from_before_the_question_end_the_session() {
    let mut ui = Ui::after(USUAL, fixtures::short_session());
    ui.click("button", "더 보기");
    ui.press(Key::Up);
    ui.keys(&[Key::Enter, Key::Tab, Key::Enter]);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp13_gui_keys_from_before_the_question_delete_a_session() {
    let of: SessionId = id(3).parse().unwrap();
    let mut ui = Ui::new(USUAL);
    let entry = |n| entry(n, "~/work", &format!("질문 {n}"), n, n == 1);
    ui.update(Update::Sessions((1..=4).map(entry).collect()));
    drop(ui.sent());
    ui.click("button", "질문 3 메뉴");
    ui.click("menuitem", "세션 지우기…");
    drop(ui.sent());
    ui.arrives(Update::Kept(
        Kept::Weigh(of),
        KeptAnswer::Weighed(Some(2).into()),
    ));
    ui.keys(&[Key::Tab, Key::Enter]);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp13_gui_keys_from_before_the_question_restart_a_session() {
    let mut ui = Ui::begin(USUAL, false, Some(Open::Existing(id(1))));
    ui.arrives(Update::OtherBuild);
    ui.keys(&[Key::Tab, Key::Enter]);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp13_gui_keys_from_before_the_question_open_a_link() {
    let mut ui = Ui::after(USUAL, fixtures::images_and_links("https://a.example"));
    ui.window.click_by_role("link", "링\u{2060}크");
    ui.keys(&[Key::Tab, Key::Enter]);
    assert_eq!(ui.window.take_url_requests(), Vec::<String>::new());
}

/// The open panel of the browser says by itself that it looks, before anything is pressed. After
/// this nothing at all may be sent.
fn panel_watches(ui: &Ui) {
    let sent = ui.sent();
    assert!(
        matches!(sent[..], [Command::Browser(ToBrowser::Watch { .. })]),
        "{sent:?}"
    );
}

/// The window stood still. What was pressed in that time comes to it afterwards.
#[test]
fn cp13_gui_keys_from_a_stand_open_a_server() {
    let mut ui = Ui::new(WIDE);
    ui.shift_key('u');
    ui.update(Update::Servers(
        [Server {
            port: 5173,
            running: true,
            address: None,
        }]
        .into_iter()
        .collect(),
    ));
    panel_watches(&ui);
    ui.window.click_by_role("button", "내 브라우저에서 열기");
    ui.window.frame(FRAME);
    for key in [Key::Tab, Key::Enter] {
        ui.window.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
    }
    ui.window.frame(2.0);
    ui.settle();
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp13_gui_keys_from_a_stand_open_a_sign_in_page() {
    let mut ui = Ui::new(WIDE);
    ui.write("/mcp");
    ui.press(Key::Enter);
    let mcp = Found::Mcp(Ok(Box::new(fixtures::mcp_sign_in())));
    ui.update(Update::Found(Ask::Mcp, mcp));
    ui.window.click_by_role("button", "로그인 계속");
    for _ in 0..3 {
        ui.window.frame(FRAME);
    }
    for key in [Key::Tab, Key::Enter] {
        ui.window.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
    }
    ui.window.frame(2.0);
    ui.settle();
    assert_eq!(ui.window.take_url_requests(), Vec::<String>::new());
}

fn points(ui: &Ui) -> At {
    match &ui.sent()[..] {
        [Command::Ask(Ask::Points(at))] => *at,
        other => panic!("{other:?}"),
    }
}

fn looked(at: At, look: Look) -> Update {
    Update::Found(Ask::Points(at), Found::Points(at, Ok(look)))
}

#[test]
fn cp13_gui_keys_from_before_the_list_put_files_back() {
    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 1);
    ui.click("button", "파일도 되돌리기");
    let at = points(&ui);
    ui.arrives(looked(at, fixtures::look()));
    ui.keys(&[Key::Tab, Key::Tab, Key::Enter]);
    assert_eq!(ui.sent(), []);
}

/// The other way: files that were put back come again.
#[test]
fn cp13_gui_keys_from_before_the_list_undo_putting_files_back() {
    use piecrust_client::points::{WayBack, WaysBack};
    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 1);
    let ways = WaysBack {
        ways: vec![WayBack {
            run: 7,
            at: 0,
            files: 2,
            until: u64::MAX / 2,
        }],
        bytes: 5,
    };
    ui.update(Update::Found(Ask::WaysBack, Found::WaysBack(Ok(ways))));
    drop(ui.sent());
    let row = ui
        .names("button")
        .into_iter()
        .find(|name| name.contains("남음"))
        .unwrap();
    ui.click("button", &row);
    let at = points(&ui);
    ui.arrives(looked(at, fixtures::look()));
    ui.keys(&[Key::Tab, Key::Enter]);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp13_gui_keyboard_goes_on_to_the_stop_of_the_next_job() {
    let mut ui = Ui::new(WIDE);
    ui.shift_key('j');
    ui.events([told(&[job(9, RUNS), job(7, RUNS)])]);
    drop(ui.sent());
    ui.tab_to("작업 멈추기: sleep 9");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit(jobs::stop(9))]);
    ui.events([told(&[job(9, OVER), job(7, RUNS)])]);
    let now = ui.focused();
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [], "{now}");
}

#[test]
fn cp13_gui_key_stops_the_job_below_one_that_ended() {
    let mut ui = Ui::new(WIDE);
    ui.shift_key('j');
    ui.events([told(&[job(9, RUNS), job(7, RUNS)])]);
    drop(ui.sent());
    ui.tab_to("작업 멈추기: sleep 9");
    let over = told(&[job(9, OVER), job(7, RUNS)]);
    ui.arrives(Update::Event(over));
    ui.keys(&[Key::Enter]);
    assert_eq!(ui.sent(), [], "{}", ui.focused());
}

#[test]
fn cp13_gui_key_reverses_a_switch_that_changed_under_it() {
    let cost = fixtures::costs();
    let mut ui = Ui::after((WIDE.0, 2000.0), [Event::Costs(cost.clone())]);
    ui.shift_key('e');
    ui.tab_to("한도 없이 계속하기");
    ui.press(Key::Tab);
    let switch = ui.focused();
    ui.press(Key::Text(" ".into()));
    let first = ui.sent();
    let [Command::Order(Order::Fast { model, on })] = &first[..] else {
        panic!("{switch}: {first:?}");
    };
    let mut other = cost;
    if *on {
        other.fast.push(Text::new(model));
    } else {
        other.fast.clear();
    }
    ui.arrives(Update::Event(Event::Costs(other)));
    ui.keys(&[Key::Text(" ".into())]);
    assert_eq!(ui.sent(), [], "{switch}");
}

const HUNKS: &str = "diff --git a/a.rs b/a.rs\nindex 1111111..2222222 100644\n\
    --- a/a.rs\n+++ b/a.rs\n\
    @@ -1,2 +1,2 @@\n one\n-two\n+TWO\n@@ -9,1 +9,2 @@\n nine\n+ten\n";
const LAST: &str = "diff --git a/a.rs b/a.rs\nindex 1111111..2222222 100644\n\
    --- a/a.rs\n+++ b/a.rs\n@@ -9,1 +9,2 @@\n nine\n+ten\n";

fn trash(ui: &mut Ui) -> String {
    let buttons = ui.names("button");
    let hunk = buttons
        .iter()
        .find(|name| name.ends_with("버리기") && !name.contains("모두"));
    hunk.unwrap().clone()
}

#[test]
fn cp13_gui_keyboard_goes_on_to_discard_the_whole_file() {
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    ui.changes(HUNKS);
    drop(ui.sent());
    let button = trash(&mut ui);
    ui.tab_to(&button);
    ui.press(Key::Enter);
    let sent = ui.sent();
    let [Command::Ask(Ask::Review(Review::Discard(discard)))] = &sent[..] else {
        panic!("{sent:?}");
    };
    let done = vec![Discarded {
        id: 7,
        path: discard.path.clone(),
        hunk: discard.hunk,
    }];
    ui.update(Update::Found(
        Ask::Review(Review::Discard(discard.clone())),
        Found::Review(Ok(done)),
    ));
    ui.changes(LAST);
    drop(ui.sent());
    let now = ui.focused();
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [], "{now}");
}

#[test]
fn cp13_gui_key_discards_a_hunk_that_came_under_it() {
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    ui.changes(LAST);
    drop(ui.sent());
    let button = trash(&mut ui);
    ui.tab_to(&button);
    ui.arrives(Update::Found(
        Ask::Changes,
        Found::Changes(Ok(fixtures::changes(HUNKS))),
    ));
    ui.keys(&[Key::Enter]);
    assert_eq!(ui.sent(), [], "{}", ui.focused());
}

fn mcp(mcp: Mcp) -> Update {
    Update::Found(Ask::Mcp, Found::Mcp(Ok(Box::new(mcp))))
}

#[test]
fn cp13_gui_key_signs_out_where_it_was_to_sign_in() {
    let mut ui = Ui::new(WIDE);
    ui.write("/mcp");
    ui.press(Key::Enter);
    ui.update(mcp(fixtures::mcp_sign_in()));
    drop(ui.sent());
    ui.tab_to("로그인 계속");
    ui.arrives(mcp(fixtures::mcp_signed_in()));
    ui.keys(&[Key::Enter]);
    assert_eq!(ui.sent(), [], "{}", ui.focused());
}

#[test]
fn cp13_gui_key_withdraws_where_it_was_to_open() {
    let server = |running| Server {
        port: 5173,
        running,
        address: Some("http://p-0123456789abcdef.localhost:5100/".into()),
    };
    let mut ui = Ui::new(WIDE);
    ui.shift_key('u');
    ui.update(Update::Servers([server(true)].into_iter().collect()));
    panel_watches(&ui);
    ui.tab_to("내 브라우저에서 열기");
    ui.arrives(Update::Servers([server(false)].into_iter().collect()));
    ui.keys(&[Key::Enter]);
    assert_eq!(ui.sent(), [], "{}", ui.focused());
}

#[test]
fn cp13_gui_key_takes_another_plan() {
    let mut ui = Ui::after(WIDE, fixtures::planning_session());
    ui.shift_key('l');
    ui.tab_to("계획 받고 진행");
    drop(ui.sent());
    ui.arrives(Update::Event(Event::Reported(Report::Note {
        key: "plan".into(),
        text: Some("다른 계획".into()),
    })));
    ui.keys(&[Key::Enter]);
    assert_eq!(ui.sent(), [], "{}", ui.focused());
}

/// The Enter was typed for the input.
#[test]
fn cp13_gui_enter_for_the_input_turns_plan_mode_off() {
    let mut ui = Ui::after(SMALL, fixtures::planning_session());
    ui.window.key(KeyEvent {
        key: Key::Command('l'),
        mods: Mods {
            shift: true,
            ..COMMAND
        },
    });
    ui.keys(&[Key::Enter]);
    assert_eq!(ui.sent(), [], "{}", ui.focused());
}

#[test]
fn cp13_gui_key_from_before_the_list_came_again_turns_on_a_skill() {
    let mut ui = Ui::new(WIDE);
    ui.shift_key('i');
    ui.update(Update::Found(Ask::Instructions, found(&Ask::Instructions)));
    drop(ui.sent());
    ui.click("button", "\"deploy\" · 이 폴더의 스킬");
    let buttons = ui.names("button");
    let on = buttons.iter().find(|name| name.ends_with("켜기")).unwrap();
    ui.tab_to(on);
    ui.arrives(Update::Found(Ask::Instructions, found(&Ask::Instructions)));
    ui.keys(&[Key::Enter]);
    assert_eq!(ui.sent(), [], "{}", ui.focused());
}

#[test]
fn cp13_gui_second_enter_compacts_the_conversation() {
    let mut ui = Ui::after(USUAL, fixtures::status());
    ui.events(fixtures::short_session());
    ui.sent();
    let button = ui.names("button");
    let button = button.iter().find(|name| name.starts_with("토큰")).unwrap();
    ui.tab_to(button);
    ui.keys(&[Key::Enter, Key::Enter]);
    assert_eq!(ui.sent(), [], "{}", ui.focused());
}

/// The second Enter goes to the input, where words wait that the user has not sent.
#[test]
fn cp13_gui_second_enter_after_a_dialog_sends_the_draft() {
    let mut ui = Ui::after(USUAL, fixtures::short_session());
    ui.write("쓰던 글");
    ui.choose("세션 끝내기…");
    ui.keys(&[Key::Enter, Key::Enter]);
    assert_eq!(ui.sent(), [], "{}", ui.focused());
}

fn closes(sent: &[Command]) -> bool {
    sent.contains(&Command::Ask(Ask::Terminal(TerminalAsk::Close)))
}

#[test]
fn cp13_gui_keys_from_before_the_question_end_the_shell() {
    let (mut ui, _) = running(USUAL, screen(1, &["$ "]));
    ui.click("button", "끝내기");
    ui.press(Key::Enter);
    drop(ui.sent());
    ui.window.click_by_role("button", "끝내기");
    ui.keys(&[Key::Tab, Key::Enter]);
    assert!(!closes(&ui.sent()));
}

/// Any place of the conversation may have a link. Where the yes comes there, two clicks open it.
#[test]
fn cp13_gui_click_as_the_question_comes_opens_a_link() {
    let mut ui = Ui::after(USUAL, fixtures::images_and_links("https://a.example"));
    ui.window.click_by_role("link", "링\u{2060}크");
    ui.settle();
    ui.press(Key::Escape);
    drop(ui.window.take_url_requests());
    ui.window.click_by_role("link", "링\u{2060}크");
    let yes = ui.names("button").into_iter().next_back().unwrap();
    let place = middle(&ui, &yes);
    click_at(&mut ui, place);
    assert_eq!(ui.window.take_url_requests(), Vec::<String>::new());
}

/// Where a button is, once its question is there.
fn middle(ui: &Ui, button: &str) -> (f32, f32) {
    let [x, y, width, height] = ui.rect(button);
    (x + width / 2.0, y + height / 2.0)
}

/// Three frames after what came last.
fn click_at(ui: &mut Ui, (x, y): (f32, f32)) {
    for _ in 0..3 {
        ui.window.frame(FRAME);
    }
    ui.window.pointer_move(x, y);
    ui.window.pointer_down(x, y);
    ui.window.pointer_up(x, y);
    ui.settle();
}

/// The user clicks on something in the window, and the question comes under the pointer.
#[test]
fn cp13_gui_click_as_the_question_comes_restarts_a_session() {
    let ask = || {
        let mut ui = Ui::begin(USUAL, false, Some(Open::Existing(id(1))));
        ui.arrives(Update::OtherBuild);
        ui
    };
    let mut seen = ask();
    seen.settle();
    let place = middle(&seen, "끝내고 다시 시작");
    let mut ui = ask();
    click_at(&mut ui, place);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp13_gui_click_as_the_question_comes_deletes_a_session() {
    let of: SessionId = id(3).parse().unwrap();
    let ask = || {
        let mut ui = Ui::new(USUAL);
        let entry = |n| entry(n, "~/work", &format!("질문 {n}"), n, n == 1);
        ui.update(Update::Sessions((1..=4).map(entry).collect()));
        ui.click("button", "질문 3 메뉴");
        ui.click("menuitem", "세션 지우기…");
        drop(ui.sent());
        ui.arrives(Update::Kept(
            Kept::Weigh(of.clone()),
            KeptAnswer::Weighed(Some(2).into()),
        ));
        ui
    };
    let mut seen = ask();
    seen.settle();
    let yes = seen
        .names("button")
        .into_iter()
        .rfind(|name| name.contains("지우"))
        .unwrap();
    let place = middle(&seen, &yes);
    let mut ui = ask();
    click_at(&mut ui, place);
    assert_eq!(ui.sent(), []);
}

/// The user clicks on what stands there before the list of files has come.
#[test]
fn cp13_gui_click_as_the_list_comes_puts_files_back() {
    let ask = || {
        let mut ui = Ui::with(USUAL, false, three_prompts());
        press_on_message(&mut ui, 1);
        ui.click("button", "파일도 되돌리기");
        let at = points(&ui);
        ui.arrives(looked(at, fixtures::look()));
        ui
    };
    let mut seen = ask();
    seen.settle();
    let yes = seen
        .names("button")
        .into_iter()
        .rfind(|name| name.contains("되돌리고"))
        .unwrap();
    let place = middle(&seen, &yes);
    let mut ui = ask();
    click_at(&mut ui, place);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp13_gui_key_turns_the_hooks_the_other_way() {
    use piecrust_client::plugins::{Manage, Turned};
    let hooks = |turned| {
        let mut found = fixtures::plugins();
        found.each[0].turned = turned;
        Update::Found(
            Ask::Plugins(Manage::List),
            Found::Plugins(Ok(Box::new(found))),
        )
    };
    let mut ui = Ui::new(WIDE);
    ui.shift_key('i');
    ui.click("tab", "훅");
    ui.update(hooks(Turned::Off));
    ui.tab_to("내 훅");
    drop(ui.sent());
    ui.arrives(hooks(Turned::On));
    ui.keys(&[Key::Enter]);
    assert_eq!(ui.sent(), []);
}
