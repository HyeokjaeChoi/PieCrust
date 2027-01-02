//! What the model was told beside the conversation: `PieCrust`'s own text and the instruction
//! files.

use piecrust_client::Ask;
use piecrust_client::instructions::{Agent, Change, Instruction, Instructions, Skill};
use piecrust_core::{Sourced, Text, quoted};

use crate::shared::Request;
use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    self, El, Kit, Tx, boxed, col, meanwhile, paragraph, quiet, row, secondary, tag,
};
use crate::shared::panel::{self, Top, details, panel, source_mark};

pub(crate) const NAME: &str = "지침과 기억";
/// The names of the tabs of the panel, in the order of [`Tab`].
const TABS: [&str; 3] = ["지침", "기억", "훅"];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Instructions,
    Notes,
    Hooks,
}

#[derive(Default)]
pub(crate) struct Page {
    /// `None` until the first answer.
    pub(crate) found: Option<Result<Box<Instructions>, Text>>,
    /// The explanation is open.
    details: bool,
    /// The tab in sight, if the panel is.
    pub(crate) tab: Tab,
}

impl Page {
    pub(crate) fn flip(&mut self) {
        self.details = !self.details;
    }
}

/// To the tab that is chosen, which is the one stop of all of them.
pub(crate) fn focus(tx: &mut Tx) {
    if tx.by_keys() {
        tx.focus_next_in(panel::TABS, true);
    } else {
        panel::focus(None, tx);
    }
}

pub(crate) fn tabs<S: 'static>(shown: Tab, k: &Kit, pick: fn(&mut S, Tab, &mut Tx)) -> El {
    let pick = move |state: &mut S, at, tx: &mut Tx| {
        let each = [Tab::Instructions, Tab::Notes, Tab::Hooks];
        if let Some(&tab) = each.get(at) {
            pick(state, tab, tx);
        }
    };
    row()
        .key(panel::TABS)
        .w_full()
        .px(S4)
        .border_sides([0.0, 0.0, theme::HAIR, 0.0], k.stroke.muted)
        .child(kit::tabs(k, "guidance", NAME, &TABS, shown as usize, pick))
}

/// What the panel tells back about its instructions.
pub(crate) struct Calls<S> {
    pub(crate) ask: fn(&mut S, Request, &mut Tx),
    pub(crate) flip: fn(&mut S),
    /// Where the body is, for the notes.
    pub(crate) laid: fn(&mut S, [f32; 4]),
}

/// The panel has `tabs` below its bar. With `other`, that stands in the body in place of the
/// instructions, and says where it comes from itself.
pub(crate) fn view<S: 'static>(
    page: &Page,
    k: &Kit,
    covers: Option<f32>,
    tabs: El,
    other: Option<Vec<El>>,
    calls: Calls<S>,
) -> El {
    let Calls { ask, flip, laid } = calls;
    let top = Top {
        name: NAME,
        summary: None,
        // Below the tabs, so that they stay where they are when one is picked.
        source: None,
        covers,
    };
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let name = match page.tab {
        Tab::Instructions => "지침의 내용",
        Tab::Notes => "기억의 내용",
        Tab::Hooks => "훅의 내용",
    };
    let content = other.unwrap_or_else(|| match &page.found {
        None => vec![meanwhile(note("지침을 읽는 중입니다"))],
        Some(Err(why)) => vec![note(why.as_str())],
        Some(Ok(shown)) => {
            let why = note(
                "세션을 시작할 때 읽은 것입니다. 에이전트가 받은 그대로 보입니다.\n상위 폴더와 하위 \
                 폴더의 지침 파일은 주지 않습니다.",
            );
            let files = (!shown.skills.is_empty()).then(|| {
                note(
                    "여기 보이는 파일은 세션을 시작할 때 읽은 것이고, 켜면 이 내용만 켜집니다. \
                     파일 패널은 지금의 파일을 보이므로 다를 수 있습니다.",
                )
            });
            let mut sections = sections(shown, k, ask);
            sections.push(details(page.details, k, flip, [why].into_iter().chain(files)));
            sections
        }
    });
    let content = col()
        .px(S4)
        .py(S4)
        .gap(theme::SECTION)
        .on_layout(laid)
        .children(content);
    panel(top, k, ask, None)
        .child(tabs)
        .child(panel::body(k, name, content))
}

fn sections<S: 'static>(
    shown: &Instructions,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
) -> Vec<El> {
    let small = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let mut sections = Vec::new();
    // All of it comes from one place, which the first heading says.
    let mut mark = Some(source_mark(Instructions::SOURCE, k));
    if shown.files.is_empty() && shown.left_out.is_empty() {
        sections.push(paragraph("지침 파일이 없습니다", theme::NOTE, k.fg.neutral));
    }
    let files = shown.files.iter().enumerate();
    sections.extend(files.map(|(at, file)| instruction(at, file, mark.take(), k)));
    let why = shown.left_out.iter();
    sections.extend(why.map(|why| paragraph(why.as_str(), theme::NOTE, k.fg.critical)));
    if !shown.agents.is_empty() {
        sections.push(small(Agent::ABOUT));
    }
    let agents = shown.agents.iter();
    sections.extend(agents.map(|agent| self::agent(agent, mark.take(), k)));
    if !shown.skills.is_empty() {
        sections.push(small(
            "이 폴더의 스킬은 내용을 읽고 켜야 에이전트에게 갑니다. 켜고 끈 것은 다음 세션부터 \
             따릅니다.",
        ));
    }
    let skills = shown.skills.iter();
    sections.extend(skills.map(|skill| self::skill(skill, mark.take(), k, ask)));
    let title = "PieCrust가 덧붙인 설명";
    sections.push(
        section("own".into(), title.into(), mark, k).child(paragraph(
            shown.own.as_str(),
            theme::NOTE,
            k.fg.neutral,
        )),
    );
    sections
}

/// What it can do stands right under its name, for the user to see before it is called.
fn agent(agent: &Agent, mark: Option<El>, k: &Kit) -> El {
    let name = agent.name.as_str();
    let about = paragraph(agent.about.as_str(), theme::NOTE, k.fg.muted);
    section(format!("agent {name}"), quoted(name), mark, k)
        .child(paragraph(agent.rights(), theme::NOTE, k.fg.neutral))
        .child(about)
}

fn skill<S: 'static>(
    skill: &Skill,
    mark: Option<El>,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
) -> El {
    let muted = |words: String| paragraph(words, theme::NOTE, k.fg.muted);
    let key = format!("skill {:?} {}", skill.origin, skill.name.as_str());
    let mut body = section(key, skill.title(), mark, k).child(muted(skill.state().to_owned()));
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
        let button = if on { secondary } else { quiet };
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

fn section(key: String, title: String, mark: Option<El>, k: &Kit) -> El {
    col()
        .key(key)
        .role("group")
        .label(title.clone())
        .w_full()
        .gap(S2)
        .child(
            row()
                .w_full()
                .gap(S2)
                .items_start()
                .child(
                    paragraph(title, theme::UI_STRONG, k.fg.neutral)
                        .role("heading")
                        .level(2)
                        .grow(1.0),
                )
                .children(mark),
        )
}

fn instruction(at: usize, file: &Instruction, mark: Option<El>, k: &Kit) -> El {
    let badge = file.badge().map(|badge| format!(" · {badge}"));
    let title = format!("{}{}", file.title(), badge.unwrap_or_default());
    let cut = file.cut.as_ref();
    let cut = cut.map(|cut| paragraph(cut.as_str(), theme::NOTE, k.fg.muted));
    let mut body = section(format!("file {at}"), title, mark, k).children(cut);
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
