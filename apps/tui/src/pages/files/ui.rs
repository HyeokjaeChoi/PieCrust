//! How the tree and a file look.

use crossterm::event::KeyEvent;
use piecrust_client::files::{Files, Kind, Mark};
use piecrust_client::{Ask, Found, Opened, Row, RowEntry};
use piecrust_core::{Session, Source, Sourced};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

use super::{Page, View};
use crate::shared::keys::Key;
use crate::shared::menu::Overlay;
use crate::shared::text::{
    indent, paint, paint_clipped, paint_path, paint_wrapped, row, skip_columns, width,
};
use crate::shared::{Reply, keys, theme};

const SEARCH: &str = "찾기 ";

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "파일"
    }

    fn asks(&self) -> Vec<Ask> {
        self.tree.asks()
    }

    /// The same line stays picked, wherever it is now.
    fn arrived(&mut self, found: Found) {
        let picked = self.picked().map(|entry| entry.path.clone());
        self.tree.arrived(found);
        let is_it = |row: &Row| {
            let entry = row.entry.as_ref();
            entry.is_some_and(|entry| Some(&entry.path) == picked.as_ref())
        };
        let at = self.tree.rows().iter().position(is_it);
        self.list.at = at.unwrap_or(self.list.at);
    }

    fn source(&self) -> Option<Source> {
        let is_read = match self.tree.file() {
            Some(file) => file.is_read(),
            None => self.tree.is_read(),
        };
        is_read.then_some(Files::SOURCE)
    }

    fn hints(&self) -> Vec<Key> {
        if self.tree.file().is_some() {
            let mut hints = vec![keys::MENTION, keys::PAGE_DOWN];
            if self.left > 0 {
                hints.push(keys::LEFT.to("왼쪽으로"));
            }
            if self.hidden > self.left {
                hints.push(keys::RIGHT.to("긴 줄 보기"));
            }
            return hints;
        }
        let Some(picked) = self.picked() else {
            return Vec::new();
        };
        let enter = if picked.open { "접기" } else { "열기" };
        vec![keys::ENTER.to(enter), keys::MENTION, keys::DOWN]
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        self.press(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let buffer = frame.buffer_mut();
        if let Some(file) = self.tree.file() {
            let mark = self.tree.mark(&file.path);
            self.hidden = draw_file(buffer, area, file, mark, &mut self.file, self.left);
        } else {
            self.draw_tree(buffer, area);
        }
    }
}

impl View {
    /// Before drawing: the picked row is in sight, and no room is left empty below the last one.
    fn fit(&mut self, rows: usize, height: usize) {
        self.height = height;
        self.at = self.at.min(rows.saturating_sub(1));
        let least = (self.at + 1).saturating_sub(height);
        let most = self.at.min(rows.saturating_sub(height).max(least));
        self.top = self.top.clamp(least, most.max(least));
    }
}

impl Page {
    fn draw_tree(&mut self, buffer: &mut Buffer, area: Rect) {
        let place = indent(area, theme::INDENT);
        let typed = self.tree.typed();
        let x = paint(buffer, row(place, 0), SEARCH, theme::STRONG);
        let field = indent(row(place, 0), x - place.x);
        if typed.is_empty() {
            paint_clipped(
                buffer,
                field,
                "이름을 입력하면 파일을 찾습니다",
                theme::QUIET,
            );
        } else {
            // What is typed goes on at the end.
            paint_path(buffer, field, typed, theme::PLAIN);
        }
        let mut below = 1;
        if let Some(note) = self.tree.note() {
            below = paint_wrapped(buffer, place, below, note, theme::QUIET);
        }
        let area = under(area, below);
        let rows = self.tree.rows();
        self.list.fit(rows.len(), area.height.into());
        let shown = rows.iter().enumerate().skip(self.list.top);
        for (line, (at, of_tree)) in shown.take(self.list.height).enumerate() {
            let place = row(area, line);
            let picked = at == self.list.at;
            if picked {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
            }
            draw_row(
                buffer,
                indent(place, theme::INDENT),
                of_tree,
                picked,
                !typed.is_empty(),
            );
        }
    }
}

/// The area without its first rows.
fn under(area: Rect, rows: usize) -> Rect {
    let rows = u16::try_from(rows).unwrap_or(area.height).min(area.height);
    Rect {
        y: area.y + rows,
        height: area.height - rows,
        ..area
    }
}

fn style_of(mark: Option<Mark>) -> Style {
    match mark {
        Some(Mark::Added) => theme::GOOD,
        Some(Mark::Modified | Mark::Within) => theme::ACCENT,
        Some(Mark::Ignored) | None => theme::QUIET,
    }
}

fn draw_row(buffer: &mut Buffer, area: Rect, line: &Row, picked: bool, found: bool) {
    // However deep it is, half of the screen is for the name.
    let depth = u16::try_from(2 * line.depth).unwrap_or(u16::MAX);
    let area = indent(area, depth.min(area.width / 2));
    let Some(entry) = &line.entry else {
        paint_clipped(buffer, area, line.words.as_str(), theme::QUIET);
        return;
    };
    let sign = match (entry.kind, entry.open) {
        (Kind::Folder, true) => "▾ ",
        (Kind::Folder, false) => "▸ ",
        _ if found => "",
        _ => "  ",
    };
    let x = paint(buffer, area, sign, theme::QUIET);
    let area = indent(area, x - area.x);
    let about = entry.about().unwrap_or_default();
    // The sign beside the name counts more than the end of the name.
    let room = u16::try_from(width(about)).unwrap_or(u16::MAX);
    let name = Rect {
        width: area
            .width
            .saturating_sub(room.saturating_add(theme::HINT_GAP)),
        ..area
    };
    let style = match entry {
        _ if picked => theme::STRONG,
        RowEntry {
            mark: Some(Mark::Ignored),
            ..
        } => theme::QUIET,
        _ => theme::PLAIN,
    };
    let draw = if found { paint_path } else { paint_clipped };
    let x = draw(buffer, name, line.words.as_str(), style);
    let rest = indent(area, x - area.x + theme::HINT_GAP);
    paint(buffer, rest, about, style_of(entry.mark));
}

/// Returns how many columns the longest line on the screen has too many.
fn draw_file(
    buffer: &mut Buffer,
    area: Rect,
    file: &Opened,
    mark: Option<Mark>,
    view: &mut View,
    left: usize,
) -> usize {
    let place = indent(area, theme::INDENT);
    let x = paint_path(
        buffer,
        row(place, 0),
        file.path.shown().as_str(),
        theme::STRONG,
    );
    if let Some(mark) = mark {
        let rest = indent(row(place, 0), x - place.x + theme::HINT_GAP);
        paint(buffer, rest, mark.words(), style_of(Some(mark)));
    }
    let mut below = 1;
    if let Some(note) = file.note() {
        below = paint_wrapped(buffer, place, below, &note, theme::QUIET);
    }
    let area = under(area, below);
    let height = usize::from(area.height);
    // Where it starts is what the keys move.
    view.height = height;
    view.at = view.at.min(file.count().saturating_sub(height));
    let digits = file.count().to_string().len();
    let numbered = area.width >= theme::NUMBERS_FROM;
    let mut hidden = 0;
    for (line, at) in (view.at..file.count()).take(height).enumerate() {
        let mut place = indent(row(area, line), theme::INDENT);
        if numbered {
            let number = format!("{:>digits$}  ", at + 1);
            let x = paint(buffer, place, &number, theme::QUIET);
            place = indent(place, x - place.x);
        }
        let text = file.line(at);
        hidden = hidden.max(width(text).saturating_sub(place.width.into()));
        paint_clipped(buffer, place, skip_columns(text, left), theme::PLAIN);
    }
    hidden
}
