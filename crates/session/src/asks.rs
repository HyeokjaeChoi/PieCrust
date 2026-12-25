//! What a UI asks for beside the conversation, each with where its answer comes from. The loop
//! knows nothing of it and goes on meanwhile.

use std::time::Duration;

use piecrust_core::Text;
use piecrust_protocol::{Ask, Found};
use tokio::task::spawn_blocking;

use crate::Handle;

/// How long the user waits for a look at the workspace or the repository, before it is cut.
/// Bringing out commits waits for it too.
const LOOK_TIME: Duration = Duration::from_secs(10);

/// The same for some folders or one file. A disk that takes longer does not answer.
const READ_TIME: Duration = Duration::from_secs(5);

impl Handle {
    /// One arm for each question.
    pub async fn find(&self, ask: &Ask) -> Found {
        match ask {
            Ask::Changes => {
                let commits = self.commits.clone();
                Found::Changes(beside(move || commits?.changes(LOOK_TIME)).await)
            }
            Ask::Git => {
                let commits = self.commits.clone();
                // Not from inside: only the journal says what was pushed.
                let pushes = self.approvals.pushes().await;
                Found::Git(beside(move || commits?.git(pushes?, LOOK_TIME).map(Box::new)).await)
            }
            Ask::Commands => {
                let commands = self.approvals.commands().await;
                Found::Commands(commands.map_err(|why| Text::new(&why)))
            }
            Ask::Environment => {
                let surroundings = self.surroundings.clone();
                Found::Environment(beside(move || surroundings.environment().map(Box::new)).await)
            }
            Ask::Review(asked) => {
                let (files, asked) = (self.files.clone(), asked.clone());
                Found::Review(beside(move || files.review(&asked, LOOK_TIME)).await)
            }
            Ask::Mcp => self.mcp().await,
            Ask::McpFollow(version) => {
                self.surroundings.sign_ins().follow(*version).await;
                self.mcp().await
            }
            Ask::McpSignIn(server) => {
                self.surroundings.sign_ins().sign_in(server.as_str());
                self.mcp().await
            }
            Ask::McpSignOut(server) => {
                self.surroundings.sign_ins().sign_out(server.as_str()).await;
                self.mcp().await
            }
            Ask::Files => {
                let files = self.files.clone();
                Found::Files(beside(move || files.names(LOOK_TIME)).await)
            }
            Ask::Folders(paths) => {
                let (files, paths) = (self.files.clone(), paths.clone());
                let read = beside(move || files.folders(&paths, READ_TIME)).await;
                read.map_or_else(|why| Found::failed(ask, why), Found::Folders)
            }
            // Read when the session began. Only what the user has confirmed since may differ.
            Ask::Instructions => {
                let (files, shown) = (self.files.clone(), (*self.instructions).clone());
                Found::Instructions(beside(move || Ok(Box::new(files.marked(shown)))).await)
            }
            Ask::Skill(name, on) => {
                let (files, shown) = (self.files.clone(), (*self.instructions).clone());
                let (name, on) = (name.clone(), *on);
                let confirm = move || {
                    files.confirm(&shown, &name, on)?;
                    Ok(Box::new(files.marked(shown)))
                };
                Found::Instructions(beside(confirm).await)
            }
            Ask::Memory(asked) => {
                let (notes, asked) = (self.notes.clone(), asked.clone());
                Found::Memory(beside(move || notes.answer(&asked)).await)
            }
            Ask::File(path) => {
                let (files, wanted) = (self.files.clone(), path.clone());
                let read = beside(move || files.file(&wanted, READ_TIME)).await;
                Found::File(path.clone(), read)
            }
            Ask::Offer(port) => {
                let (servers, port) = (self.servers.clone(), *port);
                Found::Offered(port, beside(move || servers.offer(port)).await)
            }
            Ask::Withdraw(port) => {
                self.servers.withdraw(*port);
                Found::Withdrawn(*port, Ok(()))
            }
        }
    }
}

impl Handle {
    async fn mcp(&self) -> Found {
        let surroundings = self.surroundings.clone();
        Found::Mcp(beside(move || Ok(Box::new(surroundings.mcp()))).await)
    }
}

/// Work that reads files or waits for a program. Whoever does it sets a limit to its time.
async fn beside<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, Text> {
    let done = spawn_blocking(work).await;
    let done = done.unwrap_or_else(|error| Err(error.to_string()));
    done.map_err(|why| Text::new(&why))
}
