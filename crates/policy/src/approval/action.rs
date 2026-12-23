//! What can be asked for.
//!
//! [`Push`] and [`HostCommand`] are placeholders: the fields of section 2.5 of the master plan
//! and no checks. The modules that parse a push and a host command replace them with types that
//! only a successful parse makes. What the rest of this crate needs of such a type is `Clone`,
//! `Eq`, `Debug`, and the two functions here that turn it into the fields of a journal record
//! and back. The state machine never looks inside.

use crate::domain::Host;

/// The three kinds of thing that leave the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Push(Push),
    HostCommand(HostCommand),
    /// Open this host for the rest of the session.
    OpenHost(Host),
}

/// Placeholder. One branch of one repository, created or moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    pub repository: String,
    pub branch: String,
    pub old: String,
    pub new: String,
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
    /// Every field, in an order that [`from_fields`](Self::from_fields) reads back.
    pub(crate) fn fields(&self) -> Vec<String> {
        let of = |fields: &[&str]| fields.iter().map(|&field| field.to_owned()).collect();
        match self {
            Self::Push(push) => of(&["push", &push.repository, &push.branch, &push.old, &push.new]),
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
            ["push", repository, branch, old, new] => Self::Push(Push {
                repository: repository.to_owned(),
                branch: branch.to_owned(),
                old: old.to_owned(),
                new: new.to_owned(),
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
