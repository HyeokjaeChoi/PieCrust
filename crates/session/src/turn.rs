//! One prompt, one answer, on a plain stream. It stands in for a UI until one can connect.

use std::error::Error;
use std::io::{self, Write};

use piecrust_boundary::Start;
use piecrust_core::{Item, ItemId, Session, ToolState, Turn};
use tokio::task::spawn_blocking;

use crate::{Handle, open, told_to_stop};

/// Starts a session, runs one turn like [`one_turn`] and ends the session, all in order also when
/// this process is told to stop. Returns PieCrust's own words, to be shown now that nothing from
/// inside can follow, and whether all of the turn was written.
pub async fn one_session(
    start: Start,
    prompt: String,
    mut out: impl Write + Send + 'static,
) -> Result<(Vec<String>, io::Result<()>), Box<dyn Error>> {
    let stop = told_to_stop()?;
    tokio::pin!(stop);
    let started = tokio::select! {
        started = piecrust_boundary::start(start) => started,
        // What the start holds goes with it. The next one removes what this process cannot.
        () = &mut stop => return Err("stopped before the session began".into()),
    };
    let (handle, ended) = open(started.map_err(|refusal| refusal.to_string())?);
    let writer = handle.clone();
    let runtime = tokio::runtime::Handle::current();
    // Off the runtime: whoever reads the output may let the write wait for ever.
    let written = spawn_blocking(move || runtime.block_on(one_turn(&writer, prompt, &mut out)));
    let written = tokio::select! {
        written = written => written?,
        () = &mut stop => Err(io::Error::other("stopped before the turn was over")),
    };
    handle.end().await;
    ended.await?;
    let session = handle.session();
    let session = session.borrow();
    let own = session
        .transcript()
        .iter()
        .filter_map(|(_, item)| match item {
            Item::Announcement(text) => Some(text.as_str().to_owned()),
            _ => None,
        });
    Ok((own.collect(), written))
}

/// Sends a prompt and writes the conversation as it grows, until the session rests or is over.
/// PieCrust's own words are left out: on a plain stream pi could write the same. They stay in the
/// session, for the caller to show elsewhere.
pub async fn one_turn(handle: &Handle, prompt: String, out: &mut impl Write) -> io::Result<()> {
    let mut session = handle.session();
    let refused = |_| io::Error::other("the session takes no prompt now");
    handle.submit(prompt).await.map_err(refused)?;
    let mut written = Written::default();
    loop {
        // Copied first: the session waits while it is borrowed.
        let (more, over) = {
            let session = session.borrow_and_update();
            let over = matches!(session.turn(), Turn::Idle | Turn::Ended);
            (written.more(&session), over)
        };
        out.write_all(more.as_bytes())?;
        out.flush()?;
        if over || session.changed().await.is_err() {
            return Ok(());
        }
    }
}

/// How far the transcript has been written.
#[derive(Default)]
struct Written {
    /// The last item that is written to its end.
    done: Option<ItemId>,
    /// Bytes of the item after it.
    bytes: usize,
}

impl Written {
    /// What has come since the last call. An item that is still open holds back those after it.
    fn more(&mut self, session: &Session) -> String {
        let mut more = String::new();
        for (id, item) in session.transcript().iter() {
            if self.done.is_some_and(|done| id <= done) {
                continue;
            }
            let text = shown(item);
            // The finished text replaces the streamed one, and need not begin with it.
            more.push_str(text.get(self.bytes..).unwrap_or_default());
            if item.is_open() {
                self.bytes = text.len();
                break;
            }
            if !text.is_empty() {
                more.push('\n');
            }
            (self.done, self.bytes) = (Some(id), 0);
        }
        more
    }
}

/// Safe to write to a terminal: the session holds only text made for display.
fn shown(item: &Item) -> String {
    match item {
        Item::User(text) => format!("> {}", text.as_str()),
        Item::Answer(text, _) => text.as_str().to_owned(),
        Item::Tool(tool) if item.is_open() => String::new(),
        Item::Tool(tool) => {
            let result = match tool.state {
                ToolState::Succeeded => "",
                ToolState::Failed => " (failed)",
                ToolState::Requested | ToolState::Running | ToolState::Cut => " (no result)",
            };
            format!(
                "[{} {}]{result}\n{}",
                tool.name.as_str(),
                tool.input.as_str(),
                tool.output.as_str()
            )
        }
        Item::Thinking(..) | Item::Announcement(_) => String::new(),
        Item::HarnessStderr(text) => format!("! stderr of pi: {}", text.as_str()),
        Item::Dismissed(text) | Item::Notice(text) | Item::Problem(text) => {
            format!("! {}", text.as_str())
        }
    }
}
