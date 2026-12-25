//! What every page may use.

pub(crate) mod kit;
pub(crate) mod panel;

use kit::Tx;
use piecrust_client::approval::Answer;
use piecrust_client::{Ask, Command, SessionId, State, slash};
use piecrust_core::ItemId;

/// What a page needs to know of the link to the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seat {
    pub(crate) state: State,
    /// A session was asked for and is not there yet.
    pub(crate) opening: bool,
    /// This window had a session.
    pub(crate) known: bool,
}

impl Default for Seat {
    fn default() -> Self {
        Self {
            state: State::Opening,
            opening: true,
            known: false,
        }
    }
}

/// How a page reaches its part of the app's state, and the app around it. A page cannot name the
/// app, which is a layer above it.
pub(crate) struct Port<S: 'static, P: 'static> {
    pub(crate) get: fn(&S) -> &P,
    pub(crate) get_mut: fn(&mut S) -> &mut P,
    pub(crate) ask: fn(&mut S, Request, &mut Tx),
}

impl<S, P> Clone for Port<S, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S, P> Copy for Port<S, P> {}

/// What the window does itself when it is written behind a `/`.
pub(crate) struct Own {
    /// What the menu shows, and the name for [`Request::Run`].
    pub(crate) names: [&'static str; 2],
    /// Does the same.
    pub(crate) key: Option<String>,
}

impl slash::Own for Own {
    fn names(&self) -> [&'static str; 2] {
        self.names
    }
}

/// What a page wants from the app.
pub(crate) enum Request {
    Send(Command),
    /// One of its own commands, by its English name.
    Run(&'static str),
    /// Stop the run, if one goes on.
    Stop,
    /// End one job inside, by its number.
    StopJob(u32),
    /// Another session in the same folder.
    New,
    /// Ask whether a new session begins before this message of the user.
    Branch(ItemId),
    /// The session of the window again, after its link or itself has ended.
    Again,
    /// Ask whether to end the process of another build.
    Restart,
    /// The list of sessions again.
    List,
    /// Ask for a name for this session.
    Name(SessionId),
    /// Ask where the conversation of this session goes.
    Export(SessionId),
    /// Show the address, and open it only if the user says so.
    OpenLink(String),
    /// Something for the panel that asks. If nobody can be asked, the panel hears why.
    Look(Ask),
    /// Puts the words for a file into the message that is being written, and goes there.
    Mention(String),
    /// This into the input, behind what is there. The user sends it or not.
    Write(&'static str),
    /// Plan mode off, and this prompt to the model.
    Proceed(&'static str),
    /// Plan mode off, and this into the input for the user to change.
    Edit(String),
    /// This into the input, behind what is there, and go there.
    Compose(String),
    /// Back to the conversation.
    Leave,
    /// Answer the question on the screen.
    Answer(Answer),
    RefuseAndStop,
    /// Leave the question unanswered for now.
    PutDown,
}
