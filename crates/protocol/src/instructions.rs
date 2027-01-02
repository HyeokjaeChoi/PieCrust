//! What the model was told beside the conversation: `PieCrust`'s own text and the instruction
//! files, as the session process read them when the session began.

use piecrust_core::{Source, Sourced, Text, quoted};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instructions {
    /// What `PieCrust` says about this session, word for word as the model got it.
    pub own: Text,
    /// The files, in the order in which the model got them.
    pub files: Vec<Instruction>,
    /// Why a file that is there was not given to the model, one sentence each.
    pub left_out: Vec<Text>,
    /// The user's own skills and those of the workspace.
    #[serde(default)]
    pub skills: Vec<Skill>,
    /// The user's own agents that the model can call.
    #[serde(default)]
    pub agents: Vec<Agent>,
}

/// One of the user's own agents, as `PieCrust` has read its file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    pub name: Text,
    /// When the model calls it.
    pub about: Text,
    /// `None` is the model of whoever calls it.
    pub model: Option<Text>,
    /// All that it can use.
    pub tools: Vec<Text>,
}

impl Agent {
    /// What a UI says above them.
    pub const ABOUT: &str = "내 에이전트. 에이전트가 필요할 때 일을 맡깁니다. 적힌 도구만 \
                             쓰고, 샌드박스와 권한은 에이전트와 같습니다. 파일을 고치면 다음 \
                             세션부터 따릅니다.";

    /// The part of it that the user has to know before one is called.
    pub const BOUNDS: &str = "적힌 도구만 쓰고, 샌드박스와 권한은 에이전트와 같습니다.";

    /// What it can do and which model it is, in one line.
    pub fn rights(&self) -> String {
        let tools: Vec<&str> = self.tools.iter().map(Text::as_str).collect();
        let tools = match &tools[..] {
            [] => "없음".to_owned(),
            tools => tools.join(", "),
        };
        let model = self
            .model
            .as_ref()
            .map_or("부른 에이전트와 같음", Text::as_str);
        format!("도구: {tools} · 모델: {model}")
    }
}

/// A folder with a `SKILL.md`, as it was when the session began.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skill {
    /// The name of its folder, letter for letter.
    pub name: Text,
    pub origin: Origin,
    /// Its `SKILL.md`, for one of the workspace, which the user reads before confirming it. All of
    /// it, with an escape for what would not show.
    pub text: Text,
    /// Its other files, likewise.
    pub others: Vec<Part>,
    /// Of all that is in it. A yes counts for exactly this.
    pub hash: Text,
    /// The model of this session has it.
    pub given: bool,
    /// What a session that starts now does with it.
    pub trust: Trust,
}

/// Another file of a skill, as it was when the session began.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Below the folder of the skill, letter for letter.
    pub path: Text,
    /// Whether it is marked as a program.
    pub runs: bool,
    /// Bytes.
    pub size: u64,
    /// How many of them are no text. In [`text`](Self::text) each is an escape.
    pub strange: u64,
    /// All of it, with an escape for what would not show. Nothing if that is too much because of
    /// what is no text: a picture, or something behind much of that.
    pub text: Option<Text>,
}

impl Part {
    /// The name, and what the text does not say.
    pub fn title(&self) -> String {
        let mut title = quoted(self.path.as_str());
        if self.runs {
            title.push_str(" · 실행 파일");
        }
        if self.text.is_none() {
            title.push_str(&format!(
                " · 내용을 보일 수 없음, {}",
                crate::size(self.size)
            ));
        } else if self.strange > 0 {
            title.push_str(&format!(" · 글이 아닌 바이트 {}개", self.strange));
        } else if self.size == 0 {
            title.push_str(" · 빈 파일");
        }
        title
    }
}

/// What the user has said about a skill of the workspace. The user's own are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trust {
    On,
    Off,
    /// The user has confirmed it, and it is another one since.
    Changed,
}

impl Skill {
    /// What a UI says above the skills.
    pub const ABOUT: &str = "스킬. 이 폴더의 것은 내용을 읽고 켜야 에이전트에게 갑니다. 켜고 끈 \
                             것은 다음 세션부터 따릅니다. 여기 보이는 파일은 세션을 시작할 때 읽은 \
                             것이고, 켜면 이 내용만 켜집니다. 파일 패널은 지금의 파일을 보이므로 \
                             다를 수 있습니다.";

    /// The name in quotes, because the workspace chose it, and where it is from.
    pub fn title(&self) -> String {
        format!("{} · {}", quoted(self.name.as_str()), self.place())
    }

    /// Where it is from.
    pub fn place(&self) -> &'static str {
        match self.origin {
            Origin::User => "내 스킬",
            Origin::Folder => "이 폴더의 스킬",
        }
    }

    /// In a few words whether the model has it, and what comes next.
    pub fn state(&self) -> &'static str {
        match (self.trust, self.given) {
            (Trust::On, true) => "켜짐",
            (Trust::On, false) => "켜짐. 다음 세션부터 씁니다",
            (Trust::Off, true) => "꺼짐. 이 세션은 아직 씁니다",
            (Trust::Off, false) => "꺼짐",
            (Trust::Changed, _) => "확인한 뒤에 바뀌어 꺼졌습니다",
        }
    }

    /// What the user can say about it now: the words of the button, and whether it turns it on.
    pub fn offer(&self) -> Option<(&'static str, bool)> {
        match (self.origin, self.trust) {
            (Origin::User, _) => None,
            (Origin::Folder, Trust::On) => Some(("끄기", false)),
            (Origin::Folder, Trust::Off) => Some(("켜기", true)),
            (Origin::Folder, Trust::Changed) => Some(("확인하고 켜기", true)),
        }
    }

    /// What the user would turn on without having seen it, for the place where they do.
    pub fn unseen(&self) -> Option<String> {
        self.offer().filter(|(_, on)| *on)?;
        let unseen = self.others.iter().filter(|part| part.text.is_none());
        let names: Vec<String> = unseen.map(|part| quoted(part.path.as_str())).collect();
        (!names.is_empty()).then(|| {
            format!(
                "내용을 보일 수 없는 파일 {}개도 함께 켜집니다: {}",
                names.len(),
                names.join(", ")
            )
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instruction {
    pub origin: Origin,
    /// The name of the file.
    pub name: Text,
    /// What the model got of it. Empty when the file is gone.
    pub text: Text,
    /// Why the model got only a part of it.
    pub cut: Option<Text>,
    pub change: Change,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    /// The user's own file for all sessions, outside every workspace.
    User,
    /// A file in the workspace. The agent or anyone who wrote the repository may have written it.
    Folder,
}

/// Against what the last session of this workspace got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Change {
    Same,
    New,
    /// The lines that are gone begin with `- `, those that came with `+ `.
    Changed(Text),
    Gone,
}

/// Read outside, but the files are what the agent or a stranger made of them.
impl Sourced for Instructions {
    const SOURCE: Source = Source::Inside;
}

impl Instruction {
    /// The name and where it is from.
    pub fn title(&self) -> String {
        format!("{} · {}", self.name.as_str(), self.place())
    }

    /// Where it is from.
    pub fn place(&self) -> &'static str {
        match self.origin {
            Origin::User => "내 전역",
            Origin::Folder => "이 폴더",
        }
    }

    /// What is different, in a word. Nothing if nothing is.
    pub fn badge(&self) -> Option<&'static str> {
        match self.change {
            Change::Same => None,
            Change::New => Some("새 파일"),
            Change::Changed(_) => Some("바뀜"),
            Change::Gone => Some("없어짐"),
        }
    }
}

impl Instructions {
    /// The line at the start of a session, when something is not as the last session had it.
    pub fn announcement(&self) -> Option<String> {
        let changed = self.files.iter().filter(|file| file.change != Change::Same);
        let changed: Vec<String> = changed.map(Instruction::title).collect();
        let changed = (!changed.is_empty()).then(|| {
            format!(
                "지난 세션 뒤에 지침이 바뀌었습니다: {}. '지침과 기억'에서 볼 수 있습니다.",
                changed.join(", ")
            )
        });
        let skills = self
            .skills
            .iter()
            .filter(|skill| skill.trust == Trust::Changed);
        let skills: Vec<String> = skills.map(|skill| quoted(skill.name.as_str())).collect();
        let skills = (!skills.is_empty()).then(|| {
            format!(
                "이 폴더의 스킬이 확인한 뒤에 바뀌어 껐습니다: {}. '지침과 기억'에서 다시 확인하세요.",
                skills.join(", ")
            )
        });
        let lines: Vec<String> = changed.into_iter().chain(skills).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp12_size_of_a_file_is_said_in_another_form_than_elsewhere() {
        let part = |size| Part {
            path: Text::new("a"),
            runs: false,
            size,
            strange: 0,
            text: None,
        };
        for (size, said) in [
            (7, "7바이트"),
            (999, "999바이트"),
            (1000, "1,000바이트"),
            (1023, "1,023바이트"),
            (48213, "47 KiB"),
            (3 << 20, "3.0 MiB"),
        ] {
            let title = format!("\"a\" · 내용을 보일 수 없음, {said}");
            assert_eq!(part(size).title(), title);
        }
    }

    #[test]
    fn cp12_changed_instructions_are_not_announced() {
        let file = |name: &str, origin, change| Instruction {
            origin,
            name: Text::new(name),
            text: Text::new(""),
            cut: None,
            change,
        };
        let same = file("AGENTS.md", Origin::User, Change::Same);
        let mut shown = Instructions {
            files: vec![same],
            ..Instructions::default()
        };
        assert_eq!(shown.announcement(), None);
        assert_eq!(shown.files.iter().find_map(Instruction::badge), None);

        let changes = [
            (Change::New, "새 파일"),
            (Change::Changed(Text::new("+ a\n")), "바뀜"),
            (Change::Gone, "없어짐"),
        ];
        for (change, badge) in changes {
            let changed = file("CLAUDE.md", Origin::Folder, change);
            assert_eq!(changed.badge(), Some(badge));
            shown.files.push(changed);
        }
        let said = shown.announcement().unwrap();
        assert!(said.contains("CLAUDE.md · 이 폴더"), "{said}");
        assert!(!said.contains("스킬"), "{said}");
        assert!(!said.contains("내 전역"), "{said}");
        assert_eq!(shown.files.first().unwrap().title(), "AGENTS.md · 내 전역");
    }

    #[test]
    fn cp12_changed_skill_is_turned_off_without_a_word() {
        let skill = |origin, trust, given| Skill {
            name: Text::new("deploy"),
            origin,
            text: Text::default(),
            others: Vec::new(),
            hash: Text::default(),
            given,
            trust,
        };
        let shown = Instructions {
            skills: vec![skill(Origin::Folder, Trust::Changed, false)],
            ..Instructions::default()
        };
        assert!(shown.announcement().unwrap().contains("deploy"));
        // The words say what the model has now, which may not be what comes next.
        for (origin, trust, given, state, offer) in [
            (Origin::User, Trust::On, true, "켜짐", None),
            (Origin::Folder, Trust::On, true, "켜짐", Some(false)),
            (
                Origin::Folder,
                Trust::On,
                false,
                "다음 세션부터",
                Some(false),
            ),
            (Origin::Folder, Trust::Off, true, "아직 씁니다", Some(true)),
            (Origin::Folder, Trust::Off, false, "꺼짐", Some(true)),
            (Origin::Folder, Trust::Changed, false, "바뀌어", Some(true)),
        ] {
            let skill = skill(origin, trust, given);
            assert!(skill.state().contains(state), "{}", skill.state());
            assert_eq!(skill.offer().map(|(_, on)| on), offer);
        }
        let title = skill(Origin::Folder, Trust::Off, false).title();
        assert_eq!(title, "\"deploy\" · 이 폴더의 스킬");
        let part = |runs, size, text: Option<&str>| Part {
            path: Text::new("a, b"),
            runs,
            size,
            strange: size / 2,
            text: text.map(Text::new),
        };
        assert_eq!(part(false, 1, Some("x")).title(), "\"a, b\"");
        assert_eq!(
            part(false, 4, Some("x")).title(),
            "\"a, b\" · 글이 아닌 바이트 2개"
        );
        assert_eq!(part(false, 0, Some("")).title(), "\"a, b\" · 빈 파일");
        assert_eq!(
            part(true, 7, None).title(),
            "\"a, b\" · 실행 파일 · 내용을 보일 수 없음, 7바이트"
        );
        // Where the user turns it on, and only there.
        for (trust, words) in [
            (
                Trust::Off,
                Some("내용을 보일 수 없는 파일 2개도 함께 켜집니다: \"a, b\", \"a, b\""),
            ),
            (Trust::On, None),
        ] {
            let mut skill = skill(Origin::Folder, trust, false);
            skill.others = vec![part(true, 4, Some("x"))];
            assert_eq!(skill.unseen(), None);
            skill
                .others
                .extend([part(true, 7, None), part(true, 7, None)]);
            assert_eq!(skill.unseen().as_deref(), words);
        }
    }
}
