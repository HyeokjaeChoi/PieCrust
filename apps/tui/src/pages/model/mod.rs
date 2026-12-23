//! Which model answers and how much it thinks, and what the conversation has cost so far.

use crossterm::event::KeyEvent;
use piecrust_client::Command;
use piecrust_core::status::{Order, Status};
use piecrust_core::{Session, Source, Sourced};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, paint_clipped, row};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["모델", "model"],
    key: None,
    about: "모델과 추론 강도 고르기, 토큰과 비용",
    does: Does::Open(|| Box::<Page>::default()),
};

pub(crate) const COMPACT: Entry = Entry {
    names: ["압축", "compact"],
    key: None,
    about: "앞의 대화를 요약해 줄이기",
    does: Does::Send(|| Command::Order(Order::Compact)),
};

#[derive(Default)]
struct Page {
    /// What can be chosen, as last drawn.
    choices: Vec<Order>,
    /// The one that Enter chooses. At first the model in use.
    picked: Option<usize>,
    scroll: Scroll,
}

struct Row {
    text: String,
    style: Style,
    /// Its place in the choices.
    choice: Option<usize>,
    used: bool,
}

/// All rows, and what the choices in them order.
fn rows(status: &Status) -> (Vec<Row>, Vec<Order>) {
    let (mut rows, mut choices) = (Vec::new(), Vec::new());
    let line = |text: String, style| Row {
        text,
        style,
        choice: None,
        used: false,
    };
    rows.push(line("지금까지".into(), theme::STRONG));
    match &status.usage {
        Some(usage) => rows.extend(
            usage
                .lines()
                .into_iter()
                .map(|text| line(text, theme::PLAIN)),
        ),
        None => rows.push(line("아직 모릅니다".into(), theme::PLAIN)),
    }
    let models = status.models.iter().map(|model| {
        let used = status
            .model
            .as_ref()
            .is_some_and(|used| used.id == model.id);
        let order = Order::Model(model.id.as_str().to_owned());
        (model.name.as_str(), used, order)
    });
    let efforts = status.efforts.iter().map(|effort| {
        let used = status.effort == Some(*effort);
        (effort.words(), used, Order::Effort(*effort))
    });
    let groups: [(&str, Vec<_>); 2] =
        [("모델", models.collect()), ("추론 강도", efforts.collect())];
    for (title, group) in groups {
        rows.push(line(String::new(), theme::PLAIN));
        rows.push(line(title.into(), theme::STRONG));
        for (name, used, order) in group {
            rows.push(Row {
                choice: Some(choices.len()),
                used,
                ..line(name.to_owned(), theme::PLAIN)
            });
            choices.push(order);
        }
    }
    (rows, choices)
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "모델과 비용"
    }

    fn source(&self) -> Option<Source> {
        Some(Status::SOURCE)
    }

    fn hints(&self) -> Vec<Key> {
        if self.choices.is_empty() {
            return Vec::new();
        }
        vec![
            keys::ENTER.to("고르기"),
            keys::UP.to("위로"),
            keys::DOWN.to("아래로"),
        ]
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        let Some(picked) = self.picked else {
            return Reply::Nothing;
        };
        let next = if keys::ENTER.is(key) {
            let order = self.choices.get(picked).cloned();
            return order.map_or(Reply::Nothing, |order| Reply::Send(Command::Order(order)));
        } else if keys::UP.is(key) {
            picked.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            (picked + 1).min(self.choices.len().saturating_sub(1))
        } else {
            return Reply::Nothing;
        };
        self.picked = Some(next);
        Reply::redraw_if(next != picked)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        let (rows, choices) = rows(session.status());
        self.choices = choices;
        let used = rows.iter().find(|row| row.used).and_then(|row| row.choice);
        let last = self.choices.len().checked_sub(1);
        self.picked = last.map(|last| self.picked.or(used).unwrap_or_default().min(last));
        // The first row stays empty, as in the other lists.
        let at = rows
            .iter()
            .position(|row| row.choice.is_some() && row.choice == self.picked);
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        self.scroll.show(at.unwrap_or_default());
        let buffer = frame.buffer_mut();
        for (at, line) in self.scroll.shown(&rows) {
            let place = row(area, at + 1);
            if line.choice.is_some() && line.choice == self.picked {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
            }
            let place = indent(place, theme::INDENT);
            let end = paint_clipped(buffer, place, &line.text, line.style);
            if line.used {
                let rest = indent(place, end - place.x + theme::HINT_GAP);
                paint_clipped(buffer, rest, "쓰는 중", theme::ACCENT);
            }
        }
    }
}
