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

/// Whom a weaker model of the same maker can ask for advice, the weaker ones first (ADR 0024). An
/// older model can cost more than a newer one that is stronger, so they are named here, and the
/// price only tells which of them are above the one that asks. Opus 5.6 is newer than Opus 5.5 and
/// costs the same, but it is not in the list of pi 1.10.0: the user cannot choose it, and pi would
/// ask it with the settings of another model. It takes the place of Opus 5.5 with a pi that has it.
const ADVISORS: [&str; 3] = ["claude-opus-5-5", "claude-fable-5-2", "MiniMax-M4"];

/// The model that gives advice to this one. It is of the same maker, so what goes there goes to
/// nobody whom the user has not chosen. `None` if there is no stronger one.
pub fn advisor(of: &str) -> Option<&'static Model> {
    let maker = self::of(of)?;
    let own = maker.model(of)?;
    ADVISORS
        .iter()
        .filter_map(|id| maker.model(id))
        .find(|advisor| advisor.price.output > own.price.output)
}

/// Whether this is the API of a maker, in any spelling that `Host` reads as its name.
pub(crate) fn has_api_at(host: &Host) -> bool {
    let host = host.to_string();
    let host = host.trim_end_matches('.');
    let at = |maker: &&Maker| maker.host == host || maker.others.contains(&host);
    MAKERS.iter().any(at)
}
