//! The notes that the user keeps for the workspace, and what the agent proposes in this session.
//! They are the second tab of the panel of the instructions.
//!
//! Every text is drawn as the characters that would be kept, never as Markdown. The button that
//! keeps one stands below it, so that its end was on the screen, and no button counts just after
//! the list has moved. A proposal that is kept stays where it is.

use std::time::Duration;

use piecrust_client::memory::{self, Memory, Note, Proposal, Proposals, Remember, Steady};
use piecrust_client::{Ask, SessionId};
use piecrust_core::{Session, Source, Sourced, Text};

use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    El, Kit, LiveRegion, SegmentedControl, TRASH, Tx, boxed, button, col, icon_button, label,
    meanwhile, paragraph, quiet, row, tag,
};
use crate::shared::{Port, Request};

/// The names of the two tabs of the panel.
const TABS: [&str; 2] = ["지침", "기억"];
const ALL: &str = "이 세션에서 온 것 모두 지우기";
/// Added to the time of a wake, so that the hold is over when it comes.
const AFTER: f64 = 0.001;

#[derive(Default)]
pub(crate) struct Page {
    /// The tab of the notes is the one in sight, if the panel is.
    pub(crate) shown: bool,
    /// All the notes, as last read.
    found: Option<Result<Memory, Text>>,
    /// Why what was asked last did not happen. The notes stay on the screen.
    problem: Option<Text>,
    /// Something is to be forgotten, and then, that something was.
    forgets: bool,
    forgot: bool,
    steady: Steady,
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
        // A line above the list moves it.
        if forgot || self.problem.is_some() {
            self.steady.away();
        }
    }

    fn memory(&self) -> Option<&Memory> {
        self.found.as_ref().and_then(|found| found.as_ref().ok())
    }

    /// Runs with every turn of the window. Returns whether the buttons are another way now.
    pub(crate) fn tick(&mut self, now: f64, visible: bool, session: &Session, tx: &mut Tx) -> bool {
        self.now = Duration::try_from_secs_f64(now).unwrap_or_default();
        if visible {
            let nothing = Memory::default();
            let found = self.found.as_ref().and_then(|found| found.as_ref().ok());
            let memory = found.unwrap_or(&nothing);
            let proposals = memory::proposals(session, memory);
            self.steady.look(self.now, memory, &proposals);
        } else {
            self.steady.away();
        }
        if let Some(at) = self.steady.opens_at().filter(|at| *at > self.now) {
            tx.wake_at(at.as_secs_f64() + AFTER);
        }
        let open = self.steady.still(self.now);
        std::mem::replace(&mut self.open, open) != open
    }

    /// What a button does, unless the list has just moved under it.
    fn pressed(&mut self, asked: Remember) -> Option<Request> {
        if !self.steady.still(self.now) {
            return None;
        }
        // The line above the list goes now, so the list moves up before any answer.
        if self.problem.is_some() || self.forgot {
            self.steady.away();
        }
        self.problem = None;
        self.forgot = false;
        self.forgets = matches!(asked, Remember::Forget(_) | Remember::ForgetFrom(_));
        Some(Request::Look(Ask::Memory(asked)))
    }
}

pub(crate) fn tabs<S: 'static>(shown: bool, k: &Kit, port: Port<S, Page>) -> El {
    let tabs = SegmentedControl::new(&TABS, Some(usize::from(shown)))
        .label("지침과 기억")
        .as_tabs()
        .fit()
        .scrolls(false)
        .on_pick(move |state: &mut S, at, tx: &mut Tx| {
            let page = (port.get_mut)(state);
            page.shown = at == 1;
            if page.shown {
                (port.ask)(state, Request::Look(Ask::Memory(Remember::List)), tx);
                (port.ask)(state, Request::List, tx);
            }
        })
        .build(k);
    row().w_full().px(S4).py(S2).child(tabs)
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
    let note = |words: &str| paragraph(words, theme::NOTE, k.c.text_muted);
    let mut content = Vec::new();
    if let Some(why) = &page.problem {
        let why = paragraph(why.as_str(), theme::NOTE, k.c.danger.fg);
        content.push(why.live_region(LiveRegion::Polite));
    }
    if page.forgot {
        content.push(paragraph(memory::FORGOTTEN, theme::NOTE, k.c.text_base));
    }

    let mut saved = section("저장한 기억", Memory::SOURCE, k);
    match &page.found {
        None => saved = saved.child(meanwhile(note("기억을 읽는 중입니다"))),
        Some(Err(why)) => {
            saved = saved.child(paragraph(why.as_str(), theme::NOTE, k.c.warning.fg));
        }
        Some(Ok(memory)) => {
            if memory.entries.is_empty() {
                saved = saved.child(note("저장한 기억이 없습니다"));
            }
            let each = memory.entries.iter();
            saved = saved.children(each.map(|entry| kept(entry, title(&entry.session), k, port)));
            saved = saved.child(paragraph(
                memory::room(memory),
                theme::SMALL,
                k.c.text_muted,
            ));
        }
    }
    content.push(saved);

    let nothing = Memory::default();
    let proposals = memory::proposals(session, page.memory().unwrap_or(&nothing));
    let mut proposed = section("이번 세션의 제안", Proposals::SOURCE, k).child(paragraph(
        memory::WARNING,
        theme::NOTE,
        k.c.warning.fg,
    ));
    if proposals.shown.is_empty() {
        proposed = proposed.child(note("에이전트가 제안한 것이 없습니다"));
    }
    let open = page.open;
    let each = proposals.shown.iter();
    proposed = proposed.children(each.map(|proposal| offered(proposal, open, k, port)));
    if proposals.more > 0 {
        let more = format!(
            "{}개가 더 있습니다. 앞의 것을 저장하면 보입니다",
            proposals.more
        );
        proposed = proposed.child(paragraph(more, theme::SMALL_NOTE, k.c.text_muted));
    }
    content.push(proposed);
    content
}

fn section(title: &'static str, source: Source, k: &Kit) -> El {
    let title_line = tag(title, theme::UI_STRONG, k.c.text_base)
        .role("heading")
        .level(2);
    col()
        .key(title)
        .role("group")
        .label(title)
        .w_full()
        // What is kept or proposed is a thing of several lines.
        .gap(S4)
        .child(col().w_full().gap(S1).child(title_line).child(paragraph(
            source.words(),
            theme::SMALL_NOTE,
            k.c.text_muted,
        )))
}

fn first_line(text: &Text) -> &str {
    text.as_str().lines().next().unwrap_or_default()
}

/// The note as the characters that are kept, on a ground of their own.
fn exact(text: &Text, k: &Kit) -> El {
    boxed(k, paragraph(text.as_str(), theme::NOTE, k.c.text_base))
}

fn press<S: 'static>(asked: Remember, port: Port<S, Page>) -> impl Fn(&mut S, &mut Tx) + 'static {
    move |state: &mut S, tx: &mut Tx| {
        if let Some(request) = (port.get_mut)(state).pressed(asked.clone()) {
            (port.ask)(state, request, tx);
        }
    }
}

fn kept<S: 'static>(entry: &Note, title: Option<String>, k: &Kit, port: Port<S, Page>) -> El {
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
    let below = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(label(below, theme::SMALL, k.c.text_muted).grow(1.0))
        .child(forget);
    let name = format!("{ALL}: {}", first_line(&entry.text));
    let from = Remember::ForgetFrom(entry.session.clone());
    let from = quiet(k, name, ALL.to_owned()).on_press(press(from, port));
    col()
        .key(format!("kept {}", entry.text.as_str()))
        .w_full()
        .gap(S1)
        .child(exact(&entry.text, k))
        .child(below)
        .child(row().w_full().child(from))
}

fn offered<S: 'static>(proposal: &Proposal, open: bool, k: &Kit, port: Port<S, Page>) -> El {
    // The button stands below the text, so that the end of the text was on the screen.
    let below = if proposal.kept {
        tag("저장됨", theme::SMALL, k.c.success.fg)
    } else {
        let name = format!("저장: {}", first_line(&proposal.text));
        let keep = Remember::Keep(proposal.text.as_str().to_owned());
        button("저장", k)
            .aria_disabled(!open)
            .on_press(press(keep, port))
            .build(k)
            .label(name)
    };
    col()
        .key(format!("proposed {}", proposal.text.as_str()))
        .w_full()
        .gap(S1)
        .child(exact(&proposal.text, k))
        .child(row().w_full().child(below))
}
