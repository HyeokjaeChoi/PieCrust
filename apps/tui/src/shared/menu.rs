//! What a slash command and a key open or do, and what an overlay is.

use std::collections::BTreeSet;
use std::time::Instant;

use crossterm::event::KeyEvent;
use piecrust_client::beside::Beside;
use piecrust_client::browser::Browser;
use piecrust_client::{Ask, Check, Command, Found, Servers, SessionEntry, Settings, slash};
use piecrust_core::{Session, Source};
use ratatui::Frame;
use ratatui::layout::Rect;

use super::consent::Consent;
use super::keys::Key;
use super::team::Team;
use super::{Place, Reply};

/// One line of the only table of them, `MENU` of the app.
pub(crate) struct Entry {
    /// The slash command, in Korean and in English.
    pub(crate) names: [&'static str; 2],
    /// Does the same from the conversation, and closes the overlay again.
    pub(crate) key: Option<Key>,
    /// For the help.
    pub(crate) about: &'static str,
    pub(crate) does: Does,
}

impl slash::Own for Entry {
    fn names(&self) -> [&'static str; 2] {
        self.names
    }

    fn takes_words(&self) -> bool {
        matches!(self.does, Does::Begin(_))
    }
}

pub(crate) enum Does {
    /// Puts this into the input, for the user to finish.
    Write(&'static str),
    Open(fn() -> Box<dyn Overlay>),
    /// The same, with the words that the user has written behind the command. Empty if none.
    Begin(fn(&str) -> Box<dyn Overlay>),
    Go(Place),
    Send(fn() -> Command),
}

/// What the page of the settings shows.
pub(crate) struct Shown {
    pub(crate) settings: Settings,
    /// The slash commands that may have another key, each with the one it has, empty if none.
    pub(crate) keys: Vec<(&'static Entry, &'static str)>,
    /// Why the last change was not made.
    pub(crate) problem: Option<String>,
}

/// A page over the conversation. It is made anew each time that it opens. The app draws its
/// header and its hints, and Esc or its own key closes it unless it used that key itself. An
/// approval covers it.
pub(crate) trait Overlay {
    fn title(&self) -> &'static str;

    /// What it shows from beside the conversation. It is asked for when the overlay opens and
    /// whenever a run is over.
    fn ask(&self) -> Option<Ask> {
        None
    }

    /// All of it, for a page that shows more than one thing.
    fn asks(&self) -> Vec<Ask> {
        self.ask().into_iter().collect()
    }

    /// Whether it is kept for the next time that it opens, with what the user has done in it.
    fn stays(&self) -> bool {
        false
    }

    fn paste(&mut self, _pasted: &str) -> Reply {
        Reply::Nothing
    }

    /// The settings as they are now, when it opens and after each [`Reply::Change`].
    fn configure(&mut self, _shown: Shown) {}

    /// Whether it shows what [`diagnosed`](Self::diagnosed) brings. The app asks for it then.
    fn diagnoses(&self) -> bool {
        false
    }

    fn diagnosed(&mut self, _checks: Vec<Check>) {}

    /// An answer to [`asks`](Self::asks), or to what it had sent after a key.
    fn arrived(&mut self, _found: Found) {}

    /// [`arrived`](Self::arrived), for a page that needs the question. Returns whether the page
    /// changed, so that an answer without news draws no frame.
    fn answered(&mut self, _ask: &Ask, found: Found) -> bool {
        self.arrived(found);
        true
    }

    /// What it has to ask after a key, an answer or a frame. The app takes it then.
    fn wants(&mut self) -> Vec<Ask> {
        Vec::new()
    }

    /// The session came anew, or the link to it was lost: what was asked before gets no answer.
    fn anew(&mut self) {}

    /// Whether every key is for it, also those that mean the same everywhere else.
    fn takes_all(&self) -> bool {
        false
    }

    /// The proposals of notes that the user has put away in this session, when it opens.
    fn given(&mut self, _put_away: &BTreeSet<String>) {}

    /// Whether it names sessions, so that the list is asked for when it opens.
    fn lists(&self) -> bool {
        false
    }

    /// The list that was asked for.
    fn listed(&mut self, _sessions: &[SessionEntry]) {}

    /// The time, before each key and frame. For a page where a key counts only after a while, as
    /// the next ones are. Returns whether it has to be drawn again.
    fn tick(&mut self, _now: Instant) -> bool {
        false
    }

    /// When a key begins to count. It wants a turn then.
    fn opens_at(&self) -> Option<Instant> {
        None
    }

    /// Its last frame has reached the terminal. Returns whether it has to be drawn again.
    fn written(&mut self) -> bool {
        false
    }

    /// When the key that comes next was pressed.
    fn pressed(&mut self, _at: Instant) {}

    /// The card of an approval lies over it.
    fn covered(&mut self) {}

    /// For a page where a key turns something on, costs money or loses something. The app keeps
    /// it up to date.
    fn consent(&mut self) -> Option<&mut Consent> {
        None
    }

    /// The servers of the session: when it opens, and whenever they may have changed.
    fn servers(&mut self, _servers: &Servers) {}

    /// The proposal of parts and what became of it: when it opens, and whenever that changed.
    fn team(&mut self, _team: &Team) {}

    /// The browser of the panel: when it opens, and whenever it has changed.
    fn browser(&mut self, _browser: &Browser) {}
    /// The side questions: when it opens, and whenever they may have changed.
    fn beside(&mut self, _beside: &Beside) {}

    /// Where all of what is on the screen comes from. `None` while it shows nothing of the
    /// session, and if its sections say it themselves.
    fn source(&self) -> Option<Source>;

    /// Beside the title.
    fn about(&self) -> String {
        String::new()
    }

    /// Whether it changes with each second, as the run time of what goes on does.
    fn moves(&self) -> bool {
        false
    }

    fn hints(&self) -> Vec<Key>;

    fn key(&mut self, key: &KeyEvent) -> Reply;

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session);
}
