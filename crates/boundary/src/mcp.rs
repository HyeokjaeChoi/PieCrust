//! The MCP servers of a session (ADR 0011): those of `mcp.toml`, which the user wrote. pi starts
//! the local ones inside the sandbox. A configuration that the workspace brings is only named.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use piecrust_core::Text;
use piecrust_policy::mcp::{Place, Servers};
use piecrust_protocol::mcp;

/// The name of the file of the servers in [`Start::state_dir`](crate::Start::state_dir).
pub const MCP_FILE: &str = "mcp.toml";

/// Where other programs look for MCP servers in a repository.
const OF_THE_REPOSITORY: [&str; 4] = [
    ".mcp.json",
    ".pi/mcp.json",
    ".cursor/mcp.json",
    ".vscode/mcp.json",
];

#[derive(Debug, Clone)]
pub(crate) struct Mcp {
    pub(crate) servers: Arc<Servers>,
    /// `mcp.toml`.
    pub(crate) file: PathBuf,
    pub(crate) home: PathBuf,
}

impl Mcp {
    /// The `mcp.json` of pi, with the servers that run inside. `None` if there are none.
    #[cfg(unix)] // where a session starts
    pub(crate) fn config(&self) -> Option<String> {
        use serde_json::{Map, Value, json};

        let inside = self.servers.iter().filter_map(|(name, place)| {
            let Place::Inside { command } = place else {
                return None;
            };
            let (program, arguments) = command.split_first()?;
            // Declared to the model, so that every call is in the conversation as it is.
            let server = json!({"command": program, "args": arguments, "exposure": "direct"});
            Some((name.as_str().to_owned(), server))
        });
        let inside: Map<String, Value> = inside.collect();
        (!inside.is_empty()).then(|| json!({ "mcpServers": inside }).to_string())
    }

    /// For the panel.
    pub(crate) fn shown(&self, workspace: &Path) -> mcp::Mcp {
        let servers = self.servers.iter().map(|(name, place)| {
            let place = match place {
                Place::Inside { command } => mcp::Place::Inside {
                    command: command.iter().map(|part| Text::new(part)).collect(),
                },
                // ponytail: nothing calls a remote server yet; the one that does fills this in.
                Place::Remote(remote) => mcp::Place::Remote(Box::new(mcp::Remote {
                    address: Text::new(&remote.address.to_string()),
                    token: mcp::Token::NotRead,
                    state: mcp::State::Failed {
                        why: Text::new("이 버전은 원격 서버를 아직 부르지 않습니다"),
                        at: 0,
                    },
                    tools: Vec::new(),
                    left_out: 0,
                })),
            };
            mcp::Server {
                name: Text::new(name.as_str()),
                place,
            }
        });
        let file = match self.file.strip_prefix(&self.home) {
            Ok(below) => format!("~/{}", below.display()),
            Err(_) => self.file.display().to_string(),
        };
        mcp::Mcp {
            file: Text::new(&file),
            servers: servers.collect(),
            not_read: OF_THE_REPOSITORY
                .iter()
                .filter(|name| there(workspace, name))
                .map(|name| Text::new(name))
                .collect(),
        }
    }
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
