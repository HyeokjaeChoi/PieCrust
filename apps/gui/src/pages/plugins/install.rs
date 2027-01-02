//! What a folder would bring as a plugin, for the user to read to its end before turning it on.
//!
//! All of it is here as characters, never as Markdown, and nothing of it is folded or cut. The
//! button that turns it on counts once the warning at the end has been on the screen for a moment.

use std::time::Duration;

use piecrust_client::plugins::Candidate;
use piecrust_client::{Ask, Found, Installing, Looks, Paragraph, Yes};
use piecrust_core::{Sourced, Text, quoted};

use super::Page;
use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    El, Kit, LiveRegion, Tx, boxed, col, meanwhile, paragraph, primary, row, secondary,
};
use crate::shared::panel::{self, source_mark};
use crate::shared::{Port, Request};

/// The key of the last paragraph, which is the warning.
const END: &str = "end of the reading";
/// Added to the time of a wake, so that the hold is over when it comes.
const AFTER: f64 = 0.001;

#[derive(Default)]
pub(super) struct Reading {
    pub(super) installing: Installing,
    /// The files that are open, which [`Installing`] does not tell.
    opened: Vec<Text>,
    /// Where the warning is, as last laid out.
    end: Option<[f32; 4]>,
    /// The next turn goes to the top.
    begins: bool,
    /// The time of the window at its last turn, and whether a yes counted then.
    now: Duration,
    counts: bool,
}

impl Reading {
    /// Reads this folder.
    pub(super) fn of(folder: &str) -> (Self, Ask) {
        let mut reading = Self {
            begins: true,
            ..Self::default()
        };
        let ask = reading.installing.look(folder);
        (reading, ask)
    }

    /// Takes what belongs here and gives the rest back.
    pub(super) fn arrived(&mut self, found: Found) -> Option<Found> {
        if matches!(found, Found::PluginFolder(_)) {
            self.opened.clear();
            self.begins = true;
        }
        self.installing.arrived(found)
    }

    fn open(&mut self, path: &Text) -> Option<Ask> {
        let ask = self.installing.open(path);
        self.opened.retain(|other| other != path);
        if ask.is_some() {
            self.opened.push(path.clone());
        }
        ask
    }

    /// Runs with every turn of the window. `body` is where the body of the panel is. Returns
    /// whether the button is another way now.
    pub(super) fn tick(
        &mut self,
        now: f64,
        built: bool,
        covered: bool,
        body: [f32; 4],
        tx: &mut Tx,
    ) -> bool {
        self.now = Duration::try_from_secs_f64(now).unwrap_or_default();
        if !built {
            self.end = None;
        }
        // What was laid out before this turn is not what is read from the top now.
        let begins = built && std::mem::take(&mut self.begins);
        if begins {
            tx.scroll_to_y(panel::BODY, 0.0);
        }
        let seen = built && !covered && !begins && self.end.is_some_and(|end| within(end, body));
        self.installing.on_screen(self.now, seen);
        if let Some(at) = self.installing.opens_at().filter(|at| *at > self.now) {
            tx.wake_at(at.as_secs_f64() + AFTER);
        }
        let counts = self.installing.yes(self.now) == Yes::Counts;
        std::mem::replace(&mut self.counts, counts) != counts
    }
}

/// All of it is in the body, and clear of the edges, where the body fades.
fn within([_, y, _, height]: [f32; 4], [_, top, _, tall]: [f32; 4]) -> bool {
    height > 0.0 && y >= top + theme::FADE && y + height <= top + tall - theme::FADE
}

/// Why there is nothing to read, or why the last yes did not count. It stands above the body,
/// wherever that is scrolled to.
pub(super) fn problem(reading: &Reading, k: &Kit) -> Option<El> {
    let why = reading.installing.problem()?;
    let why = paragraph(why, theme::NOTE, k.fg.critical).live_region(LiveRegion::Polite);
    Some(col().w_full().px(S4).pb(S2).child(why))
}

/// What stands in the body of the panel in place of the list.
pub(super) fn view<S: 'static>(reading: &Reading, k: &Kit, port: Port<S, Page>) -> Vec<El> {
    let leave = secondary("그만두기", k).on_press(move |state: &mut S, tx: &mut Tx| {
        (port.get_mut)(state).reading = None;
        panel::focus(None, tx);
    });
    let head = row()
        .key("leave")
        .w_full()
        .gap(S2)
        .center_y()
        .child(leave.build(k))
        .child(row().grow(1.0))
        .child(source_mark(Candidate::SOURCE, k));
    let mut content = vec![head];
    if reading.installing.waits() {
        let waits = paragraph("폴더를 읽는 중입니다", theme::NOTE, k.fg.muted);
        content.push(meanwhile(waits).key("waits"));
    }
    let paragraphs = reading.installing.paragraphs();
    let last = paragraphs.len().checked_sub(1);
    if last.is_some() {
        let each = paragraphs.iter().enumerate().map(|(at, it)| {
            let part = col().w_full().gap(S1).child(drawn(it, k));
            if Some(at) == last {
                part.key(END).on_layout(move |state: &mut S, rect| {
                    if let Some(reading) = &mut (port.get_mut)(state).reading {
                        reading.end = Some(rect);
                    }
                })
            } else if let Some(path) = &it.path {
                part.key(format!("file {}", path.as_str()))
                    .child(row().child(file(reading, path, k, port)))
            } else {
                part.key(format!("line {at}"))
            }
        });
        content.push(col().key("read").w_full().gap(S2).children(each));
    }
    if let Some(offer) = reading.installing.offer() {
        let yes = primary(offer, k).aria_disabled(!reading.counts).on_press(
            move |state: &mut S, tx: &mut Tx| {
                let reading = (port.get_mut)(state).reading.as_mut();
                let ask = reading.and_then(|it| it.installing.install(it.now));
                if let Some(ask) = ask {
                    (port.ask)(state, Request::Look(ask), tx);
                }
            },
        );
        content.push(row().key("yes").child(yes.build(k)));
    }
    content
}

/// The button that shows all of a file, or puts it away.
fn file<S: 'static>(reading: &Reading, path: &Text, k: &Kit, port: Port<S, Page>) -> El {
    let words = if reading.opened.contains(path) {
        "내용 숨기기"
    } else {
        "내용 보기"
    };
    let name = format!("{} {words}", quoted(path.as_str()));
    let path = path.clone();
    secondary(words, k)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            let reading = (port.get_mut)(state).reading.as_mut();
            if let Some(ask) = reading.and_then(|it| it.open(&path)) {
                (port.ask)(state, Request::Look(ask), tx);
            }
        })
        .build(k)
        .label(name)
        // Its words change, and the keyboard stays.
        .key("press")
}

fn drawn(it: &Paragraph, k: &Kit) -> El {
    let words = |font, color| paragraph(it.words.as_str(), font, color);
    match it.looks {
        Looks::Title => words(theme::UI_STRONG, k.fg.neutral)
            .role("heading")
            .level(2)
            .pt(S2),
        Looks::Plain | Looks::File => words(theme::NOTE, k.fg.neutral),
        Looks::Quiet => words(theme::NOTE, k.fg.muted),
        // A stranger chose these words, so they stand apart from ours.
        Looks::Code => boxed(k, col().child(words(theme::CODE, k.fg.neutral))),
        Looks::Bad => words(theme::NOTE, k.fg.critical),
        Looks::Warning => words(theme::NOTE, k.fg.warning),
    }
}
