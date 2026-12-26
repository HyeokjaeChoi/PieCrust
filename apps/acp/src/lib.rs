//! `piecrust acp`: the agent that an editor starts and talks to over stdin and stdout, in version 1
//! of the [Agent Client Protocol](https://agentclientprotocol.com/protocol/v1/overview).
//!
//! It is one more UI of the session process, without a screen of its own. **Nothing can be approved
//! here**: no code in this crate makes an answer to an approval, and what the editor offers to do
//! for the agent outside the sandbox (files, terminals, MCP servers) is not used. `docs/adr/0017`
//! says why.
#![forbid(unsafe_code)]

mod app;
mod shared;

pub use app::{USAGE, run};
