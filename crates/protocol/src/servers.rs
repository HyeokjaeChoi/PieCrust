//! Servers that run in the sandbox.

use serde::{Deserialize, Serialize};

/// A server in the sandbox. That it runs is the word of code in the sandbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    /// Its port in there. `localhost` with this port is not that of the user's machine.
    pub port: u16,
    /// Whether it runs. One that is offered stays in the list when it stops.
    pub running: bool,
    /// Where the user's own browser finds it, while it is offered.
    pub address: Option<String>,
}

/// Servers that the list can hold. With as many there may be more.
pub const MAX_SERVERS: usize = 32;

/// What the user confirms before their own browser opens a server of the sandbox.
pub const OFFER_WARNING: &str = "이 페이지는 제한 없이 열립니다. 에이전트가 쓴 페이지가 \
    인터넷과 이 컴퓨터의 다른 서비스에 닿을 수 있습니다. 이 페이지가 열려 있는 동안 샌드박스 \
    안의 코드가 이 페이지를 거쳐 밖에 닿을 수 있습니다.";

/// What to tell the user when the output of a program shows that the sandbox did not let it
/// listen by itself. The sentence is fixed: made-up output can cause it and not change it.
pub fn could_not_listen(output: &str) -> Option<&'static str> {
    // Next.js's `dev` says it only in an address, in which the report of the fault is written.
    let says = |words: &str| output.contains(words) || output.contains(&words.replace(' ', "%20"));
    let refused = says("binding to a port") && says("Operation not permitted");
    refused.then_some(
        "이 프로그램은 macOS 샌드박스 안에서 서버를 띄우지 못합니다. \
         Next.js라면 --webpack을 붙이세요.",
    )
}
