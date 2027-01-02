//! What the LLM API costs a session, and the limit that the user set for it.
//!
//! Everything inside the sandbox can call the LLM route itself, so only this side counts, from the
//! usage that the API reports. A request is sent when the most that it can cost still fits in the
//! limit, and that much is held until its real cost is known. So requests that run at the same time
//! cannot pass the limit together. The API ends an answer at `max_tokens`, which is lowered to what
//! the rest of the limit pays: a running answer never has to be cut from here.
//!
//! It is an estimate. The prices are those of [`PRICES_OF`], and what an answer costs that was cut
//! off before its end is a guess ([`End::Cut`]).
//!
//! All money is in millionths of a US dollar, rounded up for each request.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;
use std::hash::RandomState;
use std::time::Duration;

use crate::makers;

/// When the prices were read in the documentation of the API.
pub const PRICES_OF: &str = "2026-12-25";

/// A token is never less than one byte of text. An image is at most 4,784 tokens for Claude.
const IMAGE: u64 = 5_000;
/// What the API adds to a request by itself, for example to explain the tools.
const ADDED: u64 = 1_000;
/// Another model may count more tokens for the same text: this many for each two.
const OTHER_MODEL: u64 = 3;
/// An answer that could not get this long is not begun, unless the request wants less.
const LEAST: u64 = 8_192;
/// Tokens that a model writes in a second at the most. Fast mode writes up to 2.5 times as many.
const RATE: u64 = 250;
/// How many answers in [`CUT_TIME`] may be cut off by something else than the user, before the
/// next ones count in full.
const CUTS: usize = 3;
const CUT_TIME: Duration = Duration::from_secs(60 * 60);
/// What the API asks for one web search, in billionths of a dollar: 10 dollars for 1,000. The tokens of
/// the results come on top. One that fails costs nothing.
const SEARCH: u64 = 10_000_000;
/// Tokens cost this many times as much, over this, where the settings of the user's account bind the
/// work to one country. No request says so, only the answer.
const BOUND: (u64, u64) = (11, 10);
/// Beginnings of conversations whose number of tokens is remembered.
const COUNTED: usize = 64;

/// In thousandths of a dollar for a million tokens, so in billionths of a dollar for one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Price {
    pub input: u64,
    /// Into the cache for five minutes. The LLM route lets no other kind through.
    pub write: u64,
    pub read: u64,
    pub output: u64,
}

pub(crate) const fn price(input: u64, write: u64, read: u64, output: u64) -> Price {
    Price {
        input,
        write,
        read,
        output,
    }
}

/// A model of a maker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    /// `None` if the user has not written down what a model of their own server costs.
    pub price: Option<Price>,
    /// The most tokens that one image has, 0 for a model that gets none. `None` if its maker does not
    /// say.
    pub image: Option<u64>,
    /// The most tokens that it can read.
    pub window: u64,
    /// The longest answer, if the documents do not say that the number in the request bounds what
    /// the model thinks too. Otherwise 0.
    pub longest: u64,
    /// Whether the user's account can bind its work to one country, for more money.
    pub binds: bool,
    /// With more tokens of input than this, the whole request costs that.
    pub long: Option<(u64, Price)>,
    /// Behind a router: the one place where it may be served, by the router's name for it.
    pub server: Option<&'static str>,
}

impl Model {
    /// What is held for each request, however short it is, if nothing in it bounds the answer.
    pub fn least(&self) -> Option<u64> {
        let answer = self.longest.saturating_mul(self.price?.output);
        (answer > 0).then(|| answer.div_ceil(1_000))
    }
}

pub(crate) const fn model(id: &'static str, name: &'static str, price: Price) -> Model {
    Model {
        id,
        name,
        price: Some(price),
        image: Some(IMAGE),
        window: u64::MAX,
        longest: 0,
        binds: false,
        long: None,
        server: None,
    }
}

/// One of Anthropic since 4.6.
const fn binds(id: &'static str, name: &'static str, price: Price) -> Model {
    Model {
        binds: true,
        ..model(id, name, price)
    }
}

/// Those of Anthropic that pi offers, and those that may answer.
pub const MODELS: [Model; 19] = [
    binds(
        "claude-fable-5-2",
        "Fable 5.2",
        price(8_000, 10_000, 200, 40_000),
    ),
    binds(
        "claude-mythos-5-2",
        "Mythos 5.2",
        price(8_000, 10_000, 200, 40_000),
    ),
    binds(
        "claude-fable-5-1",
        "Fable 5.1",
        price(10_000, 12_500, 250, 50_000),
    ),
    binds(
        "claude-mythos-5-1",
        "Mythos 5.1",
        price(10_000, 12_500, 250, 50_000),
    ),
    binds(
        "claude-fable-5",
        "Fable 5",
        price(10_000, 12_500, 1_000, 50_000),
    ),
    binds(
        "claude-mythos-5",
        "Mythos 5",
        price(10_000, 12_500, 1_000, 50_000),
    ),
    binds(
        "claude-opus-5-6",
        "Opus 5.6",
        price(4_000, 5_000, 200, 20_000),
    ),
    binds(
        "claude-opus-5-5",
        "Opus 5.5",
        price(4_000, 5_000, 200, 20_000),
    ),
    binds("claude-opus-5", "Opus 5", price(5_000, 6_250, 500, 25_000)),
    binds(
        "claude-opus-4-8",
        "Opus 4.8",
        price(5_000, 6_250, 500, 25_000),
    ),
    binds(
        "claude-opus-4-7",
        "Opus 4.7",
        price(5_000, 6_250, 500, 25_000),
    ),
    binds(
        "claude-opus-4-6",
        "Opus 4.6",
        price(5_000, 6_250, 500, 25_000),
    ),
    model(
        "claude-opus-4-5",
        "Opus 4.5",
        price(5_000, 6_250, 500, 25_000),
    ),
    binds(
        "claude-sonnet-5-6",
        "Sonnet 5.6",
        price(2_000, 2_500, 100, 10_000),
    ),
    binds(
        "claude-sonnet-5-5",
        "Sonnet 5.5",
        price(2_000, 2_500, 100, 10_000),
    ),
    binds(
        "claude-sonnet-5",
        "Sonnet 5",
        price(2_000, 2_500, 200, 10_000),
    ),
    binds(
        "claude-sonnet-4-6",
        "Sonnet 4.6",
        price(3_000, 3_750, 300, 15_000),
    ),
    Model {
        long: Some((100_000, price(500, 625, 50, 2_500))),
        ..binds("claude-haiku-5-5", "Haiku 5.5", price(100, 125, 10, 500))
    },
    model(
        "claude-haiku-4-5",
        "Haiku 4.5",
        price(1_000, 1_250, 100, 5_000),
    ),
];

/// The models of pi that have fast mode, and how many times it costs what they cost otherwise.
pub const FAST: [&str; 2] = ["claude-fable-5-2", "claude-opus-5-5"];
pub const FAST_TIMES: u64 = 2;

/// Which models the API lets answer in the place of another one, in the order in which it asks
/// them. Only those that take what pi sends to the first: Sonnet 5 takes no `system` message inside
/// a conversation, so it stands in for none.
const FALLBACKS: [(&str, &[&str]); 5] = [
    (
        "claude-fable-5-2",
        &["claude-fable-5-1", "claude-opus-5", "claude-opus-4-8"],
    ),
    ("claude-fable-5-1", &["claude-opus-5", "claude-opus-4-8"]),
    ("claude-fable-5", &["claude-opus-5", "claude-opus-4-8"]),
    ("claude-opus-5-5", &["claude-opus-5", "claude-opus-4-8"]),
    ("claude-opus-5", &["claude-opus-4-8"]),
];

/// The model with this id, or with this id and the date of a snapshot.
pub fn known(id: &str) -> Option<&'static Model> {
    makers::of(id)?.model(id)
}

/// Whether both name the same model.
pub fn same(one: &str, other: &str) -> bool {
    one == other || known(one).is_some_and(|model| known(other) == Some(model))
}

/// The models that may answer instead of this one, if the user lets them.
pub fn stand_ins(id: &str) -> &'static [&'static str] {
    let found = FALLBACKS.iter().find(|(asked, _)| *asked == id);
    found.map_or(&[], |(_, instead)| instead)
}

/// All that can be chosen to answer instead of another one.
pub fn all_stand_ins() -> BTreeSet<&'static str> {
    let all = FALLBACKS.iter().flat_map(|(_, instead)| instead.iter());
    all.copied().collect()
}

/// Tokens of one attempt of one model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tokens {
    pub input: u64,
    pub write: u64,
    pub read: u64,
    pub output: u64,
    /// Web searches that the model has made in the API.
    pub searches: u64,
    /// The API says that it worked wherever it had room, which has the usual price. As long as it has
    /// not said so, the higher one counts.
    pub everywhere: bool,
}

impl Tokens {
    pub(crate) fn prompt(&self) -> u64 {
        self.input
            .saturating_add(self.write)
            .saturating_add(self.read)
    }
}

/// `None` for a model without a price.
fn cost(model: &str, fast: bool, tokens: &Tokens) -> Option<u64> {
    let known = known(model)?;
    let long = known.long.filter(|(most, _)| tokens.prompt() > *most);
    let price = long.map_or(known.price, |(_, price)| Some(price))?;
    let times = if fast { FAST_TIMES } else { 1 };
    let parts = [
        (tokens.input, price.input),
        (tokens.write, price.write),
        (tokens.read, price.read),
        (tokens.output, price.output),
    ];
    let billionths = parts.iter().fold(0_u64, |sum, (tokens, price)| {
        sum.saturating_add(tokens.saturating_mul(price * times))
    });
    let billionths = match known.binds && !tokens.everywhere {
        true => billionths.saturating_mul(BOUND.0).div_ceil(BOUND.1),
        false => billionths,
    };
    let searches = tokens.searches.saturating_mul(SEARCH);
    Some(billionths.saturating_add(searches).div_ceil(1_000))
}

/// What the user chose for the requests of a session. Nothing inside can say it, and what a
/// request says about it is not sent on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    /// These run in fast mode, of [`FAST`].
    pub fast: BTreeSet<&'static str>,
    /// These may answer where the API lets them, of [`all_stand_ins`].
    pub fallbacks: BTreeSet<&'static str>,
    /// The agent may ask [`advisor`](makers::advisor) of its model. No request says that it is
    /// one for advice, so the harness is only not given the tool, and no request is refused.
    pub advice: bool,
}

impl Choices {
    /// From names that were kept. A name that this version does not offer any more is left out.
    pub fn of<'a>(
        fast: impl IntoIterator<Item = &'a str>,
        fallbacks: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        let mut choices = Self::default();
        fast.into_iter()
            .for_each(|id| choices.switch_fast(id, true));
        let fallbacks = fallbacks.into_iter();
        fallbacks.for_each(|id| choices.switch_fallback(id, true));
        choices
    }

    pub fn switch_fast(&mut self, id: &str, on: bool) {
        switch(&mut self.fast, FAST, id, on);
    }

    pub fn switch_fallback(&mut self, id: &str, on: bool) {
        switch(&mut self.fallbacks, all_stand_ins(), id, on);
    }
}

fn switch(
    chosen: &mut BTreeSet<&'static str>,
    offered: impl IntoIterator<Item = &'static str>,
    id: &str,
    on: bool,
) {
    if let Some(id) = offered.into_iter().find(|offered| *offered == id) {
        match on {
            true => chosen.insert(id),
            false => chosen.remove(id),
        };
    }
}

/// How the requests are written and recognized.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    pub choices: Choices,
    /// Code inside must not be able to make two beginnings look the same.
    pub(crate) keys: RandomState,
}

/// What a checked request can cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) model: String,
    pub(crate) fast: bool,
    pub(crate) fallbacks: Vec<&'static str>,
    pub(crate) max_tokens: u64,
    /// Of thinking. `max_tokens` has to be more than that.
    pub(crate) budget: u64,
    /// What comes before the messages, and then each message.
    pub(crate) parts: Vec<Part>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Part {
    /// Of the request up to the end of this part.
    pub(crate) mark: u64,
    /// The most tokens that it can have.
    pub(crate) most: u64,
    /// It has an image, and nobody says how many tokens that can be.
    pub(crate) unbounded: bool,
}

/// What is held for a request that was sent. It must go back to [`Ledger::settle`].
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub struct Hold {
    /// The model that was asked, and those that may answer instead.
    chain: Vec<(String, u64)>,
    fast: bool,
    amount: u64,
    pub(crate) max_tokens: u64,
    pub(crate) fallbacks: usize,
    /// How many times it may search.
    searches: u64,
    mark: Option<u64>,
    /// For an image, whether `amount` is the most that it can cost. It is an estimate if not.
    image: Option<bool>,
}

impl Hold {
    /// The model that the request names.
    pub fn asked(&self) -> &str {
        self.chain.first().map_or("", |(model, _)| model)
    }

    /// Those that may answer instead.
    pub fn instead(&self) -> impl Iterator<Item = &str> {
        self.chain.iter().skip(1).map(|(model, _)| model.as_str())
    }

    /// The most that the request may cost.
    pub fn amount(&self) -> u64 {
        self.amount
    }
}

/// Why a request is not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotSent {
    /// It may cost `needs`, and `left` is left of the limit.
    Limit { needs: u64, left: u64 },
    /// It may cost `needs`, and would fit if no other request ran.
    Busy { needs: u64 },
    /// Its model has no price here, so no limit can hold.
    Unpriced,
    /// It has an image that was not counted yet, and the maker of its model does not say how many
    /// tokens an image can be, so no limit can hold.
    Image,
    /// It asks for a new image, and the documents of its maker only estimate what one costs, so no
    /// limit can hold.
    Estimated,
    /// What was spent is not known, and the user has not said how to go on.
    Damaged,
    /// The cost could not be written down.
    NotKept,
}

/// For whoever sent the request, inside. pi must not try again by itself, except after
/// [`Busy`](Self::Busy): it goes by these words.
impl fmt::Display for NotSent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Limit { .. } => {
                "out of budget: this request may cost more than is left of the user's limit for \
                 the session. Only the user can raise it"
            }
            Self::Busy { .. } => {
                "rate limit: the rest of the user's limit for the session is held for requests \
                 that still run"
            }
            Self::Unpriced => {
                "out of budget: the user set a limit for the session, and this model has no known \
                 price"
            }
            Self::Image => {
                "out of budget: the user set a limit for the session, and nobody knows how much \
                 an image can cost with this model"
            }
            Self::Estimated => {
                "out of budget: the user set a limit for the session, and the documents of the \
                 company that makes the images give no upper bound for what one costs. The user \
                 can let xAI make them, whose price is fixed, or take the limit away"
            }
            Self::Damaged => {
                "out of budget: the record of what the session has cost is damaged, and only the \
                 user can say how to go on"
            }
            Self::NotKept => {
                "out of budget: what this request costs cannot be written down, and the user set \
                 a limit for the session"
            }
        })
    }
}

/// How a request ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The API gave no answer that costs anything.
    Free,
    /// The API refused the request, and its maker may take this much all the same. It is less
    /// than what is held for a request there.
    Fee(u64),
    /// The usage of every attempt, by the model that made it.
    Counted(Vec<(String, Tokens)>),
    /// The cost of an image, in millionths of a dollar.
    Paid(u64),
    /// The answer came to its end, and does not say what it costs in a form that is read here.
    Unsaid,
    /// The answer was cut off, and the API had not said yet what it costs. Whether it goes on
    /// writing for nobody is not documented.
    Cut {
        /// Who answered, and with what input, if the answer had begun.
        by: Option<String>,
        begun: Option<Tokens>,
        /// Since the request was sent.
        after: Duration,
        /// The user stopped the work. Nothing inside can say that.
        by_user: bool,
    },
}

/// What has to outlive the process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Kept {
    pub limit: Option<u64>,
    /// With what is held, so that a process that is killed has counted too much and not too little.
    pub spent: u64,
    /// Requests to models without a price.
    pub uncounted: u64,
    /// Answers that did not say what they cost.
    pub guessed: u64,
    pub choices: Choices,
    /// When answers were cut off by something else than the user, of those that were guessed last.
    pub cuts: Vec<Duration>,
    /// What other sessions got of the limit, each as a limit of its own. It does not come back.
    pub given: u64,
}

#[derive(Debug, Default)]
pub struct Ledger {
    limit: Option<u64>,
    spent: u64,
    held: u64,
    uncounted: u64,
    guessed: u64,
    damaged: bool,
    rules: Rules,
    /// How many tokens the API has counted for what begins like this, the last one last.
    counted: VecDeque<(u64, u64)>,
    cuts: VecDeque<Duration>,
    given: u64,
}

/// What a share of the limit is rounded down to.
const CENT: u64 = 10_000;

impl Ledger {
    pub fn new(kept: Kept) -> Self {
        Self {
            limit: kept.limit,
            spent: kept.spent,
            uncounted: kept.uncounted,
            guessed: kept.guessed,
            cuts: kept.cuts.into(),
            given: kept.given,
            rules: Rules {
                choices: kept.choices,
                ..Rules::default()
            },
            ..Self::default()
        }
    }

    /// Of a session whose record cannot be read. Nothing is sent before [`set_limit`](Self::set_limit).
    pub fn damaged() -> Self {
        Self {
            damaged: true,
            ..Self::default()
        }
    }

    pub fn is_damaged(&self) -> bool {
        self.damaged
    }

    pub fn kept(&self) -> Kept {
        Kept {
            limit: self.limit,
            spent: self.spent.saturating_add(self.held),
            uncounted: self.uncounted,
            guessed: self.guessed,
            choices: self.rules.choices.clone(),
            cuts: self.cuts.iter().copied().collect(),
            given: self.given,
        }
    }

    pub fn spent(&self) -> u64 {
        self.spent
    }

    /// For requests that still run.
    pub fn held(&self) -> u64 {
        self.held
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    pub fn choices(&mut self) -> &mut Choices {
        &mut self.rules.choices
    }

    /// For the whole session, what was spent already included. `None` is no limit.
    pub fn set_limit(&mut self, limit: Option<u64>) {
        self.limit = limit;
        self.damaged = false;
    }

    /// Of the limit, without looking at what is held. `None` is no limit.
    fn left(&self) -> Option<u64> {
        let left = self.limit?.saturating_sub(self.spent);
        Some(left.saturating_sub(self.given))
    }

    /// What this session and each of so many others get, if what is left is divided equally now.
    /// `None` without a limit. Nobody gets less than a cent: then there is nothing to divide.
    pub fn share(&self, others: u64) -> Result<Option<u64>, NotSent> {
        if self.damaged {
            return Err(NotSent::Damaged);
        }
        let Some(left) = self.left() else {
            return Ok(None);
        };
        let left = left.saturating_sub(self.held);
        let all = others.saturating_add(1);
        match left / all / CENT * CENT {
            0 => Err(NotSent::Limit {
                needs: all.saturating_mul(CENT),
                left,
            }),
            share => Ok(Some(share)),
        }
    }

    /// Takes this much out of what is left, for the limit of another session.
    pub fn give(&mut self, amount: u64) -> Result<(), NotSent> {
        if self.damaged {
            return Err(NotSent::Damaged);
        }
        if let Some(left) = self.left() {
            let left = left.saturating_sub(self.held);
            if amount > left {
                let needs = amount;
                return Err(NotSent::Limit { needs, left });
            }
        }
        self.given = self.given.saturating_add(amount);
        Ok(())
    }

    /// The other session was not made after all.
    pub fn take_back(&mut self, amount: u64) {
        self.given = self.given.saturating_sub(amount);
    }

    /// What the input can have at the most for the model that is asked, and whether an image in it
    /// has no other bound than that.
    fn most(&self, ask: &Ask) -> (u64, bool) {
        let sum = |parts: &mut dyn Iterator<Item = &Part>| {
            parts.fold((ADDED, false), |(sum, unbounded), part| {
                (sum.saturating_add(part.most), unbounded | part.unbounded)
            })
        };
        let (all, unbounded) = sum(&mut ask.parts.iter());
        // The longest beginning that the API has counted.
        let known = ask.parts.iter().enumerate().rev().find_map(|(at, part)| {
            let counted = self.counted.iter().rev();
            let tokens = counted
                .filter(|(mark, _)| *mark == part.mark)
                .map(|(_, tokens)| *tokens)
                .next()?;
            let (rest, unbounded) = sum(&mut ask.parts.iter().skip(at + 1));
            Some((tokens.saturating_add(rest).min(all), unbounded))
        });
        let (most, unbounded) = known.unwrap_or((all, unbounded));
        let window = self::known(&ask.model).map_or(u64::MAX, |model| model.window);
        (most.min(window), unbounded)
    }

    /// Whether the request may be sent, and with how many `max_tokens` and `fallbacks`.
    pub(crate) fn admit(&mut self, ask: &Ask) -> Result<Hold, NotSent> {
        if self.damaged {
            return Err(NotSent::Damaged);
        }
        let (most, unbounded) = self.most(ask);
        if unbounded && self.limit.is_some() {
            return Err(NotSent::Image);
        }
        let input = std::iter::once((ask.model.clone(), most)).chain(
            ask.fallbacks
                .iter()
                .map(|id| ((*id).to_owned(), by_another(most))),
        );
        let input: Vec<(String, u64)> = input.collect();
        let mut hold = Hold {
            chain: input,
            fast: ask.fast,
            amount: 0,
            max_tokens: ask.max_tokens,
            fallbacks: ask.fallbacks.len(),
            searches: 0,
            mark: ask.parts.last().map(|part| part.mark),
            image: None,
        };
        let Some(left) = self.left() else {
            // What has no price is counted at once, for the same reason as the rest is held.
            match hold.most(ask.max_tokens) {
                Some(amount) => hold.amount = amount,
                None => self.uncounted = self.uncounted.saturating_add(1),
            }
            self.held = self.held.saturating_add(hold.amount);
            return Ok(hold);
        };
        let free = left.saturating_sub(self.held);
        let least = LEAST.max(ask.budget.saturating_add(1_024));
        let least = least.min(ask.max_tokens);
        // Rather without the last of the other models than not at all.
        for models in (1..=hold.chain.len()).rev() {
            hold.chain.truncate(models);
            hold.fallbacks = models - 1;
            let needs = hold.most(least).ok_or(NotSent::Unpriced)?;
            if needs <= free {
                break;
            }
            if models == 1 {
                return Err(match needs <= left {
                    true => NotSent::Busy { needs },
                    false => NotSent::Limit { needs, left },
                });
            }
        }
        // Half of what is free goes to the answer, so that something is left for a request beside
        // it.
        let input = hold.most(0).ok_or(NotSent::Unpriced)?;
        let half = free.saturating_sub(input) / 2;
        let thousand = hold.most(1_000).ok_or(NotSent::Unpriced)?;
        let thousand = thousand.saturating_sub(input).max(1);
        let pays = half.saturating_mul(1_000) / thousand;
        hold.max_tokens = pays.max(least).min(ask.max_tokens);
        hold.amount = hold.most(hold.max_tokens).ok_or(NotSent::Unpriced)?;
        self.held = self.held.saturating_add(hold.amount);
        Ok(hold)
    }

    /// Whether a request may be sent that searches the web once, reads this many tokens and writes
    /// that many. It is written here, so there is nothing to lower.
    pub(crate) fn admit_search(
        &mut self,
        model: &str,
        input: u64,
        output: u64,
    ) -> Result<Hold, NotSent> {
        if self.damaged {
            return Err(NotSent::Damaged);
        }
        let mut hold = Hold {
            chain: vec![(model.to_owned(), input)],
            fast: false,
            amount: 0,
            max_tokens: output,
            fallbacks: 0,
            searches: 1,
            mark: None,
            image: None,
        };
        hold.amount = hold.most(output).ok_or(NotSent::Unpriced)?;
        self.hold(hold)
    }

    /// Whether a request for one image of this maker may be sent. `amount` is the most that
    /// it can cost if it `bounds` that, or else an estimate.
    pub(crate) fn admit_image(
        &mut self,
        maker: &str,
        amount: u64,
        bounds: bool,
    ) -> Result<Hold, NotSent> {
        if self.damaged {
            return Err(NotSent::Damaged);
        }
        if self.limit.is_some() && !bounds {
            return Err(NotSent::Estimated);
        }
        self.hold(Hold {
            chain: vec![(maker.to_owned(), 0)],
            fast: false,
            amount,
            max_tokens: 0,
            fallbacks: 0,
            searches: 0,
            mark: None,
            image: Some(bounds),
        })
    }

    /// Holds all of it or nothing.
    fn hold(&mut self, hold: Hold) -> Result<Hold, NotSent> {
        let needs = hold.amount;
        if let Some(left) = self.left() {
            if needs > left {
                return Err(NotSent::Limit { needs, left });
            }
            if needs > left.saturating_sub(self.held) {
                return Err(NotSent::Busy { needs });
            }
        }
        self.held = self.held.saturating_add(needs);
        Ok(hold)
    }

    /// `now` is of a clock that is the same for every process of the session. True if the answer was
    /// cut off and counts in full, because there were too many like that.
    pub fn settle(&mut self, hold: Hold, end: End, now: Duration) -> bool {
        self.held = self.held.saturating_sub(hold.amount);
        if hold.most(hold.max_tokens).is_none() {
            self.uncounted = self.uncounted.saturating_sub(1);
        }
        let known = match &end {
            End::Free | End::Unsaid | End::Paid(_) | End::Fee(_) => None,
            End::Counted(attempts) => attempts.first().map(|(model, tokens)| (model, tokens)),
            End::Cut { by, begun, .. } => {
                let begins = makers::of(hold.asked()).is_some_and(|maker| maker.way.begins());
                begins.then_some(by.as_ref().zip(begun.as_ref())).flatten()
            }
        };
        if let (Some((model, tokens)), Some(mark)) = (known, hold.mark)
            && same(model, hold.asked())
        {
            self.counted.retain(|(other, _)| *other != mark);
            self.counted.push_back((mark, tokens.prompt()));
            if self.counted.len() > COUNTED {
                self.counted.pop_front();
            }
        }
        let mut in_full = false;
        let cost = match end {
            End::Free => return false,
            End::Fee(fee) => {
                self.guessed = self.guessed.saturating_add(1);
                Some(fee)
            }
            End::Counted(attempts) => hold.counted(&attempts),
            End::Paid(cost) => Some(cost),
            // An estimate is not counted as if it was the cost.
            End::Unsaid if hold.image == Some(false) => None,
            End::Unsaid => {
                self.guessed = self.guessed.saturating_add(1);
                hold.most(hold.max_tokens)
            }
            End::Cut {
                by,
                begun,
                after,
                by_user,
            } => {
                self.guessed = self.guessed.saturating_add(1);
                in_full = !by_user && self.limit.is_some() && !self.may_guess(now);
                match in_full {
                    true => hold.most(hold.max_tokens),
                    false => hold.guess(by.as_deref(), begun, after),
                }
            }
        };
        match cost {
            Some(cost) => self.spent = self.spent.saturating_add(cost),
            None => self.uncounted = self.uncounted.saturating_add(1),
        }
        in_full
    }

    /// Whether what an answer costs that something inside has cut off is guessed. If the API writes
    /// on for nobody, a guess is too low, so there are only a few of them.
    fn may_guess(&mut self, now: Duration) -> bool {
        self.cuts.retain(|cut| now.saturating_sub(*cut) < CUT_TIME);
        let few = self.cuts.len() < CUTS;
        if few {
            self.cuts.push_back(now);
        }
        few
    }
}

/// The most tokens that another model counts for a text of so many.
fn by_another(tokens: u64) -> u64 {
    tokens.saturating_mul(OTHER_MODEL).div_ceil(2)
}

impl Hold {
    /// The most that it can cost with this many `max_tokens`: every model answers as long as it may
    /// and only then refuses. The next one reads the request and all of these answers, and writes
    /// it to the cache. `None` if one has no price.
    fn most(&self, max_tokens: u64) -> Option<u64> {
        if self.image.is_some() {
            return Some(self.amount);
        }
        let mut chain = self.chain.iter().zip(0_u64..);
        chain.try_fold(0_u64, |sum, ((model, input), before)| {
            let answers = by_another(before.saturating_mul(max_tokens));
            let tokens = Tokens {
                write: input.saturating_add(answers),
                output: max_tokens,
                searches: self.searches,
                ..Tokens::default()
            };
            Some(sum.saturating_add(self.cost(model, &tokens)?))
        })
    }

    /// Only the model that was asked runs in fast mode. A model that nobody has asked, which only
    /// the API can name, costs what the dearest of the others does.
    fn cost(&self, model: &str, tokens: &Tokens) -> Option<u64> {
        let of = |model: &str| cost(model, self.fast && same(model, self.asked()), tokens);
        let others = || self.chain.iter().filter_map(|(model, _)| of(model)).max();
        of(model).or_else(others)
    }

    fn counted(&self, attempts: &[(String, Tokens)]) -> Option<u64> {
        attempts.iter().try_fold(0_u64, |sum, (model, tokens)| {
            Some(sum.saturating_add(self.cost(model, tokens)?))
        })
    }

    fn guess(&self, by: Option<&str>, begun: Option<Tokens>, after: Duration) -> Option<u64> {
        let rate = if self.fast { RATE * 5 / 2 } else { RATE };
        let millis = u64::try_from(after.as_millis()).unwrap_or(u64::MAX);
        let written = millis.saturating_mul(rate).div_ceil(1_000);
        let written = written.min(self.max_tokens);
        let answers = by.unwrap_or(self.asked());
        // Those before it have read the request too.
        let mut before = self
            .chain
            .iter()
            .take_while(|(model, _)| !same(model, answers));
        let before = before.try_fold(0_u64, |sum, (model, input)| {
            let tokens = Tokens {
                write: *input,
                ..Tokens::default()
            };
            Some(sum.saturating_add(self.cost(model, &tokens)?))
        })?;
        let input = self.chain.iter().find(|(model, _)| same(model, answers));
        let tokens = begun.unwrap_or(Tokens {
            write: input.map_or(0, |(_, input)| *input),
            ..Tokens::default()
        });
        let tokens = Tokens {
            output: written.max(tokens.output),
            ..tokens
        };
        Some(before.saturating_add(self.cost(answers, &tokens)?))
    }
}
