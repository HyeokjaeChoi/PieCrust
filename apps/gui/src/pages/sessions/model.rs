use std::time::{Duration, SystemTime};

use crate::shared::link::SessionEntry;

/// A line of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    /// The workspace of the entries below it, which this entry names.
    Workspace(usize),
    /// Below its workspace.
    Entry(usize),
    /// The only one of its workspace, so it names the workspace itself.
    Single(usize),
}

#[derive(Default)]
pub(crate) struct Sessions {
    /// Nothing until the list arrives.
    pub(super) entries: Option<Vec<SessionEntry>>,
    pub(super) lines: Vec<Line>,
    /// The entry of the session that the window shows.
    pub(super) open: Option<usize>,
    /// What the user asked for last, until it is there, and what came.
    asked: Option<String>,
    came: Option<String>,
    /// Counts the lists, so that rows know when they changed.
    pub(super) version: u32,
    /// When the list arrived. Ages count from here, so that a still window stays true.
    arrived: Option<SystemTime>,
}

impl Sessions {
    pub(crate) fn arrived(&mut self, entries: Vec<SessionEntry>, now: SystemTime) {
        self.lines = by_workspace(&entries);
        self.open = None;
        self.entries = Some(entries);
        self.version = self.version.wrapping_add(1);
        self.arrived = Some(now);
    }

    pub(crate) fn asked_for(&mut self, id: &str) {
        self.asked = Some(id.to_owned());
    }

    /// Another session is shown.
    pub(crate) fn attached(&mut self) {
        self.came = self.asked.take();
    }

    /// Finds the entry of the session with this workspace and first line. `Link` does not say
    /// which one it is, so two that look the same are told apart by what the user asked for, and
    /// otherwise not at all.
    pub(crate) fn mark(&mut self, workspace: &str, title: Option<&str>) {
        let entries = self.entries.iter().flatten().enumerate();
        let alike: Vec<(usize, &SessionEntry)> = entries
            .filter(|(_, entry)| {
                entry.workspace.as_str() == workspace && first_line(entry) == title
            })
            .collect();
        let open = match alike[..] {
            [(only, _)] => Some(only),
            _ => alike
                .iter()
                .find(|(_, entry)| Some(&entry.id) == self.came.as_ref())
                .map(|(at, _)| *at),
        };
        if self.open != open {
            self.open = open;
            self.version = self.version.wrapping_add(1);
        }
    }

    pub(super) fn entry(&self, at: usize) -> Option<&SessionEntry> {
        self.entries.as_ref()?.get(at)
    }

    pub(super) fn age(&self, entry: &SessionEntry) -> String {
        let now = self.arrived.unwrap_or(entry.last_used);
        age_text(now.duration_since(entry.last_used).unwrap_or_default())
    }
}

/// Workspaces in the order of their newest session, and their sessions as they came: newest
/// first.
fn by_workspace(entries: &[SessionEntry]) -> Vec<Line> {
    let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        let workspace = entry.workspace.as_str();
        match groups.iter_mut().find(|(name, _)| *name == workspace) {
            Some((_, members)) => members.push(at),
            None => groups.push((workspace, vec![at])),
        }
    }
    let lines = groups.into_iter().flat_map(|(_, members)| {
        let (head, line): (_, fn(usize) -> Line) = match members[..] {
            [_] => (None, Line::Single),
            _ => (members.first().copied().map(Line::Workspace), Line::Entry),
        };
        head.into_iter().chain(members.into_iter().map(line))
    });
    lines.collect()
}

/// What was asked first, which names a session.
pub(super) fn first_line(entry: &SessionEntry) -> Option<&str> {
    let mut lines = entry.first_prompt.as_str().lines();
    lines.find(|line| !line.trim().is_empty())
}

fn age_text(age: Duration) -> String {
    let minutes = age.as_secs() / 60;
    match minutes {
        0 => "방금".into(),
        1..60 => format!("{minutes}분 전"),
        60..1440 => format!("{}시간 전", minutes / 60),
        _ => format!("{}일 전", minutes / 1440),
    }
}
