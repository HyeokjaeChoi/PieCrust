/// # Cost limit
///
/// > **Not yet approved by the owner.** On approval, this paragraph is replaced by the date.
///
/// These are the rules from a request inside the sandbox until it goes out to the model, and of what the user hears (ADR 0015).
///
/// 1. A request sets aside its cost at its most expensive, and goes out only after that is written to disk. If it does not fit in what is
///    left of the limit after what was spent, it does not go out. If it would fit without what other requests set aside, it waits.
/// 2. When the answer ends, the set-aside amount is replaced by what the API says. If it says nothing, all of the set-aside amount counts as spent.
///    A cut-off answer is estimated. When the user did not stop it and there is a limit, it is estimated only up to `CUTS` times, and
///    after that all of the set-aside amount is counted. The user is told then. Only a request that went out before the user
///    stopped is seen as stopped by the user.
/// 3. Even if the session process dies, what was spent is not counted as less. A running request becomes all of its set-aside amount spent,
///    and a request of unknown price counts as once. If the last record was finished, the limit and the number of estimates stay too.
/// 4. If there is a limit and it cannot be written, it does not go out. Without a limit it goes out, and it shows that it could not be written.
/// 5. If the record is damaged, nothing goes out until the user sets or removes a limit, and the damaged record
///    is left as it is.
/// 6. The user is sure to hear the reason for a request that could not go out because of the limit, or that waits. Once is enough until the user
///    does something. No amount of other news takes this news's place. When one kind of news
///    is over `EACH`, it says once that there is more.
/// 7. The mark "the limit is reached" goes away only when the user does something. It stays even if code inside gets a small request
///    through.
///
/// 8. Requests that wait go out in the order in which they came, and a new one stands behind them. While one waits it costs nothing and sets
///    nothing aside. Its client can leave at any moment: the user stops the work, or the connection breaks.
/// 9. Nobody waits for nothing. The first one waits only while a request runs that has set aside what it needs, and looks again after every
///    change of what is shown of the account, as all that wait do. Then it goes out or is refused. That every request that runs ends is the work of the proxy.
///
/// Not here: the calculation of cost (tables and tokens), fast mode, fallback models, time. `CUTS` is a number per hour,
/// but here no hour passes, nor do the 10 seconds after the user stops. Unread news filling up is not here either.
/// That an answer is never more expensive than the set-aside amount is taken as true here.
///
/// Two more take from the limit and never wait. They add nothing that the events here do not do already. A web search or an image is refused
/// while anybody waits, and else when it does not fit beside what runs: that is a request that comes and whose client leaves at once, or one
/// that runs. What the user gives to another session comes out of what is free, before those that wait: that is a lower limit for them,
/// and a higher one if the other session is not made.
///
/// Rust counterparts: `policy::cost::Ledger` for the money, `proxy::spending` for what is told.
module spending {
  /// Requests that are sent in one behaviour, over all process runs, and that run together.
  const REQUESTS: int
  const TOGETHER: int
  /// What the user may set. No limit is always possible.
  const LIMITS: Set[int]
  /// Models without a price. Code inside can make up any number of names.
  const INVENTED: int
  const CUTS: int
  const EACH: int
  const CRASHES: int
  /// Writes that fail, over all process runs.
  const FAILS: int
  /// Keep the last input and its effects, which the replay reads.
  const FOR_REPLAY: bool

  type Model = Own | Invented(int)
  /// The most that it can cost, and 0 if nobody knows that.
  type Ask = { model: Model, needs: int }
  type Limit = NoLimit | UpTo(int)
  type End =
    | Unreached             // the API has not got it
    | Free                  // the API refused it
    | Counted(int)          // what the API says
    | Unsaid                // a whole answer that says nothing of its cost
    | Cut(int)              // broken off. A guess by the time that it took
  /// A request with its number, in the order in which they came.
  type Place = { id: int, ask: Ask }
  type Why = OverLimit | Busy | Unpriced | Damaged | NotKept
  type News =
    | Asked(Model)
    | NotSent({ model: Model, why: Why })
    | InFull                // from now on a cut answer counts in full
    | More                  // there is more of a kind than was told

  /// What outlives the process. `spent` has what is held in it.
  type Kept = { limit: Limit, spent: int, uncounted: int, guessed: int, cuts: int }
  type Record = Readable(Kept) | Unreadable
  type Ledger = {
    limit: Limit,
    spent: int,
    held: int,
    uncounted: int,         // requests without a price
    pending: int,           // of those, the ones that still run
    guessed: int,
    cuts: int,              // answers cut inside that were guessed under a limit
    stopped: Set[int],      // ran when the user stopped the work
    damaged: bool,
    unkept: bool,           // the last write failed
    over: bool,
    waiting: List[Place],
    told: Set[News],        // since the user did something, and every `Asked`
  }

  /// `works` says whether the disk takes what is written in this step.
  type Event =
    | Arrived({ id: int, ask: Ask, works: bool })
    | Again({ id: int, ask: Ask, works: bool }) // one that waits looks again
    | Left(int)             // the client of one that waits
    | Ended({ id: int, ask: Ask, end: End, works: bool })
    | LimitSet({ limit: Limit, works: bool })
    | Spoke
    | Stopped(Set[int])     // the requests that run
    | Closed(bool)          // the session ends by itself and writes once more, if the disk takes it

  type Effect =
    | Send
    | Wait
    | Refuse(Why)
    | Write(Kept)           // tried. Before `Send` in the same step, and else at some later time
    | Tell(News)

  // ---------------------------------------------------------- state machine

  type Decision = { ledger: Ledger, effects: Set[Effect] }

  pure def ignore(l: Ledger): Decision = { ledger: l, effects: Set() }
  pure def also(d: Decision, e: Effect): Decision = { ...d, effects: d.effects.union(Set(e)) }

  pure def kept(l: Ledger): Kept =
    { limit: l.limit, spent: l.spent + l.held, uncounted: l.uncounted + l.pending, guessed: l.guessed, cuts: l.cuts }

  /// What is remembered of news. A refusal is about the limit and not about the model.
  pure def gist(n: News): News = match n {
    | NotSent(it) => if (it.why == Unpriced) n else NotSent({ model: Own, why: it.why })
    | _ => n
  }
  pure def alike(a: News, b: News): bool = match a {
    | Asked(_) => match b { | Asked(_) => true | _ => false }
    | NotSent(x) => match b { | NotSent(y) => x.why == y.why | _ => false }
    | _ => a == b
  }

  pure def tell(d: Decision, n: News): Decision = {
    val told = d.ledger.told
    val one = if (told.filter(other => alike(other, n)).size() < EACH) n else More
    if (told.contains(gist(n)) or told.contains(one)) d
    else { ...d, ledger: { ...d.ledger, told: told.union(Set(gist(one))) } }.also(Tell(one))
  }

  /// A damaged record stays until the user has said how to go on.
  pure def save(d: Decision, works: bool): Decision =
    if (d.ledger.damaged) d
    else { ...d, ledger: { ...d.ledger, unkept: not(works) } }.also(Write(kept(d.ledger)))

  pure def refuse(l: Ledger, ask: Ask, why: Why): Decision =
    ignore(l).also(Refuse(why)).tell(NotSent({ model: ask.model, why: why }))

  pure def hold(l: Ledger, ask: Ask): Ledger = {
    ...l,
    held: l.held + ask.needs,
    pending: l.pending + if (ask.needs == 0) 1 else 0,
  }
  pure def release(l: Ledger, ask: Ask): Ledger = {
    ...l,
    held: l.held - ask.needs,
    pending: l.pending - if (ask.needs == 0) 1 else 0,
  }
  pure def admit(l: Ledger, ask: Ask, works: bool): Decision =
    if (not(works) and l.limit != NoLimit) refuse(l, ask, NotKept).save(works)
    else ignore(hold(l, ask)).save(works).also(Send)

  pure def stand(l: Ledger, ask: Ask): Decision =
    ignore(l).also(Wait).tell(NotSent({ model: ask.model, why: Busy }))
  pure def wait(l: Ledger, place: Place): Decision = stand({ ...l, waiting: l.waiting.append(place) }, place.ask)
  pure def leave(l: Ledger, id: int): Ledger = { ...l, waiting: l.waiting.select(other => other.id != id) }

  /// Nobody came before it.
  pure def decide(l: Ledger, place: Place, works: bool): Decision = {
    val ask = place.ask
    if (l.damaged) refuse(l, ask, Damaged)
    else match l.limit {
      | NoLimit => admit(l, ask, works)
      | UpTo(limit) =>
          if (ask.needs == 0) refuse(l, ask, Unpriced)
          else if (l.spent + l.held + ask.needs <= limit) admit(l, ask, works)
          else if (l.spent + ask.needs <= limit) wait(l, place)
          else refuse({ ...l, over: true }, ask, OverLimit)
    }
  }
  pure def arrive(l: Ledger, place: Place, works: bool): Decision =
    if (l.waiting.length() > 0) wait(l, place) else decide(l, place, works)
  /// It keeps its place if it has to wait on.
  pure def again(l: Ledger, place: Place, works: bool): Decision = {
    val d = decide(leave(l, place.id), place, works)
    if (l.waiting.head().id != place.id or d.effects.contains(Wait)) stand(l, place.ask) else d
  }

  /// What the proxy shows of the account. Whoever waits looks again when this changes.
  type Shown = {
    limit: Limit, spent: int, held: int, uncounted: int, guessed: int, damaged: bool, unkept: bool, over: bool, waiting: int,
  }
  pure def shown(l: Ledger): Shown = {
    limit: l.limit, spent: l.spent, held: l.held, uncounted: kept(l).uncounted, guessed: l.guessed,
    damaged: l.damaged, unkept: l.unkept, over: l.over, waiting: l.waiting.length(),
  }

  /// A request without a price costs an amount that nobody knows.
  pure def spend(l: Ledger, ask: Ask, cost: int): Ledger =
    if (ask.needs == 0) { ...l, uncounted: l.uncounted + 1 } else { ...l, spent: l.spent + cost }

  pure def settle(before: Ledger, id: int, ask: Ask, end: End): Decision = {
    val l = release(before, ask)
    match end {
      | Unreached => ignore(l)
      | Free => ignore(l)
      | Counted(cost) => ignore(spend(l, ask, cost))
      | Unsaid => ignore(spend({ ...l, guessed: l.guessed + 1 }, ask, ask.needs))
      | Cut(guess) => {
          val counts = not(l.stopped.contains(id)) and l.limit != NoLimit
          val after = { ...l, guessed: l.guessed + 1 }
          if (counts and l.cuts >= CUTS) ignore(spend(after, ask, ask.needs)).tell(InFull)
          else ignore(spend({ ...after, cuts: l.cuts + if (counts) 1 else 0 }, ask, guess))
        }
    }
  }

  /// The user did something, so what was told before may be told again.
  pure def beginAnew(l: Ledger): Ledger =
    { ...l, over: false, told: l.told.filter(n => alike(n, Asked(Own))) }

  pure def onEvent(l: Ledger, event: Event): Decision = match event {
    | Arrived(a) => arrive(l, { id: a.id, ask: a.ask }, a.works)
    | Again(a) => again(l, { id: a.id, ask: a.ask }, a.works)
    | Left(id) => ignore(leave(l, id))
    | Ended(e) => {
        val d = settle(l, e.id, e.ask, e.end)
        (if (e.end == Unreached) d else d.tell(Asked(e.ask.model))).save(e.works)
      }
    | LimitSet(s) => ignore({ ...beginAnew(l), limit: s.limit, damaged: false }).save(s.works)
    | Spoke => ignore(beginAnew(l))
    | Stopped(ids) => ignore({ ...l, stopped: ids })
    | Closed(works) => ignore(l).save(works)
  }

  pure val NOTHING: Kept = { limit: NoLimit, spent: 0, uncounted: 0, guessed: 0, cuts: 0 }
  /// A new process goes on with what the disk says.
  pure def recover(r: Record): Ledger = {
    val k = match r {
      | Readable(it) => it
      | Unreadable => NOTHING
    }
    {
      limit: k.limit, spent: k.spent, held: 0, uncounted: k.uncounted, pending: 0, guessed: k.guessed,
      cuts: k.cuts, stopped: Set(), damaged: r == Unreadable, unkept: false, over: false, waiting: List(), told: Set(),
    }
  }

  // ------------------------------------------------------------ environment

  pure val ASKS: Set[Ask] = 1.to(INVENTED).map(n => { model: Invented(n), needs: 0 })
    .union(Set({ model: Own, needs: 2 }, { model: Own, needs: 3 }))
  def limits: Set[Limit] = LIMITS.map(n => UpTo(n)).union(Set(NoLimit))
  /// What the API can say of a request. It never costs more than was held for it.
  pure val ENDS: Set[End] = Set(Unreached, Free, Counted(1), Unsaid, Cut(1))

  type Fault =
    | PastTheLimit
    | NothingInTheWay       // refused or waits, though it had to be sent, or for another reason
    | OutOfTurn             // before one that came earlier
    | SentUnwritten         // a request under a limit, before its cost was on the disk
    | WrittenWrong          // other numbers than these, or nothing though they have changed
    | Forgotten             // a restart counts less than was spent
    | Untold(Why)
    | AskedUntold
    | FullUntold
    | ToldTwice
  type Watch = {
    life: int,
    dying: bool,
    came: int,              // requests that were sent or had to wait
    names: int,             // that were made up so far
    running: int -> Ask,
    waiting: int -> Ask,
    woken: Set[int],        // what is shown has changed since these have looked
    limit: Limit,           // as the user set it, or found it after a restart
    damaged: bool,
    // What the answers that ended cost. One that was cut off may have cost all that was held for
    // it. ADR 0015 lets the rest go if the user cut it, and `guesses` times if not.
    spent: int,
    guesses: int,
    mayBeCut: Set[int],     // ran when the user stopped the work
    uncounted: int,
    guessed: int,
    fails: int,
    broken: bool,           // the last write failed
    unwritten: bool,        // since a request was sent without its record, none was sent with one
    over: bool,
    heard: Set[News],       // since the user did something, and every `Asked`
    faults: Set[Fault],
  }
  type Input = Boot | Deliver({ id: int, event: Event }) | CrashLeaving(Record)

  var ledger: Ledger
  var input: Input
  var effects: Set[Effect]
  /// What a process that is killed now leaves.
  var disk: Record
  var watch: Watch

  pure def heldBy(w: Watch): int = w.running.keys().fold(0, (acc, id) => acc + w.running.get(id).needs)
  pure def blame(w: Watch, is: bool, f: Fault): Watch =
    if (is) { ...w, faults: w.faults.union(Set(f)) } else w

  pure def toldIn(es: Set[Effect]): Set[News] = es.fold(Set(), (acc, e) => match e {
    | Tell(n) => acc.union(Set(n))
    | _ => acc
  })
  pure def writtenIn(es: Set[Effect]): Set[Record] = es.fold(Set(), (acc, e) => match e {
    | Write(k) => acc.union(Set(Readable(k)))
    | _ => acc
  })
  /// What the record has to say.
  pure def truth(w: Watch): Record = Readable({
    limit: w.limit,
    spent: w.spent + heldBy(w),
    uncounted: w.uncounted + w.running.keys().filter(id => w.running.get(id).needs == 0).size(),
    guessed: w.guessed,
    cuts: w.guesses,
  })

  /// It no longer waits.
  pure def gone(w: Watch, id: int): Watch =
    { ...w, waiting: w.waiting.keys().exclude(Set(id)).mapBy(other => w.waiting.get(other)) }
  pure def first(w: Watch): int = w.waiting.keys().fold(0, (acc, id) => if (acc == 0 or id < acc) id else acc)

  pure def noteNews(w: Watch, es: Set[Effect]): Watch = {
    val news = toldIn(es)
    { ...w, heard: w.heard.union(news) }.blame(news.intersect(w.heard) != Set(), ToldTwice)
  }
  /// After `noteNews`: whether the user has heard why this request was not sent.
  pure def heardWhy(w: Watch, model: Model, why: Why): bool =
    if (why == Unpriced) w.heard.contains(More) or w.heard.contains(NotSent({ model: model, why: why }))
    else w.heard.exists(n => match n { | NotSent(it) => it.why == why | _ => false })

  /// Whether requests that run have set aside what this one needs.
  pure def isHeld(w: Watch, ask: Ask): bool = match w.limit {
    | NoLimit => false
    | UpTo(limit) => w.spent + ask.needs <= limit and w.spent + heldBy(w) + ask.needs > limit
  }
  /// The reason why it must not be sent, from what was spent and what runs. A set of at most one.
  pure def inTheWay(w: Watch, ask: Ask, works: bool): Set[Why] =
    if (w.damaged) Set(Damaged)
    else match w.limit {
      | NoLimit => Set()
      | UpTo(limit) =>
          if (ask.needs == 0) Set(Unpriced)
          else if (w.spent + ask.needs > limit) Set(OverLimit)
          else if (not(works) and not(isHeld(w, ask))) Set(NotKept)
          else Set()
    }

  /// What became of a request that came or has looked again.
  pure def noteAnswer(before: Watch, id: int, ask: Ask, works: bool, found: Record, es: Set[Effect]): Watch = {
    val w = { ...gone(before, id), names: match ask.model {
      | Own => before.names
      | Invented(n) => if (n > before.names) n else before.names
    } }
    val reasons = inTheWay(w, ask, works)
    val isFirst = w.waiting.keys().forall(other => other > id)
    val came = if (id > w.came) id else w.came
    if (es.contains(Send)) {
      val after = {
        ...w,
        came: came,
        running: w.running.put(id, ask),
        unwritten: not(works) and (w.unwritten or w.limit == NoLimit),
      }
      after
        .blame(reasons.exists(why => why != NotKept) or isHeld(w, ask), PastTheLimit)
        .blame(w.limit != NoLimit and found != truth(after), SentUnwritten)
        .blame(not(isFirst), OutOfTurn)
    }
    else es.fold(w, (acc, e) => match e {
      | Wait => { ...acc, came: came, waiting: acc.waiting.put(id, ask) }
          .blame(isFirst and (reasons != Set() or not(isHeld(w, ask))), NothingInTheWay)
          .blame(not(heardWhy(acc, ask.model, Busy)), Untold(Busy))
      | Refuse(why) => { ...acc, over: acc.over or why == OverLimit }
          .blame(not(reasons.contains(why)), NothingInTheWay).blame(not(heardWhy(acc, ask.model, why)), Untold(why))
      | _ => acc
    })
  }

  pure def noteEnd(before: Watch, id: int, end: End): Watch = {
    val ask = before.running.get(id)
    val w = { ...before, running: before.running.keys().exclude(Set(id)).mapBy(other => before.running.get(other)) }
    pure def costs(it: Watch, cost: int): Watch =
      if (ask.needs == 0) { ...it, uncounted: it.uncounted + 1 } else { ...it, spent: it.spent + cost }
    val after = match end {
      | Unreached => w
      | Free => w
      | Counted(cost) => w.costs(cost)
      | Unsaid => { ...w, guessed: w.guessed + 1 }.costs(ask.needs)
      | Cut(cost) => {
          val inside = not(w.mayBeCut.contains(id)) and w.limit != NoLimit
          val guess = w.guesses < CUTS or not(inside)
          { ...w, guessed: w.guessed + 1, guesses: w.guesses + if (guess and inside) 1 else 0 }
            .costs(if (guess) cost else ask.needs)
            .blame(not(guess) and not(w.heard.contains(InFull)), FullUntold)
        }
    }
    after.blame(end != Unreached and not(w.heard.contains(Asked(ask.model))) and not(w.heard.contains(More)), AskedUntold)
  }

  pure def noteUser(w: Watch): Watch =
    { ...w, over: false, heard: w.heard.filter(n => alike(n, Asked(Own))) }

  /// One event. `id` is of the request, and 0 for the user. Nobody waits for a write that comes
  /// after the event. If it is `late`, the process is killed before it is done.
  action deliver(id: int, event: Event, late: bool): bool = {
    val d = onEvent(ledger, event)
    val works = match event {
      | Arrived(a) => a.works
      | Again(a) => a.works
      | Left(_) => true
      | Ended(e) => e.works
      | LimitSet(s) => s.works
      | Spoke => true
      | Stopped(_) => true
      | Closed(it) => it
    }
    val tried = writtenIn(d.effects)
    val wakes = shown(d.ledger) != shown(ledger)
    val found = tried.filter(_ => works and not(late))
      .fold(disk, (_, record) => record)
    val w = match event {
      | Arrived(a) => watch.noteNews(d.effects).noteAnswer(id, a.ask, a.works, found, d.effects)
      | Again(a) => { ...watch, woken: watch.woken.exclude(Set(id)) }.noteNews(d.effects).noteAnswer(id, a.ask, a.works, found, d.effects)
      | Left(_) => gone(watch, id)
      | Ended(e) => watch.noteNews(d.effects).noteEnd(id, e.end)
      | LimitSet(s) => { ...noteUser(watch), limit: s.limit, damaged: false }.noteNews(d.effects)
      | Spoke => noteUser(watch).noteNews(d.effects)
      | Stopped(_) => { ...watch, mayBeCut: watch.running.keys() }
      | Closed(_) => watch
    }
    // What it has changed by waiting is no news to itself.
    val others = w.waiting.keys().exclude(if (d.effects.contains(Wait)) Set(id) else Set())
    val woken = if (wakes) others else w.woken.intersect(others)
    all {
      not(watch.dying),
      works or watch.fails < FAILS and tried != Set(),
      late implies watch.life <= CRASHES and works and tried != Set() and not(d.effects.contains(Send)),
      ledger' = d.ledger,
      input' = if (FOR_REPLAY) Deliver({ id: id, event: event }) else Boot,
      effects' = if (FOR_REPLAY) d.effects else Set(),
      disk' = found,
      watch' = (if (tried == Set()) { ...w, woken: woken }
        else { ...w, woken: woken, broken: not(works), fails: w.fails + if (works) 0 else 1, dying: late }
      ).blame(not(w.damaged) and tried != Set(truth(w)) and (tried != Set() or truth(w) != truth(watch)), WrittenWrong),
    }
  }

  action init = all {
    ledger' = recover(Readable(NOTHING)),
    input' = Boot,
    effects' = Set(),
    disk' = Readable(NOTHING),
    watch' = {
      life: 1, dying: false, came: 0, names: 0, running: Map(), waiting: Map(), woken: Set(), limit: NoLimit, damaged: false, spent: 0,
      guesses: 0, mayBeCut: Set(), uncounted: 0, guessed: 0, fails: 0, broken: false, unwritten: false, over: false,
      heard: Set(), faults: Set(),
    },
  }

  // Every action takes the sets it may pick from: `step` passes everything, a named run one value.

  action arrives(which: Set[Ask], disks: Set[bool]): bool = {
    nondet ask = which.oneOf()
    nondet works = disks.oneOf()
    all {
      watch.came < REQUESTS,
      watch.running.keys().size() < TOGETHER,
      deliver(watch.came + 1, Arrived({ id: watch.came + 1, ask: ask, works: works }), false),
    }
  }
  action looksAgain(ids: Set[int], disks: Set[bool]): bool = {
    nondet id = ids.oneOf()
    nondet works = disks.oneOf()
    deliver(id, Again({ id: id, ask: watch.waiting.get(id), works: works }), false)
  }
  action leaves(ids: Set[int]): bool = {
    nondet id = ids.oneOf()
    deliver(id, Left(id), false)
  }
  action ended(ids: Set[int], how: Set[End], disks: Set[bool], lates: Set[bool]): bool = {
    nondet id = ids.oneOf()
    val ask = watch.running.get(id)
    nondet end = how.oneOf()
    nondet works = disks.oneOf()
    nondet late = lates.oneOf()
    deliver(id, Ended({ id: id, ask: ask, end: end, works: works }), late)
  }
  action setLimit(which: Set[Limit], disks: Set[bool], lates: Set[bool]): bool = {
    nondet limit = which.oneOf()
    nondet works = disks.oneOf()
    nondet late = lates.oneOf()
    deliver(0, LimitSet({ limit: limit, works: works }), late)
  }
  action speak: bool = deliver(0, Spoke, false)
  action stop: bool = all { watch.running != Map(), deliver(0, Stopped(watch.running.keys()), false) }
  action close(disks: Set[bool]): bool = {
    nondet works = disks.oneOf()
    all { watch.running == Map(), watch.waiting == Map(), deliver(0, Closed(works), false) }
  }

  /// The process is killed. What ran may cost all that was held for it. From then on the numbers
  /// of the record count. The file may be damaged too.
  action crashAndRestart(damage: Set[bool]): bool = {
    nondet damaged = damage.oneOf()
    val found = if (damaged) Unreadable else disk
    val said = match found { | Readable(k) => k | Unreadable => NOTHING }
    val due = match truth(watch) { | Readable(k) => k | Unreadable => NOTHING }
    all {
      watch.life <= CRASHES,
      ledger' = recover(found),
      input' = if (FOR_REPLAY) CrashLeaving(found) else Boot,
      effects' = Set(),
      disk' = found,
      watch' = {
        ...watch,
        life: watch.life + 1,
        dying: false,
        running: Map(),
        waiting: Map(),
        woken: Set(),
        limit: said.limit,
        damaged: found == Unreadable,
        spent: said.spent,
        uncounted: said.uncounted,
        guessed: said.guessed,
        guesses: said.cuts,
        mayBeCut: Set(),
        broken: false,
        unwritten: false,
        over: false,
        heard: Set(),
      }.blame(found != Unreadable and not(watch.damaged) and
        if (watch.broken or watch.dying) not(watch.unwritten) and (said.spent < due.spent or said.uncounted < due.uncounted)
        else said != due, Forgotten),
    }
  }

  pure val ANY: Set[bool] = Set(true, false)
  /// The names are alike, so the next new one stands for all of them.
  def named: Set[Ask] = ASKS.filter(ask => match ask.model {
    | Own => true
    | Invented(n) => n == 1 or watch.names >= n - 1
  })

  action step = any {
    arrives(named, ANY),
    looksAgain(watch.woken, ANY),
    leaves(watch.waiting.keys()),
    ended(watch.running.keys(), ENDS, ANY, ANY),
    setLimit(limits, ANY, ANY),
    speak,
    stop,
    close(ANY),
    crashAndRestart(ANY),
  }

  // ------------------------------------------------------------- invariants

  /// 1. What was spent, what runs and the new request fit in the limit. More than that is only
  /// what ADR 0015 lets go, which `everyEndIsCounted` measures.
  invariant limitHolds = not(watch.faults.contains(PastTheLimit))
  invariant refusedForAReason = not(watch.faults.contains(NothingInTheWay))
  /// 1 and 4.
  invariant writtenBeforeSent = not(watch.faults.contains(SentUnwritten))
  /// 2 and 8. What runs is held for, what waits is not, and what has ended is counted or guessed, not twice and not less
  /// than ADR 0015 lets go.
  invariant everyEndIsCounted = and {
    ledger.held == heldBy(watch),
    ledger.spent == watch.spent,
    ledger.uncounted == watch.uncounted,
    ledger.guessed == watch.guessed,
    ledger.cuts == watch.guesses,
  }
  /// 3.
  invariant restartForgetsNothing = not(watch.faults.contains(Forgotten))
  invariant recordSaysWhatIsTrue = not(watch.faults.contains(WrittenWrong))
  invariant failedWriteIsShown = ledger.unkept == watch.broken
  /// 5.
  invariant damagedRecordStays = watch.damaged implies disk == Unreadable
  invariant limitIsTheUsers = ledger.limit == watch.limit and ledger.damaged == watch.damaged
  /// 6.
  invariant refusalIsTold = not(Set(OverLimit, Busy, Unpriced, Damaged, NotKept).exists(why =>
    watch.faults.contains(Untold(why))))
  invariant modelsAreTold = not(watch.faults.contains(AskedUntold))
  invariant fullCountIsTold = not(watch.faults.contains(FullUntold))
  invariant newsAreFew = not(watch.faults.contains(ToldTwice)) and
    watch.heard.forall(n => watch.heard.filter(other => alike(other, n)).size() <= EACH)
  /// 7.
  invariant overUntilTheUserActs = ledger.over == watch.over
  /// 8.
  invariant servedInOrder = not(watch.faults.contains(OutOfTurn))
  invariant whoLeftIsGone =
    ledger.waiting.foldl(Set(), (acc, place) => acc.union(Set(place.id))) == watch.waiting.keys()
  /// 9. With that every wait ends, because every request that runs does.
  invariant nobodyWaitsForNothing = watch.waiting == Map() or watch.woken.contains(first(watch)) or
    heldBy(watch) > 0 and isHeld(watch, watch.waiting.get(first(watch)))

  // Reachable states, so that an empty model fails.
  def heardOf(why: Why): bool = watch.heard.exists(n => match n { | NotSent(it) => it.why == why | _ => false })
  observation limitIsReached = watch.limit == UpTo(ledger.spent) and ledger.spent > 0
  observation twoRunBesideEachOther = watch.running.keys().size() == 2 and watch.limit != NoLimit
  observation refusedByTheLimit = watch.over
  observation cheapOneAfterARefusal = watch.over and watch.running != Map()
  observation waitsForAnother = watch.waiting != Map() and watch.woken == Set()
  observation twoWait = watch.waiting.keys().size() == 2
  observation secondOneWaitsAlone = watch.waiting.keys().size() == 1 and watch.came > 2 and first(watch) == watch.came
  observation unpricedUnderALimit = heardOf(Unpriced)
  observation diskIsFull = heardOf(NotKept)
  observation stoppedByTheUser = watch.guessed > watch.guesses and watch.limit != NoLimit and watch.mayBeCut != Set()
  observation countsInFull = watch.heard.contains(InFull)
  observation moreThanIsTold = watch.heard.contains(More)
  observation refusedAfterMore = watch.heard.contains(More) and heardOf(OverLimit)
  observation damagedAndAsked = heardOf(Damaged)
  observation goesOnAfterARestart = watch.life > 1 and ledger.spent > 0 and watch.limit != NoLimit
  observation sentWithoutARecord = watch.unwritten
  observation limitBelowWhatWasSpent = match watch.limit { | UpTo(n) => ledger.spent > n | NoLimit => false }
}
