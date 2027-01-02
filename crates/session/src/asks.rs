//! What a UI asks for beside the conversation, each with where its answer comes from. The loop
//! knows nothing of it and goes on meanwhile.

use std::time::Duration;

use piecrust_core::Text;
#[cfg(unix)]
use piecrust_core::Turn;
use piecrust_protocol::aside::{AsideAsk, Asides};
use piecrust_protocol::{Ask, Found};
use tokio::sync::oneshot;
use tokio::task::spawn_blocking;

use crate::{Command, Handle};

/// How long the user waits for a look at the workspace or the repository, before it is cut.
/// Bringing out commits waits for it too.
pub(crate) const LOOK_TIME: Duration = Duration::from_secs(10);

const OVER: &str = "세션이 끝났습니다";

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
            #[cfg(unix)]
            Ask::Branch(asked) => Found::Branch(self.branch(asked).await),
            #[cfg(unix)]
            Ask::Parts(parts) => Found::Parts(self.parts(parts).await),
            #[cfg(unix)]
            Ask::StartParts(asked) => Found::PartsStarted(self.start_parts(asked).await),
            #[cfg(unix)]
            Ask::Points(at) => {
                let (at, session) = (*at, self.session.borrow().clone());
                Found::Points(at, self.recorded(move |of| of.look(at, &session)).await)
            }
            #[cfg(unix)]
            Ask::WaysBack => {
                Found::WaysBack(self.recorded(crate::points::Recorder::ways_back).await)
            }
            #[cfg(unix)]
            Ask::TakeBack { run, files } => {
                let (run, files) = (*run, files.clone());
                Found::TakeBack(self.recorded(move |of| of.take_back(run, files)).await)
            }
            // No session is served on other systems.
            #[cfg(not(unix))]
            Ask::Branch(_)
            | Ask::Points(_)
            | Ask::WaysBack
            | Ask::TakeBack { .. }
            | Ask::Parts(_)
            | Ask::StartParts(_) => Found::failed(ask, Text::new("이 시스템에서는 할 수 없습니다")),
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
            Ask::Terminal(asked) => {
                let shown = self.terminal.answer(asked).await;
                Found::Terminal(shown.map(Box::new).map_err(|why| Text::new(&why)))
            }
            Ask::File(path) => {
                let (files, wanted) = (self.files.clone(), path.clone());
                let read = beside(move || files.file(&wanted, READ_TIME)).await;
                Found::File(path.clone(), read)
            }
            Ask::Aside(asked) => Found::Asides(self.aside(asked).await),
            Ask::Offer(port) => {
                let (servers, port) = (self.servers.clone(), *port);
                Found::Offered(port, beside(move || servers.offer(port)).await)
            }
            Ask::Withdraw(port) => {
                self.servers.withdraw(*port);
                Found::Withdrawn(*port, Ok(()))
            }
            Ask::Pull(asked) => Found::Pull(self.surroundings.pull(&self.approvals, asked).await),
            Ask::Plugins(asked) => {
                let (hooks, asked) = (self.hooks.clone(), asked.clone());
                Found::Plugins(beside(move || hooks.answer(&asked).map(Box::new)).await)
            }
            Ask::PluginFolder(place) => {
                let (hooks, place) = (self.hooks.clone(), place.clone());
                Found::PluginFolder(beside(move || hooks.folder(&place).map(Box::new)).await)
            }
            Ask::PluginFile { hash, path } => {
                let (hooks, hash, wanted) = (self.hooks.clone(), hash.clone(), path.clone());
                let read = beside(move || hooks.file(&hash, &wanted)).await;
                Found::PluginFile(path.clone(), read)
            }
        }
    }
}

impl Handle {
    async fn aside(&self, asked: &AsideAsk) -> Result<Asides, Text> {
        match asked {
            AsideAsk::Look => {}
            AsideAsk::Follow(version) => self.side.follow(*version).await,
            AsideAsk::Put { .. } | AsideAsk::Drop(_) => {
                let (answer, answered) = oneshot::channel();
                let command = Command::Aside(asked.clone(), answer);
                drop(self.commands.send(command).await);
                let done = answered.await.unwrap_or_else(|_| Err(OVER.to_owned()));
                done.map_err(|why| Text::new(&why))?;
            }
        }
        Ok(self.side.now())
    }

    async fn mcp(&self) -> Found {
        let surroundings = self.surroundings.clone();
        Found::Mcp(beside(move || Ok(Box::new(surroundings.mcp()))).await)
    }
}

#[cfg(unix)]
impl Handle {
    /// Asks what the files were, while no run changes them.
    async fn recorded<T: Send + 'static>(
        &self,
        work: impl FnOnce(&crate::points::Recorder) -> Result<T, String> + Send + 'static,
    ) -> Result<T, Text> {
        let recorder = self.recorder.clone();
        let recorder = recorder
            .ok_or_else(|| Text::new("저장하지 않는 세션에서는 파일을 되돌릴 수 없습니다"))?;
        if self.session.borrow().turn() != Turn::Idle {
            return Err(Text::new(
                "에이전트가 일하는 중에는 파일을 되돌릴 수 없습니다. 멈추거나 끝난 뒤에 하세요",
            ));
        }
        // The files after the last run may still be on their way.
        recorder.end(u64::MAX).await;
        beside(move || work(&recorder)).await
    }
}

/// Work that reads files or waits for a program. Whoever does it sets a limit to its time.
pub(crate) async fn beside<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, Text> {
    let done = spawn_blocking(work).await;
    let done = done.unwrap_or_else(|error| Err(error.to_string()));
    done.map_err(|why| Text::new(&why))
}
