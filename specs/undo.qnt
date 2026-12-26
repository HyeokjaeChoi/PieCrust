/// # 파일 되돌리기
///
/// > **소유자가 아직 승인하지 않았다.** 승인하면 이 문단을 날짜로 바꾼다.
///
/// 사용자가 고른 파일을 되돌리는 순서와, 그 사이 어디에서 멈춰도 지키는 것이다(ADR 0013).
///
/// 1. 파일은 사용자가 목록을 보고 확인한 뒤에만, 확인한 만큼 한 번만 바꾼다. 고른 파일 가운데
///    하나라도 보인 것과 달라졌으면 아무것도 바꾸지 않는다.
/// 2. 파일을 바꾸기 전에 돌아가는 길이 디스크에 있다. 사용자가 그 사이에 저장한 것은 덮어쓰지
///    않는다.
/// 3. 도중에 멈추면 다음 시작이 이어서 하지 않고, 어디까지 됐는지 말한다.
/// 4. 에이전트는 되돌리기가 끝나고 사용자가 들을 말이 화면에 남은 뒤에만 돈다. 그 말에는 고른
///    파일이 모두 있고, 말한 것은 참이다.
/// 5. 갈라낸 세션은 할 일, 비용 한도, 고른 모델이 모두 적힌 뒤에만 목록에 있다.
/// 6. 되돌리기가 가져온 저장소는 사용자의 것으로 세지 않는다. 파일을 바꾸기 전에 어떤 저장소가
///    있었는지 적고, 거기 없는 것은 세션의 끝이나 다음 시작이 이름을 바꿔 무장을 푼다. 파일을
///    되돌린 뒤에 거절된 시작도 스스로 그렇게 한다. 그러지 않으면 에이전트가 만든 설정이
///    사용자의 git에서 돈다.
///
/// 멈추는 것은 둘이다. 프로세스만 죽으면 쓴 것은 모두 남는다. 전원이 나가면 마지막 `fsync` 뒤의
/// 것은 뒤에서부터 없어질 수 있다. 작업 폴더는 다른 디스크에 있을 수 있어서, 기록이 없어져도
/// 바뀐 파일은 남을 수 있다. 바뀐 파일만 없어지는 것과, 한 디스크 안에서 순서가 바뀌어 없어지는
/// 것은 여기 없다.
///
/// 여기 없는 것: 목록에서 무엇을 미리 골라 두는지, 파일 하나를 바꾸는 방법과 그때 남는 파일, 무장을
/// 풀 때 바뀌는 이름, 다른 세션, 대화를 자르는 자리, 앞 세션의 폴더(이 순서의 어느 단계도 거기에
/// 쓰지 않는다), 한 번에 하나만 돌게 하는 lock, 쓰지 못하는 디스크.
///
/// Rust counterparts: `session::serve::branch::make` for `Making`, and `Points::restore` with
/// `put_back` and `tell` for the start, with `repositories::remember` before it and `disarm` in the
/// `sweep` of the next one, or of this one if it is refused after that. There it is the order of the
/// lines in these functions and no pure step, so nothing replays this. The tests of CP-21 kill real
/// processes.
module undo {
  const FILES: Set[int]
  /// How often the user confirms, the user saves a file, and the process stops.
  const CONFIRMS: int
  const SAVES: int
  const STOPS: int

  /// Contents are numbers: 0 is that of the point, 1 what the agent made of it, the rest is what
  /// the user saves, each time something new.
  type Tree = int -> int
  type Order = { number: int, goal: Tree, shown: Tree, files: Set[int] }
  type Run = { number: int, before: Tree, goal: Tree, files: Set[int], elsewhere: Set[int] }
  type Report = { number: int, begun: bool, back: Set[int], not: Set[int] }

  /// What a stopped process leaves.
  type Disk = {
    files: Tree,
    orders: Set[Order],     // restore.json: one or none
    runs: Set[Run],         // points.json: those that way files back
    report: Set[Report],    // restored.json: one or none
    view: Set[Report],      // what the screen of the session has
    costs: bool,            // costs.json of the new session, with the limit and nothing spent
    listed: bool,           // about.json: the new session is there
    // Those of the files that an undo has brought back, each with a repository in it that would run
    // a program, and that nobody has disarmed since.
    armed: Set[int],
    look: Set[Set[int]],    // repositories: those of `armed` that this start counts as the user's
  }

  /// What the process does next.
  type Phase =
    | Nobody
    | Making                // the new session: its costs, and then its place in the list
    | Starting              // disarms what the start before has left
    | Looking
    | Noting({ order: Order, before: Tree })
    | Writing({ order: Order, left: Set[int] })
    | Telling(int)
    | Reporting(Report)
    | Clearing
    | Attending
    | Running

  type Next = { phase: Phase, disk: Disk, synced: bool }

  // ------------------------------------------------------------ the process

  pure def some(numbers: Set[int]): int = numbers.fold(0, (acc, n) => if (acc == 0 or n < acc) n else acc)

  pure def start(d: Disk, order: Order): Phase =
    if (d.report.exists(r => r.number == order.number)) Clearing
    else if (d.runs.exists(r => r.number == order.number)) Telling(order.number)
    // What was chosen has to be what the user was shown.
    else if (order.files.exists(f => d.files.get(f) != order.shown.get(f)))
      Reporting({ number: order.number, begun: false, back: Set(), not: order.files })
    else Noting({ order: order, before: d.files })

  /// Compares, says what became of each file, and notes which ones somebody else wrote. Undoing
  /// this does not choose those.
  pure def tell(d: Disk, way: Run): Next = {
    val back = way.files.filter(f => d.files.get(f) == way.goal.get(f))
    val since = way.files.filter(f => not(back.contains(f)) and d.files.get(f) != way.before.get(f))
    {
      phase: Reporting({ number: way.number, begun: true, back: back, not: way.files.exclude(back) }),
      disk: { ...d, runs: d.runs.exclude(Set(way)).union(Set({ ...way, elsewhere: since })) },
      synced: true,
    }
  }

  /// One step that is whole or not there after a stop.
  pure def advance(phase: Phase, d: Disk): Next = {
    pure def go(p: Phase): Next = { phase: p, disk: d, synced: false }
    match phase {
      | Nobody => go(Nobody)
      | Running => go(Running)
      | Making =>
          if (not(d.costs)) { phase: Making, disk: { ...d, costs: true }, synced: false }
          else { phase: Nobody, disk: { ...d, listed: true }, synced: false }
      | Starting => {
          phase: Looking,
          disk: { ...d, armed: d.look.fold(d.armed, (armed, users) => armed.intersect(users)), look: Set() },
          synced: false,
        }
      | Looking => d.orders.fold(go(Attending), (_, order) =>
          { phase: start(d, order), disk: { ...d, look: Set(d.armed) }, synced: false })
      | Noting(n) => {
          phase: Writing({ order: n.order, left: n.order.files }),
          disk: { ...d, runs: d.runs.union(Set({
            number: n.order.number, before: n.before, goal: n.order.goal, files: n.order.files, elsewhere: Set(),
          })) },
          synced: true,
        }
      | Writing(w) =>
          if (w.left == Set()) go(Telling(w.order.number))
          else {
            val f = some(w.left)
            val after = Writing({ ...w, left: w.left.exclude(Set(f)) })
            if (d.files.get(f) != w.order.shown.get(f)) go(after)
            else { phase: after, disk: {
              ...d, files: d.files.set(f, w.order.goal.get(f)), armed: d.armed.union(Set(f)),
            }, synced: false }
          }
      | Telling(number) => d.runs.filter(r => r.number == number).fold(go(Attending), (_, way) => tell(d, way))
      | Reporting(report) => { phase: Clearing, disk: { ...d, report: Set(report) }, synced: true }
      | Clearing => { phase: Attending, disk: { ...d, orders: Set() }, synced: false }
      | Attending =>
          if (d.look == Set()) { phase: Attending, disk: { ...d, look: Set(d.armed) }, synced: false }
          else if (d.report.subseteq(d.view)) { phase: Running, disk: { ...d, report: Set() }, synced: false }
          else { phase: Attending, disk: { ...d, view: d.view.union(d.report) }, synced: false }
    }
  }

  // ------------------------------------------------------------ environment

  type Fault =
    | Unconfirmed           // changed without a word of the user, or after the user was told of the end
    | NotAsShown            // begun though a chosen file was another one
    | Overwritten           // a content that is nowhere else
    | Untrue                // the report
  type Watch = {
    confirmed: Set[Order],
    saves: int,
    stops: int,
    changed: Set[int],      // orders for which a file was changed
    stopped: Set[int],      // orders that were begun when the process stopped
    powerTook: bool,        // the new session was in the list, and then not
    faults: Set[Fault],
  }

  var phase: Phase
  var disk: Disk
  /// What the disk may hold when the power goes: this, or what it held after the last `fsync` or
  /// at any time since.
  var durable: Set[Disk]
  var watch: Watch

  pure def blame(w: Watch, is: bool, f: Fault): Watch =
    if (is) { ...w, faults: w.faults.union(Set(f)) } else w

  /// Compares what the process does with what the user knows.
  pure def note(w: Watch, before: Disk, now: Phase, after: Next): Watch = {
    val touched = FILES.filter(f => after.disk.files.get(f) != before.files.get(f))
    val order = match now { | Writing(it) => it.order.number | _ => 0 }
    val agreed = w.confirmed.filter(o => o.number == order)
    val said = after.disk.report.exclude(before.report)
    { ...w, changed: if (touched == Set()) w.changed else w.changed.union(Set(order)) }
      .blame(touched != Set() and not(agreed.exists(o => touched.subseteq(o.files))), Unconfirmed)
      .blame(touched != Set() and (w.stopped.contains(order) or before.view.exists(r => r.number == order)), Unconfirmed)
      .blame(match now {
        | Noting(n) => n.order.files.exists(f => n.before.get(f) != n.order.shown.get(f))
        | _ => false
      }, NotAsShown)
      .blame(touched.exists(f => not(before.runs.exists(r => r.number == order and r.before.get(f) == before.files.get(f)))),
        Overwritten)
      .blame(said.exists(r => r.begun != w.changed.contains(r.number) and
        not(r.begun and before.runs.exists(way => way.number == r.number))), Untrue)
  }

  action keep(d: Disk, synced: bool): bool = all {
    disk' = d,
    durable' = if (synced) Set(d) else durable.union(Set(d)),
  }

  action init = all {
    phase' = Nobody,
    disk' = {
      files: FILES.mapBy(_ => 1), orders: Set(), runs: Set(), report: Set(), view: Set(), costs: false, listed: false,
      armed: Set(), look: Set(),
    },
    durable' = Set({
      files: FILES.mapBy(_ => 1), orders: Set(), runs: Set(), report: Set(), view: Set(), costs: false, listed: false,
      armed: Set(), look: Set(),
    }),
    watch' = { confirmed: Set(), saves: 0, stops: 0, changed: Set(), stopped: Set(), powerTook: false, faults: Set() },
  }

  action works: bool = {
    val after = advance(phase, disk)
    all {
      after.phase != phase or after.disk != disk,
      phase' = after.phase,
      keep(after.disk, after.synced),
      watch' = note(watch, disk, phase, after),
    }
  }

  action order(goal: Tree, files: Set[int], begins: Phase): bool = {
    val it = { number: watch.confirmed.size() + 1, goal: goal, shown: disk.files, files: files }
    all {
      files != Set(),
      watch.confirmed.size() < CONFIRMS,
      phase' = begins,
      keep({ ...disk, orders: Set(it) }, true),
      watch' = { ...watch, confirmed: watch.confirmed.union(Set(it)) },
    }
  }
  pure def differ(a: Tree, b: Tree): Set[int] = FILES.filter(f => a.get(f) != b.get(f))

  /// The user has seen the list and confirms a new session with some of its files. If the last
  /// try stopped before the session was there, it is tried again.
  action branch: bool = {
    val goal = FILES.mapBy(_ => 0)
    nondet files = differ(goal, disk.files).powerset().exclude(Set(Set())).oneOf()
    all { phase == Nobody, not(disk.listed), order(goal, files, Making) }
  }
  /// The user undoes that they put files back. The process ends for it and starts again.
  action takeBack: bool = {
    nondet way = disk.runs.oneOf()
    all { phase == Running, order(way.before, way.files.exclude(way.elsewhere).intersect(differ(way.before, disk.files)), Nobody) }
  }
  action open: bool = all {
    phase == Nobody,
    disk.listed,
    phase' = Starting,
    disk' = disk,
    durable' = durable,
    watch' = watch,
  }
  action save: bool = {
    nondet f = FILES.oneOf()
    all {
      watch.saves < SAVES,
      phase' = phase,
      keep({ ...disk, files: disk.files.set(f, 2 + watch.saves), armed: disk.armed.exclude(Set(f)) }, false),
      watch' = { ...watch, saves: watch.saves + 1 },
    }
  }
  /// The process is killed, and with it the power may go.
  action stop: bool = {
    nondet kept = durable.oneOf()
    nondet workspace = Set(kept, disk).oneOf()
    val left = { ...kept, files: workspace.files, armed: workspace.armed }
    all {
      watch.stops < STOPS,
      phase != Nobody or durable != Set(disk),
      phase' = Nobody,
      disk' = left,
      durable' = Set(left),
      watch' = {
        ...watch,
        stops: watch.stops + 1,
        powerTook: watch.powerTook or disk.listed and not(left.listed),
        stopped: watch.stopped.union(match phase { | Writing(w) => Set(w.order.number) | _ => Set() }),
      },
    }
  }

  action step = any { works, branch, takeBack, open, save, stop }

  // ------------------------------------------------------------- invariants

  /// 1.
  invariant onlyWhatWasConfirmed = not(watch.faults.contains(Unconfirmed))
  invariant nothingUnlessAsShown = not(watch.faults.contains(NotAsShown))
  /// 2.
  invariant nothingIsOverwritten = not(watch.faults.contains(Overwritten))
  invariant wayBackIsThere = FILES.forall(f => disk.files.get(f) == 0 implies
    durable.forall(d => d.runs.exists(r => r.goal.get(f) == 0 and r.before.get(f) != 0)))
  /// 4. Whatever the power leaves too, once the session runs.
  invariant agentWaits = phase == Running implies disk.orders == Set() and disk.report == Set()
  invariant userHearsOfEveryFile = phase == Running implies watch.confirmed.forall(o =>
    disk.runs.exists(r => r.number == o.number) implies
      disk.view.exists(r => r.number == o.number and r.back.union(r.not) == o.files))
  invariant everyReportIsWhole = disk.view.union(disk.report).forall(r =>
    watch.confirmed.exists(o => o.number == r.number and r.back.union(r.not) == o.files))
  invariant reportIsTrue = not(watch.faults.contains(Untrue))
  /// 5.
  invariant listedMeansWhole = durable.union(Set(disk)).forall(d =>
    d.listed implies d.costs and (d.orders != Set() or d.report != Set() or d.view != Set()))
  /// 6.
  invariant whatComesBackIsNotTheUsers = disk.look.forall(users => users.intersect(disk.armed) == Set())
  invariant agentIsLookedFor = phase == Running implies disk.look != Set()

  // Reachable states, so that an empty model fails.
  observation allIsBack = phase == Running and disk.view.exists(r => r.back == FILES)
  observation halfIsBack = phase == Running and disk.view.exists(r => r.back != Set() and r.not != Set())
  observation nothingWasDone = phase == Running and disk.view.exists(r => not(r.begun))
  observation userSavedMeanwhile = disk.runs.exists(r => r.elsewhere != Set())
  observation undoneAgain = phase == Running and disk.view.size() == 2 and disk.view.forall(r => r.back != Set())
  observation stoppedHalfWay = phase == Running and watch.stopped != Set()
  observation disarmedLater = phase == Running and disk.armed == Set() and watch.changed != Set() and watch.stopped != Set()
  observation powerTookTheList = watch.powerTook
  observation madeInTheSecondTry = disk.listed and watch.confirmed.size() == 2 and disk.view == Set()
}
