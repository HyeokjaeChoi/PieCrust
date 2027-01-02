//! What a session costs, and what the user is told of that.

#[cfg(unix)]
mod record;

use std::collections::BTreeSet;

use piecrust_core::Text;
use piecrust_core::cost::{Cost, dollars, name};
use piecrust_core::status::Order;
use piecrust_policy::cost::{Ledger, NotSent, known};
use piecrust_policy::llm::shown;
use piecrust_proxy::{Account, News, Spending};
use tokio::sync::{mpsc, watch};

#[cfg(unix)]
pub(crate) use record::{costs, hand_on};

/// What the session costs, for whoever runs it. All of it is known out here.
#[derive(Debug)]
pub struct Costs {
    spending: Spending,
    account: watch::Receiver<Account>,
    news: mpsc::Receiver<News>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CostNews {
    /// The numbers are others than before: [`Costs::now`].
    Changed,
    /// A sentence for the user.
    Line(String),
    /// A request for this model was sent. If the user has not chosen it, tell them: [`not_chosen`].
    Asked(String),
}

/// What the user is told of a request for a model that they have not chosen.
pub fn not_chosen(model: &str) -> String {
    format!(
        "고르지 않은 모델 {}에 요청이 나갔습니다. 서브에이전트나 샌드박스 안의 코드가 보낸 것일 수 \
         있고, 비용에 들어갑니다.",
        // Code inside makes up names.
        known(model).map_or_else(|| shown(model), |known| known.name.to_owned())
    )
}

impl Costs {
    pub fn now(&mut self) -> Cost {
        let account = self.account.borrow_and_update();
        let texts = |ids: &BTreeSet<&str>| ids.iter().map(|id| Text::new(id)).collect();
        let last = account.last.as_ref();
        Cost {
            limit: account.limit,
            spent: account.spent,
            held: account.held,
            uncounted: account.uncounted,
            guessed: account.guessed,
            given: account.given,
            fast: texts(&account.choices.fast),
            fallbacks: texts(&account.choices.fallbacks),
            advice: account.choices.advice,
            last: last.map(|(asked, by)| (Text::new(asked), Text::new(by))),
            over: account.over,
            busy: account.waiting > 0,
            damaged: account.damaged,
            unkept: account.unkept,
        }
    }

    /// Waits for the next thing to tell, and for ever once there can be none. Nothing is lost if
    /// it is dropped before.
    pub async fn next(&mut self) -> CostNews {
        tokio::select! {
            Some(news) = self.news.recv() => match news {
                News::Asked(model) => CostNews::Asked(model),
                news => CostNews::Line(line(&news)),
            },
            Ok(()) = self.account.changed() => CostNews::Changed,
            else => std::future::pending().await,
        }
    }

    /// Does what the user ordered. It is written down aside.
    pub fn order(&self, order: &Order) {
        match order {
            Order::Fast { model, on } => {
                let change = |ledger: &mut Ledger| ledger.choices().switch_fast(model, *on);
                self.spending.change(change);
            }
            Order::Fallback { model, on } => {
                let change = |ledger: &mut Ledger| ledger.choices().switch_fallback(model, *on);
                self.spending.change(change);
            }
            Order::Advice(on) => self.spending.change(|ledger| ledger.choices().advice = *on),
            Order::Limit(limit) => self.spending.change(|ledger| ledger.set_limit(*limit)),
            // They make requests of their own.
            Order::Compact | Order::Goal { .. } => self.asked_again(),
            Order::Model(_)
            | Order::Effort(_)
            | Order::Plan(_)
            | Order::RefusePlan
            | Order::Search(_)
            | Order::Images(_)
            | Order::EndGoal => {}
        }
    }

    /// The user has written something. What was told before may be told again.
    pub fn asked_again(&self) {
        self.spending.asked_again();
    }

    /// The user has stopped the work. Call it before anything inside breaks off because of that.
    pub fn stopped(&self) {
        self.spending.stopped();
    }

    /// The user has dropped an open side question.
    pub fn stopped_aside(&self) {
        self.spending.stopped_aside();
    }
}

/// Divides the limit of a session between it and those that it starts (ADR 0025).
#[cfg(unix)]
#[derive(Debug, Clone)]
pub struct Division(pub(crate) Spending);

#[cfg(unix)]
impl Division {
    /// What this session and each of so many others get. `None` without a limit. An error is a
    /// sentence for the user.
    pub fn share(&self, others: u64) -> Result<Option<u64>, String> {
        self.0.share(others).map_err(not_divided)
    }

    /// Takes this much out of the limit, on the disk too. Only then may the other session be made.
    /// It blocks.
    pub fn give(&self, amount: u64) -> Result<(), String> {
        self.0.give(amount).map_err(not_divided)
    }

    /// The other session was not made after all. It blocks.
    pub fn take_back(&self, amount: u64) {
        self.0.take_back(amount);
    }
}

#[cfg(unix)]
fn not_divided(why: NotSent) -> String {
    match why {
        NotSent::Limit { left, .. } => format!(
            "한도에 남은 금액 {}을 나눌 수 없습니다. 비용 패널에서 한도를 올리세요",
            dollars(left)
        ),
        NotSent::Damaged => "비용 기록이 손상되어 한도를 나눌 수 없습니다. 비용 패널에서 한도를 \
             새로 정하거나 한도 없이 계속하기를 고르세요"
            .to_owned(),
        _ => "비용을 디스크에 적지 못해 한도를 나누지 않았습니다. 디스크에 빈 곳이 있는지 \
             확인하세요"
            .to_owned(),
    }
}

fn line(news: &News) -> String {
    match news {
        News::Asked(model) => not_chosen(model),
        News::Instead { asked, by } => format!(
            "{} 모델 대신 {} 모델이 답했습니다. 거부할 때 대신 답하도록 고른 모델입니다.",
            name(asked),
            name(by)
        ),
        News::Refused {
            model,
            chosen: false,
        } => format!(
            "{} 모델의 안전 검사가 답을 거부했습니다. 이럴 때 대신 답할 모델을 비용 패널에서 고를 \
             수 있습니다.",
            name(model)
        ),
        News::Refused {
            model,
            chosen: true,
        } => format!(
            "{} 모델의 안전 검사가 답을 거부했습니다. 한도에 남은 금액이 모자라 대신 답할 모델에는 \
             묻지 않았습니다.",
            name(model)
        ),
        News::NotSent { model, why } => not_sent(&name(model), *why),
        News::Closed { maker, left: true } => format!(
            "모델을 바꾼 뒤라 {maker}에 보내려던 요청은 보내지 않았습니다. 작업이 멈췄으면 이어서 \
             하라고 보내세요. 또 이러면 모델을 다시 고르세요."
        ),
        News::Closed { maker, left: false } => format!(
            "{maker}에 보내려는 요청을 막았습니다. 지금 고른 모델의 제공사가 아닙니다. \
             서브에이전트나 샌드박스 안의 코드가 보낸 것일 수 있습니다. 직접 쓰려면 그 모델을 \
             고르세요."
        ),
        News::InFull => "한 시간에 여러 답이 끝까지 오지 않고 끊겼습니다. 이제부터 그런 답은 \
             끝까지 쓴 것으로 셉니다. 직접 멈춘 답은 걸린 시간으로 어림합니다."
            .to_owned(),
        News::Unsaid(model) => format!(
            "{} 모델의 답에 든 비용이 적혀 있지 않거나 모르는 형식입니다. 그 답은 들 수 있는 가장 \
             큰 금액으로 셉니다. 비용 패널에는 어림한 것으로 나옵니다.",
            name(model)
        ),
        News::More => "요청한 모델의 이름이 너무 많아 이제부터 하나씩 알리지 않습니다. 샌드박스 \
             안의 코드가 지어낸 이름일 수 있습니다. 든 비용은 이름과 관계없이 셉니다."
            .to_owned(),
    }
}

fn not_sent(model: &str, why: NotSent) -> String {
    match why {
        // A summary is a request too, and no smaller than this one.
        NotSent::Limit { needs, left } => format!(
            "모델에 요청을 보내지 않았습니다. 최대 {}가 들 수 있는데, 한도까지 남은 금액은 약 \
             {}입니다. 비용 패널에서 한도를 올리거나 새 세션을 시작하세요. 한도를 조금 올려 앞의 \
             대화를 요약하면 다음 요청부터 덜 듭니다.",
            dollars(needs),
            dollars(left)
        ),
        NotSent::Busy { .. } => {
            "모델에 요청을 아직 보내지 않았습니다. 한도까지 남은 금액을 지금 처리 \
             중인 요청이 잡아 두고 있습니다. 그 요청이 끝난 뒤 저절로 보냅니다. 기다리지 않으려면 \
             중단하거나 비용 패널에서 한도를 올리세요."
                .to_owned()
        }
        NotSent::Unpriced => format!(
            "{model} 모델에 요청을 보내지 않았습니다. 가격을 몰라 한도를 지킬 수 없습니다. 다른 \
             모델을 고르거나 비용 패널에서 한도를 없애세요."
        ),
        NotSent::Image => format!(
            "{model} 모델에 요청을 보내지 않았습니다. 이 회사는 이미지 한 장의 비용이 많아야 \
             얼마인지 밝히지 않아, 이미지가 든 대화는 한도를 지킬 수 없습니다. 다른 모델을 고르거나 \
             비용 패널에서 한도를 없애세요."
        ),
        NotSent::Estimated => format!(
            "{model}에 이미지를 만들어 달라는 요청을 보내지 않았습니다. 이 회사는 한 장의 비용이 많아야 \
             얼마인지 밝히지 않아 한도를 지킬 수 없습니다. 실행 환경 패널에서 xAI를 고르거나 비용 패널에서 \
             한도를 없애세요."
        ),
        NotSent::Damaged => "모델에 요청을 보내지 않았습니다. 비용 기록이 손상되어 지금까지 쓴 \
             금액을 모릅니다. 비용 패널에서 한도를 새로 정하거나 한도 없이 계속하기를 고르세요."
            .to_owned(),
        NotSent::NotKept => "모델에 요청을 보내지 않았습니다. 비용을 디스크에 적지 못하면 한도를 \
             지킬 수 없습니다. 디스크에 빈 곳을 만들거나 비용 패널에서 한도를 없애세요."
            .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Says what is left, why nothing was sent and what the user can do, and never that the model
    /// or its API has failed.
    #[test]
    fn cp26_user_is_not_told_what_to_do_about_a_request_that_was_not_sent() {
        let limit = NotSent::Limit {
            needs: 1_500_000,
            left: 420_000,
        };
        let all = [
            (
                limit,
                &["$1.50", "$0.42", "한도를 올리거나", "새 세션", "요약"][..],
            ),
            (
                NotSent::Unpriced,
                &["Opus 5.5", "가격", "다른 모델", "한도를 없애"],
            ),
            (
                NotSent::Image,
                &["Opus 5.5", "이미지", "다른 모델", "한도를 없애"],
            ),
            (
                NotSent::Busy { needs: 1 },
                &["지금 처리 중인 요청", "끝난 뒤", "한도를 올리세요"],
            ),
            (
                NotSent::Estimated,
                &["이미지", "xAI", "실행 환경 패널", "한도를 없애"],
            ),
            (NotSent::Damaged, &["손상", "새로 정하거나", "한도 없이"]),
            (NotSent::NotKept, &["디스크", "한도를 없애"]),
        ];
        for (why, words) in all {
            let model = "claude-opus-5-5".to_owned();
            let said = line(&News::NotSent { model, why });
            assert!(said.contains("보내지 않았습니다"), "{said}");
            for word in words {
                assert!(said.contains(word), "{word}: {said}");
            }
        }
    }

    #[test]
    fn cp26_user_is_not_told_who_answered_or_where_to_choose() {
        let model = "claude-fable-5-2".to_owned();
        let refused = |chosen| {
            let model = model.clone();
            line(&News::Refused { model, chosen })
        };
        assert!(refused(false).contains("비용 패널에서 고를 수 있습니다"));
        assert!(refused(true).contains("한도에 남은 금액이 모자라"));
        let by = "claude-opus-5".to_owned();
        let instead = line(&News::Instead { asked: model, by });
        assert!(
            instead.contains("Fable 5.2 모델 대신 Opus 5 모델"),
            "{instead}"
        );
        // A name of code inside is shown as it is, and it was made harmless before.
        assert!(not_chosen("gpt-x").contains("모델 gpt-x에 요청"));
        assert!(not_chosen("a\u{1b}b").contains("모델 a?b에 요청"));
    }
}
