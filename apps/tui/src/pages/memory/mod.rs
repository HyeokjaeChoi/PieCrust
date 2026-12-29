//! The notes that the user keeps for the workspace, and what the agent proposes in this session.
//!
//! A note stands behind a line, so that it cannot look like words of ours. Nothing is picked when
//! the page opens, what is picked stays picked by its text, and a key counts only for what is on
//! the screen and has not just moved there.

use std::collections::BTreeSet;
use std::ops::Range;
use std::time::{Duration, Instant};

use crossterm::event::KeyEvent;
use piecrust_client::memory::{self, Memory, Proposals, Remember, Steady};
use piecrust_client::{Ask, Command, Found, SessionEntry, SessionId, Yes};
use piecrust_core::{Session, Source, Sourced, Text};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, keys, theme};

const UNREAD: &str = "끝까지 읽어야 저장할 수 있습니다. PgDn으로 넘기세요";

pub(crate) const ENTRY: Entry = Entry {
    names: ["기억", "memory"],
    key: None,
    about: "다음 세션에도 알려 줄 것",
    does: Does::Open(|| Box::<Page>::default()),
};

/// What is picked, by its text, so that a list that changed does not move the mark to another.
#[derive(Clone, PartialEq, Eq)]
enum Pick {
    Kept(Text),
    Proposed(Text),
}

#[derive(Default)]
struct Page {
    /// All the notes, as last read.
    found: Option<Result<Memory, Text>>,
    /// Why what was asked last did not happen. The notes stay on the screen.
    problem: Option<Text>,
    forgot: bool,
    /// The titles of the sessions, once they are here.
    titles: Option<Vec<(SessionId, String)>>,
    /// The proposals that the user has put away in this session.
    put_away: BTreeSet<String>,
    /// What can be picked, as last drawn.
    drawn: Vec<Pick>,
    picked: Option<Pick>,
    /// The first and the last row of what is picked, as last drawn.
    span: Option<(usize, usize)>,
    /// The mark has moved, so the next frame goes to it.
    follows: bool,
    scroll: Scroll,
    steady: Steady,
    /// The first time that the app told, and how long after it the last one was.
    born: Option<Instant>,
    now: Duration,
    /// When the key was pressed that comes next.
    pressed: Duration,
}

struct Line {
    words: String,
    style: Style,
    of: Option<Pick>,
    /// Behind a line, as what the agent or a session wrote.
    quoted: bool,
}

fn line(words: impl Into<String>, style: Style) -> Line {
    Line {
        words: words.into(),
        style,
        of: None,
        quoted: false,
    }
}

/// A note with what is said below it.
fn note(lines: &mut Vec<Line>, of: &Pick, text: &Text, below: String) {
    let of = Some(of.clone());
    lines.push(Line {
        of: of.clone(),
        quoted: true,
        ..line(text.as_str(), theme::PLAIN)
    });
    lines.push(Line {
        of,
        ..line(below, theme::QUIET)
    });
}

impl Page {
    fn memory(&self) -> Option<&Memory> {
        self.found.as_ref().and_then(|found| found.as_ref().ok())
    }

    fn session(&self, id: &SessionId) -> Option<&str> {
        let titles = self.titles.as_ref()?;
        let title = titles.iter().find(|(other, _)| other == id);
        Some(title.map_or(memory::DELETED_SESSION, |(_, title)| title))
    }

    fn lines(&self, proposals: &Proposals) -> Vec<Line> {
        let quiet = |words: &str| line(words, theme::QUIET);
        let plain = |words: &str| line(words, theme::PLAIN);
        let mut lines = vec![line("저장한 기억", theme::STRONG), quiet(memory::KEPT_ARE)];
        match &self.found {
            None => lines.push(quiet("기억을 읽는 중입니다")),
            Some(Err(why)) => lines.push(plain(why.as_str())),
            Some(Ok(memory)) => {
                for entry in &memory.entries {
                    let pick = Pick::Kept(entry.text.clone());
                    let day = memory::day(entry.kept);
                    let title = self.session(&entry.session);
                    let title = title.map(|title| format!(" · {title}"));
                    let below = format!("{day}{}", title.unwrap_or_default());
                    note(&mut lines, &pick, &entry.text, below);
                }
                if memory.entries.is_empty() {
                    lines.push(plain("저장한 기억이 없습니다"));
                }
                lines.push(quiet(&memory::room(memory)));
            }
        }
        lines.push(plain(""));
        lines.push(line("이번 세션의 제안", theme::STRONG));
        lines.push(quiet(Proposals::SOURCE.label()));
        lines.push(line(memory::WARNING, theme::BUSY));
        for proposal in &proposals.shown {
            let pick = Pick::Proposed(proposal.text.clone());
            let below = if proposal.kept {
                "저장됨"
            } else {
                "저장 전"
            };
            note(&mut lines, &pick, &proposal.text, below.to_owned());
        }
        if proposals.shown.is_empty() {
            lines.push(plain("에이전트가 제안한 것이 없습니다"));
        }
        if proposals.more > 0 {
            lines.push(quiet(&memory::waiting(proposals.more)));
        }
        lines
    }

    /// The kept note that is picked.
    fn picked_kept(&self) -> Option<(Text, SessionId)> {
        let Some(Pick::Kept(text)) = &self.picked else {
            return None;
        };
        let mut entries = self.memory()?.entries.iter();
        let entry = entries.find(|entry| entry.text == *text)?;
        Some((text.clone(), entry.session.clone()))
    }

    /// A proposal that is picked and not kept yet.
    fn picked_new(&self) -> Option<&Text> {
        let Some(Pick::Proposed(text)) = &self.picked else {
            return None;
        };
        let entries = self.memory().map(|memory| memory.entries.as_slice());
        let kept = entries.unwrap_or_default().iter();
        (!kept.into_iter().any(|entry| entry.text == *text)).then_some(text)
    }

    /// Puts the picked proposal out of the way, and goes on to what follows it.
    fn put_away(&mut self, text: Text) -> Reply {
        let pick = Pick::Proposed(text.clone());
        let at = self.drawn.iter().position(|other| *other == pick);
        let next = at.and_then(|at| {
            self.drawn
                .get(at + 1)
                .or_else(|| self.drawn.get(at.checked_sub(1)?))
        });
        (self.picked, self.follows, self.span) = (next.cloned(), true, None);
        self.put_away.insert(text.as_str().to_owned());
        self.steady.away();
        Reply::PutAway(text.as_str().to_owned())
    }

    fn step(&mut self, up: bool) -> Reply {
        // What is taller than the screen is read row by row before the mark goes on. The wheel
        // sends arrows too.
        if self.span.is_some_and(|span| self.scroll.toward(up, span)) {
            return Reply::Redraw;
        }
        let at = self
            .drawn
            .iter()
            .position(|pick| Some(pick) == self.picked.as_ref());
        let next = match at {
            None => 0,
            Some(at) if up => at.saturating_sub(1),
            Some(at) => at + 1,
        };
        let next = self.drawn.get(next).cloned();
        let moved = next.is_some() && next != self.picked;
        if moved {
            (self.picked, self.follows, self.span) = (next, true, None);
        }
        Reply::redraw_if(moved)
    }

    /// The time of the page.
    fn since_born(&mut self, at: Instant) -> Duration {
        at.saturating_duration_since(*self.born.get_or_insert(at))
    }

    fn send(&mut self, asked: Remember) -> Reply {
        self.problem = None;
        self.forgot = matches!(asked, Remember::Forget(_) | Remember::ForgetFrom(_));
        Reply::Send(Command::Ask(Ask::Memory(asked)))
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "기억"
    }

    fn ask(&self) -> Option<Ask> {
        Some(Ask::Memory(Remember::List))
    }

    fn arrived(&mut self, found: Found) {
        let Found::Memory(found) = found else {
            return;
        };
        match found {
            Err(why) if self.memory().is_some() => {
                (self.problem, self.forgot) = (Some(why), false);
                // A line above the list moves it.
                self.steady.away();
            }
            found => {
                self.found = Some(found);
                self.steady.away();
            }
        }
    }

    fn given(&mut self, put_away: &BTreeSet<String>) {
        self.put_away.clone_from(put_away);
    }

    fn lists(&self) -> bool {
        true
    }

    fn listed(&mut self, sessions: &[SessionEntry]) {
        let titled = |entry: &SessionEntry| {
            let title = entry.title();
            let title = if title.is_empty() {
                "제목 없는 세션".into()
            } else {
                title
            };
            (entry.id.clone(), title.into_owned())
        };
        self.titles = Some(sessions.iter().map(titled).collect());
    }

    fn tick(&mut self, now: Instant) -> bool {
        let before = self.steady.still(self.now);
        self.now = self.since_born(now);
        let stood = self.steady.stood_still(self.now);
        stood || self.steady.still(self.now) != before
    }

    fn opens_at(&self) -> Option<Instant> {
        let at = self.steady.opens_at().filter(|at| *at > self.now)?;
        Some(self.born? + at)
    }

    fn written(&mut self) -> bool {
        self.steady.on_screen(self.now)
    }

    fn pressed(&mut self, at: Instant) {
        self.pressed = self.since_born(at);
    }

    fn covered(&mut self) {
        self.steady.away();
    }

    /// Each section says it.
    fn source(&self) -> Option<Source> {
        None
    }

    fn hints(&self) -> Vec<Key> {
        let mut hints = Vec::new();
        let still = self.steady.still(self.now);
        if let Some(text) = self.picked_new() {
            let keeps = self.steady.keeps(self.now, text.as_str());
            hints.push(keys::KEEP_NOTE.once(keeps == Yes::Counts));
        }
        if matches!(self.picked, Some(Pick::Proposed(_))) {
            hints.push(keys::DISCARD.to("숨기기").once(still));
        }
        if self.picked_kept().is_some() {
            hints.push(keys::DISCARD.to("지우기").once(still));
            hints.push(keys::FORGET_SESSION.once(still));
        }
        if !self.drawn.is_empty() {
            hints.push(keys::UP.to("위"));
            hints.push(keys::DOWN.to("아래"));
        }
        let more = self.scroll.hint();
        hints.extend(more.map(|_| keys::PAGE_DOWN));
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if keys::UP.is(key) || keys::DOWN.is(key) {
            return self.step(keys::UP.is(key));
        }
        if keys::KEEP_NOTE.is(key) {
            let Some(text) = self.picked_new().cloned() else {
                return Reply::Nothing;
            };
            return match self.steady.keeps(self.pressed, text.as_str()) {
                Yes::Counts => self.send(Remember::Keep(text.as_str().to_owned())),
                Yes::Unread => Reply::Say(UNREAD),
                _ => Reply::Nothing,
            };
        }
        if keys::DISCARD.is(key)
            && let Some(Pick::Proposed(text)) = self.picked.clone()
        {
            return if self.steady.still(self.pressed) {
                self.put_away(text)
            } else {
                Reply::Nothing
            };
        }
        let one = keys::DISCARD.is(key);
        if one || keys::FORGET_SESSION.is(key) {
            let Some((text, session)) = self.picked_kept() else {
                return Reply::Nothing;
            };
            if !self.steady.still(self.pressed) {
                return Reply::Nothing;
            }
            return self.send(if one {
                Remember::Forget(text.as_str().to_owned())
            } else {
                Remember::ForgetFrom(session)
            });
        }
        // The page keys and no others: the arrows move the mark.
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        // Read anew each time, so that it is never older than the session.
        let nothing = Memory::default();
        let memory = self.memory().unwrap_or(&nothing);
        let proposals = memory::proposals(session, memory, &self.put_away);
        let found = self.found.as_ref().and_then(|found| found.as_ref().ok());
        self.steady.look(found.unwrap_or(&nothing), &proposals);
        let lines = self.lines(&proposals);
        self.drawn.clear();
        for of in lines.iter().filter_map(|line| line.of.as_ref()) {
            if self.drawn.last() != Some(of) {
                self.drawn.push(of.clone());
            }
        }
        if self
            .picked
            .as_ref()
            .is_some_and(|picked| !self.drawn.contains(picked))
        {
            self.picked = None;
        }

        let area = indent(area, theme::INDENT);
        let width = usize::from(area.width);
        // What became of the last key stays above the list, wherever that is scrolled to.
        let said = match &self.problem {
            Some(why) => Some((why.as_str(), theme::BAD)),
            None => self.forgot.then_some((memory::FORGOTTEN, theme::BUSY)),
        };
        let mut above = 0;
        if let Some((words, style)) = said {
            wrap(words, 0, width, |start, end| {
                let words = words.get(start..end).unwrap_or_default();
                paint(frame.buffer_mut(), row(area, above), words, style);
                above += 1;
            });
        }

        let quote = usize::from(theme::INDENT);
        let mut rows: Vec<(&Line, &str, Range<usize>)> = Vec::new();
        for line in &lines {
            let before = usize::from(line.of.is_some()) * quote + usize::from(line.quoted) * quote;
            let width = width.saturating_sub(before);
            let first = rows.len();
            wrap(&line.words, 0, width, |start, end| {
                let words = line.words.get(start..end).unwrap_or_default();
                rows.push((line, words, start..end));
            });
            // Each row stands for the text up to where the next one starts, so that what no row
            // draws, such as the line break, leaves no gap in what was read.
            let mut until = line.words.len();
            for (_, _, part) in rows.iter_mut().skip(first).rev() {
                part.end = until;
                until = part.start;
            }
            if let Some((_, _, part)) = rows.get_mut(first) {
                part.start = 0;
            }
        }
        // A row stays empty, as in the other lists.
        let top = above + 1;
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(top));
        let is = |(line, ..): &(&Line, &str, Range<usize>)| line.of == self.picked;
        self.span = rows.iter().position(is).zip(rows.iter().rposition(is));
        self.span.take_if(|_| self.picked.is_none());
        if std::mem::take(&mut self.follows)
            && let Some((head, tail)) = self.span
        {
            self.scroll.show(tail);
            self.scroll.show(head);
        }
        let buffer = frame.buffer_mut();
        let mut marked = false;
        for (at, (line, words, part)) in self.scroll.shown(&rows) {
            let mut place = row(area, at + top);
            let picked = line.of.is_some() && line.of == self.picked;
            if picked && !marked {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
                marked = true;
            }
            if line.of.is_some() {
                place = indent(place, theme::INDENT);
            }
            if line.quoted {
                paint(buffer, place, theme::QUOTE, theme::QUIET);
                place = indent(place, theme::INDENT);
            }
            paint(buffer, place, words, line.style);
            // A proposal is read once every row of its text was on the screen, from its first.
            if let Some(Pick::Proposed(text)) = &line.of
                && line.quoted
            {
                let whole = [line.words.len(), 0];
                self.steady.seen(text.as_str(), part.clone(), whole);
            }
        }
    }
}
