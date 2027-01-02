//! The parts into which the agent proposes to divide the work, and how their sessions stand.
//!
//! The title and text of a part are what its session would get, so they are drawn as those
//! characters on a ground of their own, never as Markdown. The button that starts them counts once
//! all of them and what a start means have been in the body of the panel.

use std::collections::BTreeMap;
use std::time::Duration;

use piecrust_client::parts::{self, Look, Made, Part, Reading, StartParts, State};
use piecrust_client::{Ask, Command, Found, Open, SessionEntry, SessionId, Yes};
use piecrust_core::{Session, Source, Text};

use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    Copied, El, Kit, LiveRegion, Stands, Tx, WARNING, coded, col, copy_button, glyphs, icon_button,
    meanwhile, paragraph, primary, quiet, row, secondary, secondary_danger, stands,
};
use crate::shared::panel::{
    self, Top, about, acts, fact, panel, quoted, ruled, said, source_mark, wrote,
};
use crate::shared::sight::{Sight, pressed_at};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "나누기";
const NOTHING: &str = "에이전트가 작업을 나누자고 제안한 것이 없습니다";
const ASKING: &str = "지금 시작하면 어떻게 되는지 확인하는 중입니다";
const STARTING: &str = "시작하는 중입니다";
const OPEN: &str = "세션 열기";
const COPY: &str = "합치기 명령 복사";
const BEGIN: &str = "시작";
const COSTS: &str = "비용 패널 열기";
/// Added to the time of a wake, so that the hold is over when it comes.
const AFTER: f64 = 0.001;

#[derive(Default)]
pub(crate) struct Page {
    /// The proposal that was asked about. Answers about another one are not for this page.
    asked: Vec<Part>,
    /// What a start of it means, as last answered.
    look: Option<Result<Look, Text>>,
    /// Why a part did not start.
    errors: BTreeMap<SessionId, Text>,
    /// A start has no answer yet.
    starting: bool,
    /// Why the last start made nothing.
    trouble: Option<Text>,
    reading: Reading,
    pub(crate) sight: Sight,
    pub(crate) copied: Copied,
    /// Where the body of the panel, and each text that has to be read, are as last laid out.
    body: [f32; 4],
    boxes: BTreeMap<String, [f32; 4]>,
    /// The time of the window at its last turn, and whether the button counted then.
    now: Duration,
    open: bool,
}

/// A part as one text, as `Reading` has it.
fn words(part: &Part) -> String {
    format!("{}\n{}", part.title.as_str(), part.text.as_str())
}

impl Page {
    /// The proposal that is asked about now.
    pub(crate) fn asks(&mut self, proposal: &[Part]) {
        if self.asked != proposal {
            (self.asked, self.look) = (proposal.to_vec(), None);
            self.moves();
        }
    }

    pub(crate) fn arrived(&mut self, ask: &Ask, found: Found) {
        match (ask, found) {
            (Ask::Parts(of), Found::Parts(look)) if *of == self.asked => {
                self.take(look.map(|look| *look));
            }
            (Ask::StartParts(start), Found::PartsStarted(made)) => {
                self.starting = false;
                self.trouble = match made.map(|made| *made) {
                    Ok(Made::Changed(look)) => {
                        if start.parts == self.asked {
                            self.take(Ok(look));
                        }
                        Some(Text::new(parts::CHANGED))
                    }
                    // The look is of the time before them, so its button would make them again.
                    Ok(Made::Sessions(_)) => {
                        self.look = None;
                        None
                    }
                    Err(why) => Some(why),
                };
                // A line above the page moves it.
                self.moves();
            }
            _ => {}
        }
    }

    /// What became of the start of a part.
    pub(crate) fn opened(&mut self, id: SessionId, opened: Result<(), Text>) {
        match opened {
            Ok(()) => self.errors.remove(&id),
            Err(why) => self.errors.insert(id, why),
        };
    }

    /// An answer that was awaited does not come.
    pub(crate) fn lost(&mut self) {
        self.starting = false;
        self.moves();
    }

    fn take(&mut self, look: Result<Look, Text>) {
        if self.look.as_ref() != Some(&look) {
            self.look = Some(look);
            self.moves();
        }
    }

    /// Until the page is on the screen as it is then, no press means it.
    fn moves(&mut self) {
        self.reading.away();
        self.sight.lose();
    }

    /// The facts about a start of `proposal`, if the answer for it is there.
    fn facts(&self, proposal: &[Part]) -> Vec<String> {
        match &self.look {
            Some(Ok(look)) if self.asked == proposal => parts::facts(look),
            _ => Vec::new(),
        }
    }

    /// Runs with every turn of the window. `built` is whether the page is in the window at all,
    /// `covered` whether something stands over it. `sight` finds this page again. Returns whether
    /// the button is another way now.
    pub(crate) fn tick<S: 'static>(
        &mut self,
        now: f64,
        built: bool,
        covered: bool,
        session: &Session,
        sight: impl Fn(&mut S) -> Option<&mut Sight> + 'static,
        tx: &mut Tx,
    ) -> bool {
        self.now = Duration::try_from_secs_f64(now).unwrap_or_default();
        let mut again = self.reading.stood_still(self.now);
        if !built {
            self.boxes.clear();
        }
        if built && !covered {
            let proposal = parts::proposal(session).unwrap_or_default();
            let facts = self.facts(&proposal);
            if self.reading.look(&proposal, &facts) || again {
                self.sight.lose();
            }
            let texts = proposal.iter().map(words).chain([facts.join("\n")]);
            for (at, text) in texts.enumerate() {
                let Some(&[_, y, width, height]) = self.boxes.get(&text) else {
                    continue;
                };
                // The part of its box that is within the body, measured from the top of the box.
                let [_, top, _, tall] = self.body;
                let (from, to) = ((top - y).max(0.0), (top + tall - y).min(height));
                if to > from {
                    let part = from as usize..to.ceil() as usize;
                    let layout = [height as usize, width as usize];
                    self.reading.seen(at, part, layout);
                }
            }
            if self.sight.turn(now, tx, sight) {
                again |= self.reading.on_screen(self.now);
            }
        } else {
            self.moves();
        }
        if let Some(at) = self.reading.opens_at().filter(|at| *at > self.now) {
            tx.wake_at(at.as_secs_f64() + AFTER);
        }
        let open = self.reading.starts(self.now) == Yes::Counts;
        std::mem::replace(&mut self.open, open) != open || again
    }

    /// What the button does that was pressed `at` this time. `shown` is what it was drawn with.
    fn pressed(&mut self, shown: StartParts, at: Duration) -> Option<Request> {
        if self.starting || self.reading.starts(at) != Yes::Counts {
            return None;
        }
        self.starting = true;
        if self.trouble.take().is_some() {
            self.moves();
        }
        Some(Request::Look(Ask::StartParts(Box::new(shown))))
    }

    /// The texts, what a start means and the button, or why there is none.
    fn offer<S: 'static>(&self, proposal: &[Part], k: &Kit, port: Port<S, Page>) -> Vec<El> {
        let placed = move |key: String| {
            move |state: &mut S, rect: [f32; 4]| {
                (port.get_mut)(state).boxes.insert(key.clone(), rect);
            }
        };
        let texts = proposal.iter().enumerate().map(|(at, part)| {
            let title = paragraph(part.title.as_str(), theme::UI_STRONG, k.fg.neutral);
            let text = paragraph(part.text.as_str(), theme::UI, k.fg.neutral);
            let exact = quoted(k, col().gap(S1).child(title).child(text)).w_full();
            exact
                .key(format!("text {at}"))
                .on_layout(placed(words(part)))
        });
        let mark = Some(source_mark(Source::Inside, k));
        let proposed = panel::section("제안한 파트", mark, k)
            .gap(S4)
            .children(texts);
        let warning = said(&WARNING, k.fg.warning, parts::WARNING, k);
        // How much it is, before all that there is to read.
        let brief = |look: &Look| {
            let words = paragraph(parts::brief(look), theme::UI_STRONG, k.fg.neutral);
            let mark = Some(source_mark(Source::Outside, k));
            panel::section("시작할 세션", mark, k).child(words)
        };

        let mark = Some(source_mark(Source::Outside, k));
        let means = panel::section("시작하면", mark, k);
        let look = match &self.look {
            Some(look) if self.asked == proposal => look,
            _ => return vec![warning, proposed, means.child(meanwhile(about(ASKING, k)))],
        };
        let look = match look {
            Ok(look) => look,
            Err(why) => {
                let why = said(&WARNING, k.fg.warning, why.as_str(), k);
                return vec![warning, proposed, means.child(why)];
            }
        };
        let facts = parts::facts(look);
        let lines = facts.iter().map(|words| match words.split_once(": ") {
            Some((name, words)) => fact(name, words, k),
            None => paragraph(words.as_str(), theme::UI, k.fg.neutral),
        });
        let lines = col()
            .key("facts")
            .w_full()
            .children(lines)
            .on_layout(placed(facts.join("\n")));
        let shown = StartParts {
            parts: proposal.to_vec(),
            shown: look.clone(),
        };
        let start = primary(&parts::start(look.missing.len()), k)
            .aria_disabled(!(self.open && !self.starting))
            .on_press(move |state: &mut S, tx: &mut Tx| {
                let at = pressed_at(tx);
                if let Some(request) = (port.get_mut)(state).pressed(shown.clone(), at) {
                    (port.ask)(state, request, tx);
                }
            })
            .build(k);
        let waits = if self.starting {
            Some(about(STARTING, k))
        } else {
            (!self.reading.read()).then(|| about(parts::UNREAD, k))
        };
        let costs = look.share.is_none().then(|| {
            quiet(COSTS, k)
                .on_press(move |state: &mut S, tx: &mut Tx| {
                    (port.ask)(state, Request::Open("cost"), tx);
                })
                .build(k)
        });
        let buttons = row().w_full().flex_wrap().pt(S3).gap(S1);
        let means = means
            .child(lines)
            .child(buttons.child(start).children(costs))
            .children(waits);
        vec![brief(look).child(warning.pt(S2)), proposed, means]
    }

    /// One line for each part that there is, and what is said about all of them.
    fn made<S: 'static>(
        &self,
        proposal: &[Part],
        sessions: &[Option<&SessionEntry>],
        k: &Kit,
        port: Port<S, Page>,
    ) -> El {
        let ask = port.ask;
        let send = move |command: Command| {
            move |state: &mut S, tx: &mut Tx| {
                ask(state, Request::Send(command.clone()), tx);
            }
        };
        let lines = proposal
            .iter()
            .zip(sessions)
            .enumerate()
            .map(|(at, (part, entry))| {
                let title = part.title.as_str();
                let state = entry.map_or(State::NotStarted, State::of);
                let sign = match state {
                    State::Waits(_) => Stands::Waits,
                    State::Running => Stands::Runs,
                    State::NotStarted => Stands::Open,
                    State::Ended => Stands::Stopped,
                };
                let branch = entry.and_then(|entry| entry.branch.as_ref());
                let branch = branch.map(|branch| format!(" · {}", branch.as_str()));
                let below = format!("{state}{}", branch.unwrap_or_default());
                let why = entry.and_then(|entry| self.errors.get(&entry.id));
                let why = why.map(|why| said(&WARNING, k.fg.critical, why.as_str(), k));
                let actions = entry.iter().flat_map(|entry| {
                    let open = Command::Open(Open::Existing(entry.id.to_string()));
                    let open = icon_button(k, &glyphs::ARROW_RIGHT, &format!("{OPEN}: {title}"))
                        .help(OPEN)
                        .press_on_return(true)
                        .on_press(send(open))
                        .build(k);
                    let begin = (state == State::NotStarted).then(|| {
                        let ids = parts::not_started(sessions);
                        secondary(BEGIN, k)
                            .on_press(send(Command::OpenParts(ids)))
                            .build(k)
                            .label(format!("{BEGIN}: {title}"))
                    });
                    let copy = parts::merge(entry).map(|command| {
                        let copied = self.copied.what() == Some(&*command);
                        copy_button(k, &format!("{COPY}: {title}"), copied)
                            .help(COPY)
                            .press_on_return(true)
                            .on_press(move |state: &mut S, tx: &mut Tx| {
                                (port.get_mut)(state).copied.copy(command.clone(), tx);
                            })
                            .build(k)
                    });
                    [begin, copy.map(acts), Some(open)].into_iter().flatten()
                });
                let sign = stands(sign, k);
                let title = coded(title, theme::UI, k.fg.neutral);
                let below = paragraph(below, theme::SMALL, k.fg.subtle);
                let why = why.map(|why| why.pb(S2));
                col()
                    .key(format!("part {at}"))
                    .w_full()
                    .child(wrote(k, Some(sign), title, Some(below), actions))
                    .children(why)
            });
        let mark = Some(source_mark(Source::Inside, k));
        panel::section("파트", mark, k)
            .child(ruled(lines, k))
            .child(about(parts::RESULTS, k).pt(S1))
    }
}

/// What stands in the panel. `entries` is the last list of sessions, and `lead` the one on the
/// screen.
pub(crate) fn view<S: 'static>(
    page: &Page,
    session: &Session,
    entries: &[SessionEntry],
    lead: &str,
    k: &Kit,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    let ask = port.ask;
    let top = Top {
        name: NAME,
        summary: None,
        // Each section says it itself.
        source: None,
        covers,
    };
    let mut content = Vec::new();
    if let Some(why) = &page.trouble {
        let why = said(&WARNING, k.fg.critical, why.as_str(), k);
        content.push(why.live_region(LiveRegion::Polite));
    }
    match parts::proposal(session) {
        None => content.push(about(NOTHING, k)),
        Some(proposal) => {
            let sessions = parts::sessions(entries, lead, &proposal);
            // The button is for the parts that are still to be made.
            let offers = match &page.look {
                Some(Ok(look)) if page.asked == proposal => !look.missing.is_empty(),
                _ => sessions.iter().any(Option::is_none),
            };
            if offers {
                content.extend(page.offer(&proposal, k, port));
            }
            if sessions.iter().any(Option::is_some) {
                content.push(page.made(&proposal, &sessions, k, port));
            }
        }
    }
    if parts::running(entries, lead).next().is_some() {
        let lead = lead.to_owned();
        let end = secondary_danger(parts::END_ALL, k)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                let end = Command::EndParts(lead.clone());
                ask(state, Request::Send(end), tx);
            })
            .build(k);
        content.push(row().child(end));
    }
    let content = col()
        .px(S4)
        .py(S4)
        .gap(theme::SECTION)
        .on_layout(move |state: &mut S, rect| (port.get_mut)(state).body = rect)
        .children(content);
    panel(top, k, ask, None).child(panel::body(k, "나누기의 내용", content))
}
