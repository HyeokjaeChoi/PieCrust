//! What a session costs, and what the user chose about that.
//!
//! The session process counts it outside the sandbox and holds the limit there. Nothing here
//! comes from inside, and all of it is an estimate.

use piecrust_policy::cost::{
    FAST, FAST_TIMES, MODELS, Model, PRICES_OF, Price, all_stand_ins, known, stand_ins,
};
use piecrust_policy::makers::{self, MAKERS, advisor};
use serde::{Deserialize, Serialize};

use crate::source::{Source, Sourced};
use crate::status::Order;
use crate::transcript::Text;

/// All amounts are in millionths of a US dollar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cost {
    /// For the whole session.
    pub limit: Option<u64>,
    pub spent: u64,
    /// The most that the requests can cost that still run.
    pub held: u64,
    /// Requests to models whose price is not known.
    pub uncounted: u64,
    /// Answers that broke off, so that their cost is a guess.
    pub guessed: u64,
    /// What the parts got of the limit that this session has started. It does not come back.
    #[serde(default)]
    pub given: u64,
    /// The models that run in fast mode.
    pub fast: Vec<Text>,
    /// Those that may answer when another one refuses.
    pub fallbacks: Vec<Text>,
    /// The agent may ask a stronger model for advice.
    #[serde(default)]
    pub advice: bool,
    /// The model that was asked last, and the one that answered.
    pub last: Option<(Text, Text)>,
    /// Since the user did something last, a request was not sent because it may have cost more than
    /// is left of the limit.
    pub over: bool,
    /// A request waits until others that run no longer hold what is left of the limit. It goes out
    /// by itself then.
    pub busy: bool,
    /// The record of the session cannot be read. No request is sent before the user has set a
    /// limit, or none.
    pub damaged: bool,
    /// The record cannot be written.
    pub unkept: bool,
}

impl Sourced for Cost {
    const SOURCE: Source = Source::Outside;
}

/// A choice that is on or off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switch {
    pub name: String,
    /// All of it in sentences.
    pub about: String,
    /// The same without the prices, for a UI that has room for these in columns.
    pub note: String,
    /// What each price is for, and the price.
    pub prices: Vec<(String, String)>,
    pub on: bool,
    /// Turns it to the other side.
    pub order: Order,
}

/// One part of the panel, the same in every UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub title: &'static str,
    /// What the user has to know to choose.
    pub note: String,
    /// What is good to know besides.
    pub more: &'static str,
    pub switches: Vec<Switch>,
}

impl Cost {
    /// What is wrong, and what the user can do about it.
    pub fn problem(&self) -> Option<&'static str> {
        match (self.damaged, self.unkept, self.over, self.busy) {
            (true, ..) => Some(
                "비용 기록이 손상되어 지금까지 쓴 금액을 모릅니다. 한도를 새로 정하거나 한도 없이 \
                 계속하기를 고를 때까지 모델에 요청을 보내지 않습니다. 비용은 0부터 다시 셉니다.",
            ),
            (false, true, ..) => Some(
                "비용을 디스크에 적지 못했습니다. 디스크에 빈 곳이 있는지 확인하세요. 한도가 \
                 있으면 다시 적을 수 있을 때까지 요청을 보내지 않습니다.",
            ),
            (false, false, true, _) => Some(
                "남은 금액이 모자랄 수 있어 요청을 보내지 않았습니다. 한도를 올리거나 새 세션을 \
                 시작하세요.",
            ),
            (false, false, false, true) => Some(
                "한도까지 남은 금액을 지금 실행 중인 요청이 잡아 두고 있어 다음 요청이 기다립니다. 그 \
                 요청이 끝나면 저절로 보냅니다. 기다리지 않으려면 중단하거나 한도를 올리세요.",
            ),
            (false, false, false, false) => None,
        }
    }

    /// Whether the user has to do something before the next request can be sent.
    pub(crate) fn holds_back(&self) -> bool {
        self.over || self.damaged || (self.unkept && self.limit.is_some())
    }

    /// What the user reads who has a limit and chooses this model, if that may come as a surprise.
    pub fn warning(&self, id: &str) -> Option<String> {
        let left = self.limit?.saturating_sub(self.spent);
        let left = left.saturating_sub(self.given);
        let model = known(id)?;
        if model.price.is_none() {
            return Some(format!(
                "{}의 값을 모릅니다. 그래서 한도가 있는 동안 요청을 보내지 않습니다. models.toml에 값을 \
                 적고 세션을 다시 열거나 한도를 없애세요.",
                model.name
            ));
        }
        let answers = model.least().map(|least| {
            let now = match left > least {
                true => format!(
                    "남은 금액 {}가 그보다 적으면 요청을 보내지 않습니다.",
                    dollars(left)
                ),
                false => format!(
                    "남은 금액이 {}라서 지금은 요청을 보내지 못합니다. 한도를 올리거나 다른 모델을 \
                     고르세요.",
                    dollars(left)
                ),
            };
            let why = match makers::of(id).and_then(|maker| maker.own) {
                Some(_) => "서버가 답의 길이를 제한할 때 생각의 길이도 제한하는지 알 수 없습니다",
                None => "문서에는 답의 길이를 제한하면 생각의 길이도 제한되는지 나와 있지 않습니다",
            };
            format!(
                "{}의 {why}. 그래서 요청마다 가장 긴 답의 비용 {}에 보내는 대화의 비용을 더해 잡아 \
                 둡니다. {now}",
                model.name,
                dollars(least)
            )
        });
        let images = model.image.is_none().then(|| {
            format!(
                "{}의 문서에는 이미지 한 장의 비용이 많아야 얼마인지 나와 있지 않습니다. 그래서 한도가 \
                 있는 동안 이미지가 든 대화를 보내지 않습니다.",
                model.name
            )
        });
        let lines: Vec<String> = answers.into_iter().chain(images).collect();
        (!lines.is_empty()).then(|| lines.join(" "))
    }

    /// What was spent, if it is known. It is an estimate.
    pub fn sum(&self) -> String {
        match self.damaged {
            true => "모릅니다".to_owned(),
            false => format!("약 {}", dollars(self.spent)),
        }
    }

    /// How it stands beside that: what each fact is called, and what it is.
    pub fn facts(&self) -> Vec<(&'static str, String)> {
        if self.damaged {
            return Vec::new();
        }
        let mut facts = Vec::new();
        match self.limit {
            Some(limit) => {
                let left = limit.saturating_sub(self.spent).saturating_sub(self.held);
                let left = left.saturating_sub(self.given);
                facts.extend([("한도", dollars(limit)), ("남은 금액", dollars(left))]);
            }
            None => facts.push(("한도", "없음".to_owned())),
        }
        if self.held > 0 {
            facts.push(("진행 중인 요청", format!("최대 {}", dollars(self.held))));
        }
        if self.given > 0 {
            facts.push(("파트에 나눠 준 금액", dollars(self.given)));
        }
        if self.guessed > 0 {
            facts.push(("어림한 답", format!("{}개", self.guessed)));
        }
        if self.uncounted > 0 {
            facts.push(("가격을 몰라 빠진 요청", format!("{}개", self.uncounted)));
        }
        if let Some((asked, by)) = &self.last {
            let (asked, by) = (name(asked.as_str()), name(by.as_str()));
            let by = match asked == by {
                true => by,
                false => format!("{by} ({asked} 대신)"),
            };
            facts.push(("마지막 답", by));
        }
        facts
    }

    /// What can be turned on, and what that costs.
    pub fn groups(&self) -> [Group; 3] {
        let on = |chosen: &[Text], id: &str| chosen.iter().any(|other| other.as_str() == id);
        let fast = FAST.iter().map(|id| {
            let on = on(&self.fast, id);
            Switch {
                name: name(id),
                about: known(id).map_or_else(String::new, |model| price(model.price, FAST_TIMES)),
                note: String::new(),
                prices: prices(id, FAST_TIMES),
                on,
                order: Order::Fast {
                    model: (*id).to_owned(),
                    on: !on,
                },
            }
        });
        let fallbacks = all_stand_ins().into_iter().rev().map(|id| {
            let on = on(&self.fallbacks, id);
            let asked = MODELS
                .iter()
                .filter(|model| stand_ins(model.id).contains(&id));
            let asked: Vec<&str> = asked.map(|model| model.name).collect();
            let price = known(id).map_or_else(String::new, |model| price(model.price, 1));
            Switch {
                name: name(id),
                about: format!("{} 대신. {price}", asked.join(", ")),
                note: format!("{} 대신", asked.join(", ")),
                prices: prices(id, 1),
                on,
                order: Order::Fallback {
                    model: id.to_owned(),
                    on: !on,
                },
            }
        });
        [
            Group {
                title: "빠른 모드",
                note: format!("최대 2.5배 빠르게 답하고, 가격은 {FAST_TIMES}배입니다."),
                more: "계정에 따라 API가 거절할 수 있습니다.",
                switches: fast.collect(),
            },
            Group {
                title: "거부할 때 대신 답할 모델",
                note: "안전 검사가 답을 거부할 때만 씁니다. 거부한 모델의 비용도 함께 듭니다."
                    .to_owned(),
                more: "API가 바쁘거나 오류가 날 때는 쓰지 않습니다. 답하던 중에 거부하면 pi가 이어받지 \
                       못해 오류로 끝납니다.",
                switches: fallbacks.collect(),
            },
            Group {
                title: "조언",
                note: "에이전트가 어려운 질문을 같은 회사의 더 강한 모델에게 묻습니다. 메시지마다 \
                       세 번까지입니다."
                    .to_owned(),
                more: "에이전트가 고른 글과 파일만 갑니다. 끄면 에이전트에게 이 도구가 없습니다.",
                switches: vec![Switch {
                    name: "더 강한 모델에게 조언받기".to_owned(),
                    about: advice(),
                    note: format!(
                        "글과 파일 {}만 토큰, 답 {}천 토큰인 질문 하나의 비용입니다. 비용 한도에 \
                         들어갑니다.",
                        QUESTION / 10_000,
                        ANSWER / 1_000
                    ),
                    prices: advisors()
                        .map(|(by, asked, costs)| {
                            (format!("{by} → {asked}"), format!("약 {costs}"))
                        })
                        .collect(),
                    on: self.advice,
                    order: Order::Advice(!self.advice),
                }],
            },
        ]
    }

    /// What is true of all numbers here.
    pub fn note() -> String {
        format!(
            "{PRICES_OF} API 문서의 가격으로 샌드박스 밖에서 셈한 추정이고, 청구액과 다를 수 \
             있습니다. 비용을 알 수 없는 답은 어림해서 더합니다. 한도는 세션 전체의 금액입니다. 계정 \
             전체의 한도는 각 제공사의 콘솔에서 정하세요."
        )
    }
}

/// Tokens of a question with some files, and of an answer that was thought about: an example.
const QUESTION: u64 = 20_000;
const ANSWER: u64 = 4_000;

/// Who asks for advice, whom they ask, and what one question costs then.
fn advisors() -> impl Iterator<Item = (String, &'static str, String)> {
    let models = || MAKERS.iter().flat_map(|maker| maker.models);
    models().filter_map(move |asked| {
        let by = |model: &&Model| advisor(model.id) == Some(asked);
        let mut by: Vec<_> = models()
            .filter(by)
            .map(|model| family(model.name))
            .collect();
        by.dedup();
        let price = asked.price?;
        let costs = QUESTION * price.input + ANSWER * price.output;
        let costs = dollars(costs.div_ceil(1_000));
        (!by.is_empty()).then(|| (by.join(", "), asked.name, costs))
    })
}

fn advice() -> String {
    let asked = advisors().map(|(by, asked, costs)| format!("{by}: {asked}에게 약 {costs}."));
    let asked: Vec<_> = asked.collect();
    format!(
        "질문 하나의 비용(글과 파일 {QUESTION} 토큰, 답 {ANSWER} 토큰일 때): {} 비용 한도에 들어갑니다.",
        asked.join(" ")
    )
}

/// The name without its version.
fn family(name: &str) -> &str {
    name.rsplit_once(' ').map_or(name, |(family, _)| family)
}

/// Beside a model that runs in fast mode.
pub fn fast() -> String {
    format!("빠른 모드, 가격 {FAST_TIMES}배")
}

fn price(price: Option<Price>, times: u64) -> String {
    let Some(price) = price else {
        return "값을 모름".to_owned();
    };
    let [input, output] = each(price, times);
    format!("100만 토큰에 입력 {input}, 출력 {output}")
}

/// Of a million tokens, sent and received.
fn prices(id: &str, times: u64) -> Vec<(String, String)> {
    let price = known(id).and_then(|model| model.price);
    let amounts = price.map_or_else(|| ["모름", "모름"].map(str::to_owned), |it| each(it, times));
    let names = ["입력", "출력"].map(str::to_owned);
    names.into_iter().zip(amounts).collect()
}

fn each(price: Price, times: u64) -> [String; 2] {
    // It is in thousandths of a dollar.
    [price.input, price.output].map(|amount| dollars(amount * times * 1_000))
}

/// The name of a model for the user, or else its id.
pub fn name(id: &str) -> String {
    known(id).map_or(id, |model| model.name).to_owned()
}

/// The name of a model that is written as `maker/id`, if it is a known one of this maker.
pub fn of_maker(written: &str) -> Option<&'static str> {
    let (maker, id) = written.split_once('/')?;
    let known = known(id)?;
    (makers::of(id)?.id == maker).then_some(known.name)
}

/// `$1.50`, and more digits for what is less than a cent.
pub fn dollars(amount: u64) -> String {
    let digits = if (1..10_000).contains(&amount) { 4 } else { 2 };
    // Up to here all digits are exact, and beyond it nobody counts cents.
    #[expect(clippy::cast_precision_loss, reason = "for the eye")]
    let dollars = amount as f64 / 1e6;
    format!("${dollars:.digits$}")
}

/// An amount that the user has written, with or without a `$`.
pub fn amount(written: &str) -> Option<u64> {
    let written = written.trim();
    let dollars: f64 = written
        .strip_prefix('$')
        .unwrap_or(written)
        .trim()
        .parse()
        .ok()?;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "between 0 and 1e15"
    )]
    (0.0..=1e9)
        .contains(&dollars)
        .then(|| (dollars * 1e6).round() as u64)
}
