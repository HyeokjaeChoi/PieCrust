//! The page of a pull request. Nothing is sent before every word of it was in sight, and the CI is
//! read only while somebody looks.

use piecrust_client::pull::{LOG_UNREAD, LOOK_AGAIN, Opening, PullAsk, PullFound, UNREAD, Wanted};
use piecrust_testkit::replay::found;

use super::*;

const OPEN: &str = "PR 열기";

fn checks(pressed: bool) -> PullAsk {
    PullAsk::Checks {
        repository: Text::new("github.com/owner/parser"),
        branch: Text::new("main"),
        pressed,
    }
}

impl Ui {
    /// The window with the page of the pushed branch, its form and CI answered.
    fn pulling(size: (f32, f32), title: &str, body: &str) -> Self {
        let mut ui = Self::after(size, fixtures::proposing(title, body));
        ui.open_panel("브랜치");
        ui.update(Update::Found(Ask::Git, found(&Ask::Git)));
        drop(ui.sent());
        // The entry is below the commits and the pushes.
        ui.scroll_panel(400.0);
        ui.click("button", "PR 열기: main");
        let asks = ui.pulls();
        assert_eq!(asks.len(), 2, "{asks:?}");
        for ask in asks {
            ui.replies(ask);
        }
        ui
    }

    fn replies(&mut self, ask: PullAsk) {
        let ask = Ask::Pull(ask);
        let found = found(&ask);
        self.update(Update::Found(ask, found));
    }

    /// What was asked about pull requests since the last time.
    fn pulls(&self) -> Vec<PullAsk> {
        let sent = self.sent().into_iter();
        sent.filter_map(|command| match command {
            Command::Ask(Ask::Pull(asked)) => Some(asked),
            _ => None,
        })
        .collect()
    }

    fn seconds_pass(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.window.frame(1.0);
            self.frame(PresentedOutcome::Presented(None));
        }
        self.settle();
    }

    /// The wheel over the panel on the right.
    fn scroll_panel(&mut self, down: f32) {
        let (width, height) = self.size;
        let core = self.window.core_mut();
        core.wheel_xy(width - 100.0, height - 100.0, 0.0, -down);
        self.settle();
    }

    fn confirm(&mut self) {
        self.click("button", "에이전트가 쓴 글 넣기");
        self.click("button", "보낼 내용 보기");
    }
}

fn body() -> String {
    let lines: Vec<String> = (0..80)
        .map(|line| format!("- **{line}번째** <b>줄</b>"))
        .collect();
    lines.join("\n")
}

#[test]
fn cp33_gui_pull_request_is_sent_before_all_of_it_was_shown() {
    let body = body();
    let mut ui = Ui::pulling(WIDE, "파서를 고칩니다", &body);
    ui.confirm();
    // All the words, as the characters that they are.
    assert!(ui.texts().contains(&body));
    assert_eq!(ui.names("link"), Vec::<String>::new());
    // Its top and its end, however long they stay, but nothing between them.
    ui.seconds_pass(3);
    ui.scroll_panel(100_000.0);
    ui.seconds_pass(3);
    assert!(ui.shows(UNREAD));
    ui.click("button", OPEN);
    assert_eq!(ui.pulls(), []);
    ui.scroll_panel(-100_000.0);
    for _ in 0..30 {
        ui.scroll_panel(300.0);
    }
    ui.seconds_pass(2);
    ui.click("button", OPEN);
    let wanted = Wanted {
        form: "1".into(),
        base: "develop".into(),
        title: "파서를 고칩니다".into(),
        body,
        draft: false,
    };
    // Its CI was due meanwhile.
    let mut sent = ui.pulls();
    sent.retain(|ask| !matches!(ask, PullAsk::Checks { .. }));
    assert_eq!(sent, [PullAsk::Open(Box::new(wanted))]);
}

#[test]
fn cp33_gui_confirmation_that_was_edited_counts_as_read() {
    let mut ui = Ui::pulling((WIDE.0, 2000.0), "제목", "본문");
    ui.confirm();
    ui.seconds_pass(2);
    ui.click("button", "고치기");
    ui.click("checkbox", "초안으로 열기");
    ui.window.click_by_role("button", "보낼 내용 보기");
    ui.frame(PresentedOutcome::Presented(None));
    // A click right after it came is from before it was there.
    ui.window.click_by_role("button", OPEN);
    for _ in 0..3 {
        ui.frame(PresentedOutcome::Presented(None));
    }
    assert_eq!(ui.pulls(), []);
    ui.seconds_pass(2);
    ui.click("button", OPEN);
    let sent = ui.pulls();
    assert!(
        matches!(&sent[..], [PullAsk::Open(wanted)] if wanted.draft),
        "{sent:?}"
    );
}

#[test]
fn cp33_gui_hostile_words_reach_the_screen_or_are_sent() {
    let hostile = "a\u{202e}b [x](https://example.com)";
    let mut ui = Ui::pulling((WIDE.0, 2000.0), hostile, hostile);
    ui.confirm();
    let safe = "a\u{fffd}b [x](https://example.com)";
    assert!(ui.texts().contains(&safe.to_owned()));
    assert!(!ui.texts().iter().any(|text| text.contains('\u{202e}')));
    assert_eq!(ui.names("link"), Vec::<String>::new());
    ui.seconds_pass(2);
    ui.click("button", OPEN);
    let sent = ui.pulls();
    assert!(
        matches!(&sent[..], [PullAsk::Open(wanted)] if wanted.title == safe && wanted.body == safe),
        "{sent:?}"
    );
}

#[test]
fn cp12_gui_button_that_goes_takes_the_keyboard_to_the_start_of_the_window() {
    let mut ui = Ui::pulling(WIDE, "t", "b");
    for _ in 0..60 {
        if ui.keyboard() == "브랜치로" {
            break;
        }
        ui.press(Key::Tab);
    }
    assert_eq!(ui.keyboard(), "브랜치로");
    ui.press(Key::Enter);
    assert_eq!(ui.keyboard(), "브랜치");
    // Nothing that can be pressed had it in between.
    ui.press(Key::Tab);
    assert_eq!(ui.keyboard(), "커밋 요청");
}

#[test]
fn cp12_gui_words_of_a_pull_request_are_gone_after_a_reconnect() {
    let mut ui = Ui::pulling(WIDE, "t", "b");
    ui.click("textbox", "제목");
    ui.write("내가 적은 제목");
    ui.click("button", "보낼 내용 보기");
    assert!(ui.names("button").contains(&OPEN.into()));
    let again = |ui: &mut Ui, of| {
        ui.lose_link();
        drop(ui.sent());
        ui.update(attached(of, "~/work", Session::default()));
        ui.pulls()
    };
    let asks = again(&mut ui, 9);
    assert_eq!(asks.len(), 2, "{asks:?}");
    for ask in asks {
        ui.replies(ask);
    }
    // All of it has to be looked at again before it is sent.
    assert!(!ui.names("button").contains(&OPEN.into()));
    assert_eq!(super::goal::value(&ui, "제목"), "내가 적은 제목");
    // Another session gets none of it.
    assert_eq!(again(&mut ui, 8), []);
    assert!(!ui.names("textbox").contains(&"제목".into()));
}

/// The link attaches again by itself, and the requests to GitHub begin only with a press.
#[test]
fn cp33_gui_page_that_nobody_sees_asks_github_after_a_reconnect() {
    let back = |ui: &mut Ui| ui.update(attached(9, "~/work", Session::default()));
    let leaves = [
        |ui: &mut Ui, away: bool| match away {
            true => ui.click("button", "브랜치로"),
            false => ui.click("button", "PR 열기: main"),
        },
        |ui: &mut Ui, _| ui.open_panel("브랜치"),
        |ui: &mut Ui, away: bool| {
            ui.window.set_live_visible(!away);
            ui.seconds_pass(1);
        },
    ];
    for (nth, leaves) in leaves.into_iter().enumerate() {
        let mut ui = Ui::pulling((WIDE.0, 2000.0), "t", "b");
        ui.click("textbox", "제목");
        ui.write("내가 적은 제목");
        leaves(&mut ui, true);
        ui.lose_link();
        back(&mut ui);
        ui.update(Update::Found(Ask::Git, found(&Ask::Git)));
        ui.seconds_pass(LOOK_AGAIN + 1);
        assert_eq!(ui.pulls(), [], "way {nth}");
        leaves(&mut ui, false);
        let asks = ui.pulls();
        assert_eq!(asks.len(), 2, "way {nth}: {asks:?}");
        for ask in asks {
            ui.replies(ask);
        }
        assert_eq!(super::goal::value(&ui, "제목"), "내가 적은 제목");
    }
}

#[test]
fn cp33_gui_pull_request_that_may_be_out_is_offered_again() {
    for stays in [false, true] {
        let mut ui = Ui::pulling((WIDE.0, 2000.0), "t", "b");
        ui.confirm();
        ui.seconds_pass(2);
        ui.click("button", OPEN);
        let sent = ui.pulls();
        assert!(sent.iter().any(|ask| matches!(ask, PullAsk::Open(_))));
        // The link may be there again before it was ever said to be lost.
        if stays {
            ui.lose_link();
        }
        ui.update(attached(9, "~/work", Session::default()));
        let unknown = "열렸는지 모릅니다";
        assert!(ui.shows(unknown), "{:#?}", ui.texts());
        for ask in ui.pulls() {
            ui.replies(ask);
        }
        assert!(ui.shows(unknown), "{:#?}", ui.texts());
        assert!(!ui.names("button").contains(&"보낼 내용 보기".into()));
        // Only the list of GitHub, read anew, brings the form back, with the words in it.
        ui.click("button", "양식 다시 열기");
        for ask in ui.pulls() {
            ui.replies(ask);
        }
        assert_eq!(super::goal::value(&ui, "제목"), "t");
    }
}

/// Only the answer was lost, and the form that is read next names the pull request.
#[test]
fn cp33_gui_pull_request_that_is_out_is_said_to_be_unseen() {
    let mut ui = Ui::pulling((WIDE.0, 2000.0), "t", "b");
    ui.confirm();
    ui.seconds_pass(2);
    ui.click("button", OPEN);
    let sent = ui.pulls();
    let open = sent.iter().find(|ask| matches!(ask, PullAsk::Open(_)));
    let PullFound::Open(Opening::Opened { pull, .. }) = fixtures::pull(open.unwrap()) else {
        panic!("{sent:?}");
    };
    ui.update(attached(9, "~/work", Session::default()));
    assert!(ui.shows("열렸는지 모릅니다"));
    for ask in ui.pulls() {
        let mut found = fixtures::pull(&ask);
        if let PullFound::Form(Ok(form)) = &mut found {
            form.open = Some(pull.clone());
        }
        ui.update(Update::Found(Ask::Pull(ask), Found::Pull(found)));
    }
    assert!(ui.shows("열린 PR #12"), "{:#?}", ui.texts());
    assert!(!ui.shows("열렸는지 모릅니다"), "{:#?}", ui.texts());
}

#[test]
fn cp33_gui_ci_is_read_while_nobody_looks() {
    let again = LOOK_AGAIN + 1;
    let mut ui = Ui::pulling(WIDE, "t", "b");
    assert_eq!(ui.pulls(), []);
    ui.seconds_pass(again);
    assert_eq!(ui.pulls(), [checks(false)]);
    ui.replies(checks(false));
    // The window is hidden.
    ui.window.set_live_visible(false);
    ui.seconds_pass(again * 3);
    assert_eq!(ui.pulls(), []);
    ui.window.set_live_visible(true);
    ui.seconds_pass(1);
    assert_eq!(ui.pulls(), [checks(false)]);
    ui.replies(checks(false));
    // The page of the branches is in its place.
    ui.click("button", "브랜치로");
    ui.seconds_pass(again * 3);
    assert_eq!(ui.pulls(), []);
}

#[test]
fn cp33_gui_log_of_a_failed_job_is_sent_unread() {
    let mut ui = Ui::pulling((WIDE.0, 3000.0), "t", "b");
    ui.click("button", "에이전트에게 주기: test");
    let asks = ui.pulls();
    let [ask @ PullAsk::Log { job: 7, .. }] = &asks[..] else {
        panic!("{asks:?}");
    };
    let ask = Ask::Pull(ask.clone());
    let log = Update::Found(ask.clone(), found(&ask));
    ui.updates.try_send(Some(log)).unwrap();
    for _ in 0..3 {
        ui.frame(PresentedOutcome::Presented(None));
    }
    assert!(ui.window.state.draft().contains("job 7의 로그입니다"));
    // An Enter that was for something else.
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert!(ui.shows(LOG_UNREAD));
    ui.seconds_pass(1);
    ui.press(Key::Enter);
    let sent = ui.sent();
    assert!(
        matches!(&sent[..], [Command::Submit(words)] if words.contains("job 7의 로그입니다")),
        "{sent:?}"
    );
}

#[test]
fn cp33_gui_log_that_no_display_showed_is_sent() {
    let mut ui = Ui::pulling((WIDE.0, 3000.0), "t", "b");
    ui.click("button", "에이전트에게 주기: test");
    let asks = ui.pulls();
    let [ask @ PullAsk::Log { .. }] = &asks[..] else {
        panic!("{asks:?}");
    };
    let ask = Ask::Pull(ask.clone());
    let log = Update::Found(ask.clone(), found(&ask));
    ui.updates.try_send(Some(log)).unwrap();
    // The display sleeps.
    for _ in 0..3 * 60 {
        ui.frame(PresentedOutcome::Discarded);
    }
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert!(ui.shows(LOG_UNREAD));
    // It is awake again.
    for _ in 0..3 * 60 {
        ui.frame(PresentedOutcome::Presented(None));
    }
    ui.press(Key::Enter);
    assert!(matches!(&ui.sent()[..], [Command::Submit(_)]));
}
