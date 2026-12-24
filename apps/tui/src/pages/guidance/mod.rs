//! What the model was told beside the conversation: `PieCrust`'s own text and the instruction
//! files.

use crossterm::event::KeyEvent;
use piecrust_client::instructions::{Change, Instructions};
use piecrust_client::{Ask, Found};
use piecrust_core::{Session, Source, Sourced, Text};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["지침", "instructions"],
    key: None,
    about: "에이전트가 받은 지침 파일과 PieCrust의 설명",
    does: Does::Open(|| Box::<Page>::default()),
};

#[derive(Default)]
struct Page {
    found: Option<Result<Box<Instructions>, Text>>,
    scroll: Scroll,
}

impl Page {
    fn lines(&self) -> Vec<(String, Style)> {
        let shown = match &self.found {
            None => return vec![("지침을 읽는 중입니다".into(), theme::QUIET)],
            Some(Err(why)) => return vec![(why.as_str().into(), theme::PLAIN)],
            Some(Ok(shown)) => shown,
        };
        let quiet = |words: &str| (words.to_owned(), theme::QUIET);
        let blank = || (String::new(), theme::PLAIN);
        let plain = |text: &str| {
            let lines = text.lines().map(|line| (line.to_owned(), theme::PLAIN));
            lines.collect::<Vec<_>>()
        };
        let mut lines = vec![
            quiet("세션을 시작할 때 읽은 것입니다. 에이전트가 받은 그대로 보입니다."),
            quiet("상위 폴더와 하위 폴더의 지침 파일은 주지 않습니다."),
            blank(),
        ];
        if shown.files.is_empty() && shown.left_out.is_empty() {
            lines.push(("지침 파일이 없습니다".into(), theme::PLAIN));
            lines.push(blank());
        }
        for file in &shown.files {
            let badge = file.badge().map(|badge| format!(" · {badge}"));
            let title = format!("{}{}", file.title(), badge.unwrap_or_default());
            lines.push((title, theme::STRONG));
            if let Some(cut) = &file.cut {
                lines.push(quiet(cut.as_str()));
            }
            if let Change::Changed(changed) = &file.change {
                lines.push(quiet("지난 세션과 다른 줄"));
                for line in changed.as_str().lines() {
                    let style = match line.get(..2) {
                        Some("+ ") => theme::ADDED,
                        Some("- ") => theme::REMOVED,
                        _ => theme::QUIET,
                    };
                    lines.push((line.to_owned(), style));
                }
                lines.push(quiet("지금의 내용"));
            }
            lines.extend(plain(file.text.as_str()));
            lines.push(blank());
        }
        for why in &shown.left_out {
            lines.push((why.as_str().to_owned(), theme::BAD));
        }
        if !shown.left_out.is_empty() {
            lines.push(blank());
        }
        lines.push(("PieCrust가 덧붙인 설명".into(), theme::STRONG));
        lines.extend(plain(shown.own.as_str()));
        lines
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "지침과 기억"
    }

    fn ask(&self) -> Option<Ask> {
        Some(Ask::Instructions)
    }

    fn arrived(&mut self, found: Found) {
        if let Found::Instructions(found) = found {
            self.found = Some(found);
        }
    }

    fn source(&self) -> Option<Source> {
        matches!(self.found, Some(Ok(_))).then_some(Instructions::SOURCE)
    }

    fn hints(&self) -> Vec<Key> {
        self.scroll.hint().into_iter().collect()
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let area = indent(area, theme::INDENT);
        let lines = self.lines();
        let mut rows = Vec::new();
        for (line, style) in &lines {
            wrap(line, 0, area.width.into(), |start, end| {
                rows.push((line.get(start..end).unwrap_or_default(), *style));
            });
        }
        // The first row stays empty, as in the other lists.
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        for (at, (line, style)) in self.scroll.shown(&rows) {
            paint(frame.buffer_mut(), row(area, at + 1), line, *style);
        }
    }
}
