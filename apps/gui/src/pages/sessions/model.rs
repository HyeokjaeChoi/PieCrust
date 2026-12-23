use std::time::{Duration, SystemTime};

use piecrust_client::SessionEntry;

/// A line of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    /// The workspace of the entries below it, which this entry names.
    Workspace(usize),
    /// Below its workspace.
    Entry(usize),
}

#[derive(Default)]
pub(crate) struct Sessions {
    /// Nothing until the list arrives.
    pub(super) entries: Option<Vec<SessionEntry>>,
    pub(super) lines: Vec<Line>,
    /// The list was asked for and is not here yet.
    pub(super) waits: bool,
    /// The id of the session that the window shows.
    pub(super) open: Option<String>,
    /// Counts the lists, so that rows know when they changed.
    pub(super) version: u32,
    /// When the list arrived. Ages count from here, so that a still window stays true.
    arrived: Option<SystemTime>,
}

impl Sessions {
    pub(crate) fn arrived(&mut self, entries: Vec<SessionEntry>, now: SystemTime) {
        self.lines = by_workspace(&entries);
        self.waits = false;
        self.entries = Some(entries);
        self.version = self.version.wrapping_add(1);
        self.arrived = Some(now);
    }

    pub(crate) fn requested(&mut self) {
        self.waits = true;
    }

    /// Something went wrong, perhaps the list.
    pub(crate) fn failed(&mut self) {
        self.waits = false;
    }

    /// The window shows the session with this id.
    pub(crate) fn mark(&mut self, id: Option<&str>) {
        if self.open.as_deref() != id {
            self.open = id.map(str::to_owned);
            self.version = self.version.wrapping_add(1);
        }
    }

    /// Sessions beside the open one in which something waits for the user's approval, as far as the
    /// last list knows.
    pub(crate) fn waiting(&self) -> usize {
        let others = self.entries.iter().flatten().filter(|entry| {
            entry.running && entry.approvals > 0 && self.open.as_deref() != Some(entry.id.as_str())
        });
        others.count()
    }

    pub(super) fn entry(&self, at: usize) -> Option<&SessionEntry> {
        self.entries.as_ref()?.get(at)
    }

    /// The folder of a workspace, or all of its path where another one has a folder of that name.
    pub(super) fn workspace_name<'a>(&self, workspace: &'a str) -> &'a str {
        let folder = |path: &'a str| path.rsplit(['/', '\\']).next().filter(|it| !it.is_empty());
        let name = folder(workspace).unwrap_or(workspace);
        let mut entries = self.entries.iter().flatten();
        let alike = entries.any(|entry| {
            let other = entry.workspace.as_str();
            other != workspace && other.rsplit(['/', '\\']).next() == Some(name)
        });
        if alike { workspace } else { name }
    }

    pub(super) fn age(&self, entry: &SessionEntry) -> String {
        let now = self.arrived.unwrap_or(SystemTime::UNIX_EPOCH);
        let now = now.duration_since(SystemTime::UNIX_EPOCH);
        let last_used = Duration::from_secs(entry.last_used);
        age_text(now.unwrap_or_default().saturating_sub(last_used))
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
        let head = members.first().copied().map(Line::Workspace);
        head.into_iter().chain(members.into_iter().map(Line::Entry))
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
