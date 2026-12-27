//! Whether a key agrees to what a page asks: only if it was pressed after all of that had been on
//! the screen for a while. It is the rule of the approvals, for whatever else turns something on,
//! costs money or loses something.

use std::time::{Duration, Instant};

use piecrust_client::memory::HOLD;
use piecrust_client::{Standing, Yes};

/// The app tells it the time, the key and the frame while its page is on the screen.
#[derive(Default)]
pub(crate) struct Consent {
    standing: Standing,
    /// Whether the last frame shows all that the key agrees to. Nothing before the first one.
    whole: Option<bool>,
    /// The first time that the app told, and how long after it the last one was.
    born: Option<Instant>,
    now: Duration,
    /// When the key was pressed that comes next.
    pressed: Duration,
}

impl Consent {
    fn since_born(&mut self, at: Instant) -> Duration {
        at.saturating_duration_since(*self.born.get_or_insert(at))
    }

    /// Call it with every frame that it is on.
    pub(crate) fn drawn(&mut self, whole: bool) {
        if !whole {
            self.standing.gone();
        }
        self.whole = Some(whole);
    }

    /// It is not on the screen, or something else is in its place: the time begins anew.
    pub(crate) fn gone(&mut self) {
        self.standing.gone();
        self.whole = None;
    }

    /// What the last key that was pressed says.
    pub(crate) fn given(&self) -> Yes {
        match self.whole {
            Some(false) => Yes::Unread,
            Some(true) if self.standing.is_meant(self.pressed, HOLD) => Yes::Counts,
            _ => Yes::TooEarly,
        }
    }

    /// Whether a key would count that is pressed now. Until then its hint is quiet.
    pub(crate) fn counts(&self) -> bool {
        self.whole == Some(true) && self.standing.is_meant(self.now, HOLD)
    }

    /// Returns whether it has to be drawn again.
    pub(crate) fn tick(&mut self, now: Instant) -> bool {
        let before = self.counts();
        self.now = self.since_born(now);
        let stood = self.standing.stood_still(self.now, HOLD);
        stood || self.counts() != before
    }

    /// When a key begins to count. The app has to have a turn then.
    pub(crate) fn opens_at(&self) -> Option<Instant> {
        let at = self.standing.opens_at(HOLD).filter(|at| *at > self.now)?;
        Some(self.born? + at)
    }

    /// Whether the app has told it a time yet.
    pub(crate) fn born(&self) -> bool {
        self.born.is_some()
    }

    /// The last frame has reached the terminal.
    pub(crate) fn written(&mut self) {
        if self.whole == Some(true) && self.born.is_some() {
            self.standing.on_screen(self.now);
        }
    }

    pub(crate) fn pressed(&mut self, at: Instant) {
        self.pressed = self.since_born(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_208_written_before_tick_does_not_anchor_consent() {
        let mut consent = Consent::default();
        consent.drawn(true);
        consent.written();
        let t0 = Instant::now();
        consent.tick(t0);
        consent.pressed(t0 + HOLD);
        assert_ne!(consent.given(), Yes::Counts);
        consent.written();
        consent.tick(t0 + HOLD / 2);
        consent.pressed(t0 + HOLD / 2);
        assert_ne!(consent.given(), Yes::Counts);
        consent.tick(t0 + HOLD);
        consent.pressed(t0 + HOLD);
        assert_eq!(consent.given(), Yes::Counts);
    }
}
