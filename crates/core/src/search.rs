//! What the user reads of the web search, the same in every UI.

use piecrust_policy::makers::Maker;
pub use piecrust_policy::search::{By, SEARCHERS, named};

use crate::Session;
use crate::cost::Switch;
use crate::status::{Order, Status};

/// Who searches beside a conversation with this maker. The harness is told only of makers whose key
/// is there. If code inside says something else, the user still reads the name of the company, and
/// it searches nothing without its key.
pub fn by(status: &Status, conversation: Option<&Maker>) -> Option<&'static By> {
    let open = status.by_maker();
    let has_key = |maker: &Maker| {
        let mut open = open.iter();
        open.any(|(open, models)| *open == maker && !models.is_empty())
    };
    piecrust_policy::search::by(conversation, has_key)
}

/// The switch as it stands, and none if nobody can search. A UI shows all of what it is about, and
/// asks the user, before it sends the order that turns it on.
pub fn switch(session: &Session) -> Option<Switch> {
    let status = session.status();
    let on = session.searches().is_some();
    let by = by(status, status.maker());
    // With the company that the user reads there, so that no other one gets the words.
    let order = by.filter(|_| !on).map(|by| by.maker.id.to_owned());
    (on || by.is_some()).then(|| Switch {
        name: "웹 검색".to_owned(),
        about: by.map(warning).unwrap_or_default(),
        note: String::new(),
        prices: Vec::new(),
        on,
        order: Order::Search(order),
    })
}

/// Why there is no switch, once it is known which keys there are.
pub fn missing(session: &Session) -> Option<String> {
    let known = !session.status().models.is_empty();
    (known && switch(session).is_none()).then(|| {
        let names = SEARCHERS.map(|by| by.maker.name).join("이나 ");
        format!("웹 검색에는 {names}의 API key가 있어야 합니다.")
    })
}

fn warning(by: &By) -> String {
    format!(
        "에이전트가 정한 검색어가 묻지 않고 {}로 나갑니다. 검색어에는 이 폴더에서 읽은 내용이 \
         들어갈 수 있습니다. 1,000번에 $10이고 모델의 값이 조금 더 듭니다. 이 세션에서만 켜지고, \
         나간 검색어는 모두 실행 환경에 남습니다.",
        by.goes_to
    )
}
