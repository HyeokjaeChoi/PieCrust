//! What both UIs show of a pull request and its CI: what the agent has proposed, the pushes that
//! one can be opened for, and the state of the page ([ADR 0023]).
//!
//! The agent's text is a call of the tool [`PROPOSE`] in the conversation, so whatever runs inside
//! can make one up. It only fills the form, and only when the user asks for it.
//!
//! [ADR 0023]: https://github.com/HyeokjaeChoi/PieCrust/blob/main/docs/adr/0023-pull-requests.md

use std::ops::Range;
use std::time::Duration;

use piecrust_core::{Item, Session, Text, ToolState};
pub use piecrust_protocol::pull::{
    Actions, Checks, Form, Job, LOOK_AGAIN, Mark, ONLY_GITHUB, Opening, PROPOSE, Pull, PullAsk,
    PullFound, Run, Status, Statuses, Trouble, Wanted,
};

use crate::git::{Git, Push, Pushed};
use crate::memory::{HOLD, Memory, Proposals, Steady};
use crate::{Standing, Yes, utc};

/// The entry of a push and the button of the confirmation.
pub const OPEN: &str = "PR 열기";
/// To the confirmation, from the form.
pub const REVIEW: &str = "보낼 내용 보기";
/// Beside a push if the agent has proposed a text.
pub const WRITTEN: &str = "에이전트가 쓴 글이 있습니다";
/// Puts the agent's text into the form.
pub const FILL: &str = "에이전트가 쓴 글 넣기";
/// Puts the log of a failed job into the input.
pub const GIVE: &str = "에이전트에게 주기";
/// Until all of the confirmation has been on the screen.
pub const UNREAD: &str = "끝까지 읽어야 PR을 열 수 있습니다";
/// A text that a screen would change is not sent.
pub const NOT_SHOWABLE: &str = "화면에 그대로 보일 수 없는 글자가 있어 보낼 수 없습니다";

/// To an Enter that came too early.
pub const LOG_UNREAD: &str = "로그가 방금 들어와 보내지 않았습니다. 읽은 뒤 다시 보내세요";

/// The beginning of a commit, for a place where all of it can be had too.
pub fn short(commit: &Text) -> String {
    commit.as_str().chars().take(7).collect()
}

/// A moment for the eye, to the minute.
pub fn moment(seconds: u64) -> String {
    let at = utc(seconds).replace('T', " ");
    format!("{} UTC", at.get(..16).unwrap_or(&at))
}

/// The end of a wait in the same words. The minute that has begun still belongs to it.
pub fn end_of(until: u64) -> String {
    moment(until.next_multiple_of(60))
}

/// A log has come into the input while the user may have been writing there. Until it has stood
/// in sight for a while, nothing sends the input: that would send the words of others unread.
#[derive(Debug, Default)]
pub struct Unread(Option<Standing>);

impl Unread {
    pub fn came(&mut self) {
        self.0 = Some(Standing::default());
    }

    /// Call it with every frame: the time if the input is in sight, and whether it is `empty`.
    pub fn look(&mut self, now: Option<Duration>, empty: bool) {
        match (&mut self.0, now) {
            (log, _) if empty => *log = None,
            (Some(standing), Some(now)) => standing.on_screen(now),
            (Some(standing), None) => standing.gone(),
            (None, _) => {}
        }
    }

    /// Whether what was `pressed` then must not send the input. After one that may, all may.
    pub fn holds(&mut self, pressed: Duration) -> bool {
        self.0.take_if(|log| log.is_meant(pressed, HOLD));
        self.waits()
    }

    /// No press has sent it yet, so nothing else does.
    pub fn waits(&self) -> bool {
        self.0.is_some()
    }
}

/// The one thing that [`Steady`] follows here: the whole confirmation.
const ALL: &str = "confirm";

/// The title and the body that the agent proposed last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub title: Text,
    pub body: Text,
}

/// Of the newest successful call. Both are made safe to draw, and the title is one line.
pub fn written(session: &Session) -> Option<Written> {
    let of = |item: &Item| {
        let Item::Tool(tool) = item else {
            return None;
        };
        if tool.name.as_str() != PROPOSE || tool.state != ToolState::Succeeded {
            return None;
        }
        let input: serde_json::Value = serde_json::from_str(tool.input.as_str()).ok()?;
        let string = |name| input.get(name).and_then(serde_json::Value::as_str);
        let title = Text::new(string("title")?).as_str().replace('\n', " ");
        Some(Written {
            title: Text::new(title.trim()),
            body: Text::new(string("body")?),
        })
    };
    let calls = session.transcript().iter();
    calls.rev().find_map(|(_, item)| of(item))
}

/// The pushes that a pull request is offered for: one for each branch that GitHub has confirmed.
pub fn offered(git: &Git) -> Vec<&Push> {
    let mut found: Vec<&Push> = Vec::new();
    for push in git.pushes.iter().filter(|push| push.ended == Pushed::Done) {
        let same =
            |other: &&Push| other.repository == push.repository && other.branch == push.branch;
        if !found.iter().any(same) {
            found.push(push);
        }
    }
    found
}

/// What the user confirms: exactly these words are sent. A change of any of them makes another
/// one, which nobody has read.
#[derive(Debug)]
pub struct Confirm {
    wanted: Wanted,
    head: Vec<String>,
    notices: Vec<String>,
    steady: Steady,
}

impl Confirm {
    /// `None` if a screen would change a character of the words.
    fn new(form: &Form, wanted: Wanted) -> Option<Self> {
        let shown = |words: &str| Text::new(words).as_str() == words;
        let one_line = |words: &str| shown(words) && !words.contains('\n');
        if !one_line(&wanted.base) || !one_line(&wanted.title) || !shown(&wanted.body) {
            return None;
        }
        let draft = if wanted.draft { "예" } else { "아니요" };
        let head = vec![
            format!("저장소 {}", form.repository.as_str()),
            format!("브랜치 {} → {}", form.branch.as_str(), wanted.base),
            format!("커밋 {}", form.commit.as_str()),
            format!("초안(draft): {draft}"),
        ];
        Some(Self {
            wanted,
            head,
            notices: form.notices(),
            steady: Steady::default(),
        })
    }

    pub fn wanted(&self) -> &Wanted {
        &self.wanted
    }

    /// Above the title and the body.
    pub fn head(&self) -> &[String] {
        &self.head
    }

    /// Below them.
    pub fn notices(&self) -> &[String] {
        &self.notices
    }

    /// Call it before each frame that has the confirmation.
    pub fn look(&mut self) {
        self.steady.look(&Memory::default(), &Proposals::default());
    }

    /// This part of all of it is on the next frame, as [`Steady::seen`] takes it.
    pub fn seen(&mut self, part: Range<usize>, layout: [usize; 2]) {
        self.steady.seen(ALL, part, layout);
    }

    /// Returns whether all of it has been there only now.
    pub fn on_screen(&mut self, now: Duration) -> bool {
        self.steady.on_screen(now)
    }

    /// It is not on the screen any more.
    pub fn away(&mut self) {
        self.steady.away();
    }

    pub fn stood_still(&mut self, now: Duration) -> bool {
        self.steady.stood_still(now)
    }

    pub fn opens_at(&self) -> Option<Duration> {
        self.steady.opens_at()
    }

    /// Whether all of it has been on the screen.
    pub fn read(&self) -> bool {
        self.steady.read(ALL)
    }

    /// Whether it had stood on the screen long enough when this was `pressed`.
    pub fn counts(&self, pressed: Duration) -> Yes {
        self.steady.keeps(pressed, ALL)
    }
}

/// What the page of one branch knows. The words of the form are in the fields of the UI.
#[derive(Debug, Default)]
pub struct Opener {
    pub repository: Text,
    pub branch: Text,
    /// `None` until the answer.
    pub form: Option<Result<Box<Form>, Trouble>>,
    /// What became of the last one that was sent.
    pub outcome: Option<Opening>,
    /// The confirmation, while it is in the place of the form.
    pub confirm: Option<Confirm>,
    pub draft: bool,
    /// Why there is no confirmation.
    pub problem: Option<&'static str>,
    /// On its way.
    pub sending: bool,
    pub checks: Option<Result<Box<Checks>, Trouble>>,
    asking_ci: bool,
    /// When the CI is read again by itself.
    next: Option<Duration>,
    /// Why the last log did not come.
    pub no_log: Option<Trouble>,
}

impl Opener {
    pub fn new(repository: Text, branch: Text) -> Self {
        Self {
            repository,
            branch,
            ..Self::default()
        }
    }

    fn form_ask(&self) -> PullAsk {
        PullAsk::Form {
            repository: self.repository.clone(),
            branch: self.branch.clone(),
        }
    }

    fn checks_ask(&mut self, pressed: bool) -> PullAsk {
        (self.asking_ci, self.next) = (true, None);
        PullAsk::Checks {
            repository: self.repository.clone(),
            branch: self.branch.clone(),
            pressed,
        }
    }

    /// What is asked when the page opens.
    pub fn opens(&mut self) -> [PullAsk; 2] {
        [self.form_ask(), self.checks_ask(false)]
    }

    /// A new form, after one was used up or could not be read.
    pub fn reload(&mut self) -> PullAsk {
        (self.form, self.outcome, self.confirm, self.problem) = (None, None, None, None);
        self.form_ask()
    }

    /// The form that can be written and sent now.
    pub fn writable(&self) -> Option<&Form> {
        let form = self.form.as_ref()?.as_deref().ok()?;
        let used = matches!(
            self.outcome,
            Some(Opening::Opened { .. } | Opening::Refused(_) | Opening::Unknown { .. })
        );
        (form.open.is_none() && !used && !self.sending).then_some(form)
    }

    /// Goes to the confirmation of these words.
    pub fn review(&mut self, base: &str, title: &str, body: &str) {
        let Some(form) = self.writable() else {
            return;
        };
        let wanted = Wanted {
            form: form.id.clone(),
            base: base.to_owned(),
            title: title.to_owned(),
            body: body.to_owned(),
            draft: self.draft,
        };
        self.confirm = Confirm::new(form, wanted);
        self.problem = self.confirm.is_none().then_some(NOT_SHOWABLE);
    }

    /// A press of the button of the confirmation. It gives what to send, once, if the press
    /// counts.
    pub fn send(&mut self, pressed: Duration) -> (Yes, Option<PullAsk>) {
        let Some(confirm) = &self.confirm else {
            return (Yes::TooEarly, None);
        };
        let counts = confirm.counts(pressed);
        if counts != Yes::Counts {
            return (counts, None);
        }
        let wanted = confirm.wanted.clone();
        (self.confirm, self.outcome, self.sending) = (None, None, true);
        (counts, Some(PullAsk::Open(Box::new(wanted))))
    }

    /// A press on refresh.
    pub fn refresh(&mut self) -> Option<PullAsk> {
        (!self.asking_ci).then(|| self.checks_ask(true))
    }

    /// The read of the CI that is due. **Call it only while the page can be seen.**
    pub fn poll(&mut self, now: Duration) -> Option<PullAsk> {
        let due = self.next.is_some_and(|at| now >= at) && !self.asking_ci;
        due.then(|| self.checks_ask(false))
    }

    /// When [`poll`](Self::poll) has something to do.
    pub fn looks_at(&self) -> Option<Duration> {
        self.next.filter(|_| !self.asking_ci)
    }

    /// The failed job whose log is asked for.
    pub fn log(&mut self, job: u64) -> PullAsk {
        self.no_log = None;
        PullAsk::Log {
            repository: self.repository.clone(),
            branch: self.branch.clone(),
            job,
        }
    }

    fn is_mine(&self, repository: &Text, branch: &Text) -> bool {
        *repository == self.repository && *branch == self.branch
    }

    /// Takes an answer. A log that came is not kept here: it goes into the input.
    pub fn answered(&mut self, ask: &PullAsk, found: PullFound, now: Duration) {
        match (ask, found) {
            (PullAsk::Form { repository, branch }, PullFound::Form(form))
                if self.is_mine(repository, branch) =>
            {
                self.confirm = None;
                // The one that may be out is there: it is shown itself.
                let is_out = form.as_ref().is_ok_and(|form| form.open.is_some());
                let unknown = |said: &mut Opening| matches!(said, Opening::Unknown { .. });
                self.outcome.take_if(|said| is_out && unknown(said));
                self.form = Some(form);
            }
            (
                PullAsk::Checks {
                    repository, branch, ..
                },
                PullFound::Checks(checks),
            ) if self.is_mine(repository, branch) => {
                self.asking_ci = false;
                let again = checks.as_ref().is_ok_and(|checks| checks.goes_on);
                self.next = again.then(|| now + Duration::from_secs(LOOK_AGAIN));
                self.checks = Some(checks);
            }
            (PullAsk::Open(wanted), PullFound::Open(opening)) => {
                let form = self.form.as_ref().and_then(|form| form.as_ref().ok());
                if !self.sending || form.is_none_or(|form| form.id != wanted.form) {
                    return;
                }
                self.sending = false;
                match &opening {
                    Opening::Changed(form) => self.form = Some(Ok(form.clone())),
                    // Its CI, whenever the page is looked at.
                    Opening::Opened { .. } => self.next = Some(Duration::ZERO),
                    _ => {}
                }
                self.outcome = Some(opening);
            }
            (
                PullAsk::Log {
                    repository, branch, ..
                },
                PullFound::Log(Err(why)),
            ) if self.is_mine(repository, branch) => self.no_log = Some(why),
            _ => {}
        }
    }

    /// The link was lost, or the session came anew: what was asked gets no answer.
    pub fn lost(&mut self) {
        if std::mem::take(&mut self.asking_ci) {
            self.next = Some(Duration::ZERO);
        }
        if std::mem::take(&mut self.sending) {
            self.outcome = Some(Opening::Unknown { page: None });
        }
        self.confirm = None;
    }
}

#[cfg(test)]
mod tests {
    use piecrust_core::{Block, Event, MessageEnd, step};

    use super::*;

    fn session(calls: &[(&str, &str, bool)]) -> Session {
        let mut session = Session::default();
        for (at, (name, input, failed)) in calls.iter().enumerate() {
            let call = at.to_string();
            let block = Block::Tool {
                call: call.clone(),
                name: (*name).into(),
                input: (*input).into(),
            };
            let events = [
                Event::MessageStarted,
                Event::MessageFinished {
                    blocks: vec![block],
                    end: MessageEnd::Complete,
                },
                Event::ToolStarted {
                    call: call.clone(),
                    name: (*name).into(),
                    input: (*input).into(),
                },
                Event::ToolFinished {
                    call,
                    output: String::new(),
                    failed: *failed,
                },
            ];
            for event in events {
                step(&mut session, event);
            }
        }
        session
    }

    #[test]
    fn cp33_proposed_text_is_not_the_newest_one_that_the_tool_took() {
        let session = session(&[
            (PROPOSE, r#"{"title":"old","body":"a"}"#, false),
            (
                PROPOSE,
                r#"{"title":" new\u202e\nline ","body":"b\u200b"}"#,
                false,
            ),
            (PROPOSE, r#"{"title":"failed","body":"c"}"#, true),
            (
                "mcp__x__propose_pull_request",
                r#"{"title":"other","body":"d"}"#,
                false,
            ),
        ]);
        let found = written(&session).unwrap();
        assert_eq!(found.title.as_str(), "new\u{fffd} line");
        assert_eq!(found.body.as_str(), "b\u{fffd}");
    }

    fn form(repository: &Text, branch: &Text) -> Form {
        Form {
            id: "1".into(),
            repository: repository.clone(),
            branch: branch.clone(),
            base: Text::new("main"),
            public: false,
            commit: Text::new("abc"),
            pushed: None,
            open: None,
        }
    }

    #[test]
    fn cp33_words_that_are_sent_differ_from_what_was_shown() {
        let mut page = Opener::new(Text::new("o/r"), Text::new("b"));
        let [ask, _] = page.opens();
        let answer = PullFound::Form(Ok(Box::new(form(&page.repository, &page.branch))));
        page.answered(&ask, answer, Duration::ZERO);
        // A character that a screen would change.
        for (base, title, body) in [
            ("main", "t", "a\u{200b}b"),
            ("main", "t\nu", "b"),
            ("ma\u{202e}in", "t", "b"),
        ] {
            page.review(base, title, body);
            assert!(page.confirm.is_none() && page.problem == Some(NOT_SHOWABLE));
        }
        page.review("main", "t", "body  \n## x");
        let confirm = page.confirm.as_mut().unwrap();
        // Read to the end, and held.
        confirm.look();
        confirm.seen(0..5, [10, 80]);
        confirm.on_screen(Duration::ZERO);
        let hold = HOLD;
        assert_eq!(page.send(hold * 5).0, Yes::Unread);
        let confirm = page.confirm.as_mut().unwrap();
        confirm.seen(5..10, [10, 80]);
        confirm.on_screen(hold);
        assert_eq!(page.send(hold / 2).0, Yes::TooEarly);
        let (_, sent) = page.send(hold);
        let Some(PullAsk::Open(wanted)) = sent else {
            panic!("nothing sent");
        };
        assert_eq!(
            (wanted.title.as_str(), wanted.body.as_str()),
            ("t", "body  \n## x")
        );
        // Once.
        assert_eq!(page.send(hold * 5).1, None);
    }

    #[test]
    fn cp33_press_from_before_the_log_sends_it() {
        let mut log = Unread::default();
        assert!(!log.holds(Duration::ZERO));
        log.came();
        assert!(log.holds(HOLD * 9), "not seen yet");
        log.look(Some(HOLD), false);
        assert!(log.holds(HOLD * 2 - Duration::from_millis(1)));
        // Something lay over it.
        log.look(None, false);
        log.look(Some(HOLD * 3), false);
        assert!(log.holds(HOLD * 3) && log.waits());
        assert!(!log.holds(HOLD * 4) && !log.waits());
        // The user took all of it out.
        log.came();
        log.look(Some(HOLD * 5), true);
        assert!(!log.holds(HOLD * 5));
    }

    #[test]
    fn cp33_ci_is_read_again_by_itself_when_it_has_ended() {
        let mut page = Opener::new(Text::new("o/r"), Text::new("b"));
        let [_, ask] = page.opens();
        let checks = |goes_on| {
            PullFound::Checks(Ok(Box::new(Checks {
                commit: Text::new("abc"),
                pushed: None,
                open: Ok(None),
                actions: Err(Trouble {
                    why: Text::new("x"),
                    token_page: None,
                    pull_page: None,
                    until: None,
                }),
                statuses: Ok(Statuses {
                    line: Text::new("x"),
                    all: Vec::new(),
                }),
                at: 0,
                paused: None,
                goes_on,
            })))
        };
        page.answered(&ask, checks(true), Duration::ZERO);
        let again = Duration::from_secs(LOOK_AGAIN);
        assert_eq!(page.poll(again / 2), None);
        let ask = page.poll(again).unwrap();
        // One at a time.
        assert_eq!(page.poll(again * 3), None);
        page.answered(&ask, checks(false), again);
        assert_eq!(page.poll(again * 100), None);
    }
}
