//! The page of a pull request. Nothing is sent before every word of it was on the screen, and the
//! CI is read only while somebody looks.

use std::time::{Duration, Instant};

use crossterm::event::KeyCode;
use piecrust_client::approval::Event as Approval;
use piecrust_client::memory::HOLD;
use piecrust_client::pull::{LOG_UNREAD, LOOK_AGAIN, PullAsk, PullFound, UNREAD, WRITTEN, Wanted};
use piecrust_client::{Ask, Command, Found, Update};
use piecrust_testkit::{fixtures, replay};

use super::{NONE, Ui};

fn asked(sent: Vec<Command>) -> Vec<PullAsk> {
    let pull = sent.into_iter().filter_map(|command| match command {
        Command::Ask(Ask::Pull(ask)) => Some(ask),
        _ => None,
    });
    pull.collect()
}

fn checks(pressed: bool) -> PullAsk {
    let text = piecrust_core::Text::new;
    PullAsk::Checks {
        repository: text("github.com/owner/parser"),
        branch: text("main"),
        pressed,
    }
}

struct Page {
    ui: Ui,
    now: Instant,
}

impl Page {
    /// Opened from the page of branches, with its form and CI answered.
    fn open(height: u16, title: &str, body: &str) -> Self {
        Self::sized(80, height, title, body)
    }

    fn sized(width: u16, height: u16, title: &str, body: &str) -> Self {
        let mut ui = Ui::after(width, height, fixtures::proposing(title, body));
        let now = Instant::now();
        ui.at(now);
        ui.command("/브랜치");
        ui.update(Update::Found(Ask::Git, replay::found(&Ask::Git)));
        drop(ui.sent());
        let mut page = Self { ui, now };
        page.key(KeyCode::Char('y'));
        let asks = asked(page.ui.sent());
        assert_eq!(asks.len(), 2, "{asks:?}");
        for ask in asks {
            page.answer(ask);
        }
        page
    }

    fn answer(&mut self, ask: PullAsk) {
        let ask = Ask::Pull(ask);
        let found = replay::found(&ask);
        self.ui.update(Update::Found(ask, found));
    }

    fn pass(&mut self, time: Duration) {
        self.now += time;
        self.ui.at(self.now);
    }

    fn key(&mut self, code: KeyCode) {
        self.ui.key(code, NONE);
    }

    fn keys(&mut self, code: KeyCode, times: usize) {
        for _ in 0..times {
            self.key(code);
        }
    }

    /// The agent's text into the form, and on to the confirmation. The mark starts on `base`.
    fn confirm(&mut self) {
        self.keys(KeyCode::Down, 4);
        self.key(KeyCode::Enter);
        self.key(KeyCode::Down);
        self.key(KeyCode::Enter);
    }

    /// Reads the confirmation to its end, and gives every screen of it.
    fn read(&mut self) -> String {
        let mut seen = String::new();
        for _ in 0..40 {
            seen.push_str(&self.ui.screen());
            seen.push('\n');
            self.pass(Duration::from_millis(100));
            self.key(KeyCode::PageDown);
        }
        seen
    }

    fn yes(&mut self) -> Vec<PullAsk> {
        self.key(KeyCode::Char('y'));
        asked(self.ui.sent())
    }
}

fn body() -> String {
    let lines: Vec<String> = (0..40)
        .map(|line| format!("- **{line}번째** <b>줄</b>"))
        .collect();
    lines.join("\n")
}

#[test]
fn cp33_pull_request_is_sent_before_all_of_it_was_shown() {
    let body = body();
    let mut page = Page::open(20, "파서를 고칩니다", &body);
    assert!(page.ui.screen().contains("github.com/owner/parser"));
    page.confirm();
    // Only its top is on the screen, however long it stays.
    page.pass(HOLD * 3);
    assert_eq!(page.yes(), []);
    assert!(page.ui.screen().contains(UNREAD));
    let seen = page.read();
    // Literal characters, not Markdown, and every line.
    for line in body.lines() {
        assert!(seen.contains(line), "{line}:\n{seen}");
    }
    for words in ["main → develop", "파서를 고칩니다", "누구나 봅니다"] {
        assert!(seen.contains(words), "{words}:\n{seen}");
    }
    page.pass(HOLD);
    let sent = page.yes();
    let wanted = Wanted {
        form: "1".into(),
        base: "develop".into(),
        title: "파서를 고칩니다".into(),
        body,
        draft: false,
    };
    assert_eq!(sent, [PullAsk::Open(Box::new(wanted))]);
    assert_eq!(page.yes(), []);
}

#[test]
fn cp33_long_line_loses_a_letter_on_the_screen() {
    // No letter is like the one before it, and there is no space to break the line at.
    let ascii: String = ('0'..='z').cycle().take(400).collect();
    let hangul: String = ('\u{ac00}'..).take(400).collect();
    for (title, body) in [(&ascii, &hangul), (&hangul, &ascii)] {
        let mut page = Page::open(60, title, body);
        page.confirm();
        let screen = page.ui.screen();
        let rows = screen.lines().filter_map(|row| row.split_once('│'));
        let shown: String = rows.map(|(_, words)| words.trim()).collect();
        assert_eq!(shown, format!("{title}{body}"));
    }
}

#[test]
fn cp33_window_without_room_for_a_letter_counts_as_read() {
    let sent = (3..16).map(|width| {
        let mut page = Page::sized(width, 60, "제목", "본문");
        page.confirm();
        let seen = page.read();
        page.pass(HOLD);
        let sent = !page.yes().is_empty();
        let shown = "제목본문".chars().all(|letter| seen.contains(letter));
        assert!(shown || !sent, "{width}:\n{seen}");
        sent
    });
    let sent: Vec<bool> = sent.collect();
    assert!(sent.contains(&true) && sent.contains(&false), "{sent:?}");
}

#[test]
fn cp33_mark_moves_to_another_button_when_an_answer_comes() {
    let mut page = Page::open(60, "t", "b");
    // On the failed job.
    page.keys(KeyCode::Down, 9);
    let ask = checks(false);
    let PullFound::Checks(Ok(mut found)) = fixtures::pull(&ask) else {
        panic!("no checks");
    };
    let runs = &mut found.actions.as_mut().unwrap().runs;
    runs.rotate_left(1);
    let found = Found::Pull(PullFound::Checks(Ok(found)));
    page.ui.update(Update::Found(Ask::Pull(ask), found));
    page.key(KeyCode::Enter);
    let asks = asked(page.ui.sent());
    assert!(
        matches!(&asks[..], [PullAsk::Log { job: 7, .. }]),
        "{asks:?}"
    );
}

#[test]
fn cp33_confirmation_that_was_edited_counts_as_read() {
    let mut page = Page::open(60, "제목", "본문");
    page.confirm();
    page.pass(HOLD);
    // Back to the form, and one switch is turned.
    page.key(KeyCode::Esc);
    page.keys(KeyCode::Up, 2);
    page.key(KeyCode::Char(' '));
    page.keys(KeyCode::Down, 2);
    page.key(KeyCode::Enter);
    assert!(page.ui.screen().contains("초안(draft): 예"));
    // A key right after it came is from before it was there.
    assert_eq!(page.yes(), []);
    page.pass(HOLD);
    let sent = page.yes();
    assert!(
        matches!(&sent[..], [PullAsk::Open(wanted)] if wanted.draft),
        "{sent:?}"
    );
}

#[test]
fn cp33_hostile_words_reach_the_screen_or_are_sent() {
    let hostile = "a\u{202e}b\u{1b}[31mc";
    let mut page = Page::open(60, hostile, hostile);
    let ask = checks(false);
    let found = match fixtures::pull(&ask) {
        PullFound::Checks(Ok(mut checks)) => {
            let actions = checks.actions.as_mut().ok();
            if let Some(run) = actions.and_then(|actions| actions.runs.first_mut()) {
                run.name = piecrust_core::Text::new(hostile);
            }
            PullFound::Checks(Ok(checks))
        }
        other => other,
    };
    page.ui
        .update(Update::Found(Ask::Pull(ask), Found::Pull(found)));
    let raw = |screen: String| screen.contains(['\u{202e}', '\u{1b}']);
    assert!(!raw(page.ui.screen()));
    page.confirm();
    assert!(!raw(page.ui.screen()));
    page.pass(HOLD);
    let sent = page.yes();
    let [PullAsk::Open(wanted)] = &sent[..] else {
        panic!("{sent:?}");
    };
    // What was sent is what the screen showed, without the signs that it does not draw.
    assert_eq!(wanted.title, "a\u{fffd}b\u{241b}[31mc");
    assert_eq!(wanted.body, wanted.title);
}

#[test]
fn cp33_ci_is_read_while_nobody_looks() {
    let again = Duration::from_secs(LOOK_AGAIN + 1);
    let mut page = Page::open(60, "t", "b");
    assert_eq!(asked(page.ui.sent()), []);
    page.pass(again);
    assert_eq!(asked(page.ui.sent()), [checks(false)]);
    page.answer(checks(false));
    // A card lies over it.
    let [(question, _), ..] = fixtures::questions();
    let id = question.id.clone();
    page.ui.update(Update::Approval(Approval::Asked(question)));
    page.pass(again);
    assert_eq!(asked(page.ui.sent()), []);
    page.ui.update(Update::Approval(Approval::Approved(id)));
    page.pass(Duration::from_millis(100));
    assert_eq!(asked(page.ui.sent()), [checks(false)]);
    page.answer(checks(false));
    // The user leaves it.
    page.key(KeyCode::Esc);
    page.pass(again * 3);
    assert_eq!(asked(page.ui.sent()), []);
}

#[test]
fn cp33_log_of_a_failed_job_is_sent_unread() {
    let mut page = Page::open(60, "t", "b");
    // Down from `base` to the entry of the failed job: title, body, draft, fill, review,
    // refresh, the run, the job.
    page.keys(KeyCode::Down, 9);
    page.key(KeyCode::Enter);
    let asks = asked(page.ui.sent());
    let [ask @ PullAsk::Log { job: 7, .. }] = &asks[..] else {
        panic!("{asks:?}\n{}", page.ui.screen());
    };
    page.answer(ask.clone());
    // It is in the input. An Enter that was for something else does not send it.
    assert!(page.ui.screen().contains("job 7의 로그입니다"));
    assert!(!page.ui.screen().contains(WRITTEN));
    page.key(KeyCode::Enter);
    assert_eq!(page.ui.sent(), []);
    assert!(page.ui.screen().contains(LOG_UNREAD));
    page.pass(HOLD);
    page.key(KeyCode::Enter);
    let sent = page.ui.sent();
    assert!(
        matches!(&sent[..], [Command::Submit(words)] if words.contains("job 7의 로그입니다")),
        "{sent:?}"
    );
}
