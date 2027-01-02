//! CP-26: replays runs of `specs/spending_replay.qnt` on the real `Spending` and its ledger.
//!
//! Nothing here runs beside anything else: without a runtime `Spending` does all in the thread
//! that calls it. After every event the account, the answer to the request, the news and the
//! record that was written are compared with the specification. `scripts/spec-traces.mjs` makes
//! the traces and has their words; those in `specs/spending_traces` need no Quint. Set `TRACE_DIR`
//! to replay others.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use piecrust_policy::cost::{Kept, Ledger, NotSent};
use piecrust_policy::llm;
use piecrust_policy::makers::of;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::spending::{OTHER, UNPRICED};
use crate::spending::{Open, Place};
use crate::{Account, News, Spending};

/// What 1 in the specification costs: 2,000 tokens that the model writes, at the price that holds as
/// long as the API does not say another one. That takes it 8 seconds, so an answer that is cut off
/// here at once costs what the API has said of it.
const UNIT: u64 = 44_000;
const TOKENS: u64 = 2_000;
const OWN: &str = "claude-opus-5-5";

#[test]
fn cp26_spending_differs_from_the_specification_on_a_recorded_run() {
    let traces = traces();
    assert!(!traces.is_empty(), "no traces");
    for (name, trace) in &traces {
        let mut session = Session::new(Ledger::default());
        for (step, line) in trace.lines().enumerate() {
            let (input, expected) = line.split_once(" -> ").unwrap();
            let words: Vec<&str> = input.split(' ').collect();
            let said = match *words {
                ["boot"] => vec![],
                ["crash", "unreadable"] => session.starts_again(Ledger::damaged()),
                ["crash", limit, spent, uncounted, guessed, cuts] => {
                    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
                    session.starts_again(Ledger::new(Kept {
                        limit: amount(limit),
                        spent: number(spent) * UNIT,
                        uncounted: number(uncounted),
                        guessed: number(guessed),
                        cuts: (0..number(cuts)).map(|_| now).collect(),
                        ..Kept::default()
                    }))
                }
                ["arrived", id, model, needs, disk] => {
                    session.disk(disk);
                    let place = session.spending.place();
                    session.asks(id, model, number(needs), arrives(trace, step, id), place)
                }
                ["again", id, model, needs, disk] => {
                    session.disk(disk);
                    let place = session.waiting.remove(id).unwrap();
                    assert!(place.has_changed(), "{name} step {step}: nobody woke it");
                    session.asks(id, model, number(needs), arrives(trace, step, id), place)
                }
                ["left", id] => {
                    drop(session.waiting.remove(id).unwrap());
                    vec![]
                }
                ["ended", id, end, .., disk] => {
                    session.disk(disk);
                    session.ends(id, end, words.get(3).copied().unwrap_or_default())
                }
                ["limit", limit, disk] => {
                    session.disk(disk);
                    let limit = amount(limit);
                    session.spending.change(|ledger| ledger.set_limit(limit));
                    vec![]
                }
                ["spoke"] => {
                    session.spending.asked_again();
                    vec![]
                }
                ["stopped"] => {
                    tick();
                    session.spending.stopped();
                    tick();
                    vec![]
                }
                ["closed", disk] => {
                    session.disk(disk);
                    session.spending.finish();
                    vec![]
                }
                _ => panic!("{name} step {step}: unknown input {input}"),
            };
            assert_eq!(
                session.line(said),
                expected,
                "{name} step {step}: {input}\n left: Rust, right: the specification"
            );
        }
    }
}

/// Whether the API gets it, which is known only when it has ended.
fn arrives(trace: &str, step: usize, id: &str) -> bool {
    let lost = format!("ended {id} Unreached");
    !trace.lines().skip(step).any(|line| line.starts_with(&lost))
}

#[expect(
    clippy::disallowed_methods,
    reason = "reads the recorded runs of the specification"
)]
fn traces() -> Vec<(String, String)> {
    let checked_in = || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../specs/spending_traces");
    let dir = std::env::var_os("TRACE_DIR").map_or_else(checked_in, PathBuf::from);
    let entries = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    let mut files: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    files.sort();
    let read = |file: &PathBuf| {
        let trace = std::fs::read_to_string(file).unwrap();
        (file.display().to_string(), trace)
    };
    files.iter().map(read).collect()
}

/// The disk of one process: whether it takes anything, and what was tried last.
type Disk = Arc<Mutex<(bool, Option<Kept>)>>;

struct Session {
    spending: Spending,
    news: mpsc::Receiver<News>,
    disk: Disk,
    /// By their number, with the model that was asked and the place that it had.
    running: BTreeMap<String, (String, Open, Place)>,
    waiting: BTreeMap<String, Place>,
}

impl Session {
    fn new(ledger: Ledger) -> Self {
        let disk: Disk = Arc::new(Mutex::new((true, None)));
        let keeps = Arc::clone(&disk);
        let keep = Arc::new(move |kept: &Kept| {
            let (works, tried) = &mut *keeps.lock().unwrap();
            *tried = Some(kept.clone());
            works.then_some(()).ok_or(io::ErrorKind::StorageFull.into())
        });
        let (spending, news) = Spending::new(ledger, keep);
        Self {
            spending,
            news,
            disk,
            running: BTreeMap::new(),
            waiting: BTreeMap::new(),
        }
    }

    /// The process before was killed: what it does from now on reaches nothing.
    fn starts_again(&mut self, ledger: Ledger) -> Vec<String> {
        *self = Self::new(ledger);
        vec![]
    }

    fn disk(&self, word: &str) {
        self.disk.lock().unwrap().0 = match word {
            "works" => true,
            "full" => false,
            _ => panic!("unknown disk {word}"),
        };
    }

    fn asks(
        &mut self,
        id: &str,
        model: &str,
        needs: u64,
        reaches: bool,
        mut place: Place,
    ) -> Vec<String> {
        let model = id_of(model);
        let body = body(id, &model, needs);
        let request = llm::Request {
            method: "POST",
            target: llm::TARGET,
            headers: &[
                ("content-type", b"application/json"),
                ("anthropic-version", b"2023-06-01"),
            ],
            body: body.as_bytes(),
        };
        let maker = of(&model).unwrap_or(&OTHER);
        let checked = llm::check(maker, &request, &self.spending.rules()).unwrap();
        match self.spending.admit(checked, &mut place) {
            Ok(None) => {
                self.waiting.insert(id.to_owned(), place);
                vec!["waits".to_owned()]
            }
            Ok(Some((_, mut open))) => {
                if reaches {
                    open.sent();
                }
                self.running.insert(id.to_owned(), (model, open, place));
                vec!["sent".to_owned()]
            }
            Err(why) => vec![format!("refused {}", reason(why))],
        }
    }

    fn ends(&mut self, id: &str, end: &str, cost: &str) -> Vec<String> {
        let (model, mut open, _place) = self.running.remove(id).unwrap();
        let written = || number(cost) * TOKENS - 1;
        match end {
            "Unreached" => {}
            "Free" => open.free(),
            "Unsaid" => open.whole(),
            "Cut" => open.feed(start(&model, written()).as_bytes()),
            "Counted" => {
                open.feed(start(&model, 1).as_bytes());
                let end = r#""delta":{"stop_reason":"end_turn"}"#;
                let usage = format!(r#""usage":{{"output_tokens":{}}}"#, written());
                open.feed(event("message_delta", &format!("{end},{usage}")).as_bytes());
                open.whole();
            }
            _ => panic!("unknown end {end}"),
        }
        vec![]
    }

    /// How it stands, and what this step has done, in the words of the traces.
    fn line(&mut self, mut said: Vec<String>) -> String {
        while let Ok(news) = self.news.try_recv() {
            said.push(match news {
                News::Asked(model) => format!("told Asked {}", name(&model)),
                News::NotSent { model, why } => {
                    format!("told NotSent {} {}", name(&model), reason(why))
                }
                News::InFull | News::More => format!("told {news:?}"),
                // The specification has its cost, and no word about it.
                News::Unsaid(_) => continue,
                News::Instead { .. } | News::Refused { .. } | News::Closed { .. } => {
                    panic!("not in the specification: {news:?}")
                }
            });
        }
        if let Some(kept) = self.disk.lock().unwrap().1.take() {
            said.push(format!(
                "wrote {} {} {} {} {}",
                limit(kept.limit),
                units(kept.spent),
                kept.uncounted,
                kept.guessed,
                kept.cuts.len()
            ));
        }
        said.sort();
        let account = self.spending.account().borrow().clone();
        std::iter::once(standing(&account))
            .chain(said)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn standing(account: &Account) -> String {
    let mut text = format!(
        "limit {} spent {} held {} uncounted {} guessed {}",
        limit(account.limit),
        units(account.spent),
        units(account.held),
        account.uncounted,
        account.guessed
    );
    for (is, word) in [
        (account.damaged, " damaged"),
        (account.unkept, " unkept"),
        (account.over, " over"),
    ] {
        text += if is { word } else { "" };
    }
    match account.waiting {
        0 => text,
        waiting => format!("{text} waiting {waiting}"),
    }
}

/// A request that may cost exactly this. The API has counted no other one that begins like it.
fn body(id: &str, model: &str, needs: u64) -> String {
    // 1,600 tokens of input at the most, which cost as much as 400 of the answer, and the rest for
    // an answer.
    let max_tokens = (needs * TOKENS).saturating_sub(400);
    let max_tokens = max_tokens.max(1_000);
    let with = |text: &str| {
        format!(
            r#"{{"model":"{model}","max_tokens":{max_tokens},"messages":[{{"role":"user","content":[{{"type":"text","text":"{text}"}}]}}],"stream":true}}"#
        )
    };
    let id = format!("{id} ");
    let pad = 601 - with(&id).len();
    with(&(id + &"a".repeat(pad)))
}

fn event(name: &str, rest: &str) -> String {
    format!("event: {name}\ndata: {{\"type\":\"{name}\",{rest}}}\n\n")
}

/// It has read what costs as much as one token of the answer.
fn start(model: &str, output: u64) -> String {
    let read = r#""input_tokens":0,"cache_creation_input_tokens":0,"cache_read_input_tokens":100"#;
    let usage = format!(r#""usage":{{{read},"output_tokens":{output}}}"#);
    event(
        "message_start",
        &format!(r#""message":{{"model":"{model}",{usage}}}"#),
    )
}

/// The clock may stand still between two calls.
fn tick() {
    let now = Instant::now();
    while Instant::now().duration_since(now) == Duration::ZERO {}
}

fn number(word: &str) -> u64 {
    word.parse().unwrap()
}

fn amount(limit: &str) -> Option<u64> {
    (limit != "none").then(|| number(limit) * UNIT)
}

fn units(amount: u64) -> u64 {
    assert_eq!(amount % UNIT, 0, "{amount} is no whole number of units");
    amount / UNIT
}

fn limit(limit: Option<u64>) -> String {
    limit.map_or("none".to_owned(), |limit| units(limit).to_string())
}

/// The names that code inside makes up differ in the date only: no other model passes the table.
fn id_of(name: &str) -> String {
    let dated = |made| format!("{UNPRICED}-{:08}", number(made));
    let made = name.strip_prefix("made-").map(dated);
    made.unwrap_or_else(|| OWN.to_owned())
}

fn name(id: &str) -> String {
    let made = |date: &str| format!("made-{}", date.trim_start_matches(['-', '0']));
    let made = id.strip_prefix(UNPRICED).map(made);
    made.unwrap_or_else(|| "own".to_owned())
}

fn reason(why: NotSent) -> &'static str {
    match why {
        NotSent::Limit { .. } => "OverLimit",
        NotSent::Unpriced => "Unpriced",
        NotSent::Image | NotSent::Estimated => panic!("no request has or asks for an image"),
        NotSent::Busy { .. } => "Busy",
        NotSent::Damaged => "Damaged",
        NotSent::NotKept => "NotKept",
    }
}
