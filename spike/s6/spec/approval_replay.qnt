/// What the Rust `step` replays: named runs, and random traces with weights.
module approval_replay {
  import approval(REQUESTS = 6, QUEUE_LIMIT = 2, UIS = Set("tui", "gui"), CRASHES = 2, FOR_REPLAY = true).* from "./approval"

  /// The same actions as `step`. An even choice ends most requests before
  /// anyone approves them.
  action traceStep = any {
    submit(ACTS), submit(Set(Push, HostCommand, OpenHost("new.example"))),
    attachUi(UIS), attachUi(UIS), detachUi(UIS),
    answer(UIS, questions, Set(Approve, Deny)), answer(UIS, questions, Set(Approve, Deny)),
    // An answer to the question on screen, mostly yes.
    answer(manager.uis, onScreen, Set(Approve)), answer(manager.uis, onScreen, Set(Approve, Deny)),
    loseRequester(ids), requestAbort(questions.map(q => q.id)), fireTimer(ids),
    recordIntent(ids), recordIntent(ids),
    finishAction(ids, Set(Succeeded, Failed)), finishAction(ids, Set(Succeeded, Failed)),
    recordResult(ids), recordResult(ids),
    crashAndRestart(losses),
  }
  def onScreen: Set[Seen] = questions.filter(q => UIS.exists(ui => shows(watch.screens.get(ui), q.id)))

  pure val A: Id = { process: 0, n: 1 }
  pure val B: Id = { process: 0, n: 2 }
  pure val AFTER: Id = { process: 1, n: 1 }
  pure val NEW: Action = OpenHost("new.example")
  pure def seen(id: Id, act: Action): Seen = { id: id, act: act, life: id.process }

  def phaseOf(id: Id): Phase = manager.requests.get(id).phase
  def says(e: Effect): bool = effects.contains(e)

  action asked(act: Action): bool = init.then(attachUi(Set("tui"))).then(submit(Set(act)))
  action approve(ui: Ui, id: Id, act: Action): bool = answer(Set(ui), Set(seen(id, act)), Set(Approve))
  action refuse(ui: Ui, id: Id, act: Action): bool = answer(Set(ui), Set(seen(id, act)), Set(Deny))

  run approvedThenDoneTest = asked(HostCommand)
    .then(approve("tui", A, HostCommand))
    .then(recordIntent(Set(A))).expect(says(Start({ id: A, act: HostCommand })))
    .then(finishAction(Set(A), Set(Succeeded)))
    .then(recordResult(Set(A))).expect(phaseOf(A) == Settled(Completed(Succeeded)))

  run refusedTest = asked(Push)
    .then(refuse("tui", A, Push)).expect(phaseOf(A) == Settled(Refused))

  run expiresWithoutUiTest = init
    .then(submit(Set(Push))).expect(phaseOf(A) == Pending)
    .then(fireTimer(Set(A))).expect(phaseOf(A) == Settled(Expired))
    .then(attachUi(Set("tui"))).expect(effects == Set())

  run abortWinsTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(requestAbort(Set(A))).expect(says(AcknowledgeAbort(A)))
    .then(recordIntent(Set(A))).expect(phaseOf(A) == Settled(Aborted) and says(RecordResult({ id: A, settlement: Aborted })))
    .then(recordResult(Set(A)))

  run approvalWinsTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(recordIntent(Set(A)))
    .then(requestAbort(Set(A))).expect(effects == Set(AbortTooLate(A)) and phaseOf(A) == Running)
    .then(finishAction(Set(A), Set(Succeeded)))
    .then(recordResult(Set(A)))

  run secondUiAnswersLateTest = asked(HostCommand)
    .then(attachUi(Set("gui"))).expect(says(Show({ ui: "gui", id: A, act: HostCommand })))
    .then(refuse("tui", A, HostCommand))
    .then(approve("gui", A, HostCommand)).expect(effects == Set() and phaseOf(A) == Settled(Refused))

  run unknownAfterCrashTest = asked(Push)
    .then(approve("tui", A, Push))
    .then(recordIntent(Set(A)))
    .then(crashAndRestart(Set(Set()))).expect(phaseOf(A) == Settled(Unknown))
    .then(attachUi(Set("tui"))).expect(effects == Set())

  run oldAnswerAfterRestartTest = asked(Push)
    .then(crashAndRestart(Set(Set())))
    .then(attachUi(Set("tui")))
    .then(submit(Set(HostCommand)))
    .then(approve("tui", A, Push)).expect(effects == Set() and phaseOf(AFTER) == Pending)

  // Not in the plan's eight, but nothing else shows these two by name.
  run hostApprovalOutlivesTheConnectionTest = asked(NEW)
    .then(loseRequester(Set(A)))
    .then(approve("tui", A, NEW))
    .then(recordIntent(Set(A)))
    .then(submit(Set(NEW))).expect(effects == Set(Respond(HostAllowed)))

  run queueShowsOneAtATimeTest = asked(Push)
    .then(submit(Set(HostCommand))).expect(effects == Set(Respond(Waiting(B)), StartTimer(B)))
    .then(submit(Set(Push))).expect(effects == Set(Respond(QueueFull)))
    .then(refuse("tui", A, Push)).expect(says(Show({ ui: "tui", id: B, act: HostCommand })))
}
