//! An approval takes the whole screen. The reversed first row and the first two columns are
//! PieCrust's own: nothing from the sandbox can draw there, so it cannot imitate this page.
//!
//! No key that means yes elsewhere means it here, and none is taken before the question has been
//! on the screen for a while and to its end. `piecrust_client::Asking` keeps those rules.

use std::time::{Duration, Instant};

use crossterm::event::KeyEvent;
use piecrust_client::approval::{Answer, Event, RequestId};
use piecrust_client::{Asking, Card, Command, Line, Part, TYPED_ON, Yes};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_segmentation::UnicodeSegmentation;

use crate::shared::text::{
    indent, paint, paint_clipped, paint_hints, paint_rule, row, width, wrap,
};
use crate::shared::{keys, theme};

/// A smaller screen shows no question, and takes no yes.
const SMALLEST: (u16, u16) = (40, 10);
/// The rows around the question: the band, the divider and two rows of keys.
const AROUND: u16 = 4;

/// These answer nothing.
const MOVES: [keys::Key; 6] = [
    keys::UP,
    keys::DOWN,
    keys::PAGE_UP,
    keys::PAGE_DOWN,
    keys::TOP,
    keys::BOTTOM,
];

/// What a key does here.
pub(super) enum Did {
    Nothing,
    Redraw,
    Say(&'static str),
    Answer(Command),
    /// The no, and then the work stops.
    RefuseAndStop(Command),
    PutDown,
    /// It types something. Nobody answers with a letter, so it was meant for the input.
    Typed,
}

type Spans = Vec<(String, Style)>;

/// One row of the question.
#[derive(Default)]
struct Row {
    /// An `!` in the first column.
    marked: bool,
    /// Columns before the text.
    from: u16,
    spans: Spans,
}

pub(super) struct Approval {
    asking: Asking,
    /// The page is on the screen, and not only the row that says so.
    open: bool,
    top: usize,
    height: usize,
    rows: usize,
    small: bool,
    /// The question of the last frame, and whether its end was on it.
    drawn: Option<(RequestId, bool)>,
    /// The clock of the question counts from here.
    start: Instant,
    now: Instant,
    /// The terminal was not told yet whether somebody waits.
    news: Option<bool>,
}

impl Approval {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            asking: Asking::default(),
            open: false,
            top: 0,
            height: 0,
            rows: 0,
            small: false,
            drawn: None,
            start: now,
            now,
            news: None,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn waits(&self) -> bool {
        self.asking.question().is_some()
    }

    /// Returns whether another question is there now, or none.
    pub(super) fn take(&mut self, event: Event) -> bool {
        let other = self.asking.take(event);
        if other {
            (self.top, self.drawn) = (0, None);
            self.open &= self.waits();
            self.news = Some(self.waits());
        }
        other
    }

    /// Forgets the question, and says whether there was one.
    pub(super) fn forget(&mut self) -> bool {
        let waited = self.waits();
        *self = Self {
            now: self.now,
            news: waited.then_some(false).or(self.news),
            ..Self::new(self.start)
        };
        waited
    }

    /// While another session is being opened no key or press can mean this question.
    pub(super) fn leave(&mut self, away: bool) {
        if self.asking.leave(away) {
            self.open = false;
            self.drawn = None;
            self.news = Some(self.waits());
        }
    }

    pub(super) fn show(&mut self) {
        self.open = self.waits();
        self.top = 0;
    }

    pub(super) fn put_down(&mut self) {
        (self.open, self.drawn) = (false, None);
        self.asking.put_down();
    }

    /// Whether the terminal has to be told that somebody waits now, or nobody.
    pub(super) fn take_news(&mut self) -> Option<bool> {
        self.news.take()
    }

    fn clock(&self) -> Duration {
        self.now.saturating_duration_since(self.start)
    }

    /// Whether a key that was pressed `at` this time is for this page while it covers a shell.
    /// `paused`: the keys have, before this one. One that answers has to come after a pause of its own. The error is what to say, and
    /// there is nothing to say as long as no yes would count.
    pub(super) fn is_meant(
        &mut self,
        key: &KeyEvent,
        paused: bool,
        at: Instant,
    ) -> Result<(), Option<&'static str>> {
        let pressed = at.saturating_duration_since(self.start);
        let heard = self.asking.hears(paused, pressed);
        if heard && (paused || MOVES.iter().any(|moves| moves.is(key))) {
            return Ok(());
        }
        let fresh = self.asking.opens_at().is_none_or(|at| pressed < at);
        Err((!fresh).then_some(TYPED_ON))
    }

    /// The last frame has reached the terminal. What was typed until now was not for it.
    pub(super) fn written(&mut self) {
        let asked = self.asking.question().map(|question| &question.id);
        if let Some((id, end)) = self.drawn.take()
            && asked == Some(&id)
        {
            self.asking.on_screen(self.clock(), end);
        }
    }

    /// When the page changes by itself, if it does.
    pub(super) fn next_change(&self) -> Option<Instant> {
        let at = self.start + self.asking.opens_at()?;
        (self.open && at > self.now).then_some(at)
    }

    /// Returns whether the page changed.
    pub(super) fn tick(&mut self, now: Instant) -> bool {
        let before = self.yes(self.clock());
        self.now = now;
        let stood = self.asking.stood_still(self.clock());
        self.open && (stood || self.yes(self.clock()) != before)
    }

    /// For a key that was pressed then.
    fn yes(&self, pressed: Duration) -> Yes {
        self.asking.yes(pressed)
    }

    pub(super) fn sent(&mut self) {
        self.asking.sent();
    }

    /// `at`: when it was pressed.
    pub(super) fn key(&mut self, key: &KeyEvent, at: Instant) -> Did {
        let pressed = at.saturating_duration_since(self.start);
        if keys::APPROVE.is(key) {
            if self.small {
                return Did::Say("창이 좁아 질문을 다 보일 수 없어서 승인할 수 없습니다");
            }
            return match self.yes(pressed) {
                Yes::Unread => Did::Say("끝까지 읽어야 승인할 수 있습니다. PgDn으로 넘기세요"),
                Yes::Blocked => Did::Say("승인을 기록할 수 없어서 지금은 거부만 할 수 있습니다"),
                Yes::Counts | Yes::TooEarly | Yes::Answered => self
                    .asking
                    .answer(Answer::Approve, pressed)
                    .map_or(Did::Nothing, Did::Answer),
            };
        }
        if keys::REFUSE.is(key) || keys::REFUSE_AND_STOP.is(key) {
            let does = if keys::REFUSE.is(key) {
                Did::Answer
            } else {
                Did::RefuseAndStop
            };
            let refusal = self.asking.answer(Answer::Deny, pressed);
            return refusal.map_or(Did::Nothing, does);
        }
        if keys::ESCAPE.is(key) {
            return Did::PutDown;
        }
        if keys::ENTER.is(key) {
            return Did::Say("Enter로는 답하지 않습니다");
        }
        let page = self.height.saturating_sub(1).max(1);
        let last = self.rows.saturating_sub(self.height);
        let top = if keys::UP.is(key) {
            self.top.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            self.top + 1
        } else if keys::PAGE_UP.is(key) {
            self.top.saturating_sub(page)
        } else if keys::PAGE_DOWN.is(key) {
            self.top + page
        } else if keys::TOP.is(key) {
            0
        } else if keys::BOTTOM.is(key) {
            last
        } else if keys::typed(key).is_some() {
            return Did::Typed;
        } else {
            return Did::Nothing;
        };
        let top = top.min(last);
        if std::mem::replace(&mut self.top, top) == top {
            Did::Nothing
        } else {
            Did::Redraw
        }
    }

    /// The row that stays while the page is put down.
    pub(super) fn draw_band(&self, buffer: &mut Buffer, area: Rect, in_chat: bool) {
        let Some(card) = self.asking.card("") else {
            return;
        };
        let way = if in_chat {
            "Tab으로 보기"
        } else {
            "대화에서 Tab으로 보기"
        };
        fill(buffer, area);
        let words = format!(
            "! PieCrust 승인 대기 · {} · {way} · {}",
            card.kind, card.until
        );
        paint_clipped(buffer, area, &words, theme::BAND);
    }

    pub(super) fn draw(&mut self, frame: &mut Frame, workspace: &str, note: Option<&str>) {
        let area = frame.area();
        let buffer = frame.buffer_mut();
        let (Some(card), Some(id)) = (
            self.asking.card(workspace),
            self.asking.question().map(|question| question.id.clone()),
        ) else {
            return;
        };
        self.small = area.width < SMALLEST.0 || area.height < SMALLEST.1;
        let title = format!(" PieCrust 승인 · {}", card.kind);
        let until = format!("{} ", card.until);
        let band = row(area, 0);
        fill(buffer, band);
        let after = paint(buffer, band, &title, theme::BAND);
        let free = usize::from(band.right().saturating_sub(after));
        let fits = width(&until) < free;
        if fits {
            let at = band.width - u16::try_from(width(&until)).unwrap_or(band.width);
            paint(buffer, indent(band, at), &until, theme::BAND);
        }

        let rows = if self.small {
            let mut rows = vec![Row::default()];
            let (columns, lines) = SMALLEST;
            sentence(
                &mut rows,
                &format!(
                    "창을 {columns}칸, {lines}줄보다 넓히면 질문이 보입니다. 거부는 할 수 있습니다."
                ),
                theme::PLAIN,
                false,
                area.width,
            );
            rows
        } else {
            lay(&card, area.width, !fits)
        };
        self.rows = rows.len();
        self.height = usize::from(area.height.saturating_sub(AROUND));
        self.top = self.top.min(self.rows.saturating_sub(self.height));
        let shown = rows.iter().skip(self.top).take(self.height);
        for (at, line) in shown.enumerate() {
            let place = row(area, at + 1);
            if line.marked {
                paint(buffer, place, "!", theme::STRONG);
            }
            let mut x = line.from;
            for (text, style) in &line.spans {
                x = paint(buffer, indent(place, x), text, *style) - place.x;
            }
        }
        let below = self.rows.saturating_sub(self.top + self.height);
        self.drawn = Some((id, below == 0 && !self.small));

        // Of a short question the keys come right below it.
        let end = 1 + self.rows.min(self.height);
        let yes = self.yes(self.clock());
        let state = match yes {
            _ if below > 0 => format!(" 아래에 {below}줄이 더 있습니다. PgDn으로 끝까지 읽으세요 "),
            Yes::Answered => " 답을 보냈습니다 ".to_owned(),
            Yes::Blocked => " 지금은 거부만 할 수 있습니다 ".to_owned(),
            _ if self.small => " 창이 좁습니다 ".to_owned(),
            _ => " 끝까지 보였습니다 ".to_owned(),
        };
        paint_rule(buffer, row(area, end));
        paint(
            buffer,
            indent(row(area, end), theme::INDENT),
            &state,
            theme::STRONG,
        );
        let place = |at| indent(row(area, end + at), theme::INDENT);
        let approve = keys::APPROVE.to(card.yes);
        let x = if yes == Yes::Counts && !self.small {
            paint_hints(buffer, place(1), &[approve])
        } else {
            let words = format!("{} {}", approve.label, approve.meaning);
            paint(buffer, place(1), &words, theme::QUIET) + theme::HINT_GAP
        };
        let rest = indent(place(1), x - place(1).x);
        paint_hints(buffer, rest, &[keys::REFUSE]);
        if let Some(note) = note {
            paint_clipped(buffer, place(2), note, theme::BUSY);
        } else {
            let put_down = keys::ESCAPE.to("답하지 않고 내려 두기");
            paint_hints(buffer, place(2), &[put_down, keys::REFUSE_AND_STOP]);
        }
    }
}

fn fill(buffer: &mut Buffer, area: Rect) {
    paint(buffer, area, &" ".repeat(area.width.into()), theme::BAND);
}

/// The whole question in rows of this width.
fn lay(card: &Card, columns: u16, with_until: bool) -> Vec<Row> {
    let gap = |rows: &mut Vec<Row>| rows.push(Row::default());
    let mut rows = Vec::new();
    gap(&mut rows);
    sentence(&mut rows, &card.asks, theme::STRONG, false, columns);
    if with_until {
        sentence(
            &mut rows,
            &format!("{}.", card.until),
            theme::PLAIN,
            false,
            columns,
        );
    }
    for line in &card.first {
        gap(&mut rows);
        sentence(&mut rows, line, theme::STRONG, true, columns);
    }
    gap(&mut rows);
    let stacked = columns < theme::NUMBERS_FROM;
    let names = card.fields.iter().map(|field| width(&field.name)).max();
    let names = u16::try_from(names.unwrap_or(0)).unwrap_or(columns);
    let from = theme::INDENT + if stacked { 2 } else { names + 2 };
    for field in &card.fields {
        let mut value = Vec::new();
        for line in &field.lines {
            lay_value(&mut value, line, from, columns);
        }
        let name = (field.name.clone(), theme::QUIET);
        match value.first_mut() {
            Some(first) if !stacked => {
                let gap = usize::from(from - theme::INDENT) - width(&field.name);
                first.from = theme::INDENT;
                first
                    .spans
                    .splice(0..0, [name, (" ".repeat(gap), theme::PLAIN)]);
            }
            _ => rows.push(Row {
                from: theme::INDENT,
                spans: vec![name],
                ..Row::default()
            }),
        }
        rows.append(&mut value);
    }
    gap(&mut rows);
    for warning in &card.warnings {
        sentence(&mut rows, warning, theme::PLAIN, true, columns);
    }
    for line in &card.last {
        sentence(&mut rows, line, theme::PLAIN, false, columns);
    }
    rows
}

fn sentence(rows: &mut Vec<Row>, text: &str, style: Style, marked: bool, columns: u16) {
    let most = columns.saturating_sub(theme::INDENT).min(theme::TEXT_WIDTH);
    let mut first = true;
    wrap(text, 0, most.into(), |start, end| {
        rows.push(Row {
            marked: marked && first,
            from: theme::INDENT,
            spans: vec![(text.get(start..end).unwrap_or_default().to_owned(), style)],
        });
        first = false;
    });
}

/// Breaks a value between any two characters, so that nothing of it is left out at a break.
fn lay_value(rows: &mut Vec<Row>, line: &Line, from: u16, columns: u16) {
    let most = usize::from(columns.saturating_sub(from)).max(2);
    let mut spans = Spans::new();
    let mut used = 0;
    let mut next = |spans: &mut Spans| {
        rows.push(Row {
            from,
            spans: std::mem::take(spans),
            ..Row::default()
        });
    };
    let goes_on = width(&line.goes_on);
    for part in &line.parts {
        let (text, style) = match part {
            Part::Value(text) => (text, theme::STRONG),
            Part::Ours(text) => (text, theme::QUIET),
        };
        let mut run = String::new();
        for grapheme in text.graphemes(true) {
            let columns = width(grapheme);
            if used + columns > most {
                spans.push((std::mem::take(&mut run), style));
                next(&mut spans);
                used = goes_on;
                if goes_on > 0 {
                    spans.push((line.goes_on.clone(), theme::QUIET));
                }
            }
            run += grapheme;
            used += columns;
        }
        spans.push((run, style));
    }
    if !line.note.is_empty() {
        let note = format!("  ({})", line.note);
        if used + width(&note) > most {
            next(&mut spans);
        }
        spans.push((note, theme::QUIET));
    }
    next(&mut spans);
}
