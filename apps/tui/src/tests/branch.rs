//! A new session from an earlier message of the user.

use crossterm::event::KeyCode;
use piecrust_client::approval::Event as Approval;
use piecrust_client::attach::ATTACHED_MARK;
use piecrust_client::points::{At, Look, Lost, WAY_BACK, WaysBack};
use piecrust_client::{Ask, Command, Found, Kept, KeptAnswer, Open, SessionId, Update, Weighed};
use piecrust_core::{Event, Item, ItemId, Session, Source, Text, step};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::{attached, entry, id};

use super::{NONE, Ui};
use crate::shared::theme;

const FILES: &str = "첨부한 파일은 함께 오지 않습니다";
const LISTED: &str = "새 세션은 세션 목록에 있습니다";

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
    assert_eq!(ui.sent(), [Command::Ask(Ask::WaysBack)]);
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

fn chosen_before(ask: &Ask) -> ItemId {
    match ask {
        Ask::Branch(branch) => branch.before,
        _ => panic!("{ask:?}"),
    }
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
    // Nor the list of files and its button.
    let mut ui = files(80, 24);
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

const SENTENCES: [&str; 4] = [
    "에이전트가 일하는 동안 사용자가 고친 파일도 이 목록에 있을 수 있습니다.",
    "이 세션은 실행 중인 작업, 터미널과 함께 끝납니다.",
    "커밋과 이미 밖으로 나간 것은 되돌리지 않습니다.",
    "지금 파일은 30일 동안 남아, 되돌리기를 취소할 수 있습니다.",
];
const BUTTON: &str = "파일 3개 되돌리고 새 세션";

/// Without the space that a break and an indent put into a sentence.
fn squashed(text: &str) -> String {
    text.split_whitespace().collect()
}

fn says(ui: &Ui, words: &str) -> bool {
    squashed(&ui.screen()).contains(&squashed(words))
}

fn found(ui: &mut Ui, ask: &Ask, found: Found) {
    ui.update(Update::Found(ask.clone(), found));
}

/// A key on the page that asks for a list of files, and what it asked for.
fn ask_files(ui: &mut Ui, key: KeyCode) -> Ask {
    ui.key(key, NONE);
    let sent = ui.sent();
    match sent.as_slice() {
        [Command::Ask(ask @ Ask::Points(_))] => ask.clone(),
        _ => panic!("{sent:?}\n{}", ui.screen()),
    }
}

fn list(ui: &mut Ui, ask: &Ask, look: Result<Look, &str>) {
    let Ask::Points(at) = ask else {
        panic!("{ask:?}");
    };
    found(ui, ask, Found::Points(*at, look.map_err(Text::new)));
}

/// The list of files of the newest message.
fn files(width: u16, height: u16) -> Ui {
    let mut ui = Ui::with(width, height, said(&["첫 질문", "둘째 질문", "셋째 질문"]));
    ui.sent();
    open_page(&mut ui);
    let ask = ask_files(&mut ui, KeyCode::Tab);
    list(&mut ui, &ask, Ok(fixtures::look()));
    ui
}

fn down(ui: &mut Ui, times: usize) {
    for _ in 0..times {
        ui.key(KeyCode::Down, NONE);
    }
}

/// Enter on the list of files, and the files of the branch that it asked for.
fn confirm(ui: &mut Ui) -> (Ask, Option<Vec<String>>) {
    ui.wait();
    let ask = enter(ui);
    let Ask::Branch(branch) = &ask else {
        panic!("{ask:?}");
    };
    let files = branch.files.as_ref().map(|restore| {
        let look = fixtures::look();
        assert_eq!((&restore.then, &restore.now), (&look.then, &look.now));
        let files = restore.files.iter().map(|path| path.as_str().to_owned());
        files.collect()
    });
    (ask, files)
}

const CHOSEN: [&str; 3] = ["src/parser.rs", "src/lines.rs", "tests/windows.txt"];

#[test]
fn cp21_file_that_the_user_did_not_choose_is_put_back() {
    let mut ui = files(80, 24);
    for said in [
        "[x] 이전 내용으로 src/parser.rs",
        "[x] 지워집니다    src/lines.rs",
        "[x] 다시 생깁니다 tests/windows.txt",
        "[ ] 이전 내용으로 Cargo.lock",
        "편집 도구가 아니라",
        "이름을 보일 수 없는 파일 1개는 그대로 둡니다",
    ] {
        assert!(ui.screen().contains(said), "{said}:\n{}", ui.screen());
    }
    let (_, sent) = confirm(&mut ui);
    assert_eq!(sent.unwrap(), CHOSEN);

    // The one that was offered goes along once the user has chosen it, and one that was
    // chosen and then not stays.
    let mut ui = files(80, 24);
    ui.write(" ");
    down(&mut ui, 3);
    ui.write(" ");
    let (_, sent) = confirm(&mut ui);
    assert_eq!(
        sent.unwrap(),
        ["src/lines.rs", "tests/windows.txt", "Cargo.lock"]
    );
}

#[test]
fn cp21_file_that_stays_can_be_chosen() {
    let mut ui = files(80, 24);
    down(&mut ui, 4);
    ui.write(" ");
    assert!(says(&ui, "링크는 되돌리지 않습니다"), "{}", ui.screen());
    assert!(says(&ui, BUTTON), "{}", ui.screen());
    let (_, sent) = confirm(&mut ui);
    assert_eq!(sent.unwrap(), CHOSEN);
}

#[test]
fn cp21_old_session_is_not_ended_before_the_new_one_opens() {
    let mut ui = files(80, 24);
    let (ask, _) = confirm(&mut ui);
    answer(&mut ui, ask, Ok(7));
    let open = Command::Open(Open::Existing(id(7)));
    assert_eq!(ui.sent(), [Command::End, open]);
    ui.update(attached(7, "~/work", Session::default()));
    ui.sent();
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Submit("셋째 질문".into())]);
}

#[test]
fn cp21_list_of_another_message_is_shown_as_this_ones() {
    let mut ui = page();
    let first = ask_files(&mut ui, KeyCode::Tab);
    // Nothing happens while the list is read.
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    assert!(says(&ui, "파일을 읽는 중입니다"), "{}", ui.screen());
    ui.key(KeyCode::Esc, NONE);
    down(&mut ui, 1);
    let second = ask_files(&mut ui, KeyCode::Tab);
    assert_ne!(first, second);
    list(&mut ui, &first, Ok(fixtures::look()));
    assert!(says(&ui, "파일을 읽는 중입니다"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    list(&mut ui, &second, Ok(fixtures::look()));
    let session = said(&["첫 질문", "둘째 질문", "셋째 질문"]);
    let (ask, _) = confirm(&mut ui);
    assert_eq!(chosen_before(&ask), before(&session, "둘째 질문"));
}

#[test]
fn cp21_files_are_put_back_without_the_four_sentences_on_the_screen() {
    for (width, height) in [(80, 24), (40, 10), (40, 12), (60, 14)] {
        let mut ui = files(width, height);
        let screen = ui.screen();
        for sentence in SENTENCES {
            assert!(
                says(&ui, sentence),
                "{width}x{height} {sentence}:\n{screen}"
            );
        }
        assert!(says(&ui, BUTTON), "{width}x{height}:\n{screen}");
        assert!(screen.contains("parser.rs"), "{width}x{height}:\n{screen}");
        assert!(screen.contains("1/5"), "{width}x{height}:\n{screen}");
        // The mark is on the screen wherever it goes.
        down(&mut ui, 4);
        let screen = ui.screen();
        let (row, _) = ui.find("docs/latest").expect(&screen);
        assert!(ui.rows()[row].contains(theme::PICKED), "{screen}");
    }
    // Where they do not fit there is nothing to confirm.
    let mut ui = files(30, 10);
    assert!(!says(&ui, BUTTON), "{}", ui.screen());
    assert!(says(&ui, "창을 키우"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    let mut ui = files(40, 10);
    ui.update(Update::Problem(Text::new("저장하지 못했습니다")));
    assert!(!says(&ui, BUTTON), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp21_reason_of_the_marked_file_is_cut_off() {
    let mut ui = files(40, 12);
    down(&mut ui, 3);
    let others = "편집 도구가 아니라 명령이나 다른 프로그램이 바꿨습니다";
    assert!(says(&ui, others), "{}", ui.screen());
}

#[test]
fn cp21_list_without_files_offers_to_put_them_back() {
    const WHY: &str = "이 폴더에서 다른 세션이 돌고 있어 되돌릴 수 없습니다";
    let empty = Look {
        files: Vec::new(),
        ..fixtures::look()
    };
    for (look, said) in [(Err(WHY), WHY), (Ok(empty), "되돌릴 파일이 없습니다")] {
        let mut ui = page();
        let ask = ask_files(&mut ui, KeyCode::Tab);
        list(&mut ui, &ask, look);
        let screen = ui.screen();
        assert!(says(&ui, said), "{screen}");
        assert!(!says(&ui, SENTENCES[0]), "{screen}");
        // The conversation alone can still be taken.
        assert!(says(&ui, "대화만으로 새 세션"), "{screen}");
        let (_, files) = confirm(&mut ui);
        assert_eq!(files, None);
    }
    // The same when nothing is chosen.
    let mut ui = files(80, 24);
    for _ in 0..3 {
        ui.write(" ");
        down(&mut ui, 1);
    }
    assert!(!says(&ui, "되돌리고 새 세션"), "{}", ui.screen());
    assert!(!says(&ui, SENTENCES[1]), "{}", ui.screen());
    assert_eq!(confirm(&mut ui).1, None);
}

#[test]
fn cp21_refused_restore_is_not_seen_or_ends_the_session() {
    const WHY: &str = "그 사이에 파일이 바뀌었습니다. 목록을 다시 여세요";
    let mut ui = files(40, 12);
    let (ask, _) = confirm(&mut ui);
    answer(&mut ui, ask, Err(WHY));
    assert!(says(&ui, WHY), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
    // The key that brings the button back is said.
    assert!(ui.screen().contains("Enter 확인"), "{}", ui.screen());
}

/// On the page, with two ways back, and the mark on the newer one.
fn way() -> Ui {
    let mut ui = page();
    found(
        &mut ui,
        &Ask::WaysBack,
        Found::WaysBack(Ok(fixtures::ways_back())),
    );
    ui.key(KeyCode::Up, NONE);
    ui.key(KeyCode::Up, NONE);
    ui
}

#[test]
fn cp21_ways_back_are_missing_or_shown_when_there_are_none() {
    let ui = way();
    for said in [
        "되돌리기 취소",
        "되돌리기 전의 파일이 3.0 MiB를 씁니다",
        "1분 전 되돌림 · 파일 3개 · 30일 남음",
        "2일 전 되돌림 · 파일 1개 · 28일 남음",
    ] {
        assert!(ui.screen().contains(said), "{said}:\n{}", ui.screen());
    }
    let none: [Result<WaysBack, &str>; 2] = [Ok(WaysBack::default()), Err("읽지 못했습니다")];
    for ways in none {
        let mut ui = page();
        let ways = ways.map_err(Text::new);
        found(&mut ui, &Ask::WaysBack, Found::WaysBack(ways));
        let screen = ui.screen();
        assert!(!screen.contains("취소"), "{screen}");
        assert!(!screen.contains("읽지 못"), "{screen}");
    }
}

#[test]
fn cp21_way_back_undoes_another_or_does_not_restart_its_own_session() {
    let took = |ui: &mut Ui| {
        let ask = ask_files(ui, KeyCode::Enter);
        assert_eq!(ask, Ask::Points(At::Restore(4)));
        list(ui, &ask, Ok(fixtures::look()));
        assert!(says(ui, "파일 3개를 되돌리기 전으로"), "{}", ui.screen());
        ui.wait();
        ui.key(KeyCode::Enter, NONE);
        let sent = ui.sent();
        match sent.as_slice() {
            [Command::Ask(ask @ Ask::TakeBack { run: 4, files })] => {
                assert_eq!(files.files.len(), 3);
                ask.clone()
            }
            _ => panic!("{sent:?}\n{}", ui.screen()),
        }
    };
    let took_back = |ui: &mut Ui, ask: Ask, n| {
        let id: SessionId = id(n).parse().unwrap();
        found(ui, &ask, Found::TakeBack(Ok(id)));
    };
    // Its own session: the next start of it puts the files back.
    let mut ui = way();
    let ask = took(&mut ui);
    took_back(&mut ui, ask, 1);
    assert_eq!(ui.sent(), [Command::Restart]);
    ui.update(attached(1, "~/work", Session::default()));
    ui.sent();
    // Nothing goes into the input.
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);

    let mut ui = way();
    let ask = took(&mut ui);
    took_back(&mut ui, ask, 7);
    let open = Command::Open(Open::Existing(id(7)));
    assert_eq!(ui.sent(), [Command::End, open]);

    // The user has gone on. Nothing ends.
    let mut ui = way();
    let ask = took(&mut ui);
    ui.key(KeyCode::Esc, NONE);
    ui.key(KeyCode::Esc, NONE);
    ui.ctrl('s');
    ui.sent();
    took_back(&mut ui, ask, 1);
    assert_eq!(ui.sent(), []);
    assert!(says(&ui, "다음에 시작할 때"), "{}", ui.screen());
}

#[test]
fn cp21_message_of_files_only_is_a_blank_row() {
    let message = format!("{ATTACHED_MARK}\n- /a/shot.png");
    let mut ui = Ui::with(80, 24, said(&[&message]));
    ui.sent();
    open_page(&mut ui);
    let screen = ui.screen();
    let (row, _) = ui.find("첨부 파일").expect(&screen);
    assert!(ui.rows()[row].contains(theme::PICKED), "{screen}");
}

#[test]
fn cp21_files_of_one_session_stay_on_the_screen_of_another() {
    let mut ui = files(80, 24);
    ui.update(attached(3, "~/work", said(&["다른 질문"])));
    assert!(!ui.screen().contains("parser.rs"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    let sent = ui.sent();
    assert!(
        !sent
            .iter()
            .any(|command| matches!(command, Command::Ask(Ask::Branch(_)))),
        "{sent:?}"
    );
}

#[test]
fn cp21_delete_question_hides_what_is_lost_or_its_answers() {
    let mut ui = Ui::new(40, 10);
    ui.ctrl('s');
    ui.update(Update::Sessions(vec![entry(2, "~/work", "질문", 2, false)]));
    for key in [KeyCode::Tab, KeyCode::Right, KeyCode::Right, KeyCode::Enter] {
        ui.key(key, NONE);
    }
    let of: SessionId = id(2).parse().unwrap();
    let until = fixtures::ways_back().ways[0].until;
    let weighed = Weighed {
        commits: Some(2),
        ways_back: Lost {
            ways: 2,
            bytes: Some(3 << 20),
            until,
        },
        folder: None,
    };
    ui.update(Update::Kept(Kept::Weigh(of), KeptAnswer::Weighed(weighed)));
    let answers = |ui: &Ui| {
        let screen = ui.screen();
        assert!(screen.contains("그대로 두기"), "{screen}");
        assert!(screen.contains("세션 지우기"), "{screen}");
    };
    answers(&ui);
    // Nobody says yes to what is still below the screen.
    ui.wait();
    ui.sent();
    ui.key(KeyCode::Down, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert!(
        says(&ui, "PgDn으로 끝까지 읽은 뒤에 고르세요"),
        "{}",
        ui.screen()
    );
    assert_eq!(ui.sent(), []);
    // All of it can be read, and it says that there is more.
    let mut read = squashed(&ui.screen());
    assert!(ui.screen().contains("PgDn"), "{}", ui.screen());
    for _ in 0..10 {
        ui.key(KeyCode::PageDown, NONE);
        answers(&ui);
        read += &squashed(&ui.screen());
    }
    for said in [
        "stash가 2개",
        "돌아가는 길 2개",
        "이름을 바꾸고 알려 드립니다.",
    ] {
        assert!(read.contains(&squashed(said)), "{said}:\n{}", ui.screen());
    }
    ui.wait();
    ui.key(KeyCode::Enter, NONE);
    let sent = ui.sent();
    assert!(
        matches!(&sent[..], [Command::Kept(Kept::Delete { .. })]),
        "{sent:?}"
    );
}

#[test]
fn cp21_where_the_ways_back_come_from_is_cut_off() {
    let mut ui = Ui::with(40, 12, said(&["첫 질문"]));
    ui.sent();
    open_page(&mut ui);
    let ways = Found::WaysBack(Ok(fixtures::ways_back()));
    found(&mut ui, &Ask::WaysBack, ways);
    ui.key(KeyCode::Up, NONE);
    ui.key(KeyCode::Up, NONE);
    assert!(says(&ui, Source::Outside.label()), "{}", ui.screen());
}

#[test]
fn cp21_note_of_the_files_without_a_name_cannot_be_read() {
    let mut ui = files(40, 12);
    down(&mut ui, 5);
    let note = "이름을 보일 수 없는 파일 1개는 그대로 둡니다";
    assert!(says(&ui, note), "{}", ui.screen());
    // It is no file: the count stays, and there is nothing to choose.
    ui.write(" ");
    assert!(ui.screen().contains("5/5"), "{}", ui.screen());
    assert_eq!(confirm(&mut ui).1.unwrap(), CHOSEN);
}

#[test]
fn cp21_row_says_what_was_done_and_not_what_will_happen() {
    let ui = files(80, 24);
    let screen = ui.screen();
    for past in ["고침", "지움", "되살림"] {
        assert!(!screen.contains(past), "{past}:\n{screen}");
    }
    assert!(says(&ui, "되돌리면 파일이 이렇게 바뀝니다"), "{screen}");
    // Nobody can choose it, so nothing will happen to it.
    let stays = screen.lines().find(|line| line.contains("docs/latest"));
    assert!(
        stays.is_some_and(|line| line.contains("그대로 둡니다")),
        "{screen}"
    );

    let mut ui = way();
    let ask = ask_files(&mut ui, KeyCode::Enter);
    list(&mut ui, &ask, Ok(fixtures::look()));
    let screen = ui.screen();
    assert!(screen.contains("되돌리기 전 내용으로"), "{screen}");
    assert!(
        says(&ui, "되돌리기를 취소하면 파일이 이렇게 바뀝니다"),
        "{screen}"
    );
}

#[test]
fn cp21_yes_deletes_files_without_saying_so() {
    const ONE: &str = "파일 1개가 지워집니다";
    for (width, height) in [(80, 24), (40, 14)] {
        let mut ui = files(width, height);
        assert!(says(&ui, ONE), "{width}x{height}:\n{}", ui.screen());
        // Not chosen, so it stays.
        down(&mut ui, 1);
        ui.write(" ");
        assert!(!ui.screen().contains("개가 지워"), "{}", ui.screen());
    }
}

#[test]
fn cp21_way_back_is_not_offered_where_it_was_said() {
    const HOW: &str = "되돌리기 취소: /fork";
    let mut ui = Ui::with(80, 24, said(&["첫 질문"]));
    ui.events([Event::Announced(
        "에이전트의 커밋 1개를 저장소로 꺼냈습니다.".into(),
    )]);
    assert!(!ui.screen().contains(HOW), "{}", ui.screen());
    let done = format!("파일 3개를 되돌렸습니다\n{WAY_BACK}");
    ui.events([Event::Announced(done)]);
    assert!(ui.screen().contains(HOW), "{}", ui.screen());
}

#[test]
fn cp21_new_session_without_files_does_not_say_that_it_opened() {
    const OPENED: &str = "앞의 대화로 새 세션을 열었습니다";
    let mut ui = page();
    let ask = enter(&mut ui);
    answer(&mut ui, ask, Ok(7));
    ui.update(attached(7, "~/work", Session::default()));
    assert!(says(&ui, OPENED), "{}", ui.screen());

    // With files the session says what became of them.
    let mut ui = files(80, 24);
    let (ask, _) = confirm(&mut ui);
    answer(&mut ui, ask, Ok(7));
    ui.update(attached(7, "~/work", Session::default()));
    assert!(!says(&ui, OPENED), "{}", ui.screen());
}

/// The list comes by itself, under an Enter that was meant for the page before it.
#[test]
fn cp21_enter_from_before_the_list_puts_files_back() {
    let mut ui = files(80, 24);
    ui.press_too_early(KeyCode::Enter);
    let (_, sent) = confirm(&mut ui);
    assert_eq!(sent.unwrap(), CHOSEN);

    let mut ui = way();
    let ask = ask_files(&mut ui, KeyCode::Enter);
    list(&mut ui, &ask, Ok(fixtures::look()));
    ui.press_too_early(KeyCode::Enter);
    ui.key(KeyCode::Enter, NONE);
    let sent = ui.sent();
    assert!(
        matches!(&sent[..], [Command::Ask(Ask::TakeBack { run: 4, .. })]),
        "{sent:?}"
    );
}

#[test]
fn issue_208_branch_files_same_batch_toggle_and_enter_sends_nothing() {
    use crossterm::event::{Event as Input, KeyEvent};

    let mut ui = files(80, 24);
    ui.wait();
    for code in [KeyCode::Down, KeyCode::Char(' '), KeyCode::Enter] {
        ui.app.input(Input::Key(KeyEvent::new(code, NONE)));
    }
    ui.draw();
    assert_eq!(ui.sent(), []);
    ui.wait();
    let (_, sent) = confirm(&mut ui);
    assert_eq!(sent.unwrap(), ["src/parser.rs", "tests/windows.txt"]);
}
