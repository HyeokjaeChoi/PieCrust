//! What can be asked for.
//!
//! The modules that parse a push and a host command make their types. The state machine never
//! looks inside. It only adds up the size of the fields, and writes them to the journal.

use std::time::Duration;

use crate::domain::Host;
use crate::host_command::HostCommand;
use crate::push::Push;

/// The three kinds of thing that leave the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Push(Push),
    HostCommand(HostCommand),
    /// Open this host for the rest of the session.
    OpenHost(Host),
}

impl Action {
    /// How long a question about this takes no approval once it is on a screen, see
    /// [`Effect::Show`](super::Effect::Show). A host command can do the most, and has the most
    /// to read.
    pub fn hold(&self) -> Duration {
        match self {
            Self::Push(_) | Self::OpenHost(_) => Duration::from_secs(1),
            Self::HostCommand(_) => Duration::from_secs(2),
        }
    }

    /// What [`SIZE_LIMIT`](super::SIZE_LIMIT) limits: every field, and what else the question
    /// shows of the action. Empty fields take room too.
    pub(super) fn size(&self) -> usize {
        let mut shown = self.fields();
        if let Self::HostCommand(command) = self {
            shown.extend(command.ways_out().iter().map(|way| way.real.clone()));
        }
        shown.iter().map(|text| text.len() + 1).sum()
    }

    /// Every field, in an order that [`from_fields`](Self::from_fields) reads back.
    pub(crate) fn fields(&self) -> Vec<String> {
        let of = |fields: &[&str]| fields.iter().map(|&field| field.to_owned()).collect();
        match self {
            Self::Push(push) => {
                let mut fields: Vec<String> = of(&["push"]);
                fields.extend(push.fields());
                fields
            }
            Self::HostCommand(command) => {
                let mut fields: Vec<String> = of(&["command"]);
                fields.extend(command.fields());
                fields
            }
            Self::OpenHost(host) => of(&["host", &host.to_string()]),
        }
    }

    /// Nothing that `fields` could not have written. The caller compares.
    pub(crate) fn from_fields(fields: &[&str]) -> Option<Self> {
        Some(match *fields {
            ["push", repository, branch, old, new, pack_bytes] => {
                let fields = [repository, branch, old, new, pack_bytes];
                Self::Push(Push::from_fields(fields)?)
            }
            ["command", ref fields @ ..] => Self::HostCommand(HostCommand::from_fields(fields)?),
            ["host", host] => Self::OpenHost(Host::parse(host).ok()?),
            _ => return None,
        })
    }
}
