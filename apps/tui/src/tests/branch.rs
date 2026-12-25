//! A new session from an earlier message of the user.

use crossterm::event::KeyCode;
use piecrust_client::approval::Event as Approval;
use piecrust_client::attach::ATTACHED_MARK;
use piecrust_client::{Ask, Command, Found, Open, SessionId, Update};
use piecrust_core::{Event, Item, ItemId, Session, Text, step};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::{attached, id};

use super::{NONE, Ui};
use crate::shared::theme;

const FILES: &str = "첨부한 파일은 함께 오지 않습니다";
const LISTED: &str = "갈라낸 세션은 세션 목록에 있습니다";

fn said(texts: &[&str]) -> Session {
    let mut session = Session::default();
    for text in texts {
        drop(step(&mut session, Event::UserMessage((*text).to_owned())));
    }
    session
}

fn before(session: &Session, text: &str) -> ItemId {
    let found = session
        .transcript()
        .iter()
        .find(|(_, item)| matches!(item, Item::User(shown) if shown.as_str() == text));
    found.unwrap().0
}

fn open_page(ui: &mut Ui) {
    ui.write("/fork");
    ui.key(KeyCode::Enter, NONE);
}

/// Three messages, on the page, with nothing sent yet.
fn page() -> Ui {
    let mut ui = Ui::with(80, 24, said(&["첫 질문", "둘째 질문", "셋째 질문"]));
    ui.sent();
    open_page(&mut ui);
    ui
}

/// Enter on the page, and what it asked for.
fn enter(ui: &mut Ui) -> Ask {
    ui.key(KeyCode::Enter, NONE);
    let sent = ui.sent();
    match sent.as_slice() {
        [Command::Ask(ask @ Ask::Branch(_))] => ask.clone(),
        _ => panic!("{sent:?}\n{}", ui.screen()),
    }
}

fn answer(ui: &mut Ui, ask: Ask, result: Result<u64, &str>) {
    let result = result
        .map(|n| id(n).parse::<SessionId>().unwrap())
        .map_err(Text::new);
    ui.update(Update::Found(ask, Found::Branch(result)));
}

fn chosen(ask: &Ask) -> ItemId {
    match ask {
        Ask::Branch(branch) => {
            assert!(branch.files.is_none());
            branch.before
        }
        _ => panic!("{ask:?}"),
    }
}

#[test]
fn cp21_branch_is_taken_before_another_message_than_the_selected_one() {
    let session = said(&["첫 질문", "둘째 질문", "셋째 질문"]);
    let mut ui = page();
    assert_eq!(chosen(&enter(&mut ui)), before(&session, "셋째 질문"));

    let mut ui = page();
    ui.key(KeyCode::Down, NONE);
    // A message comes and moves every row down.
    ui.app
        .update(Update::Event(Event::UserMessage("넷째 질문".into())));
    assert!(ui.app.needs_frame());
    ui.draw();
    assert!(ui.screen().contains("넷째 질문"), "{}", ui.screen());
    assert_eq!(chosen(&enter(&mut ui)), before(&session, "둘째 질문"));
}

#[test]
fn cp21_branched_session_does_not_open_with_the_message_in_the_input() {
    let message = format!("이 그림을 봐{ATTACHED_MARK}\n- /a/shot.png");
    let mut ui = Ui::with(80, 24, said(&[&message]));
    ui.sent();
    open_page(&mut ui);
    let ask = enter(&mut ui);
    answer(&mut ui, ask, Ok(7));
    assert_eq!(ui.sent(), [Command::Open(Open::Existing(id(7)))]);
    ui.update(attached(7, "~/work", Session::default()));
    ui.sent();
    let screen = ui.screen();
    assert!(screen.contains("이 그림을 봐"), "{screen}");
    assert!(screen.contains(FILES), "{screen}");
    assert!(!screen.contains("shot.png"), "{screen}");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Submit("이 그림을 봐".into())]);
}

#[test]
fn cp21_branched_message_is_put_over_or_behind_what_was_written() {
    let mut ui = page();
    let ask = enter(&mut ui);
    answer(&mut ui, ask, Ok(7));
    ui.write("새 글");
    ui.update(attached(7, "~/work", Session::default()));
    ui.sent();
    assert!(ui.screen().contains("넣지 않았습니다"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Submit("새 글".into())]);
}

#[test]
fn cp21_branched_message_goes_into_the_input_of_another_session() {
    let mut ui = page();
    let ask = enter(&mut ui);
    answer(&mut ui, ask, Ok(7));
    // The new one did not open, and the user has picked another.
    ui.update(Update::Problem(Text::new("열지 못했습니다")));
    ui.update(attached(3, "~/work", Session::default()));
    assert!(!ui.screen().contains("셋째 질문"), "{}", ui.screen());
}

#[test]
fn cp21_refused_branch_is_not_seen_or_opens_something() {
    const WHY: &str = "에이전트가 일하는 중에는 갈라낼 수 없습니다";
    let mut ui = page();
    let ask = enter(&mut ui);
    answer(&mut ui, ask, Err(WHY));
    assert!(ui.screen().contains(WHY), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
    // It can be tried again.
    let ask = enter(&mut ui);
    // The page is closed before the answer is there.
    ui.key(KeyCode::Esc, NONE);
    answer(&mut ui, ask, Err(WHY));
    assert!(ui.screen().contains(WHY), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp21_branch_is_asked_for_twice() {
    let mut ui = page();
    enter(&mut ui);
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Esc, NONE);
    open_page(&mut ui);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp21_branch_opens_over_what_the_user_went_on_to() {
    // To the list of sessions.
    let mut ui = page();
    let ask = enter(&mut ui);
    ui.key(KeyCode::Esc, NONE);
    ui.ctrl('s');
    ui.sent();
    answer(&mut ui, ask, Ok(7));
    assert_eq!(ui.sent(), []);
    assert!(ui.screen().contains(LISTED), "{}", ui.screen());

    // To an approval that waits.
    let mut ui = page();
    let ask = enter(&mut ui);
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Approval::Asked(question)));
    answer(&mut ui, ask, Ok(7));
    assert_eq!(ui.sent(), []);

    // To another session, where the answer never comes.
    let mut ui = page();
    enter(&mut ui);
    ui.update(attached(3, "~/work", said(&["다른 질문"])));
    ui.sent();
    assert!(ui.screen().contains("세션 목록에"), "{}", ui.screen());
    open_page(&mut ui);
    enter(&mut ui);
}

#[test]
fn cp21_branch_cannot_be_asked_again_after_the_link_was_lost() {
    let mut ui = page();
    enter(&mut ui);
    ui.app.link_lost();
    ui.draw();
    assert!(
        ui.screen().contains("답을 받지 못했습니다"),
        "{}",
        ui.screen()
    );
    ui.key(KeyCode::Esc, NONE);
    ui.key(KeyCode::Enter, NONE);
    ui.update(attached(1, "~/work", said(&["첫 질문"])));
    ui.sent();
    open_page(&mut ui);
    enter(&mut ui);
}

#[test]
fn cp21_approval_does_not_cover_the_branch_page() {
    let mut ui = page();
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Approval::Asked(question)));
    assert!(
        ui.rows()[0].starts_with(" PieCrust 승인"),
        "{}",
        ui.screen()
    );
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp21_branch_page_breaks_on_a_small_screen() {
    let mut texts: Vec<String> = (0..20).map(|n| format!("질문 {n}")).collect();
    texts.push(format!(
        "맨 위\n아랫줄 \u{202e}\u{1b}[2J{}",
        "가나다라 ".repeat(20)
    ));
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    for height in [9, 12] {
        let mut ui = Ui::with(40, height, said(&texts));
        ui.sent();
        open_page(&mut ui);
        let screen = ui.screen();
        // One row for the long one, cut at its end, and the next one under it.
        let (row, _) = ui.find("맨 위 ↵ 아랫줄").expect(&screen);
        assert!(ui.rows()[row].ends_with('…'), "{screen}");
        assert!(ui.rows()[row + 1].contains("질문 19"), "{screen}");
        assert!(!screen.contains(['\u{202e}', '\u{1b}']), "{screen}");
        assert!(screen.contains("이 세션은"), "{screen}");
        // The mark stays on the screen.
        for _ in 0..25 {
            ui.key(KeyCode::Down, NONE);
        }
        let screen = ui.screen();
        let (row, _) = ui.find("질문 0").expect(&screen);
        assert!(ui.rows()[row].contains(theme::PICKED), "{}", ui.screen());
    }
    let mut ui = Ui::new(40, 12);
    ui.sent();
    open_page(&mut ui);
    let screen = ui.screen();
    assert!(screen.contains("아직 보낸 메시지가 없습니다"), "{screen}");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
}
