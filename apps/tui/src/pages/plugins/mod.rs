//! The user's own hooks and the plugins: what runs when, how it went, and what a folder would
//! bring.

mod install;

use std::time::{Duration, Instant};

use crossterm::event::KeyEvent;
use piecrust_client::plugins::{
    Manage, NO_GUARD, NO_HOOKS, NOT_USED, OF_THE_FOLDER, Plugin, Plugins, Runs, Whose,
};
use piecrust_client::{Ask, Command, Found, Yes};
use piecrust_core::{Session, Source, Sourced, Text, quoted};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use install::Reading;

use crate::shared::consent::Consent;
use crate::shared::draft::Draft;
use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["플러그인", "plugins"],
    key: None,
    about: "내 훅과 플러그인",
    does: Does::Open(|| Box::<Page>::default()),
};

/// Before a folder as it is typed.
const FOLDER: &str = "폴더: ";

/// What the user does beside looking at the list.
#[derive(Default)]
enum Doing {
    #[default]
    Nothing,
    /// Writes where a plugin lies.
    Names(Draft),
    Reads(Box<Reading>),
    /// Is asked whether this plugin goes.
    Removes(Text),
}

#[derive(Default)]
struct Page {
    found: Option<Result<Box<Plugins>, Text>>,
    does: Doing,
    /// By its name, so that a list that changed does not move the mark to another. `None` is the
    /// first.
    picked: Option<Whose>,
    /// The first and the last row of the picked one, as last drawn.
    span: Option<(usize, usize)>,
    /// The mark has moved, so the next frame goes to it.
    follows: bool,
    /// Something of the picked one was on the screen when last drawn.
    on_screen: bool,
    scroll: Scroll,
    /// The first time that the app told, and how long after it the last one was.
    born: Option<Instant>,
    now: Duration,
    consent: Consent,
}

/// One paragraph: what it says, how, how many columns in, and which of them it is a part of.
type Line = (String, Style, u16, Option<usize>);

/// A command may have many lines, and each of them stays below the line that says when it runs.
fn plugin(at: usize, plugin: &Plugin, runs: &Result<Runs, &'static str>, lines: &mut Vec<Line>) {
    let mut line = |words: String, style, deep| lines.push((words, style, deep, Some(at)));
    line(plugin.whose.name().to_owned(), theme::STRONG, 0);
    line(plugin.standing().to_owned(), theme::QUIET, 0);
    for fact in plugin.facts() {
        line(fact, theme::PLAIN, 2);
    }
    for hook in &plugin.hooks {
        line(hook.title(), theme::PLAIN, 2);
        for part in hook.command.as_str().lines() {
            line(part.to_owned(), theme::PLAIN, 4);
        }
        let runs = runs.as_ref().ok();
        if let Some(run) = runs.zip(hook.number).and_then(|(runs, it)| runs.0.get(&it)) {
            let told = format!("{}: {}", Runs::SOURCE.label(), run.standing());
            line(told, theme::QUIET, 4);
        }
    }
    if !plugin.unused.is_empty() {
        line(NOT_USED.into(), theme::STRONG, 2);
        for why in &plugin.unused {
            line(why.as_str().into(), theme::BAD, 4);
        }
    }
    lines.push((String::new(), theme::PLAIN, 0, None));
}

impl Page {
    fn each(&self) -> &[Plugin] {
        let shown = self.found.as_ref().and_then(|found| found.as_ref().ok());
        shown.map_or(&[], |shown| &shown.each)
    }

    fn picked(&self) -> usize {
        let is = |plugin: &Plugin| Some(&plugin.whose) == self.picked.as_ref();
        self.each().iter().position(is).unwrap_or_default()
    }

    fn picked_one(&self) -> Option<&Plugin> {
        self.each().get(self.picked())
    }

    /// What Space does. How things stand after an error is not known before they are read again.
    fn space(&self) -> Option<(&'static str, Manage)> {
        if let Some(Err(_)) = &self.found {
            return Some(("다시 읽기", Manage::List));
        }
        let one = self.picked_one()?;
        let (does, on) = one.offer()?;
        Some((does, Manage::Turn(one.whose.clone(), on)))
    }

    /// The name of the picked one, if it is a plugin, and the folder that it came from.
    fn installed(&self) -> Option<(&Text, Option<&Text>)> {
        let one = self.picked_one()?;
        match &one.whose {
            Whose::Mine => None,
            Whose::Plugin(name) => Some((name, one.from.as_ref())),
        }
    }

    fn read(&mut self, path: &str) -> Reply {
        let (reading, reply) = Reading::of(path);
        self.does = Doing::Reads(Box::new(reading));
        reply
    }

    /// What is taller than the screen is read row by row before the mark goes on. The wheel sends
    /// arrows too.
    fn step(&mut self, up: bool, key: &KeyEvent) -> Reply {
        if self.span.is_some_and(|span| self.scroll.toward(up, span)) {
            return Reply::Redraw;
        }
        let at = self.picked();
        let next = if up { at.checked_sub(1) } else { Some(at + 1) };
        let next = next.and_then(|next| self.each().get(next));
        match next.map(|next| next.whose.clone()) {
            Some(next) => {
                (self.picked, self.follows, self.span) = (Some(next), true, None);
                self.consent.gone();
                Reply::Redraw
            }
            // Before the first one and behind the last one there is text, too.
            None => self.scroll.key(key),
        }
    }

    fn lines(&self, session: &Session) -> Vec<Line> {
        let line = |words: &str, style, deep| (words.to_owned(), style, deep, None);
        let mut lines = vec![line(NO_GUARD, theme::QUIET, 0)];
        let shown = match &self.found {
            None => {
                lines.push(line("훅을 읽는 중입니다", theme::QUIET, 0));
                return lines;
            }
            Some(Err(why)) => {
                lines.push(line(why.as_str(), theme::PLAIN, 0));
                return lines;
            }
            Some(Ok(shown)) => shown,
        };
        let file = format!("파일 {}", shown.file.as_str());
        lines.push(line(&file, theme::QUIET, 0));
        lines.push(line("", theme::PLAIN, 0));
        if !shown.each.iter().any(|it| it.whose == Whose::Mine) {
            lines.push(line(NO_HOOKS, theme::PLAIN, 0));
            lines.push(line("", theme::PLAIN, 0));
        }
        let runs = Runs::read(session);
        if let Err(why) = runs {
            lines.push(line(why, theme::BAD, 0));
        }
        for (at, one) in shown.each.iter().enumerate() {
            plugin(at, one, &runs, &mut lines);
        }
        if !shown.of_the_folder.is_empty() {
            lines.push(line(OF_THE_FOLDER, theme::STRONG, 0));
            let found = shown.of_the_folder.iter();
            lines.extend(found.map(|path| line(path.as_str(), theme::PLAIN, 2)));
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

    fn answered(&mut self, ask: &Ask, found: Found) -> bool {
        let found = match &mut self.does {
            Doing::Reads(reading) => reading.installing.arrived(found),
            _ => Some(found),
        };
        let Some(Found::Plugins(found)) = found else {
            return true;
        };
        if matches!(ask, Ask::Plugins(Manage::Install { .. }))
            && let Doing::Reads(reading) = &mut self.does
            // What did not work is said there, too.
            && reading.installing.answered(found.as_ref().err())
        {
            self.does = Doing::Nothing;
        }
        self.found = Some(found);
        self.consent.gone();
        true
    }

    fn paste(&mut self, pasted: &str) -> Reply {
        if let Doing::Names(folder) = &mut self.does {
            folder.insert_line(pasted);
            return Reply::Redraw;
        }
        Reply::Nothing
    }

    fn tick(&mut self, now: Instant) -> bool {
        let born = *self.born.get_or_insert(now);
        self.now = now.saturating_duration_since(born);
        self.consent.tick(now)
    }

    fn covered(&mut self) {
        if let Doing::Reads(reading) = &mut self.does {
            reading.installing.on_screen(self.now, false);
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
        match &self.does {
            Doing::Nothing => {}
            Doing::Names(_) => return vec![keys::ENTER.to("읽어 보기"), keys::ESCAPE.to("취소")],
            Doing::Reads(reading) => return reading.hints(),
            Doing::Removes(_) => return vec![keys::ENTER.to("지우기"), keys::ESCAPE.to("취소")],
        }
        let mut hints = Vec::new();
        hints.extend(self.space().map(|(does, asked)| {
            let enables = matches!(asked, Manage::Turn(_, true));
            keys::TOGGLE
                .to(does)
                .once(!enables || self.consent.counts())
        }));
        if let Some((_, from)) = self.installed() {
            hints.extend(from.map(|_| keys::READ_AGAIN));
            hints.push(keys::DISCARD.to("지우기"));
        }
        if matches!(self.found, Some(Ok(_))) {
            hints.push(keys::INSTALL);
        }
        if self.each().len() > 1 {
            hints.extend([keys::UP.to("위"), keys::DOWN.to("아래")]);
        } else {
            hints.extend(self.scroll.hint());
        }
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        match &mut self.does {
            Doing::Nothing => {}
            does if keys::ESCAPE.is(key) => {
                *does = Doing::Nothing;
                return Reply::Redraw;
            }
            Doing::Names(folder) => {
                if !keys::ENTER.is(key) {
                    return Reply::redraw_if(folder.line_key(key));
                }
                let folder = folder.text().trim().to_owned();
                if folder.is_empty() {
                    return Reply::Say("플러그인이 있는 폴더의 경로를 적으세요");
                }
                return self.read(&folder);
            }
            Doing::Reads(reading) => return reading.key(key, self.now),
            Doing::Removes(name) => {
                if !keys::ENTER.is(key) {
                    return Reply::Nothing;
                }
                let gone = Manage::Remove(name.clone());
                self.does = Doing::Nothing;
                return Reply::Send(Command::Ask(Ask::Plugins(gone)));
            }
        }
        if keys::UP.is(key) || keys::DOWN.is(key) {
            return self.step(keys::UP.is(key), key);
        }
        if keys::INSTALL.is(key) && matches!(self.found, Some(Ok(_))) {
            self.does = Doing::Names(Draft::default());
            return Reply::Redraw;
        }
        let (space, again) = (keys::TOGGLE.is(key), keys::READ_AGAIN.is(key));
        if !space && !again && !keys::DISCARD.is(key) {
            return self.scroll.key(key);
        }
        // Not one that was scrolled away: the next frame brings it back.
        if self.picked_one().is_some() && !self.on_screen {
            self.follows = true;
            return Reply::Redraw;
        }
        if space {
            return match self.space() {
                Some((_, asked)) => {
                    if matches!(asked, Manage::Turn(_, true)) && self.consent.given() != Yes::Counts
                    {
                        return Reply::Nothing;
                    }
                    Reply::Send(Command::Ask(Ask::Plugins(asked)))
                }
                None => Reply::Nothing,
            };
        }
        match self.installed() {
            Some((_, Some(from))) if again => {
                let from = from.as_str().to_owned();
                self.read(&from)
            }
            Some((name, _)) if !again => {
                self.does = Doing::Removes(name.clone());
                Reply::Redraw
            }
            _ => Reply::Nothing,
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        let area = indent(area, theme::INDENT);
        if let Doing::Reads(reading) = &mut self.does {
            reading.draw(frame, area, self.now);
            return;
        }
        // The first row stays empty, as in the other lists, unless something is asked there.
        let mut top = 1;
        match &self.does {
            Doing::Names(folder) => {
                let line = row(area, 0);
                let end = paint(frame.buffer_mut(), line, FOLDER, theme::PLAIN);
                let place = indent(line, end - area.x);
                folder.draw_line(frame, place, "플러그인이 있는 폴더의 경로");
                top = 2;
            }
            Doing::Removes(name) => {
                let words = format!(
                    "{} 플러그인을 지울까요? 온 폴더는 그대로 남습니다",
                    quoted(name.as_str())
                );
                let mut at = 0;
                wrap(&words, 0, area.width.into(), |start, end| {
                    let words = words.get(start..end).unwrap_or_default();
                    paint(frame.buffer_mut(), row(area, at), words, theme::BUSY);
                    at += 1;
                });
                top = at + 1;
            }
            _ => {}
        }
        let lines = self.lines(session);
        let mut rows = Vec::new();
        for (line, style, deep, of) in &lines {
            let width = usize::from(area.width.saturating_sub(*deep));
            wrap(line, 0, width, |start, end| {
                rows.push((line.get(start..end).unwrap_or_default(), *style, *deep, *of));
            });
        }
        let height = usize::from(area.height).saturating_sub(top);
        self.scroll.fit(rows.len(), height);
        let offers_enable = matches!(self.space(), Some((_, Manage::Turn(_, true))));
        self.consent.drawn(offers_enable && rows.len() <= height);
        let picked = Some(self.picked());
        let is = |(.., of): &(&str, Style, u16, Option<usize>)| *of == picked;
        self.span = rows.iter().position(is).zip(rows.iter().rposition(is));
        if std::mem::take(&mut self.follows)
            && let Some((head, tail)) = self.span
        {
            self.scroll.show(tail);
            self.scroll.show(head);
        }
        // One alone needs no mark.
        let several = self.each().len() > 1;
        self.on_screen = false;
        for (at, (line, style, deep, of)) in self.scroll.shown(&rows) {
            let place = row(area, at + top);
            if *of == picked {
                if several && !self.on_screen {
                    let left = Rect {
                        x: area.x.saturating_sub(theme::INDENT),
                        width: theme::INDENT,
                        ..place
                    };
                    paint(frame.buffer_mut(), left, theme::PICKED, theme::ACCENT);
                }
                self.on_screen = true;
            }
            paint(frame.buffer_mut(), indent(place, *deep), line, *style);
        }
    }
}
