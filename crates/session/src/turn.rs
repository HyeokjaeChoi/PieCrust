//! One prompt, one answer, on a plain stream. It stands in for a UI until one can connect, and
//! refuses whatever asks for an approval.

use std::io::{self, Write};

use piecrust_boundary::approvals::{Answer, Event, Ui};
use piecrust_core::{Item, ItemId, Session, ToolState, Turn};

use crate::Handle;

/// Sends a prompt and writes the conversation as it grows, until the session rests or is over.
/// PieCrust's own words are left out: on a plain stream pi could write the same. They stay in the
/// session, for the caller to show elsewhere.
pub async fn one_turn(handle: &Handle, prompt: String, out: &mut impl Write) -> io::Result<()> {
    let mut session = handle.session();
    let mut ui = handle.approvals().attach().await;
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
        if over {
            return Ok(());
        }
        // Ends with a change of the session, or when the session is gone.
        let changed = loop {
            tokio::select! {
                changed = session.changed() => break changed,
                Some(event) = ui.next() => out.write_all(refuse(&ui, event).await.as_bytes())?,
            }
        };
        if changed.is_err() {
            return Ok(());
        }
    }
}

/// Nobody can read a question here and answer it. Returns what to write about the event.
async fn refuse(ui: &Ui, event: Event) -> String {
    match event {
        Event::Asked(question) => {
            ui.answer(question.id, question.unknown, Answer::Deny).await;
            format!(
                "! refused, because nobody can be asked here: {}\n",
                question.what
            )
        }
        Event::Unknown(actions) => {
            let line = |(_, what)| format!("! nobody knows how this went: {what}\n");
            actions.into_iter().map(line).collect()
        }
        _ => String::new(),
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
