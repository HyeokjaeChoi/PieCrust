//! When a press means what is on the screen: only after the user has had it in sight for a while.
//! Everything that waits for the user's yes is decided here, in both UIs.

use std::time::Duration;

/// How late a UI may be at the time that a yes begins to count. If it is later it stood still. What
/// was pressed meanwhile may come in only now, and nothing says when it was pressed.
const LATE: Duration = Duration::from_millis(250);

/// Every time is that of the UI's own clock.
#[derive(Debug, Default)]
pub(crate) struct Standing {
    /// Since when it is on the screen.
    since: Option<Duration>,
    /// The last turn of the UI.
    turned: Duration,
}

impl Standing {
    /// A frame with it has reached the screen.
    pub(crate) fn on_screen(&mut self, now: Duration) {
        self.since.get_or_insert(now);
    }

    /// It is not on the screen any more, or another way than it was.
    pub(crate) fn gone(&mut self) {
        self.since = None;
    }

    pub(crate) fn opens_at(&self, hold: Duration) -> Option<Duration> {
        Some(self.since? + hold)
    }

    /// Whether what was `pressed` then was meant for it. Never ask with the time at which the UI
    /// comes to it.
    pub(crate) fn is_meant(&self, pressed: Duration, hold: Duration) -> bool {
        self.opens_at(hold).is_some_and(|at| pressed >= at)
    }

    /// Call it with every turn of the UI, before what was pressed, and see to a turn at
    /// [`opens_at`](Self::opens_at). Returns whether the UI has stood still over that time. Then
    /// the time begins anew with the next frame that reaches the screen.
    pub(crate) fn stood_still(&mut self, now: Duration, hold: Duration) -> bool {
        let before = std::mem::replace(&mut self.turned, now);
        let opened = self.opens_at(hold).filter(|at| before < *at);
        let stood = opened.is_some_and(|at| now > at + LATE);
        if stood {
            self.gone();
        }
        stood
    }
}
