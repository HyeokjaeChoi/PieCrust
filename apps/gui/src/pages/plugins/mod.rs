//! The user's own hooks and the plugins: what runs when, how it went, and what a folder would
//! bring. They are the third tab of the panel of the instructions.
//!
//! What there is comes from outside. How often a hook ran comes from inside, and stands apart
//! below the words that say so.

mod install;

use piecrust_client::plugins::{
    Manage, NO_GUARD, NO_HOOKS, NOT_USED, OF_THE_FOLDER, Plugin, Plugins, Runs, Whose,
};
use piecrust_client::{Ask, Found};
use piecrust_core::{Session, Sourced, Text};

use install::Reading;

use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    El, Kit, RELOAD, TRASH, Tx, boxed, col, icon_button, meanwhile, paragraph, quiet, row,
    secondary, tag,
};
use crate::shared::panel::{self, source_mark};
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
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let mut content = vec![paragraph(NO_GUARD, theme::NOTE, k.fg.warning)];
    let shown = match found {
        None => {
            content.push(meanwhile(note("훅을 읽는 중입니다")));
            return content;
        }
        Some(Err(why)) => {
            // How things stand after it is not known before they are read again.
            let again = secondary("다시 읽기", k).on_press(move |state: &mut S, tx: &mut Tx| {
                ask(state, Request::Look(Ask::Plugins(Manage::List)), tx);
            });
            content.push(note(why.as_str()));
            content.push(row().child(again.build(k)));
            return content;
        }
        Some(Ok(shown)) => shown,
    };
    let file = format!("파일 {}", shown.file.as_str());
    content.push(paragraph(file, theme::SMALL, k.fg.muted));
    let pick = secondary("폴더에서 설치", k).on_press(move |state: &mut S, tx: &mut Tx| {
        ask(state, Request::PickPlugin, tx);
    });
    content.push(row().child(pick.build(k)));
    if !shown.each.iter().any(|it| it.whose == Whose::Mine) {
        content.push(paragraph(NO_HOOKS, theme::NOTE, k.fg.neutral));
    }
    let runs = Runs::read(session).unwrap_or_else(|why| {
        content.push(paragraph(why, theme::NOTE, k.fg.warning));
        Runs::default()
    });
    // All of it comes from one place, which the first heading says.
    let mut mark = Some(source_mark(Plugins::SOURCE, k));
    let each = shown.each.iter();
    content.extend(each.map(|plugin| self::plugin(plugin, &runs, mark.take(), k, port)));
    if !shown.of_the_folder.is_empty() {
        let paths = shown.of_the_folder.iter();
        let paths = paths.map(|path| paragraph(path.as_str(), theme::CODE, k.fg.muted));
        let why = paragraph(OF_THE_FOLDER, theme::NOTE, k.fg.neutral);
        content.push(col().w_full().gap(S1).child(why).children(paths));
    }
    content
}

fn plugin<S: 'static>(
    plugin: &Plugin,
    runs: &Runs,
    mark: Option<El>,
    k: &Kit,
    port: Port<S, Page>,
) -> El {
    let ask = port.ask;
    let name = plugin.whose.name();
    let head = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(
            tag(name, theme::UI_STRONG, k.fg.neutral)
                .role("heading")
                .level(2),
        )
        .child(row().grow(1.0))
        .children(mark);
    let press = plugin.offer().map(|(does, turns_on)| {
        let whose = plugin.whose.clone();
        let button = if turns_on { secondary } else { quiet };
        button(does, k)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                let turn = Manage::Turn(whose.clone(), turns_on);
                ask(state, Request::Look(Ask::Plugins(turn)), tx);
            })
            .build(k)
            .label(format!("{name} {does}"))
    });
    let installed = match &plugin.whose {
        Whose::Mine => Vec::new(),
        Whose::Plugin(of) => installed(of, plugin.from.as_ref(), k, port),
    };
    let turn = row()
        .w_full()
        .gap(S1)
        .center_y()
        .child(paragraph(plugin.standing(), theme::NOTE, k.fg.muted).grow(1.0))
        .children(installed)
        .children(press);
    let facts = plugin.facts().into_iter();
    let facts = facts.map(|fact| paragraph(fact, theme::NOTE, k.fg.muted));
    let hooks = plugin.hooks.iter().enumerate().map(|(place, hook)| {
        let ran = hook.number.and_then(|number| runs.0.get(&number));
        let ran = ran.map(|run| {
            row()
                .w_full()
                .gap(S2)
                .items_start()
                .child(source_mark(Runs::SOURCE, k))
                .child(paragraph(run.standing(), theme::SMALL, k.fg.muted))
        });
        let command = paragraph(hook.command.as_str(), theme::CODE, k.fg.neutral);
        col()
            .key(format!("hook {place}"))
            .w_full()
            .gap(S1)
            .child(paragraph(hook.title(), theme::NOTE, k.fg.neutral))
            .child(boxed(k, command))
            .children(ran)
    });
    let unused = (!plugin.unused.is_empty()).then(|| {
        let why = plugin.unused.iter();
        let why = why.map(|why| paragraph(why.as_str(), theme::NOTE, k.fg.critical));
        let title = tag(NOT_USED, theme::SMALL_STRONG, k.fg.muted);
        col().w_full().gap(S1).child(title).children(why)
    });
    col()
        .key(format!("plugin {name}"))
        .role("group")
        .label(name)
        .w_full()
        // A hook is a thing of several lines.
        .gap(S4)
        .child(
            col()
                .w_full()
                .gap(S2)
                .child(head)
                .child(turn)
                .children(facts),
        )
        .children(hooks)
        .children(unused)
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
