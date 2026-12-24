//! What the model was told beside the conversation: `PieCrust`'s own text and the instruction
//! files.

use piecrust_client::Ask;
use piecrust_client::instructions::{Change, Instruction, Instructions, Skill};
use piecrust_core::{Sourced, Text};

use crate::shared::Request;
use crate::shared::kit::theme::{self, S1, S4, S5};
use crate::shared::kit::{El, Kit, ScrollSpec, Tx, button, col, paragraph, row, tag};
use crate::shared::panel::{Top, panel};

pub(crate) const NAME: &str = "지침과 기억";
/// Above the skills.
const SKILLS: &str = "스킬. 이 폴더의 것은 내용을 읽고 켜야 에이전트에게 갑니다. 켜고 끈 것은 다음 \
세션부터 따릅니다.";
const BODY: &str = "instructions";

/// `None` until the first answer.
#[derive(Default)]
pub(crate) struct Page(pub(crate) Option<Result<Box<Instructions>, Text>>);

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus(BODY, true);
}

pub(crate) fn view<S: 'static>(
    page: &Page,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
    covers: Option<f32>,
) -> El {
    let known = matches!(page.0, Some(Ok(_)));
    let top = Top {
        name: NAME,
        summary: String::new(),
        source: known.then_some(Instructions::SOURCE),
        covers,
    };
    let note = |words: &str| paragraph(words, theme::UI, k.c.text_muted);
    let content = match &page.0 {
        None => vec![note("지침을 읽는 중입니다")],
        Some(Err(why)) => vec![note(why.as_str())],
        Some(Ok(shown)) => sections(shown, k, ask),
    };
    let body = col()
        .key(BODY)
        .role("group")
        .label("지침의 내용")
        .focusable(true)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(S4)
        .py(S4)
        .gap(S5)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .children(content);
    panel(top, k, ask, None).child(body)
}

fn sections<S: 'static>(
    shown: &Instructions,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
) -> Vec<El> {
    let small = |words: &str| paragraph(words, theme::SMALL, k.c.text_muted);
    let mut sections = vec![small(
        "세션을 시작할 때 읽은 것입니다. 에이전트가 받은 그대로 보입니다.\n상위 폴더와 하위 \
         폴더의 지침 파일은 주지 않습니다.",
    )];
    if shown.files.is_empty() && shown.left_out.is_empty() {
        sections.push(paragraph("지침 파일이 없습니다", theme::UI, k.c.text_base));
    }
    let files = shown.files.iter().enumerate();
    sections.extend(files.map(|(at, file)| instruction(at, file, k)));
    let why = shown.left_out.iter();
    sections.extend(why.map(|why| paragraph(why.as_str(), theme::UI, k.c.danger.fg)));
    if !shown.skills.is_empty() {
        sections.push(small(SKILLS));
    }
    sections.extend(shown.skills.iter().map(|skill| self::skill(skill, k, ask)));
    let title = "PieCrust가 덧붙인 설명";
    sections.push(section("own".into(), title.into(), k).child(paragraph(
        shown.own.as_str(),
        theme::UI,
        k.c.text_base,
    )));
    sections
}

fn skill<S: 'static>(skill: &Skill, k: &Kit, ask: fn(&mut S, Request, &mut Tx)) -> El {
    let muted = |words: String| paragraph(words, theme::SMALL, k.c.text_muted);
    let key = format!("skill {:?} {}", skill.origin, skill.name.as_str());
    let mut body = section(key, skill.title(), k).child(muted(skill.state().to_owned()));
    let text = skill.text.as_str().trim_end();
    if !text.is_empty() {
        body = body.child(paragraph(text, theme::CODE, k.c.text_base));
    }
    if !skill.others.is_empty() {
        let others: Vec<&str> = skill.others.iter().map(Text::as_str).collect();
        body = body.child(muted(format!("함께 든 파일: {}", others.join(", "))));
    }
    if let Some((words, on)) = skill.offer() {
        let name = skill.name.clone();
        let label = format!("{} {words}", skill.name.as_str());
        let press = button(words, k)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                ask(state, Request::Look(Ask::Skill(name.clone(), on)), tx);
            })
            .build(k)
            .label(label);
        body = body.child(row().child(press));
    }
    body
}

fn section(key: String, title: String, k: &Kit) -> El {
    col()
        .key(key)
        .role("group")
        .label(title.clone())
        .w_full()
        .gap(S1)
        .child(
            paragraph(title, theme::UI_STRONG, k.c.text_base)
                .role("heading")
                .level(2),
        )
}

fn instruction(at: usize, file: &Instruction, k: &Kit) -> El {
    let badge = file.badge().map(|badge| format!(" · {badge}"));
    let title = format!("{}{}", file.title(), badge.unwrap_or_default());
    let cut = file.cut.as_ref();
    let cut = cut.map(|cut| paragraph(cut.as_str(), theme::SMALL, k.c.text_muted));
    let mut body = section(format!("file {at}"), title, k).children(cut);
    if let Change::Changed(changed) = &file.change {
        let line = |line: &str| {
            let color = match line.get(..2) {
                Some("+ ") => k.c.success.fg,
                Some("- ") => k.c.danger.fg,
                _ => k.c.text_muted,
            };
            paragraph(line, theme::CODE, color)
        };
        body = body
            .child(tag(
                "지난 세션과 다른 줄",
                theme::SMALL_STRONG,
                k.c.text_muted,
            ))
            .children(changed.as_str().lines().map(line))
            .child(tag("지금의 내용", theme::SMALL_STRONG, k.c.text_muted));
    }
    let text = file.text.as_str().trim_end();
    body.children((!text.is_empty()).then(|| paragraph(text, theme::UI, k.c.text_base)))
}
