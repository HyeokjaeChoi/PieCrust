//! What the agent left running inside, its explorers, and the host commands that the user approved.
//! What comes from places that are not trusted alike never shares a section.

use std::cell::RefCell;
use std::time::{SystemTime, UNIX_EPOCH};

use piecrust_client::could_not_listen;
use piecrust_client::jobs::{
    Commands, EXPLORERS, EXPLORERS_ARE, Explorers, Inside, Job, NOT_ALL, NOTE, ONLY_NODE_SERVERS,
    STOPS_WITH_THE_RUN,
};
use piecrust_core::{Session, Sourced, Text, Turn};

use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    El, Kit, STOP, Tx, boxed, col, failed, icon_button, listed, live, meanwhile, paragraph, row,
    tag, waits_for_another,
};
use crate::shared::panel::{self, Top, details, panel, source_mark};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "작업";

#[derive(Default)]
pub(crate) struct Page {
    /// The host commands. `None` until the first answer.
    found: Option<Result<Commands, Text>>,
    /// The second of the window's clock that is drawn, while something runs.
    second: Option<u64>,
    /// The explanations are open.
    details: bool,
    /// The two notes from inside that were read last, and how many run by them. Every frame asks
    /// for that number, and reading a note parses it.
    inside: RefCell<(Option<Text>, Option<Text>, usize)>,
}

impl Page {
    pub(crate) fn arrived(&mut self, found: Result<Commands, Text>) {
        self.found = Some(found);
    }

    /// Which host commands the last answer has: how many are left out, and how many are there.
    pub(crate) fn rows(&self) -> Option<(usize, usize)> {
        let found = self.found.as_ref()?.as_ref().ok()?;
        Some((found.more, found.commands.len()))
    }

    /// The jobs that run, inside and on the host, as far as the last answer knows.
    pub(crate) fn running(&self, session: &Session) -> usize {
        // With the harness all of them have ended.
        if session.turn() == Turn::Ended {
            return 0;
        }
        let found = self.found.as_ref().and_then(|found| found.as_ref().ok());
        self.running_inside(session) + found.map_or(0, Commands::running)
    }

    fn running_inside(&self, session: &Session) -> usize {
        let note = |key| session.status().note(key);
        let (jobs, explorers) = (note(NOTE), note(EXPLORERS));
        let mut kept = self.inside.borrow_mut();
        if (kept.0.as_ref(), kept.1.as_ref()) != (jobs, explorers) {
            let jobs_run = Inside::read(session).map_or(0, |inside| inside.running());
            let explorers_run = Explorers::read(session).map_or(0, |found| found.running());
            *kept = (jobs.cloned(), explorers.cloned(), jobs_run + explorers_run);
        }
        kept.2
    }

    /// Lets the run times go on while the page is in sight and `runs`. Returns whether another
    /// second is to be drawn.
    pub(crate) fn tick(&mut self, now: f64, runs: bool, tx: &mut Tx) -> bool {
        // A clock never runs for longer than this holds.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "not negative"
        )]
        let second = runs.then(|| now.max(0.0) as u64);
        if let Some(second) = second {
            #[expect(clippy::cast_precision_loss, reason = "seconds of one window")]
            tx.wake_at((second + 1) as f64);
        }
        std::mem::replace(&mut self.second, second) != second
    }
}

pub(crate) fn focus(tx: &mut Tx) {
    panel::focus(None, tx);
}

/// `attached` is another number with another session.
pub(crate) fn view<S: 'static>(
    page: &Page,
    session: &Session,
    attached: u32,
    k: &Kit,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    let top = Top {
        name: NAME,
        summary: None,
        // Each section says its own.
        source: None,
        covers,
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs());
    let shown = [
        (
            "안에서 돌린 작업",
            Inside::SOURCE,
            jobs_inside(Inside::read(session), now, k, port),
        ),
        (
            "탐색자",
            Explorers::SOURCE,
            explorers(Explorers::read(session), now, k, port),
        ),
        (
            "승인한 호스트 명령",
            Commands::SOURCE,
            host_commands(page.found.as_ref(), session, now, k, port),
        ),
    ];
    // Where the one above comes from. A section says it only where that changes.
    let mut from = None;
    let shown: Vec<El> = shown
        .into_iter()
        .filter_map(|(title, source, content)| {
            let content = content?;
            let mark = (from.replace(source) != Some(source)).then(|| source_mark(source, k));
            Some(section(title, mark, k).child(things(content)))
        })
        .collect();
    let shown = if shown.is_empty() {
        let none = "실행 중이거나 끝난 작업이 없습니다";
        vec![paragraph(none, theme::NOTE, k.fg.muted)]
    } else {
        let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
        let ports = cfg!(target_os = "macos").then(|| note(ONLY_NODE_SERVERS));
        let notes = [Some(note(NOT_ALL)), ports, Some(note(EXPLORERS_ARE))];
        let flip = move |state: &mut S| {
            let page = (port.get_mut)(state);
            page.details = !page.details;
        };
        let more = details(page.details, k, flip, notes.into_iter().flatten());
        shown.into_iter().chain([more]).collect()
    };
    let sections = col()
        .key(format!("jobs of {attached}"))
        .w_full()
        .gap(theme::SECTION)
        .children(shown);
    let content = col()
        .px(S4)
        .py(S4)
        // The rows of another session take the place of these, and do not move among them.
        .child(waits_for_another(sections));
    panel(top, k, port.ask, None).child(panel::body(k, "작업의 내용", content))
}

fn section(title: &'static str, mark: Option<El>, k: &Kit) -> El {
    let heading = tag(title, theme::UI_STRONG, k.fg.neutral)
        .role("heading")
        .level(2);
    let head = row().w_full().gap(S2).center_y();
    col()
        .key(title)
        .role("group")
        .label(title)
        .w_full()
        .gap(S2)
        .child(head.child(heading).child(row().grow(1.0)).children(mark))
}

fn jobs_inside<S: 'static>(
    inside: Result<Inside, &'static str>,
    now: u64,
    k: &Kit,
    port: Port<S, Page>,
) -> Option<Vec<El>> {
    let small = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    Some(match inside {
        Err(why) => vec![paragraph(why, theme::NOTE, k.fg.warning)],
        Ok(Inside(jobs)) if jobs.is_empty() => return None,
        Ok(Inside(jobs)) => {
            let each = |(id, job): &(u32, Job)| {
                let id = *id;
                let stop = job.runs().then(|| {
                    let request = move || Request::StopJob(id);
                    stop_button(job, "작업 멈추기", request, k, port)
                });
                // Why its server did not come up, in our words.
                let hint = could_not_listen(job.output.as_str()).map(small);
                listed(
                    shown(job, None, now, stop, k)
                        .children(hint)
                        .key(format!("inside {id}")),
                )
            };
            jobs.iter().map(each).collect()
        }
    })
}

fn explorers<S: 'static>(
    found: Result<Explorers, &'static str>,
    now: u64,
    k: &Kit,
    port: Port<S, Page>,
) -> Option<Vec<El>> {
    let mut content = Vec::new();
    match found {
        Err(why) => content.push(paragraph(why, theme::NOTE, k.fg.warning)),
        Ok(found) => {
            let limited = found.limited();
            content.extend(limited.map(|why| paragraph(why, theme::NOTE, k.fg.warning)));
            content.extend(found.each.iter().map(|(id, one)| {
                let id = *id;
                let stop = one.job.runs().then(|| {
                    let request = move || Request::StopExplorer(id);
                    stop_button(&one.job, "탐색 멈추기", request, k, port)
                });
                listed(
                    shown(&one.job, Some(&one.model), now, stop, k).key(format!("explorer {id}")),
                )
            }));
        }
    }
    (!content.is_empty()).then_some(content)
}

fn host_commands<S: 'static>(
    found: Option<&Result<Commands, Text>>,
    session: &Session,
    now: u64,
    k: &Kit,
    port: Port<S, Page>,
) -> Option<Vec<El>> {
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let small = |words: String| paragraph(words, theme::NOTE, k.fg.muted);
    Some(match found {
        None => vec![meanwhile(note("호스트 명령을 읽는 중입니다"))],
        Some(Err(why)) => vec![paragraph(why.as_str(), theme::NOTE, k.fg.warning)],
        Some(Ok(found)) => {
            let found = found.now(session);
            let each = |(at, job): (usize, &Job)| {
                let stop = job.runs().then(|| {
                    let request = || Request::Stop;
                    stop_button(job, "지금 작업 중단", request, k, port)
                });
                // A new one comes in above, so they are counted from the oldest.
                listed(shown(job, None, now, stop, k).key(format!("host {}", found.more + at)))
            };
            let oldest_first = found.commands.iter().rev().enumerate();
            let mut content: Vec<El> = oldest_first.map(each).collect();
            content.reverse();
            let more =
                (found.more > 0).then(|| small(format!("앞의 {}개는 보이지 않습니다", found.more)));
            let stops = (found.running() > 0).then(|| small(STOPS_WITH_THE_RUN.to_owned()));
            if more.is_some() || stops.is_some() {
                let notes = col().key("notes").w_full().gap(S1);
                content.push(listed(notes.children(more).children(stops)));
            }
            if content.is_empty() {
                return None;
            }
            content
        }
    })
}

/// Things of more than one line, further apart than the lines of one are.
fn things(content: Vec<El>) -> El {
    col().key("things").w_full().gap(S4).children(content)
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

/// Its name says which command it is for, and its tooltip only what it does.
fn stop_button<S: 'static>(
    job: &Job,
    does: &str,
    request: impl Fn() -> Request + 'static,
    k: &Kit,
    port: Port<S, Page>,
) -> El {
    let name = format!("{does}: {}", first_line(job.command.as_str()));
    icon_button(k, &STOP, &name)
        .help(does)
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| (port.ask)(state, request(), tx))
        .build(k)
}

/// The command, how it goes and the end of what it wrote. Of an explorer its task, and its model
/// before how it goes.
fn shown(job: &Job, model: Option<&Text>, now: u64, stop: Option<El>, k: &Kit) -> El {
    let color = if job.failed() {
        k.fg.critical
    } else if job.runs() {
        k.fg.accent
    } else {
        k.fg.muted
    };
    let command = paragraph(job.command.as_str(), theme::CODE, k.fg.neutral).grow(1.0);
    // The button is higher than a line, and reaches out of it so that all rows are spaced alike.
    let reach = (theme::BUTTON - theme::CODE.line_height) / 2.0;
    let head = row()
        .w_full()
        .gap(S2)
        .items_start()
        .child(command)
        .children(stop.map(|stop| stop.my(-reach)));
    let output = job.output.as_str().trim_end();
    let lines: Vec<&str> = output.lines().collect();
    let end = lines.get(lines.len().saturating_sub(theme::JOB_LINES)..);
    let end = end.unwrap_or_default().join("\n");
    let output = (!end.is_empty()).then(|| {
        let words = paragraph(end, theme::CODE, k.fg.muted);
        boxed(k, col().child(words)).mt(S1)
    });
    // A running time counts on in the same words. Another state is new ones.
    let stands = job.standing(now);
    let stands = match model {
        Some(model) => format!("{} · {stands}", model.as_str()),
        None => stands,
    };
    let words = paragraph(stands, theme::NOTE, color);
    // Beside the first of the lines, whose height neither sign has.
    let sign = if job.failed() {
        Some(failed(k).mt((theme::NOTE.line_height - theme::ICON) / 2.0))
    } else {
        job.runs()
            .then(|| live(k).mt((theme::NOTE.line_height - theme::LIVE) / 2.0))
    };
    let standing = row().w_full().gap(S2).items_start().children(sign);
    let standing = standing.child(words.grow(1.0));
    let standing = waits_for_another(standing).key(format!("{:?}", job.state));
    col()
        .role("group")
        .label(first_line(job.command.as_str()))
        .w_full()
        .gap(S1)
        .child(head)
        .child(standing)
        .children(output)
}
