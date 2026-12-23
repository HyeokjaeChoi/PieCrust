/// # 승인 규약
///
/// > **소유자가 아직 승인하지 않았다.** 승인하면 이 문단을 날짜로 바꾼다.
///
/// 샌드박스 안의 요청이 밖에서 수행되기까지의 규칙이다. 요청은 셋이다: push, 호스트 명령, 도메인.
///
/// 1. 요청은 새 ID를 받고 줄을 선다. ID에 저장된 내용은 바뀌지 않는다. 화면에는 가장 오래된
///    하나만 뜨고, 붙어 있는 UI는 모두 같은 것을 본다. 줄이 차면 저장하지 않고 거부한다.
/// 2. 답은 붙어 있는 UI가 **지금 화면에 있는 그 ID**에 보낸 것만 효력이 있다. 먼저 온 답이 이긴다.
///    늦은 답, 다른 ID의 답, 재시작 전의 답은 아무 일도 하지 않는다.
/// 3. 만료 시간은 요청이 왔을 때부터 센다. 화면에 뜨기 전에 만료될 수도 있다. 만료는 거부다.
///    답할 UI가 없으면 만료까지 기다린다. 승인된 뒤에는 만료되지 않는다.
/// 4. 승인되면 먼저 의도를 디스크에 기록하고, 기록이 끝난 뒤에 한 번 수행한다.
/// 5. 시작 전에 중단하거나, push와 호스트 명령에서 요청한 쪽이 떠나면 수행하지 않는다.
///    시작한 뒤의 중단에는 "이미 시작했다"고 답한다. 끝난 요청의 중단에는 답하지 않는다.
/// 6. 도메인 질문은 연결이 아니라 host에 묶인다. 같은 host를 기다리는 연결은 질문 하나를 함께
///    쓰고, 연결이 끊겨도 질문은 남는다. 승인과 거부는 이 세션 프로세스가 끝날 때까지다.
///    만료되거나 중단된 host는 다시 물을 수 있다. 정책이 정한 host는 묻지 않는다.
/// 7. 의도를 기록하지 못하면 수행하지 않는다. 결과를 기록하지 못하면 "결과 알 수 없음"이다.
///    둘 다 다시 하지 않는다. 그 뒤로는 기록이 다시 될 때까지 승인을 받지 않는다. 질문은 남고,
///    거부와 만료는 된다.
/// 8. 세션 프로세스가 죽으면 기다리던 요청은 사라진다. 의도만 있고 결과가 없는 push와 호스트
///    명령은 "결과 알 수 없음"이고 저절로 다시 수행되지 않는다. 도메인은 닫힌다.
/// 9. 결과를 모르는 것과 같은 push나 호스트 명령을 다시 요청하면 질문에 그 사실을 적는다.
///
/// 여기 없는 것: 시간의 길이, 돌고 있는 명령을 끝내는 일, 화면의 모양, 요청 내용의 해석.
///
/// # How to read the rest
///
/// `onEvent` and `recover` are the state machine. Everything below them is what it does not
/// control: the harness, the UIs, the timer, the disk, the executor, and a crash. `watch` is
/// written only by that part and is what the invariants read, so a wrong state machine cannot
/// hide behind its own state.
///
/// Rust counterparts: `policy::approval::step`, `policy::recovery::recover`. Names match.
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
  type Stop =
    | Aborted
    | Abandoned             // the requester is gone
  /// How a request ended.
  type Settlement =
    | Refused               // a UI said no
    | Expired
    | Stopped(Stop)
    | NotRecorded           // approved, but the intent could not be written. It did not run
    | Completed(Outcome)
    | Unknown               // it ran or may have run, and nobody knows how it went
  /// Where an open request is. One that has ended is not kept.
  type Phase =
    | Pending
    | RecordingIntent
    | Closing(Stop)         // it has ended, but its intent is still on the way to the disk
    | Running
    | RecordingResult(Outcome)

  type Request = { act: Action, phase: Phase }
  type Recording = Working | Broken
  type Manager = {
    process: int,
    next: int,
    uis: Set[Ui],
    hosts: Host -> Verdict, // the policy file, then the answers of this process run
    recording: Recording,
    requests: Id -> Request,
    unknown: Id -> Action,  // ended as `Unknown`, here or before a crash
  }

  /// What a result on disk can say.
  type Conclusion = Ran(Outcome) | DidNotRun(Stop)
  type Entry = IntentOnly | Concluded(Conclusion)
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
    | IntentFailed(Id)
    | ActionFinished({ id: Id, outcome: Outcome })
    | ResultRecorded(Id)
    | ResultFailed(Id)
    | RecordingRepaired

  /// The reply to a submission.
  type Reply = Waiting(Id) | QueueFull | HostAllowed | HostDenied

  /// Whether the same action has run before with a result that nobody knows.
  type Earlier = NothingUnknown | ResultUnknown
  type Question = { id: Id, act: Action, earlier: Earlier }

  type Effect =
    | Respond(Reply)
    | StartTimer(Id)
    | Show({ ui: Ui, question: Question })
    | Withdraw(Id)      // approved: every UI takes the question down
    | RecordIntent({ id: Id, act: Action })
    | Start({ id: Id, act: Action })
    | AllowHost({ id: Id, host: Host })
    | RecordResult({ id: Id, conclusion: Conclusion })
    | Announce({ id: Id, settlement: Settlement })
    | AbortTooLate(Id)
    | RepairRecording   // find out when the disk can be written again

  // ---------------------------------------------------------- state machine

  type Decision = { manager: Manager, effects: Set[Effect] }

  pure def ignore(m: Manager): Decision = { manager: m, effects: Set() }
  pure def reply(m: Manager, r: Reply): Decision = { manager: m, effects: Set(Respond(r)) }
  /// The same decision with one more effect.
  pure def also(d: Decision, e: Effect): Decision = { ...d, effects: d.effects.union(Set(e)) }

  pure def isHost(act: Action): bool = match act {
    | OpenHost(_) => true
    | _ => false
  }

  pure def isOpen(m: Manager, id: Id): bool = m.requests.keys().contains(id)
  pure def isIn(m: Manager, id: Id, phase: Phase): bool =
    m.isOpen(id) and m.requests.get(id).phase == phase

  pure def move(m: Manager, id: Id, phase: Phase): Manager =
    { ...m, requests: m.requests.setBy(id, r => { ...r, phase: phase }) }
  pure def forget(m: Manager, id: Id): Manager =
    { ...m, requests: m.requests.keys().exclude(Set(id)).mapBy(other => m.requests.get(other)) }

  pure def announce(m: Manager, id: Id, s: Settlement): Decision =
    { manager: m, effects: Set(Announce({ id: id, settlement: s })) }
  pure def settle(m: Manager, id: Id, s: Settlement): Decision = m.forget(id).announce(id, s)

  /// Ends a request that has not started. False alarms for later phases are the caller's.
  pure def stop(m: Manager, id: Id, why: Stop): Decision =
    if (m.isIn(id, Pending)) m.settle(id, Stopped(why))
    else if (m.isIn(id, RecordingIntent)) m.move(id, Closing(why)).announce(id, Stopped(why))
    else ignore(m)

  /// Any write failed. Until the disk takes writes again, nothing more is approved.
  pure def breakRecording(d: Decision): Decision =
    if (d.manager.recording == Broken) d
    else { ...d, manager: { ...d.manager, recording: Broken } }.also(RepairRecording)

  pure def pending(m: Manager): Set[Id] = m.requests.keys().filter(id => m.isIn(id, Pending))

  /// The request on screen: the oldest that waits. A set of at most one.
  pure def front(m: Manager): Set[Id] =
    pending(m).filter(id => pending(m).forall(other => id.n <= other.n))

  pure def question(m: Manager): Set[Question] = front(m).map(id => {
    val act = m.requests.get(id).act
    val repeats = m.unknown.keys().exists(old => m.unknown.get(old) == act)
    { id: id, act: act, earlier: if (repeats) ResultUnknown else NothingUnknown }
  })

  pure def enqueue(m: Manager, act: Action): Decision =
    if (pending(m).size() >= QUEUE_LIMIT) m.reply(QueueFull)
    else {
      val id = { process: m.process, n: m.next }
      {
        manager: { ...m, next: m.next + 1, requests: m.requests.put(id, { act: act, phase: Pending }) },
        effects: Set(Respond(Waiting(id)), StartTimer(id)),
      }
    }

  /// The question about this host that a new connection can wait for. At most one.
  /// One that is `Closing` has ended: its answer no longer comes.
  pure def askedAbout(m: Manager, act: Action): Set[Id] = m.requests.keys().filter(id =>
    m.requests.get(id).act == act and (m.isIn(id, Pending) or m.isIn(id, RecordingIntent)))

  pure def decide(m: Manager, event: Event): Decision =
    match event {
      | Submitted(act) => match act {
          | OpenHost(host) =>
              if (m.hosts.keys().contains(host))
                m.reply(if (m.hosts.get(host) == Allowed) HostAllowed else HostDenied)
              else if (m.askedAbout(act) == Set()) m.enqueue(act)
              else { manager: m, effects: m.askedAbout(act).map(id => Respond(Waiting(id))) }
          | _ => m.enqueue(act)
        }
      | RequesterGone(id) =>
          // The answer about a host still serves the next connection.
          if (not(m.isOpen(id)) or isHost(m.requests.get(id).act)) ignore(m)
          else m.stop(id, Abandoned)
      | UiAttached(ui) => ignore({ ...m, uis: m.uis.union(Set(ui)) })
      | UiDetached(ui) => ignore({ ...m, uis: m.uis.exclude(Set(ui)) })
      | Answered(a) =>
          if (not(m.uis.contains(a.ui)) or not(front(m).contains(a.id))) ignore(m)
          else {
            val act = m.requests.get(a.id).act
            match a.answer {
              | Approve =>
                  if (m.recording == Broken) ignore(m)
                  else {
                    manager: m.move(a.id, RecordingIntent),
                    effects: Set(Withdraw(a.id), RecordIntent({ id: a.id, act: act })),
                  }
              | Deny => match act {
                  | OpenHost(host) => { ...m, hosts: m.hosts.put(host, Denied) }.settle(a.id, Refused)
                  | _ => m.settle(a.id, Refused)
                }
            }
          }
      | TimerFired(id) => if (m.isIn(id, Pending)) m.settle(id, Expired) else ignore(m)
      | AbortRequested(id) =>
          if (not(m.isOpen(id))) ignore(m)
          else match m.requests.get(id).phase {
            | Running => ignore(m).also(AbortTooLate(id))
            | RecordingResult(_) => ignore(m).also(AbortTooLate(id))
            | _ => m.stop(id, Aborted)
          }
      | IntentRecorded(id) =>
          if (not(m.isOpen(id))) ignore(m)
          else match m.requests.get(id).phase {
            | RecordingIntent => {
                val act = m.requests.get(id).act
                match act {
                  // The list of hosts is the state itself: this is done at once, and it
                  // ends with the process. So a host has no result on disk.
                  | OpenHost(host) => { ...m, hosts: m.hosts.put(host, Allowed) }
                      .settle(id, Completed(Succeeded)).also(AllowHost({ id: id, host: host }))
                  | _ => ignore(m.move(id, Running)).also(Start({ id: id, act: act }))
                }
              }
            // Say on disk that it did not run, so that a restart does not call it unknown.
            | Closing(why) =>
                ignore(m.forget(id)).also(RecordResult({ id: id, conclusion: DidNotRun(why) }))
            | _ => ignore(m)
          }
      | IntentFailed(id) => breakRecording(
          if (m.isIn(id, RecordingIntent)) m.settle(id, NotRecorded)
          else if (m.isIn(id, Closing(Aborted)) or m.isIn(id, Closing(Abandoned))) ignore(m.forget(id))
          else ignore(m))
      | ActionFinished(f) =>
          if (m.isIn(f.id, Running))
            ignore(m.move(f.id, RecordingResult(f.outcome)))
              .also(RecordResult({ id: f.id, conclusion: Ran(f.outcome) }))
          else ignore(m)
      | ResultRecorded(id) =>
          if (not(m.isOpen(id))) ignore(m)
          else match m.requests.get(id).phase {
            | RecordingResult(outcome) => m.settle(id, Completed(outcome))
            | _ => ignore(m)
          }
      | ResultFailed(id) => breakRecording(
          if (m.isIn(id, RecordingResult(Succeeded)) or m.isIn(id, RecordingResult(Failed)))
            { ...m, unknown: m.unknown.put(id, m.requests.get(id).act) }.settle(id, Unknown)
          else ignore(m))
      | RecordingRepaired => ignore({ ...m, recording: Working })
    }

  /// Whatever changed, every attached UI shows the front of the queue.
  pure def onEvent(m: Manager, event: Event): Decision = {
    val d = decide(m, event)
    val now = question(d.manager)
    val uis = if (now == question(m)) d.manager.uis.exclude(m.uis) else d.manager.uis
    { ...d, effects: d.effects.union(tuples(uis, now).map(((ui, q)) => Show({ ui: ui, question: q }))) }
  }

  /// The state of a new process, from the policy and the disk alone. `process`
  /// must be a value that no earlier process had. It asks for nothing to run.
  pure def recover(process: int, policy: Policy, j: Journal): Manager = {
    process: process,
    next: 1,
    uis: Set(),
    hosts: policy,
    recording: Working,
    requests: Map(),
    unknown: mayHaveRun(j),
  }
  pure def mayHaveRun(j: Journal): Id -> Action =
    j.keys().filter(id => j.get(id).entry == IntentOnly and not(isHost(j.get(id).act)))
      .mapBy(id => j.get(id).act)

  // ------------------------------------------------------------ environment

  pure val POLICY: Policy = Map("allowed.example" -> Allowed, "denied.example" -> Denied)
  pure val ACTS: Set[Action] = Set(Push, HostCommand,
    OpenHost("new.example"), OpenHost("allowed.example"), OpenHost("denied.example"))

  /// A question as a person saw it. `life` counts process starts.
  type Seen = { id: Id, act: Action, life: int }
  type Screen = Nothing | Showing({ seen: Seen, earlier: Earlier })
  type Why = Started | EndedEarlier | AbortConfirmed | IntentLost | BeforeRestart
  type Fault =
    | StartsClosed(Why)
    | NotWhatWasApproved
    | NoIntentOnDisk
    | ApprovedWhileWritesFail
    | WaitsForAnother     // a submission was told to wait for a request that is not its own
    | EndsTwice
    | AbortUnanswered     // or told "too late" about a request that had not started
  type Watch = {
    life: int,
    stored: int,
    // This process run: what the harness asked, how it ended as the UIs were told, and the
    // first answer that an attached UI gave to the question on its screen.
    asked: Id -> Action,
    ended: Id -> Settlement,
    answers: Id -> { answer: Answer, seen: Seen },
    screens: Ui -> Screen,
    writes: Recording,     // whether the last failed write has been followed by a repair
    closed: Id -> Why,     // must not start any more
    lost: Id -> Action,    // may have run, and no record says how it went
    stale: Set[Seen],      // on a screen when the process died
    faults: Set[Fault],
  }

  /// What happened in the last step.
  type Input = Boot | Deliver(Event) | CrashLosing(Set[Effect])

  var manager: Manager
  var input: Input
  var effects: Set[Effect]
  /// Timers, writes, executions and repairs that have not reported back.
  var outstanding: Set[Effect]
  /// Writes that were reported as failed. They may be on the disk all the same, until the
  /// repair cuts them off.
  var doubtful: Set[Effect]
  var disk: Journal
  var watch: Watch

  pure def written(j: Journal, writes: Set[Effect]): Journal =
    writes.fold(j, (acc, w) => match w {
      | RecordIntent(i) => acc.put(i.id, { act: i.act, entry: IntentOnly })
      | RecordResult(r) =>
          if (acc.keys().contains(r.id)) acc.put(r.id, { act: acc.get(r.id).act, entry: Concluded(r.conclusion) })
          else acc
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
    | RepairRecording => true
    | _ => isWrite(e)
  }

  pure def shows(s: Screen, id: Id): bool = match s {
    | Showing(it) => it.seen.id == id
    | Nothing => false
  }

  /// The questions that these effects take off the screens.
  pure def takenDown(es: Set[Effect]): Set[Id] = es.fold(Set(), (acc, e) => match e {
    | Withdraw(id) => acc.union(Set(id))
    | Announce(a) => acc.union(Set(a.id))
    | _ => acc
  })

  pure def blame(w: Watch, is: bool, f: Fault): Watch =
    if (is) { ...w, faults: w.faults.union(Set(f)) } else w
  pure def close(w: Watch, id: Id, why: Why): Watch =
    if (w.closed.keys().contains(id)) w else { ...w, closed: w.closed.put(id, why) }

  pure def noteStart(w: Watch, j: Journal, id: Id, act: Action): Watch = {
    val asked = w.asked.keys().contains(id) and w.asked.get(id) == act
    val approved = w.answers.keys().contains(id) and
      w.answers.get(id) == { answer: Approve, seen: { id: id, act: act, life: w.life } }
    val onDisk = j.keys().contains(id) and j.get(id) == { act: act, entry: IntentOnly }
    val why = if (w.closed.keys().contains(id)) w.closed.get(id) else Started
    { ...w, closed: w.closed.put(id, Started) }
      .blame(w.closed.keys().contains(id), StartsClosed(why))
      .blame(not(asked and approved), NotWhatWasApproved)
      .blame(not(onDisk), NoIntentOnDisk)
  }

  pure def noteWait(w: Watch, event: Event, id: Id): Watch = match event {
    | Submitted(act) =>
        if (not(w.asked.keys().contains(id))) { ...w, asked: w.asked.put(id, act) }
        else w.blame(not(isHost(act)) or w.asked.get(id) != act or w.ended.keys().contains(id), WaitsForAnother)
    | _ => w.blame(true, WaitsForAnother)
  }

  pure def noteEffects(w: Watch, j: Journal, event: Event, es: Set[Effect]): Watch = {
    val down = takenDown(es)
    val cleared = { ...w, screens: w.screens.keys().mapBy(ui =>
      if (down.exists(id => shows(w.screens.get(ui), id))) Nothing else w.screens.get(ui)) }
    es.fold(cleared, (acc, e) => match e {
      | Respond(r) => match r {
          | Waiting(id) => acc.noteWait(event, id)
          | _ => acc
        }
      | Show(s) => { ...acc, screens: acc.screens.set(s.ui, Showing({
          seen: { id: s.question.id, act: s.question.act, life: acc.life }, earlier: s.question.earlier })) }
      | RecordIntent(_) => acc.blame(acc.writes == Broken, ApprovedWhileWritesFail)
      | Start(s) => acc.noteStart(j, s.id, s.act)
      | AllowHost(a) => acc.noteStart(j, a.id, OpenHost(a.host))
      | Announce(a) =>
          { ...acc, ended: acc.ended.put(a.id, a.settlement) }
            .blame(acc.ended.keys().contains(a.id), EndsTwice)
      | _ => acc
    })
  }

  /// An abort of an open request stops it, or is told that it has started.
  pure def noteAbort(w: Watch, event: Event, es: Set[Effect]): Watch = match event {
    | AbortRequested(id) => {
        val started = w.closed.keys().contains(id) and w.closed.get(id) == Started
        val open = w.asked.keys().contains(id) and not(w.ended.keys().contains(id))
        val right = if (not(open)) Set()
          else if (started) Set(AbortTooLate(id))
          else Set(Announce({ id: id, settlement: Stopped(Aborted) }))
        val given = es.filter(e => match e { | Show(_) => false | _ => true })
        w.blame(given != right, AbortUnanswered)
      }
    | _ => w
  }

  /// After `noteEffects`: whoever was told that a request ended may rely on it. A start in
  /// the same step came first, as it does for a host.
  pure def noteEnds(w: Watch, es: Set[Effect]): Watch = es.fold(w, (acc, e) => match e {
    | Announce(a) => acc.close(a.id, if (a.settlement == Stopped(Aborted)) AbortConfirmed else EndedEarlier)
    | _ => acc
  })

  /// One event reaches the state machine. `done` are the effects it reports on.
  action deliver(event: Event, done: Set[Effect], j: Journal, unsure: Set[Effect], w: Watch): bool = {
    val d = manager.onEvent(event)
    val down = takenDown(d.effects)
    val stored = watch.stored + d.manager.next - manager.next
    all {
      // With a full queue nothing may be stored. Do not forbid it here, or `queueIsBounded`
      // cannot fail.
      stored <= REQUESTS or pending(manager).size() >= QUEUE_LIMIT,
      manager' = d.manager,
      input' = if (FOR_REPLAY) Deliver(event) else Boot,
      effects' = if (FOR_REPLAY) d.effects else Set(),
      // A timer that no longer matters is not tracked. It may still fire.
      outstanding' = outstanding.exclude(done).union(d.effects.filter(reportsBack))
        .filter(e => match e { | StartTimer(id) => not(down.contains(id)) | _ => true }),
      doubtful' = unsure,
      disk' = j,
      watch' = { ...w, stored: stored }.noteAbort(event, d.effects)
        .noteEffects(j, event, d.effects).noteEnds(d.effects),
    }
  }
  /// An event that reports on nothing and leaves the disk alone.
  action tell(event: Event, w: Watch): bool = deliver(event, Set(), disk, doubtful, w)

  action init = all {
    manager' = recover(1, POLICY, Map()),
    input' = Boot,
    effects' = Set(),
    outstanding' = Set(),
    doubtful' = Set(),
    disk' = Map(),
    watch' = {
      life: 1,
      stored: 0,
      asked: Map(),
      ended: Map(),
      answers: Map(),
      screens: UIS.mapBy(_ => Nothing),
      writes: Working,
      closed: Map(),
      lost: Map(),
      stale: Set(),
      faults: Set(),
    },
  }

  // Every action takes the sets it may pick from: `step` passes everything, a
  // named run passes one value.

  action submit(acts: Set[Action]): bool = {
    nondet act = acts.oneOf()
    tell(Submitted(act), watch)
  }
  action loseRequester(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    tell(RequesterGone(id), if (isHost(watch.asked.get(id))) watch else watch.close(id, EndedEarlier))
  }
  action attachUi(uis: Set[Ui]): bool = {
    nondet ui = uis.oneOf()
    tell(UiAttached(ui), watch)
  }
  action detachUi(uis: Set[Ui]): bool = {
    nondet ui = uis.oneOf()
    tell(UiDetached(ui), { ...watch, screens: watch.screens.set(ui, Nothing) })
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
      ans == Deny or watch.writes == Working,
    }
    tell(Answered({ ui: ui, id: seen.id, answer: ans }),
      if (counts) { ...watch, answers: watch.answers.put(seen.id, { answer: ans, seen: seen }) } else watch)
  }
  action requestAbort(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    tell(AbortRequested(id), watch)
  }
  /// A timer that was started, or one that comes after the request moved on.
  action fireTimer(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    all {
      outstanding.contains(StartTimer(id)) or not(pending(manager).contains(id)),
      deliver(TimerFired(id), Set(StartTimer(id)), disk, doubtful, watch),
    }
  }

  def intentOf(id: Id): Set[Effect] =
    outstanding.filter(e => match e { | RecordIntent(i) => i.id == id | _ => false })
  def resultOf(id: Id): Set[Effect] =
    outstanding.filter(e => match e { | RecordResult(r) => r.id == id | _ => false })
  def executionOf(id: Id): Set[Effect] =
    outstanding.filter(e => match e { | Start(s) => s.id == id | _ => false })

  action recordIntent(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    val done = intentOf(id)
    all { done != Set(), deliver(IntentRecorded(id), done, disk.written(done), doubtful, watch) }
  }
  action failIntent(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    val done = intentOf(id)
    all {
      done != Set(),
      deliver(IntentFailed(id), done, disk, doubtful.union(done), { ...watch, writes: Broken }.close(id, IntentLost)),
    }
  }
  action finishAction(ids: Set[Id], outcomes: Set[Outcome]): bool = {
    nondet id = ids.oneOf()
    nondet outcome = outcomes.oneOf()
    val done = executionOf(id)
    all { done != Set(), deliver(ActionFinished({ id: id, outcome: outcome }), done, disk, doubtful, watch) }
  }
  action recordResult(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    val done = resultOf(id)
    all { done != Set(), deliver(ResultRecorded(id), done, disk.written(done), doubtful, watch) }
  }
  action failResult(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    val done = resultOf(id)
    val ran = done.exists(e => match e {
      | RecordResult(r) => match r.conclusion { | Ran(_) => true | DidNotRun(_) => false }
      | _ => false
    })
    val w = { ...watch, writes: Broken }
    all {
      done != Set(),
      deliver(ResultFailed(id), done, disk, doubtful.union(done),
        if (ran) { ...w, lost: w.lost.put(id, w.asked.get(id)) } else w),
    }
  }
  /// The disk takes writes again, and what failed before is cut off.
  action repair = all {
    outstanding.contains(RepairRecording),
    deliver(RecordingRepaired, Set(RepairRecording), disk, Set(), { ...watch, writes: Working }),
  }
  /// Memory, connections and timers are gone. A write that was under way or had failed may
  /// or may not have reached the disk: `missing` are the ones that did not.
  action crashAndRestart(losses: Set[Set[Effect]]): bool = {
    nondet missing = losses.oneOf()
    val found = disk.written(unsureWrites.exclude(missing))
    all {
      watch.life <= CRASHES,
      manager' = recover(watch.life + 1, POLICY, found),
      input' = if (FOR_REPLAY) CrashLosing(missing) else Boot,
      effects' = Set(),
      outstanding' = Set(),
      doubtful' = Set(),
      disk' = found,
      watch' = {
        ...watch,
        life: watch.life + 1,
        asked: Map(),
        ended: Map(),
        answers: Map(),
        screens: UIS.mapBy(_ => Nothing),
        writes: Working,
        closed: watch.asked.keys().union(watch.closed.keys()).mapBy(_ => BeforeRestart),
        // Written out again rather than taken from `recover`.
        lost: found.keys().filter(id =>
            found.get(id).entry == IntentOnly and Set(Push, HostCommand).contains(found.get(id).act))
          .mapBy(id => found.get(id).act),
        stale: UIS.map(ui => watch.screens.get(ui)).fold(Set(), (acc, s) => match s {
          | Showing(it) => acc.union(Set(it.seen))
          | Nothing => acc
        }),
      },
    }
  }

  def ids: Set[Id] = watch.asked.keys()
  def questions: Set[Seen] =
    ids.map(id => { id: id, act: watch.asked.get(id), life: watch.life }).union(watch.stale)
  def unsureWrites: Set[Effect] = outstanding.filter(isWrite).union(doubtful)
  def losses: Set[Set[Effect]] = unsureWrites.powerset()

  action step = any {
    submit(ACTS),
    loseRequester(ids),
    attachUi(UIS),
    detachUi(UIS),
    answer(UIS, questions, Set(Approve, Deny)),
    requestAbort(questions.map(q => q.id)),
    fireTimer(ids),
    recordIntent(ids),
    failIntent(ids),
    finishAction(ids, Set(Succeeded, Failed)),
    recordResult(ids),
    failResult(ids),
    repair,
    crashAndRestart(losses),
  }

  // ------------------------------------------------------------- invariants
  // Numbered as in section 4.2 of the master plan.

  /// 1 and 5. What starts is what was asked under that ID and what an attached UI showed
  /// under it in this process run, and approved. No harness event writes `watch.answers`.
  invariant startsWhatWasApproved = not(watch.faults.contains(NotWhatWasApproved))
  /// 1. A submission waits for its own request, or for the open one about the same host.
  invariant waitsForItsOwnRequest = not(watch.faults.contains(WaitsForAnother))
  /// 2.
  invariant startsOnce = not(watch.faults.contains(StartsClosed(Started)))
  /// 3. Refused, expired, or the requester is gone.
  invariant endedNeverStarts = not(watch.faults.contains(StartsClosed(EndedEarlier)))
  invariant nothingFromBeforeRestartStarts = not(watch.faults.contains(StartsClosed(BeforeRestart)))
  /// 4.
  invariant confirmedAbortNeverStarts = not(watch.faults.contains(StartsClosed(AbortConfirmed)))
  invariant abortIsAnswered = not(watch.faults.contains(AbortUnanswered))
  /// 6. One answer decides, all attached UIs show the same question, and they are told once
  /// how a request ended. The question says so if the same action has an unknown result.
  def answerIs(id: Id, a: Answer): bool =
    watch.answers.keys().contains(id) and watch.answers.get(id).answer == a
  invariant firstAnswerDecides = ids.forall(id =>
    if (watch.ended.keys().contains(id)) match watch.ended.get(id) {
      | Refused => answerIs(id, Deny)
      | Expired => not(watch.answers.keys().contains(id))
      | Stopped(_) => not(answerIs(id, Deny))
      | _ => answerIs(id, Approve)
    }
    else if (pending(manager).contains(id)) not(watch.answers.keys().contains(id))
    else answerIs(id, Approve))
  invariant uisShowTheSame = UIS.forall(ui =>
    if (not(manager.uis.contains(ui)) or pending(manager) == Set()) watch.screens.get(ui) == Nothing
    else front(manager).exists(id => {
      val act = watch.asked.get(id)
      watch.screens.get(ui) == Showing({
        seen: { id: id, act: act, life: watch.life },
        earlier: if (watch.lost.keys().exists(old => watch.lost.get(old) == act)) ResultUnknown else NothingUnknown,
      })
    }))
  invariant endsAreAnnouncedOnce = not(watch.faults.contains(EndsTwice)) and ids.forall(id =>
    watch.ended.keys().contains(id) ==
      (not(manager.isOpen(id)) or Set(Aborted, Abandoned).exists(why => manager.isIn(id, Closing(why)))))
  /// 7.
  def answeredHost(host: Host, a: Answer): bool = watch.answers.keys().exists(id =>
    watch.answers.get(id).answer == a and watch.answers.get(id).seen.act == OpenHost(host))
  def policySays(host: Host, v: Verdict): bool = POLICY.keys().contains(host) and POLICY.get(host) == v
  invariant allowedHostsWereApproved = manager.hosts.keys().forall(host =>
    if (manager.hosts.get(host) == Allowed)
      (policySays(host, Allowed) or answeredHost(host, Approve)) and not(answeredHost(host, Deny))
    else policySays(host, Denied) or answeredHost(host, Deny))
  /// 8. The intent is on disk before the start. What may have run without a known result is
  /// called unknown, and nothing else is.
  invariant intentBeforeStart = not(watch.faults.contains(NoIntentOnDisk))
  invariant unknownIsWhatMayHaveRun = manager.unknown == watch.lost
  /// 9. Nothing outstanding means nothing is stuck. A disk that never works again is allowed.
  invariant idleMeansEnded = outstanding.exclude(Set(RepairRecording)) == Set() implies manager.requests == Map()
  /// The same as progress: while timers, disk and executor keep reporting, no
  /// request stays open, whatever the harness and the UIs do.
  temporal everyRequestEnds = and {
    weakFair(fireTimer(ids), (manager, outstanding, doubtful, disk, watch)),
    weakFair(any { recordIntent(ids), failIntent(ids) }, (manager, outstanding, doubtful, disk, watch)),
    weakFair(finishAction(ids, Set(Succeeded, Failed)), (manager, outstanding, doubtful, disk, watch)),
    weakFair(any { recordResult(ids), failResult(ids) }, (manager, outstanding, doubtful, disk, watch)),
  } implies always(eventually(manager.requests == Map()))
  invariant queueIsBounded = pending(manager).size() <= QUEUE_LIMIT
  /// Failed writes. The plan asks for these below its nine.
  invariant failedIntentNeverStarts = not(watch.faults.contains(StartsClosed(IntentLost)))
  invariant noApprovalWhileWritesFail = not(watch.faults.contains(ApprovedWhileWritesFail)) and
    manager.recording == watch.writes

  // Reachable states, so that an empty model fails. The named runs in approval_replay.qnt
  // are the readable form; these are what the model checker itself has to find.
  def someEnded(s: Settlement): bool = ids.exists(id => watch.ended.keys().contains(id) and watch.ended.get(id) == s)
  observation completes = someEnded(Completed(Succeeded)) and
    ids.exists(id => watch.closed.keys().contains(id) and watch.closed.get(id) == Started and not(isHost(watch.asked.get(id))))
  observation refused = someEnded(Refused)
  observation expiresWithoutUi = someEnded(Expired) and manager.uis == Set() and watch.stored == 1
  observation abandonedAfterApproval = ids.exists(id => someEnded(Stopped(Abandoned)) and answerIs(id, Approve))
  observation abortWinsAfterApproval = ids.exists(id =>
    watch.closed.keys().contains(id) and watch.closed.get(id) == AbortConfirmed and answerIs(id, Approve))
  observation approvalWinsOverAbort = ids.exists(id => manager.isIn(id, Running) and answerIs(id, Approve))
  observation unknownAfterCrash = watch.life > 1 and manager.unknown != Map()
  observation hostAllowed = manager.hosts.keys().contains("new.example") and manager.hosts.get("new.example") == Allowed
  observation twoWait = pending(manager).size() == 2
  observation oldQuestionMeetsNewOne = watch.stale != Set() and UIS.exists(ui => watch.screens.get(ui) != Nothing)
  observation intentCannotBeWritten = someEnded(NotRecorded)
  observation resultCannotBeWritten = someEnded(Unknown)
  observation repeatedActionIsMarked = UIS.exists(ui => match watch.screens.get(ui) {
    | Showing(it) => it.earlier == ResultUnknown
    | Nothing => false
  })
  observation waitsForARepair = manager.recording == Broken and pending(manager) != Set()
}
