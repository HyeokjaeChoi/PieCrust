//! What the user is told of a session's surroundings. All of it is known out here: nothing inside
//! is asked, and no program runs for it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use piecrust_core::Text;
use piecrust_policy::Policy;
use piecrust_policy::images::Pictured;
use piecrust_policy::search::Searched;
use piecrust_protocol::{Environment, NewImage, WebSearch};
use piecrust_proxy::{Models, Pictures, Pulls, Search};
use tokio::sync::mpsc;

use crate::approvals::Unasked;
use crate::mcp::Mcp;

#[derive(Debug, Clone)]
pub struct Surroundings {
    pub(crate) sandbox: &'static str,
    pub(crate) workspace: PathBuf,
    /// The one that the proxy and the approvals decide by.
    pub(crate) policy: Arc<Mutex<Policy>>,
    pub(crate) programs: Vec<(Text, Text)>,
    pub(crate) models: Models,
    pub(crate) search: Search,
    pub(crate) images: Pictures,
    pub(crate) mcp: Mcp,
    pub(crate) pulls: Pulls,
    /// Lines for the conversation that have to stand there before something goes out.
    pub(crate) lines: mpsc::Sender<Unasked>,
}

impl Surroundings {
    /// As it is now. Call it off the runtime: it waits for whoever decides by the policy.
    pub fn environment(&self) -> Result<Environment, String> {
        let policy = self.policy()?;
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
            searches: self.searches(),
            images: self.images(),
        })
    }
}

impl Surroundings {
    pub(crate) fn policy(&self) -> Result<MutexGuard<'_, Policy>, String> {
        let policy = self.policy.lock();
        policy.map_err(|_| "정책을 잃었습니다. 세션을 다시 여세요".to_owned())
    }

    /// `None` if the list cannot be read.
    fn searches(&self) -> Option<Vec<WebSearch>> {
        let search = |searched: Searched| WebSearch {
            at: searched.at.as_secs(),
            words: Text::new(&searched.words),
            left: searched.left,
            instead: shown(searched.instead),
        };
        let listed = self.search.listed().into_iter().map(search);
        (!self.search.is_lost()).then(|| listed.collect())
    }

    /// The same for the images.
    fn images(&self) -> Option<Vec<NewImage>> {
        let image = |pictured: Pictured| NewImage {
            at: pictured.at.as_secs(),
            words: Text::new(&pictured.words),
            by: Text::new(&pictured.by),
            left: pictured.left,
            cost: pictured.cost,
        };
        let listed = self.images.listed().into_iter().map(image);
        (!self.images.is_lost()).then(|| listed.collect())
    }

    /// What the sandbox may write. The paths of an [`Environment`] are for a person: drawn, one can
    /// be another path or none.
    #[cfg(unix)]
    pub(crate) fn writable(&self) -> Result<Vec<PathBuf>, String> {
        let policy = self.policy()?;
        let paths = policy.write_paths().iter();
        let paths = paths.map(|path| path.to_string().into());
        Ok(std::iter::once(self.workspace.clone())
            .chain(paths)
            .collect())
    }

    /// Where the user signs in at MCP servers and out.
    pub fn sign_ins(&self) -> &piecrust_proxy::McpServers {
        &self.mcp.remote
    }

    /// The MCP servers. Call it off the runtime: it looks into the workspace.
    pub fn mcp(&self) -> piecrust_protocol::mcp::Mcp {
        self.mcp.shown(&self.workspace)
    }
}

fn shown(values: impl IntoIterator<Item: ToString>) -> Vec<Text> {
    let values = values.into_iter();
    values.map(|value| Text::new(&value.to_string())).collect()
}
