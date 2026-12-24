//! What both UIs show of the servers in the sandbox, and how one gets to the user's own browser.

use std::process::{Command, Stdio};
use std::thread;

use piecrust_core::{Event, Item};
use piecrust_protocol::servers::{Server, could_not_listen};

use crate::Update;

/// The servers of the open session.
#[derive(Debug, Default)]
pub struct Servers {
    list: Vec<Server>,
    hint: Option<&'static str>,
}

impl Servers {
    /// Call it with each update.
    pub fn take(&mut self, update: &Update) {
        match update {
            Update::Attached { session, .. } => {
                let items = session.transcript().iter().rev().map(|(_, item)| item);
                let mut since = items.take_while(|item| !matches!(item, Item::User(_)));
                *self = Self {
                    list: Vec::new(),
                    hint: since.find_map(|item| match item {
                        Item::Tool(tool) => could_not_listen(tool.output.as_str()),
                        _ => None,
                    }),
                };
            }
            Update::Servers(servers) => self.list.clone_from(servers),
            Update::Event(Event::UserMessage(_)) => self.hint = None,
            Update::Event(
                Event::ToolOutput { output, .. } | Event::ToolFinished { output, .. },
            ) => {
                self.hint = self.hint.or_else(|| could_not_listen(output.as_str()));
            }
            // Every offer ends with the session.
            Update::Event(Event::HarnessExited) | Update::OtherBuild => *self = Self::default(),
            _ => {}
        }
    }

    pub fn list(&self) -> &[Server] {
        &self.list
    }

    /// What to say below the list if a program could not start its server since the last prompt.
    pub fn hint(&self) -> Option<&'static str> {
        self.hint
    }

    /// Whether one runs.
    pub fn any_runs(&self) -> bool {
        self.list.iter().any(|server| server.running)
    }
}

/// Shows an address of the web in the user's own browser. **Only the user may cause this.** It
/// returns before the browser has done anything.
pub fn open_address(address: &str) -> Result<(), String> {
    if !(address.starts_with("http://") || address.starts_with("https://")) {
        return Err("웹 주소가 아닙니다".to_owned());
    }
    let program = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "/usr/bin/xdg-open"
    };
    #[expect(
        clippy::disallowed_methods,
        reason = "a program of the system, with one argument that is no option"
    )]
    let mut command = Command::new(program);
    command
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut opening = command
        .spawn()
        .map_err(|error| format!("브라우저를 열지 못했습니다: {error}"))?;
    // On Linux it may last as long as the browser.
    thread::spawn(move || opening.wait());
    Ok(())
}
