//! The terminal of the session: a shell of the user in a sandbox. `piecrust_client::terminal`
//! keeps its state and knows the bytes of each key.
//!
//! What it shows is what programs inside wrote. It stays in its place whatever the screen says,
//! and the sentence above it is always there.

use std::iter;

use piecrust_client::Ask;
use piecrust_client::terminal::{
    self, BOLD, DIM, Held, INVERSE, ITALIC, MAX_COLUMNS, MAX_ROWS, Run, Screen, Shell, Terminal,
    UNDERLINE,
};
use piecrust_core::Sourced;

use crate::shared::Port;
use crate::shared::kit::theme::{self, CELL, S1, S2, S4};
use crate::shared::kit::{
    Color, El, Ime, ImePurpose, Key, KeyEvent, Kit, Span, TextSelection, Tx, WheelEvent, col,
    danger, el, glyphs, label, mark, meanwhile, quiet, rich, row, secondary, tag,
};
use crate::shared::panel::{about, said};
use crate::shared::sight;

pub(crate) const NAME: &str = "터미널";
/// Its key too: the keyboard goes into it by this name.
const SCREEN: &str = "terminal screen";
/// The answer that keeps the shell.
const KEEP: &str = "terminal keep";
const ENDS: &str = "셸과 그 안에서 실행 중인 프로그램을 끝냅니다";

#[derive(Default)]
pub(crate) struct Page {
    pub(crate) terminal: Terminal,
    /// What is still to be asked of the session. The app sends it with each turn.
    wanted: Vec<Ask>,
    /// What the input method composes and has not given yet.
    composing: String,
    /// The keys go to the shell.
    pub(crate) focused: bool,
    /// The question whether the shell is to end is asked.
    pub(crate) ending: bool,
    /// The yes of that question.
    pub(crate) held: sight::Held,
    /// The rows and columns that fit in its place, as last laid out.
    size: Option<(u16, u16)>,
    /// What of the turns of the wheel was less than a line.
    wheel: f32,
}

impl Page {
    /// For another session. The place of the grid stays, and tells its size only when it changes.
    pub(crate) fn anew(&self) -> Self {
        Self {
            size: self.size,
            ..Self::default()
        }
    }

    /// Runs with every turn of the window. Returns what is to be asked of the session now.
    pub(crate) fn asks(&mut self, in_sight: bool) -> Vec<Ask> {
        // A question that went out of sight is not found again and answered by habit.
        self.ending &= in_sight;
        match self.size.filter(|_| in_sight) {
            Some((rows, columns)) => self.wanted.extend(self.terminal.show(rows, columns)),
            None if !in_sight => self.terminal.hide(),
            None => {}
        }
        std::mem::take(&mut self.wanted)
    }

    /// The answer to something that was asked.
    pub(crate) fn arrived(&mut self, ask: &Ask, found: piecrust_client::Found) {
        self.wanted.extend(self.terminal.arrived(ask, found));
        self.ending &= self.terminal.shell() == Shell::Runs;
    }

    /// Whether the keys go to the shell.
    pub(crate) fn takes_input(&self) -> bool {
        self.focused && self.terminal.shell() == Shell::Runs
    }

    /// Takes the size of its place. Returns whether another number of cells fits now.
    fn laid(&mut self, width: f32, height: f32) -> bool {
        // A place that is as wide as so many cells holds them, whatever the last digit says.
        let fit = |room: f32, cell: f32, most| (((room + 0.01) / cell) as u16).clamp(1, most);
        let rows = fit(height, CELL.1, MAX_ROWS);
        let size = Some((rows, fit(width, CELL.0, MAX_COLUMNS)));
        std::mem::replace(&mut self.size, size) != size
    }

    /// A key on the screen of the shell. Returns whether it was for the shell.
    fn key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        let mac = cfg!(target_os = "macos");
        let mods = key.mods;
        let mut held = Held {
            shift: mods.shift,
            alt: mods.alt,
            ctrl: mods.ctrl,
        };
        let mut letter = [0; 4];
        let key = match &key.key {
            // What the command key does is the app's.
            Key::Command(_) if mac => return false,
            _ if mac && mods.cmd => return false,
            // Elsewhere it is Ctrl, which the shell gets unless Shift is held too.
            Key::Command('v' | 'V') if mods.shift => {
                tx.request_paste();
                return true;
            }
            Key::Command(_) if mods.shift => return false,
            Key::Command(c) => {
                held.ctrl = true;
                terminal::Key::Text(c.encode_utf8(&mut letter))
            }
            Key::Insert if mods.shift && !mac => {
                tx.request_paste();
                return true;
            }
            // What is selected gets copied.
            Key::Insert if mods.ctrl && !mac => return false,
            Key::PageUp | Key::PageDown if mods.shift => {
                let page = self
                    .size
                    .map_or(1, |(rows, _)| rows.saturating_sub(1).max(1));
                let up = key.key == Key::PageUp;
                let lines = if up {
                    i32::from(page)
                } else {
                    -i32::from(page)
                };
                self.wanted.extend(self.terminal.scroll(lines));
                return true;
            }
            // The Option key writes other signs there.
            Key::Text(text) => {
                held.alt &= !mac;
                terminal::Key::Text(text)
            }
            Key::Enter => terminal::Key::Enter,
            Key::Tab => terminal::Key::Tab,
            Key::Escape => terminal::Key::Escape,
            Key::Backspace => terminal::Key::Backspace,
            Key::Delete => terminal::Key::Delete,
            Key::Insert => terminal::Key::Insert,
            Key::Up => terminal::Key::Up,
            Key::Down => terminal::Key::Down,
            Key::Right => terminal::Key::Right,
            Key::Left => terminal::Key::Left,
            Key::Home => terminal::Key::Home,
            Key::End => terminal::Key::End,
            Key::PageUp => terminal::Key::PageUp,
            Key::PageDown => terminal::Key::PageDown,
            Key::Function(number) => terminal::Key::Function(*number),
            _ => return false,
        };
        match self.terminal.shell() {
            Shell::Runs => self.wanted.extend(self.terminal.press(key, held)),
            Shell::Ended(_) | Shell::Failed(_) if key == terminal::Key::Enter => {
                self.wanted.extend(self.terminal.open());
            }
            _ => return false,
        }
        true
    }

    /// What the input method composes is drawn at the caret, and what it gives is typed. Returns
    /// whether it was for the shell.
    pub(crate) fn ime(&mut self, event: &Ime) -> bool {
        if !self.takes_input() {
            return false;
        }
        match event {
            Ime::Preedit(text, ..) => {
                self.composing.clone_from(text);
                // Whoever types wants to see where it goes.
                let back = self.terminal.screen().map_or(0, |screen| screen.back);
                if !text.is_empty() && back > 0 {
                    self.wanted.extend(self.terminal.scroll(-i32::from(back)));
                }
            }
            Ime::Commit(text) => {
                self.composing.clear();
                let typed = terminal::Key::Text(text);
                self.wanted
                    .extend(self.terminal.press(typed, Held::default()));
            }
            Ime::Disabled => self.composing.clear(),
            _ => {}
        }
        true
    }

    /// Something from the clipboard, while the keyboard is in the terminal.
    pub(crate) fn paste(&mut self, pasted: &str) {
        if self.takes_input() {
            self.wanted.extend(self.terminal.paste(pasted));
        }
    }

    fn wheel(&mut self, down: f32) {
        self.wheel += down / CELL.1;
        let lines = self.wheel.trunc();
        self.wheel -= lines;
        if lines != 0.0 {
            self.wanted.extend(self.terminal.scroll(lines as i32));
        }
    }
}

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus(SCREEN, tx.focus_visible());
}

/// `covered` says that a card or a dialog lies over the window, which gets no key then.
pub(crate) fn view<S: 'static>(
    page: &Page,
    k: &Kit,
    port: Port<S, Page>,
    covered: fn(&S) -> bool,
) -> El {
    let why = match page.terminal.shell() {
        Shell::Failed(why) => {
            let words = said(&glyphs::CIRCLE_X, k.fg.critical, why, k);
            Some(col().w_full().px(S4).pb(S2).child(words))
        }
        _ => None,
    };
    col()
        .key(NAME)
        .role("region")
        .label(NAME)
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(k.bg.default.rest)
        .child(head(page, k, port))
        .children(why)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(S4)
                .pb(S2)
                .child(screen(page, k, port, covered)),
        )
}

/// Its name, how the shell is, the sentence that is always there and what can be done, in one row.
/// Nothing of the shell can cover these or move them.
fn head<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> El {
    let shell = page.terminal.shell();
    let back = page.terminal.screen().map_or(0, |screen| screen.back);
    // Here it moves nothing of the screen: a line of its own would resize the shell.
    let state = match (page.terminal.note(), &shell) {
        (Some(note), _) => Some((note.to_owned(), true)),
        (None, Shell::Ended(status)) => Some((format!("끝남 · {status}"), false)),
        (None, Shell::Runs) if back > 0 => Some((format!("{back}줄 위"), false)),
        _ => None,
    };
    let state = state.map(|(words, failed)| {
        let sign = failed.then(|| mark(&glyphs::CIRCLE_X, k.fg.critical));
        let words = label(words, theme::SMALL, k.fg.muted);
        row().gap(S1).center_y().children(sign).child(words)
    });
    let warning = about(terminal::WARNING, k);
    // Where it comes from, and that it is no ground for an approval, is told of the sentence. In
    // a narrow window the pointer lies on it after the press that asks, and would hide the question.
    let warning = if page.ending {
        warning
    } else {
        warning.help(Screen::SOURCE.words())
    };
    let warning = warning
        .w(0.0)
        .min_w(theme::SENTENCE)
        // It has what the others leave.
        .grow(1000.0);
    let does = match shell {
        Shell::Runs if page.ending => end_question(k, port),
        Shell::Runs => {
            let end = quiet("끝내기", k).on_press(move |state: &mut S, tx: &mut Tx| {
                let page = (port.get_mut)(state);
                (page.ending, page.held) = (true, sight::Held::default());
                // Enter agrees to nothing.
                tx.focus(KEEP, tx.focus_visible());
            });
            vec![end.help(ENDS).build(k).key("terminal end")]
        }
        Shell::Ended(_) | Shell::Failed(_) => {
            let open = secondary("다시 열기", k).on_press(move |state: &mut S, tx: &mut Tx| {
                let page = (port.get_mut)(state);
                page.wanted.extend(page.terminal.open());
                tx.focus(SCREEN, false);
            });
            vec![open.build(k)]
        }
        Shell::Opens => Vec::new(),
    };
    let does = (!does.is_empty()).then(|| {
        row()
            .grow(1.0)
            .justify_end()
            .center_y()
            .gap(S2)
            .children(does)
            .on_key(move |state: &mut S, key, tx| {
                let page = (port.get_mut)(state);
                let leaves = page.ending && key.key == Key::Escape;
                if leaves {
                    page.ending = false;
                    focus(tx);
                }
                leaves
            })
    });
    row()
        .w_full()
        // The bar of a panel, which grows where it takes two rows.
        .min_h(theme::BAR)
        .py(S2)
        .pl(S4)
        .pr(S2)
        .gap(S2)
        .center_y()
        .flex_wrap()
        .child(
            tag(NAME, theme::PANEL_TITLE, k.fg.neutral)
                .role("heading")
                .level(1),
        )
        .children(state)
        .child(warning)
        .children(does)
}

/// Ending the shell also ends what runs in it behind what is seen, so it is asked about.
fn end_question<S: 'static>(k: &Kit, port: Port<S, Page>) -> Vec<El> {
    let answer = move |ends: bool| {
        move |state: &mut S, tx: &mut Tx| {
            let page = (port.get_mut)(state);
            // The question stays until somebody can have read it.
            if ends && !page.held.meant(tx) {
                return;
            }
            page.ending = false;
            if ends {
                page.wanted.extend(page.terminal.close());
            }
            focus(tx);
        }
    };
    let words = "실행 중인 프로그램도 끝납니다";
    vec![
        label(words, theme::UI, k.fg.neutral),
        quiet("취소", k).on_press(answer(false)).build(k).key(KEEP),
        danger("끝내기", k).on_press(answer(true)).build(k),
    ]
}

/// The place of the grid: its rows, the caret and what is being composed, each placed by cells.
fn screen<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>, covered: fn(&S) -> bool) -> El {
    let shell = page.terminal.shell();
    let area = col()
        .key(SCREEN)
        .role("terminal")
        .label("터미널 화면")
        .focusable(true)
        .focus_on_press()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .clip_soft(0.0)
        .selection_group(true)
        .selection_copy(copied)
        .on_layout_tx(move |state: &mut S, [_, _, width, height], tx| {
            if (port.get_mut)(state).laid(width, height) {
                // Layout runs no turn of the window by itself.
                tx.request_poll();
            }
        })
        .on_focus_change(move |state: &mut S, focused, _| {
            let page = (port.get_mut)(state);
            page.focused = focused;
            if !focused {
                page.composing.clear();
            }
        })
        .on_key(move |state: &mut S, key, tx| !covered(state) && (port.get_mut)(state).key(key, tx))
        .on_wheel(move |state: &mut S, wheel: WheelEvent, _| {
            (port.get_mut)(state).wheel(wheel.dy);
            true
        });
    let Some(screen) = page.terminal.screen().filter(|_| shell != Shell::Opens) else {
        let opens = (shell == Shell::Opens).then(|| {
            let words = "터미널을 여는 중입니다";
            meanwhile(about(words, k))
        });
        return area.children(opens);
    };
    let (rows, columns) = page.size.unwrap_or_default();
    let lines = screen.rows.iter().take(rows.into()).enumerate();
    let lines = lines.map(|(at, runs)| line(k, at, runs, columns));
    let text = col().pin(Some(0.0), Some(0.0), None, None).children(lines);
    area.child(text)
        .children(caret(page, k, screen, shell == Shell::Runs))
}

/// The ink of a run and the ground under it, if it has one of its own.
fn colours(k: &Kit, run: &Run) -> (Color, Option<Color>) {
    let table = |number: u8| {
        let at = usize::from(number).checked_sub(1)?;
        k.term.get(at).copied()
    };
    let (mut ink, mut paper) = (table(run.ink), table(run.paper));
    if run.style & INVERSE != 0 {
        let under = ink.unwrap_or(k.fg.neutral);
        ink = Some(paper.unwrap_or(k.bg.default.rest));
        paper = Some(under);
    } else if paper.is_some() && matches!(run.ink, 0 | 1 | 8 | 9 | 16) {
        // Black, white and the ink of the theme would hardly show on a colour of the other inks.
        ink = Some(k.bg.default.rest);
    }
    let ink = ink.unwrap_or(k.fg.neutral);
    let ink = if run.style & DIM != 0 {
        ink.alpha(theme::DIM_INK)
    } else {
        ink
    };
    (ink, paper)
}

/// Whether the code font draws this sign as wide as its cells.
fn fits(sign: char, wide: bool) -> bool {
    if wide {
        matches!(sign, 'ㄱ'..='ㆎ' | '가'..='힣' | '！'..='～')
    } else {
        matches!(sign, ' '..='~' | '\u{ae}'..='\u{ff}' | '\u{2500}'..='\u{259f}')
    }
}

/// Signs beside each other on the same ground, drawn as one piece of text.
#[derive(Default)]
struct Piece {
    text: String,
    spans: Vec<Span>,
    /// The run of its last span.
    run: usize,
    cells: u16,
    paper: Option<Color>,
    /// Each of its signs is as wide as its cells.
    joins: bool,
}

/// One row in its cells. Signs that the font draws as wide as their cells are joined into one
/// piece of text. Each other one is a piece of its own, cut to its cells, so it moves nothing.
fn line(k: &Kit, at: usize, runs: &[Run], columns: u16) -> El {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut left = columns;
    'runs: for (number, run) in runs.iter().enumerate() {
        let (ink, paper) = colours(k, run);
        let cells = 1 + u16::from(run.wide);
        for sign in run.text.as_str().chars() {
            let Some(rest) = left.checked_sub(cells) else {
                break 'runs;
            };
            left = rest;
            let joins = fits(sign, run.wide);
            let last = pieces.last();
            if !last.is_some_and(|piece| joins && piece.joins && piece.paper == paper) {
                pieces.push(Piece {
                    paper,
                    joins,
                    ..Piece::default()
                });
            }
            let Some(piece) = pieces.last_mut() else {
                break 'runs;
            };
            let start = piece.text.len();
            piece.text.push(sign);
            let end = piece.text.len();
            match piece.spans.last_mut().filter(|_| piece.run == number) {
                Some(span) => span.end = Span::new(start, end).end,
                None => {
                    let mut span = Span::new(start, end).color(ink);
                    if run.style & BOLD != 0 {
                        span = span.bold();
                    }
                    if run.style & ITALIC != 0 {
                        span = span.italic();
                    }
                    if run.style & UNDERLINE != 0 {
                        span = span.underline(ink);
                    }
                    piece.spans.push(span);
                }
            }
            piece.run = number;
            piece.cells += cells;
        }
    }
    let pieces = pieces.into_iter().enumerate().map(|(number, piece)| {
        let text = rich(piece.text, piece.spans)
            // Its row, by which a copy gets its lines.
            .key(format!("{at}:{number}"))
            .font(theme::TERMINAL)
            .color(k.fg.neutral)
            .nowrap()
            .selectable(true)
            .w(f32::from(piece.cells) * CELL.0)
            .h(CELL.1);
        let text = match piece.paper {
            Some(paper) => text.fill(paper),
            None => text,
        };
        if piece.joins {
            text
        } else {
            text.clip_soft(0.0)
        }
    });
    row().h(CELL.1).children(pieces)
}

/// What is selected, with its rows as lines. rune would set a tab between two pieces of a row.
fn copied(selection: &TextSelection) -> Option<String> {
    let mut copy = String::new();
    let mut last = None;
    for text in selection.texts().iter().filter(|text| text.is_selected()) {
        let row: usize = text.key()?.split(':').next()?.parse().ok()?;
        if let Some(last) = last {
            copy.extend(iter::repeat_n('\n', row.saturating_sub(last)));
        }
        last = Some(row);
        copy.push_str(text.text());
    }
    Some(copy)
}

/// Where the caret is, while the shell runs: full while the keys go there and an outline
/// otherwise. What is being composed is drawn at it.
fn caret(page: &Page, k: &Kit, screen: &Screen, runs: bool) -> Vec<El> {
    if !runs {
        return Vec::new();
    }
    let (rows, columns) = page.size.unwrap_or_default();
    let at = screen
        .cursor
        .filter(|&(row, column)| screen.back == 0 && row < rows && column < columns);
    let (down, right) = at.unwrap_or_default();
    let (x, y) = (f32::from(right) * CELL.0, f32::from(down) * CELL.1);
    let mut layers = Vec::new();
    // It is there also where no caret is seen, so that the input method stays on.
    if at.is_some() || page.focused {
        let width = if wide_at(screen, down, right) {
            2.0
        } else {
            1.0
        };
        let mut caret = el()
            .key("caret")
            .pin(Some(x), Some(y), None, None)
            .w(width * CELL.0)
            .h(CELL.1);
        if at.is_some() {
            caret = if page.focused {
                caret.fill(k.fg.neutral.alpha(theme::CARET))
            } else {
                caret.border(theme::HAIR, k.fg.neutral)
            };
        }
        if page.focused {
            caret = caret.ime_cursor().ime_purpose(ImePurpose::Terminal);
        }
        layers.push(caret);
    }
    if page.focused && !page.composing.is_empty() {
        let cells = page.composing.chars().map(|c| 2 - u16::from(c.is_ascii()));
        let cells: u16 = cells.sum();
        let width = f32::from(cells) * CELL.0;
        // Also at the last column it stays in sight.
        let x = x.min(f32::from(columns.saturating_sub(cells)) * CELL.0);
        let under = Span::new(0, page.composing.len()).underline(k.fg.neutral);
        let words = rich(page.composing.clone(), vec![under])
            .key("composing")
            .font(theme::TERMINAL)
            .color(k.fg.neutral)
            .nowrap()
            .pin(Some(x), Some(y), None, None)
            .w(width)
            .h(CELL.1)
            .fill(k.bg.default.rest);
        layers.push(words);
    }
    layers
}

/// Whether the sign that begins at this column takes two.
fn wide_at(screen: &Screen, row: u16, column: u16) -> bool {
    let Some(runs) = screen.rows.get(usize::from(row)) else {
        return false;
    };
    let mut at = 0;
    for run in runs {
        let cells = 1 + u16::from(run.wide);
        for _ in run.text.as_str().chars() {
            if at >= column {
                return run.wide;
            }
            at += cells;
        }
    }
    false
}
