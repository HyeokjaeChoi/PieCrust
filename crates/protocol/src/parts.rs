//! A team: two to four sessions, each in a folder of its own, that the user starts from a proposal
//! of the agent (ADR 0025). The session that proposed them is the lead.
//!
//! The titles and texts may come from code inside the sandbox. Only the user starts them, and each
//! part gets exactly the text that the screen has shown.

use std::hash::{DefaultHasher, Hash, Hasher};

use piecrust_core::status::Effort;
use piecrust_core::{Source, Sourced, Text};
use serde::{Deserialize, Serialize};

use crate::SessionId;
use crate::attach::ATTACHED_MARK;

pub const MIN_PARTS: usize = 2;
pub const MAX_PARTS: usize = 4;
/// Characters of a title.
pub const MAX_TITLE: usize = 80;
/// Bytes of a text.
pub const MAX_TEXT: usize = 8 << 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub title: Text,
    /// The first message of its session.
    pub text: Text,
}

impl Sourced for Part {
    const SOURCE: Source = Source::Inside;
}

impl Part {
    /// What the agent has written, as it is shown and sent. What is around the words cannot be
    /// seen, so it goes.
    pub fn new(title: &str, text: &str) -> Self {
        let plain = |words: &str| Text::new(Text::new(words).as_str().trim());
        Self {
            title: plain(title),
            text: plain(text),
        }
    }
}

/// Why these are no parts that can be started, as a sentence for the user.
pub fn check(parts: &[Part]) -> Result<(), &'static str> {
    if !(MIN_PARTS..=MAX_PARTS).contains(&parts.len()) {
        return Err("파트는 2개에서 4개까지입니다");
    }
    for part in parts {
        let (title, text) = (part.title.as_str(), part.text.as_str());
        // What was cut off, or is there and cannot be seen, was not shown.
        if *part != Part::new(title, text) {
            return Err("화면에 그대로 보일 수 없는 글이 있습니다");
        }
        if title.is_empty() || title.lines().count() > 1 || title.chars().count() > MAX_TITLE {
            return Err("파트의 제목은 한 줄이고 80자까지입니다");
        }
        if text.is_empty() || text.len() > MAX_TEXT {
            return Err("파트에 맡기는 글은 8 KiB까지입니다");
        }
        if text.starts_with('/') {
            return Err(
                "/로 시작하는 글은 맡길 수 없습니다. 보이는 것과 다른 글로 바뀔 수 있습니다",
            );
        }
        if text.contains(ATTACHED_MARK) {
            return Err(
                "첨부 파일의 표시가 든 글은 맡길 수 없습니다. 목록에서 그 뒤가 보이지 않습니다",
            );
        }
    }
    Ok(())
}

/// Names a proposal by its words, so that two UIs that start the same one start one team. It keeps
/// honest proposals apart and proves nothing. What code inside can reach by two that are named the
/// same is that the second one looks started.
pub fn key(parts: &[Part]) -> String {
    let mut hasher = DefaultHasher::new();
    for part in parts {
        (part.title.as_str(), part.text.as_str()).hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}

/// What a start means right now. All of it is known outside the sandbox.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// Every part begins at this one.
    pub commit: Text,
    /// Files with changes that are in no commit, which the parts do not have. `None` if they could
    /// not be counted.
    pub uncommitted: Option<u32>,
    pub model: Text,
    pub effort: Option<Effort>,
    /// The models that run in fast mode, and those that answer when another one refuses.
    pub fast: Vec<Text>,
    pub fallbacks: Vec<Text>,
    pub advice: bool,
    /// What the lead and each part get of the limit, in millionths of a dollar. `None` if there is
    /// no limit: then each part costs without one.
    pub share: Option<u64>,
    /// The places in the proposal, from 0, of the parts that are not made yet. Empty if all are, and
    /// then nothing above says anything.
    pub missing: Vec<u8>,
}

impl Sourced for Look {
    const SOURCE: Source = Source::Outside;
}

impl Look {
    /// Whether whoever has seen `shown` has agreed to this. The files that changed meanwhile are
    /// in none of the parts either way.
    pub fn is_what_was(&self, shown: &Self) -> bool {
        let shown = Self {
            uncommitted: self.uncommitted,
            ..shown.clone()
        };
        *self == shown
    }
}

/// The user has pressed the button, with all of this on the screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartParts {
    pub parts: Vec<Part>,
    pub shown: Look,
}

/// What came of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Made {
    /// The sessions of all parts, in the order of the proposal. None of them runs yet: open each
    /// one and leave it. Opening one that runs changes nothing.
    Sessions(Vec<SessionId>),
    /// Nothing was made, because a start means something else by now. Show this.
    Changed(Look),
}

/// Which part a session of the list is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartOf {
    pub lead: SessionId,
    /// See [`key`].
    pub proposal: String,
    /// In the proposal, from 0.
    pub place: u8,
    /// Its text was not sent yet. Opening it sends it.
    pub waits: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(texts: &[&str]) -> Vec<Part> {
        let part = |text: &&str| Part::new("title", text);
        texts.iter().map(part).collect()
    }

    #[test]
    fn cp34_five_parts_or_one_are_checked_as_a_team() {
        for (count, fits) in [
            (0, false),
            (1, false),
            (2, true),
            (3, true),
            (4, true),
            (5, false),
        ] {
            assert_eq!(
                check(&parts(&vec!["do it"; count])).is_ok(),
                fits,
                "{count}"
            );
        }
    }

    #[test]
    fn cp34_part_would_get_another_text_than_the_shown_one() {
        let of = |text: &str| check(&parts(&["do it", text]));
        let long = "가".repeat(MAX_TEXT / 3);
        assert_eq!(of(&long), Ok(()));
        for text in [
            "",
            " \n",
            "/skill:x",
            " \n/skill:x",
            &format!("{long}가"),
            &format!("look{ATTACHED_MARK}\n- /a/b"),
        ] {
            assert!(of(text).is_err(), "{text:?}");
        }
        // Shown is what is sent: what cannot be seen is made visible first, also once more.
        let hidden = Part::new("a\u{202e}b", "  x\u{200b}y\u{1b}[1m \n");
        assert_eq!(hidden.title.as_str(), "a\u{fffd}b");
        assert_eq!(hidden.text.as_str(), "x\u{fffd}y\u{fffd}[1m");
        assert_eq!(check(&[hidden.clone(), hidden]), Ok(()));
        // A UI that has not done that is refused.
        let raw = Part {
            title: Text::new("a"),
            text: Text::new(" x"),
        };
        assert!(check(&[raw.clone(), raw]).is_err());
        for title in ["", "a\nb", &"가".repeat(MAX_TITLE + 1)] {
            let part = Part::new(title, "x");
            assert!(check(&[part.clone(), part]).is_err(), "{title:?}");
        }
        let part = Part::new(&"가".repeat(MAX_TITLE), "x");
        assert_eq!(check(&[part.clone(), part]), Ok(()));
    }

    #[test]
    fn cp34_another_proposal_is_taken_for_the_same_team() {
        let one = key(&parts(&["a", "b"]));
        assert_eq!(one, key(&parts(&["a", "b"])));
        for other in [&["b", "a"][..], &["ab", ""], &["a", "b", "b"], &["a", "c"]] {
            assert_ne!(one, key(&parts(other)), "{other:?}");
        }
    }

    #[test]
    fn cp34_start_that_means_something_else_looks_the_same() {
        let look = Look {
            commit: Text::new("1"),
            uncommitted: Some(1),
            model: Text::new("m"),
            effort: None,
            fast: Vec::new(),
            fallbacks: Vec::new(),
            advice: false,
            share: Some(10_000),
            missing: vec![0, 1],
        };
        let other = |change: fn(&mut Look)| {
            let mut other = look.clone();
            change(&mut other);
            other.is_what_was(&look)
        };
        assert!(other(|_| {}) && other(|look| look.uncommitted = None));
        let changes: [fn(&mut Look); 8] = [
            |look| look.commit = Text::new("2"),
            |look| look.model = Text::new("n"),
            |look| look.effort = Some(Effort::High),
            |look| look.fast.push(Text::new("m")),
            |look| look.fallbacks.push(Text::new("m")),
            |look| look.advice = true,
            |look| look.share = None,
            |look| look.missing = vec![1],
        ];
        for (at, change) in changes.into_iter().enumerate() {
            assert!(!other(change), "{at}");
        }
    }
}
