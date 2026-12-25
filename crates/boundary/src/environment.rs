//! What the user is told of a session's surroundings. All of it is known out here: nothing inside
//! is asked, and no program runs for it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use piecrust_core::Text;
use piecrust_policy::Policy;
use piecrust_protocol::Environment;
use piecrust_proxy::Models;

use crate::mcp::Mcp;

#[derive(Debug, Clone)]
pub struct Surroundings {
    pub(crate) sandbox: &'static str,
    pub(crate) workspace: PathBuf,
    /// The one that the proxy and the approvals decide by.
    pub(crate) policy: Arc<Mutex<Policy>>,
    pub(crate) programs: Vec<(Text, Text)>,
    pub(crate) models: Models,
    pub(crate) mcp: Mcp,
}

impl Surroundings {
    /// As it is now. Call it off the runtime: it waits for whoever decides by the policy.
    pub fn environment(&self) -> Result<Environment, String> {
        let policy = self.policy.lock();
        let policy = policy.map_err(|_| "정책을 잃었습니다. 세션을 다시 여세요".to_owned())?;
        let write = policy.write_paths();
        let only_read = policy.read_paths().difference(write);
        Ok(Environment {
            sandbox: Text::new(self.sandbox),
            workspace: Text::new(&self.workspace.display().to_string()),
            write: shown(write),
            read: shown(only_read),
            domains: shown(policy.domains()),
            approved: shown(policy.approved_hosts()),
            repositories: shown(policy.repositories()),
            ports: policy
                .loopback_ports()
                .iter()
                .map(|port| port.get())
                .collect(),
            programs: self.programs.clone(),
            models: shown(self.models.seen()),
            instead: shown(self.models.instead()),
        })
    }
}

impl Surroundings {
    /// The MCP servers. Call it off the runtime: it looks into the workspace.
    pub fn mcp(&self) -> piecrust_protocol::mcp::Mcp {
        self.mcp.shown(&self.workspace)
    }
}

fn shown(values: impl IntoIterator<Item: ToString>) -> Vec<Text> {
    let values = values.into_iter();
    values.map(|value| Text::new(&value.to_string())).collect()
}
