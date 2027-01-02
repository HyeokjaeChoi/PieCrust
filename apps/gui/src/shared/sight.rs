//! Whether something that waits for the user's yes has reached the screen, and when a press came.
//! `piecrust_client` says from both what the press means.

use std::time::Duration;

use piecrust_client::Standing;

use super::kit::{PresentedOutcome, Tx};

/// Seconds until a window that could not show a frame is asked again.
const AGAIN: f64 = 1.0;

/// The way of the first frame that has it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Frame {
    /// None is on its way. The next is asked for from this time on.
    None(f64),
    Drawn,
    OnScreen,
}

#[derive(Debug)]
pub(crate) struct Sight {
    frame: Frame,
    /// How often it was lost: a frame from before says nothing about what came after it.
    lost: u64,
}

impl Default for Sight {
    fn default() -> Self {
        Self {
            frame: Frame::None(0.0),
            lost: 0,
        }
    }
}

impl Sight {
    /// It is not there any more, or another way than it was.
    pub(crate) fn lose(&mut self) {
        (self.frame, self.lost) = (Frame::None(0.0), self.lost + 1);
    }

    /// Call it with every turn of the window at which it is to be seen. `of` finds it again.
    /// Returns whether it is on the screen. The time counts from this turn, so it can only be
    /// longer than it has to be.
    pub(crate) fn turn<S: 'static>(
        &mut self,
        now: f64,
        tx: &mut Tx,
        of: impl Fn(&mut S) -> Option<&mut Self> + 'static,
    ) -> bool {
        match self.frame {
            Frame::None(from) if now < from => tx.wake_at(from),
            Frame::None(_) => {
                self.frame = Frame::Drawn;
                let lost = self.lost;
                tx.after_presented(move |state: &mut S, outcome, _| {
                    let Some(sight) = of(state) else {
                        return;
                    };
                    if sight.frame == Frame::Drawn && sight.lost == lost {
                        sight.frame = match outcome {
                            PresentedOutcome::Presented(_) => Frame::OnScreen,
                            _ => Frame::None(now + AGAIN),
                        };
                    }
                });
            }
            Frame::Drawn | Frame::OnScreen => {}
        }
        self.frame == Frame::OnScreen
    }
}

/// When the user pressed what a handler has now, on the clock of the window. If the window stood
/// still that was long before this turn. Without a time, as for a press by a screen reader and in
/// a window without a display, it is this turn.
pub(crate) fn pressed_at(tx: &Tx) -> Duration {
    let waited = tx.input_time().map(|at| at.elapsed());
    let now = Duration::try_from_secs_f64(tx.clock()).unwrap_or_default();
    now.saturating_sub(waited.unwrap_or_default())
}

/// A question that a press answers: dialogs and whatever else asks. The press counts only if it was
/// given after the question had been on the screen for as long as a double click takes. A new
/// question needs a new one of these.
#[derive(Debug, Default)]
pub(crate) struct Held {
    sight: Sight,
    standing: Standing,
}

impl Held {
    /// Call it with every turn of the window at which the question is to be seen. `of` finds it
    /// again.
    pub(crate) fn turn<S: 'static>(
        &mut self,
        tx: &mut Tx,
        of: impl Fn(&mut S) -> Option<&mut Self> + 'static,
    ) {
        self.turn_for(hold(tx), tx, of);
    }

    /// [`turn`](Self::turn) for what has to be there for as long as `hold`. Then ask with
    /// [`meant_for`](Self::meant_for) the same time.
    pub(crate) fn turn_for<S: 'static>(
        &mut self,
        hold: Duration,
        tx: &mut Tx,
        of: impl Fn(&mut S) -> Option<&mut Self> + 'static,
    ) {
        let now = tx.clock();
        let time = Duration::try_from_secs_f64(now).unwrap_or_default();
        if self.standing.stood_still(time, hold) {
            self.sight.lose();
        }
        if (self.sight).turn(now, tx, move |state| of(state).map(|held| &mut held.sight)) {
            self.standing.on_screen(time);
        }
        if let Some(at) = self.standing.opens_at(hold).filter(|at| *at > time) {
            tx.wake_at(at.as_secs_f64());
        }
    }

    /// Whether the press that a handler has now answers it.
    pub(crate) fn meant(&self, tx: &Tx) -> bool {
        self.meant_for(hold(tx), pressed_at(tx))
    }

    pub(crate) fn meant_for(&self, hold: Duration, pressed: Duration) -> bool {
        self.standing.is_meant(pressed, hold)
    }

    /// It is out of sight for now.
    pub(crate) fn lose(&mut self) {
        self.sight.lose();
        self.standing.gone();
    }
}

/// How long the app leaves a press alone after something came or moved by itself.
pub(crate) fn hold(tx: &Tx) -> Duration {
    Duration::try_from_secs_f64(tx.double_click_interval()).unwrap_or_default()
}
