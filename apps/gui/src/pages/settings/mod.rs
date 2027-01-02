//! What the user chooses, and the diagnosis. The app puts each on a card.

use std::rc::Rc;

use piecrust_client::{Check, Health, Settings, StatusPart, Theme};

use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    El, Kit, SegmentedControl, Steps, Tx, WARNING, col, commanded, copyable, el, failed, glyphs,
    inline, keycaps, label, mark, meanwhile, paragraph, row, secondary, still, switch_item, tabs,
    unfolding, waits_for_another,
};
use crate::shared::panel::{acts, meta, named, ruled, section};
use crate::shared::{Change, Request};

/// What the card of the settings shows.
pub(crate) struct Shown<'a> {
    pub(crate) settings: &'a Settings,
    pub(crate) shortcuts: Vec<Shortcut>,
    /// The action that the next shortcut is for.
    pub(crate) takes_key: Option<&'static str>,
    /// The page of the shortcuts.
    pub(crate) keys: bool,
    /// Why the last change was not made, and the action whose shortcut that was about.
    pub(crate) problem: Option<(Option<&'static str>, &'a str)>,
}

pub(crate) struct Shortcut {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    /// It opens a panel.
    pub(crate) panel: bool,
    /// The caps of its keys, none if it has no shortcut.
    pub(crate) caps: Vec<String>,
    /// The user chose it.
    pub(crate) chosen: bool,
}

type Ask<S> = fn(&mut S, Request, &mut Tx);

fn change<S: 'static>(ask: Ask<S>, change: Change) -> impl Fn(&mut S, &mut Tx) + 'static {
    move |state, tx| ask(state, Request::Change(change.clone()), tx)
}

const PAGES: [&str; 2] = ["일반", "단축키"];

/// The names of the pages, above what scrolls.
pub(crate) fn pages<S: 'static>(keys: bool, k: &Kit, ask: Ask<S>) -> El {
    let pick = move |state: &mut S, at: usize, tx: &mut Tx| {
        ask(state, Request::Change(Change::Shortcuts(at == 1)), tx);
    };
    tabs(k, "settings pages", "설정", &PAGES, usize::from(keys), pick)
}

/// The chosen page.
pub(crate) fn view<S: 'static>(shown: &Shown<'_>, k: &Rc<Kit>, ask: Ask<S>) -> El {
    let parts = match shown.keys {
        true => shortcuts(shown, k, ask),
        false => general(shown, k, ask),
    };
    // What is not about one shortcut is said above all.
    let problem = problem(shown, None, k);
    let parts = col().w_full().gap(theme::SECTION).children(parts);
    col().w_full().child(problem).child(parts)
}

/// Why the last change was not made. What opens takes no room, not even a gap, while there is
/// nothing in it.
fn problem(shown: &Shown<'_>, at: Option<&str>, k: &Kit) -> El {
    let words = shown.problem.filter(|(on, _)| *on == at);
    unfolding(words.map(|(_, words)| {
        paragraph(words, theme::ABOUT, k.fg.critical)
            .role("alert")
            .pb(S2)
    }))
}

fn general<S: 'static>(shown: &Shown<'_>, k: &Rc<Kit>, ask: Ask<S>) -> Vec<El> {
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
    let notify = switch_item(
        k,
        settings.notify,
        "notify",
        "창이 앞에 없을 때 알림",
        Some("승인과 질문, 끝난 작업을 알립니다. 대화와 명령은 담기지 않습니다."),
        change(ask, Change::Notify(!settings.notify)),
    );
    let vim = switch_item(
        k,
        settings.vim,
        "vim",
        "vim 방식",
        Some("Esc는 먼저 일반 모드로 가고, 일반 모드에서 작업을 중단합니다."),
        change(ask, Change::Vim(!settings.vim)),
    );
    let status = StatusPart::ALL.map(|part| {
        let shows = settings.status.contains(&part);
        let then = Change::Status(part, !shows);
        switch_item(
            k,
            shows,
            part.words(),
            part.words(),
            None,
            change(ask, then),
        )
    });
    let diagnose = secondary("진단 열기", k)
        .on_press(move |state: &mut S, tx: &mut Tx| ask(state, Request::Diagnose, tx))
        .build(k);
    let diagnose = row()
        .w_full()
        .gap(S3)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(named("진단", k))
                .child(meta("에이전트가 도는 데 필요한 것이 다 있는지 봅니다.", k)),
        )
        .child(diagnose);
    vec![
        section("화면", None, k).child(row().pt(S1).child(themes)),
        section("입력과 알림", None, k).child(ruled([vim, notify], k)),
        section("상태 줄에 보일 것", None, k).child(ruled(status, k)),
        section("문제가 있을 때", None, k).child(diagnose),
    ]
}

fn shortcuts<S: 'static>(shown: &Shown<'_>, k: &Rc<Kit>, ask: Ask<S>) -> Vec<El> {
    let (panels, rest): (Vec<_>, Vec<_>) = shown.shortcuts.iter().partition(|one| one.panel);
    let list = |shortcuts: Vec<&Shortcut>| {
        let lines = shortcuts.into_iter();
        ruled(lines.map(|one| shortcut(shown, one, k, ask)), k)
    };
    vec![
        section("대화와 창", None, k).child(list(rest)),
        section("패널", None, k).child(list(panels)),
    ]
}

/// An action and its keys. What changes them shows with the pointer on the row or the keyboard in
/// it.
fn shortcut<S: 'static>(shown: &Shown<'_>, shortcut: &Shortcut, k: &Kit, ask: Ask<S>) -> El {
    let takes = shown.takes_key == Some(shortcut.id);
    // What comes and goes in a row keeps who it is.
    let keys = if takes {
        label("새 키를 누르세요", theme::UI, k.fg.neutral)
    } else if shortcut.caps.is_empty() {
        label("없음", theme::UI, k.fg.subtle)
    } else {
        let caps: Vec<&str> = shortcut.caps.iter().map(String::as_str).collect();
        keycaps(&caps, k)
    };
    // Without a ground: there are as many as rows.
    let act = |key: &str, words: &str, then| {
        let name = format!("{} {words}", shortcut.name);
        inline(k, k.bg.floating, name, words.to_owned())
            .on_press(change(ask, then))
            .key(key.to_owned())
    };
    let change = if takes {
        act("change", "그만두기", Change::Capture(None))
    } else {
        acts(act("change", "바꾸기", Change::Capture(Some(shortcut.id))))
    };
    let reset = shortcut
        .chosen
        .then(|| acts(act("reset", "원래대로", Change::Key(shortcut.id, None))));
    // The next key is typed into it, so it changes at once.
    let line = row()
        .key(shortcut.id)
        .instant_changes()
        .hover_group()
        .w_full()
        .h(theme::SETTING_ROW)
        .gap(S2)
        .center_y()
        .child(
            label(shortcut.name, theme::UI, k.fg.neutral)
                .grow(1.0)
                .key("name"),
        )
        .children(reset)
        .child(change)
        .child(keys.key("keys"));
    // Why its key was refused is said right below.
    col()
        .key(format!("setting {}", shortcut.id))
        .w_full()
        .child(line)
        .child(problem(shown, Some(shortcut.id), k))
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
    ask: Ask<S>,
    k: &Rc<Kit>,
) -> El {
    let Some(checks) = checks else {
        let waits = "확인하는 중입니다. 몇 초 걸립니다.";
        let waits = paragraph(waits, theme::NOTE, k.fg.muted).role("status");
        return meanwhile(waits.key("waits"));
    };
    let found = checks.iter().map(|check| {
        let sign = match check.health {
            Health::Ok => mark(&glyphs::CHECK, k.fg.muted),
            Health::Warn => mark(&WARNING, k.fg.warning),
            Health::Fail => failed(k),
        };
        // Its word is for who cannot see the sign, and for who asks.
        let state = check.health.words();
        let sign = el().role("img").label(state).help(state).child(sign);
        let name = paragraph(check.name.as_str(), theme::UI_STRONG, k.fg.neutral);
        let fix = check.fix.as_ref().map(|fix| {
            let words = fix.as_str();
            if let Some(key) = commanded(k, words, steps, of, |maker| {
                secondary("API key 넣기", k)
                    .on_press(move |state: &mut S, tx: &mut Tx| ask(state, Request::Key(maker), tx))
                    .build(k)
            }) {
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
        // All of it stands below its name, clear of the signs.
        let words = col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(S1)
            .child(name)
            .children(said)
            .children(fix);
        let sign = sign.mt((theme::UI_STRONG.line_height - theme::ICON) / 2.0);
        row()
            .w_full()
            .gap(S2)
            .items_start()
            .child(sign)
            .child(words)
    });
    let page = col().w_full().gap(S4).children(found);
    waits_for_another(page).key("found")
}

/// Stands below the checks, in the foot of their card.
pub(crate) fn diagnose_again<S: 'static>(k: &Kit, ask: Ask<S>) -> El {
    secondary("다시 확인", k)
        .on_press(move |state: &mut S, tx: &mut Tx| ask(state, Request::Diagnose, tx))
        .build(k)
        .autofocus()
}
