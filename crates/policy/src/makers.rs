//! The companies whose models a session can use, and where the key of each one goes (ADR 0019).
//!
//! What decides where a request and a key go is a constant here. The sandbox names a maker in the
//! path of its request, and that name is only looked up. Whether the user has chosen a model of it
//! in this session is for the proxy to know.
//!
//! ```
//! use piecrust_policy::makers;
//!
//! let maker = makers::of("MiniMax-M4").ok_or("not in the table")?;
//! assert_eq!((maker.id, maker.host), ("minimax", "api.minimax.io"));
//! assert_eq!(maker.account(), "minimax-api-key");
//! // Its key never goes with a model of another maker.
//! assert!(maker.model("claude-opus-5-5").is_none());
//! # Ok::<(), &str>(())
//! ```

use crate::cost::{MODELS, Model, model, price};
use crate::domain::Host;

/// What the documents call a million tokens may be a little more.
const MILLION: u64 = 1 << 20;

/// What the proxy answers to a request for another maker than the chosen one, before the name of
/// that. It is for the agent: the user reads a line of its own.
pub const NOT_CHOSEN: &str =
    "PieCrust refused this request: the user's present choice is no model of";

/// A company that makes models, and its API.
#[derive(Debug, PartialEq, Eq)]
pub struct Maker {
    /// As pi names it, also in the path of a request.
    pub id: &'static str,
    /// For the user.
    pub name: &'static str,
    /// What the user reads before the name of each of its models.
    pub family: &'static str,
    /// The only host that gets the key. `docs/evidence/m7-model-makers.md` has two sources of the
    /// maker's own for each.
    pub host: &'static str,
    /// Where the same API answers too. No tunnel leads there either.
    pub others: &'static [&'static str],
    /// The one request target.
    pub target: &'static str,
    /// The header of the key, and what comes before the key in it.
    pub key: (&'static str, &'static str),
    /// `anthropic-beta` values that pi sends to it.
    pub betas: &'static [&'static str],
    /// The first event of an answer already says what was read. Otherwise only the last one counts.
    pub begins: bool,
    pub models: &'static [Model],
    /// Whether anybody has used it with a real key. Every list says so until then.
    pub tried: bool,
    pub terms: Terms,
}

/// What the documents of a maker say about what it gets from a user, in the words for the user.
/// `None` is what was not found there, and a user must not read it as a promise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    /// In which country it is worked on and kept.
    pub place: Option<&'static str>,
    pub kept: Option<&'static str>,
    /// Whether models learn from it.
    pub training: Option<&'static str>,
    /// What somebody who writes programs could do without knowing that it is not allowed.
    pub limits: Option<&'static str>,
    /// The documents, and the day they were read.
    pub sources: &'static [&'static str],
    pub read: &'static str,
}

pub static ANTHROPIC: Maker = Maker {
    id: "anthropic",
    name: "Anthropic",
    family: "Claude ",
    host: "api.anthropic.com",
    others: &[],
    target: "/v1/messages?beta=true",
    key: ("x-api-key", ""),
    betas: &crate::llm::BETAS,
    begins: true,
    models: &MODELS,
    tried: true,
    terms: Terms {
        place: Some("보관은 미국, 처리는 여러 나라"),
        kept: Some(
            "30일 안에 지움. Fable과 Mythos, Opus 5.6은 적어도 30일 둠. 사용 정책에 걸린 것은 2년까지, \
             그 점수는 7년까지 둠. 법이 요구하면 더 둘 수 있음",
        ),
        training: Some("쓰지 않음"),
        limits: Some("경쟁하는 제품을 만들거나 경쟁하는 모델을 학습시키는 데 쓸 수 없음"),
        sources: &[
            "platform.claude.com/docs/en/manage-claude/data-residency",
            "privacy.claude.com/en/articles/7996866",
            "support.claude.com/en/articles/15425695",
            "www.anthropic.com/legal/commercial-terms",
        ],
        read: "2026-12-27",
    },
};

/// Writing into its cache costs as much as other input. It counts what the model thinks as output,
/// within `max_tokens`. Its first event counts no input. How many tokens an image has it only says
/// roughly.
pub static MINIMAX: Maker = Maker {
    id: "minimax",
    name: "MiniMax",
    family: "",
    host: "api.minimax.io",
    others: &["api-us.minimax.io"],
    target: "/anthropic/v1/messages?beta=true",
    key: ("authorization", "Bearer "),
    betas: &[],
    begins: false,
    models: &[
        Model {
            image: None,
            window: MILLION,
            ..model("MiniMax-M4", "MiniMax M4", price(800, 800, 50, 3_100))
        },
        Model {
            image: None,
            window: MILLION,
            ..model(
                "MiniMax-M3.1-Flash",
                "MiniMax M3.1 Flash",
                price(150, 150, 15, 600),
            )
        },
    ],
    tried: false,
    terms: Terms {
        place: Some(
            "보관은 미국. 처리를 다른 회사에 맡길 수 있고, 어느 나라에서 하는지는 문서에서 찾지 못함. \
             회사는 싱가포르",
        ),
        kept: Some("기간이 적혀 있지 않음. 필요한 동안 둔다고 함"),
        training: Some("넣은 것과 답을 서비스를 만들고 고치는 데 쓸 수 있다고 함"),
        limits: Some("답을 다른 AI 모델을 고치는 데 쓸 수 없음"),
        sources: &[
            "platform.minimax.io/protocol/privacy-policy",
            "platform.minimax.io/protocol/terms-of-service",
        ],
        read: "2026-12-26",
    },
};

/// No two of them have a model of the same name.
pub static MAKERS: [&Maker; 2] = [&ANTHROPIC, &MINIMAX];

impl Maker {
    /// The name under which the user keeps its key.
    pub fn account(&self) -> String {
        format!("{}-api-key", self.id)
    }

    /// How a list calls its model with this id. pi has names too, but they come from inside, and by
    /// this one the user chooses where the conversation goes.
    pub fn name_of(&self, id: &str) -> Option<String> {
        let model = self.model(id)?;
        let date = id.strip_prefix(model.id)?.trim_start_matches('-');
        let name = format!("{}{}", self.family, model.name);
        Some(match date {
            "" => name,
            date => format!("{name} ({date})"),
        })
    }

    /// Its model with this id, or with this id and the date of a snapshot.
    pub fn model(&self, id: &str) -> Option<&'static Model> {
        let find = |id: &str| self.models.iter().find(|model| model.id == id);
        let undated = || {
            let (id, date) = id.rsplit_once('-')?;
            let is_date = date.len() == 8 && date.bytes().all(|digit| digit.is_ascii_digit());
            find(id).filter(|_| is_date)
        };
        find(id).or_else(undated)
    }
}

/// The maker with this name.
pub fn named(id: &str) -> Option<&'static Maker> {
    MAKERS.into_iter().find(|maker| maker.id == id)
}

/// The maker of the model with this id.
pub fn of(model: &str) -> Option<&'static Maker> {
    MAKERS
        .into_iter()
        .find(|maker| maker.model(model).is_some())
}

/// Whether this is the API of a maker, in any spelling that `Host` reads as its name.
pub(crate) fn has_api_at(host: &Host) -> bool {
    let host = host.to_string();
    let host = host.trim_end_matches('.');
    let at = |maker: &&Maker| maker.host == host || maker.others.contains(&host);
    MAKERS.iter().any(at)
}
