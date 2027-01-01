/// # Approval protocol
///
/// > **Not yet approved by the owner.** On approval, this paragraph is replaced by the date.
///
/// These are the rules from a request inside the sandbox until it is performed outside. There are four requests: push,
/// a tool call to a remote MCP server (MCP call), a host command, a domain. Calls of tools that the user wrote in the
/// settings' `allow` are not asked about, so they do not come here.
///
/// 1. A request gets a new ID and queues. The content stored under an ID does not change. Only the oldest one is shown
///    on screen, and all attached UIs see the same. If the queue is full or one request is over 64 KiB,
///    it is refused without being stored. Such a request is not shown as a question. The requester receives the reason as the answer,
///    and the user sees it in the agent's output.
/// 2. An answer counts only if an attached UI sent it for **the ID that is on screen now**. An approval must also match
///    the count drawn on the screen (rule 9). The first answer wins. A late answer, an answer for another ID and an answer
///    from before a restart do nothing.
///    **A question that has just appeared takes no approval in any UI for 1 second, or 2 seconds for a host command.**
///    A question redrawn because the count changed has also just appeared. Keys pressed during that time are not saved up but thrown away.
///    A refusal is heard at once. If the previous question ended without an answer, the UI writes that on the next question. The aim is that
///    even if the requester swaps the question, a key pressed for the question being read does not approve a different one.
/// 3. The expiry time is counted from when the request came. It may expire before being shown. Expiry is a refusal.
///    If there is no UI to answer, it waits until expiry. Once approved it does not expire.
/// 4. Once approved, the intent is first recorded on disk, and after the recording is done it is performed once.
/// 5. If stopped before the start, or if the requester leaves for a push, MCP call or host command, it is not performed.
///    **A running host command is ended when stopped or when the requester leaves.** A command ended that way is
///    neither a failure nor "unknown". It is recorded and reported as "ended midway", with the reason that came first.
///    The result of a command that finished before the word to end it stays as it is. If it cannot be confirmed that it has all ended, it is "result
///    unknown" (rule 7). A push and an MCP call that have gone out cannot be undone, so they continue even if the requester leaves,
///    and a stop is answered with "already started". A stop of a finished request is not answered.
/// 6. A domain question is tied to the host, not to a connection. Connections waiting for the same host share one question,
///    and the question stays even if a connection is cut. Approval and refusal last until this session process ends.
///    An expired or stopped host can be asked again. Hosts set by the policy are not asked about.
/// 7. If the intent cannot be recorded, it is not performed. If the result cannot be recorded, or the performer does not know the result either,
///    it is "result unknown". Neither is done again. After a recording has failed, no approval is accepted until it works
///    again. The question stays, and a person who tries to approve is answered that it is not possible now. Refusal and
///    expiry work. A report that recovery succeeded, for a recovery ordered before the last failure, is not counted.
/// 8. If the session process dies, waiting requests disappear. A push, MCP call or host command with an intent but
///    no result is "result unknown" and is not performed again by itself. A domain is closed. One that was stopped while the
///    intent was being recorded drops out of this only if "not done" is recorded too. If that recording fails, the next process
///    calls even what was not done "unknown".
/// 9. If there is even one push, MCP call or host command whose result is unknown, each question of these three states
///    that count. It is not limited to the same kind because the requester would only have to change the spelling.
///
/// Not here: the length of the expiry time, how a running command is ended, the look of the screen, how request content is read.
/// A command has no time limit. The check "every request finishes" assumes that a command finishes some day.
/// The 1 and 2 seconds of rule 2 and the throwing away of keys are kept by the UI. The model below has no clock.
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
  /// `Push` is a request that cannot be undone once it has gone out: a push, and a remote MCP call that is asked about. Replay reads
  /// Rust's `Action::McpCall` as `Push`.
  /// `Oversized` is a push, an MCP call or a host command above the size limit.
  type Action = Push | HostCommand | OpenHost(Host) | Oversized
  type Verdict = Allowed | Denied
  type Policy = Host -> Verdict

  type Answer = Approve | Deny
  type Stop =
    | Aborted
    | Abandoned             // the requester is gone
  /// `Cut` is a host command that was ended before it was done, and nothing of it is left.
  type Outcome = Succeeded | Failed | Cut(Stop)
  /// What the executor says. A push or an MCP call whose connection broke off may have gone
  /// either way.
  type Report = Known(Outcome) | NotKnown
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
    failures: int,          // failed writes, and with that the number of the last repair
    requests: Id -> Request,
    unknown: Id -> Action,  // ended as `Unknown`, here or before a crash
    // How the question before this one ended, if nobody answered it: `Expired` or `Stopped`.
    // The empty set is `None` in Rust.
    unanswered: Set[Settlement],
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
    | Answered({ ui: Ui, id: Id, unknown: int, answer: Answer }) // `unknown` as on the screen
    | TimerFired(Id)
    | AbortRequested(Id)
    | IntentRecorded(Id)
    | IntentFailed(Id)
    | ActionFinished({ id: Id, outcome: Report })
    | ResultRecorded(Id)
    | ResultFailed(Id)
    | RecordingRepaired(int)

  /// The reply to a submission.
  type Reply = Waiting(Id) | QueueFull | TooLarge | HostAllowed | HostDenied

  /// `unknown` is how many results nobody knows. For a host it is always 0.
  type Question = { id: Id, act: Action, unknown: int, unanswered: Set[Settlement] }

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
    | CannotApprove({ ui: Ui, id: Id })  // the answer to an approval while writes fail
    | EndCommand({ id: Id, why: Stop })  // it runs. The first reason counts
    | AbortTooLate(Id)      // it has started, and cannot be taken back
    | RepairRecording(int)  // find out when the disk can be written again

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

  /// Ends a request that has not started, or has the command ended that runs. A push or an MCP
  /// call that runs is on its way.
  pure def stop(m: Manager, id: Id, why: Stop): Decision =
    if (m.isIn(id, Pending)) m.settle(id, Stopped(why))
    else if (m.isIn(id, RecordingIntent)) m.move(id, Closing(why)).announce(id, Stopped(why))
    else if (m.isIn(id, Running) and m.requests.get(id).act == HostCommand)
      ignore(m).also(EndCommand({ id: id, why: why }))
    else ignore(m)

  /// It ran or may have run, and nobody will know how it went.
  pure def loseResult(m: Manager, id: Id): Decision =
    { ...m, unknown: m.unknown.put(id, m.requests.get(id).act) }.settle(id, Unknown)

  /// Any write failed. Until the disk takes writes again, nothing more is approved. Every
  /// failure asks for a repair of its own: one that is under way may have been done before it.
  pure def breakRecording(d: Decision): Decision = {
    val number = d.manager.failures + 1
    { ...d, manager: { ...d.manager, recording: Broken, failures: number } }.also(RepairRecording(number))
  }

  pure def pending(m: Manager): Set[Id] = m.requests.keys().filter(id => m.isIn(id, Pending))

  /// The request on screen: the oldest that waits. A set of at most one.
  pure def front(m: Manager): Set[Id] =
    pending(m).filter(id => pending(m).forall(other => id.n <= other.n))

  pure def question(m: Manager): Set[Question] = front(m).map(id => {
    val act = m.requests.get(id).act
    { id: id, act: act, unknown: if (isHost(act)) 0 else m.unknown.keys().size(), unanswered: m.unanswered }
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
          | Oversized => m.reply(TooLarge)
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
                  // Drawn before another result became unknown.
                  if (question(m).exists(q => q.unknown != a.unknown)) ignore(m)
                  else if (m.recording == Broken) ignore(m).also(CannotApprove({ ui: a.ui, id: a.id }))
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
            | Running =>
                if (m.requests.get(id).act == HostCommand) m.stop(id, Aborted)
                else ignore(m).also(AbortTooLate(id))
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
          if (not(m.isIn(f.id, Running))) ignore(m)
          else match f.outcome {
            | Known(outcome) => ignore(m.move(f.id, RecordingResult(outcome)))
                .also(RecordResult({ id: f.id, conclusion: Ran(outcome) }))
            // There is nothing to record: the intent alone says the same after a restart.
            | NotKnown => m.loseResult(f.id)
          }
      | ResultRecorded(id) =>
          if (not(m.isOpen(id))) ignore(m)
          else match m.requests.get(id).phase {
            | RecordingResult(outcome) => m.settle(id, Completed(outcome))
            | _ => ignore(m)
          }
      | ResultFailed(id) => breakRecording(
          if (not(m.isOpen(id))) ignore(m)
          else match m.requests.get(id).phase {
            | RecordingResult(_) => m.loseResult(id)
            | _ => ignore(m)
          })
      | RecordingRepaired(number) =>
          ignore(if (number == m.failures) { ...m, recording: Working } else m)
    }

  /// How these questions ended, if nobody answered them. An approval announces nothing.
  pure def endsWithoutAnswer(es: Set[Effect], ids: Set[Id]): Set[Settlement] =
    es.fold(Set(), (acc, e) => match e {
      | Announce(a) => if (ids.contains(a.id) and a.settlement != Refused) acc.union(Set(a.settlement)) else acc
      | _ => acc
    })

  /// Whatever changed, every attached UI shows the front of the queue.
  pure def onEvent(m: Manager, event: Event): Decision = {
    val d = decide(m, event)
    val left = front(m).exclude(front(d.manager))
    val after = if (left == Set()) d.manager
      else { ...d.manager, unanswered: endsWithoutAnswer(d.effects, left) }
    val now = question(after)
    val uis = if (now == question(m)) after.uis.exclude(m.uis) else after.uis
    {
      manager: after,
      effects: d.effects.union(tuples(uis, now).map(((ui, q)) => Show({ ui: ui, question: q }))),
    }
  }

  /// The state of a new process, from the policy and the disk alone. `process`
  /// must be a value that no earlier process had. It asks for nothing to run.
  pure def recover(process: int, policy: Policy, j: Journal): Manager = {
    process: process,
    next: 1,
    uis: Set(),
    hosts: policy,
    recording: Working,
    failures: 0,
    requests: Map(),
    unknown: mayHaveRun(j),
    unanswered: Set(),
  }
  pure def mayHaveRun(j: Journal): Id -> Action =
    j.keys().filter(id => j.get(id).entry == IntentOnly and not(isHost(j.get(id).act)))
      .mapBy(id => j.get(id).act)

  // ------------------------------------------------------------ environment

  pure val POLICY: Policy = Map("allowed.example" -> Allowed, "denied.example" -> Denied)
  pure val ACTS: Set[Action] = Set(Push, HostCommand, Oversized,
    OpenHost("new.example"), OpenHost("allowed.example"), OpenHost("denied.example"))

  pure val REPORTS: Set[Report] = Set(Known(Succeeded), Known(Failed), NotKnown,
    Known(Cut(Aborted)), Known(Cut(Abandoned)))

  /// A question as a person saw it. `life` counts process starts.
  type Seen = { id: Id, act: Action, life: int }
  type Screen = Nothing | Showing({ seen: Seen, unknown: int, unanswered: Set[Settlement] })
  type Why = Started | EndedEarlier | AbortConfirmed | IntentLost | BeforeRestart
  type Fault =
    | StartsClosed(Why)
    | NotWhatWasApproved
    | NoIntentOnDisk
    | ApprovedWhileWritesFail
    | ApprovalVanished    // it neither counted nor was its UI told, or it was told for nothing
    | WaitsForAnother     // a submission was told to wait for a request that is not its own
    | EndsTwice
    | AbortUnanswered     // or told "too late" about a request that had not started
    | LeavingIgnored      // the requester left, and its request or its command went on
  type Watch = {
    life: int,
    stored: int,
    // This process run: what the harness asked, how it ended as the UIs were told, and the
    // first answer that an attached UI gave to the question on its screen.
    asked: Id -> Action,
    ended: Id -> Settlement,
    answers: Id -> { answer: Answer, seen: Seen },
    screens: Ui -> Screen,
    unanswered: Set[Settlement],  // as in `Manager`, from what the UIs were told and answered
    writes: Recording,     // whether the last failed write has been followed by a repair
    failures: int,         // failed writes of this process run
    closed: Id -> Why,     // must not start any more, or did start
    said: Id -> Outcome,   // by the executor, until the record of it fails
    lost: Id -> Action,    // may have run, and no record says how it went
    unwritten: Set[Id],    // did not run, and the record of that failed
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
    | EndCommand(_) => true
    | RepairRecording(_) => true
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
          seen: { id: s.question.id, act: s.question.act, life: acc.life },
          unknown: s.question.unknown, unanswered: s.question.unanswered })) }
      | RecordIntent(_) => acc.blame(acc.writes == Broken, ApprovedWhileWritesFail)
      | Start(s) => acc.noteStart(j, s.id, s.act)
      | AllowHost(a) => acc.noteStart(j, a.id, OpenHost(a.host))
      | Announce(a) =>
          { ...acc, ended: acc.ended.put(a.id, a.settlement) }
            .blame(acc.ended.keys().contains(a.id), EndsTwice)
      | _ => acc
    })
  }

  /// An abort of an open request stops it, ends the command that runs, or is told that it came
  /// too late. A requester that leaves does the same, but nobody is there to be told, and a
  /// question about a host stays. `commands` are the ones that run.
  pure def noteStop(w: Watch, commands: Set[Id], event: Event, es: Set[Effect]): Watch = {
    val given = es.filter(e => match e { | Show(_) => false | _ => true })
    pure def right(id: Id, why: Stop, late: Set[Effect]): Set[Effect] =
      if (not(w.asked.keys().contains(id)) or w.ended.keys().contains(id)) Set()
      else if (commands.contains(id)) Set(EndCommand({ id: id, why: why }))
      else if (w.closed.keys().contains(id) and w.closed.get(id) == Started) late
      else Set(Announce({ id: id, settlement: Stopped(why) }))
    match event {
      | AbortRequested(id) => w.blame(given != right(id, Aborted, Set(AbortTooLate(id))), AbortUnanswered)
      | RequesterGone(id) => w.blame(
          given != (if (isHost(w.asked.get(id))) Set() else right(id, Abandoned, Set())), LeavingIgnored)
      | _ => w
    }
  }

  /// An approval of what is on this screen counts, or its UI is told that nothing can be
  /// approved now.
  pure def noteApproval(w: Watch, event: Event, es: Set[Effect]): Watch = match event {
    | Answered(a) => {
        val meant = a.answer == Approve and match w.screens.get(a.ui) {
          | Showing(it) => it.seen.id == a.id and it.unknown == a.unknown
          | Nothing => false
        }
        val told = es.contains(CannotApprove({ ui: a.ui, id: a.id }))
        val counted = es.exists(e => match e { | RecordIntent(i) => i.id == a.id | _ => false })
        w.blame(if (meant) told == counted else told, ApprovalVanished)
      }
    | _ => w
  }

  /// The question that has to be on screen, from what was asked, answered and announced.
  pure def oldestOpen(w: Watch): Set[Id] = {
    val open = w.asked.keys().filter(id =>
      not(w.ended.keys().contains(id)) and not(w.answers.keys().contains(id)))
    open.filter(id => open.forall(other => id.n <= other.n))
  }
  /// `before` is `oldestOpen` before the event.
  pure def noteQuestion(w: Watch, before: Set[Id]): Watch =
    if (before.subseteq(oldestOpen(w))) w
    else { ...w, unanswered: before.exclude(w.answers.keys()).intersect(w.ended.keys()).map(id => w.ended.get(id)) }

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
      // A timer or repair that no longer matters is not tracked. It may still report.
      outstanding' = outstanding.exclude(done).union(d.effects.filter(reportsBack)).filter(e => match e {
        | StartTimer(id) => not(down.contains(id))
        | RepairRecording(number) => number == w.failures
        | EndCommand(it) => outstanding.contains(e) or ordersTo(it.id) == Set()
        | _ => true
      }),
      doubtful' = unsure,
      disk' = j,
      watch' = { ...w, stored: stored }.noteStop(commands, event, d.effects).noteApproval(event, d.effects)
        .noteEffects(j, event, d.effects).noteEnds(d.effects).noteQuestion(oldestOpen(watch)),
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
      unanswered: Set(),
      writes: Working,
      failures: 0,
      closed: Map(),
      said: Map(),
      lost: Map(),
      unwritten: Set(),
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
  /// Early, late, repeated, from a detached UI, or from before a restart. `unknowns` are
  /// the numbers of unknown results that its screen may have said.
  action answer(uis: Set[Ui], questions: Set[Seen], unknowns: Set[int], answers: Set[Answer]): bool = {
    nondet ui = uis.oneOf()
    nondet seen = questions.oneOf()
    nondet unknown = unknowns.oneOf()
    nondet ans = answers.oneOf()
    val counts = and {
      manager.uis.contains(ui),
      not(watch.answers.keys().contains(seen.id)),
      match watch.screens.get(ui) {
        | Showing(it) => it.seen.id == seen.id and (ans == Deny or (it.unknown == unknown and watch.writes == Working))
        | Nothing => false
      },
    }
    tell(Answered({ ui: ui, id: seen.id, unknown: unknown, answer: ans }),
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
  /// What the executor was told about the command that it runs. At most one.
  def ordersTo(id: Id): Set[Effect] =
    outstanding.filter(e => match e { | EndCommand(it) => it.id == id | _ => false })
  def commands: Set[Id] = ids.filter(id => outstanding.contains(Start({ id: id, act: HostCommand })))

  action recordIntent(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    val done = intentOf(id)
    all { done != Set(), deliver(IntentRecorded(id), done, disk.written(done), doubtful, watch) }
  }
  def writeFailed: Watch = { ...watch, writes: Broken, failures: watch.failures + 1 }
  action failIntent(ids: Set[Id]): bool = {
    nondet id = ids.oneOf()
    val done = intentOf(id)
    all {
      done != Set(),
      deliver(IntentFailed(id), done, disk, doubtful.union(done), writeFailed.close(id, IntentLost)),
    }
  }
  /// Only a command that was told to end says that it was cut. It may have been done before.
  action finishAction(ids: Set[Id], reports: Set[Report]): bool = {
    nondet id = ids.oneOf()
    nondet report = reports.oneOf()
    val done = executionOf(id)
    all {
      done != Set(),
      match report {
        | Known(outcome) => match outcome {
            | Cut(why) => ordersTo(id) == Set(EndCommand({ id: id, why: why }))
            | _ => true
          }
        | NotKnown => true
      },
      deliver(ActionFinished({ id: id, outcome: report }), done.union(ordersTo(id)), disk, doubtful,
        match report {
          | Known(outcome) => { ...watch, said: watch.said.put(id, outcome) }
          | NotKnown => { ...watch, lost: watch.lost.put(id, watch.asked.get(id)) }
        }),
    }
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
    val w = writeFailed
    all {
      done != Set(),
      deliver(ResultFailed(id), done, disk, doubtful.union(done),
        if (ran) {
          ...w,
          lost: w.lost.put(id, w.asked.get(id)),
          said: w.said.keys().exclude(Set(id)).mapBy(other => w.said.get(other)),
        }
        else { ...w, unwritten: w.unwritten.union(Set(id)) }),
    }
  }
  /// A repair reports back. If it was asked for after the last failed write, the disk takes
  /// writes again and what failed before is cut off. An older one may have been done before
  /// that write, so its report says nothing.
  action repair(numbers: Set[int]): bool = {
    nondet number = numbers.oneOf()
    if (number == watch.failures) all {
      outstanding.contains(RepairRecording(number)),
      deliver(RecordingRepaired(number), Set(RepairRecording(number)), disk, Set(), { ...watch, writes: Working }),
    }
    else tell(RecordingRepaired(number), watch)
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
        unanswered: Set(),
        writes: Working,
        failures: 0,
        closed: watch.asked.keys().union(watch.closed.keys()).mapBy(_ => BeforeRestart),
        said: Map(),
        // Written out again rather than taken from `recover`.
        lost: found.keys().filter(id =>
            found.get(id).entry == IntentOnly and Set(Push, HostCommand).contains(found.get(id).act))
          .mapBy(id => found.get(id).act),
        stale: UIS.map(ui => watch.screens.get(ui)).fold(Set(), (acc, s) => match s {
          | Showing(it) => acc.union(Set(it.seen))
          | Nothing => acc
        }),
        unwritten: Set(),
      },
    }
  }

  def ids: Set[Id] = watch.asked.keys()
  def questions: Set[Seen] =
    ids.map(id => { id: id, act: watch.asked.get(id), life: watch.life }).union(watch.stale)
  def unsureWrites: Set[Effect] = outstanding.filter(isWrite).union(doubtful)
  def losses: Set[Set[Effect]] = unsureWrites.powerset()
  /// Within a process run the number only grows.
  def everOnScreen: Set[int] = 0.to(watch.lost.keys().size())
  def repairs: Set[int] = 1.to(watch.failures)

  action step = any {
    submit(ACTS),
    loseRequester(ids),
    attachUi(UIS),
    detachUi(UIS),
    answer(UIS, questions, everOnScreen, Set(Approve, Deny)),
    requestAbort(questions.map(q => q.id)),
    fireTimer(ids),
    recordIntent(ids),
    failIntent(ids),
    finishAction(ids, REPORTS),
    recordResult(ids),
    failResult(ids),
    repair(repairs),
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
  /// A push or an MCP call on its way goes on, and so does a question about a host.
  invariant leavingEndsTheRequest = not(watch.faults.contains(LeavingIgnored))
  invariant nothingFromBeforeRestartStarts = not(watch.faults.contains(StartsClosed(BeforeRestart)))
  /// 4.
  invariant confirmedAbortNeverStarts = not(watch.faults.contains(StartsClosed(AbortConfirmed)))
  invariant abortIsAnswered = not(watch.faults.contains(AbortUnanswered))
  /// 6. One answer decides, all attached UIs show the same question, and they are told once
  /// how a request ended. The question says how many results are unknown, and how the one
  /// before it ended if nobody answered that.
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
        unknown: if (isHost(act)) 0 else watch.lost.keys().size(),
        unanswered: watch.unanswered,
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
  /// called unknown. In a new process that is every intent without a result, so also a request
  /// that was stopped and whose record of that did not reach the disk.
  invariant intentBeforeStart = not(watch.faults.contains(NoIntentOnDisk))
  invariant unknownIsWhatMayHaveRun = manager.unknown == watch.lost
  /// What was told or written as not run did not run, before or after.
  def started(id: Id): bool = watch.closed.keys().contains(id) and watch.closed.get(id) == Started
  invariant notRunIsTrue = ids.forall(id =>
    if (watch.ended.keys().contains(id)) match watch.ended.get(id) {
      | Completed(_) => true
      | Unknown => true
      | _ => not(started(id))
    } else true)
  def ofThisRun: Set[Id] = disk.keys().filter(id => id.process == watch.life)
  invariant recordsAreTrue = ofThisRun.forall(id => match disk.get(id).entry {
    | IntentOnly => true
    | Concluded(c) => match c {
        | Ran(_) => started(id)
        | DidNotRun(_) => not(started(id))
      }
  })
  /// What is told and written about something that ran is what the executor said.
  def saidIs(id: Id, outcome: Outcome): bool = watch.said.keys().contains(id) and watch.said.get(id) == outcome
  invariant resultsAreTrue = and {
    ids.forall(id => if (watch.ended.keys().contains(id)) match watch.ended.get(id) {
      | Completed(outcome) => isHost(watch.asked.get(id)) or saidIs(id, outcome)
      | _ => true
    } else true),
    ofThisRun.forall(id => match disk.get(id).entry {
      | IntentOnly => true
      | Concluded(c) => match c {
          | Ran(outcome) => saidIs(id, outcome)
          | DidNotRun(_) => true
        }
    }),
  }
  /// An intent that stays alone belongs to something that started, or its end is on the way to
  /// the disk, or that write failed.
  invariant stoppedIsRecorded = ofThisRun.forall(id => disk.get(id).entry == IntentOnly implies or {
    started(id), resultOf(id) != Set(), watch.unwritten.contains(id),
  })
  /// 9. Nothing outstanding means nothing is stuck. A disk that never works again is allowed.
  invariant idleMeansEnded = outstanding.exclude(repairs.map(n => RepairRecording(n))) == Set()
    implies manager.requests == Map()
  /// The same as progress: while timers, disk and executor keep reporting, no
  /// request stays open, whatever the harness and the UIs do.
  temporal everyRequestEnds = and {
    weakFair(fireTimer(ids), (manager, outstanding, doubtful, disk, watch)),
    weakFair(any { recordIntent(ids), failIntent(ids) }, (manager, outstanding, doubtful, disk, watch)),
    weakFair(finishAction(ids, REPORTS), (manager, outstanding, doubtful, disk, watch)),
    weakFair(any { recordResult(ids), failResult(ids) }, (manager, outstanding, doubtful, disk, watch)),
  } implies always(eventually(manager.requests == Map()))
  /// What the harness makes this process keep, in number and in size.
  invariant queueIsBounded = pending(manager).size() <= QUEUE_LIMIT and
    ids.forall(id => watch.asked.get(id) != Oversized)
  /// Failed writes. The plan asks for these below its nine.
  invariant failedIntentNeverStarts = not(watch.faults.contains(StartsClosed(IntentLost)))
  invariant noApprovalWhileWritesFail = not(watch.faults.contains(ApprovedWhileWritesFail)) and
    manager.recording == watch.writes
  invariant brokenIsUnderRepair = watch.writes == Broken implies
    outstanding.contains(RepairRecording(watch.failures))
  invariant noApprovalVanishes = not(watch.faults.contains(ApprovalVanished))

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
  observation abortCutsACommand = someEnded(Completed(Cut(Aborted)))
  observation leavingCutsACommand = someEnded(Completed(Cut(Abandoned)))
  observation unknownAfterCrash = watch.life > 1 and manager.unknown != Map()
  observation hostAllowed = manager.hosts.keys().contains("new.example") and manager.hosts.get("new.example") == Allowed
  observation twoWait = pending(manager).size() == 2
  observation oldQuestionMeetsNewOne = watch.stale != Set() and UIS.exists(ui => watch.screens.get(ui) != Nothing)
  observation intentCannotBeWritten = someEnded(NotRecorded)
  observation resultCannotBeWritten = someEnded(Unknown)
  observation executorCannotTell = someEnded(Unknown) and watch.failures == 0
  observation anotherActionIsMarked = UIS.exists(ui => match watch.screens.get(ui) {
    | Showing(it) => it.unknown > 0 and watch.lost.keys().forall(old => watch.lost.get(old) != it.seen.act)
    | Nothing => false
  })
  observation takesThePlaceOfAnUnanswered = UIS.exists(ui => match watch.screens.get(ui) {
    | Showing(it) => it.unanswered != Set()
    | Nothing => false
  })
  observation failsAgainBeforeARepair = watch.failures == 2 and manager.recording == Broken
  observation waitsForARepair = manager.recording == Broken and pending(manager) != Set()
}
