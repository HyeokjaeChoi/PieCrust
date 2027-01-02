//! What a screen needs to know about one session. Pure: no files, network, processes or clock.
//!
//! [`step`] is the only way to change a [`Session`]. The session process and every UI run it with
//! the same [`Event`]s and hold the same state. Only the session process carries out the
//! [`Effect`]s; a UI drops them.
//!
//! ```
//! use piecrust_core::{Block, Effect, Event, Item, MessageEnd, PromptAnswer, Session, Turn, step};
//!
//! let mut session = Session::default();
//! let effects = step(&mut session, Event::Submit("hi".into()));
//! assert_eq!(effects, [Effect::SendPrompt(0, "hi".into())]);
//!
//! step(&mut session, Event::PromptAnswered(0, PromptAnswer::Started));
//! step(&mut session, Event::RunStarted);
//! step(&mut session, Event::MessageStarted);
//! step(&mut session, Event::BlockStarted { block: 0, content: Block::Answer(String::new()) });
//! step(&mut session, Event::BlockGrew { block: 0, text: "hel\u{1b}lo".into() });
//!
//! let (_, item) = session.transcript().iter().last().unwrap();
//! let Item::Answer(answer, _) = item else { panic!() };
//! assert_eq!(answer.as_str(), "hel␛lo");
//! assert!(item.is_open());
//! assert_eq!(session.turn(), Turn::Running);
//! ```
//!
//! **Nothing here is authority.** Code inside the sandbox can forge every event except
//! [`Event::Submit`], [`Event::Abort`], [`Event::Ordered`], [`Event::HarnessExited`],
//! [`Event::Announced`], [`Event::Costs`], [`Event::Searches`], [`Event::SearchAwaits`],
//! [`Event::Images`], [`Event::ImagesAwait`] and [`Event::GoalNext`]. A `Session` says what to draw, never what is allowed or whether
//! something outside may still run. What PieCrust itself says is an [`Item::Announcement`], and
//! every other item may be a forgery.
//!
//! A `String` in an [`Event`] is untrusted and raw. Text in a [`Session`] is
//! [`DisplayText`](piecrust_policy::display::DisplayText). Draw from the session.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing, clippy::wildcard_enum_match_arm)]

pub mod cost;
pub mod credential;
mod file_path;
pub mod find;
pub mod goal;
pub mod images;
pub mod keys;
mod markdown;
mod question;
mod queue;
pub mod search;
mod session;
mod source;
pub mod status;
mod transcript;

pub use file_path::FilePath;
pub use markdown::{SECRETS, markdown};
/// The addresses in the built-in browser that are files of the workspace begin with it.
pub use piecrust_policy::browser::FILES;
pub use piecrust_policy::display::{MAX_MARKS, composed, joins, quoted};
/// Whose models a session can use.
pub use piecrust_policy::makers;
/// The policy file of a workspace, for a UI that asks where the sandbox can write.
pub use piecrust_policy::{
    Policy,
    path::{Access, PathDenial, PathFlavor},
};
pub use question::Asked;
pub use queue::{Queue, Waiting};
pub use session::{
    Block, Effect, Event, MessageEnd, PromptAnswer, STOP_JOB, Session, Turn, USER_SHELL, step,
};
pub use source::{Source, Sourced};
pub use transcript::{Item, ItemId, Progress, Text, Tool, ToolState, Transcript};
