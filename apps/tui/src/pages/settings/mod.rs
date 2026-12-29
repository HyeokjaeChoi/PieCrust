//! What the user chooses: theme, notifications, status line and keys. The app writes the file.

use crossterm::event::KeyEvent;
use piecrust_client::{StatusPart, Theme};
use piecrust_core::{Session, Source};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay, Shown};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, paint_clipped, row, wrap};
use crate::shared::{Change, Place, Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["설정", "settings"],
    key: None,
    about: "테마, vim, 알림, 상태 줄, 단축키",
    does: Does::Open(|| Box::<Page>::default()),
};

/// Columns for the names.
const NAMES: u16 = 26;

/// What Enter is about.
#[derive(Clone, Copy)]
enum Choice {
    Theme,
    Vim,
    Notify,
    Status(StatusPart),
    /// The place of a slash command in [`Shown::keys`].
    Key(usize),
    Doctor,
}

#[derive(Default)]
struct Page {
    shown: Option<Shown>,
    picked: usize,
    /// The next key is the new one of the picked command.
    takes_key: bool,
    /// Why the last key was not taken.
    wrong: Option<&'static str>,
    scroll: Scroll,
}

/// Each row with what Enter does there. A heading does nothing.
fn rows(shown: &Shown) -> Vec<(Option<Choice>, String, String)> {
    let heading = |words: &str| (None, words.to_owned(), String::new());
    let choice = |choice, name: &str, value: &str| {
        let name = format!("  {name}");
        (Some(choice), name, value.to_owned())
    };
    let on = |is| if is { "켬" } else { "끔" };
    let settings = &shown.settings;
    let mut rows = vec![
        heading("화면"),
        choice(Choice::Theme, "테마", settings.theme.words()),
        heading("입력"),
        choice(Choice::Vim, "vim 방식", on(settings.vim)),
        heading("알림"),
        choice(Choice::Notify, "터미널이 앞에 없을 때", on(settings.notify)),
        heading("상태 줄"),
    ];
    rows.extend(StatusPart::ALL.into_iter().map(|part| {
        let shows = settings.status.contains(&part);
        choice(Choice::Status(part), part.words(), on(shows))
    }));
    rows.push(heading("단축키"));
    rows.extend(shown.keys.iter().enumerate().map(|(at, (entry, key))| {
        let name = format!("/{}", entry.names[0]);
        let key = if key.is_empty() { "없음" } else { key };
        choice(Choice::Key(at), &name, key)
    }));
    rows.push(heading("진단"));
    rows.push(choice(Choice::Doctor, "세션이 열리지 않을 때", "열기"));
    rows
}

impl Page {
    fn choices(&self) -> Vec<Choice> {
        let rows = self.shown.as_ref().map(rows).unwrap_or_default();
        rows.into_iter().filter_map(|(choice, ..)| choice).collect()
    }

    fn picked(&self) -> Option<Choice> {
        self.choices().get(self.picked).copied()
    }

    /// The slash command, in English, of the picked row.
    fn command(&self) -> Option<&'static str> {
        match self.picked()? {
            Choice::Key(at) => Some(self.shown.as_ref()?.keys.get(at)?.0.names[1]),
            _ => None,
        }
    }

    fn choose(&mut self) -> Reply {
        let (Some(choice), Some(shown)) = (self.picked(), &self.shown) else {
            return Reply::Nothing;
        };
        let settings = &shown.settings;
        let change = match choice {
            Choice::Theme => {
                let mut themes = Theme::ALL.into_iter().cycle();
                themes.find(|theme| *theme == settings.theme);
                Change::Theme(themes.next().unwrap_or_default())
            }
            Choice::Vim => Change::Vim(!settings.vim),
            Choice::Notify => Change::Notify(!settings.notify),
            Choice::Status(part) => Change::Status(part, !settings.status.contains(&part)),
            Choice::Key(_) => {
                self.takes_key = true;
                return Reply::Redraw;
            }
            Choice::Doctor => return Reply::Go(Place::Doctor),
        };
        Reply::Change(change)
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "설정"
    }

    fn source(&self) -> Option<Source> {
        None
    }

    fn configure(&mut self, shown: Shown) {
        self.shown = Some(shown);
    }

    fn hints(&self) -> Vec<Key> {
        if self.takes_key {
            return vec![keys::ESCAPE.to("그만두기")];
        }
        let mut hints = vec![keys::ENTER.to("바꾸기")];
        if self.command().is_some() {
            hints.push(keys::DISCARD.to("원래 키로"));
        }
        hints.extend([keys::UP.to("위"), keys::DOWN.to("아래")]);
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if self.takes_key {
            self.wrong = None;
            if keys::ESCAPE.is(key) {
                self.takes_key = false;
                return Reply::Redraw;
            }
            let (Some(chord), Some(command)) = (keys::chord(key), self.command()) else {
                self.wrong = Some("Ctrl이나 Alt와 영문 글자, 또는 F1~F12를 누르세요");
                return Reply::Redraw;
            };
            self.takes_key = false;
            return Reply::Change(Change::Key(command, Some(chord)));
        }
        if keys::UP.is(key) {
            let moved = self.picked > 0;
            self.picked = self.picked.saturating_sub(1);
            Reply::redraw_if(moved)
        } else if keys::DOWN.is(key) {
            let moved = self.picked + 1 < self.choices().len();
            self.picked += usize::from(moved);
            Reply::redraw_if(moved)
        } else if keys::ENTER.is(key) {
            self.choose()
        } else if keys::DISCARD.is(key)
            && let Some(command) = self.command()
        {
            Reply::Change(Change::Key(command, None))
        } else {
            Reply::Nothing
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let Some(shown) = &self.shown else {
            return;
        };
        let buffer = frame.buffer_mut();
        let problem = self.wrong.or(shown.problem.as_deref());
        let told = self
            .takes_key
            .then_some("새 키를 누르세요")
            .filter(|_| problem.is_none());
        let inner = indent(area, theme::INDENT);
        let message = problem
            .map(|words| (words, theme::BAD))
            .or_else(|| told.map(|words| (words, theme::BUSY)));
        // All of why a key was not taken, also on a narrow terminal.
        let mut top = 0;
        if let Some((words, style)) = message {
            wrap(words, 0, inner.width.max(1).into(), |start, end| {
                let line = words.get(start..end).unwrap_or_default();
                paint(buffer, row(inner, top), line, style);
                top += 1;
            });
        }
        let top = top.max(1);
        let mut choices = 0;
        let rows: Vec<_> = rows(shown)
            .into_iter()
            .map(|(choice, name, value)| {
                let picked = choice.is_some() && choices == self.picked;
                choices += usize::from(choice.is_some());
                (picked, choice.is_none(), name, value)
            })
            .collect();
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(top));
        let picked = rows.iter().position(|(picked, ..)| *picked);
        self.scroll.show(picked.unwrap_or_default());
        for (at, (picked, heading, name, value)) in self.scroll.shown(&rows) {
            let place = row(area, at + top);
            if *picked {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
            }
            let place = indent(place, theme::INDENT);
            let style = if *heading {
                theme::STRONG
            } else {
                theme::PLAIN
            };
            paint_clipped(buffer, place, name, style);
            paint_clipped(buffer, indent(place, NAMES), value, theme::ACCENT);
        }
    }
}
