use std::time::Instant;

use crossterm::event::KeyCode;
use piecrust_client::approval::Event;
use piecrust_client::memory::{HOLD, Memory, Remember};
use piecrust_client::{Ask, Command, Found, SessionEntry, SessionId, Update};
use piecrust_core::Text;
use piecrust_testkit::{fixtures, replay};

use super::{NONE, Ui};

fn asked(memory: Remember) -> Command {
    Command::Ask(Ask::Memory(memory))
}

fn notes(memory: Memory) -> Update {
    Update::Found(Ask::Memory(Remember::List), Found::Memory(Ok(memory)))
}

/// The page of memory with the notes on it, and the time that it takes until a key counts.
struct Page {
    ui: Ui,
    now: Instant,
}

impl Page {
    fn open(height: u16, proposals: &[&str]) -> Self {
        let mut ui = Ui::after(80, height, fixtures::remembering(proposals));
        let now = Instant::now();
        ui.at(now);
        ui.command("/기억");
        assert_eq!(ui.sent(), [Command::ListSessions, asked(Remember::List)]);
        ui.update(Update::Found(
            Ask::Memory(Remember::List),
            replay::found(&Ask::Memory(Remember::List)),
        ));
        Self { ui, now }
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

    /// Moves the mark down by this many.
    fn down(&mut self, steps: usize) {
        for _ in 0..steps {
            self.ui.key(KeyCode::Down, NONE);
        }
    }
}

const KEYS: [KeyCode; 6] = [
    KeyCode::Char('s'),
    KeyCode::Char('ㄴ'),
    KeyCode::Char('a'),
    KeyCode::Char('ㅁ'),
    KeyCode::Delete,
    KeyCode::Enter,
];

#[test]
fn cp17_key_from_before_the_page_keeps_a_proposal() {
    // The first is one that is not kept yet.
    let [kept, new, last] = fixtures::PROPOSALS;
    let mut page = Page::open(60, &[new, kept, last]);
    page.wait();
    // Nothing is picked, so what was typed before the page came does nothing.
    for code in KEYS {
        assert_eq!(page.key(code), [], "{code:?}");
    }
    let screen = page.ui.screen();
    for line in [
        "저장한 기억",
        "이 저장소의 main에는",
        "이번 세션의 제안",
        "[문서](https://example.com)",
        "저장됨",
        "저장 전",
        "비밀은",
        "안의 내용",
        // The list was read outside, the words of the notes are the agent's.
        "글은 에이전트가 쓴 것",
        "남은 공간 15 KiB",
    ] {
        assert!(screen.contains(line), "{line}:\n{screen}");
    }
}

#[test]
fn cp17_tui_key_keeps_or_forgets_what_is_not_picked() {
    let mut page = Page::open(60, &fixtures::PROPOSALS);
    let first = fixtures::PROPOSALS[0];
    page.down(1);
    page.wait();
    // A kept note can be forgotten, alone or with all of its session.
    assert_eq!(page.key(KeyCode::Char('s')), []);
    let forget = asked(Remember::Forget(first.into()));
    assert_eq!(page.key(KeyCode::Delete), [forget]);
    assert!(page.ui.screen().contains("제안한 대화에는 남아 있습니다"));
    let from = asked(Remember::ForgetFrom(SessionId::new(1)));
    assert_eq!(page.key(KeyCode::Char('ㅁ')), [from]);

    // The third is the proposal that is kept already, the fourth is not kept yet. A proposal is
    // only put away here, so nothing is sent for it.
    page.down(2);
    assert_eq!(page.key(KeyCode::Char('s')), []);
    page.down(1);
    let keep = asked(Remember::Keep(fixtures::PROPOSALS[1].into()));
    assert_eq!(page.key(KeyCode::Char('ㄴ')), [keep]);
}

/// The key has waited for the loop. If the whole program stood still, not even its time is known.
#[test]
fn cp17_tui_key_that_waited_for_a_screen_that_stood_still_counts() {
    let open = || {
        let mut page = Page::open(60, &["짧은 제안"]);
        page.down(3);
        page
    };
    let (save, away) = (KeyCode::Char('s'), KeyCode::Delete);
    let keep = [asked(Remember::Keep("짧은 제안".into()))];
    let mut page = open();
    let shown = page.now;
    page.ui.app.tick(shown + HOLD + HOLD / 10);
    page.ui.pressed(shown + HOLD / 2, save, NONE);
    page.ui.pressed(shown + HOLD / 2, away, NONE);
    page.ui.draw();
    assert!(page.ui.screen().contains("짧은 제안"));
    assert_eq!(page.ui.sent(), []);
    page.ui.pressed(shown + HOLD, save, NONE);
    assert_eq!(page.ui.sent(), keep);

    let mut page = open();
    let awake = page.now + 9 * HOLD;
    page.ui.turn(awake);
    page.ui.pressed(awake, save, NONE);
    page.ui.at(awake + HOLD / 2);
    page.ui.pressed(awake + HOLD / 2, save, NONE);
    assert_eq!(page.ui.sent(), []);
    let quiet = page.ui.bright_hints();
    page.ui.at(awake + HOLD);
    let both = quiet + "sDelete".len();
    assert_eq!(page.ui.bright_hints(), both, "{}", page.ui.screen());
    page.ui.pressed(awake + HOLD, save, NONE);
    assert_eq!(page.ui.sent(), keep);
}

#[test]
fn cp17_tui_time_before_a_key_counts_runs_under_a_card() {
    let mut page = Page::open(60, &["짧은 제안"]);
    // Below the two notes that are kept.
    page.down(3);
    let [(question, _), ..] = fixtures::questions();
    page.ui.update(Update::Approval(Event::Asked(question)));
    page.wait();
    page.wait();
    page.ui.update(Update::Approval(Event::Over));
    assert!(page.ui.screen().contains("짧은 제안"));
    assert_eq!(page.key(KeyCode::Char('s')), []);
    page.wait();
    let keep = asked(Remember::Keep("짧은 제안".into()));
    assert_eq!(page.key(KeyCode::Char('s')), [keep]);
}

#[test]
fn cp17_click_after_the_list_moved_keeps_another_proposal() {
    let mut page = Page::open(60, &fixtures::PROPOSALS);
    page.down(4);
    page.wait();
    // Another window forgot a note, so everything below it moves.
    let mut fewer = fixtures::memory();
    fewer.entries.pop();
    page.ui.update(notes(fewer));
    assert_eq!(page.key(KeyCode::Char('s')), []);
    // Nor is a note forgotten just after.
    for _ in 0..3 {
        page.ui.key(KeyCode::Up, NONE);
    }
    assert_eq!(page.key(KeyCode::Delete), []);
    page.down(2);
    page.wait();
    // The mark has stayed with its text.
    let keep = asked(Remember::Keep(fixtures::PROPOSALS[1].into()));
    assert_eq!(page.key(KeyCode::Char('s')), [keep]);
    // A failure to keep it leaves the notes on the screen.
    let why = Text::new("기억이 가득 차 저장하지 않았습니다");
    let ask = Ask::Memory(Remember::List);
    page.ui
        .update(Update::Found(ask.clone(), Found::failed(&ask, why)));
    let screen = page.ui.screen();
    assert!(
        screen.contains("가득 차") && screen.contains("cargo test -p parser"),
        "{screen}"
    );
    // The line about it has moved the list.
    assert_eq!(page.key(KeyCode::Char('s')), []);
}

#[test]
fn cp17_tui_proposal_is_kept_before_all_of_it_was_on_the_screen() {
    let lines: Vec<String> = (0..40).map(|at| format!("{at}번 줄")).collect();
    let long = lines.join("\n");
    let mut page = Page::open(16, &["짧은 첫 제안", &long, "짧은 끝 제안"]);
    let unread = |page: &mut Page| {
        page.wait();
        assert_eq!(page.key(KeyCode::Char('s')), [], "{}", page.ui.screen());
        let screen = page.ui.screen();
        assert!(screen.contains("끝까지 읽어야"), "{screen}");
    };
    // On to the next one, which draws the end of the long one, and back to its head.
    page.down(5);
    page.ui.key(KeyCode::Up, NONE);
    assert!(page.ui.screen().contains("0번 줄"), "{}", page.ui.screen());
    unread(&mut page);
    for _ in 0..8 {
        page.ui.key(KeyCode::PageDown, NONE);
    }
    page.wait();
    let keep = asked(Remember::Keep(long.clone()));
    assert_eq!(page.key(KeyCode::Char('s')), [keep]);
    // A short one that fits can be kept at once.
    let mut page = Page::open(60, &["짧은 첫 제안"]);
    page.down(3);
    page.wait();
    let keep = asked(Remember::Keep("짧은 첫 제안".into()));
    assert_eq!(page.key(KeyCode::Char('s')), [keep]);
}

/// What the agent proposes first cannot hide what comes later for good.
#[test]
fn cp17_tui_proposals_put_away_block_the_later_ones() {
    let many: Vec<String> = (0..22).map(|at| format!("제안 {at}번")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let mut page = Page::open(80, &many);
    let screen = page.ui.screen();
    assert!(
        screen.contains("2개가 더 있습니다. 앞의 것을 저장하거나 숨기면 보입니다"),
        "{screen}"
    );
    page.down(3);
    page.wait();
    assert_eq!(page.key(KeyCode::Delete), []);
    let screen = page.ui.screen();
    assert!(!screen.contains("제안 0번"), "{screen}");
    assert!(
        screen.contains("제안 20번") && screen.contains("1개가 더"),
        "{screen}"
    );
    // It stays put away when the page is opened again.
    page.ui.key(KeyCode::Esc, NONE);
    page.ui.command("/기억");
    page.ui.update(Update::Found(
        Ask::Memory(Remember::List),
        replay::found(&Ask::Memory(Remember::List)),
    ));
    let screen = page.ui.screen();
    assert!(
        !screen.contains("제안 0번") && screen.contains("제안 20번"),
        "{screen}"
    );
}

#[test]
fn cp17_tui_note_names_another_session_than_its_own() {
    let mut page = Page::open(60, &[]);
    let entry = SessionEntry {
        id: SessionId::new(1),
        workspace: Text::new("/w"),
        branch: None,
        name: Some(Text::new("파서 고치기")),
        first_prompt: Text::new("p"),
        last_used: 1,
        running: true,
        approvals: 0,
        part: None,
    };
    page.ui.update(Update::Sessions(vec![entry]));
    let screen = page.ui.screen();
    let (titled, _) = page.ui.find("· 파서 고치기").unwrap();
    let (gone, _) = page.ui.find("· 지워진 세션").unwrap();
    assert!(titled < gone, "{screen}");
}

#[test]
fn issue_208_memory_put_away_and_arrival_reset_hold() {
    use crossterm::event::{Event as Input, KeyEvent};

    // Same-batch Delete (put away) + s (keep next proposal) must not keep the next proposal.
    let mut page = Page::open(60, &["첫 제안", "둘째 제안"]);
    page.down(3);
    page.wait();
    page.ui
        .app
        .input(Input::Key(KeyEvent::new(KeyCode::Delete, NONE)));
    page.ui
        .app
        .input(Input::Key(KeyEvent::new(KeyCode::Char('s'), NONE)));
    page.ui.draw();
    assert_eq!(page.ui.sent(), []);

    // An Ok(Memory) arrival in the same batch before redraw must also reset the hold.
    let mut page = Page::open(60, &["짧은 제안"]);
    page.down(3);
    page.wait();
    let mut fewer = fixtures::memory();
    fewer.entries.pop();
    page.ui.app.update(notes(fewer));
    page.ui
        .app
        .input(Input::Key(KeyEvent::new(KeyCode::Char('s'), NONE)));
    page.ui.draw();
    assert_eq!(page.ui.sent(), []);
    page.wait();
    assert_eq!(
        page.key(KeyCode::Char('s')),
        [asked(Remember::Keep("짧은 제안".into()))]
    );
}

#[test]
fn issue_208_memory_written_requests_redraw_for_save_hint() {
    let lines: Vec<String> = (0..40).map(|at| format!("{at}번 줄")).collect();
    let long = lines.join("\n");
    let mut page = Page::open(16, &[&long]);
    page.down(3);
    page.wait();
    let mut saw_redraw = false;
    for _ in 0..8 {
        page.ui.key(KeyCode::PageDown, NONE);
        if page.ui.screen().contains("39번 줄") && !saw_redraw {
            // `app.written()` marks the proposal read while `still` is already true, requesting a redraw.
            assert!(page.ui.app.needs_frame(), "{}", page.ui.screen());
            let dimmed = page.ui.bright_hints();
            page.ui.draw();
            assert_eq!(page.ui.bright_hints(), dimmed + 1, "{}", page.ui.screen());
            saw_redraw = true;
        }
    }
    assert!(saw_redraw, "{}", page.ui.screen());
}
