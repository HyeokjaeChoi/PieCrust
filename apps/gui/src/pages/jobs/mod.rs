//! What the agent left running inside, its explorers and agents, and the host commands that the
//! user approved.
//! What comes from places that are not trusted alike never shares a section.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use piecrust_client::could_not_listen;
use piecrust_client::jobs::{
    Commands, EXPLORERS, EXPLORERS_ARE, Explorers, Inside, Job, NOT_ALL, NOTE, ONLY_NODE_SERVERS,
    STOPS_WITH_THE_RUN, State,
};
use piecrust_core::{Session, Sourced, Text, Turn};

use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    self, El, Kit, STOP, Stands, Tx, WARNING, boxed, col, foreign, icon_button, listed, meanwhile,
    paragraph, waits_for_another,
};
use crate::shared::panel::{
    self, Top, about, details, fact, item, opens, panel, ruled, said, source_mark, wrote,
};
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
    /// The ones that have ended and whose output is open, by the key of their row.
    opened: BTreeSet<String>,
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
    let list = List {
        now: now.map_or(0, |now| now.as_secs()),
        attached,
        opened: &page.opened,
        k,
        port,
    };
    let found = Explorers::read(session);
    let shown = [
        (
            "안에서 돌린 작업",
            Inside::SOURCE,
            jobs_inside(Inside::read(session), &list),
        ),
        (
            "탐색자와 에이전트",
            Explorers::SOURCE,
            explorers(&found, &list),
        ),
        (
            "승인한 호스트 명령",
            Commands::SOURCE,
            host_commands(page.found.as_ref(), session, &list),
        ),
    ];
    // Where the one above comes from. A section says it only where that changes.
    let mut from = None;
    let shown: Vec<El> = shown
        .into_iter()
        .filter_map(|(title, source, content)| {
            let content = content?;
            let mark = (from.replace(source) != Some(source)).then(|| source_mark(source, k));
            Some(panel::section(title, mark, k).child(ruled(content, k)))
        })
        .collect();
    let shown = if shown.is_empty() {
        let none = "실행 중이거나 끝난 작업이 없습니다";
        vec![about(none, k)]
    } else {
        let note = |words: &str| about(words, k);
        let ports = cfg!(target_os = "macos").then(|| note(ONLY_NODE_SERVERS));
        let notes = [Some(note(NOT_ALL)), ports, Some(note(EXPLORERS_ARE))];
        let flip = move |state: &mut S| {
            let page = (port.get_mut)(state);
            page.details = !page.details;
        };
        // Each model once, by its name.
        let models = found.iter().flat_map(|found| &found.each);
        let models: BTreeMap<_, _> = models.filter_map(|(_, one)| one.model.clone()).collect();
        let models = models.iter().map(|(name, id)| fact(*name, id.as_str(), k));
        let more = notes.into_iter().flatten().chain(models);
        let more = details(page.details, k, flip, more);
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

/// What every row needs.
struct List<'a, S: 'static> {
    /// The second since 1970.
    now: u64,
    attached: u32,
    opened: &'a BTreeSet<String>,
    k: &'a Kit,
    port: Port<S, Page>,
}

fn jobs_inside<S: 'static>(
    inside: Result<Inside, &'static str>,
    list: &List<S>,
) -> Option<Vec<El>> {
    let k = list.k;
    Some(match inside {
        Err(why) => vec![said(&WARNING, k.fg.warning, why, k)],
        Ok(Inside(jobs)) if jobs.is_empty() => return None,
        Ok(Inside(jobs)) => {
            let each = |(id, job): &(u32, Job)| {
                let id = *id;
                let stop = ("작업 멈추기", move || Request::StopJob(id));
                // Why its server did not come up, in our words.
                let hint = could_not_listen(job.output.as_str()).map(|words| about(words, k));
                let hint = hint.map(|hint| hint.pl(UNDER_NAME).pb(S3));
                listed(
                    list.shown(format!("inside {id}"), job, None, stop)
                        .children(hint),
                )
            };
            jobs.iter().map(each).collect()
        }
    })
}

fn explorers<S: 'static>(
    found: &Result<Explorers, &'static str>,
    list: &List<S>,
) -> Option<Vec<El>> {
    let k = list.k;
    let warning = |why: &str| said(&WARNING, k.fg.warning, why, k);
    let mut content = Vec::new();
    match found {
        Err(why) => content.push(warning(why)),
        Ok(found) => {
            content.extend(found.limited().map(|why| warning(why).pb(S2)));
            content.extend(found.each.iter().map(|(id, one)| {
                let id = *id;
                let stop = ("탐색 멈추기", move || Request::StopExplorer(id));
                listed(list.shown(format!("explorer {id}"), &one.job, Some(&one.brief), stop))
            }));
        }
    }
    (!content.is_empty()).then_some(content)
}

fn host_commands<S: 'static>(
    found: Option<&Result<Commands, Text>>,
    session: &Session,
    list: &List<S>,
) -> Option<Vec<El>> {
    let k = list.k;
    Some(match found {
        None => vec![meanwhile(about("호스트 명령을 읽는 중입니다", k))],
        Some(Err(why)) => vec![said(&WARNING, k.fg.warning, why.as_str(), k)],
        Some(Ok(found)) => {
            let found = found.now(session);
            let each = |(at, job): (usize, &Job)| {
                let stop = ("지금 작업 중단", || Request::Stop);
                // A new one comes in above, so they are counted from the oldest.
                listed(list.shown(format!("host {}", found.more + at), job, None, stop))
            };
            let oldest_first = found.commands.iter().rev().enumerate();
            let mut content: Vec<El> = oldest_first.map(each).collect();
            content.reverse();
            let more = (found.more > 0)
                .then(|| about(format!("앞의 {}개는 보이지 않습니다", found.more), k));
            let stops = (found.running() > 0).then(|| about(STOPS_WITH_THE_RUN, k));
            if more.is_some() || stops.is_some() {
                let notes = col().key("notes").w_full().gap(S1).pt(S2);
                content.push(listed(notes.children(more).children(stops)));
            }
            if content.is_empty() {
                return None;
            }
            content
        }
    })
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

/// Where the words of a row begin, past the column of its sign.
const UNDER_NAME: f32 = theme::ICON + S2;

impl<S: 'static> List<'_, S> {
    /// Its name says which command it is for, and its tooltip only what it does.
    fn stop_button(&self, job: &Job, does: &str, request: impl Fn() -> Request + 'static) -> El {
        let name = format!("{does}: {}", first_line(job.command.as_str()));
        let ask = self.port.ask;
        icon_button(self.k, &STOP, &name)
            .help(does)
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| ask(state, request(), tx))
            .build(self.k)
    }

    /// The command and how it goes. Of an explorer its task, and who it is below. The end of what
    /// it wrote is there while it runs or if it failed, and else behind a press. `stop` is what
    /// its button is called and asks for.
    fn shown(
        &self,
        key: String,
        job: &Job,
        who: Option<&Text>,
        stop: (&str, impl Fn() -> Request + 'static),
    ) -> El {
        let k = self.k;
        let words = job.command.as_str();
        let small = |words: &str| paragraph(words, theme::SMALL, k.fg.subtle);
        // A running time counts on in the same words. Another state is new ones.
        let stands = waits_for_another(small(&job.standing(self.now)));
        let stands = col()
            .w_full()
            .child(stands.key(format!("{:?}", job.state)))
            .children(who.map(|who| foreign(who.as_str(), theme::SMALL, k.fg.subtle)));
        let sign = match job.state {
            _ if job.failed() => Stands::Failed,
            State::Running => Stands::Runs,
            State::Unknown => Stands::Unknown,
            State::Stopped | State::Limit => Stands::Stopped,
            _ => Stands::Done,
        };
        let sign = kit::stands(sign, k);

        let output = job.output.as_str().trim_end();
        let lines: Vec<&str> = output.lines().collect();
        let end = lines.get(lines.len().saturating_sub(theme::JOB_LINES)..);
        let end = end.unwrap_or_default().join("\n");
        let output = (!end.is_empty()).then(|| {
            let words = paragraph(end, theme::CODE, k.fg.muted);
            let output = boxed(k, col().child(words));
            col().w_full().pl(UNDER_NAME).pb(S3).child(output)
        });

        let name = first_line(words).to_owned();
        let whole = col().role("group").label(name.as_str()).w_full();
        let stop = job.runs().then(|| self.stop_button(job, stop.0, stop.1));
        // A task is a sentence of the agent, and behind the line that says so it needs no marks.
        let row = if who.is_some() {
            wrote(k, Some(sign), panel::theirs(k, words), Some(stands), stop)
        } else {
            let command = paragraph(words, theme::CODE, k.fg.neutral);
            item(Some(sign), command, Some(stands), stop)
        };
        if output.is_none() || job.runs() || job.failed() {
            return whole.child(row).children(output).key(key);
        }
        let opened = format!("{} {key}", self.attached);
        let open = self.opened.contains(&opened);
        let of = self.port.get_mut;
        let flip = move |state: &mut S| {
            let page = of(state);
            if !page.opened.remove(&opened) {
                page.opened.insert(opened.clone());
            }
        };
        let name = format!("출력: {name}");
        whole
            .child(opens(k, name, open, flip, row, None, output))
            .key(key)
    }
}
