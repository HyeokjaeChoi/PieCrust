//! Fakes for tests. Only ever a dev-dependency.
//!
//! ```
//! use piecrust_testkit::{Block, FakeAnthropic, Reply};
//!
//! let model = FakeAnthropic::start([
//!     Reply::Message(vec![
//!         Block::Thinking("hm"),
//!         Block::tool("bash", r#"{"command":"ls"}"#),
//!     ]),
//!     Reply::Message(vec![Block::Text("done")]),
//! ])?;
//! assert!(model.base_url().starts_with("http://127.0.0.1:"));
//! assert!(model.requests().is_empty());
//! # Ok::<(), std::io::Error>(())
//! ```

#[expect(unsafe_code, reason = "counts allocations")]
mod allocations;
mod anthropic;
pub mod fixtures;
mod github;
mod mcp;
#[cfg(unix)]
#[expect(
    clippy::unwrap_used,
    reason = "a fixture that cannot be made is a failed test"
)]
mod place;
mod reads;
#[cfg(unix)]
mod real;
pub mod replay;
mod report;
#[cfg(unix)]
mod shell;
mod tls;
#[cfg(unix)]
mod voice;

pub use allocations::CountingAllocator;
pub use anthropic::{Block, FakeAnthropic, IMAGE, Reply, Request};
pub use github::{FakeApi, FakeGitHub, Fate, GitRequest, feed, git_backend};
pub use mcp::{Account, FakeMcp};
#[cfg(unix)]
pub use place::{GITHUB, NO_MAINTENANCE, Place, SERVER};
pub use reads::HeldReads;
#[cfg(unix)]
pub use real::RealHome;
pub use report::{at_full_speed, report_times};
#[cfg(unix)]
pub use shell::{Shell, Signal};
#[cfg(unix)]
pub use voice::FakeVoice;
