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
#![forbid(unsafe_code)]

mod anthropic;
mod github;
mod tls;

pub use anthropic::{Block, FakeAnthropic, Reply, Request};
pub use github::{FakeGitHub, Fate, GitRequest, feed, git_backend};
