//! What the sandbox may send to a company that the user has turned on for one session: how the
//! words have to look, one at a time, only so many, and each one in a list that no sandbox reaches.
//!
//! [`search`](crate::search) and [`images`](crate::images) say what leaves, and how often.

use std::fmt;
use std::time::Duration;

use unicode_normalization::UnicodeNormalization;

use crate::cost::{Hold, Ledger, NotSent};
use crate::host_command::is_line;
use crate::makers::Maker;

const MINUTE: Duration = Duration::from_secs(60);

/// Why nothing leaves, whatever it was to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Empty,
    TooLong,
    /// The words would not look on a screen as they are, or are more than one line.
    Unshowable,
    /// The user has not turned it on.
    Off,
    /// What left before cannot be read, so the user could not see all of it.
    Lost,
    /// The session only plans.
    Plans,
    /// Another one runs.
    Busy,
    TooFast,
    TooMany,
}

/// Something that left, or was to, as the user sees it in the list.
pub trait Listed: Clone + fmt::Debug + Send + Sync + 'static {
    /// Who can get it.
    type By: fmt::Debug + PartialEq + Sync + 'static;
    /// What the sandbox has chosen.
    type Words: Sync;
    type Refusal: From<Stop> + fmt::Display;
    const EACH_MINUTE: usize;
    const EACH_SESSION: usize;

    /// Before it leaves. `at` is since 1970.
    fn new(words: &Self::Words, by: &'static Self::By, at: Duration) -> Self;
    fn at(&self) -> Duration;
    /// Whether it has left, `None` if nobody knows: no answer has come, or this process ended
    /// before it could write down what became of it.
    fn left(&mut self) -> &mut Option<bool>;
    /// Holds the most that one can cost, as far as that is known.
    fn hold(by: &Self::By, ledger: &mut Ledger) -> Result<Hold, NotSent>;
    /// The maker, the target and the whole body of the request.
    fn request(words: &Self::Words, by: &Self::By) -> (&'static Maker, &'static str, Vec<u8>);
}

/// The switch of one session, and what has left because of it.
#[derive(Debug)]
pub struct Switched<E: Listed> {
    on: Option<&'static E::By>,
    /// Who gets the one that runs.
    runs: Option<&'static E::By>,
    lost: bool,
    pub(crate) plans: bool,
    /// The one that was listed last has not begun to leave.
    waits: bool,
    listed: Vec<E>,
}

impl<E: Listed> Switched<E> {
    /// Goes on with the list that was kept, `None` if it cannot be read. It is off, whatever it was
    /// in another process.
    pub fn new(listed: Option<Vec<E>>) -> Self {
        Self {
            on: None,
            runs: None,
            lost: listed.is_none(),
            plans: false,
            waits: false,
            listed: listed.unwrap_or_default(),
        }
    }

    /// Only the user does this, and has read who gets the words. `None` turns it off.
    pub fn switch(&mut self, by: Option<&'static E::By>) {
        self.on = by;
    }

    /// Who gets the words, while it is on.
    pub fn on(&self) -> Option<&'static E::By> {
        self.on
    }

    /// What left before cannot be read, so nothing can leave.
    pub fn is_lost(&self) -> bool {
        self.lost
    }

    /// The oldest one first.
    pub fn listed(&self) -> &[E] {
        &self.listed
    }

    pub(crate) fn last(&mut self) -> Option<&mut E> {
        self.listed.last_mut()
    }

    /// Who gets it if one more may leave now. Then no other may before [`end`](Self::end). `now` is
    /// since 1970. If the clock goes back, the last minute lasts longer.
    pub fn begin(&mut self, now: Duration) -> Result<&'static E::By, E::Refusal> {
        let recent = |one: &&E| now.saturating_sub(one.at()) < MINUTE;
        let by = self.on.ok_or(Stop::Off)?;
        let stop = if self.lost {
            Stop::Lost
        } else if self.runs.is_some() {
            Stop::Busy
        } else if self.listed.len() >= E::EACH_SESSION {
            Stop::TooMany
        } else if self.listed.iter().filter(recent).count() >= E::EACH_MINUTE {
            Stop::TooFast
        } else if self.plans {
            Stop::Plans
        } else {
            self.runs = Some(by);
            return Ok(by);
        };
        Err(stop.into())
    }

    /// Before the one that has begun leaves. Only what is listed is counted.
    pub fn list(&mut self, words: &E::Words, now: Duration) {
        if let Some(by) = self.runs {
            self.waits = true;
            self.listed.push(E::new(words, by, now));
        }
    }

    /// PieCrust does not send the one that was listed last after all.
    pub fn withdraw(&mut self) {
        self.waits = false;
        self.listed.pop();
    }

    /// The one that was listed last begins to leave, if it still may: the user may have turned it
    /// off meanwhile, or on again for another company.
    pub fn send(&mut self) -> Result<(), E::Refusal> {
        if self.on.is_none() || self.on != self.runs {
            return Err(Stop::Off.into());
        }
        if self.plans {
            return Err(Stop::Plans.into());
        }
        self.waits = false;
        Ok(())
    }

    /// The one that began is over, wherever it was. One that the agent gave up before it left stays
    /// in the list and is counted.
    pub fn end(&mut self) {
        self.runs = None;
        if std::mem::take(&mut self.waits)
            && let Some(last) = self.last()
        {
            *last.left() = Some(false);
        }
    }
}

/// The words exactly as they leave, at most so many characters.
///
/// What is counted, listed and sent is the same text: some characters are more than one in this
/// form, and many that look like one are more in another.
pub(crate) fn line(words: &str, most: usize) -> Result<String, Stop> {
    let words: String = words.nfc().collect();
    // A screen may draw several spaces as one, and then nobody sees what their number says. No
    // other space is let through below.
    let words = words.trim().split(' ').filter(|word| !word.is_empty());
    let words = words.collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        return Err(Stop::Empty);
    }
    if words.chars().count() > most {
        return Err(Stop::TooLong);
    }
    if !is_line(&words) {
        return Err(Stop::Unshowable);
    }
    Ok(words)
}
