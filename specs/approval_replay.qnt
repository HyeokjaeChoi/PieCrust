/// What the Rust `step` replays: named runs, and random traces with weights.
module approval_replay {
  import approval(REQUESTS = 6, QUEUE_LIMIT = 2, UIS = Set("tui", "gui"), CRASHES = 2, FOR_REPLAY = true).* from "./approval"

  /// The same actions as `step`. An even choice ends most requests before
  /// anyone approves them.
  action traceStep = any {
    submit(ACTS), submit(Set(Push, HostCommand, OpenHost("new.example"))), submit(Set(Push)),
    attachUi(UIS), attachUi(UIS), detachUi(UIS),
    answer(UIS, questions, Set(Approve, Deny)), answer(UIS, questions, Set(Approve, Deny)),
    // An answer to the question on screen, mostly yes.
    answer(manager.uis, onScreen, Set(Approve)), answer(manager.uis, onScreen, Set(Approve, Deny)),
    loseRequester(ids), requestAbort(questions.map(q => q.id)), fireTimer(ids),
    recordIntent(ids), recordIntent(ids), failIntent(ids),
    finishAction(ids, Set(Succeeded, Failed)), finishAction(ids, Set(Succeeded, Failed)),
    recordResult(ids), recordResult(ids), failResult(ids),
    repair, repair,
    crashAndRestart(losses),
  }
  def onScreen: Set[Seen] = questions.filter(q => UIS.exists(ui => shows(watch.screens.get(ui), q.id)))

  pure val A: Id = { process: 1, n: 1 }
  pure val B: Id = { process: 1, n: 2 }
  pure val AFTER: Id = { process: 2, n: 1 }
  pure val NEW: Action = OpenHost("new.example")
  pure def seen(id: Id, act: Action): Seen = { id: id, act: act, life: id.process }

  def says(e: Effect): bool = effects.contains(e)
  def ends(id: Id, s: Settlement): bool = says(Announce({ id: id, settlement: s })) and not(manager.isOpen(id))
  def asks(ui: Ui, id: Id, act: Action, earlier: Earlier): bool =
    says(Show({ ui: ui, question: { id: id, act: act, earlier: earlier } }))

  action asked(act: Action): bool = init.then(attachUi(Set("tui"))).then(submit(Set(act)))
  action approve(ui: Ui, id: Id, act: Action): bool = answer(Set(ui), Set(seen(id, act)), Set(Approve))
  action refuse(ui: Ui, id: Id, act: Action): bool = answer(Set(ui), Set(seen(id, act)), Set(Deny))

  // The plan's eight.

  run approvedThenDoneTest = asked(HostCommand)
    .then(approve("tui", A, HostCommand))
    .then(recordIntent(Set(A))).expect(says(Start({ id: A, act: HostCommand })))
    .then(finishAction(Set(A), Set(Succeeded)))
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

  run approvalWinsTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(recordIntent(Set(A)))
    .then(requestAbort(Set(A))).expect(effects == Set(AbortTooLate(A)) and manager.isIn(A, Running))
    .then(finishAction(Set(A), Set(Succeeded)))
    .then(recordResult(Set(A)))

  run secondUiAnswersLateTest = asked(HostCommand)
    .then(attachUi(Set("gui"))).expect(asks("gui", A, HostCommand, NothingUnknown))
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
    .then(approve("tui", B, HostCommand)).expect(effects == Set() and manager.isIn(B, Pending))
    .then(refuse("tui", A, Push)).expect(asks("tui", B, HostCommand, NothingUnknown))

  // Added in M3: failed writes, and the note on a repeated action.

  run failedIntentIsRefusedTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(failIntent(Set(A))).expect(ends(A, NotRecorded) and says(RepairRecording))
    .then(submit(Set(HostCommand)))
    .then(approve("tui", B, HostCommand)).expect(effects == Set() and manager.isIn(B, Pending))
    .then(repair)
    .then(approve("tui", B, HostCommand)).expect(says(RecordIntent({ id: B, act: HostCommand })))

  run failedResultIsUnknownTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(recordIntent(Set(A)))
    .then(submit(Set(Push))).expect(asks("tui", B, Push, NothingUnknown))
    .then(finishAction(Set(A), Set(Succeeded)))
    .then(failResult(Set(A))).expect(ends(A, Unknown) and asks("tui", B, Push, ResultUnknown))

  run repeatedActionIsMarkedTest = asked(HostCommand)
    .then(approve("tui", A, HostCommand))
    .then(recordIntent(Set(A)))
    .then(crashAndRestart(Set(Set())))
    .then(attachUi(Set("tui")))
    .then(submit(Set(HostCommand))).expect(asks("tui", AFTER, HostCommand, ResultUnknown))
    .then(approve("tui", AFTER, HostCommand))
    .then(recordIntent(Set(AFTER))).expect(says(Start({ id: AFTER, act: HostCommand })))
}
