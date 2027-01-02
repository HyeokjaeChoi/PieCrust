//! Takes the files of the workspace before and after each run, beside the loop.
//!
//! The point before a run is taken by whoever sends the prompt, before the loop has it: nothing
//! of the run has changed anything then. The point after it is taken when the sandbox has settled.
//! A message that goes into a run has no point of its own.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use piecrust_boundary::points::{Begun, Points};
use piecrust_core::{FilePath, Item, ItemId, Session, ToolState, Turn};
use piecrust_protocol::SessionId;
use piecrust_protocol::points::{At, Look, Restore, WaysBack};
use tokio::sync::{Mutex, OwnedMutexGuard, mpsc, watch};
use tokio::task::spawn_blocking;
use tokio::time::{Instant, timeout_at};

use crate::RECORDING;

/// Nobody waits for this but the next prompt, and that no longer than it does by itself.
const AFTER: Duration = Duration::from_mins(1);
/// For the first time that a workspace is taken.
const FIRST: Duration = Duration::from_mins(10);
/// The user waits for it.
const LOOK: Duration = Duration::from_secs(20);

/// The run that goes on, by its [`Session::run`].
type Going = Option<(u64, Begun)>;
/// Nobody else takes the files before a run while this is there.
pub(crate) type Held = OwnedMutexGuard<Going>;

#[derive(Debug, Clone)]
pub(crate) struct Recorder {
    points: Points,
    /// How long a prompt waits.
    pub(crate) patience: Duration,
    /// Held while something is taken, so that one waits for the other.
    going: Arc<Mutex<Going>>,
}

impl Recorder {
    /// `lost` if the session does not know its earlier conversation. Beside everything else it
    /// gets the repository ready. What there is to tell the user comes over `tell`.
    pub(crate) fn new(points: Points, lost: bool, tell: mpsc::Sender<Vec<String>>) -> Self {
        let (preparing, opened) = (points.clone(), SystemTime::now());
        // Why it cannot is said to who asks for a point.
        drop(spawn_blocking(move || {
            if let Ok(lines) = preparing.prepare(lost, opened, FIRST) {
                drop(tell.try_send(lines));
            }
        }));
        Self {
            points,
            patience: RECORDING,
            going: Arc::default(),
        }
    }

    /// Takes the files before a prompt that begins a run. Hold what comes back until the loop has
    /// the prompt. `goes_on` if it is one for a goal, and not the first: what it does belongs to
    /// the last message of the user.
    pub(crate) async fn before(
        &self,
        session: &watch::Receiver<Session>,
        goes_on: bool,
    ) -> Option<Held> {
        let rests = |session: &Session| session.turn() == Turn::Idle && session.takes_prompts();
        if !rests(&session.borrow()) {
            return None;
        }
        let until = Instant::now() + self.patience;
        let going = timeout_at(until, Arc::clone(&self.going).lock_owned()).await;
        let mut going = going.ok()?;
        let (run, next) = {
            let session = session.borrow();
            // Another prompt may have come first.
            if !rests(&session) {
                return None;
            }
            let mut items = session.transcript().iter();
            let last = items.rfind(|(_, item)| goes_on && matches!(item, Item::User(_)));
            let next = last.map_or_else(|| session.transcript().next_id(), |(id, _)| id);
            (session.run(), next)
        };
        let points = self.points.clone();
        let left = until.saturating_duration_since(Instant::now());
        // It keeps the lock if its UI goes meanwhile, so the end of the session waits for it.
        let begun = spawn_blocking(move || {
            if let Some((_, last)) = going.take() {
                drop(points.end(last, left));
            }
            *going = Some((run, points.begin(next, goes_on, left)));
            going
        });
        begun.await.ok()
    }

    /// No run follows the files that were taken last.
    pub(crate) fn unused(&self, mut held: Held) {
        let points = self.points.clone();
        drop(spawn_blocking(move || {
            if let Some((_, begun)) = held.take() {
                drop(points.end(begun, AFTER));
            }
        }));
    }

    /// Takes the files after every run before this one, beside everything else.
    pub(crate) fn after(&self, run: u64) {
        let recorder = self.clone();
        drop(tokio::spawn(async move { recorder.end(run).await }));
    }

    /// The same, and returns when it is done.
    pub(crate) async fn end(&self, run: u64) {
        let mut going = Arc::clone(&self.going).lock_owned().await;
        if let Some((_, begun)) = going.take_if(|(number, _)| *number < run) {
            let points = self.points.clone();
            // Without it nothing of the run counts as the agent's.
            drop(spawn_blocking(move || points.end(begun, AFTER)).await);
        }
    }

    /// Takes the files after a prompt that [`before`](Self::before) let through and nobody took,
    /// beside everything else: what its UI says next must not wait. Nobody else gets the lock
    /// meanwhile, else this could end what a later prompt has begun.
    pub(crate) fn end_held(&self, mut going: OwnedMutexGuard<Going>) {
        let points = self.points.clone();
        drop(spawn_blocking(move || {
            if let Some((_, begun)) = going.take() {
                drop(points.end(begun, AFTER));
            }
        }));
    }

    pub(crate) fn look(&self, at: At, session: &Session) -> Result<Look, String> {
        let transcript = session.transcript();
        let messages: Vec<ItemId> = transcript
            .iter()
            .filter_map(|(id, item)| matches!(item, Item::User(_)).then_some(id))
            .collect();
        let since = |id: ItemId| matches!(at, At::Message(message) if id > message);
        let changed: BTreeSet<FilePath> = transcript
            .iter()
            .filter(|(id, _)| since(*id))
            .filter_map(|(_, item)| self.changed_by(item))
            .collect();
        self.points.look(&at, &messages, &changed, LOOK)
    }

    pub(crate) fn ways_back(&self) -> Result<WaysBack, String> {
        self.points.ways_back(LOOK)
    }

    pub(crate) fn take_back(&self, run: u64, files: Restore) -> Result<SessionId, String> {
        self.points.take_back(run, files)
    }

    pub(crate) fn points(&self) -> &Points {
        &self.points
    }

    /// The file that this item says an editing tool of the agent has changed.
    fn changed_by(&self, item: &Item) -> Option<FilePath> {
        let Item::Tool(tool) = item else {
            return None;
        };
        // One that was stopped or failed may have written before.
        let ran = !matches!(tool.state, ToolState::Requested);
        if !ran || !matches!(tool.name.as_str(), "edit" | "write") {
            return None;
        }
        self.points.path(&named(tool.input.as_str())?)
    }
}

/// The `path` in the arguments of a tool. Of a long input only the beginning is there.
fn named(input: &str) -> Option<String> {
    if let Ok(whole) = serde_json::from_str::<serde_json::Value>(input) {
        return whole.get("path")?.as_str().map(str::to_owned);
    }
    let rest = input.trim_start().strip_prefix('{')?.trim_start();
    let rest = rest.strip_prefix("\"path\"")?.trim_start();
    let rest = rest.strip_prefix(':')?;
    let mut strings = serde_json::Deserializer::from_str(rest).into_iter::<String>();
    strings.next()?.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp21_file_of_a_long_edit_is_not_known() {
        for (input, path) in [
            (r#"{"path":"a","content":"b"}"#, Some("a")),
            (r#"{"content":"b","path":"a"}"#, Some("a")),
            (r#"{"path":"a \"b\"","content":"cut of"#, Some("a \"b\"")),
            (r#"{ "path" : "a" , "cont"#, Some("a")),
            (r#"{"path":"cut"#, None),
            (r#"{"content":"\"path\":\"a\""#, None),
            (r#"{"edits":[{"path":"a""#, None),
            (r#"{"path":1}"#, None),
            ("", None),
        ] {
            assert_eq!(named(input).as_deref(), path, "{input}");
        }
    }
}
