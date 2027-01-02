//! What the session costs, its limit, and the choices that change its cost. The numbers and
//! their words are those of `Cost`, so that both UIs say the same.

use crossterm::event::KeyEvent;
use piecrust_client::{Command, Yes};
use piecrust_core::cost::{self, Cost};
use piecrust_core::status::Order;
use piecrust_core::{Session, Source, Sourced};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::consent::Consent;
use crate::shared::draft::Draft;
use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["비용", "cost"],
    key: None,
    about: "지금까지 든 비용, 한도, 빠른 모드",
    does: Does::Open(|| Box::<Page>::default()),
};

/// Before a limit as it is typed.
const LIMIT: &str = "한도(달러): ";

#[derive(Default)]
struct Page {
    /// What can be chosen, as last drawn. `None` writes a limit.
    choices: Vec<Option<Order>>,
    /// The one that Enter chooses. At first the limit, which is also the way out of a record
    /// that is damaged.
    picked: usize,
    /// The limit as it is typed.
    field: Option<Draft>,
    scroll: Scroll,
    /// The row of the picked one and the screen that the scroll last went to. While both stay,
    /// the keys can scroll on past the first and the last choice.
    followed: Option<(usize, Rect)>,
    /// The picked one was on the screen when last drawn.
    on_screen: bool,
    consent: Consent,
}

/// One paragraph.
struct Line {
    words: String,
    style: Style,
    /// Further in: what is said about a choice.
    deep: bool,
    /// The choice that it is a part of.
    choice: Option<usize>,
    /// Of a switch.
    on: Option<bool>,
}

fn line(words: impl Into<String>, style: Style) -> Line {
    Line {
        words: words.into(),
        style,
        deep: false,
        choice: None,
        on: None,
    }
}

/// All paragraphs, and what the choices in them order.
fn lines(cost: &Cost) -> (Vec<Line>, Vec<Option<Order>>) {
    let (mut lines, mut choices) = (Vec::new(), Vec::new());
    let blank = || line("", theme::PLAIN);
    if let Some(problem) = cost.problem() {
        lines.extend([line(problem, theme::BAD), blank()]);
    }
    lines.push(line("지금까지", theme::STRONG));
    lines.push(line(format!("{} (추정)", cost.sum()), theme::PLAIN));
    let facts = cost.facts().into_iter();
    lines.extend(facts.map(|(name, value)| line(format!("{name}: {value}"), theme::PLAIN)));

    lines.extend([blank(), line("한도", theme::STRONG)]);
    let none = (cost.limit.is_some() || cost.damaged)
        .then_some(("한도 없이 계속하기", Some(Order::Limit(None))));
    for (words, order) in std::iter::once(("한도 정하기", None)).chain(none) {
        lines.push(Line {
            choice: Some(choices.len()),
            ..line(words, theme::PLAIN)
        });
        choices.push(order);
    }

    for group in cost.groups() {
        lines.extend([
            blank(),
            line(group.title, theme::STRONG),
            line(format!("{} {}", group.note, group.more), theme::QUIET),
        ]);
        for switch in group.switches {
            let choice = Some(choices.len());
            lines.push(Line {
                choice,
                on: Some(switch.on),
                ..line(switch.name, theme::PLAIN)
            });
            lines.push(Line {
                choice,
                deep: true,
                ..line(switch.about, theme::QUIET)
            });
            choices.push(Some(switch.order));
        }
    }
    lines.extend([blank(), line(Cost::note(), theme::QUIET)]);
    (lines, choices)
}

impl Page {
    /// Has the picked choice on the screen, with what is above the first and below the last one.
    fn follow(&mut self, rows: &[(&Line, &str)], area: Rect) {
        let is = |(line, _): &(&Line, &str)| line.choice == Some(self.picked);
        let (Some(head), Some(tail)) = (rows.iter().position(is), rows.iter().rposition(is)) else {
            return;
        };
        if self.followed.replace((head, area)) == Some((head, area)) {
            return;
        }
        let last = self.picked + 1 == self.choices.len();
        self.scroll.show(if last { rows.len() - 1 } else { tail });
        self.scroll.show(if self.picked == 0 { 0 } else { head });
        // On a low screen the name comes before what is around it.
        self.scroll.show(head);
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "비용"
    }

    fn consent(&mut self) -> Option<&mut Consent> {
        Some(&mut self.consent)
    }

    fn source(&self) -> Option<Source> {
        Some(Cost::SOURCE)
    }

    fn hints(&self) -> Vec<Key> {
        if self.field.is_some() {
            return vec![keys::ENTER.to("정하기"), keys::ESCAPE.to("취소")];
        }
        // A limit is only written after it.
        let writes = matches!(self.choices.get(self.picked), Some(None));
        vec![
            keys::ENTER
                .to("고르기")
                .once(writes || (self.on_screen && self.consent.counts())),
            keys::UP.to("위로"),
            keys::DOWN.to("아래로"),
        ]
    }

    fn paste(&mut self, pasted: &str) -> Reply {
        if let Some(field) = &mut self.field {
            field.insert_line(pasted);
        }
        Reply::redraw_if(self.field.is_some())
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if let Some(field) = &mut self.field {
            if keys::ENTER.is(key) {
                let Some(limit) = cost::amount(field.text()) else {
                    return Reply::Say("5나 0.5처럼 달러로 적으세요");
                };
                self.field = None;
                return Reply::Send(Command::Order(Order::Limit(Some(limit))));
            }
            if keys::ESCAPE.is(key) {
                self.field = None;
                return Reply::Redraw;
            }
            return Reply::redraw_if(field.line_key(key));
        }
        if keys::ENTER.is(key) {
            // Not one that was scrolled away: the next frame brings it back.
            if !self.on_screen {
                self.followed = None;
                return Reply::Redraw;
            }
            match self.choices.get(self.picked) {
                Some(Some(_)) if self.consent.given() != Yes::Counts => Reply::Nothing,
                Some(Some(order)) => Reply::Send(Command::Order(order.clone())),
                Some(None) => {
                    self.field = Some(Draft::default());
                    Reply::Redraw
                }
                None => Reply::Nothing,
            }
        } else if keys::UP.is(key) && self.picked > 0 {
            self.picked -= 1;
            // Not drawn yet: an Enter in the same batch must wait for the frame.
            self.on_screen = false;
            Reply::Redraw
        } else if keys::DOWN.is(key) && self.picked + 1 < self.choices.len() {
            self.picked += 1;
            self.on_screen = false;
            Reply::Redraw
        } else {
            // Before the first choice and behind the last one there is text, too.
            self.scroll.key(key)
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        let (lines, choices) = lines(session.cost());
        let marked = self.choices.get(self.picked).cloned();
        let before = std::mem::replace(&mut self.choices, choices).len();
        // "한도 없이" comes and goes above the switches. The mark stays on its own.
        if self.picked > 0 {
            self.picked = (self.picked + self.choices.len()).saturating_sub(before);
        }
        // The mark moves by a key only, but a switch under it may do the opposite now.
        if marked.as_ref() != self.choices.get(self.picked) {
            self.consent.gone();
        }
        self.consent.drawn(true);
        let text = |line: &Line| {
            let left = if line.deep {
                theme::QUOTE_INDENT
            } else {
                theme::INDENT
            };
            indent(area, left)
        };
        let mut rows = Vec::new();
        for line in &lines {
            wrap(&line.words, 0, text(line).width.into(), |start, end| {
                rows.push((line, line.words.get(start..end).unwrap_or_default()));
            });
        }
        // The first row stays empty, as in the other lists.
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        self.follow(&rows, area);
        self.on_screen = false;
        for (at, (line, words)) in self.scroll.shown(&rows) {
            // The row of the name of a choice, not those that are said about it.
            let named = line.choice.filter(|_| !line.deep);
            if named == Some(self.picked) {
                let mark = row(area, at + 1);
                paint(frame.buffer_mut(), mark, theme::PICKED, theme::ACCENT);
                self.on_screen = true;
            }
            let place = row(text(line), at + 1);
            // The first choice is where the limit is written.
            if named == Some(0)
                && let Some(field) = &self.field
            {
                let end = paint(frame.buffer_mut(), place, LIMIT, theme::PLAIN);
                field.draw_line(frame, indent(place, end - place.x), "");
                continue;
            }
            let end = paint(frame.buffer_mut(), place, words, line.style);
            if let Some(on) = line.on {
                let (state, style) = if on {
                    ("켜짐", theme::ACCENT)
                } else {
                    ("꺼짐", theme::QUIET)
                };
                let rest = indent(place, end - place.x + theme::HINT_GAP);
                paint(frame.buffer_mut(), rest, state, style);
            }
        }
    }
}
