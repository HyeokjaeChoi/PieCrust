//! What can be asked for.
//!
//! [`Push`] and [`HostCommand`] are placeholders: the fields of section 2.5 of the master plan
//! and no checks. The modules that parse a push and a host command replace them with types that
//! only a successful parse makes. What the rest of this crate needs of such a type is `Clone`,
//! `Eq`, `Debug`, and the two functions here that turn it into the fields of a journal record
//! and back. The state machine never looks inside. It only adds up the size of the fields.

use std::time::Duration;

use crate::domain::Host;

/// The three kinds of thing that leave the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Push(Push),
    HostCommand(HostCommand),
    /// Open this host for the rest of the session.
    OpenHost(Host),
}

/// Placeholder. One branch of one repository, created or moved, and the size of the upload.
///
/// `policy::push::Push` of `m3/push-policy` can take its place: it has these five fields, the
/// traits, and the same two functions with the fields in this order. Then
/// [`Action::Push`] holds that one, the two arms below call them, and this struct goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    pub repository: String,
    pub branch: String,
    pub old: String,
    pub new: String,
    /// The size of the pack that waits to be sent. What is in it is not looked at.
    pub pack_bytes: u64,
}

/// Placeholder. One program, run once outside the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCommand {
    /// The absolute path that was found, and that is run.
    pub program: String,
    pub arguments: Vec<String>,
    pub directory: Directory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Directory {
    /// The root of the workspace.
    Workspace,
    /// An empty directory that the session process makes for this one run.
    Empty,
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

    /// What [`SIZE_LIMIT`](super::SIZE_LIMIT) limits. Empty fields take room too.
    pub(super) fn size(&self) -> usize {
        self.fields().iter().map(|field| field.len() + 1).sum()
    }

    /// Every field, in an order that [`from_fields`](Self::from_fields) reads back.
    pub(crate) fn fields(&self) -> Vec<String> {
        let of = |fields: &[&str]| fields.iter().map(|&field| field.to_owned()).collect();
        match self {
            Self::Push(push) => of(&[
                "push",
                &push.repository,
                &push.branch,
                &push.old,
                &push.new,
                &push.pack_bytes.to_string(),
            ]),
            Self::HostCommand(command) => {
                let directory = match command.directory {
                    Directory::Workspace => "in-workspace",
                    Directory::Empty => "in-empty",
                };
                let mut fields: Vec<String> = of(&["command", directory, &command.program]);
                fields.extend(command.arguments.iter().cloned());
                fields
            }
            Self::OpenHost(host) => of(&["host", &host.to_string()]),
        }
    }

    /// Nothing that `fields` could not have written. The caller compares.
    pub(crate) fn from_fields(fields: &[&str]) -> Option<Self> {
        Some(match *fields {
            ["push", repository, branch, old, new, pack_bytes] => Self::Push(Push {
                repository: repository.to_owned(),
                branch: branch.to_owned(),
                old: old.to_owned(),
                new: new.to_owned(),
                pack_bytes: pack_bytes.parse().ok()?,
            }),
            ["command", directory, program, ref arguments @ ..] => Self::HostCommand(HostCommand {
                program: program.to_owned(),
                arguments: arguments.iter().map(|&a| a.to_owned()).collect(),
                directory: match directory {
                    "in-workspace" => Directory::Workspace,
                    "in-empty" => Directory::Empty,
                    _ => return None,
                },
            }),
            ["host", host] => Self::OpenHost(Host::parse(host).ok()?),
            _ => return None,
        })
    }
}
