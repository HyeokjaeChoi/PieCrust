//! What the user reads of the making of images, the same in every UI (ADR 0026).

pub use piecrust_policy::images::{By, PAINTERS, named};
use piecrust_policy::makers::Maker;

use crate::Session;
use crate::keys::UNTRIED;
use crate::status::{Order, Status};

/// What the switch is called, and the section beside it.
pub const NAME: &str = "이미지 만들기";

/// A company that the user can choose, or could with its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub by: &'static By,
    /// Without it a UI leads to what [`page`](crate::keys::page) says, and turns nothing on.
    pub has_key: bool,
    /// A UI shows all of it, and asks the user, before it sends the order.
    pub about: String,
}

impl Choice {
    /// Turns it on with this company, whose name the user has read.
    pub fn order(&self) -> Order {
        Order::Images(Some(self.by.maker.id.to_owned()))
    }
}

/// Turns it off.
pub fn off() -> Order {
    Order::Images(None)
}

/// All of them, always in the same order. None of them before the harness has said of which makers
/// there are models, and so a key.
pub fn choices(session: &Session) -> Vec<Choice> {
    let status = session.status();
    let choice = |by: &'static By| Choice {
        by,
        has_key: has_key(status, by.maker),
        about: about(by),
    };
    let known = !status.models.is_empty();
    let all = PAINTERS.into_iter().filter(|_| known);
    all.map(choice).collect()
}

/// Which of the [`choices`] is marked at first: the company of the conversation if it makes images
/// too, or else the first one with a key.
pub fn first(session: &Session) -> usize {
    let conversation = session.status().maker();
    let choices = choices(session);
    let open = |fits: &dyn Fn(&Choice) -> bool| {
        let mut choices = choices.iter();
        choices.position(|choice| choice.has_key && fits(choice))
    };
    let same = open(&|choice| Some(choice.by.maker) == conversation);
    same.or_else(|| open(&|_| true)).unwrap_or_default()
}

/// Why nobody can make them, once it is known which keys there are.
pub fn missing(session: &Session) -> Option<String> {
    let choices = choices(session);
    let none = !choices.is_empty() && choices.iter().all(|choice| !choice.has_key);
    none.then(|| {
        let names = PAINTERS.map(|by| by.maker.name).join(", ");
        format!("{NAME}에는 {names} 중 한 곳의 API key가 있어야 합니다.")
    })
}

/// Whether the harness lists models of this maker. It is told only of those whose key is there. If
/// code inside says something else, nothing is made without the key.
pub(crate) fn has_key(status: &Status, maker: &Maker) -> bool {
    let open = status.by_maker();
    let mut open = open.iter();
    open.any(|(open, models)| *open == maker && !models.is_empty())
}

fn about(by: &By) -> String {
    let name = by.maker.name;
    let under_a_limit = match by.most {
        Some(_) => "",
        None => " 비용 한도가 있으면 만들지 않습니다.",
    };
    let untried = match by.tried {
        true => String::new(),
        false => format!(" {UNTRIED}이라 되지 않을 수 있습니다."),
    };
    format!(
        "에이전트가 쓴 설명이 묻지 않고 {name}로 나가고, 그림이 이 폴더에 새 파일로 들어옵니다. \
         설명에는 이 폴더에서 읽은 내용이 들어갈 수 있습니다. 한 장에 약 $0.04가 \
         듭니다.{under_a_limit} 설명이 규칙을 어기면 그 회사가 계정을 제한할 수 있습니다. 이 \
         세션에서만 켜지고, 나간 설명은 모두 실행 환경에 남습니다.{untried}"
    )
}
