//! The browser in the panel of a UI: what it shows, and what the user does in it.
//!
//! The session process has the browser, and a UI gets pictures of one tab and sends keys and
//! clicks. **Only one UI watches at a time**, and only that one gets pictures. It says with
//! [`ToBrowser::Drawn`] when it is done with one, and until then few more come, so a slow UI is
//! never sent more than it can take.
//!
//! The titles, addresses, questions and pictures are made by pages, which the agent may have
//! written.

use std::fmt;

use piecrust_core::Text;
use serde::{Deserialize, Serialize};

/// The shortest and the longest side of the place that a page is shown in.
pub const SIDES: std::ops::RangeInclusive<u16> = 200..=3000;
/// Tabs of the user at once. The agent has one more.
pub const MAX_TABS: usize = 8;
/// Bytes of a picture, as base64.
pub const MAX_PICTURE: usize = 12 << 20;
/// Bytes that are typed or pasted at once, or copied.
pub const MAX_TYPED: usize = 32 << 10;

/// What a UI wants of the browser. All sizes and places are in points of the page, which are
/// those of the UI unless the tab is the agent's.
///
/// What is typed may be a password: `Debug` never has it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ToBrowser {
    /// This UI watches from now on, in a place of this size, and no other one does any more. Also
    /// when the size has changed.
    Watch {
        width: u16,
        height: u16,
    },
    /// It watches no more.
    Leave,
    /// An address as the user wrote it, for a new tab or the one that is shown. At `localhost` it
    /// is of the project, and otherwise of the web. A tab of the other kind stays as it is.
    Open {
        address: String,
        new_tab: bool,
    },
    /// Shows this tab.
    Show(u32),
    Close(u32),
    Go(Go),
    /// To [`Browser::asks`]: `None` for no, and otherwise what was written.
    Reply(Option<String>),
    /// Into the tab that is shown.
    Input(Input),
    /// The UI is done with the picture of this number.
    Drawn(u64),
    /// Gets [`ToUi::Copied`](crate::ToUi::Copied).
    Copy,
    /// Asks the user about one of [`Browser::blocked`], as if the agent had wanted it.
    AskHost(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Go {
    Back,
    Forward,
    Reload,
    Stop,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Input {
    Mouse {
        does: Mouse,
        x: u16,
        y: u16,
        button: Button,
        /// 2 for the second click of a double click.
        clicks: u8,
        held: Held,
    },
    /// Positive is down and right.
    Wheel {
        x: u16,
        y: u16,
        right: i16,
        down: i16,
        held: Held,
    },
    Key {
        down: bool,
        /// What the key means, as `KeyboardEvent.key` has it.
        key: String,
        /// Which key it is, as `KeyboardEvent.code` has it.
        code: String,
        /// What it writes. Empty for most keys that have a name, and with ⌘ or Ctrl.
        text: String,
        held: Held,
    },
    /// What the input method has not finished. It takes the place of what was there before, and
    /// an empty one takes it away.
    Preedit(String),
    /// Finished text, or what the user pastes.
    Commit(String),
    /// Lets go of all keys and buttons, because the UI does not hear of it any more.
    LetGo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mouse {
    Moves,
    Presses,
    LetsGo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// The keys that are held down with something else.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a key of its own, and any of them may be down"
)]
pub struct Held {
    pub alt: bool,
    pub ctrl: bool,
    /// ⌘ on macOS.
    pub meta: bool,
    pub shift: bool,
}

/// The browser as this UI sees it, whenever something about it has changed.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Browser {
    pub engine: Engine,
    pub tabs: Vec<Tab>,
    /// The tab that the rest is about.
    pub shown: Option<u32>,
    pub watched: Watched,
    /// Hosts that the page wanted something from and that nobody has decided about.
    pub blocked: Vec<Text>,
    /// What went wrong in the page.
    pub errors: Vec<Text>,
    /// The page waits for an answer.
    pub asks: Option<Asks>,
    /// Why something that the user or the page wanted did not happen.
    pub notice: Option<Text>,
    /// Where it wanted to go then, if a tab of the web opens that. [`ToBrowser::Open`] does it.
    pub elsewhere: Option<Text>,
    /// Where the page would show what is typed.
    pub caret: Option<Caret>,
    pub cursor: Cursor,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Engine {
    /// It starts with the first page.
    #[default]
    Off,
    Starting,
    Running,
    /// It did not start, or has ended. The next page starts it again.
    Failed(Text),
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Watched {
    #[default]
    ByNobody,
    /// By the UI that is told this.
    Here,
    Elsewhere,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tab {
    pub id: u32,
    /// The agent sees this one and uses it. Its pages keep their size.
    pub of_agent: bool,
    /// It shows pages outside, with logins of its own, and gets to nothing in the sandbox. The
    /// agent does not hear of it.
    pub web: bool,
    /// Written by the page.
    pub title: Text,
    /// Where the tab is, from Chrome. A page of the sandbox is at `localhost`, which is not the
    /// user's own.
    pub address: Text,
    pub loading: bool,
    pub back: bool,
    pub forward: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asks {
    /// Whether there is anything to choose. If not the page only says something.
    pub choice: bool,
    /// What stands in the field for the answer, if there is one.
    pub field: Option<Text>,
    pub text: Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Caret {
    pub x: u16,
    pub y: u16,
    pub height: u16,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cursor {
    #[default]
    Arrow,
    Hand,
    Text,
}

/// What the page looks like now.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    pub number: u64,
    pub tab: u32,
    /// The size of the page. The picture has twice as many pixels.
    pub width: u16,
    pub height: u16,
    /// In base64.
    pub jpeg: String,
}

/// Text that was selected in a page.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied(pub String);

impl fmt::Debug for ToBrowser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Watch { .. } => "Watch",
            Self::Leave => "Leave",
            Self::Open { .. } => "Open",
            Self::Show(_) => "Show",
            Self::Close(_) => "Close",
            Self::Go(_) => "Go",
            Self::Reply(_) => "Reply",
            Self::Input(input) => return input.fmt(f),
            Self::Drawn(_) => "Drawn",
            Self::Copy => "Copy",
            Self::AskHost(_) => "AskHost",
        })
    }
}

impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Mouse { .. } => "Mouse",
            Self::Wheel { .. } => "Wheel",
            Self::Key { .. } => "Key",
            Self::Preedit(_) => "Preedit",
            Self::Commit(_) => "Commit",
            Self::LetGo => "LetGo",
        })
    }
}

impl fmt::Debug for Copied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Copied")
    }
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture({})", self.number)
    }
}
