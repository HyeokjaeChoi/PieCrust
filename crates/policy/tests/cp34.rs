//! CP-34: what a session gives to the parts that it starts is taken out of its limit, so that all
//! of them together never cost more than the user has allowed for one.

use std::time::Duration;

use piecrust_policy::cost::{End, Hold, Kept, Ledger, NotSent};
use piecrust_policy::search::{ANTHROPIC, hold};
use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any};
use proptest::{prop_assert, prop_assert_eq, prop_oneof, proptest};

const CENT: u64 = 10_000;

fn with(limit: Option<u64>, spent: u64, given: u64) -> Ledger {
    Ledger::new(Kept {
        limit,
        spent,
        given,
        ..Kept::default()
    })
}

#[derive(Debug, Clone)]
enum Step {
    /// A request leaves.
    Ask,
    /// The oldest one ends: for nothing, or for all that was held.
    Answer(bool),
    /// So many parts are made, each after its share is taken out. The last ones cannot be made if
    /// the flag says so, and then none is.
    Divide(u64, bool),
    /// The process is killed, and the next one reads what was written last.
    Kill,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => Just(Step::Ask),
        2 => any::<bool>().prop_map(Step::Answer),
        2 => (1_u64..5, any::<bool>()).prop_map(|(parts, fails)| Step::Divide(parts, fails)),
        1 => Just(Step::Kill),
    ]
}

proptest! {
    /// Counts what each part may spend as spent, which is the worst that the parts can do.
    #[test]
    fn cp34_lead_and_parts_together_pass_the_limit(
        limit in 0_u64..600_000,
        steps in vec(step(), 1..40),
    ) {
        let mut ledger = with(Some(limit), 0, 0);
        let mut runs: Vec<Hold> = Vec::new();
        let (mut spent, mut parts) = (0, 0);
        for step in steps {
            let held: u64 = runs.iter().map(Hold::amount).sum();
            let free = limit - spent - held - parts;
            match step {
                Step::Ask => match hold(&ANTHROPIC, &mut ledger) {
                    Ok(hold) => {
                        prop_assert!(hold.amount() <= free, "{} of {free}", hold.amount());
                        runs.push(hold);
                    }
                    Err(NotSent::Limit { needs, left }) => {
                        prop_assert!(needs > left);
                        prop_assert_eq!(left, limit - spent - parts);
                    }
                    Err(NotSent::Busy { needs }) => prop_assert!(needs > free && held > 0),
                    Err(other) => prop_assert!(false, "{other:?}"),
                },
                Step::Answer(costs) if !runs.is_empty() => {
                    let run = runs.remove(0);
                    spent += if costs { run.amount() } else { 0 };
                    let end = if costs { End::Unsaid } else { End::Free };
                    ledger.settle(run, end, Duration::ZERO);
                }
                Step::Answer(_) => {}
                Step::Divide(many, fails) => {
                    let even = free / (many + 1);
                    let share = even - even % CENT;
                    match ledger.share(many) {
                        Ok(seen) => prop_assert_eq!((seen, share > 0), (Some(share), true)),
                        Err(why) => {
                            let refused = matches!(why, NotSent::Limit { .. });
                            prop_assert!(refused && share == 0);
                            continue;
                        }
                    }
                    for _ in 0..many {
                        prop_assert_eq!(ledger.give(share), Ok(()));
                    }
                    prop_assert!(free - many * share >= share, "the lead has less");
                    match fails {
                        true => (0..many).for_each(|_| ledger.take_back(share)),
                        false => parts += many * share,
                    }
                }
                Step::Kill => {
                    spent += held;
                    runs.clear();
                    ledger = Ledger::new(ledger.kept());
                }
            }
            let held: u64 = runs.iter().map(Hold::amount).sum();
            prop_assert_eq!((ledger.spent(), ledger.held()), (spent, held));
            prop_assert!(spent + held + parts <= limit);
        }
    }
}

#[test]
fn cp34_request_uses_money_that_was_given_away() {
    let most = hold(&ANTHROPIC, &mut with(None, 0, 0))
        .expect("no limit")
        .amount();
    // One more than the request needs was left before the last cent was given.
    let limit = 10 * most;
    let refused = |given| hold(&ANTHROPIC, &mut with(Some(limit), 0, given)).err();
    assert_eq!(refused(9 * most), None);
    let (needs, left) = (most, most - 1);
    assert_eq!(refused(9 * most + 1), Some(NotSent::Limit { needs, left }));
    // More than there is, after the user has lowered the limit.
    let left = 0;
    assert_eq!(refused(11 * most), Some(NotSent::Limit { needs, left }));
    // All of it can be given away.
    assert_eq!(with(Some(limit), 0, 0).give(limit), Ok(()));
    let why = with(Some(limit), 0, 0).give(limit + 1);
    let (needs, left) = (limit + 1, limit);
    assert_eq!(why, Err(NotSent::Limit { needs, left }));
}

#[test]
fn cp34_damaged_record_is_divided() {
    let mut ledger = Ledger::damaged();
    assert_eq!(ledger.share(2), Err(NotSent::Damaged));
    assert_eq!(ledger.give(CENT), Err(NotSent::Damaged));
    // The user goes on without a limit, and so do the parts.
    ledger.set_limit(None);
    assert_eq!(ledger.share(2), Ok(None));
    ledger.set_limit(Some(3 * CENT - 1));
    let (needs, left) = (3 * CENT, 3 * CENT - 1);
    assert_eq!(ledger.share(2), Err(NotSent::Limit { needs, left }));
}
