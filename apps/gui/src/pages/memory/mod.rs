//! The notes that the user keeps for the workspace, and what the agent proposes in this session.
//! They are the second tab of the panel of the instructions.
//!
//! Every text is drawn as the characters that would be kept, never as Markdown. The button that
//! keeps one counts once all of its text has been in the body of the panel, and no button counts
//! just after the list has moved. A proposal that is kept stays where it is.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use piecrust_client::memory::{self, Memory, Note, Proposal, Proposals, Remember, Steady};
use piecrust_client::{Ask, SessionId, Yes};
use piecrust_core::{Session, Sourced, Text};

use crate::shared::kit::theme::{self, S1, S2, S3};
use crate::shared::kit::{
    Button, El, Kit, LiveRegion, TRASH, Tx, WARNING, col, icon_button, inline, literal, meanwhile,
    quiet, row, secondary,
};
use crate::shared::panel::{
    self, about, acts, details, meta, quoted, ruled, said, source_mark, wrote,
};
use crate::shared::sight::{Sight, pressed_at};
use crate::shared::{Port, Request};

const ALL: &str = "이 세션에서 온 것 모두 지우기";
/// Added to the time of a wake, so that the hold is over when it comes.
const AFTER: f64 = 0.001;

#[derive(Default)]
pub(crate) struct Page {
    /// All the notes, as last read.
    found: Option<Result<Memory, Text>>,
    /// Why what was asked last did not happen. The notes stay on the screen.
    problem: Option<Text>,
    /// Something is to be forgotten, and then, that something was.
    forgets: bool,
    forgot: bool,
    steady: Steady,
    pub(crate) sight: Sight,
    /// The explanation is open.
    details: bool,
    /// The proposals that the user has put away.
    put_away: BTreeSet<String>,
    /// Where the body of the panel and the text of each proposal are, as last laid out.
    body: [f32; 4],
    boxes: BTreeMap<String, [f32; 4]>,
    /// The time of the window at its last turn, and whether the buttons counted then.
    now: Duration,
    open: bool,
}

impl Page {
    pub(crate) fn arrived(&mut self, found: Result<Memory, Text>) {
        let forgot = std::mem::take(&mut self.forgets) && found.is_ok();
        match found {
            Err(why) if self.memory().is_some() => self.problem = Some(why),
            found => self.found = Some(found),
        }
        self.forgot |= forgot;
        // New notes or a line above the list moves it.
        self.moves();
    }

    /// Until the list is on the screen as it is then, no press means it.
    fn moves(&mut self) {
        self.steady.away();
        self.sight.lose();
    }

    fn memory(&self) -> Option<&Memory> {
        self.found.as_ref().and_then(|found| found.as_ref().ok())
    }

    pub(crate) fn body_at(&mut self, rect: [f32; 4]) {
        self.body = rect;
    }

    /// Runs with every turn of the window. `built` is whether the notes are in the window at all,
    /// `covered` whether something stands over them. `sight` finds this page again. Returns whether
    /// the buttons are another way now.
    pub(crate) fn tick<S: 'static>(
        &mut self,
        now: f64,
        built: bool,
        covered: bool,
        session: &Session,
        sight: impl Fn(&mut S) -> &mut Sight + 'static,
        tx: &mut Tx,
    ) -> bool {
        self.now = Duration::try_from_secs_f64(now).unwrap_or_default();
        let mut again = self.steady.stood_still(self.now);
        if !built {
            self.boxes.clear();
        }
        if built && !covered {
            let nothing = Memory::default();
            let found = self.found.as_ref().and_then(|found| found.as_ref().ok());
            let memory = found.unwrap_or(&nothing);
            let proposals = memory::proposals(session, memory, &self.put_away);
            if self.steady.look(memory, &proposals) || again {
                self.sight.lose();
            }
            for proposal in &proposals.shown {
                let text = proposal.text.as_str();
                let Some(&[_, y, width, height]) = self.boxes.get(text) else {
                    continue;
                };
                // The part of its box that is within the body, measured from the top of the box.
                let [_, top, _, tall] = self.body;
                let (from, to) = ((top - y).max(0.0), (top + tall - y).min(height));
                if to > from {
                    let part = from as usize..to.ceil() as usize;
                    let layout = [height as usize, width as usize];
                    self.steady.seen(text, part, layout);
                }
            }
            if self.sight.turn(now, tx, move |state| Some(sight(state))) {
                again |= self.steady.on_screen(self.now);
            }
        } else {
            self.moves();
        }
        if let Some(at) = self.steady.opens_at().filter(|at| *at > self.now) {
            tx.wake_at(at.as_secs_f64() + AFTER);
        }
        let open = self.steady.still(self.now);
        std::mem::replace(&mut self.open, open) != open || again
    }

    /// What a button does that was pressed `at` this time, unless the list had just moved under it.
    fn pressed(&mut self, asked: Remember, at: Duration) -> Option<Request> {
        let counts = match &asked {
            Remember::Keep(text) => self.steady.keeps(at, text) == Yes::Counts,
            _ => self.steady.still(at),
        };
        if !counts {
            return None;
        }
        // The line above the list goes now, so the list moves up before any answer.
        if self.problem.is_some() || self.forgot {
            self.moves();
        }
        self.problem = None;
        self.forgot = false;
        self.forgets = matches!(asked, Remember::Forget(_) | Remember::ForgetFrom(_));
        Some(Request::Look(Ask::Memory(asked)))
    }

    /// Takes a proposal out of the way, unless the list had just moved under the button.
    fn put_away(&mut self, text: &str, at: Duration) {
        if self.steady.still(at) {
            self.put_away.insert(text.to_owned());
            self.moves();
        }
    }
}

/// What stands in the body of the panel. `title` names the session of a kept note, once the list
/// of sessions is there.
pub(crate) fn view<S: 'static>(
    page: &Page,
    session: &Session,
    title: impl Fn(&SessionId) -> Option<String>,
    k: &Kit,
    port: Port<S, Page>,
) -> Vec<El> {
    let mut content = Vec::new();
    if let Some(why) = &page.problem {
        let why = said(&WARNING, k.fg.critical, why.as_str(), k);
        content.push(why.live_region(LiveRegion::Polite));
    }
    if page.forgot {
        content.push(about(memory::FORGOTTEN, k));
    }

    // What is kept or proposed was written inside, which the first heading says for both.
    let saved = panel::section("저장한 기억", Some(source_mark(Proposals::SOURCE, k)), k);
    content.push(match &page.found {
        None => saved.child(meanwhile(about("기억을 읽는 중입니다", k))),
        Some(Err(why)) => saved.child(said(&WARNING, k.fg.warning, why.as_str(), k)),
        Some(Ok(memory)) if memory.entries.is_empty() => {
            saved.child(about("저장한 기억이 없습니다", k))
        }
        Some(Ok(memory)) => {
            let each = memory.entries.iter().map(|entry| {
                let from_there = |other: &&Note| other.session == entry.session;
                let others = memory.entries.iter().filter(from_there).count() > 1;
                kept(entry, others, title(&entry.session), k, port)
            });
            saved.child(ruled(each, k))
        }
    });

    let nothing = Memory::default();
    let notes = page.memory().unwrap_or(&nothing);
    let proposals = memory::proposals(session, notes, &page.put_away);
    if !proposals.shown.is_empty() {
        let each = proposals.shown.iter();
        let each = each.map(|proposal| {
            let read = page.steady.read(proposal.text.as_str());
            offered(proposal, page.open, read, k, port)
        });
        let more = (proposals.more > 0).then(|| about(memory::waiting(proposals.more), k));
        let proposed = panel::section("이번 세션의 제안", None, k)
            .child(said(&WARNING, k.fg.warning, memory::WARNING, k).pt(S1))
            .child(ruled(each, k))
            .children(more);
        content.push(proposed);
    }
    let room = page.memory().map(|memory| about(memory::room(memory), k));
    let why = [Some(about(memory::KEPT_ARE, k)), room];
    let flip = move |state: &mut S| {
        let page = (port.get_mut)(state);
        page.details = !page.details;
    };
    content.push(details(page.details, k, flip, why.into_iter().flatten()));
    content
}

fn first_line(text: &Text) -> &str {
    text.as_str().lines().next().unwrap_or_default()
}

/// The note as the characters that are kept. It stands behind the line of what is not ours.
fn exact(text: &Text, k: &Kit) -> El {
    literal(text.as_str(), theme::UI, k.fg.neutral)
}

fn press<S: 'static>(asked: Remember, port: Port<S, Page>) -> impl Fn(&mut S, &mut Tx) + 'static {
    move |state: &mut S, tx: &mut Tx| {
        if let Some(request) = (port.get_mut)(state).pressed(asked.clone(), pressed_at(tx)) {
            (port.ask)(state, request, tx);
        }
    }
}

/// `others` is whether more notes came from the same session.
fn kept<S: 'static>(
    entry: &Note,
    others: bool,
    title: Option<String>,
    k: &Kit,
    port: Port<S, Page>,
) -> El {
    let day = memory::day(entry.kept);
    let title = title.map(|title| format!(" · {title}"));
    let below = format!("{day}{}", title.unwrap_or_default());
    // These two take away, and a press too early costs more than a moment: `pressed` holds them,
    // and they look as they always do.
    let name = format!("지우기: {}", first_line(&entry.text));
    let forget = Remember::Forget(entry.text.as_str().to_owned());
    let forget = icon_button(k, &TRASH, &name)
        .help("지우기")
        .press_on_return(true)
        .on_press(press(forget, port))
        .build(k);
    let from = others.then(|| {
        let name = format!("{ALL}: {}", first_line(&entry.text));
        let from = Remember::ForgetFrom(entry.session.clone());
        let from = inline(k, k.bg.default, name, ALL.to_owned()).on_press(press(from, port));
        // It is higher than the line that it stands in.
        acts(from).my((theme::SMALL.line_height - theme::QUIET) / 2.0)
    });
    let below = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(meta(below, k).grow(1.0))
        .children(from);
    let text = exact(&entry.text, k);
    wrote(k, None, text, Some(below), [acts(forget)]).key(format!("kept {}", entry.text.as_str()))
}

fn offered<S: 'static>(
    proposal: &Proposal,
    open: bool,
    read: bool,
    k: &Kit,
    port: Port<S, Page>,
) -> El {
    let text = proposal.text.as_str();
    let named = |button: Button, words: &str| {
        let name = format!("{words}: {}", first_line(&proposal.text));
        button.build(k).label(name)
    };
    let keep = if proposal.kept {
        meta("저장됨", k)
    } else {
        let keep = Remember::Keep(text.to_owned());
        let keep = secondary("저장", k)
            .aria_disabled(!(open && read))
            .on_press(press(keep, port));
        named(keep, "저장")
    };
    let hidden = text.to_owned();
    let hide = quiet("숨기기", k).on_press(move |state: &mut S, tx: &mut Tx| {
        (port.get_mut)(state).put_away(&hidden, pressed_at(tx));
    });
    let unread = (!proposal.kept && !read).then(|| meta(memory::UNREAD, k));
    let key = text.to_owned();
    let placed = move |state: &mut S, rect| {
        (port.get_mut)(state).boxes.insert(key.clone(), rect);
    };
    let buttons = row()
        .w_full()
        .h(theme::BUTTON)
        .gap(S1)
        .center_y()
        .child(keep)
        .child(named(hide, "숨기기"))
        .children(unread);
    col()
        .key(format!("proposed {text}"))
        .w_full()
        .py(S3)
        .gap(S2)
        .child(
            quoted(k, exact(&proposal.text, k))
                .w_full()
                .on_layout(placed),
        )
        .child(buttons)
}
