//! What the requests to the LLM API cost, counted out here from what the API says.
//!
//! `piecrust_policy::cost` decides. This holds its ledger for the requests that run beside each
//! other, has each change written down, and tells the owner of the proxy.

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::mem::{Discriminant, discriminant, take};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use piecrust_policy::cost::{Choices, End, Hold, Kept, Ledger, NotSent, same, stand_ins};
use piecrust_policy::llm::{Checked, Upstream, shown};
use piecrust_policy::makers::{self, Maker};
use piecrust_policy::usage::Meter;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

/// Writes down what has to outlive this process. It may block, and is called on threads for that.
pub type Keep = Arc<dyn Fn(&Kept) -> io::Result<()> + Send + Sync>;

/// How long after the user has stopped the work a request may break off because of that.
const STOPPING: Duration = Duration::from_secs(10);
/// How long the requests may take to end once their proxy is gone.
const LAST: Duration = Duration::from_secs(2);
/// News of one kind until the user does something. Code inside can name any number of models, and
/// nothing that it does may keep another kind of news from the user.
const EACH: usize = 8;
/// News that wait to be read: more than there can be until the user does something.
const NEWS: usize = 8 * EACH;

/// What the user should hear of once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// A request for this model was sent. Code inside can ask any.
    Asked(String),
    /// Another model answered than the one that was asked.
    Instead { asked: String, by: String },
    /// The model refused to answer, and none was asked instead: the user has chosen none, or it
    /// may have cost more than is left.
    Refused { model: String, chosen: bool },
    /// The request was not sent.
    NotSent { model: String, why: NotSent },
    /// Something inside wanted to send the conversation to this maker, and the model that the user
    /// has chosen last is none of it. `left` if one before that was.
    Closed { maker: &'static str, left: bool },
    /// Too many answers were cut off. From now on each of them counts as if it had gone on.
    InFull,
    /// An answer of this model does not say what it costs. It counts as the most that it can.
    Unsaid(String),
    /// There is more of one kind than is told.
    More,
}

impl News {
    fn kind(&self) -> (Discriminant<Self>, Option<Discriminant<NotSent>>) {
        let why = match self {
            Self::NotSent { why, .. } => Some(discriminant(why)),
            _ => None,
        };
        (discriminant(self), why)
    }

    /// Whether whoever was told this knows the other one too.
    fn covers(&self, news: &Self) -> bool {
        match news {
            // They are about the limit and not the model, and the amounts change each time.
            Self::NotSent { why, .. } if !matches!(why, NotSent::Unpriced | NotSent::Image) => {
                self.kind() == news.kind()
            }
            _ => self == news,
        }
    }
}

/// How the session stands. All amounts are in millionths of a dollar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Account {
    pub limit: Option<u64>,
    pub spent: u64,
    /// For requests that still run.
    pub held: u64,
    /// Requests to models without a price, which are not in `spent`.
    pub uncounted: u64,
    /// Answers whose cost is a guess.
    pub guessed: u64,
    /// What other sessions got of the limit.
    pub given: u64,
    pub choices: Choices,
    /// The model that was asked last, and the one that answered.
    pub last: Option<(String, String)>,
    /// Since the user did something last, a request was not sent because it may have cost more than
    /// is left of the limit.
    pub over: bool,
    /// Requests that wait until others that run no longer hold what is left of the limit. A number,
    /// so that whoever waits hears of each that comes or leaves.
    pub waiting: usize,
    /// What was spent is not known, and nothing is sent before the user has set a limit or none.
    pub damaged: bool,
    /// The numbers could not be written down.
    pub unkept: bool,
}

/// What a session spends. Every clone is the same one.
#[derive(Clone)]
pub struct Spending(Arc<Shared>);

struct Shared {
    now: Mutex<Now>,
    /// Told when no request runs any more.
    over: Condvar,
    /// Held while a record is written, so that no older one replaces a newer one.
    writing: Mutex<()>,
    keep: Keep,
    account: watch::Sender<Account>,
    news: mpsc::Sender<News>,
    /// [`STOPPING`], and less in a test.
    stopping: Duration,
}

struct Now {
    ledger: Ledger,
    open: usize,
    last: Option<(String, String)>,
    unkept: bool,
    over: bool,
    /// The requests that wait, in the order in which they came.
    waiting: VecDeque<u64>,
    /// How many have waited.
    waited: u64,
    /// When the user stopped the work the last time.
    stopped: Option<Instant>,
    /// When the user dropped open side questions, oldest first.
    stopped_aside: VecDeque<Instant>,
    told: Vec<News>,
}

impl fmt::Debug for Spending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Spending")
            .field(&*self.0.account.borrow())
            .finish()
    }
}

impl Spending {
    pub fn new(ledger: Ledger, keep: Keep) -> (Self, mpsc::Receiver<News>) {
        Self::with(ledger, keep, STOPPING)
    }

    pub(crate) fn with(
        ledger: Ledger,
        keep: Keep,
        stopping: Duration,
    ) -> (Self, mpsc::Receiver<News>) {
        let (news, told) = mpsc::channel(NEWS);
        let now = Now {
            ledger,
            open: 0,
            last: None,
            unkept: false,
            over: false,
            waiting: VecDeque::new(),
            waited: 0,
            stopped: None,
            stopped_aside: VecDeque::new(),
            told: Vec::new(),
        };
        let spending = Self(Arc::new(Shared {
            account: watch::Sender::new(now.account()),
            now: Mutex::new(now),
            over: Condvar::new(),
            writing: Mutex::new(()),
            keep,
            news,
            stopping,
        }));
        (spending, told)
    }

    /// How it stands, and when that changes.
    pub fn account(&self) -> watch::Receiver<Account> {
        self.0.account.subscribe()
    }

    /// Does what the user decided, and writes it down aside.
    pub fn change(&self, change: impl FnOnce(&mut Ledger)) {
        let mut now = self.now();
        change(&mut now.ledger);
        now.begins_anew();
        self.show(&now);
        drop(now);
        self.save_aside();
    }

    /// What this session and each of so many others would get of the limit. See [`Ledger::share`].
    pub fn share(&self, others: u64) -> Result<Option<u64>, NotSent> {
        self.now().ledger.share(others)
    }

    /// Takes this much out of the limit for another session, and writes that down. Only then may
    /// that one be made: a process that is killed in between has counted too much and not too
    /// little. It blocks.
    pub fn give(&self, amount: u64) -> Result<(), NotSent> {
        let mut now = self.now();
        now.ledger.give(amount)?;
        self.show(&now);
        drop(now);
        if self.save() {
            return Ok(());
        }
        self.take_back(amount);
        Err(NotSent::NotKept)
    }

    /// The other session was not made after all. It blocks. If this cannot be written down, the
    /// next process counts too much.
    pub fn take_back(&self, amount: u64) {
        let mut now = self.now();
        now.ledger.take_back(amount);
        self.show(&now);
        drop(now);
        self.save();
    }

    /// The user has said something, so what was told before may be told again.
    pub fn asked_again(&self) {
        let mut now = self.now();
        now.begins_anew();
        self.show(&now);
    }

    /// The user has stopped the work. What breaks off now was not cut off by code inside.
    pub fn stopped(&self) {
        self.now().stopped = Some(Instant::now());
    }

    /// The user has dropped an open side question. Only one side-question request that began
    /// before this and actually breaks off may settle as stopped by the user.
    pub fn stopped_aside(&self) {
        let mut now = self.now();
        let stopping = self.0.stopping;
        now.stopped_aside.retain(|at| at.elapsed() < stopping);
        now.stopped_aside.push_back(Instant::now());
    }

    /// Waits until the requests of a proxy that was dropped are settled, and writes down what they
    /// have cost. It blocks.
    pub fn finish(&self) {
        let now = self.now();
        let over = self
            .0
            .over
            .wait_timeout_while(now, LAST, |now| now.open > 0);
        drop(over);
        self.save();
    }

    /// A request to this maker was refused.
    pub(crate) fn closed(&self, maker: &'static Maker, left: bool) {
        let maker = maker.name;
        self.tell(&mut self.now(), News::Closed { maker, left });
    }

    pub(crate) fn rules(&self) -> piecrust_policy::cost::Rules {
        self.now().ledger.rules().clone()
    }

    /// For a request that may have to wait.
    pub(crate) fn place(&self) -> Place {
        Place {
            spending: self.clone(),
            account: self.account(),
            number: None,
        }
    }

    /// Holds what the request may cost and writes that down. Only then may it be sent, so that a
    /// process that is killed has counted too much and not too little. `None` if it has to wait,
    /// for a request that came earlier or for what others hold: then nothing is held for it, and
    /// it asks again after [`Place::changed`]. It blocks.
    pub(crate) fn admit(
        &self,
        checked: Checked,
        place: &mut Place,
    ) -> Result<Option<(Upstream, Open)>, NotSent> {
        let model = checked.model();
        let mut now = self.now();
        let first = now.waiting.front().copied();
        let is_next = first.is_none() || first == place.number;
        let admitted = is_next.then(|| checked.admit(&mut now.ledger));
        let Some(admitted) = admitted.filter(|it| !matches!(it, Err(NotSent::Busy { .. }))) else {
            place.wait(&mut now);
            self.show(&now);
            let why = NotSent::Busy { needs: 0 };
            self.tell(&mut now, News::NotSent { model, why });
            // What changes from here on, under the same lock, is news to it.
            place.account.mark_unchanged();
            return Ok(None);
        };
        place.leave(&mut now);
        now.over |= matches!(admitted, Err(NotSent::Limit { .. }));
        self.show(&now);
        let (upstream, hold) = admitted.inspect_err(|&why| {
            let model = model.clone();
            self.tell(&mut now, News::NotSent { model, why });
        })?;
        match self.open(now, hold, None) {
            Ok(open) => Ok(Some((upstream, open))),
            Err(why) => {
                self.tell(&mut self.now(), News::NotSent { model, why });
                Err(why)
            }
        }
    }

    /// The same for a request that PieCrust writes itself, which is a web search or an image. The
    /// agent hears why one does not leave. What the user is told of the limit is about the requests
    /// of the conversation, and stays as it is. It blocks.
    pub(crate) fn admit_own(
        &self,
        maker: &Maker,
        hold: impl FnOnce(&mut Ledger) -> Result<Hold, NotSent>,
    ) -> Result<Open, NotSent> {
        let mut now = self.now();
        // What becomes free is for those that wait.
        if !now.waiting.is_empty() {
            return Err(NotSent::Busy { needs: 0 });
        }
        let hold = hold(&mut now.ledger).inspect_err(|&why| {
            // Only the user can choose another company, and may have set the limit later.
            if why == NotSent::Estimated {
                let model = maker.name.to_owned();
                self.tell(&mut now, News::NotSent { model, why });
            }
        })?;
        self.open(now, hold, Some(End::Unsaid))
    }

    /// Writes down what is held. The only error is that this failed under a limit.
    fn open(
        &self,
        mut now: MutexGuard<'_, Now>,
        hold: Hold,
        said: Option<End>,
    ) -> Result<Open, NotSent> {
        now.open += 1;
        self.show(&now);
        let limited = now.ledger.kept().limit.is_some();
        drop(now);
        let open = Open {
            spending: self.clone(),
            meter: Meter::of(hold.asked()),
            hold: Some(hold),
            said,
            sent: None,
            free: false,
            fee: None,
            whole: false,
            aside: false,
        };
        match self.save() || !limited {
            true => Ok(open),
            false => Err(NotSent::NotKept),
        }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn show(&self, now: &Now) {
        let account = now.account();
        self.0.account.send_if_modified(|shown| {
            let changed = *shown != account;
            *shown = account;
            changed
        });
    }

    fn tell(&self, now: &mut Now, news: News) {
        if now.told.iter().any(|told| told.covers(&news)) {
            return;
        }
        let kind = now.told.iter().filter(|told| told.kind() == news.kind());
        if kind.count() >= EACH {
            return self.tell(now, News::More);
        }
        // Without room it is told the next time.
        if self.0.news.try_send(news.clone()).is_ok() {
            now.told.push(news);
        }
    }

    /// For threads that must not wait for a disk.
    fn save_aside(&self) {
        let spending = self.clone();
        let save = move || {
            spending.save();
        };
        match Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(save)),
            Err(_) => save(),
        }
    }

    /// False if it failed. It blocks.
    fn save(&self) -> bool {
        let writing = self.0.writing.lock();
        let _writing = writing.unwrap_or_else(PoisonError::into_inner);
        let now = self.now();
        // The damaged record stays for as long as the user has not said how to go on.
        if now.ledger.is_damaged() {
            return true;
        }
        let kept = now.ledger.kept();
        drop(now);
        let saved = (self.0.keep)(&kept).is_ok();
        let mut now = self.now();
        if now.unkept == saved {
            now.unkept = !saved;
            self.show(&now);
        }
        saved
    }
}

impl Now {
    /// The user has done something.
    fn begins_anew(&mut self) {
        self.over = false;
        self.told.retain(|news| matches!(news, News::Asked(_)));
    }

    fn account(&self) -> Account {
        let kept = self.ledger.kept();
        Account {
            limit: kept.limit,
            spent: self.ledger.spent(),
            held: self.ledger.held(),
            uncounted: kept.uncounted,
            guessed: kept.guessed,
            given: kept.given,
            choices: kept.choices,
            last: self.last.clone(),
            over: self.over,
            waiting: self.waiting.len(),
            damaged: self.ledger.is_damaged(),
            unkept: self.unkept,
        }
    }
}

/// The place of a request among those that wait, once it has to. It is given up when this is
/// dropped, which costs nothing.
pub(crate) struct Place {
    spending: Spending,
    account: watch::Receiver<Account>,
    number: Option<u64>,
}

impl Place {
    /// Returns when it is worth asking again.
    pub(crate) async fn changed(&mut self) {
        // The other end is in `spending`.
        let _open = self.account.changed().await;
    }

    #[cfg(test)]
    pub(crate) fn has_changed(&self) -> bool {
        self.account.has_changed().unwrap()
    }

    fn wait(&mut self, now: &mut Now) {
        if self.number.is_none() {
            self.number = Some(now.waited);
            now.waiting.push_back(now.waited);
            now.waited += 1;
        }
    }

    fn leave(&mut self, now: &mut Now) {
        if let Some(number) = self.number.take() {
            now.waiting.retain(|other| *other != number);
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if self.number.is_some() {
            let spending = self.spending.clone();
            let mut now = spending.now();
            self.leave(&mut now);
            spending.show(&now);
        }
    }
}

/// A request that may be sent, until its answer has ended. What it cost is settled when this is
/// dropped, however that comes.
pub(crate) struct Open {
    spending: Spending,
    /// `None` once it is settled.
    hold: Option<Hold>,
    meter: Meter,
    /// What a web search or an image costs, which the meter does not read. Everything it can until its answer
    /// is there.
    said: Option<End>,
    /// `None` if the API has not got it.
    sent: Option<Instant>,
    /// The API has refused it.
    free: bool,
    /// What it costs all the same.
    fee: Option<u64>,
    whole: bool,
    /// A side question of the user, matched against [`Now::stopped_aside`] instead of
    /// [`Now::stopped`].
    aside: bool,
}

impl Open {
    pub(crate) fn mark_aside(&mut self) {
        self.aside = true;
    }

    pub(crate) fn instead(&self) -> impl Iterator<Item = &str> {
        self.hold.iter().flat_map(Hold::instead)
    }

    pub(crate) fn sent(&mut self) {
        self.sent = Some(Instant::now());
    }

    /// The API has refused it with this status. It costs nothing, unless its maker takes a fee.
    pub(crate) fn refused(&mut self, status: u16) {
        self.free = true;
        let maker = self.hold.as_ref().and_then(|hold| makers::of(hold.asked()));
        self.fee = maker.and_then(|maker| maker.fee_for_refusal(status));
    }

    /// It costs nothing.
    #[cfg(test)]
    pub(crate) fn free(&mut self) {
        self.free = true;
    }

    /// The next piece of the answer.
    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        self.meter.feed(bytes);
    }

    /// What the answer to a web search or for an image says, whatever its status was.
    pub(crate) fn costs(&mut self, end: End) {
        self.free = false;
        self.said = Some(end);
    }

    /// The answer has come to its end.
    pub(crate) fn whole(&mut self) {
        self.whole = true;
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let Some(hold) = self.hold.take() else {
            return;
        };
        let spending = self.spending.clone();
        let mut now = spending.now();
        let asked = hold.asked().to_owned();
        let instead = hold.instead().count();
        let mut end = End::Free;
        // The model of a web search or an image is PieCrust's own choice, and no news.
        if self.sent.is_some() && self.said.is_none() {
            // As it was asked, so that it can be told from a chosen one. What is drawn is cleaned.
            // No model that can be chosen has a longer name than this.
            spending.tell(&mut now, News::Asked(asked.chars().take(129).collect()));
        }
        if let Some(sent) = self.sent.filter(|_| !self.free) {
            if let Some(by) = self.meter.answered() {
                let other = !same(&asked, by);
                let (asked, by) = (shown(&asked), shown(by));
                now.last = Some((asked.clone(), by.clone()));
                if other {
                    spending.tell(&mut now, News::Instead { asked, by });
                }
            }
            if self.meter.refused() && instead == 0 && !stand_ins(&asked).is_empty() {
                let chosen = &now.ledger.rules().choices.fallbacks;
                let chosen = stand_ins(&asked).iter().any(|id| chosen.contains(id));
                let model = shown(&asked);
                spending.tell(&mut now, News::Refused { model, chosen });
            }
            end = self.said.take().unwrap_or_else(|| {
                // One that was sent later is not what the user has stopped. A main-run abort does
                // not mark unrelated side questions as stopped by the user, and vice versa.
                let main_stopped = !self.aside
                    && now.stopped.is_some_and(|stopped| {
                        sent < stopped && stopped.elapsed() < spending.0.stopping
                    });
                let mut end =
                    take(&mut self.meter).end_of(self.whole, sent.elapsed(), main_stopped);
                if self.aside
                    && let End::Cut { by_user, .. } = &mut end
                {
                    let stopping = spending.0.stopping;
                    now.stopped_aside.retain(|at| at.elapsed() < stopping);
                    if let Some(index) = now.stopped_aside.iter().position(|at| sent < *at) {
                        now.stopped_aside.remove(index);
                        *by_user = true;
                    }
                }
                if end == End::Unsaid {
                    spending.tell(&mut now, News::Unsaid(shown(&asked)));
                }
                end
            });
        }
        if let Some(fee) = self.fee {
            end = End::Fee(fee);
        }
        // If it goes back, the last cuts count for longer.
        let clock = SystemTime::now().duration_since(UNIX_EPOCH);
        if now.ledger.settle(hold, end, clock.unwrap_or_default()) {
            spending.tell(&mut now, News::InFull);
        }
        now.open -= 1;
        if now.open == 0 {
            spending.0.over.notify_all();
        }
        spending.show(&now);
        drop(now);
        spending.save_aside();
    }
}
