//! Which model answers and how much it thinks, and how many tokens that took so far. For a maker
//! without a key, what becomes of what it gets and how to put the key in.

use crossterm::event::KeyEvent;
use piecrust_client::Command;
use piecrust_core::makers::Maker;
use piecrust_core::status::{Model, Order, Status};
use piecrust_core::{Session, Source, Sourced, Text};
use piecrust_core::{cost, keys as maker_keys};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, paint_clipped, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["모델", "model"],
    key: None,
    about: "모델과 추론 강도 고르기, 제공사의 API key, 토큰",
    does: Does::Open(|| Box::<Page>::default()),
};

pub(crate) const COMPACT: Entry = Entry {
    names: ["압축", "compact"],
    key: None,
    about: "앞의 대화를 요약해 줄이기",
    does: Does::Send(|| Command::Order(Order::Compact)),
};

#[derive(Clone, PartialEq, Eq)]
enum Choice {
    Order(Order),
    /// It has no key.
    About(&'static Maker),
}

#[derive(Default)]
struct Page {
    /// What can be chosen, as last drawn.
    choices: Vec<Choice>,
    /// The maker that is shown in place of the list.
    about: Option<&'static Maker>,
    /// The one that Enter chooses. At first the model in use. By what it is, so that a list that
    /// changed does not put another one under the mark.
    picked: Option<Choice>,
    /// One was picked before. If that is gone and no model is in use, no other one is picked until
    /// the user moves the mark.
    began: bool,
    scroll: Scroll,
}

struct Row {
    text: String,
    style: Style,
    /// Its place in the choices.
    choice: Option<usize>,
    used: bool,
    /// [`cost::fast`] stands behind it.
    fast: bool,
}

/// All rows, and what the choices in them order. `fast` holds the models that run in fast mode,
/// which a narrow screen says below the name.
fn rows(status: &Status, fast: &[Text], narrow: bool) -> (Vec<Row>, Vec<Choice>) {
    let (mut rows, mut choices) = (Vec::new(), Vec::new());
    let line = |text: String, style| Row {
        text,
        style,
        choice: None,
        used: false,
        fast: false,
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
    let model = |model: &Model| {
        let used = status
            .model
            .as_ref()
            .is_some_and(|used| used.id == model.id);
        let order = Order::Model(model.id.as_str().to_owned());
        let fast = fast.contains(&model.id);
        let name = model.name.as_str().to_owned();
        (name, used, fast, Choice::Order(order))
    };
    let (ready, without): (Vec<_>, Vec<_>) = status
        .by_maker()
        .into_iter()
        .partition(|(_, models)| !models.is_empty());
    let mut groups: Vec<(String, Vec<_>)> = Vec::new();
    for (maker, models) in ready {
        let untried = match maker.tried {
            true => String::new(),
            false => format!(" ({})", maker_keys::UNTRIED),
        };
        let title = format!("{} 모델{untried}", maker.name);
        groups.push((title, models.into_iter().map(model).collect()));
    }
    let efforts = status.efforts.iter().map(|effort| {
        let used = status.effort == Some(*effort);
        let order = Choice::Order(Order::Effort(*effort));
        (effort.words().to_owned(), used, false, order)
    });
    groups.push(("추론 강도".to_owned(), efforts.collect()));
    // Before pi has said its models, nobody knows which have one.
    if !status.models.is_empty() && !without.is_empty() {
        let about = |(maker, _): (&'static Maker, _)| {
            (maker.name.to_owned(), false, false, Choice::About(maker))
        };
        let title = "API key가 없는 제공사".to_owned();
        groups.push((title, without.into_iter().map(about).collect()));
    }
    for (title, group) in groups {
        rows.push(line(String::new(), theme::PLAIN));
        rows.push(line(title, theme::STRONG));
        for (name, used, fast, choice) in group {
            let style = match choice {
                Choice::Order(_) => theme::PLAIN,
                Choice::About(_) => theme::QUIET,
            };
            rows.push(Row {
                choice: Some(choices.len()),
                used,
                fast: fast && !narrow,
                ..line(name, style)
            });
            if fast && narrow {
                rows.push(line(format!("  {}", cost::fast()), theme::BUSY));
            }
            choices.push(choice);
        }
    }
    (rows, choices)
}

impl Page {
    /// Where the mark is.
    fn place(&self) -> Option<usize> {
        let picked = self.picked.as_ref()?;
        self.choices.iter().position(|choice| choice == picked)
    }

    fn draw_about(&mut self, frame: &mut Frame, area: Rect, maker: &Maker) {
        let area = indent(area, theme::INDENT);
        let parts = maker_keys::page(maker);
        let mut rows = Vec::new();
        for (title, words) in &parts {
            for (text, style, deep) in [
                (*title, theme::STRONG, 0),
                (words.as_str(), theme::PLAIN, theme::INDENT),
            ] {
                let width = usize::from(area.width.saturating_sub(deep));
                wrap(text, 0, width, |start, end| {
                    rows.push((text.get(start..end).unwrap_or_default(), style, deep));
                });
            }
        }
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        for (at, (text, style, deep)) in self.scroll.shown(&rows) {
            let place = indent(row(area, at + 1), *deep);
            paint(frame.buffer_mut(), place, text, *style);
        }
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        match self.about {
            Some(_) => "제공사의 API key",
            None => "모델",
        }
    }

    fn source(&self) -> Option<Source> {
        self.about.is_none().then_some(Status::SOURCE)
    }

    fn hints(&self) -> Vec<Key> {
        if self.about.is_some() {
            let own = [keys::ENTER.to("명령 복사"), keys::ESCAPE.to("목록으로")];
            return own.into_iter().chain(self.scroll.hint()).collect();
        }
        let does = match self.place().and_then(|picked| self.choices.get(picked)) {
            None => return Vec::new(),
            Some(Choice::Order(_)) => "고르기",
            Some(Choice::About(_)) => "API key 넣는 법",
        };
        vec![
            keys::ENTER.to(does),
            keys::UP.to("위로"),
            keys::DOWN.to("아래로"),
        ]
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if let Some(maker) = self.about {
            if keys::ESCAPE.is(key) {
                (self.about, self.scroll) = (None, Scroll::default());
                return Reply::Redraw;
            }
            if keys::ENTER.is(key) {
                return Reply::Copy(maker_keys::command(maker));
            }
            return self.scroll.key(key);
        }
        let at = self.place();
        let next = if keys::ENTER.is(key) {
            if at.is_none() {
                return Reply::Nothing;
            }
            return match self.picked.clone() {
                None => Reply::Nothing,
                Some(Choice::Order(order)) => Reply::Send(Command::Order(order)),
                Some(Choice::About(maker)) => {
                    (self.about, self.scroll) = (Some(maker), Scroll::default());
                    Reply::Redraw
                }
            };
        } else if keys::UP.is(key) {
            at.map_or(0, |at| at.saturating_sub(1))
        } else if keys::DOWN.is(key) {
            at.map_or(0, |at| (at + 1).min(self.choices.len().saturating_sub(1)))
        } else {
            return Reply::Nothing;
        };
        let picked = self.choices.get(next).cloned();
        let moved = picked.is_some() && picked != self.picked;
        if moved {
            self.picked = picked;
        }
        Reply::redraw_if(moved)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        if let Some(maker) = self.about {
            return self.draw_about(frame, area, maker);
        }
        let narrow = area.width < theme::NUMBERS_FROM;
        let (rows, choices) = rows(session.status(), &session.cost().fast, narrow);
        self.choices = choices;
        let used = rows.iter().find(|row| row.used).and_then(|row| row.choice);
        let used_model = session
            .status()
            .model
            .as_ref()
            .map(|model| Choice::Order(Order::Model(model.id.as_str().to_owned())));
        if !self.began {
            self.picked = self.choices.get(used.unwrap_or_default()).cloned();
            self.began = self.picked.is_some();
        } else if self.place().is_none() {
            self.picked = used_model.filter(|choice| self.choices.contains(choice));
        }
        let picked = self.place();
        // The first row stays empty, as in the other lists.
        let at = rows
            .iter()
            .position(|row| row.choice.is_some() && row.choice == picked);
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        self.scroll.show(at.unwrap_or_default());
        let buffer = frame.buffer_mut();
        for (at, line) in self.scroll.shown(&rows) {
            let place = row(area, at + 1);
            if line.choice.is_some() && line.choice == picked {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
            }
            let place = indent(place, theme::INDENT);
            let mut end = paint_clipped(buffer, place, &line.text, line.style);
            let notes = [
                line.used.then(|| ("쓰는 중".to_owned(), theme::ACCENT)),
                line.fast.then(|| (cost::fast(), theme::BUSY)),
            ];
            for (note, style) in notes.into_iter().flatten() {
                let rest = indent(place, end - place.x + theme::HINT_GAP);
                end = paint_clipped(buffer, rest, &note, style);
            }
        }
    }
}
