use std::time::{Duration, SystemTime};

use piecrust_client::{Command, Hit, Kept, SessionEntry, SessionId};
use piecrust_core::Text;
use piecrust_core::find::Words;

use crate::shared::kit::{PointerPress, TextEdit};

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
    /// The last try to read the list failed.
    pub(super) unread: bool,
    /// The id of the session that the window shows.
    pub(super) open: Option<String>,
    /// Something goes on in it. Of the others only their processes are known.
    pub(super) works: bool,
    /// Counts the lists, so that rows know when they changed.
    pub(super) version: u32,
    /// When the list arrived. Ages count from here, so that a still window stays true.
    arrived: Option<SystemTime>,
    /// What to look for, as it is typed.
    pub(super) field: TextEdit,
    looks_for: Option<String>,
    /// Only the sessions that were found are shown.
    found: Option<Found>,
    /// Said above the list until the next request.
    pub(super) note: Option<Text>,
    /// Of the session with this id, at this place.
    pub(super) menu: Option<(SessionId, PointerPress)>,
}

/// The answer to a search.
struct Found {
    typed: String,
    words: Words,
    hits: Vec<Hit>,
}

impl Sessions {
    pub(crate) fn arrived(&mut self, entries: Vec<SessionEntry>, now: SystemTime) {
        (self.waits, self.unread) = (false, false);
        self.entries = Some(entries);
        self.arrived = Some(now);
        self.arrange();
    }

    fn arrange(&mut self) {
        let entries = self.entries.as_deref().unwrap_or_default();
        let hits = self.found.as_ref().map(|found| &found.hits);
        let shown = |entry: &SessionEntry| {
            hits.is_none_or(|hits| hits.iter().any(|hit| hit.id == entry.id))
        };
        self.lines = by_workspace(entries, shown);
        self.version = self.version.wrapping_add(1);
    }

    pub(crate) fn requested(&mut self) {
        (self.waits, self.unread) = (true, false);
    }

    /// The list itself could not be read.
    pub(crate) fn not_read(&mut self) {
        self.unread = true;
    }

    /// Something went wrong, perhaps the list.
    pub(crate) fn failed(&mut self) {
        self.waits = false;
        self.looks_for = None;
    }

    pub(crate) fn tell(&mut self, note: Text) {
        self.note = Some(note);
    }

    /// What was said has done its work.
    pub(crate) fn go_on(&mut self) {
        self.note = None;
    }

    /// Something of the user's is on its way to the sessions that are kept.
    pub(crate) fn asked(&mut self, kept: &Kept) {
        self.note = match kept {
            Kept::Weigh(_) => Some(Text::new("지우면 무엇이 사라지는지 확인하는 중입니다")),
            Kept::Delete { .. } => Some(Text::new("세션을 지우는 중입니다")),
            Kept::Search(_) => Some(Text::new("찾는 중입니다")),
            Kept::Export { .. } => Some(Text::new("대화를 저장하는 중입니다")),
            Kept::Import { .. } => Some(Text::new("대화를 가져오는 중입니다")),
            Kept::Rename { .. } => None,
        };
    }

    /// Looks for what was typed. Nothing if it is already looked for, or found.
    pub(super) fn search(&mut self) -> Option<Command> {
        let typed = &self.field.text;
        let known = self.found.as_ref().map(|found| &found.typed);
        if Words::new(typed).is_none() || [self.looks_for.as_ref(), known].contains(&Some(typed)) {
            return None;
        }
        self.looks_for = Some(typed.clone());
        Some(Command::Kept(Kept::Search(typed.clone())))
    }

    /// The field has changed. Without a word in it all sessions are there again.
    pub(super) fn typed(&mut self) {
        if self.field.text.is_empty() {
            (self.found, self.looks_for, self.note) = (None, None, None);
            self.arrange();
        }
    }

    /// Where the words are. Late answers are to words that nobody looks for any more.
    pub(crate) fn found(&mut self, typed: &str, hits: Vec<Hit>, unread: u32) {
        let Some(words) = Words::new(typed).filter(|_| self.looks_for.as_deref() == Some(typed))
        else {
            return;
        };
        self.looks_for = None;
        self.note = match (unread, hits.len()) {
            (0, 0) => Some(Text::new("맞는 세션이 없습니다")),
            (0, _) => None,
            // What the search found comes first, which is nothing.
            (_, 0) => Some(Text::new(&format!(
                "맞는 세션이 없습니다. 세션 {unread}개는 끝까지 찾아보지 못했습니다"
            ))),
            _ => Some(Text::new(&format!(
                "세션 {unread}개는 끝까지 찾아보지 못했습니다"
            ))),
        };
        self.found = Some(Found {
            typed: typed.to_owned(),
            words,
            hits,
        });
        self.arrange();
    }

    /// The words that brought this session up, and the line with them, if it is not the name.
    pub(super) fn hit(&self, id: &SessionId) -> Option<(&Words, Option<&Text>)> {
        let found = self.found.as_ref()?;
        let hit = found.hits.iter().find(|hit| hit.id == *id)?;
        Some((&found.words, hit.line.as_ref()))
    }

    /// The words to look for in the conversation of this session, if it was found by them.
    pub(crate) fn words(&self, id: &str) -> Option<String> {
        let found = self.found.as_ref()?;
        let mut hits = found.hits.iter();
        hits.any(|hit| hit.id.as_str() == id && hit.line.is_some())
            .then(|| found.typed.clone())
    }

    /// Whether the list has come.
    pub(crate) fn listed(&self) -> bool {
        self.entries.is_some()
    }

    /// The first prompt or the name of the user. Empty if there is neither, nothing if the list
    /// does not have the session.
    pub(crate) fn title(&self, id: &str) -> Option<String> {
        let mut entries = self.entries.iter().flatten();
        entries
            .find(|entry| entry.id.as_str() == id)
            .map(|entry| entry.title().into_owned())
    }

    pub(crate) fn close_menu(&mut self) {
        self.menu = None;
    }

    /// The window shows the session with this id, in which something goes on or nothing.
    pub(crate) fn mark(&mut self, id: Option<&str>, works: bool) {
        if self.open.as_deref() != id || self.works != works {
            self.open = id.map(str::to_owned);
            self.works = works;
            self.version = self.version.wrapping_add(1);
        }
    }

    /// The last list.
    pub(crate) fn entries(&self) -> &[SessionEntry] {
        self.entries.as_deref().unwrap_or_default()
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
fn by_workspace(entries: &[SessionEntry], shown: impl Fn(&SessionEntry) -> bool) -> Vec<Line> {
    let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
    for (at, entry) in entries.iter().enumerate().filter(|(_, entry)| shown(entry)) {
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

pub(crate) fn age_text(age: Duration) -> String {
    let minutes = age.as_secs() / 60;
    match minutes {
        0 => "방금".into(),
        1..60 => format!("{minutes}분 전"),
        60..1440 => format!("{}시간 전", minutes / 60),
        _ => format!("{}일 전", minutes / 1440),
    }
}
