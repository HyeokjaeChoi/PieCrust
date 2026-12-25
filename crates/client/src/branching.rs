//! A new session from an earlier message of the user, as both UIs begin it.

use std::hash::{BuildHasher, RandomState};

use piecrust_core::{Item, ItemId, Session};
use piecrust_protocol::attach;
use piecrust_protocol::branch::Branch;
use piecrust_protocol::points::Restore;

use crate::SessionId;

/// A message that a session can be branched before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub before: ItemId,
    /// What the user wrote. It goes into the composer of the new session.
    pub written: String,
    /// Files came with it. They do not go into the composer: the user has to add them again.
    pub had_files: bool,
}

/// The newest first.
pub fn prompts(session: &Session) -> Vec<Prompt> {
    let items = session.transcript().iter().rev();
    let prompt = |(before, item): (ItemId, &Item)| match item {
        Item::User(text) => Some(Prompt {
            before,
            written: attach::written(text.as_str()).to_owned(),
            had_files: attach::listed(text.as_str()).next().is_some(),
        }),
        _ => None,
    };
    items.filter_map(prompt).collect()
}

/// A request for a new session, which gets this id. Asked once more, it makes no second one.
pub fn branch(before: ItemId, files: Option<Restore>) -> Branch {
    Branch {
        id: SessionId::new(RandomState::new().hash_one(0_u8)),
        before,
        files,
    }
}

#[cfg(test)]
mod tests {
    use piecrust_core::{Event, step};

    use super::*;

    #[test]
    fn cp21_message_comes_back_with_the_list_of_its_files() {
        let mut session = Session::default();
        let attached = format!("look{}\n- /a/shot.png", attach::ATTACHED_MARK);
        for text in ["one", &attached] {
            step(&mut session, Event::UserMessage(text.to_owned()));
            step(&mut session, Event::Notice("between".to_owned()));
        }
        let prompts = prompts(&session);
        let said: Vec<_> = prompts
            .iter()
            .map(|prompt| (&*prompt.written, prompt.had_files))
            .collect();
        assert_eq!(said, [("look", true), ("one", false)]);
        for prompt in &prompts {
            assert!(session.before(prompt.before).is_some());
        }
    }
}
