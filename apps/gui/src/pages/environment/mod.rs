//! What the sandbox of the session opens.

use std::time::{SystemTime, UNIX_EPOCH};

use piecrust_client::{Environment, Section};
use piecrust_core::cost::Switch;
use piecrust_core::images::{self, Choice};
use piecrust_core::{Session, Sourced, Text, search};

use crate::shared::kit::theme::{self, S2, S4};
use crate::shared::kit::{El, Kit, Tx, col, label, meanwhile, paragraph, switch_row, tag};
use crate::shared::panel::{self, Top, details, panel};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "실행 환경";
/// The section with the switch of the web search, as its title is.
const SEARCH: &str = "웹 검색";
/// The key of that switch.
pub(crate) const SWITCH: &str = "search switch";
/// The key of the switch of the images.
pub(crate) const IMAGES_SWITCH: &str = "images switch";

#[derive(Default)]
pub(crate) struct Page {
    /// `None` until the first answer.
    pub(crate) found: Option<Result<Box<Environment>, Text>>,
    /// The notes of the sections are open.
    details: bool,
}

/// The sections whose lines are paths, hosts and repositories.
const CODE: [&str; 6] = [
    "쓸 수 있는 곳",
    "읽기만 하는 곳",
    "허용한 도메인",
    "이 세션에서 승인한 도메인",
    "GitHub 저장소",
    "이 컴퓨터의 포트",
];

pub(crate) fn focus(tx: &mut Tx) {
    panel::focus(None, tx);
}

/// The switch of the web search, if the session takes its order.
pub(crate) fn switch(session: &Session) -> Option<Switch> {
    search::switch(session).filter(|switch| session.takes(&switch.order))
}

/// What the question about images offers, while there is something to ask: nobody makes them yet,
/// the session takes the order, and a company has its key.
pub(crate) fn painters(session: &Session) -> Option<Vec<Choice>> {
    let choices = images::choices(session);
    let asks = session.images().is_none()
        && session.takes(&images::off())
        && choices.iter().any(|choice| choice.has_key);
    asks.then_some(choices)
}

/// Whether the switch of the images is on, and `None` where there is no switch.
pub(crate) fn images_switch(session: &Session) -> Option<bool> {
    let on = session.images().is_some();
    let there = match on {
        true => session.takes(&images::off()),
        false => painters(session).is_some(),
    };
    there.then_some(on)
}

pub(crate) fn view<S: 'static>(
    page: &Page,
    session: &Session,
    k: &Kit,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    let known = matches!(page.found, Some(Ok(_)));
    let top = Top {
        name: NAME,
        summary: None,
        source: known.then_some(Environment::SOURCE),
        covers,
    };
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    // First, and there before the rest: turning them off is always possible.
    let searches = |part| {
        let asked = switch(session);
        let it = Reaching {
            name: SEARCH,
            key: SWITCH,
            on: asked.as_ref().map(|asked| asked.on),
            by: session.searches(),
            waits: session.search_waits(),
            missing: search::missing(session),
            none: "나간 검색어 없음",
        };
        reaching(it, part, k, move |state: &mut S, tx| {
            if let Some(asked) = &asked {
                (port.ask)(state, Request::Search(Box::new(asked.clone())), tx);
            }
        })
    };
    let paints = |part| {
        let on = images_switch(session);
        let it = Reaching {
            name: images::NAME,
            key: IMAGES_SWITCH,
            on,
            by: session.images(),
            waits: session.images_wait(),
            missing: images::missing(session),
            none: "만든 이미지 없음",
        };
        reaching(it, part, k, move |state: &mut S, tx| {
            (port.ask)(state, Request::Images(on == Some(true)), tx);
        })
    };
    let content = match &page.found {
        None => vec![
            searches(None),
            paints(None),
            meanwhile(note("실행 환경을 읽는 중입니다")),
        ],
        Some(Err(why)) => vec![searches(None), paints(None), note(why.as_str())],
        Some(Ok(environment)) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let chosen = session.status().model.as_ref().map(|model| &model.id);
            let sections = environment.sections(chosen, now.map_or(0, |now| now.as_secs()));
            let named = |name: &str| sections.iter().find(|part| part.title == name);
            let switched = [searches(named(SEARCH)), paints(named(images::NAME))];
            let notes = sections.iter().filter(|part| !part.stays).map(|part| {
                let name = paragraph(part.title, theme::SMALL_STRONG, k.fg.muted);
                col().w_full().child(name).child(note(part.note))
            });
            let flip = move |state: &mut S| {
                let page = (port.get_mut)(state);
                page.details = !page.details;
            };
            let more = details(page.details, k, flip, notes);
            let rest = sections.iter();
            let rest = rest.filter(|part| ![SEARCH, images::NAME].contains(&part.title));
            let rest = rest.map(|part| section(part, k));
            switched.into_iter().chain(rest).chain([more]).collect()
        }
    };
    let content = col().px(S4).py(S4).gap(theme::SECTION).children(content);
    panel(top, k, port.ask, None).child(panel::body(k, "실행 환경의 내용", content))
}

fn section(part: &Section, k: &Kit) -> El {
    group(part.title)
        .child(title(part.title, k))
        .children(body(part, "없음", k))
}

fn group(name: &'static str) -> El {
    col().key(name).role("group").label(name).w_full().gap(S2)
}

fn title(words: &str, k: &Kit) -> El {
    tag(words, theme::UI_STRONG, k.fg.neutral)
        .role("heading")
        .level(2)
}

/// The lines of a section, or `empty` when it has none, and its note if it stays.
fn body(part: &Section, empty: &'static str, k: &Kit) -> impl Iterator<Item = El> {
    let font = match CODE.contains(&part.title) {
        true => theme::CODE,
        false => theme::NOTE,
    };
    let line = move |line: &String| paragraph(line, font, k.fg.neutral);
    let none = part.lines.is_empty();
    let none = none.then(|| paragraph(empty, theme::NOTE, k.fg.muted));
    let note = part
        .stays
        .then(|| paragraph(part.note, theme::NOTE, k.fg.muted));
    part.lines.iter().map(line).chain(none).chain(note)
}

/// What the user can let reach out of the sandbox, as its section shows it.
struct Reaching<'a> {
    name: &'static str,
    /// The key of the switch.
    key: &'static str,
    /// Whether the switch is on, and `None` where there is no switch.
    on: Option<bool>,
    /// Who does it, while the user lets them.
    by: Option<&'a Text>,
    /// Their key is still being read.
    waits: bool,
    /// Why nobody can do it.
    missing: Option<String>,
    /// What stands in place of an empty list.
    none: &'static str,
}

/// The switch, what it says, and what went out once that is known.
fn reaching<S: 'static>(
    it: Reaching<'_>,
    part: Option<&Section>,
    k: &Kit,
    press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    // The row of the switch is higher than its words, which is room enough under them.
    let room = if it.on.is_some() { 0.0 } else { S2 };
    let head = match it.on {
        Some(on) => {
            let name = label(it.name, theme::UI_STRONG, k.fg.neutral)
                .role("heading")
                .level(2);
            switch_row(k, on, it.key, it.name, name, press)
        }
        None => title(it.name, k),
    };
    let state = match it.by {
        Some(by) if it.waits => {
            format!("켜는 중 · {}의 API key를 읽고 있습니다", by.as_str())
        }
        Some(by) => format!("켜져 있습니다 · {}", by.as_str()),
        // Why there is no switch says more than that it is off.
        None => it.missing.unwrap_or_else(|| "꺼져 있습니다".to_owned()),
    };
    // The state belongs to the switch, so it is closer to it than the list, and quieter.
    let switched =
        col()
            .w_full()
            .gap(room)
            .child(head)
            .child(paragraph(state, theme::NOTE, k.fg.muted));
    let went = part.into_iter();
    group(it.name)
        .child(switched)
        .children(went.flat_map(|part| body(part, it.none, k)))
}
