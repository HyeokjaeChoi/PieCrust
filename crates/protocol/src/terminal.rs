//! The terminal of a session: a shell of the user in a sandbox with the rules of pi's.
//!
//! What its programs write is worked out outside the sandbox. A UI gets signs in their places, and
//! never an escape sequence. All of it may be made up by the agent, whose programs the user may
//! run there, so [`WARNING`] is always beside it.

use piecrust_core::{Source, Sourced, Text};
use serde::{Deserialize, Serialize};

/// Never covered by what the terminal shows.
pub const WARNING: &str = "샌드박스 안의 출력입니다. 비밀번호나 키를 적지 마세요.";
pub const MAX_ROWS: u16 = 60;
pub const MAX_COLUMNS: u16 = 200;
/// Lines that have left the screen and can be got back.
pub const MAX_BACK: u16 = 1000;
/// Bytes in one [`TerminalAsk::Type`].
pub const MAX_TYPED: usize = 4096;
/// The colours of [`Run::ink`] and [`Run::paper`], beside 0.
pub const COLORS: u8 = 16;

pub const BOLD: u8 = 1;
pub const DIM: u8 = 2;
pub const ITALIC: u8 = 4;
pub const UNDERLINE: u8 = 8;
/// Ink and paper change places.
pub const INVERSE: u8 = 16;

/// Every answer shows the terminal after what was asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum TerminalAsk {
    /// Starts the shell if none runs.
    Open {
        rows: u16,
        columns: u16,
    },
    Size {
        rows: u16,
        columns: u16,
    },
    /// Ends the shell and all that it has started, whichever runs: also one that this UI has not
    /// seen yet.
    Close,
    /// Answered when there is something else than at the [`Screen::version`] that was seen, or
    /// after a second. One of 0 was never seen.
    Look {
        seen: u64,
        /// How many lines to look back.
        back: u16,
    },
    /// Keys, in the bytes that a terminal sends for them. They count only for [`Screen::shell`],
    /// and only if `at` is [`Screen::typed`]: none reaches another shell than the one that it was
    /// pressed for, is typed twice, or comes before the one that was pressed before it.
    Type {
        shell: u64,
        at: u64,
        keys: Vec<u8>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    /// Grows with every change.
    pub version: u64,
    /// Which shell of this session it is, from 1.
    pub shell: u64,
    /// How many bytes were typed at it. There may be room for fewer than were sent.
    pub typed: u64,
    pub columns: u16,
    /// Each may end before the last column.
    pub rows: Vec<Vec<Run>>,
    /// The row and the column. `None` if a program hides it or it is not in these rows.
    pub cursor: Option<(u16, u16)>,
    pub modes: Modes,
    /// How many lines back this is.
    pub back: u16,
    /// The exit status of the shell, once nothing runs there any more.
    pub ended: Option<i32>,
}

/// Signs beside each other that look the same.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub text: Text,
    /// Each sign takes two columns, and otherwise one.
    pub wide: bool,
    /// 0 is the colour of the theme, and the others are those of a terminal, from 1.
    pub ink: u8,
    pub paper: u8,
    /// [`BOLD`] and the others, added up.
    pub style: u8,
}

/// What programs have asked for that changes the bytes of keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Modes {
    /// The arrows send other bytes.
    pub arrows: bool,
    /// What is pasted comes between two marks.
    pub paste: bool,
}

/// Programs inside may write anything there.
impl Sourced for Screen {
    const SOURCE: Source = Source::Inside;
}
