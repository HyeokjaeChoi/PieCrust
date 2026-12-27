//! What the user chooses, and the diagnosis. The app puts each on a card.

use std::rc::Rc;

use piecrust_client::{Check, Health, Settings, StatusPart, Theme};

use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    El, Kit, SegmentedControl, Steps, Switch, Tx, WARNING, button, col, commanded, copyable,
    failed, glyphs, keycaps, label, mark, meanwhile, paragraph, quiet, row, still, tag, unfolding,
    waits_for_another,
};
use crate::shared::{Change, Request};

/// What the card of the settings shows.
pub(crate) struct Shown<'a> {
    pub(crate) settings: &'a Settings,
    pub(crate) shortcuts: Vec<Shortcut>,
    /// The action that the next shortcut is for.
    pub(crate) takes_key: Option<&'static str>,
    /// Why the last change was not made, and the action whose shortcut that was about.
    pub(crate) problem: Option<(Option<&'static str>, &'a str)>,
}

pub(crate) struct Shortcut {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    /// The caps of its keys, none if it has no shortcut.
    pub(crate) caps: Vec<String>,
    /// The user chose it.
    pub(crate) chosen: bool,
}

type Ask<S> = fn(&mut S, Request, &mut Tx);

fn change<S: 'static>(ask: Ask<S>, change: Change) -> impl Fn(&mut S, &mut Tx) + 'static {
    move |state, tx| ask(state, Request::Change(change.clone()), tx)
}

/// The title at the left of its controls, level with the first line of them, which is `line`
/// high. Above them where the card has no room for both.
fn part(
    k: &Kit,
    wide: bool,
    (title, line): (&str, f32),
    content: impl IntoIterator<Item = El>,
) -> El {
    let title = label(title, theme::UI, k.fg.muted).role("heading").level(2);
    let rows = col().w_full().gap(S1).children(content);
    if !wide {
        return col().w_full().gap(S2).child(title).child(rows);
    }
    let title = row()
        .w(theme::SETTING_TITLE)
        .h(line)
        .center_y()
        .child(title);
    row()
        .w_full()
        .items_start()
        .child(title)
        .child(rows.grow(1.0).shrink().min_w(0.0))
}

pub(crate) fn view<S: 'static>(shown: &Shown<'_>, wide: bool, k: &Rc<Kit>, ask: Ask<S>) -> El {
    let settings = shown.settings;
    let theme = Theme::ALL.iter().position(|theme| *theme == settings.theme);
    let themes = SegmentedControl::new(&Theme::ALL.map(Theme::words), theme)
        .label("테마")
        .on_pick(move |state: &mut S, at, tx| {
            if let Some(theme) = Theme::ALL.get(at) {
                ask(state, Request::Change(Change::Theme(*theme)), tx);
            }
        })
        .build(&still(k));
    // The words at the left and the switch at the right edge, and all of the row presses it.
    let switch = |on: bool, words: &str, then: Change| {
        let name = label(words, theme::UI, k.fg.neutral).a11y_hidden();
        Switch::new(on)
            .key(words.to_owned())
            .label(words)
            .hide_label()
            .on_toggle_tx(change(ask, then))
            .build(k)
            .w_full()
            .h(theme::SETTING_ROW)
            .justify_end()
            .child(
                row()
                    .pin(Some(0.0), Some(0.0), None, Some(0.0))
                    .center_y()
                    .child(name),
            )
    };
    let notify = switch(
        settings.notify,
        "창이 앞에 없을 때 알림",
        Change::Notify(!settings.notify),
    );
    let vim = switch(settings.vim, "vim 방식", Change::Vim(!settings.vim));
    let modes = paragraph(
        "입력란에 일반 모드와 입력 모드가 생깁니다. Esc는 먼저 일반 모드로 가고, 일반 모드에서 \
         작업을 중단합니다.",
        theme::NOTE,
        k.fg.muted,
    );
    let told = paragraph(
        "승인과 질문을 기다릴 때, 작업이 끝나거나 실패했을 때 알립니다. 알림에는 대화와 명령이 \
         담기지 않습니다.",
        theme::NOTE,
        k.fg.muted,
    );
    let status = StatusPart::ALL.map(|part| {
        let shows = settings.status.contains(&part);
        switch(shows, part.words(), Change::Status(part, !shows))
    });
    let problem = |at: Option<&str>| {
        let words = shown.problem.filter(|(on, _)| *on == at);
        let words = words.map(|(_, words)| {
            paragraph(words, theme::NOTE, k.fg.critical)
                .role("alert")
                .pb(S2)
        });
        // What opens takes no room, not even a gap, while there is nothing in it.
        unfolding(words)
    };
    let shortcuts = shown.shortcuts.iter().map(|shortcut| {
        let takes = shown.takes_key == Some(shortcut.id);
        // What comes and goes in a row keeps who it is.
        let keys = if takes {
            label("새 키를 누르세요", theme::UI, k.fg.neutral)
        } else if shortcut.caps.is_empty() {
            label("없음", theme::UI, k.fg.muted)
        } else {
            let caps: Vec<&str> = shortcut.caps.iter().map(String::as_str).collect();
            keycaps(&caps, k)
        };
        // Without a ground: there are as many as rows.
        let act = |key: &str, words: &str, then| {
            let name = format!("{} {words}", shortcut.name);
            quiet(k, k.bg.floating, name, words.to_owned())
                .on_press(change(ask, then))
                .key(key.to_owned())
        };
        let change = if takes {
            act("change", "그만두기", Change::Capture(None))
        } else {
            act("change", "바꾸기", Change::Capture(Some(shortcut.id)))
        };
        let reset = shortcut
            .chosen
            .then(|| act("reset", "원래대로", Change::Key(shortcut.id, None)));
        // The words of the last one end where the switches do.
        let (change, reset) = match reset {
            Some(reset) => (change, Some(reset.mr(-S2))),
            None => (change.mr(-S2), None),
        };
        // The next key is typed into it, so it changes at once.
        let line = row()
            .key(shortcut.id)
            .instant_changes()
            .w_full()
            .h(theme::SETTING_ROW)
            .gap(S2)
            .center_y()
            .child(
                label(shortcut.name, theme::UI, k.fg.neutral)
                    .grow(1.0)
                    .key("name"),
            )
            .child(keys.key("keys"))
            .child(change)
            .children(reset);
        // Why its key was refused is said right below.
        col()
            .key(format!("setting {}", shortcut.id))
            .w_full()
            .child(line)
            .child(problem(Some(shortcut.id)))
    });
    // What is not about one shortcut is said above them.
    let shortcuts = col()
        .w_full()
        .child(problem(None))
        .child(col().w_full().gap(S1).children(shortcuts));
    let diagnose = button("진단 열기", k)
        .on_press(move |state: &mut S, tx: &mut Tx| ask(state, Request::Diagnose, tx))
        .build(k);
    col()
        .w_full()
        .gap(theme::SECTION)
        .child(part(k, wide, ("화면", theme::SEGMENTED), [themes]))
        .child(part(k, wide, ("입력", theme::SETTING_ROW), [vim, modes]))
        .child(part(k, wide, ("알림", theme::SETTING_ROW), [notify, told]))
        .child(part(k, wide, ("상태 줄", theme::SETTING_ROW), status))
        .child(part(k, wide, ("단축키", theme::SETTING_ROW), [shortcuts]))
        .child(part(
            k,
            wide,
            ("진단", theme::BUTTON),
            [row().w_full().child(diagnose).child(row().grow(1.0))],
        ))
}

/// Whether what to do is only a command, such as `chmod 700 'a folder'`, and no sentence, which
/// is Korean. A folder in quotes may have any name.
fn command(fix: &str) -> bool {
    let unquoted = fix.split('\'').next().unwrap_or_default();
    !unquoted.chars().any(|c| ('가'..='힣').contains(&c))
}

/// Nothing while the answer is on its way.
pub(crate) fn diagnosis<S: 'static>(
    checks: Option<&[Check]>,
    steps: &Steps,
    of: fn(&mut S) -> &mut Steps,
    k: &Rc<Kit>,
) -> El {
    let Some(checks) = checks else {
        let waits = "확인하는 중입니다. 몇 초 걸립니다.";
        let waits = paragraph(waits, theme::NOTE, k.fg.muted).role("status");
        return meanwhile(waits.key("waits"));
    };
    let found = checks.iter().map(|check| {
        let (sign, color) = match check.health {
            Health::Ok => (mark(&glyphs::CHECK, k.fg.muted), k.fg.muted),
            Health::Warn => (mark(&WARNING, k.fg.warning), k.fg.warning),
            Health::Fail => (failed(k), k.fg.critical),
        };
        let head = row()
            .w_full()
            .gap(S2)
            .center_y()
            .child(sign)
            .child(paragraph(check.name.as_str(), theme::UI_STRONG, k.fg.neutral).grow(1.0))
            .child(tag(check.health.words(), theme::SMALL, color));
        let fix = check.fix.as_ref().map(|fix| {
            let words = fix.as_str();
            if let Some(key) = commanded(k, words, steps, of) {
                return key;
            }
            if command(words) {
                return copyable(k, words, steps, of);
            }
            // The command may end the sentence, after a colon.
            match words.split_once(": ").filter(|(_, last)| command(last)) {
                Some((sentence, last)) => col()
                    .w_full()
                    .gap(S2)
                    .child(paragraph(format!("{sentence}:"), theme::NOTE, k.fg.neutral))
                    .child(copyable(k, last, steps, of)),
                None => paragraph(words, theme::NOTE, k.fg.neutral),
            }
        });
        // The sentence of the remedy may say it, and once is enough.
        let said = check.said.as_str();
        let remedy = check
            .fix
            .as_ref()
            .and_then(|fix| fix.as_str().lines().next());
        let said = (!remedy.is_some_and(|line| line.contains(said)))
            .then(|| paragraph(said, theme::NOTE, k.fg.muted));
        col()
            .w_full()
            .gap(S1)
            .child(head)
            .children(said)
            .children(fix)
    });
    let page = col().w_full().gap(S4).children(found);
    waits_for_another(page).key("found")
}

/// Stands below the checks, in the foot of their card.
pub(crate) fn diagnose_again<S: 'static>(k: &Kit, ask: Ask<S>) -> El {
    button("다시 확인", k)
        .on_press(move |state: &mut S, tx: &mut Tx| ask(state, Request::Diagnose, tx))
        .build(k)
        .autofocus()
}
