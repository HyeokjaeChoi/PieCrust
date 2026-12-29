//! The messages of the user, to begin a new session with the conversation before one of them, with
//! or without the files of then. Above them, how to undo that files were put back.

mod files;

use std::time::SystemTime;

use crossterm::event::KeyEvent;
use piecrust_client::branching::{self, Prompt};
use piecrust_client::points::WaysBack;
use piecrust_client::{Ask, Command, Found, days_until, size};
use piecrust_core::{ItemId, Session, Source, Text};
use ratatui::Frame;
use ratatui::layout::Rect;

use self::files::{Files, Of};
use crate::shared::consent::Consent;
use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{age, indent, paint, paint_clipped, paint_wrapped, row, width};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["갈라내기", "fork"],
    key: None,
    about: "이전 대화에서 새 세션, 파일 되돌리기",
    does: Does::Open(|| Box::<Page>::default()),
};

const ABOUT: &str = "고른 메시지 앞까지의 대화로 새 세션을 만들고, 그 메시지는 입력란에 \
                     둡니다. 이 세션은 남고 파일은 그대로입니다";
const ABOUT_WAY: &str = "Enter로 파일 목록을 보고, 되돌리기 전으로 돌릴 것을 고릅니다";

/// What the mark can be on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    /// A time that files were put back.
    Way(u64),
    Message(ItemId),
}

#[derive(Default)]
struct Page {
    /// As last drawn, the newest first.
    prompts: Vec<Prompt>,
    /// None until they have come.
    ways: WaysBack,
    /// By what it is, so that a message that comes meanwhile does not move the mark.
    picked: Option<Spot>,
    /// The list of files, over the messages.
    files: Option<Files>,
    waits: bool,
    refused: Option<Text>,
    scroll: Scroll,
}

struct Line {
    words: String,
    style: ratatui::style::Style,
    spot: Option<Spot>,
}

fn line(words: impl Into<String>, style: ratatui::style::Style) -> Line {
    Line {
        words: words.into(),
        style,
        spot: None,
    }
}

impl Page {
    fn spots(&self) -> impl Iterator<Item = Spot> {
        let ways = self.ways.ways.iter().map(|way| Spot::Way(way.run));
        let messages = self.prompts.iter();
        ways.chain(messages.map(|prompt| Spot::Message(prompt.before)))
    }

    fn prompt(&self) -> Option<&Prompt> {
        let is = |prompt: &&Prompt| Some(Spot::Message(prompt.before)) == self.picked;
        self.prompts.iter().find(is)
    }

    /// Shows the list of files and asks for it.
    fn list_files(&mut self, of: Of) -> Reply {
        let files = Files::new(of);
        let ask = Ask::Points(files.at());
        (self.files, self.refused) = (Some(files), None);
        Reply::Send(Command::Ask(ask))
    }

    fn files_key(&mut self, key: &KeyEvent) -> Reply {
        if keys::ESCAPE.is(key) {
            (self.files, self.refused) = (None, None);
            return Reply::Redraw;
        }
        // The first Enter after a refusal brings the button back.
        if keys::ENTER.is(key) && self.refused.take().is_some() {
            return Reply::Redraw;
        }
        let Some(files) = &mut self.files else {
            return Reply::Nothing;
        };
        let reply = files.key(key);
        match reply {
            Reply::Branch(..) | Reply::TakeBack(..) => (self.waits, self.refused) = (true, None),
            Reply::Redraw => self.refused = None,
            _ => {}
        }
        reply
    }

    fn lines(&self, columns: usize) -> Vec<Line> {
        let mut lines = Vec::new();
        if !self.ways.ways.is_empty() {
            // Where they come from is not cut: it has a row of its own where there is no room.
            let label = Source::Outside.label();
            let title = format!("되돌리기 취소 · {label}");
            if width(&title) <= columns {
                lines.push(line(title, theme::STRONG));
            } else {
                lines.push(line("되돌리기 취소", theme::STRONG));
                lines.push(line(label, theme::QUIET));
            }
            let takes = size(self.ways.bytes);
            let takes = format!("되돌리기 전의 파일이 {takes}를 씁니다");
            lines.push(line(takes, theme::QUIET));
            let now = SystemTime::now();
            for way in &self.ways.ways {
                let words = format!(
                    "{} 되돌림 · 파일 {}개 · {} 남음",
                    age(Some(now), way.at),
                    way.files,
                    days_until(way.until, now),
                );
                lines.push(Line {
                    spot: Some(Spot::Way(way.run)),
                    ..line(words, theme::PLAIN)
                });
            }
            lines.push(line("", theme::PLAIN));
            let title = format!("메시지 · {}", Source::Inside.label());
            lines.push(line(title, theme::STRONG));
        }
        for prompt in &self.prompts {
            // As the list of sessions calls a message that was files only.
            let words = match prompt.written.trim() {
                "" => "첨부 파일".to_owned(),
                _ => prompt.written.replace('\n', " ↵ "),
            };
            lines.push(Line {
                spot: Some(Spot::Message(prompt.before)),
                ..line(words, theme::PLAIN)
            });
        }
        lines
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        match &self.files {
            Some(Files { of: Of::Way(_), .. }) => "되돌리기 취소",
            _ => "이전 대화에서 새 세션",
        }
    }

    fn ask(&self) -> Option<Ask> {
        Some(Ask::WaysBack)
    }

    fn consent(&mut self) -> Option<&mut Consent> {
        self.files.as_mut().map(|files| &mut files.consent)
    }

    /// How far down the list of files the mark is.
    fn about(&self) -> String {
        self.files.as_ref().map_or_else(String::new, Files::about)
    }

    /// With ways back there are two sections, which say it themselves.
    fn source(&self) -> Option<Source> {
        let messages = self.files.is_none() && self.ways.ways.is_empty();
        (messages && !self.prompts.is_empty()).then_some(Source::Inside)
    }

    fn arrived(&mut self, found: Found) {
        match found {
            Found::Branch(answer) | Found::TakeBack(answer) => {
                (self.waits, self.refused) = (false, answer.err());
            }
            Found::WaysBack(ways) => self.ways = ways.unwrap_or_default(),
            Found::Points(at, look) => {
                if let Some(files) = &mut self.files {
                    files.arrived(at, look);
                }
            }
            _ => {}
        }
    }

    fn hints(&self) -> Vec<Key> {
        if let Some(files) = &self.files {
            let mut hints = files.hints();
            // It brings the button back.
            if self.refused.is_some() {
                hints.insert(0, keys::ENTER.to("확인"));
            }
            return hints;
        }
        let mut hints = match self.picked {
            Some(Spot::Message(_)) => vec![
                keys::ENTER.to("대화만"),
                keys::ACTIONS.to("파일도 되돌리기"),
            ],
            Some(Spot::Way(_)) => vec![keys::ENTER.to("되돌리기 취소")],
            None => return Vec::new(),
        };
        hints.extend([keys::UP.to("위로"), keys::DOWN.to("아래로")]);
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if self.files.is_some() {
            return self.files_key(key);
        }
        let spots: Vec<Spot> = self.spots().collect();
        let Some(at) = spots.iter().position(|spot| Some(*spot) == self.picked) else {
            return Reply::Nothing;
        };
        if let Some(prompt) = self.prompt() {
            if keys::ENTER.is(key) {
                let prompt = prompt.clone();
                (self.waits, self.refused) = (true, None);
                return Reply::Branch(prompt, None);
            }
            if keys::ACTIONS.is(key) {
                let of = Of::Message(prompt.clone());
                return self.list_files(of);
            }
        } else if let Some(Spot::Way(run)) = self.picked
            && keys::ENTER.is(key)
        {
            return self.list_files(Of::Way(run));
        }
        let next = if keys::UP.is(key) {
            at.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            at + 1
        } else {
            return Reply::Nothing;
        };
        let next = spots.get(next).copied();
        let moved = next.is_some() && next != self.picked;
        if moved {
            (self.picked, self.refused) = (next, None);
        }
        Reply::redraw_if(moved)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        self.prompts = branching::prompts(session);
        if !self.spots().any(|spot| Some(spot) == self.picked) {
            // The newest message, though the ways back stand above it.
            let newest = self.prompts.first();
            let newest = newest.map(|prompt| Spot::Message(prompt.before));
            self.picked = newest.or_else(|| self.spots().next());
        }
        if let Some(files) = &mut self.files {
            files.draw(frame, area, self.waits, self.refused.as_ref());
            return;
        }
        let (words, style) = if let Some(why) = &self.refused {
            (why.as_str(), theme::BAD)
        } else if self.waits {
            ("새 세션을 만드는 중입니다", theme::BUSY)
        } else if matches!(self.picked, Some(Spot::Way(_))) {
            (ABOUT_WAY, theme::QUIET)
        } else if self.prompts.is_empty() {
            ("아직 보낸 메시지가 없습니다", theme::PLAIN)
        } else {
            (ABOUT, theme::QUIET)
        };
        let buffer = frame.buffer_mut();
        let height = usize::from(area.height);
        // The first row stays empty, as in the other lists. The last is for the list at least.
        let head = Rect {
            height: area.height.saturating_sub(1),
            ..area
        };
        let end = paint_wrapped(buffer, indent(head, theme::INDENT), 1, words, style);
        let top = (end + 1).min(height.saturating_sub(1));
        let lines = self.lines(usize::from(area.width.saturating_sub(theme::INDENT)));
        let at = lines
            .iter()
            .position(|line| line.spot.is_some() && line.spot == self.picked);
        self.scroll.fit(lines.len(), height - top);
        // With the first one, what stands above it is on the screen as well.
        if self.picked == self.spots().next() {
            self.scroll.show(0);
        }
        self.scroll.show(at.unwrap_or_default());
        for (at, line) in self.scroll.shown(&lines) {
            let place = row(area, top + at);
            let mut style = line.style;
            if line.spot.is_some() && line.spot == self.picked {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
                style = theme::STRONG;
            }
            paint_clipped(buffer, indent(place, theme::INDENT), &line.words, style);
        }
    }
}
