//! CP-26 for what a UI shows of the costs and lets the user choose. Each name says what is broken
//! when it fails.

use piecrust_core::cost::{Cost, amount, dollars, fast, name};
use piecrust_core::makers::own;
use piecrust_core::status::{Effort, Model, Order, Report};
use piecrust_core::{Event, Session, Source, Sourced, Text, step};

const OPUS: &str = "claude-opus-5-5";

fn cost() -> Cost {
    Cost {
        limit: Some(5_000_000),
        spent: 1_234_567,
        ..Cost::default()
    }
}

#[test]
fn cp26_price_is_misread() {
    let costs = [0, 1_234, 9_999, 10_000, 1_234_567].map(dollars);
    assert_eq!(costs, ["$0.00", "$0.0012", "$0.0100", "$0.01", "$1.23"]);
    for (written, read) in [
        ("5", Some(5_000_000)),
        (" $0.5 ", Some(500_000)),
        ("$ 1.25", Some(1_250_000)),
        ("0", Some(0)),
        ("0.0000004", Some(0)),
        ("1000000000", Some(1_000_000_000_000_000)),
        ("1000000001", None),
        ("-1", None),
        ("-0.01", None),
        ("inf", None),
        ("nan", None),
        ("", None),
        ("$", None),
        ("$$5", None),
        ("5원", None),
        ("1,000", None),
    ] {
        assert_eq!(amount(written), read, "{written}");
    }
}

/// The user learns it from a refusal, or is warned of what cannot happen.
#[test]
fn cp26_model_that_the_limit_may_block_is_chosen_without_a_word() {
    // $4.40 for a million tokens, and 131,072 of them in the longest answer.
    let least = 576_717;
    let limited = |left: u64| Cost {
        limit: Some(1_000_000 + left),
        spent: 1_000_000,
        ..Cost::default()
    };
    let warned = |left| limited(left).warning("glm-5.4").unwrap();
    for (left, now) in [
        (0, "지금은 요청을 보내지 못합니다"),
        (least, "지금은 요청을 보내지 못합니다"),
        (
            least + 1,
            "보내는 대화의 비용을 더해 잡아 둡니다. 남은 금액 $0.58가 그보다 적으면",
        ),
    ] {
        let warning = warned(left);
        assert!(warning.contains(now), "{left}: {warning}");
        assert!(warning.starts_with("GLM-5.4의 ") && warning.contains("$0.58"));
    }
    assert_eq!(
        Cost::default().warning("glm-5.4"),
        None,
        "there is no limit"
    );
    let images = "이미지가 든 대화를 보내지 않습니다";
    assert!(warned(0).contains(images));
    let of_images = limited(0).warning("kimi-k3").unwrap();
    assert!(of_images.starts_with("Kimi K3의 ") && of_images.ends_with(&format!("{images}.")));
    assert!(!of_images.contains("답의 길이"));
    assert!(
        limited(0)
            .warning("deepseek-flash")
            .unwrap()
            .contains("답의 길이를 제한하면 생각의 길이도 제한되는지")
    );
    for bounded in [OPUS, "qwen3.8-flash", "nobody-knows-it", ""] {
        assert_eq!(limited(0).warning(bounded), None, "{bounded}");
    }
}

/// Nothing is sent, and the user could not know why, nor what to do about it.
#[test]
fn cp26_own_model_that_the_limit_blocks_is_chosen_without_a_word() {
    own::add(
        "[servers.a]\nurl = 'http://127.0.0.1:1/'\n\
         [servers.a.models.unknown]\ncontext = 1000000\nanswer = 100000\n\
         [servers.a.models.priced]\ncontext = 1000000\nanswer = 100000\ninput = 1\noutput = 10\n\
         [servers.a.models.free]\ncontext = 1000000\nanswer = 100000\ninput = 0\noutput = 0\n",
    )
    .unwrap();
    let limited = Cost {
        limit: Some(1_000),
        ..Cost::default()
    };
    let unknown = limited.warning("unknown").unwrap();
    assert!(unknown.starts_with("unknown의 값을 모릅니다"), "{unknown}");
    assert!(unknown.contains("요청을 보내지 않습니다") && unknown.contains("models.toml"));
    let priced = limited.warning("priced").unwrap();
    assert!(priced.starts_with("priced의 서버가 "), "{priced}");
    assert!(priced.contains("$1.00") && !priced.contains("문서"));
    assert_eq!(limited.warning("free"), None);
    assert_eq!(Cost::default().warning("unknown"), None);
}

#[test]
fn cp26_estimate_looks_like_a_bill_or_leaves_something_out() {
    assert_eq!(Cost::SOURCE, Source::Outside);
    assert_eq!(cost().problem(), None);
    let facts = |cost: &Cost| -> Vec<String> {
        let facts = cost.facts().into_iter();
        facts
            .map(|(name, value)| format!("{name}: {value}"))
            .collect()
    };
    // Every UI writes the word for an estimate beside it.
    assert_eq!(cost().sum(), "약 $1.23");
    assert_eq!(facts(&cost()), ["한도: $5.00", "남은 금액: $3.77"]);
    let everything = Cost {
        held: 4_000_000,
        uncounted: 2,
        guessed: 3,
        last: Some((Text::new("claude-fable-5-2"), Text::new("claude-opus-5"))),
        ..cost()
    };
    assert_eq!(
        facts(&everything),
        [
            "한도: $5.00",
            "남은 금액: $0.00",
            "진행 중인 요청: 최대 $4.00",
            "비용을 몰라 어림한 답: 3개",
            "가격을 몰라 빠진 요청: 2개",
            "마지막 답: Opus 5 (Fable 5.2 대신)",
        ]
    );
    let answered = |asked, by| {
        let last = Some((Text::new(asked), Text::new(by)));
        facts(&Cost { last, ..cost() }).pop().unwrap()
    };
    assert_eq!(answered(OPUS, OPUS), "마지막 답: Opus 5.5");
    let dated = "claude-haiku-4-5-20251001";
    assert_eq!(answered("claude-haiku-4-5", dated), "마지막 답: Haiku 4.5");
    assert_eq!(Cost::default().sum(), "약 $0.00");
    assert_eq!(facts(&Cost::default()), ["한도: 없음"]);
    // The day of the prices is in it, and where a limit for all of the account is set.
    let note = Cost::note();
    for word in ["2026-12-25", "추정", "다를 수", "각 제공사의"] {
        assert!(note.contains(word), "{note}");
    }
}

/// Each says what to do, and the worst one comes first.
#[test]
fn cp26_trouble_with_the_costs_is_not_told() {
    let mut cost = cost();
    assert_eq!(cost.problem(), None);
    cost.busy = true;
    assert!(cost.problem().unwrap().contains("지금 실행 중인 요청"));
    cost.over = true;
    assert!(cost.problem().unwrap().contains("한도를 올리거나"));
    cost.unkept = true;
    assert!(cost.problem().unwrap().contains("디스크"));
    cost.damaged = true;
    assert!(cost.problem().unwrap().contains("한도 없이 계속하기"));
    // It is not known, so there is no number that looks like it.
    assert_eq!(
        (cost.sum(), cost.facts()),
        ("모릅니다".to_owned(), Vec::new())
    );
}

#[test]
fn cp26_choice_that_costs_more_is_offered_without_its_price_or_orders_another_one() {
    let chosen = Cost {
        fast: vec![Text::new(OPUS)],
        fallbacks: vec![Text::new("claude-opus-4-8")],
        ..cost()
    };
    let [fast_mode, instead, _] = chosen.groups();
    assert!(fast_mode.note.contains("가격은 2배"));
    assert_eq!(fast(), "빠른 모드, 가격 2배");
    let fast_mode: Vec<_> = fast_mode
        .switches
        .into_iter()
        .map(|switch| (switch.name, switch.about, switch.on, switch.order))
        .collect();
    let order = |id: &str, on| Order::Fast {
        model: id.into(),
        on,
    };
    let twice = |input, output| format!("100만 토큰에 입력 {input}, 출력 {output}");
    assert_eq!(
        fast_mode,
        [
            (
                "Fable 5.2".into(),
                twice("$16.00", "$80.00"),
                false,
                order("claude-fable-5-2", true)
            ),
            (
                "Opus 5.5".into(),
                twice("$8.00", "$40.00"),
                true,
                order(OPUS, false)
            ),
        ]
    );
    // Not when the API is busy, and not for nothing.
    assert!(instead.note.contains("거부할 때만") && instead.more.contains("쓰지 않습니다"));
    assert!(instead.note.contains("거부한 모델의 비용도"));
    let instead: Vec<_> = instead
        .switches
        .into_iter()
        .map(|switch| (switch.name, switch.about, switch.on, switch.order))
        .collect();
    let order = |id: &str, on| Order::Fallback {
        model: id.into(),
        on,
    };
    assert_eq!(
        instead,
        [
            (
                "Opus 5".into(),
                "Fable 5.2, Fable 5.1, Fable 5, Opus 5.5 대신. 100만 토큰에 입력 $5.00, 출력 \
                 $25.00"
                    .into(),
                false,
                order("claude-opus-5", true)
            ),
            (
                "Opus 4.8".into(),
                "Fable 5.2, Fable 5.1, Fable 5, Opus 5.5, Opus 5 대신. 100만 토큰에 입력 \
                 $5.00, 출력 $25.00"
                    .into(),
                true,
                order("claude-opus-4-8", false)
            ),
            (
                "Fable 5.1".into(),
                "Fable 5.2 대신. 100만 토큰에 입력 $10.00, 출력 $50.00".into(),
                false,
                order("claude-fable-5-1", true)
            ),
        ]
    );
    assert_eq!([name(OPUS), name("gpt-x")], ["Opus 5.5", "gpt-x"]);
}

#[test]
fn cp26_advice_is_offered_without_its_price_or_as_if_it_were_on() {
    for on in [false, true] {
        let cost = Cost {
            advice: on,
            ..cost()
        };
        let [_, _, advice] = cost.groups();
        let [switch] = &advice.switches[..] else {
            panic!("{advice:?}");
        };
        assert_eq!((switch.on, &switch.order), (on, &Order::Advice(!on)));
        // 20,000 tokens in and 4,000 out, by the prices of each.
        assert_eq!(
            switch.about,
            "질문 하나의 비용(글과 파일 20000 토큰, 답 4000 토큰일 때): Opus: Fable 5.2에게 약 \
             $0.32. Sonnet, Haiku: Opus 5.5에게 약 $0.16. MiniMax M3.1: MiniMax M4에게 약 $0.03. \
             비용 한도에 들어갑니다."
        );
        assert!(advice.note.contains("같은 회사") && advice.note.contains("세 번까지"));
    }
    let mut session = Session::default();
    let order = Order::Advice(true);
    assert!(session.takes(&order) && !session.cost().advice);
    // Nothing goes to the harness, and nothing is said before it is done.
    assert_eq!(step(&mut session, Event::Ordered(order)), []);
    assert!(!session.cost().advice);
}

/// The harness says which model it uses, and only the session process which one is fast.
#[test]
fn cp26_fast_mode_is_shown_for_another_model_or_changed_by_the_order_alone() {
    let mut session = Session::default();
    let uses = |id: &str| {
        Event::Reported(Report::Uses {
            model: Some(Model {
                id: Text::new(id),
                name: Text::new("M"),
            }),
            effort: Effort::Medium,
        })
    };
    assert!(!session.is_fast());
    step(&mut session, uses(OPUS));
    let order = Order::Fast {
        model: OPUS.into(),
        on: true,
    };
    assert!(session.takes(&order) && session.takes(&Order::Limit(None)));
    // Nothing goes to the harness, and nothing is said before it is done.
    assert_eq!(step(&mut session, Event::Ordered(order)), []);
    assert_eq!(
        step(&mut session, Event::Ordered(Order::Limit(Some(1)))),
        []
    );
    assert_eq!(session.cost(), &Cost::default());
    let fast = Cost {
        fast: vec![Text::new(OPUS)],
        ..cost()
    };
    assert_eq!(step(&mut session, Event::Costs(fast.clone())), []);
    assert!(session.is_fast());
    assert_eq!(session.cost(), &fast);
    step(&mut session, uses("claude-opus-5"));
    assert!(!session.is_fast());
    step(&mut session, Event::HarnessExited);
    assert!(!session.takes(&Order::Limit(None)));
}

#[test]
fn cp34_cost_panel_hides_what_was_given() {
    let given = Cost {
        given: 2_500_000,
        ..cost()
    };
    let shown = given.facts();
    let given = ("파트에 나눠 준 금액", "$2.50".to_owned());
    let left = ("남은 금액", "$1.27".to_owned());
    assert!(shown.contains(&given) && shown.contains(&left), "{shown:?}");
    assert!(
        !cost()
            .facts()
            .iter()
            .any(|(name, _)| name.contains("나눠 준"))
    );
    // The dearest answer of this model costs $0.58, which fits only without the parts.
    let left = |given| Cost { given, ..cost() };
    let blocked = |cost: Cost| cost.warning("glm-5.4").unwrap().contains("보내지 못합니다");
    assert!(!blocked(left(0)) && blocked(left(3_500_000)));
}
