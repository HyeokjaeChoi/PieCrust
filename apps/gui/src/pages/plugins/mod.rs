//! The user's own hooks and the plugins: what runs when, how it went, and what a folder would
//! bring. They are the third tab of the panel of the instructions.
//!
//! What there is comes from outside. How often a hook ran comes from inside, and stands apart
//! below the words that say so.

mod install;

use piecrust_client::plugins::{
    Hook, Manage, NO_GUARD, NO_HOOKS, NOT_USED, OF_THE_FOLDER, Outcome, Plugin, Plugins, Runs,
    Whose,
};
use piecrust_client::{Ask, Found};
use piecrust_core::{Session, Sourced, Text};

use install::Reading;

use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    self, El, Kit, RELOAD, Stands, TRASH, Tx, WARNING, boxed, col, foreign, icon_button, meanwhile,
    paragraph, row, secondary, stands, switch_row,
};
use crate::shared::panel::{
    self, about, acts, fact, item, meta, named, ruled, said, signed, source_mark,
};
use crate::shared::{Port, Request};

#[derive(Default)]
pub(crate) struct Page {
    /// `None` until the first answer.
    found: Option<Result<Box<Plugins>, Text>>,
    /// What a folder would bring, in place of the list.
    reading: Option<Reading>,
}

impl Page {
    pub(crate) fn arrived(&mut self, ask: &Ask, found: Found) {
        let found = match &mut self.reading {
            Some(reading) => reading.arrived(found),
            None => Some(found),
        };
        // What was read for nobody is dropped.
        let Some(Found::Plugins(found)) = found else {
            return;
        };
        let answered = self.reading.as_mut().is_some_and(|reading| {
            // What did not work is said over what was read.
            reading.installing.answered(ask, found.as_ref().err())
        });
        if answered {
            self.reading = None;
        }
        self.found = Some(found);
    }

    /// Reads this folder in place of the list. Returns what to ask.
    pub(crate) fn read(&mut self, folder: &str) -> Ask {
        let (reading, ask) = Reading::of(folder);
        self.reading = Some(reading);
        ask
    }

    /// Runs with every turn of the window. `built` is whether the tab is in the window at all,
    /// `covered` whether something stands over it, `body` where the body of the panel is.
    /// Returns whether something is another way now.
    pub(crate) fn tick(
        &mut self,
        now: f64,
        built: bool,
        covered: bool,
        body: [f32; 4],
        tx: &mut Tx,
    ) -> bool {
        let reading = self.reading.as_mut();
        reading.is_some_and(|reading| reading.tick(now, built, covered, body, tx))
    }
}

/// What stands above the body of the panel.
pub(crate) fn problem(page: &Page, k: &Kit) -> Option<El> {
    install::problem(page.reading.as_ref()?, k)
}

/// What stands in the body of the panel.
pub(crate) fn view<S: 'static>(
    page: &Page,
    session: &Session,
    k: &Kit,
    port: Port<S, Page>,
) -> Vec<El> {
    match &page.reading {
        Some(reading) => install::view(reading, k, port),
        None => list(page.found.as_ref(), session, k, port),
    }
}

fn list<S: 'static>(
    found: Option<&Result<Box<Plugins>, Text>>,
    session: &Session,
    k: &Kit,
    port: Port<S, Page>,
) -> Vec<El> {
    let ask = port.ask;
    let guard = said(&WARNING, k.fg.warning, NO_GUARD, k);
    let shown = match found {
        None => return vec![guard, meanwhile(about("훅을 읽는 중입니다", k))],
        Some(Err(why)) => {
            // How things stand after it is not known before they are read again.
            let again = secondary("다시 읽기", k).on_press(move |state: &mut S, tx: &mut Tx| {
                ask(state, Request::Look(Ask::Plugins(Manage::List)), tx);
            });
            let why = said(&WARNING, k.fg.critical, why.as_str(), k);
            let why = col().w_full().gap(S3).child(why);
            return vec![guard, why.child(row().child(again.build(k)))];
        }
        Some(Ok(shown)) => shown,
    };
    let pick = secondary("폴더에서 설치", k).on_press(move |state: &mut S, tx: &mut Tx| {
        ask(state, Request::PickPlugin, tx);
    });
    let (mine, others): (Vec<&Plugin>, Vec<&Plugin>) =
        shown.each.iter().partition(|it| it.whose == Whose::Mine);
    // All of it comes from one place, which the first heading says.
    let mark = source_mark(Plugins::SOURCE, k);
    let none = mine.is_empty().then(|| about(NO_HOOKS, k));
    let file = meta("파일", k).pt(S2);
    let path = kit::path(shown.file.as_str(), theme::CODE, k.fg.muted);
    let own = panel::section(MINE, Some(mark), k)
        .children(none)
        .children(mine.into_iter().map(|it| plugin(it, k, port)))
        .child(col().w_full().child(file).child(path));
    let installed = panel::section("플러그인", None, k)
        .child(ruled(others.into_iter().map(|it| plugin(it, k, port)), k))
        .child(row().pt(S1).child(pick.build(k)));
    let mut content = vec![guard, own, installed];
    if !shown.of_the_folder.is_empty() {
        let paths = shown.of_the_folder.iter();
        let paths = paths.map(|path| paragraph(path.as_str(), theme::CODE, k.fg.muted));
        let paths = col().w_full().pl(theme::ICON + S2).children(paths);
        let why = said(&WARNING, k.fg.warning, OF_THE_FOLDER, k);
        content.push(col().w_full().gap(S1).child(why).child(paths));
    }
    content.extend(ran(shown, session, k));
    content
}

const MINE: &str = "내 훅";

/// How often each of them ran. Code inside says so, and it shares no part with what is checked.
fn ran(shown: &Plugins, session: &Session, k: &Kit) -> Option<El> {
    let rows = match Runs::read(session) {
        Err(why) => said(&WARNING, k.fg.warning, why, k),
        Ok(runs) => {
            let each = shown.each.iter().flat_map(|plugin| {
                let hooks = plugin.hooks.iter();
                hooks.map(|hook| (plugin.whose.name(), hook))
            });
            let each = each.filter_map(|(whose, hook)| {
                let run = runs.0.get(&hook.number?)?;
                let below = paragraph(run.standing(), theme::SMALL, k.fg.subtle);
                let name = paragraph(format!("{} · {whose}", when(hook)), theme::UI, k.fg.neutral);
                let how = match run.last {
                    Outcome::Done | Outcome::Blocked => Stands::Done,
                    Outcome::Failed | Outcome::Late => Stands::Failed,
                    Outcome::Stopped => Stands::Stopped,
                };
                Some(item(Some(stands(how, k)), name, Some(below), None))
            });
            let each: Vec<El> = each.collect();
            if each.is_empty() {
                return None;
            }
            ruled(each, k)
        }
    };
    let mark = Some(source_mark(Runs::SOURCE, k));
    Some(panel::section("이 세션에서 돈 훅", mark, k).child(rows))
}

/// When it runs, and for what.
fn when(hook: &Hook) -> String {
    let matcher = hook.matcher.as_ref();
    let matcher = matcher.map(|matcher| format!(" · {}", matcher.as_str()));
    format!("{}{}", hook.when.words(), matcher.unwrap_or_default())
}

/// The name and how it stands, what it brings, and exactly what it runs.
fn plugin<S: 'static>(plugin: &Plugin, k: &Kit, port: Port<S, Page>) -> El {
    let ask = port.ask;
    let name = plugin.whose.name();
    let press = plugin.offer().map(|(does, turns_on)| {
        let whose = plugin.whose.clone();
        secondary(does, k)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                let turn = Manage::Turn(whose.clone(), turns_on);
                ask(state, Request::Look(Ask::Plugins(turn)), tx);
            })
            .build(k)
            .label(format!("{name} {does}"))
    });
    let small = |words: &str| paragraph(words, theme::SMALL, k.fg.subtle);
    let head = match &plugin.whose {
        // The heading above has its name.
        Whose::Mine => {
            // The switch says whether they are on, and the words only what else there is to say.
            let stands = plugin.standing();
            let more = stands
                .split_once(" · ")
                .map(|(_, more)| small(more).selectable(false));
            match plugin.offer() {
                None => item(None, paragraph(stands, theme::UI, k.fg.neutral), None, None),
                Some((_, turns_on)) => {
                    let words = col().w_full().child(named("훅 쓰기", k)).children(more);
                    let turn = Manage::Turn(Whose::Mine, turns_on);
                    let press = move |state: &mut S, tx: &mut Tx| {
                        ask(state, Request::Look(Ask::Plugins(turn.clone())), tx);
                    };
                    switch_row(k, !turns_on, "my hooks", MINE, words, press).h(theme::ITEM.1)
                }
            }
        }
        Whose::Plugin(of) => {
            let from = plugin.from.as_ref();
            let path = from.map(|from| paragraph(from.as_str(), theme::CODE, k.fg.muted));
            let version = plugin.version.as_ref();
            let standing = match version {
                Some(version) => format!("버전 {} · {}", version.as_str(), plugin.standing()),
                None => plugin.standing().to_owned(),
            };
            let below = col().w_full().child(small(&standing)).children(path);
            let name = named(name, k).role("heading").level(3);
            let buttons = installed(of, from, k, port).into_iter().map(acts);
            item(None, name, Some(below), buttons.chain(press))
        }
    };
    let names = |names: &[Text]| {
        let names: Vec<&str> = names.iter().map(Text::as_str).collect();
        names.join(", ")
    };
    let brings = [("스킬", &plugin.skills), ("명령", &plugin.commands)];
    let brings = brings.into_iter().filter(|(_, all)| !all.is_empty());
    let brings = brings.map(|(what, all)| fact(what, names(all), k));
    let runs = |key: String, title: String, below: Option<String>, command: &Text| {
        let title = paragraph(title, theme::UI, k.fg.neutral);
        let command = paragraph(command.as_str(), theme::CODE, k.fg.neutral);
        col()
            .key(key)
            .w_full()
            .pb(S2)
            .child(item(None, title, below.map(|words| small(&words)), None))
            .child(boxed(k, col().child(command)))
    };
    let servers = plugin.servers.iter().enumerate().map(|(place, server)| {
        let title = format!("MCP 서버 {}", server.name.as_str());
        runs(format!("server {place}"), title, None, &server.command)
    });
    let hooks = plugin.hooks.iter().enumerate().map(|(place, hook)| {
        let blocks = hook.blocks_on_failure.then_some(" · 실패하면 막습니다");
        let below = format!("{}초까지{}", hook.seconds, blocks.unwrap_or_default());
        runs(
            format!("hook {place}"),
            when(hook),
            Some(below),
            &hook.command,
        )
    });
    let unused = (!plugin.unused.is_empty()).then(|| {
        let why = plugin.unused.iter();
        let why = why.map(|why| {
            let why = foreign(why.as_str(), theme::UI, k.fg.neutral);
            signed(&WARNING, k.fg.warning, why)
        });
        col()
            .w_full()
            .gap(S1)
            .py(S2)
            .child(meta(NOT_USED, k))
            .children(why)
    });
    let own = brings.chain(servers).chain(hooks).chain(unused);
    let all = match plugin.whose {
        Whose::Mine => ruled(std::iter::once(head).chain(own), k),
        // What belongs to a plugin stands one step in from it.
        Whose::Plugin(_) => col().child(head).child(ruled(own, k).pl(S4)),
    };
    all.key(format!("plugin {name}"))
        .role("group")
        .label(name)
        .w_full()
}

/// What only an installed plugin can be asked: to be read again, and to go.
fn installed<S: 'static>(of: &Text, from: Option<&Text>, k: &Kit, port: Port<S, Page>) -> Vec<El> {
    let name = of.as_str();
    let again = from.map(|from| {
        let folder = from.as_str().to_owned();
        icon_button(k, &RELOAD, &format!("{name} 다시 읽기"))
            .help("다시 읽기")
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                let asked = (port.get_mut)(state).read(&folder);
                // The button is gone, and Enter shall not land anywhere else.
                panel::focus(None, tx);
                (port.ask)(state, Request::Look(asked), tx);
            })
            .build(k)
    });
    let of = of.clone();
    let gone = icon_button(k, &TRASH, &format!("{name} 지우기"))
        .help("지우기")
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            (port.ask)(state, Request::RemovePlugin(of.clone()), tx);
        })
        .build(k);
    again.into_iter().chain([gone]).collect()
}
