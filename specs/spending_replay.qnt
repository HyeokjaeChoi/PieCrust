/// What the Rust code replays: named runs, and random traces with weights. `CUTS` and `EACH` are
/// those of the product.
module spending_replay {
  import spending(REQUESTS = 40, TOGETHER = 3, LIMITS = Set(1, 5, 9), INVENTED = 10, CUTS = 3, EACH = 8,
    CRASHES = 2, FAILS = 40, FOR_REPLAY = true).* from "./spending"

  pure val WORKS: Set[bool] = Set(true)
  pure val FULL: Set[bool] = Set(false)
  pure val LARGE: Ask = { model: Own, needs: 3 }
  pure val SMALL: Ask = { model: Own, needs: 2 }
  pure def made(n: int): Ask = { model: Invented(n), needs: 0 }

  /// The same actions as `step`. An even choice meets a full disk most of the time, and hardly ever
  /// more than `EACH` names. So once there are three, the others mostly follow.
  action traceStep = if (watch.names > 2 and watch.names < INVENTED and watch.running.keys().size() < TOGETHER) any {
    newName, newName, newName, newName, newName, mixed,
  } else mixed
  action newName = arrives(Set(made(watch.names + 1)), WORKS)
  action mixed = any {
    arrives(Set(SMALL, LARGE), WORKS), arrives(Set(SMALL, LARGE), WORKS), arrives(Set(SMALL, LARGE), WORKS),
    arrives(named, WORKS), arrives(named, ANY),
    ended(watch.running.keys(), ENDS, WORKS, NEVER), ended(watch.running.keys(), ENDS, WORKS, NEVER),
    ended(watch.running.keys(), Set(Cut(1)), WORKS, NEVER),
    ended(watch.running.keys(), ENDS, ANY, ANY),
    setLimit(limits, WORKS, NEVER), setLimit(limits, ANY, ANY),
    speak, stop, close(ANY),
    crashAndRestart(NEVER), crashAndRestart(ANY),
  }
  pure val NEVER: Set[bool] = Set(false)

  def says(e: Effect): bool = effects.contains(e)
  def refuses(ask: Ask, why: Why): bool = says(Refuse(why)) and not(says(Send))
  def tells(ask: Ask, why: Why): bool = says(Tell(NotSent({ model: ask.model, why: why })))

  action limited(n: int): bool = init.then(setLimit(Set(UpTo(n)), WORKS, NEVER))
  action send(ask: Ask): bool = arrives(Set(ask), WORKS)
  action finish(id: int, end: End): bool = ended(Set(id), Set(end), WORKS, NEVER)
  /// This is the request number `id`.
  action sendAndCut(id: int): bool = send(SMALL).then(finish(id, Cut(1)))

  run requestsBesideEachOtherFitTest = limited(5)
    .then(send(LARGE)).expect(says(Send))
    .then(send(SMALL)).expect(says(Send) and ledger.held == 5)
    .then(send(SMALL)).expect(refuses(SMALL, Busy) and tells(SMALL, Busy))
    .then(send(LARGE)).expect(refuses(LARGE, Busy) and not(tells(LARGE, Busy)))
    .then(finish(1, Counted(1)))
    .then(send(SMALL)).expect(says(Send) and ledger.busy == 3)
    .then(finish(2, Unsaid))
    .then(send(LARGE)).expect(refuses(LARGE, OverLimit) and tells(LARGE, OverLimit))

  /// Fault of M7: a small success took the mark away.
  run cheapSuccessKeepsTheMarkTest = limited(5)
    .then(send(LARGE)).then(finish(1, Unsaid))
    .then(send(LARGE)).expect(refuses(LARGE, OverLimit) and ledger.over)
    .then(send(SMALL)).expect(says(Send) and ledger.over)
    .then(finish(2, Free)).expect(ledger.over)
    .then(speak).expect(not(ledger.over))
    .then(send(LARGE)).expect(tells(LARGE, OverLimit) and ledger.over)
    .then(setLimit(Set(UpTo(9)), WORKS, NEVER)).expect(not(ledger.over))
    .then(send(LARGE)).expect(says(Send))
    .then(finish(3, Free)).expect(not(says(Tell(Asked(Own)))))

  /// Fault of M7: made-up names took the room in which the user is told of the limit.
  run madeUpNamesDoNotSilenceTheLimitTest = init
    .then(9.reps(i => send(made(i + 1)).then(finish(i + 1, Free)))).expect(says(Tell(More)))
    .then(setLimit(Set(UpTo(1)), WORKS, NEVER))
    .then(send(SMALL)).expect(tells(SMALL, OverLimit))
    .then(9.reps(i => send(made(i + 1)))).expect(says(Tell(More)))
    .then(speak)
    .then(send(SMALL)).expect(tells(SMALL, OverLimit))

  run fewCutsAreGuessedTest = limited(9)
    .then(3.reps(i => sendAndCut(i + 1))).expect(ledger.spent == 3)
    .then(send(SMALL)).then(stop).then(finish(4, Cut(1))).expect(ledger.spent == 4)
    .then(sendAndCut(5)).expect(ledger.spent == 6 and says(Tell(InFull)))
    .then(crashAndRestart(NEVER))
    .then(sendAndCut(6)).expect(ledger.spent == 8 and says(Tell(InFull)))

  run whatRunsCountsAfterACrashTest = limited(5)
    .then(send(LARGE))
    .then(crashAndRestart(NEVER)).expect(ledger.spent == 3 and ledger.limit == UpTo(5))
    .then(send(LARGE)).expect(refuses(LARGE, OverLimit))

  /// This specification found that the code counted nothing here.
  run requestWithoutAPriceCountsAfterACrashTest = init
    .then(send(made(1)))
    .then(crashAndRestart(NEVER)).expect(ledger.uncounted == 1)

  run lateWriteCountsTooMuchTest = limited(5)
    .then(send(LARGE))
    .then(ended(Set(1), Set(Counted(1)), WORKS, Set(true)))
    .then(crashAndRestart(NEVER)).expect(ledger.spent == 3)

  run fullDiskStopsALimitedSessionTest = init
    .then(arrives(Set(SMALL), FULL)).expect(says(Send) and ledger.unkept)
    .then(setLimit(Set(UpTo(9)), FULL, NEVER))
    .then(arrives(Set(SMALL), FULL)).expect(refuses(SMALL, NotKept) and tells(SMALL, NotKept) and ledger.held == 2)
    .then(send(SMALL)).expect(says(Send) and not(ledger.unkept))
    .then(ended(Set(1), Set(Unsaid), FULL, NEVER)).expect(ledger.unkept)

  /// This specification found that the code forgot here that a request waits.
  run fullDiskEndsNoWaitTest = limited(5)
    .then(send(LARGE))
    .then(send(LARGE)).expect(refuses(LARGE, Busy))
    .then(finish(1, Counted(1)))
    .then(arrives(Set(LARGE), FULL)).expect(refuses(LARGE, NotKept) and ledger.busy == 3)
    .then(send(LARGE)).expect(says(Send) and ledger.busy == 0)

  run damagedRecordWaitsForTheUserTest = limited(5)
    .then(crashAndRestart(Set(true))).expect(ledger.damaged)
    .then(send(SMALL)).expect(refuses(SMALL, Damaged) and tells(SMALL, Damaged))
    .then(speak)
    .then(send(SMALL)).expect(refuses(SMALL, Damaged) and tells(SMALL, Damaged))
    .then(close(WORKS)).expect(disk == Unreadable)
    .then(crashAndRestart(NEVER)).expect(ledger.damaged)
    .then(setLimit(Set(NoLimit), WORKS, NEVER)).expect(not(ledger.damaged))
    .then(send(SMALL)).expect(says(Send))

  run limitSetWhileOneRunsTest = init
    .then(send(LARGE)).then(send(made(1)))
    .then(setLimit(Set(UpTo(1)), WORKS, NEVER))
    .then(send(made(2))).expect(refuses(made(2), Unpriced))
    .then(finish(1, Cut(1))).expect(ledger.spent == 1)
    .then(finish(2, Cut(1))).expect(ledger.uncounted == 1 and ledger.held == 0)
    .then(send(SMALL)).expect(refuses(SMALL, OverLimit))
}
