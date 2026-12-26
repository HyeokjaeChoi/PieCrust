//! An approval covers the whole window, the title bar and the list of sessions too: what comes
//! out of the sandbox can draw in the conversation only, so it cannot imitate the card.
//!
//! "거부" has the keyboard, no shortcut gives a yes, and none is taken before the question has
//! been on the screen for a while and to its end. `piecrust_client::Asking` keeps those rules.

mod ui;

use std::time::Duration;

use piecrust_client::approval::{Answer, Event};
use piecrust_client::{Asking, Command, Yes};
pub(crate) use ui::{band, scroll, view};

use crate::shared::Port;
use crate::shared::kit::{LiveRegion, Tx};
use crate::shared::sight::{Sight, pressed_at};

pub(crate) struct Approval {
    asking: Asking,
    /// The card is there, and not only the row that says so.
    open: bool,
    /// The window has the keyboard of the system.
    active: bool,
    sight: Sight,
    /// The last line of the question is in sight.
    end: bool,
    now: f64,
    /// Why the last answer is not on its way.
    note: Option<&'static str>,
    /// The title of the window does not say yet whether somebody waits.
    news: Option<bool>,
}

impl Default for Approval {
    fn default() -> Self {
        Self {
            asking: Asking::default(),
            open: false,
            // A window hears only of changes, and it begins in front.
            active: true,
            sight: Sight::default(),
            end: false,
            now: 0.0,
            note: None,
            news: None,
        }
    }
}

impl Approval {
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn waits(&self) -> bool {
        self.asking.question().is_some()
    }

    /// Returns whether another question is there now, or none.
    pub(crate) fn take(&mut self, event: Event) -> bool {
        let other = self.asking.take(event);
        if other {
            (self.end, self.note) = (false, None);
            self.open &= self.waits();
            self.news = Some(self.waits());
        }
        if self.asking.opens_at().is_none() {
            self.sight.lose();
        }
        other
    }

    /// Forgets the question, and says whether there was one.
    pub(crate) fn forget(&mut self) -> bool {
        let waited = self.waits();
        *self = Self {
            active: self.active,
            now: self.now,
            news: waited.then_some(false).or(self.news),
            ..Self::default()
        };
        waited
    }

    /// While another session is being opened no key or press can mean this question.
    pub(crate) fn leave(&mut self, away: bool) {
        if self.asking.leave(away) {
            self.open = false;
            self.sight.lose();
            self.news = Some(self.waits());
        }
    }

    pub(crate) fn show(&mut self) {
        self.open = self.waits();
        (self.end, self.note) = (false, None);
    }

    pub(crate) fn put_down(&mut self) {
        self.open = false;
        self.starts_anew();
    }

    fn starts_anew(&mut self) {
        self.asking.put_down();
        self.sight.lose();
    }

    /// Whoever comes back to the window has not looked at the question until now.
    pub(crate) fn window_is_active(&mut self, active: bool) {
        self.active = active;
        self.starts_anew();
    }

    pub(crate) fn take_news(&mut self) -> Option<bool> {
        self.news.take()
    }

    /// Call it with every turn of the window. Returns whether the card changed.
    pub(crate) fn tick<S: 'static>(&mut self, now: f64, port: Port<S, Self>, tx: &mut Tx) -> bool {
        let before = self.yes();
        self.now = now;
        if !(self.waits() && self.open && self.active) {
            return false;
        }
        let stood = self.asking.stood_still(self.clock());
        if stood {
            self.sight.lose();
        }
        let of = port.get_mut;
        if self.sight.turn(now, tx, move |state| &mut of(state).sight) {
            self.asking.on_screen(self.clock(), self.end);
        }
        if let Some(at) = self.asking.opens_at().map(|at| at.as_secs_f64())
            && at > now
        {
            tx.wake_at(at);
        }
        let yes = self.yes();
        if yes == Yes::Counts && before != yes {
            tx.announce("이제 승인할 수 있습니다", LiveRegion::Polite);
        }
        stood || yes != before
    }

    fn clock(&self) -> Duration {
        Duration::try_from_secs_f64(self.now).unwrap_or_default()
    }

    fn yes(&self) -> Yes {
        self.asking.yes(self.clock())
    }

    /// The command for this answer, if it counted when it was pressed.
    pub(crate) fn answer(&self, answer: Answer, tx: &Tx) -> Option<Command> {
        self.asking.answer(answer, pressed_at(tx))
    }

    pub(crate) fn sent(&mut self, sent: Result<(), &'static str>) {
        self.note = sent.err();
        if sent.is_ok() {
            self.asking.sent();
        }
    }
}
