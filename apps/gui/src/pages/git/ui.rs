use std::rc::Rc;

use piecrust_client::git::{self, Commit, Git, Kept, Place, Push, Pushed, Wrote};
use piecrust_core::{Source, Sourced};

use super::model::{Page, Part};
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    COMMIT, El, GrowthSpec, Icon, Kit, PULL_REQUEST, ScrollSpec, Tx, boxed, col, copy_button, el,
    icon_button, meanwhile, paragraph, row, tag,
};
use crate::shared::panel::{Top, panel};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "브랜치";
const BODY: &str = "git body";

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus(BODY, tx.by_keys());
}

pub(crate) fn view<S: 'static>(
    page: &Page,
    k: &Rc<Kit>,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    let top = Top {
        name: NAME,
        summary: None,
        // Its first lines say it.
        source: None,
        covers,
    };
    // Without a repository there is nothing to ask for.
    let works = page.git().is_some();
    let asks = [
        (&COMMIT, "커밋 요청", git::ASK_FOR_A_COMMIT),
        (&PULL_REQUEST, "PR에 쓸 글 요청", git::ASK_FOR_A_PR),
    ];
    let asks = asks.into_iter().filter(|_| works);
    let asks = asks.map(|(sign, name, prompt)| writes(k, port, sign, name, prompt));
    let page_of_panel = panel(top, k, port.ask, asks);
    let note = |words: &str| {
        let words = paragraph(words, theme::NOTE, k.fg.muted);
        col().w_full().px(S4).py(S2).child(words)
    };
    let body = match &page.found {
        None => meanwhile(note("저장소를 읽는 중입니다")),
        Some(Err(why)) => note(why.as_str()),
        Some(Ok(_)) => parts(page, k, port),
    };
    let body = col()
        .key(BODY)
        .role("group")
        .label("저장소의 상태")
        .focusable(true)
        .no_focus_ring()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        // The ring is above the first line.
        .pt(S2)
        .pb(S4)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .child(body);
    // Around the body itself, its scroll and edge fade would cut the ring.
    let framed = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        // As round as the sheet that clips it.
        .radius(k.radius.lg)
        .focus_ring_for(BODY, theme::RING, -theme::RING, k.fg.accent)
        .child(body);
    page_of_panel.child(framed)
}

/// A button that only writes into the input.
fn writes<S: 'static>(
    k: &Kit,
    port: Port<S, Page>,
    sign: &'static Icon,
    name: &str,
    prompt: &'static str,
) -> El {
    icon_button(k, sign, name)
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| (port.ask)(state, Request::Write(prompt), tx))
        .build(k)
}

fn parts<S: 'static>(page: &Page, k: &Rc<Kit>, port: Port<S, Page>) -> El {
    let k = k.clone();
    col()
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows::<S>(
            page.parts.len(),
            theme::MESSAGE_GUESS,
            move |state, at| format!("{:?}", (port.get)(state).parts.get(at)).into(),
            move |state, at| {
                let page = (port.get)(state);
                let part = page.git().zip(page.parts.get(at));
                let part = part.and_then(|(git, part)| self::part(git, *part, page, &k, port));
                part.map_or_else(el, |part| col().w_full().px(S4).child(part))
            },
        )
        // A copy button says something else for a while.
        .virtual_rows_version((page.version, page.copied.what().map(str::to_owned)))
}

fn part<S: 'static>(
    git: &Git,
    part: Part,
    page: &Page,
    k: &Kit,
    port: Port<S, Page>,
) -> Option<El> {
    let now = page.now;
    let muted = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    // Each part ends with `S2`, so that two things are twice that apart.
    let apart = |content: El| col().w_full().py(S2).child(content);
    let title = |words: &str, note: Option<&str>, alone: bool| {
        let title = tag(words, theme::UI_STRONG, k.fg.neutral);
        col()
            .w_full()
            .gap(S1)
            .pt(theme::SECTION - S2)
            // What is below it brings its own space.
            .pb(if alone { S2 } else { 0.0 })
            .child(title.role("heading").level(2))
            .children(note.map(muted))
    };
    Some(match part {
        Part::Standing => {
            let mut lines = git.standing().into_iter();
            let first = lines.next().unwrap_or_default();
            let source = |of: Source| tag(of.label(), theme::SMALL, k.fg.subtle);
            // What the line before some of them means, too.
            let sources = row()
                .w_full()
                .flex_wrap()
                .gap(S3)
                .mt(S1)
                .child(source(Git::SOURCE))
                .child(quoted(k, source(Wrote::SOURCE)));
            col()
                .w_full()
                .gap(S1)
                .pb(S2)
                .child(paragraph(first, theme::BODY_STRONG, k.fg.neutral))
                .children(lines.map(|line| muted(&line)))
                .child(sources)
        }
        Part::Stuck => {
            let why = git.stuck.as_ref()?.as_str();
            let words = format!("새 commit을 아직 저장소로 옮기지 못했습니다: {why}");
            apart(paragraph(words, theme::NOTE, k.fg.warning))
        }
        Part::Commits => {
            let none = git.commits.is_empty();
            let words = none.then_some("이 세션이 만든 commit이 없습니다");
            title("이 세션의 commit", words, none)
        }
        Part::Commit(at) => commit(git.commits.get(at)?, now, k),
        Part::Cut => apart(muted(git.cut.as_ref()?.as_str())),
        Part::Pushes => {
            let none = git.pushes.is_empty();
            let words = none.then_some("승인한 push가 없습니다");
            title("이 세션의 push", words, none)
        }
        Part::Push(at) => apart(push(git.pushes.get(at)?, k)),
        Part::KeptOnes => title("따로 보관한 commit", Some(git::KEPT), false),
        Part::Kept(at) => kept(git.kept.get(at)?, page, k, port),
        Part::Rest => apart(muted(&git.rest()?)),
    })
}

/// What a commit says of itself stands behind a line: whoever made it chose the words, and they
/// may read like ours.
fn quoted(k: &Kit, content: El) -> El {
    col()
        .gap(theme::HAIR)
        .pl(S2)
        .border_sides([0.0, 0.0, 0.0, theme::QUOTE], k.stroke.contrast)
        .child(content)
}

fn wrote(wrote: &Wrote, now: u64, k: &Kit) -> El {
    let subject = paragraph(wrote.subject.as_str(), theme::BODY, k.fg.neutral);
    let rest = format!("{} · {}", wrote.age(now), wrote.changed());
    quoted(k, subject)
        .w_full()
        .child(paragraph(rest, theme::NOTE, k.fg.muted))
}

fn commit(commit: &Commit, now: u64, k: &Kit) -> El {
    let color = match commit.place {
        Place::Branch | Place::Session => k.fg.muted,
        Place::Kept(_) | Place::Loose => k.fg.warning,
    };
    let because = match &commit.place {
        Place::Kept(Some(because)) => Some(format!("보관한 까닭: {}", because.as_str())),
        _ => None,
    };
    col()
        .w_full()
        .py(S2)
        .gap(S1)
        .child(wrote(&commit.wrote, now, k))
        .child(paragraph(commit.to_string(), theme::NOTE, color))
        .children(because.map(|because| paragraph(because, theme::NOTE, k.fg.muted)))
}

fn push(push: &Push, k: &Kit) -> El {
    let color = match push.ended {
        Pushed::Running | Pushed::Done | Pushed::NotSent => k.fg.neutral,
        Pushed::Refused | Pushed::Unknown => k.fg.warning,
    };
    paragraph(push.to_string(), theme::NOTE, color)
}

fn kept<S: 'static>(kept: &Kept, page: &Page, k: &Kit, port: Port<S, Page>) -> El {
    let command = |command: String, name: &str| {
        let words = paragraph(command.clone(), theme::CODE, k.fg.neutral);
        let copy = copy_button(k, name, page.copied.what() == Some(&command))
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                (port.get_mut)(state).copied.copy(command.clone(), tx);
            });
        // The button is below: beside the words it left too little room for the SHA at their end.
        col()
            .w_full()
            .child(words)
            .child(row().w_full().child(el().grow(1.0)).child(copy.build(k)))
    };
    let commands = col()
        .w_full()
        .gap(S2)
        .child(command(kept.look(), "살펴보는 명령 복사"))
        .child(command(kept.take(), "가져오는 명령 복사"));
    let warning = kept.warning.as_ref().map(|warning| warning.as_str());
    col()
        .w_full()
        .py(S2)
        .gap(S1)
        .child(wrote(&kept.wrote, page.now, k))
        .child(paragraph(kept.to_string(), theme::NOTE, k.fg.muted))
        .children(warning.map(|warning| paragraph(warning, theme::NOTE, k.fg.warning)))
        .child(boxed(k, commands).pr(S1))
}
