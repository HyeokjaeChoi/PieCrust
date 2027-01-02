//! The parts into which the agent proposes to divide the work, and how their sessions stand.
//!
//! The text of a part is what its session would get, so it stands behind a line as what came from
//! inside. The button counts only once all of the texts and what a start means were on the screen.
//! Nothing is picked when the page opens.

use std::ops::Range;
use std::time::{Duration, Instant};

use crossterm::event::KeyEvent;
use piecrust_client::parts::{self, Look, Made, Reading, StartParts, State};
use piecrust_client::{Ask, Command, Found, Open, SessionEntry, Yes};
use piecrust_core::{Session, Source, Text};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::team::Team;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Place, Reply, keys, theme};

const NOTHING: &str = "에이전트가 작업을 나누자고 제안한 것이 없습니다";
const ASKING: &str = "지금 시작하면 어떻게 되는지 확인하는 중입니다";
const STARTING: &str = "시작하는 중입니다";
const COSTS: &str = "비용 패널 열기";

pub(crate) const ENTRY: Entry = Entry {
    names: ["나누기", "parts"],
    key: None,
    about: "에이전트가 제안한 파트와 그 세션",
    does: Does::Open(|| Box::<Page>::default()),
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    /// The title and text of the part at this place of the proposal.
    Text(usize),
    Facts,
    Start,
    Costs,
    /// The session of the part at this place.
    Part(usize),
    End,
}

#[derive(Default)]
struct Page {
    team: Team,
    /// The proposal has to be asked about.
    ask: bool,
    /// What a start means, as last answered.
    look: Option<Result<Look, Text>>,
    /// The one that was drawn, which a press sends back.
    shown: Option<Look>,
    reading: Reading,
    /// What can be picked, as last drawn.
    drawn: Vec<Pick>,
    picked: Option<Pick>,
    /// The first and the last row of what is picked, as last drawn.
    span: Option<(usize, usize)>,
    /// The mark has moved, so the next frame goes to it.
    follows: bool,
    scroll: Scroll,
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
    /// Behind a line, as what came from inside.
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

fn picks(of: Pick, words: impl Into<String>, style: Style) -> Line {
    Line {
        of: Some(of),
        ..line(words, style)
    }
}

impl Page {
    /// The sessions of the parts of the proposal, by their places.
    fn sessions(&self) -> Vec<Option<&SessionEntry>> {
        let proposal = self.team.proposal.as_deref().unwrap_or_default();
        parts::sessions(&self.team.entries, &self.team.lead, proposal)
    }

    fn session(&self, at: usize) -> Option<&SessionEntry> {
        self.sessions().get(at).copied().flatten()
    }

    /// Whether some part of the proposal is still to be made.
    fn offers(&self) -> bool {
        match &self.look {
            Some(Ok(look)) => !look.missing.is_empty(),
            _ => self.sessions().iter().any(Option::is_none),
        }
    }

    fn lines(&self) -> Vec<Line> {
        let quiet = |words: &str| line(words, theme::QUIET);
        let mut lines = Vec::new();
        let Some(proposal) = &self.team.proposal else {
            lines.push(line(NOTHING, theme::PLAIN));
            self.end(&mut lines);
            return lines;
        };
        if self.offers() {
            lines.push(line(parts::WARNING, theme::BUSY));
            lines.push(quiet(Source::Inside.label()));
            for (at, part) in proposal.iter().enumerate() {
                // As `Reading` has it.
                let words = format!("{}\n{}", part.title.as_str(), part.text.as_str());
                lines.push(Line {
                    quoted: true,
                    ..picks(Pick::Text(at), words, theme::PLAIN)
                });
                lines.push(quiet(""));
            }
            self.start(&mut lines);
        }
        let sessions = self.sessions();
        if sessions.iter().any(Option::is_some) {
            // Below the button, if there is one.
            if !lines.is_empty() {
                lines.push(quiet(""));
            }
            for (at, (part, entry)) in proposal.iter().zip(&sessions).enumerate() {
                let state = entry.map_or(State::NotStarted, State::of);
                let style = match state {
                    State::Waits(_) => theme::BUSY,
                    _ => theme::QUIET,
                };
                let of = Pick::Part(at);
                lines.push(Line {
                    quoted: true,
                    ..picks(of, part.title.as_str(), theme::PLAIN)
                });
                let branch = entry.and_then(|entry| entry.branch.as_ref());
                let branch = branch.map(|branch| format!(" · {}", branch.as_str()));
                let below = format!("{state}{}", branch.unwrap_or_default());
                lines.push(picks(of, below, style));
                if let Some(why) = entry.and_then(|entry| self.team.errors.get(&entry.id)) {
                    lines.push(picks(of, why.as_str(), theme::BAD));
                }
            }
            lines.push(quiet(parts::RESULTS));
        }
        self.end(&mut lines);
        lines
    }

    /// What a start means and the button, or why there is none.
    fn start(&self, lines: &mut Vec<Line>) {
        let quiet = |words: &str| line(words, theme::QUIET);
        let look = match &self.look {
            None => return lines.push(quiet(ASKING)),
            Some(Err(why)) => return lines.push(line(why.as_str(), theme::PLAIN)),
            Some(Ok(look)) => look,
        };
        lines.push(quiet(Source::Outside.label()));
        let facts = parts::facts(look).join("\n");
        lines.push(picks(Pick::Facts, facts, theme::PLAIN));
        let start = parts::start(look.missing.len());
        lines.push(picks(Pick::Start, start, theme::STRONG));
        if self.team.starting {
            lines.push(quiet(STARTING));
        } else if !self.reading.read() {
            lines.push(quiet(parts::UNREAD));
        }
        if look.share.is_none() {
            lines.push(picks(Pick::Costs, COSTS, theme::PLAIN));
        }
    }

    fn end(&self, lines: &mut Vec<Line>) {
        if self.team.runs() {
            lines.push(picks(Pick::End, parts::END_ALL, theme::PLAIN));
        }
    }

    fn take(&mut self, look: Result<Look, Text>) {
        if self.look.as_ref() != Some(&look) {
            self.look = Some(look);
            self.reading.away();
        }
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
            .position(|pick| Some(*pick) == self.picked);
        let next = match at {
            None => 0,
            Some(at) if up => at.saturating_sub(1),
            Some(at) => at + 1,
        };
        let next = self.drawn.get(next).copied();
        let moved = next.is_some() && next != self.picked;
        if moved {
            (self.picked, self.follows, self.span) = (next, true, None);
        }
        Reply::redraw_if(moved)
    }

    /// Starts the parts, if the button counts for this press.
    fn press(&mut self) -> Reply {
        let (Some(proposal), Some(shown)) = (&self.team.proposal, &self.shown) else {
            return Reply::Nothing;
        };
        if self.team.starting {
            return Reply::Nothing;
        }
        match self.reading.starts(self.pressed) {
            Yes::Counts => {
                let start = StartParts {
                    parts: proposal.clone(),
                    shown: shown.clone(),
                };
                Reply::Send(Command::Ask(Ask::StartParts(Box::new(start))))
            }
            Yes::Unread => Reply::Say(parts::UNREAD),
            // A reading of parts gives neither of the last two.
            Yes::TooEarly | Yes::Blocked | Yes::Answered => Reply::Nothing,
        }
    }

    fn enter(&mut self) -> Reply {
        match self.picked {
            Some(Pick::Start) => self.press(),
            Some(Pick::Costs) => Reply::Go(Place::Cost),
            Some(Pick::Part(at)) => self.session(at).map_or(Reply::Nothing, |entry| {
                Reply::Send(Command::Open(Open::Existing(entry.id.to_string())))
            }),
            Some(Pick::End) => Reply::Send(Command::EndParts(self.team.lead.clone())),
            Some(Pick::Text(_) | Pick::Facts) | None => Reply::Nothing,
        }
    }

    /// The picked part, once it is there.
    fn picked_part(&self) -> Option<&SessionEntry> {
        let Some(Pick::Part(at)) = self.picked else {
            return None;
        };
        self.session(at)
    }

    /// The time of the page.
    fn since_born(&mut self, at: Instant) -> Duration {
        at.saturating_duration_since(*self.born.get_or_insert(at))
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "나누기"
    }

    fn team(&mut self, team: &Team) {
        let proposed = team.proposal != self.team.proposal;
        if proposed {
            (self.look, self.picked) = (None, None);
        }
        self.ask |= (proposed || team.turns != self.team.turns) && team.proposal.is_some();
        if team.trouble != self.team.trouble {
            // A line above the page moves it.
            self.reading.away();
        }
        self.team = team.clone();
    }

    fn wants(&mut self) -> Vec<Ask> {
        let ask = std::mem::take(&mut self.ask);
        let proposal = self.team.proposal.clone().filter(|_| ask);
        proposal.map(Ask::Parts).into_iter().collect()
    }

    fn answered(&mut self, ask: &Ask, found: Found) -> bool {
        let shown = self.team.proposal.as_ref();
        match (ask, found) {
            (Ask::Parts(of), Found::Parts(look)) if Some(of) == shown => {
                self.take(look.map(|look| *look));
            }
            (Ask::StartParts(asked), Found::PartsStarted(Ok(made)))
                if Some(&asked.parts) == shown =>
            {
                match *made {
                    Made::Changed(look) => self.take(Ok(look)),
                    // The look is of the time before them, so its button would make them again.
                    Made::Sessions(_) => {
                        (self.look, self.ask) = (None, true);
                        self.reading.away();
                    }
                }
            }
            // The app keeps why it did not start.
            (Ask::StartParts(_), _) => {}
            _ => return false,
        }
        true
    }

    fn anew(&mut self) {
        (self.look, self.shown) = (None, None);
        self.reading.away();
        self.ask = self.team.proposal.is_some();
    }

    fn lists(&self) -> bool {
        true
    }

    fn tick(&mut self, now: Instant) -> bool {
        let before = self.reading.starts(self.now);
        self.now = self.since_born(now);
        let stood = self.reading.stood_still(self.now);
        // The hint of the button brightens once it counts.
        stood || self.reading.starts(self.now) != before
    }

    fn opens_at(&self) -> Option<Instant> {
        let at = self.reading.opens_at().filter(|at| *at > self.now)?;
        Some(self.born? + at)
    }

    fn written(&mut self) -> bool {
        self.reading.on_screen(self.now)
    }

    fn pressed(&mut self, at: Instant) {
        self.pressed = self.since_born(at);
    }

    fn covered(&mut self) {
        self.reading.away();
    }

    /// Each section says it.
    fn source(&self) -> Option<Source> {
        None
    }

    fn hints(&self) -> Vec<Key> {
        let mut hints = Vec::new();
        match self.picked {
            Some(Pick::Start) => {
                let counts = self.reading.starts(self.now) == Yes::Counts;
                hints.push(keys::ENTER.to("시작").once(counts && !self.team.starting));
            }
            Some(Pick::Costs) => hints.push(keys::ENTER.to("열기")),
            Some(Pick::End) => hints.push(keys::ENTER.to("모두 끝내기")),
            Some(Pick::Part(_)) => {
                if let Some(entry) = self.picked_part() {
                    hints.push(keys::ENTER.to("세션 열기"));
                    if State::of(entry) == State::NotStarted {
                        hints.push(keys::KEEP_NOTE.to("시작"));
                    }
                    if parts::merge(entry).is_some() {
                        hints.push(keys::COPY_MERGE);
                    }
                }
            }
            Some(Pick::Text(_) | Pick::Facts) | None => {}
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
        if keys::ENTER.is(key) {
            return self.enter();
        }
        if keys::COPY_MERGE.is(key) {
            let command = self.picked_part().and_then(parts::merge);
            return command.map_or(Reply::Nothing, Reply::Copy);
        }
        if keys::KEEP_NOTE.is(key) {
            let picked = self.picked_part();
            if !picked.is_some_and(|entry| State::of(entry) == State::NotStarted) {
                return Reply::Nothing;
            }
            let ids = parts::not_started(&self.sessions());
            return Reply::Send(Command::OpenParts(ids));
        }
        // The page keys and no others: the arrows move the mark.
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let facts = match &self.look {
            Some(Ok(look)) => parts::facts(look),
            _ => Vec::new(),
        };
        self.shown = self
            .look
            .as_ref()
            .and_then(|look| look.as_ref().ok())
            .cloned();
        let proposed = self.team.proposal.as_deref().unwrap_or_default();
        let count = proposed.len();
        self.reading.look(proposed, &facts);
        let lines = self.lines();
        self.drawn.clear();
        for of in lines.iter().filter_map(|line| line.of) {
            if self.drawn.last() != Some(&of) {
                self.drawn.push(of);
            }
        }
        if self
            .picked
            .is_some_and(|picked| !self.drawn.contains(&picked))
        {
            self.picked = None;
        }

        let area = indent(area, theme::INDENT);
        let width = usize::from(area.width);
        // Why the last press made nothing stays above, wherever the page is scrolled to.
        let mut above = 0;
        if let Some(why) = &self.team.trouble {
            wrap(why.as_str(), 0, width, |start, end| {
                let words = why.as_str().get(start..end).unwrap_or_default();
                paint(frame.buffer_mut(), row(area, above), words, theme::BAD);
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
            let read = match line.of {
                Some(Pick::Text(at)) => at,
                Some(Pick::Facts) => count,
                _ => continue,
            };
            // A letter may need two columns.
            if place.width >= 2 {
                let whole = [line.words.len(), 0];
                self.reading.seen(read, part.clone(), whole);
            }
        }
    }
}
