//! The user's own hooks: what runs when, and how it went.

use crossterm::event::KeyEvent;
use piecrust_client::plugins::{
    Manage, NO_GUARD, NO_HOOKS, NOT_USED, OF_THE_FOLDER, Plugin, Plugins, Runs,
};
use piecrust_client::{Ask, Command, Found, Yes};
use piecrust_core::{Session, Source, Sourced, Text};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::consent::Consent;
use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["플러그인", "plugins"],
    key: None,
    about: "정해진 때에 도는 내 훅과 그 결과",
    does: Does::Open(|| Box::<Page>::default()),
};

#[derive(Default)]
struct Page {
    found: Option<Result<Box<Plugins>, Text>>,
    scroll: Scroll,
    consent: Consent,
}

/// One paragraph: what it says, how, and how many columns in.
type Line = (String, Style, u16);

/// A command may have many lines, and each of them stays below the line that says when it runs.
fn hooks(plugin: &Plugin, runs: &Result<Runs, &'static str>, lines: &mut Vec<Line>) {
    let (state, ..) = plugin.offer();
    lines.push((plugin.whose.name().to_owned(), theme::STRONG, 0));
    lines.push((state.to_owned(), theme::QUIET, 0));
    for hook in &plugin.hooks {
        lines.push((hook.title(), theme::PLAIN, 2));
        let command = hook.command.as_str().lines();
        lines.extend(command.map(|line| (line.to_owned(), theme::PLAIN, 4)));
        if let Some(run) = runs.as_ref().ok().and_then(|runs| runs.0.get(&hook.number)) {
            let told = format!("{}: {}", Runs::SOURCE.label(), run.standing());
            lines.push((told, theme::QUIET, 4));
        }
    }
    if !plugin.unused.is_empty() {
        lines.push((NOT_USED.into(), theme::STRONG, 2));
        let unused = plugin.unused.iter();
        lines.extend(unused.map(|why| (why.as_str().into(), theme::BAD, 4)));
    }
    lines.push((String::new(), theme::PLAIN, 0));
}

impl Page {
    /// The entry that Space turns on or off.
    fn mine(&self) -> Option<&Plugin> {
        self.found.as_ref()?.as_ref().ok()?.each.first()
    }

    fn lines(&self, session: &Session) -> Vec<Line> {
        let mut lines = vec![(NO_GUARD.into(), theme::QUIET, 0)];
        let shown = match &self.found {
            None => {
                lines.push(("훅을 읽는 중입니다".into(), theme::QUIET, 0));
                return lines;
            }
            Some(Err(why)) => {
                lines.push((why.as_str().into(), theme::PLAIN, 0));
                return lines;
            }
            Some(Ok(shown)) => shown,
        };
        lines.push((format!("파일 {}", shown.file.as_str()), theme::QUIET, 0));
        lines.push((String::new(), theme::PLAIN, 0));
        if shown.each.is_empty() {
            lines.push((NO_HOOKS.into(), theme::PLAIN, 0));
            lines.push((String::new(), theme::PLAIN, 0));
        }
        let runs = Runs::read(session);
        if let Err(why) = runs {
            lines.push((why.into(), theme::BAD, 0));
        }
        for plugin in &shown.each {
            hooks(plugin, &runs, &mut lines);
        }
        if !shown.of_the_folder.is_empty() {
            lines.push((OF_THE_FOLDER.into(), theme::STRONG, 0));
            let found = shown.of_the_folder.iter();
            lines.extend(found.map(|path| (path.as_str().into(), theme::PLAIN, 2)));
        }
        lines
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "플러그인"
    }

    fn ask(&self) -> Option<Ask> {
        Some(Ask::Plugins(Manage::List))
    }

    fn arrived(&mut self, found: Found) {
        if let Found::Plugins(found) = found {
            self.found = Some(found);
            self.consent.gone();
        }
    }

    fn consent(&mut self) -> Option<&mut Consent> {
        Some(&mut self.consent)
    }

    /// How each went says it for itself.
    fn source(&self) -> Option<Source> {
        None
    }

    fn hints(&self) -> Vec<Key> {
        let offer = self.mine().map(|mine| {
            let (_, does, on) = mine.offer();
            keys::TOGGLE.to(does).once(!on || self.consent.counts())
        });
        offer.into_iter().chain(self.scroll.hint()).collect()
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if let Some(mine) = self.mine()
            && keys::TOGGLE.is(key)
        {
            let on = mine.offer().2;
            if on && self.consent.given() != Yes::Counts {
                return Reply::Nothing;
            }
            let turn = Manage::Turn(mine.whose.clone(), on);
            return Reply::Send(Command::Ask(Ask::Plugins(turn)));
        }
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        let area = indent(area, theme::INDENT);
        let lines = self.lines(session);
        let mut rows = Vec::new();
        for (line, style, deep) in &lines {
            let width = usize::from(area.width.saturating_sub(*deep));
            wrap(line, 0, width, |start, end| {
                rows.push((line.get(start..end).unwrap_or_default(), *style, *deep));
            });
        }
        // The first row stays empty, as in the other lists.
        let height = usize::from(area.height).saturating_sub(1);
        self.scroll.fit(rows.len(), height);
        self.consent
            .drawn(self.mine().is_some() && rows.len() <= height);
        for (at, (line, style, deep)) in self.scroll.shown(&rows) {
            let place = indent(row(area, at + 1), *deep);
            paint(frame.buffer_mut(), place, line, *style);
        }
    }
}
