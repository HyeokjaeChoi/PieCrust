//! What the model was told beside the conversation: `PieCrust`'s own text and the instruction
//! files.

use piecrust_client::Ask;
use piecrust_client::instructions::{Change, Instruction, Instructions, Skill};
use piecrust_core::{Sourced, Text, quoted};

use crate::shared::Request;
use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    El, Kit, ScrollSpec, Tx, boxed, button, col, meanwhile, paragraph, row, tag,
};
use crate::shared::panel::{Top, panel};

pub(crate) const NAME: &str = "지침과 기억";
/// Not the key of the panel around it, so that paging finds the part that scrolls.
pub(crate) const BODY: &str = "instructions body";

/// `None` until the first answer.
#[derive(Default)]
pub(crate) struct Page(pub(crate) Option<Result<Box<Instructions>, Text>>);

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus(BODY, tx.focus_visible());
}

/// The panel has `tabs` below its bar. With `other`, that stands in the body in place of the
/// instructions, and says where it comes from itself.
pub(crate) fn view<S: 'static>(
    page: &Page,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
    covers: Option<f32>,
    tabs: El,
    other: Option<Vec<El>>,
    laid: fn(&mut S, [f32; 4]),
) -> El {
    let known = matches!(page.0, Some(Ok(_))) && other.is_none();
    let top = Top {
        name: NAME,
        summary: None,
        // Below the tabs, so that they stay where they are when one is picked.
        source: None,
        covers,
    };
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let name = if other.is_some() {
        "기억의 내용"
    } else {
        "지침의 내용"
    };
    let content = other.unwrap_or_else(|| match &page.0 {
        None => vec![meanwhile(note("지침을 읽는 중입니다"))],
        Some(Err(why)) => vec![note(why.as_str())],
        Some(Ok(shown)) => sections(shown, k, ask),
    });
    let body = col()
        .key(BODY)
        .role("group")
        .label(name)
        .focusable(true)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(S4)
        .py(S4)
        .gap(theme::SECTION)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .on_layout(laid)
        .children(content);
    let from = known.then(|| {
        let words = Instructions::SOURCE.words();
        let words = paragraph(words, theme::NOTE, k.fg.muted);
        col().w_full().px(S4).child(words)
    });
    panel(top, k, ask, None)
        .child(tabs)
        .children(from)
        .child(body)
}

fn sections<S: 'static>(
    shown: &Instructions,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
) -> Vec<El> {
    let small = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let mut sections = vec![small(
        "세션을 시작할 때 읽은 것입니다. 에이전트가 받은 그대로 보입니다.\n상위 폴더와 하위 \
         폴더의 지침 파일은 주지 않습니다.",
    )];
    if shown.files.is_empty() && shown.left_out.is_empty() {
        sections.push(paragraph("지침 파일이 없습니다", theme::NOTE, k.fg.neutral));
    }
    let files = shown.files.iter().enumerate();
    sections.extend(files.map(|(at, file)| instruction(at, file, k)));
    let why = shown.left_out.iter();
    sections.extend(why.map(|why| paragraph(why.as_str(), theme::NOTE, k.fg.critical)));
    if !shown.skills.is_empty() {
        sections.push(small(Skill::ABOUT));
    }
    sections.extend(shown.skills.iter().map(|skill| self::skill(skill, k, ask)));
    let title = "PieCrust가 덧붙인 설명";
    sections.push(section("own".into(), title.into(), k).child(paragraph(
        shown.own.as_str(),
        theme::NOTE,
        k.fg.neutral,
    )));
    sections
}

fn skill<S: 'static>(skill: &Skill, k: &Kit, ask: fn(&mut S, Request, &mut Tx)) -> El {
    let muted = |words: String| paragraph(words, theme::NOTE, k.fg.muted);
    let key = format!("skill {:?} {}", skill.origin, skill.name.as_str());
    let mut body = section(key, skill.title(), k).child(muted(skill.state().to_owned()));
    body = body.children(held(&skill.text, k));
    for part in &skill.others {
        let title = paragraph(part.title(), theme::SMALL_STRONG, k.fg.neutral)
            .role("heading")
            .level(3);
        let text = part.text.as_ref().and_then(|text| held(text, k));
        body = body.child(title).children(text);
    }
    if let Some((words, on)) = skill.offer() {
        let name = skill.name.clone();
        let label = format!("{} {words}", quoted(skill.name.as_str()));
        let press = button(words, k)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                ask(state, Request::Look(Ask::Skill(name.clone(), on)), tx);
            })
            .build(k)
            .label(label);
        let unseen = skill.unseen();
        let unseen = unseen.map(|words| paragraph(words, theme::NOTE, k.fg.warning));
        body = body.children(unseen).child(row().child(press));
    }
    body
}

/// What a file of a skill holds. A stranger chose the words, so they stand apart from ours.
fn held(text: &Text, k: &Kit) -> Option<El> {
    let text = text.as_str();
    (!text.is_empty()).then(|| {
        let text = text.strip_suffix('\n').unwrap_or(text);
        let words = paragraph(text, theme::CODE, k.fg.neutral);
        boxed(k, col().child(words))
    })
}

fn section(key: String, title: String, k: &Kit) -> El {
    col()
        .key(key)
        .role("group")
        .label(title.clone())
        .w_full()
        .gap(S2)
        .child(
            paragraph(title, theme::UI_STRONG, k.fg.neutral)
                .role("heading")
                .level(2),
        )
}

fn instruction(at: usize, file: &Instruction, k: &Kit) -> El {
    let badge = file.badge().map(|badge| format!(" · {badge}"));
    let title = format!("{}{}", file.title(), badge.unwrap_or_default());
    let cut = file.cut.as_ref();
    let cut = cut.map(|cut| paragraph(cut.as_str(), theme::NOTE, k.fg.muted));
    let mut body = section(format!("file {at}"), title, k).children(cut);
    if let Change::Changed(changed) = &file.change {
        let line = |line: &str| {
            let color = match line.get(..2) {
                Some("+ ") => k.fg.positive,
                Some("- ") => k.fg.critical,
                _ => k.fg.muted,
            };
            paragraph(line, theme::CODE, color)
        };
        // The lines of a difference stay together.
        let lines = col()
            .w_full()
            .gap(S1)
            .children(changed.as_str().lines().map(line));
        body = body
            .child(tag("지난 세션과 다른 줄", theme::SMALL_STRONG, k.fg.muted))
            .child(lines)
            .child(tag("지금의 내용", theme::SMALL_STRONG, k.fg.muted));
    }
    let text = file.text.as_str().trim_end();
    body.children((!text.is_empty()).then(|| paragraph(text, theme::NOTE, k.fg.neutral)))
}
