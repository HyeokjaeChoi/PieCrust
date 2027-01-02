//! Items broken into rows. A row says which part of an item it shows and where that part's text
//! starts and ends, so it holds no text itself.

use std::collections::{BTreeMap, BTreeSet};

use piecrust_client::points::WAY_BACK;
use piecrust_client::{provider, tool_row};
use piecrust_core::{Item, ItemId, Progress, Text, ToolState};

use crate::shared::{text, theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    /// What kind of item this is, and its state. `end` holds how many lines of a thought are
    /// folded away.
    Label,
    /// What a problem means, in our words.
    Means,
    /// The text of anything but a tool call.
    Body,
    Input,
    Output,
    /// `end` lines above this one are folded away.
    Folded,
    /// The item stopped early.
    Cut,
    /// The end was too long to keep.
    Dropped,
    /// How to undo what the announcement above says was done.
    WayBack,
    /// Between two items.
    Gap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) part: Part,
    pub(super) start: usize,
    pub(super) end: usize,
}

struct Laid {
    rows: Vec<Row>,
    /// Our word for a tool that we know, and what a tool call is about, in one line.
    verb: Option<&'static str>,
    about: Text,
    /// The first row of the last line of the body, and the byte where that line starts.
    /// What is before stays when text is added.
    last_line: Option<(usize, usize)>,
    /// The item could still change when it was laid out.
    open: bool,
    /// Text was added since.
    grown: bool,
}

/// The layout of the items that were needed lately.
#[derive(Default)]
pub(super) struct Shelf {
    width: usize,
    laid: BTreeMap<ItemId, Laid>,
    unfolded: BTreeSet<ItemId>,
}

impl Shelf {
    pub(super) fn width(&self) -> usize {
        self.width
    }

    pub(super) fn set_width(&mut self, width: usize) {
        self.width = width;
        self.laid.clear();
    }

    /// The session changed. An item that is not open never changes again.
    pub(super) fn session_changed(&mut self, only_grew: bool) {
        if only_grew {
            for laid in self.laid.values_mut() {
                laid.grown |= laid.open;
            }
        } else {
            self.laid.retain(|_, laid| !laid.open);
        }
    }

    pub(super) fn keep(&mut self, first: ItemId, last: ItemId) {
        self.laid.retain(|id, _| (first..=last).contains(id));
    }

    pub(super) fn is_unfolded(&self, id: ItemId) -> bool {
        self.unfolded.contains(&id)
    }

    pub(super) fn toggle(&mut self, id: ItemId) {
        if !self.unfolded.remove(&id) {
            self.unfolded.insert(id);
        }
        self.laid.remove(&id);
    }

    /// Our word for the tool, and what the call is about. Nothing unless the item is a tool call
    /// that was laid out.
    pub(super) fn about(&self, id: ItemId) -> (Option<&'static str>, &str) {
        let laid = self.laid.get(&id);
        laid.map_or((None, ""), |laid| (laid.verb, laid.about.as_str()))
    }

    pub(super) fn rows(&mut self, id: ItemId, item: &Item) -> &[Row] {
        let unfolded = self.unfolded.contains(&id);
        let width = self.width;
        let laid = self.laid.entry(id).or_insert_with(|| Laid {
            rows: Vec::new(),
            verb: None,
            about: Text::default(),
            last_line: None,
            open: item.is_open(),
            grown: true,
        });
        if laid.grown {
            laid.grown = false;
            laid.lay_out(item, unfolded, width);
        }
        &laid.rows
    }
}

/// What a problem means, if its words are those of the provider.
pub(super) fn means(item: &Item) -> Option<&'static str> {
    match item {
        Item::Problem(shown) => provider::refused(shown.as_str()),
        _ => None,
    }
}

/// Whether what the item holds stands behind a mark, apart from our words above it.
pub(super) fn is_quoted(item: &Item) -> bool {
    matches!(item, Item::Thinking(..) | Item::Tool(_)) || means(item).is_some()
}

pub(super) fn can_unfold(item: &Item) -> bool {
    matches!(item, Item::Thinking(..) | Item::Tool(_))
}

impl Laid {
    /// Only an item whose body is broken in full keeps rows from the last time.
    // ponytail: an unfolded tool call is laid out again for each piece of output, at most 2 MiB.
    // Core replaces the output as a whole, so there is no prefix to keep.
    fn lay_out(&mut self, item: &Item, unfolded: bool, width: usize) {
        let body = width.saturating_sub(theme::INDENT.into());
        let quote = width.saturating_sub(theme::QUOTE_INDENT.into());
        // A carriage return at the end goes when a line break follows, and then less is left.
        let kept = match item {
            Item::Answer(shown, _) | Item::Thinking(shown, _) => {
                let length = trimmed(shown).len();
                self.last_line.take().filter(|(_, from)| *from <= length)
            }
            _ => None,
        };
        self.rows.truncate(kept.map_or(0, |(rows, _)| rows));
        if kept.is_none() && !matches!(item, Item::User(_) | Item::Answer(..)) {
            let folded = match item {
                Item::Thinking(shown, _) if !unfolded && !item.is_open() => lines(trimmed(shown)),
                _ => 0,
            };
            self.push(Part::Label, 0, folded);
        }
        match item {
            Item::User(shown)
            | Item::Dismissed(shown)
            | Item::Notice(shown)
            | Item::HarnessStderr(shown)
            | Item::Announcement(shown)
            | Item::Problem(shown) => {
                if let Some(means) = means(item) {
                    text::wrap(means, 0, body, |start, end| {
                        self.push(Part::Means, start, end);
                    });
                }
                self.body(shown, kept, if is_quoted(item) { quote } else { body });
                self.dropped(shown);
                if matches!(item, Item::Announcement(_)) && shown.as_str().ends_with(WAY_BACK) {
                    self.push(Part::WayBack, 0, 0);
                }
            }
            Item::Answer(shown, progress) => {
                self.body(shown, kept, body);
                self.dropped(shown);
                self.cut(*progress == Progress::Cut);
            }
            Item::Thinking(shown, progress) => {
                if unfolded {
                    self.body(shown, kept, quote);
                    self.dropped(shown);
                } else if self.open {
                    self.last_lines(Part::Body, shown, theme::FOLDED_THOUGHT);
                }
                self.cut(*progress == Progress::Cut);
            }
            Item::Tool(tool) => {
                let half = tool.state == ToolState::Requested;
                match tool_row(tool.name.as_str(), &tool.input, half) {
                    Some(row) => {
                        let (about, then) = (row.about.as_str(), row.then.as_str());
                        // Open, it says which tool this was.
                        let name = if unfolded { tool.name.as_str() } else { "" };
                        let said = [name, about, then].into_iter();
                        let said: Vec<_> = said.filter(|words| !words.is_empty()).collect();
                        self.verb = Some(row.verb);
                        self.about = Text::new(&said.join(" · "));
                    }
                    None => {
                        self.verb = None;
                        self.about = about(&tool.input);
                    }
                }
                if unfolded {
                    self.wrapped(Part::Input, &tool.input, quote);
                    self.dropped(&tool.input);
                    self.wrapped(Part::Output, &tool.output, quote);
                } else {
                    self.last_lines(Part::Output, &tool.output, theme::FOLDED_OUTPUT);
                }
                self.dropped(&tool.output);
                self.cut(tool.state == ToolState::Cut);
            }
        }
        self.push(Part::Gap, 0, 0);
    }

    fn push(&mut self, part: Part, start: usize, end: usize) {
        self.rows.push(Row { part, start, end });
    }

    fn body(&mut self, shown: &Text, kept: Option<(usize, usize)>, width: usize) {
        let body = trimmed(shown);
        let (_, from) = kept.unwrap_or((0, 0));
        let last_line = body.rfind('\n').map_or(0, |at| at + 1).max(from);
        let mut last_line_row = None;
        let rows = &mut self.rows;
        text::wrap(body, from, width, |start, end| {
            if start >= last_line {
                last_line_row.get_or_insert(rows.len());
            }
            rows.push(Row {
                part: Part::Body,
                start,
                end,
            });
        });
        self.last_line = last_line_row.map(|row| (row, last_line));
    }

    fn wrapped(&mut self, part: Part, shown: &Text, width: usize) {
        let shown = trimmed(shown);
        if !shown.is_empty() {
            text::wrap(shown, 0, width, |start, end| self.push(part, start, end));
        }
    }

    /// One row for each of the last lines, however long they are.
    fn last_lines(&mut self, part: Part, shown: &Text, most: usize) {
        let shown = trimmed(shown);
        if shown.is_empty() {
            return;
        }
        let first = shown.rmatch_indices('\n').nth(most - 1);
        let first = first.map_or(0, |(at, _)| at + 1);
        if first > 0 {
            let folded = shown.get(..first).unwrap_or_default();
            self.push(Part::Folded, 0, lines(folded.trim_end_matches('\n')));
        }
        let mut start = first;
        for line in text::from(shown, first).split('\n') {
            self.push(part, start, start + line.len());
            start += line.len() + 1;
        }
    }

    fn cut(&mut self, cut: bool) {
        if cut {
            self.push(Part::Cut, 0, 0);
        }
    }

    /// `end` holds how many bytes are missing.
    fn dropped(&mut self, shown: &Text) {
        if shown.dropped() > 0 {
            self.push(Part::Dropped, 0, shown.dropped());
        }
    }
}

fn lines(text: &str) -> usize {
    text.bytes().filter(|byte| *byte == b'\n').count() + usize::from(!text.is_empty())
}

/// The one argument that says what a call of pi's own tools does. All of them are there when the
/// item is unfolded. Anything else is shown as it is.
fn about(input: &Text) -> Text {
    /// More would take long to read for one line.
    const MOST: usize = 64 << 10;
    let whole = input.as_str();
    let arguments = Some(whole)
        .filter(|whole| whole.len() <= MOST)
        .and_then(|whole| serde_json::from_str::<serde_json::Value>(whole).ok());
    let argument = arguments.as_ref().and_then(|arguments| {
        ["command", "pattern", "path"]
            .iter()
            .find_map(|name| arguments.get(name)?.as_str())
    });
    // Reading JSON brings back what an escape like `\u001b` stands for, so convert it again.
    let line = argument.unwrap_or(whole).trim_start();
    Text::new(line.split('\n').next().unwrap_or_default())
}

/// Empty lines at the end say nothing, and the gap below an item is always the same.
fn trimmed(shown: &Text) -> &str {
    shown.as_str().trim_end_matches('\n')
}
