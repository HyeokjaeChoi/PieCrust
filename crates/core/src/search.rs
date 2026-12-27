//! What the user reads of the web search, the same in every UI.

use piecrust_policy::makers::Maker;
pub use piecrust_policy::search::BY;

use crate::cost::Switch;
use crate::status::Order;

/// The switch as it stands. A UI shows all of what it is about, and asks the user, before it sends
/// the order that turns it on.
pub fn switch(on: bool) -> Switch {
    Switch {
        name: "웹 검색".to_owned(),
        about: warning(BY),
        on,
        // With the company that the user reads there, so that no other one gets the words.
        order: Order::Search((!on).then(|| BY.id.to_owned())),
    }
}

fn warning(by: &Maker) -> String {
    format!(
        "에이전트가 정한 검색어가 묻지 않고 {}과 미국의 검색 회사(Brave Search 등)로 나갑니다. \
         검색어에는 이 폴더에서 읽은 내용이 들어갈 수 있습니다. 1,000번에 $10이고 모델의 값이 \
         조금 더 듭니다. 이 세션에서만 켜지고, 나간 검색어는 모두 실행 환경에 남습니다.",
        by.name
    )
}
