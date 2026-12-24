//! What the model was told beside the conversation: `PieCrust`'s own text and the instruction
//! files, as the session process read them when the session began.

use piecrust_core::{Source, Sourced, Text};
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
        let origin = match self.origin {
            Origin::User => "내 전역",
            Origin::Folder => "이 폴더",
        };
        format!("{} · {origin}", self.name.as_str())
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
        (!changed.is_empty()).then(|| {
            format!(
                "지난 세션 뒤에 지침이 바뀌었습니다: {}. '지침과 기억'에서 볼 수 있습니다.",
                changed.join(", ")
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(!said.contains("내 전역"), "{said}");
        assert_eq!(shown.files.first().unwrap().title(), "AGENTS.md · 내 전역");
    }
}
