//! Side questions: asked and answered beside the conversation, the newest first.
//!
//! An answer comes from inside and stands behind a line. Only Enter of the user asks: on the
//! field, or on the command in the input.

use crossterm::event::KeyEvent;
use piecrust_client::aside::{Aside, AsideAsk, Asides, MAX_QUESTION};
use piecrust_client::beside::{self, Beside};
use piecrust_client::{Ask, Command, Found};
use piecrust_core::{Session, Source, Sourced, Text};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::draft::Draft;
use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["곁질문", "btw"],
    key: None,
    about: "대화에 남기지 않고 묻기",
    does: Does::Begin(|words| Box::new(Page::new(words))),
};

/// Before a question as it is typed.
const QUESTION: &str = "질문: ";
const NEW: &str = "새로 묻기";
const EMPTY: &str = "질문을 적으세요";
const LONG: &str = "곁질문은 4 KiB까지입니다";

/// The number of a question, or `None` for the line that asks a new one.
type Pick = Option<u64>;

/// One paragraph.
struct Line {
    words: String,
    style: Style,
    /// Behind a line, as an answer.
    quoted: bool,
    of: Option<Pick>,
}

fn line(words: impl Into<String>, style: Style) -> Line {
    Line {
        words: words.into(),
        style,
        quoted: false,
        of: None,
    }
}

#[derive(Default)]
struct Page {
    /// What is to be asked.
    wanted: Vec<Ask>,
    field: Option<Draft>,
    /// The oldest first, as the session told last. `None` until then.
    all: Option<Vec<Aside>>,
    problem: Option<Text>,
    /// Opened without words, and the list has not come yet.
    bare: bool,
    picked: Pick,
    /// The mark has moved, so the next frame goes to it.
    follows: bool,
    /// The first and the last row of what is picked, as last drawn.
    span: Option<(usize, usize)>,
    scroll: Scroll,
    /// The mark was on the screen when last drawn.
    on_screen: bool,
}

impl Page {
    fn new(words: &str) -> Self {
        let mut page = Self::default();
        if words.is_empty() {
            page.bare = true;
        } else if let Some(ask) = Beside::put(words) {
            page.wanted.push(ask);
        } else {
            page.restore(words);
        }
        page
    }

    /// Words that were not asked go back into the field.
    fn restore(&mut self, question: &str) {
        self.field.get_or_insert_default().insert_line(question);
        (self.picked, self.follows) = (None, true);
    }

    fn picked_one(&self) -> Option<&Aside> {
        let mut all = self.all.iter().flatten();
        all.find(|aside| Some(aside.id) == self.picked)
    }

    /// Whether there is no list to go back to from the field.
    fn empty(&self) -> bool {
        self.all.as_ref().is_none_or(Vec::is_empty)
    }

    fn lines(&self) -> Vec<Line> {
        let new = Some(None);
        let mut lines = vec![line(beside::ABOUT, theme::QUIET), line("", theme::PLAIN)];
        lines.push(Line {
            of: new,
            ..line(NEW, theme::PLAIN)
        });
        let long = self.field.as_ref();
        if long.is_some_and(|field| field.text().trim().len() > MAX_QUESTION) {
            lines.push(line(LONG, theme::BAD));
        }
        match &self.all {
            None => lines.extend([line("", theme::PLAIN), line("읽는 중입니다", theme::QUIET)]),
            Some(all) if all.is_empty() => {
                lines.extend([line("", theme::PLAIN), line(beside::NONE, theme::PLAIN)]);
            }
            Some(all) => {
                for aside in all.iter().rev() {
                    let of = Some(Some(aside.id));
                    lines.push(line("", theme::PLAIN));
                    lines.push(Line {
                        of,
                        ..line(aside.question.as_str(), theme::STRONG)
                    });
                    if !aside.answer.as_str().is_empty() {
                        lines.push(Line {
                            of,
                            quoted: true,
                            ..line(aside.answer.as_str(), theme::PLAIN)
                        });
                    }
                    let (state, came) = beside::state(&aside.state);
                    if !state.is_empty() {
                        lines.push(Line {
                            of,
                            ..line(state, theme::QUIET)
                        });
                    }
                    lines.extend(came.map(|came| Line {
                        of,
                        quoted: true,
                        ..line(came, theme::QUIET)
                    }));
                }
            }
        }
        lines
    }

    fn step(&mut self, up: bool, key: &KeyEvent) -> Reply {
        // A long answer is read row by row before the mark goes on. The wheel sends arrows too.
        if self.span.is_some_and(|span| self.scroll.toward(up, span)) {
            return Reply::Redraw;
        }
        let newest = self.all.iter().flatten().rev().map(|aside| Some(aside.id));
        let order: Vec<Pick> = std::iter::once(None).chain(newest).collect();
        let at = order.iter().position(|pick| *pick == self.picked);
        let at = at.unwrap_or_default();
        let next = if up { at.checked_sub(1) } else { Some(at + 1) };
        match next.and_then(|next| order.get(next)) {
            Some(next) => {
                (self.picked, self.follows, self.span) = (*next, true, None);
                Reply::Redraw
            }
            // Above the first line there is text, too.
            None => self.scroll.key(key),
        }
    }

    fn field_key(&mut self, key: &KeyEvent) -> Reply {
        let Some(field) = &mut self.field else {
            return Reply::Nothing;
        };
        if keys::ENTER.is(key) {
            if !self.on_screen {
                self.follows = true;
                return Reply::Redraw;
            }
            let question = field.text().trim();
            let Some(ask) = Beside::put(question) else {
                return Reply::Say(if question.is_empty() { EMPTY } else { LONG });
            };
            (self.field, self.follows) = (None, true);
            return Reply::Send(Command::Ask(ask));
        }
        if keys::ESCAPE.is(key) {
            if self.empty() {
                return Reply::Nothing;
            }
            (self.field, self.follows) = (None, true);
            return Reply::Redraw;
        }
        if field.line_key(key) {
            self.follows = true;
            Reply::Redraw
        } else {
            self.scroll.key(key)
        }
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "곁질문"
    }

    fn source(&self) -> Option<Source> {
        Some(Asides::SOURCE)
    }

    fn ask(&self) -> Option<Ask> {
        Some(Ask::Aside(AsideAsk::Look))
    }

    fn wants(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.wanted)
    }

    fn beside(&mut self, beside: &Beside) {
        self.all = beside.all().map(<[Aside]>::to_vec);
        self.problem = beside.problem().cloned();
        // Nothing has been asked so far, so the page begins with the question.
        if let Some(all) = &self.all
            && std::mem::take(&mut self.bare)
            && all.is_empty()
        {
            self.field.get_or_insert_default();
            self.follows = true;
        }
        if self.picked.is_some() && self.picked_one().is_none() {
            (self.picked, self.span) = (None, None);
        }
    }

    /// A question that was refused stays the user's, to ask again.
    fn answered(&mut self, ask: &Ask, found: Found) -> bool {
        let Ask::Aside(AsideAsk::Put { question, .. }) = ask else {
            return false;
        };
        let refused = matches!(found, Found::Asides(Err(_)));
        if refused {
            self.restore(question);
        }
        refused
    }

    fn anew(&mut self) {
        // What was told came over the link before. The app asks for the list again on attach.
        (self.all, self.problem, self.picked) = (None, None, None);
    }

    fn paste(&mut self, pasted: &str) -> Reply {
        let Some(field) = &mut self.field else {
            return Reply::Nothing;
        };
        field.insert_line(pasted);
        self.follows = true;
        Reply::Redraw
    }

    fn hints(&self) -> Vec<Key> {
        let mut hints = Vec::new();
        if self.field.is_some() {
            let back = if self.empty() { "닫기" } else { "취소" };
            hints.extend([keys::ENTER.to("묻기"), keys::ESCAPE.to(back)]);
        } else {
            hints.push(match self.picked_one() {
                Some(aside) if aside.state.is_open() => keys::STOP_JOB,
                Some(_) => keys::STOP_JOB.to("치우기"),
                None => keys::ENTER.to("고르기"),
            });
            hints.extend([keys::UP.to("위"), keys::DOWN.to("아래")]);
        }
        hints.extend(self.scroll.hint().map(|_| keys::PAGE_DOWN));
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if self.field.is_some() {
            return self.field_key(key);
        }
        let up = keys::UP.is(key);
        if up || keys::DOWN.is(key) {
            return self.step(up, key);
        }
        let new = self.picked.is_none() && keys::ENTER.is(key);
        let dropped = self.picked.filter(|_| keys::STOP_JOB.is(key));
        if !new && dropped.is_none() {
            return self.scroll.key(key);
        }
        // Not for one that was scrolled away: the next frame brings it back.
        if !self.on_screen {
            self.follows = true;
            return Reply::Redraw;
        }
        match dropped {
            Some(id) => Reply::Send(Command::Ask(Ask::Aside(AsideAsk::Drop(id)))),
            None => {
                (self.field, self.follows) = (Some(Draft::default()), true);
                Reply::Redraw
            }
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        // Why the last one was not asked stays above the list, wherever that is scrolled to.
        let mut above = 0;
        if let Some(why) = &self.problem {
            let place = indent(area, theme::INDENT);
            let why = why.as_str();
            wrap(why, 0, place.width.into(), |start, end| {
                let words = why.get(start..end).unwrap_or_default();
                paint(frame.buffer_mut(), row(place, above), words, theme::BAD);
                above += 1;
            });
        }
        let lines = self.lines();
        let mut rows = Vec::new();
        for line in &lines {
            let before = (1 + u16::from(line.quoted)) * theme::INDENT;
            let width = area.width.saturating_sub(before);
            wrap(&line.words, 0, width.into(), |start, end| {
                rows.push((line, line.words.get(start..end).unwrap_or_default()));
            });
        }
        // A row stays empty, as in the other lists.
        let top = above + 1;
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(top));
        let is = |(line, _): &(&Line, &str)| line.of == Some(self.picked);
        self.span = rows.iter().position(is).zip(rows.iter().rposition(is));
        if std::mem::take(&mut self.follows)
            && let Some((head, tail)) = self.span
        {
            self.scroll.show(tail);
            // The first line comes with what is said above it.
            if self.picked.is_none() {
                self.scroll.show(0);
            }
            self.scroll.show(head);
        }
        self.on_screen = false;
        for (at, (line, words)) in self.scroll.shown(&rows) {
            let mut place = row(area, at + top);
            if line.of == Some(self.picked) && !self.on_screen {
                paint(frame.buffer_mut(), place, theme::PICKED, theme::ACCENT);
                self.on_screen = true;
            }
            place = indent(place, theme::INDENT);
            if line.quoted {
                paint(frame.buffer_mut(), place, theme::QUOTE, theme::QUIET);
                place = indent(place, theme::INDENT);
            }
            // The field takes the place of the line that opens it.
            if line.of == Some(None)
                && let Some(field) = &self.field
            {
                let end = paint(frame.buffer_mut(), place, QUESTION, theme::PLAIN);
                field.draw_line(frame, indent(place, end - place.x), "");
                continue;
            }
            paint(frame.buffer_mut(), place, words, line.style);
        }
    }
}
