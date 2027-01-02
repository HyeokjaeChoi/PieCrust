//! What the model was told beside the conversation: `PieCrust`'s own text and the instruction
//! files.

use std::collections::BTreeSet;

use piecrust_client::Ask;
use piecrust_client::instructions::{Agent, Change, Instruction, Instructions, Skill};
use piecrust_core::{Sourced, Text, quoted};

use crate::shared::Request;
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    self, El, Kit, Tx, WARNING, boxed, col, foreign, meanwhile, paragraph, row, secondary,
};
use crate::shared::panel::{
    self, Top, about, details, item, meta, named, opens, panel, ruled, said, signed, source_mark,
};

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
    /// The files and skills that are open, by their keys.
    opened: BTreeSet<String>,
    /// The tab in sight, if the panel is.
    pub(crate) tab: Tab,
}

impl Page {
    fn flip(&mut self, key: &str) {
        if !self.opened.remove(key) {
            self.opened.insert(key.to_owned());
        }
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
    pub(crate) page: fn(&mut S) -> &mut Page,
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
    let Calls {
        ask,
        page: of,
        laid,
    } = calls;
    let top = Top {
        name: NAME,
        summary: None,
        // Below the tabs, so that they stay where they are when one is picked.
        source: None,
        covers,
    };
    let note = |words: &str| about(words, k);
    let name = match page.tab {
        Tab::Instructions => "지침의 내용",
        Tab::Notes => "기억의 내용",
        Tab::Hooks => "훅의 내용",
    };
    let content = other.unwrap_or_else(|| match &page.found {
        None => vec![meanwhile(note("지침을 읽는 중입니다"))],
        Some(Err(why)) => vec![said(&WARNING, k.fg.warning, why.as_str(), k)],
        Some(Ok(shown)) => {
            let why = "세션을 시작할 때 읽은 것입니다. 에이전트가 받은 그대로 보입니다. 상위 \
                       폴더와 하위 폴더의 지침 파일은 주지 않습니다.";
            let agents = (!shown.agents.is_empty()).then_some(Agent::ABOUT);
            let skills = (!shown.skills.is_empty()).then_some(Skill::ABOUT);
            let why = [Some(why), agents, skills].into_iter().flatten().map(note);
            let flip = move |state: &mut S| {
                let page = of(state);
                page.details = !page.details;
            };
            let mut sections = sections(page, shown, k, ask, of);
            sections.push(details(page.details, k, flip, why));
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
    page: &Page,
    shown: &Instructions,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
    of: fn(&mut S) -> &mut Page,
) -> Vec<El> {
    let flip = |key: &str| {
        let key = key.to_owned();
        move |state: &mut S| of(state).flip(&key)
    };
    // The key of one, its name, its row and what it holds.
    let one = |key: String, name: String, row: El, beside: Option<El>, holds: Vec<El>| {
        let open = page.opened.contains(&key);
        let holds = open.then(|| col().w_full().pt(S1).pb(S4).gap(S2).children(holds));
        opens(k, name, open, flip(&key), row, beside, holds).key(key)
    };

    let files = shown.files.iter().enumerate().map(|(at, file)| {
        let place = [Some(file.place()), file.badge()];
        let place: Vec<&str> = place.into_iter().flatten().collect();
        let row = item(
            None,
            named(file.name.as_str(), k),
            Some(meta(place.join(" · "), k)),
            None,
        );
        let name = match file.badge() {
            Some(badge) => format!("{} · {badge}", file.title()),
            None => file.title(),
        };
        let key = format!("file {at}");
        // What is not as it was is seen without a press.
        let other = changed(file, k).filter(|_| !page.opened.contains(&key));
        let file = one(key, name, row, None, instruction(file, k));
        let other = other.map(|lines| lines.pt(S1).pb(S3));
        col().w_full().child(file).children(other)
    });
    let title = "PieCrust가 덧붙인 설명";
    let row = item(
        None,
        named(title, k),
        Some(meta("이 세션의 환경과 규칙", k)),
        None,
    );
    let own = one(
        "own".to_owned(),
        title.to_owned(),
        row,
        None,
        vec![paragraph(shown.own.as_str(), theme::UI, k.fg.neutral)],
    );
    let why = shown.left_out.iter();
    let why = why.map(|why| {
        let why = foreign(why.as_str(), theme::UI, k.fg.neutral);
        signed(&WARNING, k.fg.critical, why).pt(S2)
    });
    // All of it comes from one place, which the first heading says.
    let mark = Some(source_mark(Instructions::SOURCE, k));
    let given = panel::section("에이전트가 받은 지침", mark, k)
        .children(
            (shown.files.is_empty() && shown.left_out.is_empty())
                .then(|| about("지침 파일이 없습니다", k)),
        )
        .child(ruled(files.chain([own]), k))
        .children(why);

    let agents = (!shown.agents.is_empty()).then(|| {
        let each = shown.agents.iter().map(|agent| self::agent(agent, k));
        panel::section("내 에이전트", None, k)
            .child(about(Agent::BOUNDS, k))
            .child(ruled(each, k))
    });

    let skills = (!shown.skills.is_empty()).then(|| {
        let each = shown.skills.iter().map(|skill| {
            let key = format!("skill {:?} {}", skill.origin, skill.name.as_str());
            let below = format!("{} · {}", skill.place(), skill.state());
            let name =
                foreign(&quoted(skill.name.as_str()), theme::UI, k.fg.neutral).selectable(false);
            let row = item(
                None,
                name,
                Some(paragraph(below, theme::SMALL, k.fg.subtle).selectable(false)),
                None,
            );
            let (on, off) = switch(skill, k, ask);
            let holds = held_by(skill, on, k);
            if holds.is_empty() {
                return row.key(key);
            }
            one(key, skill.title(), row, off, holds)
        });
        panel::section("스킬", None, k)
            .child(about(
                "이 폴더의 스킬은 내용을 읽고 켜야 에이전트에게 갑니다.",
                k,
            ))
            .child(ruled(each, k))
    });
    [Some(given), agents, skills]
        .into_iter()
        .flatten()
        .collect()
}

/// What it can do stands right under its name, for the user to see before it is called.
fn agent(agent: &Agent, k: &Kit) -> El {
    let small = |words: &str, ink| paragraph(words, theme::SMALL, ink);
    let below = col()
        .w_full()
        .child(small(&agent.rights(), k.fg.neutral))
        .child(small(agent.about.as_str(), k.fg.subtle));
    item(
        None,
        panel::theirs(k, &quoted(agent.name.as_str())),
        Some(below),
        None,
    )
}

/// The button that turns it on, which comes after all that it holds, or else the one that turns it
/// off, which needs no reading.
fn switch<S: 'static>(
    skill: &Skill,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
) -> (Option<El>, Option<El>) {
    let Some((words, on)) = skill.offer() else {
        return (None, None);
    };
    let name = skill.name.clone();
    let label = format!("{} {words}", quoted(skill.name.as_str()));
    let button = secondary(words, k)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            ask(state, Request::Look(Ask::Skill(name.clone(), on)), tx);
        })
        .build(k)
        .label(label);
    if on {
        (Some(button), None)
    } else {
        (None, Some(button))
    }
}

/// All the files of a skill, then what the user cannot have seen of it and the button.
fn held_by(skill: &Skill, on: Option<El>, k: &Kit) -> Vec<El> {
    let others = skill.others.iter().flat_map(|part| {
        let title = foreign(&part.title(), theme::SMALL, k.fg.neutral)
            .role("heading")
            .level(3);
        let text = part.text.as_ref().and_then(|text| held(text, k));
        [Some(title.pt(S1)), text]
    });
    let files = [held(&skill.text, k)].into_iter().chain(others).flatten();
    let unseen = skill.unseen();
    let unseen = unseen.map(|words| {
        let words = foreign(&words, theme::UI, k.fg.neutral);
        signed(&WARNING, k.fg.warning, words)
    });
    let on = on.map(|on| row().child(on));
    files.chain(unseen).chain(on).collect()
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

/// What the model got of a file, after the lines that are not as they were.
fn instruction(file: &Instruction, k: &Kit) -> Vec<El> {
    let mut holds = Vec::new();
    holds.extend(file.cut.as_ref().map(|cut| about(cut.as_str(), k)));
    if let Some(changed) = changed(file, k) {
        holds.extend([changed, meta("지금의 내용", k).pt(S1)]);
    }
    let text = file.text.as_str().trim_end();
    let text = (!text.is_empty())
        .then(|| panel::quoted(k, paragraph(text, theme::UI, k.fg.neutral)).w_full());
    holds.extend(text);
    holds
}

/// The lines that are not as the last session got them.
fn changed(file: &Instruction, k: &Kit) -> Option<El> {
    let Change::Changed(changed) = &file.change else {
        return None;
    };
    let line = |line: &str| {
        let color = match line.get(..2) {
            Some("+ ") => k.fg.positive,
            Some("- ") => k.fg.critical,
            _ => k.fg.muted,
        };
        paragraph(line, theme::CODE, color)
    };
    let lines = col().children(changed.as_str().lines().map(line));
    let name = meta("지난 세션과 다른 줄", k);
    Some(col().w_full().gap(S2).child(name).child(boxed(k, lines)))
}
