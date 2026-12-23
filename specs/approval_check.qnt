/// The sizes to check. `REQUESTS = 2` already fills the queue: a third submission
/// is refused without being stored. Pull requests check `approval_small`.
module approval_small {
  import approval(REQUESTS = 2, QUEUE_LIMIT = 2, UIS = Set("tui", "gui"), CRASHES = 1, FOR_REPLAY = false).* from "./approval"
}
module approval_large {
  import approval(REQUESTS = 3, QUEUE_LIMIT = 2, UIS = Set("tui", "gui"), CRASHES = 1, FOR_REPLAY = false).* from "./approval"
}
