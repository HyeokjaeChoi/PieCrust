//! The list of sessions to pick from, and a new one before them. Words are looked for in all of
//! them, and the picked one is named, exported or deleted. A conversation of another tool is
//! imported from a file whose path the user writes.

use std::time::SystemTime;

use crossterm::event::KeyEvent;
use piecrust_client::{Command, Hit, Kept, Open, SessionEntry, SessionId, export_name};
use piecrust_core::Text;
use piecrust_core::find::Words;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::shared::draft::Draft;
use crate::shared::keys::Key;
use crate::shared::text::{age, indent, mark, paint, paint_clipped, paint_path, row};
use crate::shared::{Place, Reply, keys, theme};

/// Rows of one entry: what was asked, and where, when and whether it runs. The line that was
/// found is one more.
const ENTRY_ROWS: usize = 3;

#[derive(Default)]
pub(crate) struct Sessions {
    /// Nothing until the list arrives.
    entries: Option<Vec<SessionEntry>>,
    /// The list was asked for and is not here yet.
    waits: bool,
    /// 0 is the new session, and the entries come after it. While something is looked for there
    /// is no new session.
    picked: usize,
    /// When the list arrived. Ages count from here, so that a still screen stays true.
    arrived: Option<SystemTime>,
    /// Entries that the screen holds.
    fit: usize,
    /// What to look for, as it is typed.
    field: Draft,
    looks_for: Option<String>,
    found: Option<Hits>,
    does: Does,
    /// The session whose export was asked for before the list was here.
    exports: Option<String>,
}

/// The answer to a search. Only these sessions are shown.
struct Hits {
    typed: String,
    hits: Vec<Hit>,
    unread: u32,
}

/// What the keys do.
#[derive(Default)]
enum Does {
    /// They pick a session and write what to look for.
    #[default]
    Pick,
    /// They pick what to do with the picked one.
    Choose(Action),
    Name(Draft),
    /// They write where the conversation of the picked one goes.
    Export(Draft),
    /// They write which file makes a new session of this workspace.
    Import(Draft, String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Rename,
    Export,
    Delete,
}

/// As they stand beside each other.
const CHOICES: [(Action, &str); 3] = [
    (Action::Rename, "이름 바꾸기"),
    (Action::Export, "내보내기"),
    (Action::Delete, "세션 지우기"),
];

impl Sessions {
    pub(crate) fn requested(&mut self) {
        self.waits = true;
    }

    /// The mark stays on its session. At first it is on the open one.
    pub(crate) fn arrived(
        &mut self,
        entries: Vec<SessionEntry>,
        now: SystemTime,
        open: Option<&str>,
    ) {
        let picked = self.entry().map(|entry| entry.id.to_string());
        let first = self.entries.replace(entries).is_none();
        let shown = self.shown();
        let place = |id: Option<&str>| {
            let is = |(entry, _): &(&SessionEntry, _)| Some(entry.id.as_str()) == id;
            shown.iter().position(is).map(|at| at + 1)
        };
        let stays = place(picked.as_deref());
        let to = if first {
            place(open).unwrap_or(1)
        } else {
            // It is gone: the one that came after it.
            stays.unwrap_or(self.picked)
        };
        self.picked = to.min(shown.len());
        // The field for a file to import is about no session of the list.
        if stays.is_none() && !matches!(self.does, Does::Import(..)) {
            self.does = Does::Pick;
        }
        self.waits = false;
        self.arrived = Some(now);
        if let Some(id) = self.exports.take()
            && let Some(at) = self
                .shown()
                .iter()
                .position(|(entry, _)| entry.id.as_str() == id)
        {
            self.picked = at + 1;
            self.begin_export();
        }
    }

    /// Asks where the conversation of this session goes, as soon as the list is here.
    pub(crate) fn export(&mut self, id: &str) {
        self.exports = Some(id.to_owned());
    }

    /// Asks which file makes a new session of this workspace.
    pub(crate) fn import(&mut self, workspace: String) {
        self.does = Does::Import(Draft::default(), workspace);
    }

    fn begin_export(&mut self) {
        let Some(entry) = self.entry() else {
            return;
        };
        let mut file = Draft::default();
        file.insert_line(&format!("~/{}", export_name(&entry.title())));
        self.does = Does::Export(file);
    }

    /// Something went wrong.
    pub(crate) fn failed(&mut self) {
        self.waits = false;
        self.looks_for = None;
    }

    /// The next list begins at the open session again, with nothing to look for.
    pub(crate) fn closed(&mut self) {
        *self = Self::default();
    }

    /// Where the words are. Late answers are to words that nobody looks for any more.
    pub(crate) fn found(&mut self, typed: &str, hits: Vec<Hit>, unread: u32) {
        if self.looks_for.as_deref() != Some(typed) {
            return;
        }
        self.looks_for = None;
        self.does = Does::Pick;
        self.found = Some(Hits {
            typed: typed.to_owned(),
            hits,
            unread,
        });
        self.picked = self.shown().len().min(1);
    }

    /// The words in the conversation of the picked session, if it was found by them.
    pub(crate) fn words(&self) -> Option<String> {
        let found = self.found.as_ref()?;
        let (_, line) = *self.shown().get(self.picked.checked_sub(1)?)?;
        line.map(|_| found.typed.clone())
    }

    pub(crate) fn title(&self, id: &SessionId) -> Option<String> {
        let mut entries = self.entries.iter().flatten();
        entries.find(|entry| entry.id == *id).map(title)
    }

    /// The sessions on the screen, with the line that was found.
    fn shown(&self) -> Vec<(&SessionEntry, Option<&Text>)> {
        let entries = self.entries.as_deref().unwrap_or_default();
        let Some(found) = &self.found else {
            return entries.iter().map(|entry| (entry, None)).collect();
        };
        let entry = |hit: &Hit| entries.iter().find(|entry| entry.id == hit.id);
        let hits = found.hits.iter();
        hits.filter_map(|hit| Some((entry(hit)?, hit.line.as_ref())))
            .collect()
    }

    fn entry(&self) -> Option<&SessionEntry> {
        let at = self.picked.checked_sub(1)?;
        self.shown().get(at).map(|(entry, _)| *entry)
    }

    /// Whether Enter looks for what was typed.
    fn is_new_search(&self) -> bool {
        let searched = self.found.as_ref().map(|found| found.typed.as_str());
        Words::new(self.field.text()).is_some() && searched != Some(self.field.text())
    }

    pub(crate) fn hints(&self) -> Vec<Key> {
        match self.does {
            Does::Name(_) => {
                return vec![keys::ENTER.to("이름 저장"), keys::ESCAPE.to("그대로 두기")];
            }
            Does::Export(_) => {
                return vec![keys::ENTER.to("저장"), keys::ESCAPE.to("그만두기")];
            }
            Does::Import(..) => {
                return vec![keys::ENTER.to("가져오기"), keys::ESCAPE.to("그만두기")];
            }
            Does::Choose(_) => {
                return vec![
                    keys::ENTER.to("고르기"),
                    keys::LEFT,
                    keys::RIGHT,
                    keys::ESCAPE.to("그대로 두기"),
                ];
            }
            Does::Pick => {}
        }
        let mut hints = vec![keys::ENTER.to(if self.is_new_search() {
            "찾기"
        } else if self.picked == 0 {
            "새로 시작하기"
        } else {
            "이어서 하기"
        })];
        if self.picked > 0 {
            hints.push(keys::ACTIONS);
        }
        hints.extend([keys::UP.to("이전"), keys::DOWN.to("다음")]);
        hints.push(keys::ESCAPE.to(if self.field.text().is_empty() {
            "돌아가기"
        } else {
            "모두 보기"
        }));
        hints.push(keys::REPAINT.to("다시 읽기"));
        hints
    }

    /// Where the mark is in the list.
    pub(crate) fn position(&self) -> String {
        match (self.shown().len(), self.picked) {
            (0, _) => String::new(),
            (count, 0) => format!("{count}개"),
            (count, picked) => format!("{count}개 중 {picked}번째"),
        }
    }

    pub(crate) fn paste(&mut self, pasted: &str) -> Reply {
        match &mut self.does {
            Does::Name(field) | Does::Export(field) | Does::Import(field, _) => {
                field.insert_line(pasted);
            }
            Does::Choose(_) => return Reply::Nothing,
            Does::Pick => self.field.insert_line(pasted),
        }
        Reply::Redraw
    }

    pub(crate) fn key(&mut self, key: &KeyEvent) -> Reply {
        match &mut self.does {
            Does::Name(name) => {
                if keys::ENTER.is(key) {
                    let name = name.text().to_owned();
                    self.does = Does::Pick;
                    return self.keep(|id| Kept::Rename { id, name });
                }
                if keys::ESCAPE.is(key) {
                    self.does = Does::Pick;
                    return Reply::Redraw;
                }
                return Reply::redraw_if(name.line_key(key));
            }
            Does::Export(file) => {
                if keys::ENTER.is(key) {
                    let file = file.text().trim().to_owned();
                    self.does = Does::Pick;
                    return self.keep(|id| Kept::Export { id, file });
                }
                if keys::ESCAPE.is(key) {
                    self.does = Does::Pick;
                    return Reply::Redraw;
                }
                return Reply::redraw_if(file.line_key(key));
            }
            Does::Import(file, workspace) => {
                if keys::ENTER.is(key) {
                    let file = file.text().trim().to_owned();
                    if file.is_empty() {
                        return Reply::Nothing;
                    }
                    let workspace = std::mem::take(workspace);
                    self.does = Does::Pick;
                    return Reply::Send(Command::Kept(Kept::Import { workspace, file }));
                }
                if keys::ESCAPE.is(key) {
                    self.does = Does::Pick;
                    return Reply::Redraw;
                }
                return Reply::redraw_if(file.line_key(key));
            }
            Does::Choose(action) => {
                let action = *action;
                if keys::ENTER.is(key) {
                    match action {
                        Action::Delete => {
                            self.does = Does::Pick;
                            return self.keep(Kept::Weigh);
                        }
                        Action::Export => self.begin_export(),
                        Action::Rename => {
                            let mut name = Draft::default();
                            name.insert_line(&self.entry().map(title).unwrap_or_default());
                            self.does = Does::Name(name);
                        }
                    }
                } else if keys::LEFT.is(key) || keys::RIGHT.is(key) {
                    let at = CHOICES.iter().position(|(choice, _)| *choice == action);
                    let at = at.unwrap_or(0);
                    let to = if keys::RIGHT.is(key) {
                        at + 1
                    } else {
                        at.saturating_sub(1)
                    };
                    let to = CHOICES.get(to).map_or(action, |(choice, _)| *choice);
                    self.does = Does::Choose(to);
                } else if keys::ESCAPE.is(key) || keys::ACTIONS.is(key) {
                    self.does = Does::Pick;
                } else {
                    return Reply::Nothing;
                }
                return Reply::Redraw;
            }
            Does::Pick => {}
        }
        let last = self.shown().len();
        let picked = if keys::UP.is(key) {
            self.picked.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            self.picked + 1
        } else if keys::PAGE_UP.is(key) {
            self.picked.saturating_sub(self.fit)
        } else if keys::PAGE_DOWN.is(key) {
            self.picked + self.fit
        } else if keys::ENTER.is(key) {
            return self.enter();
        } else if keys::ACTIONS.is(key) && self.entry().is_some() {
            self.does = Does::Choose(Action::Rename);
            return Reply::Redraw;
        } else if keys::SESSIONS.is(key) || keys::ESCAPE.is(key) && self.field.text().is_empty() {
            return Reply::Leave;
        } else {
            if keys::ESCAPE.is(key) {
                self.field.clear();
            } else if !self.field.line_key(key) {
                return Reply::Nothing;
            }
            if self.field.text().is_empty() {
                self.show_all();
            }
            return Reply::Redraw;
        };
        let least = usize::from(self.found.is_some());
        let picked = picked.max(least).min(last);
        let moved = picked != self.picked;
        self.picked = picked;
        Reply::redraw_if(moved)
    }

    fn keep(&self, kept: impl FnOnce(SessionId) -> Kept) -> Reply {
        let id = self.entry().map(|entry| entry.id.clone());
        id.map_or(Reply::Redraw, |id| Reply::Send(Command::Kept(kept(id))))
    }

    fn enter(&mut self) -> Reply {
        if self.is_new_search() {
            let typed = self.field.text().to_owned();
            if self.looks_for.as_ref() == Some(&typed) {
                return Reply::Nothing;
            }
            self.looks_for = Some(typed.clone());
            return Reply::Send(Command::Kept(Kept::Search(typed)));
        }
        match self.entry() {
            Some(entry) => {
                let id = entry.id.as_str().to_owned();
                Reply::Send(Command::Open(Open::Existing(id)))
            }
            None if self.found.is_none() => Reply::Go(Place::New),
            None => Reply::Nothing,
        }
    }

    /// The mark stays on its session.
    fn show_all(&mut self) {
        let picked = self.entry().map(|entry| entry.id.clone());
        (self.found, self.looks_for) = (None, None);
        let is = |(entry, _): &(&SessionEntry, _)| Some(&entry.id) == picked.as_ref();
        self.picked = self.shown().iter().position(is).map_or(0, |at| at + 1);
    }

    /// `folder` is where a new session would start, and `open` the session of this UI.
    pub(crate) fn draw(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        folder: Option<&str>,
        // The session that is open here, and whether its run goes on.
        open: Option<(&str, bool)>,
    ) {
        let place = row(area, 0);
        let field = indent(place, theme::INDENT);
        if let Does::Import(file, _) = &self.does {
            paint(frame.buffer_mut(), place, "+", theme::USER);
            file.draw_line(frame, field, "Claude Code·Codex의 .jsonl 파일 경로");
        } else {
            paint(frame.buffer_mut(), place, keys::FIND.label, theme::USER);
            self.field
                .draw_line(frame, field, "모든 세션의 이름과 대화에서 찾을 말");
        }
        let entry_rows = ENTRY_ROWS + usize::from(self.found.is_some());
        self.fit = (usize::from(area.height.saturating_sub(1)) / entry_rows).max(1);
        let fit = self.fit;
        let shown = self.shown();
        let words = self.found.as_ref().map(|found| &*found.typed);
        let words = words.and_then(Words::new);
        // Whole screens of entries, so that the list stands still while the mark moves.
        let least = usize::from(self.found.is_some());
        let first = self.picked.saturating_sub(least) / fit * fit + least;
        for at in (first..=shown.len()).take(fit) {
            let top = (at - first) * entry_rows + 2;
            let place = |line| indent(row(area, top + line), theme::INDENT);
            let picked = at == self.picked;
            let buffer = frame.buffer_mut();
            if picked {
                for line in top..top + entry_rows - 1 {
                    paint(buffer, row(area, line), theme::PICKED, theme::ACCENT);
                }
            }
            let style = if picked { theme::STRONG } else { theme::PLAIN };
            let entry = at.checked_sub(1).and_then(|at| shown.get(at));
            let Some((entry, line)) = entry else {
                paint_clipped(buffer, place(0), "+ 새 세션", style);
                let folder = folder.unwrap_or("폴더에서 piecrust를 실행하면 거기서 시작합니다");
                paint_path(buffer, place(1), folder, theme::QUIET);
                continue;
            };
            if let Some(words) = &words {
                let line = line.map_or("이름에 있습니다", Text::as_str);
                paint_clipped(buffer, place(1), line, theme::QUIET);
                mark(buffer, place(1), line, 0..line.len(), words);
            }
            let about = place(entry_rows - 2);
            match &self.does {
                Does::Choose(action) if picked => draw_choice(buffer, about, *action),
                Does::Export(_) if picked => {
                    // A narrow terminal cuts the end off, so the warning comes first.
                    let warning = "비밀이 들어 있을 수 있습니다. 새 파일에만 저장합니다";
                    paint_clipped(buffer, about, warning, theme::BUSY);
                }
                _ => {
                    let age = age(self.arrived, entry.last_used);
                    let works =
                        open.and_then(|(id, works)| (id == entry.id.as_str()).then_some(works));
                    draw_state(buffer, about, entry, works, &age);
                }
            }
            match &self.does {
                // The cursor goes there.
                Does::Name(name) if picked => {
                    name.draw_line(frame, place(0), "비워 두면 첫 메시지가 이름이 됩니다");
                }
                Does::Export(file) if picked => {
                    file.draw_line(frame, place(0), "저장할 파일의 경로");
                }
                _ => {
                    paint_clipped(buffer, place(0), &title(entry), style);
                }
            }
        }
        let note = match (&self.entries, &self.found) {
            _ if matches!(self.does, Does::Import(..)) => {
                "도구는 다시 실행하지 않고, 읽기만 합니다".to_owned()
            }
            _ if self.looks_for.is_some() => "찾는 중입니다".to_owned(),
            (Some(_), Some(found)) if found.unread > 0 => {
                // The result comes first.
                let none = shown.is_empty().then_some("맞는 세션이 없습니다. ");
                let none = none.unwrap_or_default();
                format!("{none}세션 {}개는 끝까지 찾아보지 못했습니다", found.unread)
            }
            (Some(_), Some(_)) if shown.is_empty() => "맞는 세션이 없습니다".to_owned(),
            _ if !shown.is_empty() || self.found.is_some() => String::new(),
            _ if self.waits => "세션 목록을 불러오는 중입니다".to_owned(),
            (Some(_), _) => "저장된 세션이 없습니다".to_owned(),
            (None, _) => "세션 목록을 읽지 못했습니다. Ctrl+L로 다시 읽으세요".to_owned(),
        };
        let below = indent(row(area, 1), theme::INDENT);
        paint_clipped(frame.buffer_mut(), below, &note, theme::BUSY);
    }
}

fn title(entry: &SessionEntry) -> String {
    match entry.title() {
        title if title.is_empty() => "(빈 대화)".to_owned(),
        title => title.into_owned(),
    }
}

fn draw_choice(buffer: &mut Buffer, area: Rect, action: Action) {
    let mut x = area.x;
    for (choice, words) in CHOICES {
        let (sign, style) = if choice == action {
            (theme::PROMPT, theme::ACCENT)
        } else {
            (" ", theme::QUIET)
        };
        let words = format!("{sign} {words}");
        x = paint(buffer, indent(area, x - area.x), &words, style) + theme::HINT_GAP;
    }
}

/// `open` is there for the session that is open here, and says whether its run goes on. Of
/// another one nobody here knows that, only that its process lives.
fn draw_state(
    buffer: &mut Buffer,
    area: Rect,
    entry: &SessionEntry,
    open: Option<bool>,
    age: &str,
) {
    let waiting = format!("승인 대기 {}", entry.approvals);
    let (state, style) = match entry.running {
        true if entry.approvals > 0 => (waiting.as_str(), theme::BUSY),
        true if open == Some(true) => ("실행 중", theme::GOOD),
        true if open.is_some() => ("", theme::QUIET),
        true => ("열려 있음", theme::QUIET),
        false => ("끝남", theme::QUIET),
    };
    let rest = |x: u16| indent(area, x - area.x);
    let mut x = paint(buffer, area, state, style);
    if open.is_some() {
        if !state.is_empty() {
            x = paint(buffer, rest(x), " · ", theme::QUIET);
        }
        x = paint(buffer, rest(x), "지금 열린 세션", theme::ACCENT);
    }
    let about = format!(" · {age} · ");
    x = paint(buffer, rest(x), &about, theme::QUIET);
    if let Some(branch) = &entry.branch {
        x = paint(buffer, rest(x), branch.as_str(), theme::QUIET);
        x = paint(buffer, rest(x), " · ", theme::QUIET);
    }
    paint_path(buffer, rest(x), entry.workspace.as_str(), theme::QUIET);
}
