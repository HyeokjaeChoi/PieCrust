//! What every page may use.

pub(crate) mod kit;
pub(crate) mod panel;
pub(crate) mod sight;

use kit::Tx;
use piecrust_client::approval::Answer;
use piecrust_client::browser::ToBrowser;
use piecrust_client::{Ask, Command, SessionId, SignInCard, State, StatusPart, Theme, slash};
use piecrust_core::cost::Switch;
use piecrust_core::makers::Maker;
use piecrust_core::{FilePath, ItemId, Text};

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
    /// What it stands under in the menu of all.
    pub(crate) group: &'static str,
    /// What the menu shows, and the name for [`Request::Run`].
    pub(crate) names: [&'static str; 2],
    /// Does the same.
    pub(crate) key: Option<String>,
}

impl slash::Own for Own {
    fn names(&self) -> [&'static str; 2] {
        self.names
    }

    fn takes_words(&self) -> bool {
        matches!(self.names[1], "goal" | "btw")
    }
}

/// What a page wants from the app.
pub(crate) enum Request {
    /// The keyboard moved by itself to something that a press would do.
    Moved,
    Send(Command),
    /// An earlier message of the user again, as it was. What is written now stays.
    Resend(String),
    /// One of its own commands, by its English name. It is written in the input.
    Run(&'static str),
    /// The same, but the input has something else.
    Open(&'static str),
    /// One of its own commands with the words that follow its name in the input.
    With(&'static str, String),
    /// Stop the run, if one goes on.
    Stop,
    /// End one job inside, by its number.
    StopJob(u32),
    /// The same for an explorer.
    StopExplorer(u32),
    /// Another session in the same folder.
    New,
    /// Ask whether a new session begins before this message of the user.
    Branch(ItemId),
    /// Open the place where putting files back is undone.
    Undo,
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
    /// For the browser of the session process. What goes to its page is dropped while an approval
    /// card is open.
    Browser(ToBrowser),
    /// Something of a page into the message that is being written: words behind what is there, a
    /// picture under this name into its tray. The keyboard stays, and the user sends it or not.
    TakeIn {
        words: Option<String>,
        picture: Option<(&'static str, Vec<u8>)>,
    },
    /// A page of the repository on GitHub that the engine made, or a constant. It opens at once.
    Visit(String),
    /// The page of the pull request of this repository and branch, in the panel of the branches.
    Pull(Text, Text),
    /// Back to the page of the branches.
    ClosePull,
    /// Back to the tree that the open file is in the place of.
    CloseFile,
    /// The user wants the server on this port of the sandbox in their own browser.
    Browse(u16),
    /// The user wants to see where they sign in at an MCP server.
    SignIn(Box<SignInCard>),
    /// What the user reads of a maker whose key is not there.
    Key(&'static Maker),
    /// The switch of the web search was pressed, as it stood then. Off is sent, on is asked first.
    Search(Box<Switch>),
    /// The switch of the images was pressed while it was on, or not. Off is sent, on is asked first.
    Images(bool),
    /// Opens this file of the workspace in the panel of the files.
    Show(FilePath),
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
    Change(Change),
    /// Looks at the machine, and shows what it finds.
    Diagnose,
    /// Ask for a folder that may be a plugin, and read it.
    PickPlugin,
    /// Ask whether the plugin of this name goes.
    RemovePlugin(Text),
}

/// What the card of the settings asks for.
#[derive(Clone)]
pub(crate) enum Change {
    Theme(Theme),
    Notify(bool),
    /// Whether the input takes the keys of vim.
    Vim(bool),
    /// Whether the status line shows this part.
    Status(StatusPart, bool),
    /// The next shortcut is for this action, or for none.
    Capture(Option<&'static str>),
    /// The page of the settings with the shortcuts, or the one with all else.
    Shortcuts(bool),
    /// Another shortcut for this action, or its own again.
    Key(&'static str, Option<String>),
}
