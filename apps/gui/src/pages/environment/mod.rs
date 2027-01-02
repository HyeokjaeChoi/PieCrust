//! What the sandbox of the session opens.

use std::time::{SystemTime, UNIX_EPOCH};

use piecrust_client::{Environment, Section};
use piecrust_core::cost::Switch;
use piecrust_core::images::{self, Choice};
use piecrust_core::{Session, Sourced, Text, search};

use crate::shared::kit::theme::{self, S2, S4};
use crate::shared::kit::{El, Kit, Tx, WARNING, col, meanwhile, paragraph, path, switch_item, tag};
use crate::shared::panel::{
    self, Top, about, details, fact, item, meta, panel, quoted, ruled, said,
};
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
    let note = |words: &str| about(words, k);
    // First, and there before the rest: turning them off is always possible.
    let found = match &page.found {
        Some(Ok(environment)) => Some(environment),
        _ => None,
    };
    let asked = switch(session);
    let searches = Reaching {
        name: SEARCH,
        key: SWITCH,
        on: asked.as_ref().map(|asked| asked.on),
        by: session.searches(),
        waits: session.search_waits(),
        missing: search::missing(session),
        what: "검색어를",
        none: found
            .and_then(|found| found.searches.as_ref())
            .filter(|searches| searches.is_empty())
            .map(|_| "나간 검색어 없음"),
    };
    let searches = reaching(searches, k, move |state: &mut S, tx| {
        if let Some(asked) = &asked {
            (port.ask)(state, Request::Search(Box::new(asked.clone())), tx);
        }
    });
    let on = images_switch(session);
    let paints = Reaching {
        name: images::NAME,
        key: IMAGES_SWITCH,
        on,
        by: session.images(),
        waits: session.images_wait(),
        missing: images::missing(session),
        what: "이미지의 설명을",
        none: found
            .and_then(|found| found.images.as_ref())
            .filter(|images| images.is_empty())
            .map(|_| "만든 이미지 없음"),
    };
    let paints = reaching(paints, k, move |state: &mut S, tx| {
        (port.ask)(state, Request::Images(on == Some(true)), tx);
    });
    let out = panel::section("밖으로 나가는 것", None, k).child(ruled([searches, paints], k));
    let rest = match &page.found {
        None => vec![meanwhile(note("실행 환경을 읽는 중입니다"))],
        Some(Err(why)) => vec![said(&WARNING, k.fg.warning, why.as_str(), k)],
        Some(Ok(environment)) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let now = now.map_or(0, |now| now.as_secs());
            let chosen = session.status().model.as_ref().map(|model| &model.id);
            let sections = environment.sections(chosen, now);
            let notes = sections.iter().filter(|part| !part.stays).map(|part| {
                let name = paragraph(part.title, theme::ABOUT, k.fg.neutral);
                col().w_full().child(name).child(note(part.note))
            });
            let flip = move |state: &mut S| {
                let page = (port.get_mut)(state);
                page.details = !page.details;
            };
            let more = details(page.details, k, flip, notes);
            // What is wrong with a list stands by the switches, and the model by the models.
            let told = sections.iter().filter(|part| part.stays);
            let (lists, models): (Vec<&Section>, Vec<_>) =
                told.partition(|part| [SEARCH, images::NAME].contains(&part.title));
            let parts = [
                searched(environment, now, k),
                painted(environment, now, k),
                Some(folders(environment, k)),
                Some(hosts(environment, k)),
                Some(runs(environment, k).children(models.into_iter().map(|part| model(part, k)))),
            ];
            let parts = parts.into_iter().flatten();
            let lists = lists.into_iter().map(|part| lost(part, k));
            lists.chain(parts).chain([more]).collect()
        }
    };
    let content = col().px(S4).py(S4).gap(theme::SECTION);
    let content = content.child(out).children(rest);
    panel(top, k, port.ask, None).child(panel::body(k, "실행 환경의 내용", content))
}

/// The list of what has left cannot be read.
fn lost(part: &Section, k: &Kit) -> El {
    let lost = part.lines.first().map_or("", String::as_str);
    let words = format!("{lost}. {}", part.note);
    said(&WARNING, k.fg.warning, words, k)
}

/// Another model has answered than the chosen one.
fn model(part: &Section, k: &Kit) -> El {
    said(&WARNING, k.fg.warning, part.note, k).pt(S2)
}

/// What the agent wrote, which has left. All of it can be read here.
fn words(words: &Text, k: &Kit) -> El {
    quoted(k, paragraph(words.as_str(), theme::UI, k.fg.neutral))
}

fn searched(environment: &Environment, now: u64, k: &Kit) -> Option<El> {
    let searches = environment.searches.as_ref()?;
    let rows = searches.iter().rev().map(|search| {
        let instead: Vec<&str> = search.instead.iter().map(Text::as_str).collect();
        let instead = (!instead.is_empty()).then(|| {
            let words = format!("검색한 모델이 바꾼 말: {}", instead.join(", "));
            paragraph(words, theme::SMALL, k.fg.subtle)
        });
        let state = search.state().map(|state| meta(state, k));
        let below =
            (state.is_some() || instead.is_some()).then(|| col().children(state).children(instead));
        let age = tag(search.age(now), theme::SMALL, k.fg.subtle);
        item(None, words(&search.words, k), below, [age])
    });
    let part = panel::section("나간 검색어", None, k).child(ruled(rows, k));
    (!searches.is_empty()).then_some(part)
}

fn painted(environment: &Environment, now: u64, k: &Kit) -> Option<El> {
    let images = environment.images.as_ref()?;
    let rows = images.iter().rev().map(|image| {
        let state = meta(image.state(now), k);
        let price = image.price();
        let price = price.map(|price| tag(price, theme::SMALL, k.fg.subtle));
        item(None, words(&image.words, k), Some(state), price)
    });
    let part = panel::section("만든 이미지", None, k).child(ruled(rows, k));
    (!images.is_empty()).then_some(part)
}

/// Paths or hosts, each with a word on what it is.
fn places<'a>(
    places: impl IntoIterator<Item = (&'a str, &'static str)>,
    k: &Kit,
) -> impl Iterator<Item = El> {
    places.into_iter().map(move |(place, kind)| {
        // The code font looks heavier than the words around it, and there are many.
        let title = path(place, theme::CODE, k.fg.muted);
        item(None, title, None, [tag(kind, theme::SMALL, k.fg.subtle)])
    })
}

fn folders(environment: &Environment, k: &Kit) -> El {
    let write = std::iter::once(&environment.workspace).chain(&environment.write);
    let write = write.map(|path| (path.as_str(), "쓰기"));
    let read = environment.read.iter().map(|path| (path.as_str(), "읽기"));
    panel::section("폴더", None, k).child(panel::rows(places(write.chain(read), k)))
}

fn hosts(environment: &Environment, k: &Kit) -> El {
    let ports = environment.ports.iter();
    let ports: Vec<String> = ports.map(|port| format!("localhost:{port}")).collect();
    let kinds = [
        (&environment.domains, "정책"),
        (&environment.approved, "이 세션"),
        (&environment.repositories, "저장소"),
    ];
    let hosts = kinds
        .into_iter()
        .flat_map(|(hosts, kind)| hosts.iter().map(move |host| (host.as_str(), kind)));
    let hosts = hosts.chain(ports.iter().map(|port| (port.as_str(), "포트")));
    let mut rows: Vec<El> = places(hosts, k).collect();
    if rows.is_empty() {
        rows.push(about(
            "열린 곳이 없습니다. 다른 도메인은 열기 전에 묻습니다.",
            k,
        ));
    }
    panel::section("접속할 수 있는 곳", None, k).child(panel::rows(rows))
}

fn runs(environment: &Environment, k: &Kit) -> El {
    let programs = environment.programs.iter();
    let programs = programs.map(|(name, version)| fact(name.as_str(), version.as_str(), k));
    let models = environment.models.iter().enumerate();
    let models = models.map(|(at, model)| {
        let name = ["마지막 모델", "앞선 모델"][at.min(1)];
        fact(name, model.as_str(), k)
    });
    let instead = environment.instead.iter();
    let instead = instead.map(|model| fact("거부할 때", model.as_str(), k));
    let rows = [fact("샌드박스", environment.sandbox.as_str(), k)].into_iter();
    panel::section("실행", None, k).child(panel::rows(
        rows.chain(programs).chain(models).chain(instead),
    ))
}

/// What the user can let reach out of the sandbox.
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
    /// What it sends, as the object of a sentence.
    what: &'static str,
    /// Nothing has left, if that is known.
    none: Option<&'static str>,
}

/// Its name with the switch, and below it who does it, or why nobody can.
fn reaching<S: 'static>(
    it: Reaching<'_>,
    k: &Kit,
    press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let waits = |by: &Text| format!("켜는 중 · {}의 API key를 읽고 있습니다", by.as_str());
    let Some(on) = it.on else {
        // There is no switch to say it.
        let state = match it.by {
            Some(by) if it.waits => waits(by),
            Some(by) => format!("켜져 있습니다 · {}", by.as_str()),
            None => it.missing.unwrap_or_else(|| "꺼져 있습니다".to_owned()),
        };
        let state = paragraph(state, theme::SMALL, k.fg.subtle);
        return item(None, panel::named(it.name, k), Some(state), None);
    };
    let state = match it.by {
        Some(by) if it.waits => waits(by),
        Some(by) => {
            let none = it
                .none
                .map_or_else(String::new, |none| format!(" · {none}"));
            format!("{} {}에 보냅니다{none}", it.what, by.as_str())
        }
        None => format!("켜면 {} 밖으로 보냅니다", it.what),
    };
    switch_item(k, on, it.key, it.name, Some(&state), press)
}
