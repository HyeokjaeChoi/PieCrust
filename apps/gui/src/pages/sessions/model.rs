use std::time::{Duration, SystemTime};

use crate::shared::link::SessionEntry;

/// A line of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    /// The workspace of the entries below it, which this entry names.
    Workspace(usize),
    Entry(usize),
}

#[derive(Default)]
pub(crate) struct Sessions {
    /// Nothing until the list arrives.
    pub(super) entries: Option<Vec<SessionEntry>>,
    pub(super) lines: Vec<Line>,
    /// Counts the lists, so that rows know when they changed.
    pub(super) version: u32,
    /// When the list arrived. Ages count from here, so that a still window stays true.
    arrived: Option<SystemTime>,
}

impl Sessions {
    pub(crate) fn arrived(&mut self, entries: Vec<SessionEntry>, now: SystemTime) {
        self.lines = by_workspace(&entries);
        self.entries = Some(entries);
        self.version = self.version.wrapping_add(1);
        self.arrived = Some(now);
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
        let head = members.first().copied().map(Line::Workspace);
        head.into_iter().chain(members.into_iter().map(Line::Entry))
    });
    lines.collect()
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
