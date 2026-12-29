//! Whether something that waits for the user's yes has reached the screen, and when a press came.
//! `piecrust_client` says from both what the press means.

use std::time::Duration;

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
        of: impl Fn(&mut S) -> &mut Self + 'static,
    ) -> bool {
        match self.frame {
            Frame::None(from) if now < from => tx.wake_at(from),
            Frame::None(_) => {
                self.frame = Frame::Drawn;
                let lost = self.lost;
                tx.after_presented(move |state: &mut S, outcome, _| {
                    let sight = of(state);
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
