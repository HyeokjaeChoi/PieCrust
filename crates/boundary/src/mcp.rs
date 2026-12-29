//! The MCP servers of a session (ADR 0011): those of `mcp.toml`, which the user wrote. pi starts
//! the local ones inside the sandbox. A configuration that the workspace brings is only named.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use piecrust_core::Text;
use piecrust_policy::mcp::{Address, Place, Remote, Servers, Tool};
use piecrust_protocol::mcp;
use piecrust_proxy::{McpKnown, McpServers, McpState, McpTokenState, SignInStep};

/// The name of the file of the servers in [`Start::state_dir`](crate::Start::state_dir).
pub const MCP_FILE: &str = "mcp.toml";

/// Where other programs look for MCP servers in a repository.
const OF_THE_REPOSITORY: [&str; 4] = [
    ".mcp.json",
    ".pi/mcp.json",
    ".cursor/mcp.json",
    ".vscode/mcp.json",
];

/// The name of a token in the credential store. It has the whole address, so a token goes nowhere
/// else after the user has changed the address in their configuration.
pub(crate) fn mcp_account(address: &Address) -> String {
    format!("mcp {address}")
}

#[derive(Debug, Clone)]
pub(crate) struct Mcp {
    pub(crate) servers: Arc<Servers>,
    /// What the proxy knows of the remote ones.
    pub(crate) remote: McpServers,
    /// `mcp.toml`.
    pub(crate) file: PathBuf,
    pub(crate) home: PathBuf,
}

impl Mcp {
    /// The `mcp.json` of pi. A remote server is the proxy, as far as pi can tell. `None` if there
    /// are no servers.
    #[cfg(unix)] // where a session starts
    pub(crate) fn config(&self, proxy: &str, token: &str) -> Option<String> {
        use piecrust_proxy::{MCP_PREFIX, MCP_TIME};
        use serde_json::{Map, Value, json};

        use crate::approvals::WAIT;

        let servers = self.servers.iter().filter_map(|(name, place)| {
            // Declared to the model, so that every call is in the conversation as it is.
            let server = match place {
                Place::Inside { command } => {
                    let (program, arguments) = command.split_first()?;
                    json!({"command": program, "args": arguments, "exposure": "direct"})
                }
                Place::Remote(_) => json!({
                    "url": format!("{proxy}{MCP_PREFIX}{name}"),
                    // With an `Authorization` pi does not begin a login. The proxy drops it.
                    "headers": {"x-api-key": token, "authorization": "none"},
                    "exposure": "direct",
                    "timeout": (WAIT + MCP_TIME).as_secs(),
                }),
            };
            Some((name.as_str().to_owned(), server))
        });
        let servers: Map<String, Value> = servers.collect();
        (!servers.is_empty()).then(|| json!({ "mcpServers": servers }).to_string())
    }

    /// For the panel.
    pub(crate) fn shown(&self, workspace: &Path) -> mcp::Mcp {
        // Before the rest, so that whoever follows it misses no step.
        let version = self.remote.version();
        let servers = self.servers.iter().map(|(name, place)| {
            let place = match place {
                Place::Inside { command } => mcp::Place::Inside {
                    command: command.iter().map(|part| Text::new(part)).collect(),
                },
                Place::Remote(remote) => {
                    mcp::Place::Remote(Box::new(shown(remote, self.remote.known(name))))
                }
            };
            mcp::Server {
                name: Text::new(name.as_str()),
                place,
            }
        });
        mcp::Mcp {
            version,
            file: from_home(&self.file, &self.home),
            servers: servers.collect(),
            not_read: OF_THE_REPOSITORY
                .iter()
                .filter(|name| there(workspace, name))
                .map(|name| Text::new(name))
                .collect(),
        }
    }
}

/// A path as the user knows it.
pub(crate) fn from_home(path: &Path, home: &Path) -> Text {
    Text::new(&match path.strip_prefix(home) {
        Ok(below) => format!("~/{}", below.display()),
        Err(_) => path.display().to_string(),
    })
}

/// `known` is there for every server of the session.
fn shown(remote: &Remote, known: Option<McpKnown>) -> mcp::Remote {
    let account = || Text::new(&mcp_account(&remote.address));
    let (token, state) =
        known
            .as_ref()
            .map_or((mcp::Token::NotRead, mcp::State::NotCalled), |known| {
                let token = match &known.token {
                    McpTokenState::NotUsed => mcp::Token::NotUsed,
                    McpTokenState::NotRead => mcp::Token::NotRead,
                    McpTokenState::Missing => mcp::Token::Missing { account: account() },
                    McpTokenState::Stored => mcp::Token::Stored,
                    McpTokenState::SignedOut => mcp::Token::SignedOut,
                    McpTokenState::SignedIn {
                        at,
                        scope,
                        kept,
                        missing,
                    } => mcp::Token::SignedIn {
                        at: Text::new(at),
                        scope: Text::new(scope),
                        kept: *kept,
                        missing: missing.as_deref().map(Text::new),
                    },
                };
                let state = match &known.state {
                    McpState::NotCalled => mcp::State::NotCalled,
                    McpState::Works(at) => mcp::State::Works { at: seconds(*at) },
                    McpState::TokenRefused(at) => mcp::State::TokenRefused { at: seconds(*at) },
                    McpState::Failed(why, at) => mcp::State::Failed {
                        why: Text::new(why),
                        at: seconds(*at),
                    },
                };
                (token, state)
            });
    let tool = |known: &McpKnown, tool: &Tool| mcp::Tool {
        name: Text::new(tool.name.as_str()),
        about: Text::new(&tool.about),
        asks: !remote.allow.contains(&tool.name),
        sent: known.unasked.get(&tool.name).copied().unwrap_or_default(),
    };
    mcp::Remote {
        address: Text::new(&remote.address.to_string()),
        token,
        sign_in: (remote.oauth.is_some()).then(|| known.as_ref().map(sign_in).unwrap_or_default()),
        state,
        tools: known
            .iter()
            .flat_map(|known| known.tools.iter().map(|one| tool(known, one)))
            .collect(),
        missing: known
            .iter()
            .flat_map(|known| missing(known, remote))
            .collect(),
        left_out: known.map_or(0, |known| known.tools.left_out() as u64),
    }
}

fn sign_in(known: &McpKnown) -> mcp::SignIn {
    let step = known.step.as_ref().map(|step| match step {
        SignInStep::FindingOut => mcp::Step::FindingOut,
        SignInStep::Ready(ready) => mcp::Step::Ready(Box::new(mcp::Ready {
            at: Text::new(&ready.at),
            result_to: ready.result_to.as_deref().map(Text::new),
            scope: Text::new(&ready.scope),
            whole_host: ready.whole_host.as_deref().map(Text::new),
            lasts: ready.lasts,
            page: ready.page.clone(),
        })),
    });
    mcp::SignIn {
        step,
        said: known.said.as_deref().map(Text::new),
        tools_come_later: known.tools_come_later,
    }
}

/// Names in `allow` that are not among the tools, once those are known.
fn missing(known: &McpKnown, remote: &Remote) -> Vec<Text> {
    let listed = known.tools.iter().next().is_some();
    let missing = known.tools.missing(&remote.allow).into_iter();
    missing
        .filter(|_| listed)
        .map(|name| Text::new(name.as_str()))
        .collect()
}

fn seconds(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Whether the workspace has an entry of this name, found without following a link. It is not
/// opened.
fn there(workspace: &Path, name: &str) -> bool {
    let path = workspace.join(name);
    let folder = path.parent().is_some_and(|folder| {
        folder == workspace || fs::symlink_metadata(folder).is_ok_and(|found| found.is_dir())
    });
    folder && fs::symlink_metadata(path).is_ok()
}
