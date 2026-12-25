/// What the Rust `step` replays: named runs, and random traces with weights.
module approval_replay {
  import approval(REQUESTS = 6, QUEUE_LIMIT = 2, UIS = Set("tui", "gui"), CRASHES = 2, FOR_REPLAY = true).* from "./approval"

  /// The same actions as `step`. An even choice ends most requests before
  /// anyone approves them.
  action traceStep = any {
    submit(ACTS), submit(Set(Push, HostCommand, OpenHost("new.example"))), submit(Set(Push)),
    attachUi(UIS), attachUi(UIS), detachUi(UIS),
    answer(UIS, questions, everOnScreen, Set(Approve, Deny)), answer(UIS, questions, everOnScreen, Set(Approve, Deny)),
    // An answer to the question on screen, mostly yes.
    answer(manager.uis, onScreen, markings, Set(Approve)), answer(manager.uis, onScreen, markings, Set(Approve, Deny)),
    loseRequester(ids), requestAbort(questions.map(q => q.id)), fireTimer(ids),
    recordIntent(ids), recordIntent(ids), failIntent(ids),
    finishAction(ids, REPORTS), finishAction(ids, REPORTS),
    recordResult(ids), recordResult(ids), failResult(ids),
    repair(repairs), repair(repairs),
    crashAndRestart(losses),
  }
  def onScreen: Set[Seen] = questions.filter(q => UIS.exists(ui => shows(watch.screens.get(ui), q.id)))
  def markings: Set[int] = question(manager).map(q => q.unknown)

  pure val A: Id = { process: 1, n: 1 }
  pure val B: Id = { process: 1, n: 2 }
  pure val AFTER: Id = { process: 2, n: 1 }
  pure val NEW: Action = OpenHost("new.example")
  pure def seen(id: Id, act: Action): Seen = { id: id, act: act, life: id.process }

  def says(e: Effect): bool = effects.contains(e)
  def ends(id: Id, s: Settlement): bool = says(Announce({ id: id, settlement: s })) and not(manager.isOpen(id))
  def asks(ui: Ui, id: Id, act: Action, unknown: int): bool = asksAfter(ui, id, act, unknown, Set())
  /// `before` is how the question before it ended without an answer.
  def asksAfter(ui: Ui, id: Id, act: Action, unknown: int, before: Set[Settlement]): bool =
    says(Show({ ui: ui, question: { id: id, act: act, unknown: unknown, unanswered: before } }))

  action asked(act: Action): bool = init.then(attachUi(Set("tui"))).then(submit(Set(act)))
  action approve(ui: Ui, id: Id, act: Action): bool = approveMarked(ui, id, act, 0)
  /// From a screen that says this many results are unknown.
  action approveMarked(ui: Ui, id: Id, act: Action, unknown: int): bool =
    answer(Set(ui), Set(seen(id, act)), Set(unknown), Set(Approve))
  action refuse(ui: Ui, id: Id, act: Action): bool = answer(Set(ui), Set(seen(id, act)), Set(0), Set(Deny))

  // The plan's eight.

  run approvedThenDoneTest = asked(HostCommand)
    .then(approve("tui", A, HostCommand))
    .then(recordIntent(Set(A))).expect(says(Start({ id: A, act: HostCommand })))
    .then(finishAction(Set(A), Set(Known(Succeeded))))
    .then(recordResult(Set(A))).expect(ends(A, Completed(Succeeded)))

  run refusedTest = asked(Push)
    .then(refuse("tui", A, Push)).expect(ends(A, Refused))

  run expiresWithoutUiTest = init
    .then(submit(Set(Push))).expect(manager.isIn(A, Pending))
    .then(fireTimer(Set(A))).expect(ends(A, Expired))
    .then(attachUi(Set("tui"))).expect(effects == Set())

  run abortWinsTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(requestAbort(Set(A))).expect(says(Announce({ id: A, settlement: Stopped(Aborted) })))
    .then(recordIntent(Set(A)))
      .expect(effects == Set(RecordResult({ id: A, conclusion: DidNotRun(Aborted) })))
    .then(recordResult(Set(A))).expect(effects == Set())
    .then(crashAndRestart(Set(Set()))).expect(manager.unknown == Map())

  run approvalWinsTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(recordIntent(Set(A)))
    .then(requestAbort(Set(A))).expect(effects == Set(AbortTooLate(A)) and manager.isIn(A, Running))
    .then(loseRequester(Set(A))).expect(effects == Set() and manager.isIn(A, Running))
    .then(finishAction(Set(A), Set(Known(Succeeded))))
    .then(recordResult(Set(A)))

  run secondUiAnswersLateTest = asked(HostCommand)
    .then(attachUi(Set("gui"))).expect(asks("gui", A, HostCommand, 0))
    .then(refuse("tui", A, HostCommand))
    .then(approve("gui", A, HostCommand)).expect(effects == Set() and not(manager.isOpen(A)))

  run unknownAfterCrashTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(recordIntent(Set(A)))
    .then(crashAndRestart(Set(Set()))).expect(manager.unknown == Map(A -> Push))
    .then(attachUi(Set("tui"))).expect(effects == Set())

  run oldAnswerAfterRestartTest = asked(Push)
    .then(crashAndRestart(Set(Set())))
    .then(attachUi(Set("tui")))
    .then(submit(Set(HostCommand)))
    .then(approve("tui", A, Push)).expect(effects == Set() and manager.isIn(AFTER, Pending))

  // Added in M0 S6.

  run hostApprovalOutlivesTheConnectionTest = asked(NEW)
    .then(loseRequester(Set(A)))
    .then(approve("tui", A, NEW))
    .then(recordIntent(Set(A))).expect(says(AllowHost({ id: A, host: "new.example" })))
    .then(submit(Set(NEW))).expect(effects == Set(Respond(HostAllowed)))

  run queueShowsOneAtATimeTest = asked(Push)
    .then(submit(Set(HostCommand))).expect(effects == Set(Respond(Waiting(B)), StartTimer(B)))
    .then(submit(Set(Push))).expect(effects == Set(Respond(QueueFull)))
    .then(submit(Set(Oversized))).expect(effects == Set(Respond(TooLarge)))
    .then(approve("tui", B, HostCommand)).expect(effects == Set() and manager.isIn(B, Pending))
    .then(refuse("tui", B, HostCommand)).expect(effects == Set() and manager.isIn(B, Pending))
    .then(refuse("tui", A, Push)).expect(asks("tui", B, HostCommand, 0))

  // Added in M3: failed writes, and the note on a repeated action.

  run failedIntentIsRefusedTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(failIntent(Set(A))).expect(ends(A, NotRecorded) and says(RepairRecording(1)))
    .then(submit(Set(HostCommand)))
    .then(approve("tui", B, HostCommand))
      .expect(effects == Set(CannotApprove({ ui: "tui", id: B })) and manager.isIn(B, Pending))
    .then(repair(Set(1)))
    .then(approve("tui", B, HostCommand)).expect(says(RecordIntent({ id: B, act: HostCommand })))

  run failedResultIsUnknownTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(recordIntent(Set(A)))
    .then(submit(Set(Push))).expect(asks("tui", B, Push, 0))
    .then(finishAction(Set(A), Set(Known(Succeeded))))
    .then(failResult(Set(A))).expect(ends(A, Unknown) and asks("tui", B, Push, 1))

  run repeatedActionIsMarkedTest = asked(HostCommand)
    .then(approve("tui", A, HostCommand))
    .then(recordIntent(Set(A)))
    .then(crashAndRestart(Set(Set())))
    .then(attachUi(Set("tui")))
    .then(submit(Set(HostCommand))).expect(asks("tui", AFTER, HostCommand, 1))
    .then(approveMarked("tui", AFTER, HostCommand, 1))
    .then(recordIntent(Set(AFTER))).expect(says(Start({ id: AFTER, act: HostCommand })))

  // Added after the review of M3.

  run requesterSwapsTheQuestionTest = asked(Push)
    .then(submit(Set(HostCommand)))
    .then(loseRequester(Set(A))).expect(asksAfter("tui", B, HostCommand, 0, Set(Stopped(Abandoned))))
    .then(submit(Set(Push)))
    .then(refuse("tui", B, HostCommand)).expect(asks("tui", { process: 1, n: 3 }, Push, 0))

  /// The next connection must not wait for a question that ended.
  run abortedHostIsAskedAgainTest = asked(NEW)
    .then(approve("tui", A, NEW))
    .then(requestAbort(Set(A))).expect(says(Announce({ id: A, settlement: Stopped(Aborted) })))
    .then(submit(Set(NEW))).expect(says(Respond(Waiting(B))) and asks("tui", B, NEW, 0))

  /// The next question says it also if the screen was empty in between.
  run questionAfterAnExpiredOneTest = asked(Push)
    .then(fireTimer(Set(A))).expect(ends(A, Expired))
    .then(submit(Set(Push))).expect(asksAfter("tui", B, Push, 0, Set(Expired)))

  run executorCannotTellTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(recordIntent(Set(A)))
    .then(submit(Set(HostCommand)))
    .then(finishAction(Set(A), Set(NotKnown))).expect(ends(A, Unknown) and asks("tui", B, HostCommand, 1))
    // Pressed when the screen did not say so yet.
    .then(approve("tui", B, HostCommand)).expect(effects == Set() and manager.isIn(B, Pending))
    .then(approveMarked("tui", B, HostCommand, 1)).expect(says(RecordIntent({ id: B, act: HostCommand })))

  // Added with the host command.

  /// The first reason counts. A command that was cut has a known end.
  run abortEndsTheCommandTest = asked(HostCommand)
    .then(approve("tui", A, HostCommand))
    .then(recordIntent(Set(A)))
    .then(requestAbort(Set(A)))
      .expect(effects == Set(EndCommand({ id: A, why: Aborted })) and manager.isIn(A, Running))
    .then(loseRequester(Set(A)))
      .expect(effects == Set(EndCommand({ id: A, why: Abandoned })) and manager.isIn(A, Running))
    .then(finishAction(Set(A), Set(Known(Cut(Aborted)))))
      .expect(effects == Set(RecordResult({ id: A, conclusion: Ran(Cut(Aborted)) })))
    .then(requestAbort(Set(A))).expect(effects == Set(AbortTooLate(A)))
    .then(recordResult(Set(A))).expect(ends(A, Completed(Cut(Aborted))))
    .then(crashAndRestart(Set(Set()))).expect(manager.unknown == Map())

  run requesterLeavesACommandTest = asked(HostCommand)
    .then(approve("tui", A, HostCommand))
    .then(recordIntent(Set(A)))
    .then(loseRequester(Set(A))).expect(effects == Set(EndCommand({ id: A, why: Abandoned })))
    .then(finishAction(Set(A), Set(Known(Cut(Abandoned)))))
    .then(recordResult(Set(A))).expect(ends(A, Completed(Cut(Abandoned))))

  /// It ran, and the next process will not know that it was ended.
  run cutThatIsNotRecordedIsUnknownTest = asked(HostCommand)
    .then(approve("tui", A, HostCommand))
    .then(recordIntent(Set(A)))
    .then(requestAbort(Set(A)))
    .then(finishAction(Set(A), Set(Known(Cut(Aborted)))))
    .then(failResult(Set(A))).expect(ends(A, Unknown) and says(RepairRecording(1)))

  run repairFromBeforeTheLastFailureTest = asked(Push)
    .then(submit(Set(HostCommand)))
    .then(approve("tui", A, Push))
    .then(approve("tui", B, HostCommand))
    .then(failIntent(Set(A))).expect(says(RepairRecording(1)))
    .then(failIntent(Set(B))).expect(says(RepairRecording(2)))
    .then(repair(Set(1))).expect(effects == Set() and manager.recording == Broken)
    .then(repair(Set(2))).expect(effects == Set() and manager.recording == Working)
}
