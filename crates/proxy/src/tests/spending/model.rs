//! CP-26 against a second opinion: whatever happens in whatever order, [`Spending`] stands where a
//! plain list of what has happened says that it should. The list knows ADR 0015 and not the code,
//! and every number is summed up anew from it each time.
//!
//! Left to other tests, because they need a clock or a long conversation: the hour in which three
//! cut answers are guessed, the ten seconds after the user has stopped the work, an answer that is
//! made shorter, input that the API has counted before, and a damaged record.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::iter::once;
use std::sync::atomic::Ordering;
use std::time::Duration;

use piecrust_policy::cost::{Choices, Kept, Ledger, NotSent};
use proptest::prelude::{Just, Strategy, any, prop};
use proptest::test_runner::{Config, RngSeed, TestCaseError, TestRunner};
use proptest::{prop_assert, prop_assert_eq, prop_oneof};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::super::Records;
use super::{DOLLAR, FABLE, OPUS, UNPRICED, ask_at};
use crate::spending::{Open, Place};
use crate::{Account, News, Spending};

const HAIKU: &str = "claude-haiku-5-5";
/// The last one has no price.
const MODELS: [&str; 4] = [OPUS, FABLE, HAIKU, UNPRICED];
/// Those that the user can choose to answer instead.
const INSTEAD: [&str; 2] = ["claude-opus-5", "claude-opus-4-8"];
/// How many of one kind the user hears until they do something.
const EACH: usize = 8;
/// What the API counts of a request here, and what an answer has when it begins.
const INPUT: u64 = 40;
const BEGUN: u64 = 100;

/// What a million tokens cost in thousandths of a dollar: read, written to the cache, answered.
/// From the documentation of the API of 2026-12-25.
fn price(model: &str) -> Option<[u64; 3]> {
    Some(match model {
        "claude-opus-5-5" => [4_000, 5_000, 20_000],
        "claude-fable-5-2" => [8_000, 10_000, 40_000],
        "claude-opus-5" | "claude-opus-4-8" => [5_000, 6_250, 25_000],
        // Also with the date of a snapshot, though the API may know none of that date.
        _ if model.starts_with(HAIKU) => [100, 125, 500],
        _ => return None,
    })
}

#[derive(Debug, Clone)]
enum Act {
    Ask {
        model: &'static str,
        max_tokens: u64,
        /// Otherwise the network breaks before the API has got it.
        arrives: bool,
    },
    /// Code inside asks for one name after the other: the same model with a date that nobody knows.
    Invent {
        first: u64,
        names: u64,
        /// It is a model that has a price.
        priced: bool,
    },
    End {
        which: usize,
        how: How,
    },
    Limit(Option<u64>),
    Fast(&'static str, bool),
    Instead(&'static str, bool),
    Write,
    Stop,
    /// The disk has room or not.
    Disk(bool),
    /// The process is killed, and another one goes on with the record.
    Restart,
}

#[derive(Debug, Clone)]
enum How {
    /// 404, 429 or another error of the API.
    Error,
    Answer {
        /// Which of those that were asked, one after the other, because the others have refused.
        by: usize,
        output: u64,
        /// The others have written as much before they refused.
        late: bool,
        refuses: bool,
    },
    /// As a whole and in a form that is not read here.
    Unsaid,
    Cut {
        by: Option<usize>,
    },
}

/// What has happened.
#[derive(Debug, Clone)]
enum Event {
    Limit(Option<u64>),
    Fast(&'static str, bool),
    Instead(&'static str, bool),
    Wrote,
    Stopped,
    Sent(Request),
    NotSent(NotSent),
    Ended {
        id: usize,
        /// `None` if the model has no price.
        cost: Option<u64>,
        guess: Guess,
        /// Who has answered.
        by: Option<String>,
    },
    Told(News),
    Restarted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Guess {
    No,
    Yes,
    /// It is one of the three that are guessed though nobody outside knows why they broke off.
    OneOfThree,
}

#[derive(Debug, Clone)]
struct Request {
    id: usize,
    arrives: bool,
    fast: bool,
    max_tokens: u64,
    /// Who is asked one after the other, and how much input that may be.
    chain: Vec<(String, u64)>,
    held: u64,
}

/// Another model may count half as many tokens more for the same text.
fn other(tokens: u64) -> u64 {
    (tokens * 3).div_ceil(2)
}

/// What the API counts for the model that is asked after so many others: what they have written is
/// input for it.
fn attempt(after: usize, last: bool, output: u64, late: bool) -> (u64, u64) {
    let written = if late { output } else { 0 };
    let input = match after as u64 {
        0 => INPUT,
        after => other(INPUT + after * written),
    };
    (input, if last { output } else { written })
}

impl Request {
    fn asked(&self) -> &str {
        &self.chain[0].0
    }

    /// Read and written tokens of the input, and those of the answer. `None` without a price.
    fn cost(&self, model: &str, read: u64, written: u64, answer: u64) -> Option<u64> {
        Some(self.usual(model, read, written, answer)?.div_ceil(1_000))
    }

    /// The same as long as the API has not said that it has the usual price. Then it may be a tenth
    /// more.
    fn unsaid(&self, model: &str, written: u64, answer: u64) -> Option<u64> {
        let usual = self.usual(model, 0, written, answer)?;
        Some((usual * 11).div_ceil(10_000))
    }

    fn usual(&self, model: &str, read: u64, written: u64, answer: u64) -> Option<u64> {
        let [read_costs, written_costs, answer_costs] = price(model)?;
        let times = if self.fast && model == self.asked() {
            2
        } else {
            1
        };
        let sum = read * read_costs + written * written_costs + answer * answer_costs;
        Some(sum * times)
    }

    /// If each of them answers as long as it may before it refuses, and the next one reads that too
    /// and writes all of it to the cache.
    fn most(&self) -> Option<u64> {
        let each = self.chain.iter().zip(0..);
        each.map(|((model, input), before)| {
            let input = input + other(before * self.max_tokens);
            self.unsaid(model, input, self.max_tokens)
        })
        .sum()
    }
}

#[derive(Debug, Default)]
struct Model {
    events: Vec<Event>,
    /// So many of them are in the record.
    written: usize,
    /// What was told and is not compared yet.
    new: Vec<News>,
    full: bool,
    unkept: bool,
    requests: usize,
    waiting: usize,
}

impl Model {
    /// What this process has seen.
    fn process(&self) -> &[Event] {
        let last = |event: &Event| matches!(event, Event::Restarted);
        let from = self.events.iter().rposition(last).map_or(0, |at| at + 1);
        &self.events[from..]
    }

    /// What this process has seen since the user did something.
    fn round(&self) -> &[Event] {
        let user = |event: &Event| {
            use Event::{Fast, Instead, Limit, Wrote};
            matches!(event, Limit(_) | Fast(..) | Instead(..) | Wrote)
        };
        let process = self.process();
        &process[process.iter().rposition(user).map_or(0, |at| at + 1)..]
    }

    fn limit(&self) -> Option<u64> {
        let limits = self.events.iter().rev();
        let mut limits = limits.filter_map(|event| match event {
            Event::Limit(limit) => Some(*limit),
            _ => None,
        });
        limits.next().flatten()
    }

    /// The models for which the user has switched something on, and not off again.
    fn chosen(
        &self,
        of: impl Fn(&Event) -> Option<(&'static str, bool)>,
    ) -> BTreeSet<&'static str> {
        let mut chosen = BTreeSet::new();
        for (model, on) in self.events.iter().filter_map(of) {
            chosen.remove(model);
            chosen.extend(on.then_some(model));
        }
        chosen
    }

    fn fast(&self) -> BTreeSet<&'static str> {
        self.chosen(|event| match event {
            Event::Fast(model, on) => Some((*model, *on)),
            _ => None,
        })
    }

    fn instead(&self) -> BTreeSet<&'static str> {
        self.chosen(|event| match event {
            Event::Instead(model, on) => Some((*model, *on)),
            _ => None,
        })
    }

    /// Those of these events that have not ended in them.
    fn open(events: &[Event]) -> impl Iterator<Item = &Request> {
        let ended = |of: usize| {
            let mut events = events.iter();
            events.any(|event| matches!(event, Event::Ended { id, .. } if *id == of))
        };
        events.iter().filter_map(move |event| match event {
            Event::Sent(request) if !ended(request.id) => Some(request),
            _ => None,
        })
    }

    fn held(&self) -> u64 {
        Self::open(self.process()).map(|request| request.held).sum()
    }

    /// Those without a price. While one runs it counts too, or it is lost when the process is killed.
    fn uncounted(&self) -> u64 {
        let ended = self.events.iter();
        let ended = ended.filter(|event| matches!(event, Event::Ended { cost: None, .. }));
        let open = Self::open(&self.events).filter(|request| request.most().is_none());
        (ended.count() + open.count()) as u64
    }

    /// What ran when a process was killed counts as if it had cost all.
    fn spent(&self) -> u64 {
        let ended = self.events.iter().filter_map(|event| match event {
            Event::Ended { cost, .. } => *cost,
            _ => None,
        });
        let all: u64 = Self::open(&self.events).map(|request| request.held).sum();
        ended.sum::<u64>() + all - self.held()
    }

    fn over(&self) -> bool {
        let limit = |event: &Event| matches!(event, Event::NotSent(NotSent::Limit { .. }));
        self.round().iter().any(limit)
    }

    fn account(&self) -> Account {
        let guessed = self.events.iter().filter(|event| match event {
            Event::Ended { guess, .. } => *guess != Guess::No,
            _ => false,
        });
        let last = self.process().iter().rev().find_map(|event| match event {
            Event::Ended {
                id, by: Some(by), ..
            } => Some((self.request(*id).asked(), by)),
            _ => None,
        });
        Account {
            limit: self.limit(),
            spent: self.spent(),
            held: self.held(),
            uncounted: self.uncounted(),
            guessed: guessed.count() as u64,
            given: 0,
            choices: Choices::of(self.fast(), self.instead()),
            last: last.map(|(asked, by)| (asked.to_owned(), by.clone())),
            over: self.over(),
            waiting: self.waiting,
            damaged: false,
            unkept: self.unkept,
        }
    }

    fn request(&self, id: usize) -> &Request {
        let mut events = self.events.iter();
        events
            .find_map(|event| match event {
                Event::Sent(request) if request.id == id => Some(request),
                _ => None,
            })
            .unwrap()
    }

    /// Each thing once until the user does something, and that a model was asked once at all. Of
    /// each kind there are only so many, and then once that there are more.
    fn tell(&mut self, news: News) {
        fn told(events: &[Event]) -> impl Iterator<Item = &News> {
            events.iter().filter_map(|event| match event {
                Event::Told(news) => Some(news),
                _ => None,
            })
        }
        let asked = told(self.process()).filter(|news| matches!(news, News::Asked(_)));
        let others = told(self.round()).filter(|news| !matches!(news, News::Asked(_)));
        let known: Vec<&News> = asked.chain(others).collect();
        let of_the_kind = known.iter().filter(|told| kind(told) == kind(&news));
        // These are about the limit or the disk and not about a model.
        let once = matches!(kind(&news), "limit" | "busy" | "not kept");
        if known.contains(&&news) || once && of_the_kind.clone().count() > 0 {
            return;
        }
        let news = match of_the_kind.count() < EACH {
            true => news,
            false if known.contains(&&News::More) => return,
            false => News::More,
        };
        self.new.push(news.clone());
        self.events.push(Event::Told(news));
    }

    /// Tries to write it down.
    fn write(&mut self) {
        self.unkept = self.full;
        if !self.full {
            self.written = self.events.len();
        }
    }

    /// The user has chosen something.
    fn choose(&mut self, event: Event) {
        self.events.push(event);
        self.write();
    }

    /// `None` if it has to wait, for one that came earlier or for what others hold.
    /// `size` is that of the request in bytes. A token is no less than one of them, the API adds up
    /// to 1,000 tokens of its own, and another model may count half as many more.
    fn ask(&mut self, act: Ask<'_>, size: u64, is_next: bool) -> Result<Option<usize>, NotSent> {
        let (model, max_tokens, arrives) = act;
        if !is_next {
            return Ok(self.waits(model));
        }
        let input = 1_000 + size;
        let chosen = self.instead();
        let may: &[&str] = if [OPUS, FABLE].contains(&model) {
            &INSTEAD
        } else {
            &[]
        };
        let instead = may.iter().filter(|other| chosen.contains(*other));
        let instead = instead.map(|id| ((*id).to_owned(), other(input)));
        let mut request = Request {
            id: self.requests,
            arrives,
            fast: self.fast().contains(model),
            max_tokens,
            chain: once((model.to_owned(), input)).chain(instead).collect(),
            held: 0,
        };
        let refused = self.limit().and_then(|limit| {
            let left = limit.saturating_sub(self.spent());
            let free = left.saturating_sub(self.held());
            loop {
                let Some(needs) = request.most() else {
                    return Some(NotSent::Unpriced);
                };
                match () {
                    () if needs <= free => return None,
                    // Rather without the last of the other models than not at all.
                    () if request.chain.len() > 1 => drop(request.chain.pop()),
                    () if needs <= left => return Some(NotSent::Busy { needs }),
                    () => return Some(NotSent::Limit { needs, left }),
                }
            }
        });
        match refused {
            Some(NotSent::Busy { .. }) => return Ok(self.waits(model)),
            Some(why) => return Err(self.refuse(model, why)),
            None => {}
        }
        if self.full && self.limit().is_some() {
            self.unkept = true;
            return Err(self.refuse(model, NotSent::NotKept));
        }
        request.held = request.most().unwrap_or_default();
        let id = request.id;
        self.requests += 1;
        self.events.push(Event::Sent(request));
        self.write();
        Ok(Some(id))
    }

    fn waits(&mut self, model: &str) -> Option<usize> {
        let model = model.to_owned();
        let why = NotSent::Busy { needs: 0 };
        self.tell(News::NotSent { model, why });
        None
    }

    fn refuse(&mut self, model: &str, why: NotSent) -> NotSent {
        self.events.push(Event::NotSent(why));
        let model = model.to_owned();
        self.tell(News::NotSent { model, why });
        why
    }

    fn end(&mut self, id: usize, cost: Option<u64>, guess: Guess, by: Option<String>) {
        self.events.push(Event::Ended {
            id,
            cost,
            guess,
            by,
        });
        self.write();
    }

    /// `costs` is what it has cost for real, and `long` how many tokens can have been written since
    /// it was sent. Returns why that cannot be, if it cannot.
    fn settle(&mut self, id: usize, how: &How, costs: u64, long: u64) -> Result<(), String> {
        let request = self.request(id).clone();
        let asked = request.asked().to_owned();
        if request.arrives {
            self.tell(News::Asked(asked.clone()));
        }
        let within = |low: Option<u64>, high: Option<u64>| match low.zip(high) {
            Some((low, high)) if (low..=high).contains(&costs) => Ok(Some(costs)),
            None if costs == 0 => Ok(None),
            _ => Err(format!(
                "{request:?} has cost {costs} and not {low:?} to {high:?}"
            )),
        };
        // All that they read, of those that were asked before this one.
        let before = |by: usize| {
            let before = request.chain[..by].iter();
            before
                .map(|(model, input)| request.unsaid(model, *input, 0))
                .sum::<Option<u64>>()
        };
        let mut by = None;
        let mut refuses = false;
        let mut in_full = false;
        let (cost, guess) = match how {
            _ if !request.arrives => (Some(0), Guess::No),
            How::Error => (Some(0), Guess::No),
            How::Answer {
                by: at,
                output,
                late,
                refuses: last,
            } => {
                refuses = *last;
                let answered = request.chain[..=*at].iter();
                let cost = answered.enumerate().map(|(place, (model, _))| {
                    let (input, output) = attempt(place, place == *at, *output, *late);
                    request.cost(model, input, 0, output)
                });
                by = Some(*at);
                (cost.sum(), Guess::No)
            }
            How::Unsaid => (request.most(), Guess::Yes),
            How::Cut { by: at } => {
                by = *at;
                let mut later = self.events.iter().rev();
                let stopped = later
                    .find_map(|event| match event {
                        Event::Stopped => Some(true),
                        Event::Sent(request) if request.id == id => Some(false),
                        _ => None,
                    })
                    .unwrap();
                let of_three = |event: &&Event| {
                    matches!(
                        event,
                        Event::Ended {
                            guess: Guess::OneOfThree,
                            ..
                        }
                    )
                };
                let three = self.events.iter().filter(of_three).count() >= 3;
                let guess = match stopped || self.limit().is_none() {
                    true => Guess::Yes,
                    false => Guess::OneOfThree,
                };
                in_full = guess == Guess::OneOfThree && three;
                let guessed = |answer: u64| {
                    let at = at.unwrap_or_default();
                    let (model, input) = &request.chain[at];
                    let answers = match by {
                        Some(_) => {
                            request.cost(model, INPUT, 0, answer.max(BEGUN.min(request.max_tokens)))
                        }
                        None => request.unsaid(model, *input, answer),
                    };
                    Some(before(at)? + answers?)
                };
                let cost = match in_full {
                    true => request.most(),
                    false => within(guessed(0), guessed(long))?,
                };
                (cost, if in_full { Guess::Yes } else { guess })
            }
        };
        let by = by.map(|at| request.chain[at].0.clone());
        if let Some(by) = by.clone().filter(|by| *by != asked) {
            let asked = asked.clone();
            self.tell(News::Instead { asked, by });
        }
        if matches!(how, How::Unsaid) && request.arrives {
            self.tell(News::Unsaid(asked.clone()));
        }
        // Whoever could answer instead was not asked.
        if refuses && request.chain.len() == 1 && [OPUS, FABLE].contains(&&*asked) {
            let chosen = !self.instead().is_empty();
            let model = asked;
            self.tell(News::Refused { model, chosen });
        }
        self.end(id, cost, guess, by);
        if in_full {
            self.tell(News::InFull);
        }
        Ok(())
    }

    fn restart(&mut self) {
        self.events.truncate(self.written);
        self.events.push(Event::Restarted);
        self.written = self.events.len();
        self.unkept = false;
        self.waiting = 0;
    }
}

fn kind(news: &News) -> &'static str {
    match news {
        News::Asked(_) => "asked",
        News::Instead { .. } => "instead",
        News::Refused { .. } => "refused",
        News::Closed { .. } => "closed",
        News::NotSent { why, .. } => reason(*why),
        News::InFull => "in full",
        News::Unsaid(_) => "unsaid",
        News::More => "more",
    }
}

fn reason(why: NotSent) -> &'static str {
    match why {
        NotSent::Limit { .. } => "limit",
        NotSent::Busy { .. } => "busy",
        NotSent::Unpriced => "no price",
        NotSent::Image => "image",
        NotSent::Damaged => "damaged",
        NotSent::NotKept => "not kept",
        NotSent::Estimated => "estimated",
    }
}

/// How often the runs came to what they have to come to.
#[derive(Debug, Default)]
struct Reached(RefCell<BTreeMap<&'static str, u32>>);

impl Reached {
    fn count(&self, what: &'static str, comes: bool) {
        *self.0.borrow_mut().entry(what).or_default() += u32::from(comes);
    }
}

/// The real one, beside the model.
struct Both<'a> {
    spending: Spending,
    news: mpsc::Receiver<News>,
    records: Records,
    running: Vec<(usize, Open, Instant)>,
    /// In the order in which they came, with what they ask for.
    waiting: Vec<(String, u64, bool, String, Place)>,
    texts: u32,
    model: Model,
    /// What the user has heard since they did something, and which models of this process.
    heard: Vec<News>,
    asked: BTreeSet<String>,
    /// The limit has refused something since then.
    refused: bool,
    names: BTreeSet<String>,
    reached: &'a Reached,
}

/// The model, `max_tokens` and whether the API gets it.
type Ask<'a> = (&'a str, u64, bool);

type Tried<T = ()> = Result<T, TestCaseError>;

fn begin(kept: Option<Kept>) -> (Spending, mpsc::Receiver<News>, Records) {
    let records = Records::default();
    let ledger = Ledger::new(kept.clone().unwrap_or_default());
    records.all.lock().unwrap().extend(kept);
    // Nothing here waits so long that the user would not have stopped it.
    let (spending, news) = Spending::with(ledger, records.keep(), Duration::MAX);
    (spending, news, records)
}

/// The clock may stand still between two calls.
fn tick() {
    let now = Instant::now();
    while Instant::now() == now {}
}

impl<'a> Both<'a> {
    fn new(reached: &'a Reached) -> Self {
        let (spending, news, records) = begin(None);
        Self {
            spending,
            news,
            records,
            running: Vec::new(),
            waiting: Vec::new(),
            texts: 0,
            model: Model::default(),
            heard: Vec::new(),
            asked: BTreeSet::new(),
            refused: false,
            names: BTreeSet::new(),
            reached,
        }
    }

    fn account(&self) -> Account {
        self.spending.account().borrow().clone()
    }

    fn act(&mut self, act: &Act) -> Tried {
        let before = self.account();
        let user = match act {
            Act::Limit(limit) => {
                self.spending.change(|ledger| ledger.set_limit(*limit));
                self.model.choose(Event::Limit(*limit));
                true
            }
            Act::Fast(model, on) => {
                let change = |ledger: &mut Ledger| ledger.choices().switch_fast(model, *on);
                self.spending.change(change);
                self.model.choose(Event::Fast(model, *on));
                true
            }
            Act::Instead(model, on) => {
                let change = |ledger: &mut Ledger| ledger.choices().switch_fallback(model, *on);
                self.spending.change(change);
                self.model.choose(Event::Instead(model, *on));
                true
            }
            Act::Write => {
                self.spending.asked_again();
                self.model.events.push(Event::Wrote);
                true
            }
            _ => false,
        };
        if user {
            self.heard.clear();
            self.refused = false;
        }
        match act {
            Act::Ask {
                model,
                max_tokens,
                arrives,
            } => drop(self.ask((model, *max_tokens, *arrives))?),
            Act::Invent {
                first,
                names,
                priced,
            } => {
                for name in *first..first + names {
                    let model = if *priced { HAIKU } else { UNPRICED };
                    let name = format!("{model}-{}", 20_000_000 + name);
                    if self.ask((&name, 1, true))? {
                        self.end(self.running.len() - 1, &How::Error)?;
                    }
                }
            }
            Act::End { which, how } if !self.running.is_empty() => {
                self.end(which % self.running.len(), how)?;
            }
            Act::Stop => {
                self.spending.stopped();
                tick();
                self.model.events.push(Event::Stopped);
                // That ends what has not begun too, and it costs nothing.
                let waits = !self.waiting.is_empty();
                self.reached.count("stopped while one waits", waits);
                self.waiting.clear();
                self.model.waiting = 0;
            }
            Act::Disk(full) => {
                self.records.full.store(*full, Ordering::Relaxed);
                self.model.full = *full;
            }
            Act::Restart => {
                let running = !self.running.is_empty();
                self.reached.count("killed while a request runs", running);
                let without = self.running.iter().any(|(id, ..)| {
                    let request = self.model.request(*id);
                    request.most().is_none()
                });
                let what = "killed while a request without a price runs";
                self.reached.count(what, without);
                let (spending, news, records) = begin(self.records.last());
                records.full.store(self.model.full, Ordering::Relaxed);
                // What still runs writes only to the old records.
                (self.spending, self.news, self.records) = (spending, news, records);
                self.running.clear();
                self.waiting.clear();
                self.model.restart();
                self.heard.clear();
                self.asked.clear();
                self.refused = false;
                let now = self.account();
                if !before.unkept {
                    prop_assert_eq!(now.spent, before.spent + before.held);
                    prop_assert_eq!((now.limit, now.choices), (before.limit, before.choices));
                    prop_assert_eq!(now.guessed, before.guessed);
                    prop_assert_eq!(now.uncounted, before.uncounted);
                }
            }
            _ => {}
        }
        self.compare()?;
        // Each that was told looks again, in its turn.
        while !self.waiting.is_empty() {
            let (model, max_tokens, arrives, text, place) = self.waiting.remove(0);
            let told = place.has_changed();
            let before = self.waiting.len();
            self.asks((&model, max_tokens, arrives), text, place, true)?;
            if self.waiting.len() > before {
                break;
            }
            prop_assert!(told, "nobody told it that it need not wait");
            self.reached.count("has waited", true);
        }
        Ok(())
    }

    /// Both say the same.
    fn compare(&mut self) -> Tried {
        let account = self.account();
        prop_assert_eq!(&account, &self.model.account());
        prop_assert!(account.over || !self.refused, "it is not said any more");
        let news: Vec<News> = std::iter::from_fn(|| self.news.try_recv().ok()).collect();
        prop_assert_eq!(&news, &std::mem::take(&mut self.model.new));
        for news in &news {
            self.reached.count(kind(news), true);
            if let News::Asked(model) = news {
                self.asked.insert(model.clone());
            }
        }
        self.heard.extend(news);
        Ok(())
    }

    /// True if it was sent.
    fn ask(&mut self, act: Ask<'_>) -> Tried<bool> {
        // No two are the same, so the API has counted none before.
        self.texts += 1;
        let text = format!("{:06}", self.texts);
        let place = self.spending.place();
        self.asks(act, text, place, self.waiting.is_empty())
    }

    fn asks(&mut self, act: Ask<'_>, text: String, mut place: Place, next: bool) -> Tried<bool> {
        let (model, max_tokens, arrives) = act;
        let body = format!(
            r#"{{"model":"{model}","max_tokens":{max_tokens},"messages":[{{"role":"user","content":[{{"type":"text","text":"{text}"}}]}}],"stream":true}}"#
        );
        self.names.insert(model.to_owned());
        let many = self.names.len() > 32;
        let before = self.account();
        let answer = ask_at(&self.spending, &body, &mut place);
        // The last bracket is no token of its own.
        let expected = self.model.ask(act, body.len() as u64 - 1, next);
        // Those behind it are in `waiting`, and so is every one that came before it.
        let waits = matches!(answer, Ok(None));
        self.model.waiting = self.waiting.len() + usize::from(waits);
        self.compare()?;
        let now = self.account();
        let why = match (answer, expected) {
            (Ok(Some(mut open)), Ok(Some(id))) => {
                let begun = Instant::now();
                if arrives {
                    open.sent();
                    tick();
                }
                self.running.push((id, open, begun));
                // Whatever else happens, together they never may cost more than the limit.
                if let Some(limit) = now.limit {
                    prop_assert!(now.spent + now.held <= limit, "{now:?}");
                }
                let reached = self.reached;
                reached.count("sent after the limit has refused another one", now.over);
                reached.count("sent while another one waits", now.waiting > 0);
                return Ok(true);
            }
            (Err(why), Err(expected)) => {
                prop_assert_eq!(why, expected);
                why
            }
            (Ok(None), Ok(None)) => {
                prop_assert_eq!((now.spent, now.held), (before.spent, before.held));
                let waits = (model.to_owned(), max_tokens, arrives, text, place);
                let at = if next { 0 } else { self.waiting.len() };
                self.waiting.insert(at, waits);
                return Ok(false);
            }
            (answer, expected) => {
                let answer = answer.map(|open| open.is_some());
                let differs = format!("sent: {answer:?}, and not {expected:?}");
                return Err(TestCaseError::fail(differs));
            }
        };
        prop_assert_eq!((now.spent, now.held), (before.spent, before.held));
        self.refused |= matches!(why, NotSent::Limit { .. });
        let after = many && matches!(why, NotSent::Limit { .. });
        let what = "refused by the limit after more than 32 names";
        self.reached.count(what, after);
        let waits = why == NotSent::NotKept && now.waiting > 0;
        let what = "not kept while another one waits";
        self.reached.count(what, waits);
        // The user hears why nothing comes, whatever else code inside does.
        let mut heard = self.heard.iter();
        let told = heard.any(|news| match news {
            News::NotSent { why: told, .. } => reason(*told) == reason(why),
            _ => false,
        });
        let more = why == NotSent::Unpriced && self.heard.contains(&News::More);
        prop_assert!(told || more, "{why:?} is not told: {:?}", self.heard);
        Ok(false)
    }

    fn end(&mut self, which: usize, how: &How) -> Tried {
        let (id, mut open, begun) = self.running.remove(which);
        let request = self.model.request(id).clone();
        let mut how = how.clone();
        if let How::Answer { by, .. } | How::Cut { by: Some(by) } = &mut how {
            *by %= request.chain.len();
        }
        if let How::Answer { output, .. } = &mut how {
            *output = (*output).min(request.max_tokens);
        }
        let before = self.account();
        let usage = |(input, output): (u64, u64)| {
            format!(
                r#"{{"input_tokens":{input},"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":{output},"inference_geo":"global"}}"#
            )
        };
        if request.arrives {
            match &how {
                How::Error => open.free(),
                How::Unsaid => {
                    open.feed(b"{}");
                    open.whole();
                }
                How::Answer {
                    by,
                    output,
                    late,
                    refuses,
                } => {
                    let attempts = request.chain[..=*by].iter().enumerate();
                    let attempts = attempts.map(|(place, (model, _))| {
                        let usage = usage(attempt(place, place == *by, *output, *late));
                        usage.replacen('{', &format!(r#"{{"model":"{model}","#), 1)
                    });
                    let attempts: Vec<String> = attempts.collect();
                    let reason = if *refuses { "refusal" } else { "end_turn" };
                    let events = format!(
                        "data: {{\"type\":\"message_start\",\"message\":{{\"model\":\"{}\",\"usage\":{}}}}}\n\
                         data: {{\"type\":\"message_delta\",\"delta\":{{\"stop_reason\":\"{reason}\"}},\
                         \"usage\":{{\"input_tokens\":{INPUT},\"output_tokens\":{output},\"iterations\":[{}]}}}}\n",
                        request.chain[*by].0,
                        usage((INPUT, 1)),
                        attempts.join(",")
                    );
                    open.feed(events.as_bytes());
                    open.whole();
                }
                How::Cut { by: Some(by) } => {
                    let model = &request.chain[*by].0;
                    let usage = usage((INPUT, BEGUN.min(request.max_tokens)));
                    let event = format!(
                        "data: {{\"type\":\"message_start\",\"message\":{{\"model\":\"{model}\",\"usage\":{usage}}}}}\n"
                    );
                    open.feed(event.as_bytes());
                }
                How::Cut { by: None } => {}
            }
        }
        drop(open);
        // Fast mode writes the fastest, 625 tokens in a second.
        let long = u64::try_from(begun.elapsed().as_millis()).unwrap() + 1;
        let long = (long * 625).div_ceil(1_000).min(request.max_tokens);
        let now = self.account();
        prop_assert!(now.spent >= before.spent, "{before:?} {now:?}");
        // It costs no more than was held for it.
        prop_assert!(now.spent + now.held <= before.spent + before.held);
        let settled = self.model.settle(id, &how, now.spent - before.spent, long);
        settled.map_err(TestCaseError::fail)?;
        self.compare()?;
        let named = self.asked.contains(request.asked()) || self.heard.contains(&News::More);
        prop_assert!(named || !request.arrives, "{} is not told", request.asked());
        Ok(())
    }
}

fn acts() -> impl Strategy<Value = Vec<Act>> {
    let max_tokens = prop_oneof![Just(1_u64), Just(1_024), Just(8_192)];
    let model = prop::sample::select(&MODELS[..]);
    let ask = (model, max_tokens, 0_u8..10).prop_map(|(model, max_tokens, arrives)| Act::Ask {
        model,
        max_tokens,
        arrives: arrives > 0,
    });
    let invent =
        (0_u64..60, 1_u64..50, any::<bool>()).prop_map(|(first, names, priced)| Act::Invent {
            first,
            names,
            priced,
        });
    let how = prop_oneof![
        1 => Just(How::Error),
        4 => (0_usize..3, 0_u64..=8_192, any::<bool>(), any::<bool>()).prop_map(
            |(by, output, late, refuses)| How::Answer { by, output, late, refuses }
        ),
        1 => Just(How::Unsaid),
        4 => prop::option::of(0_usize..3).prop_map(|by| How::Cut { by }),
    ];
    let end = (any::<usize>(), how).prop_map(|(which, how)| Act::End { which, how });
    let limit = || prop::option::weighted(0.8, 0..DOLLAR / 2).prop_map(Act::Limit);
    let act = prop_oneof![
        8 => ask,
        1 => invent,
        6 => end,
        2 => limit(),
        1 => (prop::sample::select(&MODELS[..2]), any::<bool>())
            .prop_map(|(model, on)| Act::Fast(model, on)),
        1 => (prop::sample::select(&INSTEAD[..]), any::<bool>())
            .prop_map(|(model, on)| Act::Instead(model, on)),
        1 => Just(Act::Write),
        1 => Just(Act::Stop),
        1 => any::<bool>().prop_map(Act::Disk),
        1 => Just(Act::Restart),
    ];
    // Without a limit nothing is refused, so most begin with one.
    let rest = prop::collection::vec(act, 1..60);
    (limit(), rest).prop_map(|(limit, rest)| once(limit).chain(rest).collect())
}

#[test]
fn cp26_some_order_of_events_makes_the_costs_or_the_news_wrong() {
    // The same run every time. To search further, raise `PROPTEST_CASES` or set another
    // `PROPTEST_RNG_SEED`; proptest reads both into its default configuration.
    let from_environment = Config::default();
    let config = Config {
        rng_seed: match from_environment.rng_seed {
            RngSeed::Random => RngSeed::Fixed(0x0C26),
            RngSeed::Fixed(seed) => RngSeed::Fixed(seed),
        },
        failure_persistence: None,
        ..from_environment
    };
    let reached = Reached::default();
    let run = |acts: Vec<Act>| {
        let mut both = Both::new(&reached);
        acts.iter().try_for_each(|act| both.act(act))
    };
    TestRunner::new(config).run(&acts(), run).unwrap();
    let reached = reached.0.into_inner();
    // Every kind of news, but not that of the damaged record, and what is counted beside.
    assert_eq!(reached.len(), 10 + 8, "{reached:?}");
    assert!(reached.values().all(|times| *times > 0), "{reached:?}");
}
