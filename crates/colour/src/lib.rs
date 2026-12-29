//! Colours for the code in diffs and code blocks. The text comes from inside the sandbox: what is
//! too large or strange stays plain, a lexer that does not end runs out of fuel, and a thread of
//! its own does the work.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::ops::Range;
use std::panic::{self, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;

use rune_highlights::{Highlighter, Token};

pub use rune_highlights::Lang;

/// Of one code block, and of all the sides of the hunks of one file of a diff.
pub const MAX_BYTES: usize = 256 << 10;
/// Of one line. A longer one is data, not code that somebody reads.
pub const MAX_LINE: usize = 4 << 10;
/// Jobs for the thread, and answers for the UI. A job that does not fit is asked for again with
/// the next frame.
const WAITING: usize = 64;
/// What is kept at most, before all of it is coloured again.
const MAX_KEPT: usize = 2048;
const MAX_KEPT_SPANS: usize = 1 << 19;
/// The name of the thread that colours. A lexer that gives up panics there, which is caught inside
/// [`colour`] and leaves the code plain: check [`is_lexing`] in a panic hook so that a trap does
/// not end the program while unexpected panics elsewhere on the thread still do.
pub const THREAD: &str = "colour";
/// Room for a lexer that goes deep with what is nested.
const STACK: usize = 16 << 20;

thread_local! {
    static LEXING: Cell<bool> = const { Cell::new(false) };
    static HIGHLIGHTER: RefCell<Option<Highlighter>> = const { RefCell::new(None) };
}

struct LexGuard(bool);

impl LexGuard {
    fn enter() -> Self {
        Self(LEXING.replace(true))
    }
}

impl Drop for LexGuard {
    fn drop(&mut self) {
        LEXING.set(self.0);
    }
}

/// Whether this thread is inside a caught lexer call whose panic must not stop a UI.
pub fn is_lexing() -> bool {
    LEXING.get()
}

fn caught<T>(work: impl FnOnce() -> T) -> Option<T> {
    let _guard = LexGuard::enter();
    panic::catch_unwind(AssertUnwindSafe(work)).ok()
}

/// What a span of code is. Three, so that the lines that were added and removed stay what one
/// sees first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Keyword,
    /// A string or a number.
    Literal,
    Comment,
}

/// Byte ranges of the code, in order, without overlap. What is in none of them is plain.
pub type Spans = Vec<(Range<usize>, Ink)>;

/// The language of a file, by its name. Nothing for one that has no lexer of its own.
pub fn of_path(path: &str) -> Option<Lang> {
    let name = path.rsplit('/').next()?;
    of_tag(
        name.rsplit_once('.')
            .map_or(name, |(_, extension)| extension),
    )
}

/// The language that a fenced block names.
pub fn of_tag(tag: &str) -> Option<Lang> {
    Lang::from_name(tag).filter(|lang| *lang != Lang::PLAIN)
}

/// Whether `code` is small and ordinary enough to colour. A mark that replaced bytes which were no
/// text, or a control character, and it is not.
fn fits(code: &str) -> bool {
    if code.len() > MAX_BYTES {
        return false;
    }
    let mut line = 0usize;
    let mut prev1 = 0u8;
    let mut prev2 = 0u8;
    for &b in code.as_bytes() {
        if b == b'\n' {
            line = 0;
        } else {
            line += 1;
            if line > MAX_LINE {
                return false;
            }
            if (b < 0x20 && b != b'\t' && b != b'\r')
                || b == 0x7F
                || (prev1 == 0xC2 && (0x80..=0x9F).contains(&b))
                || (prev2 == 0xEF && prev1 == 0xBF && b == 0xBD)
            {
                return false;
            }
        }
        prev2 = prev1;
        prev1 = b;
    }
    true
}

fn ink_of(token: Token) -> Option<Ink> {
    let name = token.name();
    match name.split_once('.').map_or(name, |(kind, _)| kind) {
        "keyword" | "preproc" => Some(Ink::Keyword),
        "string" | "number" | "boolean" | "constant" => Some(Ink::Literal),
        "comment" => Some(Ink::Comment),
        _ => None,
    }
}

fn ink_table() -> &'static [Option<Ink>] {
    static TABLE: OnceLock<Box<[Option<Ink>]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let size = Token::all()
            .map(|token| token.index() + 1)
            .max()
            .unwrap_or(0);
        let mut table = vec![None; size];
        for token in Token::all() {
            if let Some(slot) = table.get_mut(token.index()) {
                *slot = ink_of(token);
            }
        }
        table.into_boxed_slice()
    })
}

/// The colours of `code`, now. None for what does not fit.
pub fn colour(lang: Lang, code: &str) -> Spans {
    if !fits(code) {
        return Spans::new();
    }
    let tokens = HIGHLIGHTER.with(|hl| {
        if let Ok(mut slot) = hl.try_borrow_mut() {
            match caught(|| {
                slot.get_or_insert_with(Highlighter::new)
                    .highlight(lang, code)
            }) {
                Some(tokens) => tokens,
                None => {
                    // Drop any potentially poisoned highlighter state after a panic.
                    *slot = None;
                    Vec::new()
                }
            }
        } else {
            caught(|| Highlighter::new().highlight(lang, code)).unwrap_or_default()
        }
    });
    let inks = ink_table();
    let mut spans = Spans::new();
    for (range, token) in tokens {
        let Some(Some(ink)) = inks.get(token.index()) else {
            continue;
        };
        // The lexer takes the space behind a word along.
        if let Some(words) = code.get(range.clone()) {
            spans.push((range.start..range.start + words.trim_end().len(), *ink));
        }
    }
    spans
}

/// The spans within `line`, counted from its start.
pub fn within(spans: &Spans, line: Range<usize>) -> impl Iterator<Item = (Range<usize>, Ink)> {
    let first = spans.partition_point(|(span, _)| span.end <= line.start);
    let from = spans.get(first..).unwrap_or_default().iter();
    from.take_while(move |(span, _)| span.start < line.end)
        .map(move |(span, ink)| {
            let start = span.start.max(line.start) - line.start;
            (start..span.end.min(line.end) - line.start, *ink)
        })
}

/// Per-instance randomized hash paired with language and byte length.
type Key = (u64, Lang, usize);

/// Colours code beside the loop of a UI, and keeps what it has coloured.
pub struct Colourer {
    state: RandomState,
    kept: RefCell<Kept>,
    /// Without one it colours at once: for tests and pictures.
    worker: Option<Worker>,
}

struct Worker {
    jobs: SyncSender<(Key, Lang, String)>,
    done: Receiver<(Key, Spans)>,
}

#[derive(Default)]
struct Kept {
    /// Nothing while the thread works on it.
    colours: HashMap<Key, Option<Rc<Spans>>>,
    spans: usize,
    came: u64,
}

impl Kept {
    fn keep(&mut self, key: Key, colours: Option<Rc<Spans>>) {
        if self.colours.len() >= MAX_KEPT || self.spans >= MAX_KEPT_SPANS {
            self.colours.clear();
            self.spans = 0;
        }
        self.spans += colours.as_ref().map_or(0, |colours| colours.len());
        self.colours.insert(key, colours);
    }
}

impl Default for Colourer {
    /// Colours at once.
    fn default() -> Self {
        Self {
            state: RandomState::new(),
            kept: RefCell::default(),
            worker: None,
        }
    }
}

impl Colourer {
    /// Colours on a thread, which calls `wake` when there is something to [`take`](Self::take).
    /// Without a thread the code stays plain.
    pub fn beside(wake: impl Fn() + Send + 'static) -> Self {
        Self::beside_with(wake, colour)
    }

    fn beside_with(
        wake: impl Fn() + Send + 'static,
        run: impl Fn(Lang, &str) -> Spans + Send + 'static,
    ) -> Self {
        let (jobs, waiting) = sync_channel::<(Key, Lang, String)>(WAITING);
        let (answers, done) = sync_channel(WAITING);
        let work = move || {
            for (key, lang, code) in waiting {
                let spans = caught(|| run(lang, &code)).unwrap_or_default();
                if answers.send((key, spans)).is_err() {
                    return;
                }
                wake();
            }
        };
        let builder = thread::Builder::new().name(THREAD.into());
        // A thread that did not start leaves its channel closed, and nothing is asked of it.
        drop(builder.stack_size(STACK).spawn(work));
        Self {
            state: RandomState::new(),
            kept: RefCell::default(),
            worker: Some(Worker { jobs, done }),
        }
    }

    /// The colours of `code`, or nothing while they are on their way. What does not fit has none.
    pub fn get(&self, lang: Lang, code: &str) -> Option<Rc<Spans>> {
        if !fits(code) {
            return Some(Rc::default());
        }
        let key = (self.state.hash_one((lang, code)), lang, code.len());
        let mut kept = self.kept.borrow_mut();
        if let Some(colours) = kept.colours.get(&key) {
            return colours.clone();
        }
        let Some(worker) = &self.worker else {
            let colours = Rc::new(colour(lang, code));
            kept.keep(key, Some(colours.clone()));
            return Some(colours);
        };
        if worker.jobs.try_send((key, lang, code.to_owned())).is_ok() {
            kept.keep(key, None);
        }
        None
    }

    /// Takes what the thread has finished. Whether anything came.
    pub fn take(&self) -> bool {
        let Some(worker) = &self.worker else {
            return false;
        };
        let mut kept = self.kept.borrow_mut();
        let before = kept.came;
        for (key, colours) in worker.done.try_iter() {
            kept.keep(key, Some(Rc::new(colours)));
            kept.came += 1;
        }
        kept.came != before
    }

    /// Changes whenever something new has come.
    pub fn came(&self) -> u64 {
        self.kept.borrow().came
    }
}

thread_local! {
    static HERE: RefCell<Rc<Colourer>> = RefCell::default();
}

/// What this thread draws from. It colours at once until [`work_beside`] was called on it.
pub fn here() -> Rc<Colourer> {
    HERE.with_borrow(Rc::clone)
}

/// From now on this thread has its code coloured beside itself, as [`Colourer::beside`] does it.
pub fn work_beside(wake: impl Fn() + Send + 'static) {
    HERE.set(Rc::new(Colourer::beside(wake)));
}

/// A line of a hunk: `+`, `-` or a space, its numbers before and after, and its text.
#[derive(Debug, Clone, Copy)]
pub struct DiffLine<'a> {
    pub sign: char,
    pub old: u32,
    pub new: u32,
    pub text: &'a str,
}

/// The code of the files of a diff: each side of each hunk as one piece, so that a comment or a
/// string over several lines is coloured as one.
#[derive(Default)]
pub struct Diffed {
    sides: Vec<Side>,
    /// By file, whether after the changes, and line number.
    places: HashMap<(usize, bool, u32), (usize, Range<usize>)>,
}

struct Side {
    lang: Lang,
    code: String,
    colours: OnceCell<Rc<Spans>>,
}

impl Diffed {
    /// The hunks of one file. Those after the first [`MAX_BYTES`] of it stay plain.
    pub fn file<'a, Hunk: IntoIterator<Item = DiffLine<'a>>>(
        &mut self,
        file: usize,
        path: &str,
        hunks: impl IntoIterator<Item = Hunk>,
    ) {
        let Some(lang) = of_path(path) else {
            return;
        };
        let mut bytes = 0;
        for hunk in hunks {
            let (old_at, new_at) = (self.sides.len(), self.sides.len() + 1);
            let (mut old, mut new) = (String::new(), String::new());
            let mut places = Vec::new();
            for line in hunk {
                let add = |code: &mut String| {
                    let start = code.len();
                    code.push_str(line.text);
                    let end = code.len();
                    code.push('\n');
                    start..end
                };
                if line.sign == '-' {
                    places.push(((file, false, line.old), (old_at, add(&mut old))));
                } else {
                    let place = (new_at, add(&mut new));
                    if line.sign == ' ' {
                        add(&mut old);
                        places.push(((file, false, line.old), place.clone()));
                    }
                    places.push(((file, true, line.new), place));
                }
                if bytes + old.len() + new.len() > MAX_BYTES {
                    return;
                }
            }
            bytes += old.len() + new.len();
            self.places.extend(places);
            self.sides.extend([old, new].map(|code| Side {
                lang,
                code,
                colours: OnceCell::new(),
            }));
        }
    }

    /// The colours of a line that reads `text`, counted from its start. Nothing while they are on
    /// their way.
    pub fn line(
        &self,
        colourer: &Colourer,
        (file, after, number): (usize, bool, u32),
        text: &str,
    ) -> Option<Vec<(Range<usize>, Ink)>> {
        let found = self.places.get(&(file, after, number));
        let found = found.and_then(|(side, line)| Some((self.sides.get(*side)?, line.clone())));
        // Two hunks of a forged diff may name the same line.
        let Some((side, line)) =
            found.filter(|(side, line)| side.code.get(line.clone()) == Some(text))
        else {
            return Some(Vec::new());
        };
        let colours = match side.colours.get() {
            Some(colours) => colours,
            None => {
                let colours = colourer.get(side.lang, &side.code)?;
                side.colours.get_or_init(|| colours)
            }
        };
        Some(within(colours, line).collect())
    }
}

#[cfg(test)]
mod tests;
