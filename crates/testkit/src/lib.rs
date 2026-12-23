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
#[cfg(unix)]
#[expect(
    clippy::unwrap_used,
    reason = "a fixture that cannot be made is a failed test"
)]
mod place;
#[cfg(target_os = "macos")]
mod real;
pub mod replay;
#[cfg(unix)]
mod shell;
mod tls;

pub use allocations::CountingAllocator;
pub use anthropic::{Block, FakeAnthropic, Reply, Request};
pub use github::{FakeGitHub, Fate, GitRequest, feed, git_backend};
#[cfg(unix)]
pub use place::{GITHUB, Place, SERVER};
#[cfg(target_os = "macos")]
pub use real::RealHome;
#[cfg(unix)]
pub use shell::{Shell, Signal};
