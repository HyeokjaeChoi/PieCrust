//! What a folder would bring as a plugin, for the user to read to its end before turning it on.
//!
//! All of it is here as characters, never as Markdown, and nothing of it is folded or cut. The
//! button that turns it on counts once the warning at the end has been on the screen for a moment.

use std::time::Duration;

use piecrust_client::plugins::Candidate;
use piecrust_client::{Ask, Found, Installing, Looks, Paragraph, Yes};
use piecrust_core::{Sourced, Text, quoted};

use super::Page;
use crate::shared::kit::theme::{self, S2, S4};
use crate::shared::kit::{
    El, Kit, LiveRegion, Tx, WARNING, boxed, col, foreign, meanwhile, paragraph, primary, row,
    secondary,
};
use crate::shared::panel::{self, about, item, opens, said, signed, source_mark};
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
    let why = said(&WARNING, k.fg.critical, why, k).live_region(LiveRegion::Polite);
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
        let waits = about("폴더를 읽는 중입니다", k);
        content.push(meanwhile(waits).key("waits"));
    }
    let paragraphs = reading.installing.paragraphs();
    let last = paragraphs.len().checked_sub(1);
    if last.is_some() {
        let each = paragraphs.iter().enumerate().map(|(at, it)| {
            let part = col().w_full();
            if let Some(path) = &it.path {
                return part.child(file(reading, &it.words, path, k, port));
            }
            let part = part.child(if at == 0 {
                // The name of all of it.
                paragraph(it.words.as_str(), theme::UI_STRONG, k.fg.neutral)
                    .role("heading")
                    .level(2)
            } else {
                drawn(it, k)
            });
            if Some(at) == last {
                part.key(END).on_layout(move |state: &mut S, rect| {
                    if let Some(reading) = &mut (port.get_mut)(state).reading {
                        reading.end = Some(rect);
                    }
                })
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

/// A file, which a press shows all of or puts away.
fn file<S: 'static>(
    reading: &Reading,
    title: &str,
    path: &Text,
    k: &Kit,
    port: Port<S, Page>,
) -> El {
    let name = format!("{} 내용", quoted(path.as_str()));
    let title = foreign(title, theme::UI, k.fg.neutral).selectable(false);
    let of = path.clone();
    let flip = move |state: &mut S, tx: &mut Tx| {
        let reading = (port.get_mut)(state).reading.as_mut();
        if let Some(ask) = reading.and_then(|it| it.open(&of)) {
            (port.ask)(state, Request::Look(ask), tx);
        }
    };
    let open = reading.opened.contains(path);
    // What it holds is the next paragraph.
    opens(
        k,
        name,
        open,
        flip,
        item(None, title, None, None),
        None,
        None,
    )
    .key(format!("file {}", path.as_str()))
}

fn drawn(it: &Paragraph, k: &Kit) -> El {
    let words = |font, color| paragraph(it.words.as_str(), font, color);
    match it.looks {
        Looks::Title => words(theme::SMALL, k.fg.subtle)
            .role("heading")
            .level(2)
            .pt(S4),
        Looks::Plain | Looks::File => words(theme::UI, k.fg.neutral),
        Looks::Quiet => about(it.words.as_str(), k),
        // A stranger chose these words, so they stand apart from ours.
        Looks::Code => boxed(k, col().child(words(theme::CODE, k.fg.neutral))),
        // A key that the plugin has, and why it is not used.
        Looks::Bad if it.words.starts_with('"') => signed(
            &WARNING,
            k.fg.critical,
            foreign(&it.words, theme::UI, k.fg.neutral),
        ),
        Looks::Bad => said(&WARNING, k.fg.critical, it.words.as_str(), k),
        Looks::Warning => said(&WARNING, k.fg.warning, it.words.as_str(), k),
    }
}
