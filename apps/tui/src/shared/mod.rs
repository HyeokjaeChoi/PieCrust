//! What every page uses. Knows no page.

pub(crate) mod aim;
pub(crate) mod consent;
pub(crate) mod draft;
pub(crate) mod key_page;
pub(crate) mod keys;
pub(crate) mod menu;
pub(crate) mod scroll;
pub(crate) mod team;
pub(crate) mod text;
pub(crate) mod theme;

use menu::Entry;
use piecrust_client::branching::Prompt;
use piecrust_client::points::Restore;
use piecrust_client::{Command, StatusPart, Theme};
use piecrust_core::Text;
use piecrust_core::status::Order;

/// Where only the app can go.
#[derive(Clone, Copy)]
pub(crate) enum Place {
    Sessions,
    /// A new session in the folder of this one.
    New,
    /// The same, with a folder of its own.
    Apart,
    /// The command that merges the branch of this one, for the clipboard.
    Merge,
    /// The question whether to end the session.
    End,
    /// Looking for words in the conversation.
    Find,
    /// Plan mode on, or off again.
    Plan,
    /// The page of the diagnosis.
    Doctor,
    /// The page of the costs.
    Cost,
    /// Voice input, on or off.
    Dictate,
    /// The conversation by voice, on or off.
    Talk,
    /// The path for the export of the open session.
    Export,
    /// The path of a file of another tool.
    Import,
}

/// What the page of the settings asks for.
pub(crate) enum Change {
    Theme(Theme),
    Notify(bool),
    /// Whether the input takes the keys of vim.
    Vim(bool),
    /// Whether the status line shows this part.
    Status(StatusPart, bool),
    /// Another key for a slash command, by its English name, or its own again.
    Key(&'static str, Option<String>),
}

/// What a page asks of the app after a key.
pub(crate) enum Reply {
    /// The key means nothing here, or changed nothing.
    Nothing,
    Redraw,
    Send(Command),
    Go(Place),
    /// The page of the pull request of this repository and branch.
    Pull(Text, Text),
    /// A slash command.
    Run(&'static Entry),
    /// The same, with the words behind it.
    Begin(&'static Entry, String),
    /// Text for the clipboard.
    Copy(String),
    /// An address for the user's own browser. **Only a key of the user may lead here.**
    Open(String),
    /// Something to say to the user until the next key.
    Say(&'static str),
    /// Puts the words for a file into the message that is being written, and goes there.
    Mention(String),
    /// A file that the user named behind `/첨부`, or `-` to take all of them off.
    Attach(String),
    /// Back to the chat, with this in the input behind what is there. The user sends it or not.
    Write(&'static str),
    /// Plan mode off, this prompt to the model, and back to the chat.
    Proceed(&'static str),
    /// Plan mode off, and back to the chat with this in the input, for the user to change.
    Edit(String),
    /// Back to the chat, with this in the input behind what is there.
    Compose(String),
    /// Words of a page into the input, behind what is there. The page stays open.
    Quote(String),
    /// Gives this order and goes back to the chat, which shows what comes of it.
    Switch(Order),
    /// Back to the chat.
    Leave,
    /// A new session from before this message, which goes into its input, with these files put
    /// back if any.
    Branch(Prompt, Option<Restore>),
    /// Undoes one time that files were put back, with these files.
    TakeBack(u64, Restore),
    /// A proposal of a note that is out of the way for this session.
    PutAway(String),
    /// What Esc does in the chat while work goes on.
    Stop,
    /// Ends one job inside. What is written in the input stays there.
    StopJob(u32),
    /// The same for an explorer.
    StopExplorer(u32),
    Change(Change),
    /// Looks at the machine again.
    Diagnose,
}

impl Reply {
    pub(crate) fn redraw_if(changed: bool) -> Self {
        if changed { Self::Redraw } else { Self::Nothing }
    }
}
