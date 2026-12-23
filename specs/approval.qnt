/// Approval protocol of the session process.
///
/// `onEvent` and `recover` are the approval state machine. Everything below them
/// is what it does not control: the harness, the UIs, the timer, the disk, the
/// executor, and a crash. `watch` is written only by that part and is what the
/// invariants read, so a wrong state machine cannot hide behind its own state.
///
/// Rust counterpart: `approval::step` and `approval::recover`. Names match.
module approval {
  /// Requests that are stored in one behaviour, over all process runs. A refused
  /// or joined submission is not stored and does not count.
  const REQUESTS: int
  /// Requests that may wait for an answer, with the one on screen.
  const QUEUE_LIMIT: int
  const UIS: Set[str]
  const CRASHES: int
  /// Keep the last input and its effects, which the replay reads. The model
  /// checker needs several times as long with them, so it leaves them out.
  const FOR_REPLAY: bool

  type Ui = str
  type Host = str
  /// `process` is a fresh value for every start of the session process.
  type Id = { process: int, n: int }
  type Action = Push | HostCommand | OpenHost(Host)
  type Verdict = Allowed | Denied
  type Policy = Host -> Verdict

  type Answer = Approve | Deny
  type Outcome = Succeeded | Failed
  type Settlement =
    | Refused            // a UI said no
    | Expired
    | Aborted
    | Abandoned          // the requester is gone
    | Completed(Outcome)
    | Unknown            // it may have started before a crash
  type Phase =
    | Pending
    | RecordingIntent
    | Running
    | RecordingResult(Outcome)
    | Settled(Settlement)

  type Request = { act: Action, phase: Phase }
  type Manager = {
    process: int,
    next: int,
    uis: Set[Ui],
    hosts: Host -> Verdict, // the policy file, then the answers of this process run
    requests: Id -> Request,
  }

  type Entry = IntentOnly | Concluded(Settlement)
  type Journal = Id -> { act: Action, entry: Entry }

  type Event =
    | Submitted(Action)
    | RequesterGone(Id)
    | UiAttached(Ui)
    | UiDetached(Ui)
    | Answered({ ui: Ui, id: Id, answer: Answer })
    | TimerFired(Id)
    | AbortRequested(Id)
    | IntentRecorded(Id)
    | ActionFinished({ id: Id, outcome: Outcome })
    | ResultRecorded(Id)

  /// The reply to a submission.
  type Reply = Waiting(Id) | QueueFull | HostAllowed | HostDenied

  type Effect =
    | Respond(Reply)
    | StartTimer(Id)
    | Show({ ui: Ui, id: Id, act: Action })
    | Withdraw(Id)      // approved: every UI takes the question down
    | RecordIntent({ id: Id, act: Action })
    | Start({ id: Id, act: Action })
    | AllowHost({ id: Id, host: Host })
    | RecordResult({ id: Id, settlement: Settlement })
    | Announce({ id: Id, settlement: Settlement })
    | AcknowledgeAbort(Id)
    | AbortTooLate(Id)

  // ---------------------------------------------------------- state machine

  type Decision = { manager: Manager, effects: Set[Effect] }

  pure def ignore(m: Manager): Decision = { manager: m, effects: Set() }
  pure def reply(m: Manager, r: Reply): Decision = { manager: m, effects: Set(Respond(r)) }

  pure def has(m: Manager, id: Id): bool = m.requests.keys().contains(id)

  pure def move(m: Manager, id: Id, phase: Phase, effects: Set[Effect]): Decision = {
    manager: { ...m, requests: m.requests.setBy(id, r => { ...r, phase: phase }) },
    effects: effects,
  }

  pure def settle(m: Manager, id: Id, s: Settlement): Decision =
    m.move(id, Settled(s), Set(Announce({ id: id, settlement: s })))

  pure def pending(m: Manager): Set[Id] =
    m.requests.keys().filter(id => m.requests.get(id).phase == Pending)

  /// The request on screen: the oldest that waits. A set of at most one.
  pure def front(m: Manager): Set[Id] =
    pending(m).filter(id => pending(m).forall(other => id.n <= other.n))

  pure def isOpen(r: Request): bool = match r.phase {
    | Settled(_) => false
    | _ => true
  }

  pure def enqueue(m: Manager, act: Action): Decision =
    if (pending(m).size() >= QUEUE_LIMIT) m.reply(QueueFull)
    else {
      val id = { process: m.process, n: m.next }
      {
        manager: { ...m, next: m.next + 1, requests: m.requests.put(id, { act: act, phase: Pending }) },
        effects: Set(Respond(Waiting(id)), StartTimer(id)),
      }
    }

  pure def decide(m: Manager, event: Event): Decision =
    match event {
      | Submitted(act) => match act {
          | OpenHost(host) =>
              if (m.hosts.keys().contains(host))
                m.reply(if (m.hosts.get(host) == Allowed) HostAllowed else HostDenied)
              else {
                // A question is about a host, not about a connection.
                val same = m.requests.keys().filter(id =>
                  m.requests.get(id).act == act and isOpen(m.requests.get(id)))
                if (same == Set()) m.enqueue(act)
                else { manager: m, effects: same.map(id => Respond(Waiting(id))) }
              }
          | _ => m.enqueue(act)
        }
      | RequesterGone(id) =>
          if (not(m.has(id))) ignore(m)
          else match m.requests.get(id).act {
            | OpenHost(_) => ignore(m) // the answer still serves the next connection
            | _ =>
                if (Set(Pending, RecordingIntent).contains(m.requests.get(id).phase)) m.settle(id, Abandoned)
                else ignore(m)
          }
      | UiAttached(ui) => ignore({ ...m, uis: m.uis.union(Set(ui)) })
      | UiDetached(ui) => ignore({ ...m, uis: m.uis.exclude(Set(ui)) })
      | Answered(a) =>
          if (not(m.uis.contains(a.ui)) or not(front(m).contains(a.id))) ignore(m)
          else {
            val act = m.requests.get(a.id).act
            match a.answer {
              | Approve => m.move(a.id, RecordingIntent,
                  Set(Withdraw(a.id), RecordIntent({ id: a.id, act: act })))
              | Deny => match act {
                  | OpenHost(host) => { ...m, hosts: m.hosts.put(host, Denied) }.settle(a.id, Refused)
                  | _ => m.settle(a.id, Refused)
                }
            }
          }
      | TimerFired(id) =>
          if (pending(m).contains(id)) m.settle(id, Expired) else ignore(m)
      | AbortRequested(id) =>
          if (not(m.has(id))) ignore(m)
          else {
            val phase = m.requests.get(id).phase
            if (phase == Settled(Aborted)) { manager: m, effects: Set(AcknowledgeAbort(id)) }
            else if (phase == Pending or phase == RecordingIntent) {
              val d = m.settle(id, Aborted)
              { ...d, effects: d.effects.union(Set(AcknowledgeAbort(id))) }
            }
            else { manager: m, effects: Set(AbortTooLate(id)) }
          }
      | IntentRecorded(id) =>
          if (not(m.has(id))) ignore(m)
          else match m.requests.get(id).phase {
            | RecordingIntent => {
                val act = m.requests.get(id).act
                match act {
                  // The list of hosts is the state itself, so this is done at once.
                  | OpenHost(host) =>
                      { ...m, hosts: m.hosts.put(host, Allowed) }.move(id, RecordingResult(Succeeded), Set(
                        AllowHost({ id: id, host: host }),
                        RecordResult({ id: id, settlement: Completed(Succeeded) })))
                  | _ => m.move(id, Running, Set(Start({ id: id, act: act })))
                }
              }
            // It was aborted or abandoned while the intent was on its way to disk.
            // Close the entry, so that a later restart does not call it unknown.
            | Settled(s) => { manager: m, effects: Set(RecordResult({ id: id, settlement: s })) }
            | _ => ignore(m)
          }
      | ActionFinished(f) =>
          if (not(m.has(f.id))) ignore(m)
          else if (m.requests.get(f.id).phase != Running) ignore(m)
          else m.move(f.id, RecordingResult(f.outcome),
            Set(RecordResult({ id: f.id, settlement: Completed(f.outcome) })))
      | ResultRecorded(id) =>
          if (not(m.has(id))) ignore(m)
          else match m.requests.get(id).phase {
            | RecordingResult(outcome) => m.settle(id, Completed(outcome))
            | _ => ignore(m)
          }
    }

  /// Whatever changed, every attached UI shows the front of the queue.
  pure def onEvent(m: Manager, event: Event): Decision = {
    val d = decide(m, event)
    val isNew = tuples(d.manager.uis, front(d.manager))
      .filter(((ui, id)) => not(m.uis.contains(ui)) or not(front(m).contains(id)))
    { ...d, effects: d.effects.union(isNew.map(((ui, id)) =>
        Show({ ui: ui, id: id, act: d.manager.requests.get(id).act }))) }
  }

  /// The state of a new process, from the policy and the disk alone. `process`
  /// must be a value that no earlier process had. It asks for nothing to run.
  pure def recover(process: int, policy: Policy, j: Journal): Manager = {
    process: process,
    next: 1,
    uis: Set(),
    hosts: policy,
    requests: j.keys().mapBy(id => {
      act: j.get(id).act,
      phase: match j.get(id).entry {
        | IntentOnly => Settled(Unknown)
        | Concluded(s) => Settled(s)
      },
    }),
  }

  // ------------------------------------------------------------ environment

  pure val POLICY: Policy = Map("allowed.example" -> Allowed, "denied.example" -> Denied)
  pure val ACTS: Set[Action] = Set(Push, HostCommand,
    OpenHost("new.example"), OpenHost("allowed.example"), OpenHost("denied.example"))

  /// A question as a person saw it. `life` counts process starts.
  type Seen = { id: Id, act: Action, life: int }
  type Screen = Nothing | Showing(Seen)
  type Why = Started | EndedEarlier | AbortAcknowledged | BeforeRestart
  type Fault = StartsClosed(Why) | NotWhatWasApproved | NoIntentOnDisk
  type Watch = {
    life: int,
    stored: int,
    screens: Ui -> Screen,
    // The first answer from an attached UI that had the question on screen.
    answers: Id -> { answer: Answer, seen: Seen },
    closed: Id -> Why, // must not start any more
    faults: Set[Fault],
    stale: Set[Seen],  // on a screen when the process died
  }

  /// What happened in the last step.
  type Input = Boot | Deliver(Event) | CrashLosing(Set[Effect])

  var manager: Manager
  var input: Input
  var effects: Set[Effect]
  /// Timers, disk writes and executions that have not reported back.
  var outstanding: Set[Effect]
  var journal: Journal
  var watch: Watch

  pure def written(j: Journal, writes: Set[Effect]): Journal =
    writes.fold(j, (acc, w) => match w {
      | RecordIntent(i) => acc.put(i.id, { act: i.act, entry: IntentOnly })
      | RecordResult(r) => acc.put(r.id, { act: j.get(r.id).act, entry: Concluded(r.settlement) })
      | _ => acc
    })

  pure def isWrite(e: Effect): bool = match e {
    | RecordIntent(_) => true
    | RecordResult(_) => true
    | _ => false
  }
  pure def reportsBack(e: Effect): bool = match e {
    | StartTimer(_) => true
    | Start(_) => true
    | _ => isWrite(e)
  }

  pure def shows(s: Screen, id: Id): bool = match s {
    | Showing(seen) => seen.id == id
    | Nothing => false
  }

  /// The questions that these effects take off the screens.
  pure def takenDown(es: Set[Effect]): Set[Id] = es.fold(Set(), (acc, e) => match e {
    | Withdraw(id) => acc.union(Set(id))
    | Announce(a) => acc.union(Set(a.id))
    | _ => acc
  })

  pure def noteStart(w: Watch, j: Journal, id: Id, act: Action): Watch = {
    val approved = w.answers.keys().contains(id) and
      w.answers.get(id) == { answer: Approve, seen: { id: id, act: act, life: w.life } }
    val faults = Set(
      if (w.closed.keys().contains(id)) Set(StartsClosed(w.closed.get(id))) else Set(),
      if (approved) Set() else Set(NotWhatWasApproved),
      if (j.keys().contains(id)) Set() else Set(NoIntentOnDisk)
    ).flatten()
    { ...w, faults: w.faults.union(faults), closed: w.closed.put(id, Started) }
  }

  pure def noteEffects(w: Watch, j: Journal, es: Set[Effect]): Watch = {
    val down = takenDown(es)
    val cleared = { ...w, screens: w.screens.keys().mapBy(ui =>
      if (down.exists(id => shows(w.screens.get(ui), id))) Nothing else w.screens.get(ui)) }
    es.fold(cleared, (acc, e) => match e {
      | Show(s) =>
          { ...acc, screens: acc.screens.set(s.ui, Showing({ id: s.id, act: s.act, life: acc.life })) }
      | Start(s) => acc.noteStart(j, s.id, s.act)
      | AllowHost(a) => acc.noteStart(j, a.id, OpenHost(a.host))
      | Announce(a) =>
          if (acc.closed.keys().contains(a.id)) acc
          else { ...acc, closed: acc.closed.put(a.id, EndedEarlier) }
      | AcknowledgeAbort(id) => { ...acc, closed: acc.closed.put(id, AbortAcknowledged) }
      | _ => acc
    })
  }

  /// One event reaches the state machine. `done` are the effects it reports on.
  action deliver(event: Event, done: Set[Effect], w: Watch): bool = {
    val d = manager.onEvent(event)
    val disk = journal.written(done)
    val down = takenDown(d.effects)
    val stored = watch.stored + d.manager.next - manager.next
    all {
      stored <= REQUESTS,
      manager' = d.manager,
      input' = if (FOR_REPLAY) Deliver(event) else Boot,
      effects' = if (FOR_REPLAY) d.effects else Set(),
      // A timer that no longer matters is not tracked. It may still fire.
      outstanding' = outstanding.exclude(done).union(d.effects.filter(reportsBack))
        .filter(e => match e { | StartTimer(id) => not(down.contains(id)) | _ => true }),
      journal' = disk,
      watch' = { ...w, stored: stored }.noteEffects(disk, d.effects),
    }
  }

  action init = all {
    manager' = recover(0, POLICY, Map()),
    input' = Boot,
    effects' = Set(),
    outstanding' = Set(),
    journal' = Map(),
    watch' = {
      life: 0,
      stored: 0,
      screens: UIS.mapBy(_ => Nothing),
      answers: Map(),
      closed: Map(),
      faults: Set(),
      stale: Set(),
    },
  }

  // Every action takes the sets it may pick from: `step` passes everything, a
  // named run passes one value.

  action submit(acts: Set[Action]): bool = {
    nondet act = acts.oneOf()
    deliver(Submitted(act), Set(), watch)
  }
  action loseRequester(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    val mustEnd = and {
      not(watch.closed.keys().contains(id)),
      Set(Push, HostCommand).contains(manager.requests.get(id).act),
    }
    deliver(RequesterGone(id), Set(),
      if (mustEnd) { ...watch, closed: watch.closed.put(id, EndedEarlier) } else watch)
  }
  action attachUi(uis: Set[Ui]): bool = {
    nondet ui = uis.oneOf()
    deliver(UiAttached(ui), Set(), watch)
  }
  action detachUi(uis: Set[Ui]): bool = {
    nondet ui = uis.oneOf()
    deliver(UiDetached(ui), Set(), { ...watch, screens: watch.screens.set(ui, Nothing) })
  }
  /// Early, late, repeated, from a detached UI, or from before a restart.
  action answer(uis: Set[Ui], questions: Set[Seen], answers: Set[Answer]): bool = {
    nondet ui = uis.oneOf()
    nondet seen = questions.oneOf()
    nondet ans = answers.oneOf()
    val counts = and {
      manager.uis.contains(ui),
      shows(watch.screens.get(ui), seen.id),
      not(watch.answers.keys().contains(seen.id)),
    }
    deliver(Answered({ ui: ui, id: seen.id, answer: ans }), Set(),
      if (counts) { ...watch, answers: watch.answers.put(seen.id, { answer: ans, seen: seen }) } else watch)
  }
  action requestAbort(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    deliver(AbortRequested(id), Set(), watch)
  }
  /// A timer that was started, or one that comes after the request moved on.
  action fireTimer(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    all {
      outstanding.contains(StartTimer(id)) or not(pending(manager).contains(id)),
      deliver(TimerFired(id), Set(StartTimer(id)), watch),
    }
  }
  action recordIntent(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    val done = outstanding.filter(e => match e { | RecordIntent(i) => i.id == id | _ => false })
    all { done != Set(), deliver(IntentRecorded(id), done, watch) }
  }
  action finishAction(ids: Set[Id], outcomes: Set[Outcome]): bool = {
    nondet id = ids.oneOf()
    nondet outcome = outcomes.oneOf()
    val done = outstanding.filter(e => match e { | Start(s) => s.id == id | _ => false })
    all { done != Set(), deliver(ActionFinished({ id: id, outcome: outcome }), done, watch) }
  }
  action recordResult(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    val done = outstanding.filter(e => match e { | RecordResult(r) => r.id == id | _ => false })
    all { done != Set(), deliver(ResultRecorded(id), done, watch) }
  }
  /// Memory, connections and timers are gone. A write that was under way may or
  /// may not have reached the disk: `lost` are the ones that did not.
  action crashAndRestart(losses: Set[Set[Effect]]): bool = {
    nondet lost = losses.oneOf()
    val disk = journal.written(outstanding.filter(isWrite).exclude(lost))
    all {
      watch.life < CRASHES,
      manager' = recover(watch.life + 1, POLICY, disk),
      input' = if (FOR_REPLAY) CrashLosing(lost) else Boot,
      effects' = Set(),
      outstanding' = Set(),
      journal' = disk,
      watch' = {
        ...watch,
        life: watch.life + 1,
        screens: UIS.mapBy(_ => Nothing),
        answers: Map(),
        closed: manager.requests.keys().mapBy(_ => BeforeRestart),
        stale: UIS.map(ui => watch.screens.get(ui)).fold(Set(), (acc, s) => match s {
          | Showing(seen) => acc.union(Set(seen))
          | Nothing => acc
        }),
      },
    }
  }

  def ids: Set[Id] = manager.requests.keys()
  def questions: Set[Seen] =
    ids.map(id => { id: id, act: manager.requests.get(id).act, life: watch.life }).union(watch.stale)
  def losses: Set[Set[Effect]] = outstanding.filter(isWrite).powerset()

  action step = any {
    submit(ACTS),
    loseRequester(ids),
    attachUi(UIS),
    detachUi(UIS),
    answer(UIS, questions, Set(Approve, Deny)),
    requestAbort(questions.map(q => q.id)),
    fireTimer(ids),
    recordIntent(ids),
    finishAction(ids, Set(Succeeded, Failed)),
    recordResult(ids),
    crashAndRestart(losses),
  }

  // ------------------------------------------------------------- invariants

  /// 1 and 5. What starts is what an attached UI showed under that ID in this
  /// process run, and approved. No harness event writes `watch.answers`.
  invariant startsWhatWasApproved = not(watch.faults.contains(NotWhatWasApproved))
  /// 2.
  invariant startsOnce = not(watch.faults.contains(StartsClosed(Started)))
  /// 3. Refused, expired, aborted, or the requester is gone.
  invariant endedNeverStarts = not(watch.faults.contains(StartsClosed(EndedEarlier)))
  invariant nothingFromBeforeRestartStarts = not(watch.faults.contains(StartsClosed(BeforeRestart)))
  /// 4.
  invariant acknowledgedAbortNeverStarts = not(watch.faults.contains(StartsClosed(AbortAcknowledged)))
  /// 6. One answer decides, and all attached UIs show the same.
  def answerIs(id: Id, a: Answer): bool =
    watch.answers.keys().contains(id) and watch.answers.get(id).answer == a
  invariant firstAnswerDecides = ids.exclude(watch.closed.keys().filter(id => watch.closed.get(id) == BeforeRestart))
    .forall(id => match manager.requests.get(id).phase {
      | Pending => not(watch.answers.keys().contains(id))
      | Settled(s) => (s == Refused) == answerIs(id, Deny)
      | _ => answerIs(id, Approve)
    })
  invariant uisShowTheSame = UIS.forall(ui =>
    if (not(manager.uis.contains(ui)) or pending(manager) == Set()) watch.screens.get(ui) == Nothing
    else front(manager).exists(id => shows(watch.screens.get(ui), id)))
  /// 7.
  def answeredHost(host: Host, a: Answer): bool = watch.answers.keys().exists(id => and {
    watch.answers.get(id).answer == a,
    watch.answers.get(id).seen.act == OpenHost(host),
    watch.answers.get(id).seen.life == watch.life,
  })
  def policySays(host: Host, v: Verdict): bool = POLICY.keys().contains(host) and POLICY.get(host) == v
  invariant allowedHostsWereApproved = manager.hosts.keys().forall(host =>
    if (manager.hosts.get(host) == Allowed)
      (policySays(host, Allowed) or answeredHost(host, Approve)) and not(answeredHost(host, Deny))
    else policySays(host, Denied) or answeredHost(host, Deny))
  /// 8.
  invariant intentBeforeStart = not(watch.faults.contains(NoIntentOnDisk))
  invariant unfinishedIsUnknown = journal.keys().forall(id =>
    (watch.closed.keys().contains(id) and watch.closed.get(id) == BeforeRestart and
      journal.get(id).entry == IntentOnly) implies manager.requests.get(id).phase == Settled(Unknown))
  /// 9. Nothing outstanding means nothing is stuck.
  invariant idleMeansSettled = outstanding == Set() implies ids.forall(id => not(isOpen(manager.requests.get(id))))
  /// The same as progress: while timers, disk and executor keep reporting, no
  /// request stays open, whatever the harness and the UIs do.
  temporal everyRequestSettles = and {
    weakFair(fireTimer(ids), (manager, outstanding, journal, watch)),
    weakFair(recordIntent(ids), (manager, outstanding, journal, watch)),
    weakFair(finishAction(ids, Set(Succeeded, Failed)), (manager, outstanding, journal, watch)),
    weakFair(recordResult(ids), (manager, outstanding, journal, watch)),
  } implies always(eventually(ids.forall(id => not(isOpen(manager.requests.get(id))))))
  invariant queueIsBounded = pending(manager).size() <= QUEUE_LIMIT

  // Reachable states, so that an empty model fails. The named runs below are
  // the readable form; these are what the model checker itself has to find.
  def some(p: Phase): bool = ids.exists(id => manager.requests.get(id).phase == p)
  observation completes = some(Settled(Completed(Succeeded)))
  observation refused = some(Settled(Refused))
  observation expires = some(Settled(Expired))
  observation abandoned = some(Settled(Abandoned))
  observation abortWinsAfterApproval = watch.closed.keys().exists(id =>
    watch.closed.get(id) == AbortAcknowledged and answerIs(id, Approve))
  observation unknown = some(Settled(Unknown))
  observation hostAllowed = manager.hosts.keys().contains("new.example") and manager.hosts.get("new.example") == Allowed
  observation twoWait = pending(manager).size() == 2
  observation oldQuestionMeetsNewOne = watch.stale != Set() and UIS.exists(ui => watch.screens.get(ui) != Nothing)
}
