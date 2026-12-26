/// The sizes to check. One of a kind is told, so two made-up names are one more than that. Pull
/// requests check `spending_small`.
module spending_small {
  import spending(REQUESTS = 2, TOGETHER = 2, LIMITS = Set(4), INVENTED = 2, CUTS = 1, EACH = 1,
    CRASHES = 1, FAILS = 1, FOR_REPLAY = false).* from "./spending"
}
module spending_large {
  import spending(REQUESTS = 3, TOGETHER = 2, LIMITS = Set(4), INVENTED = 2, CUTS = 1, EACH = 1,
    CRASHES = 1, FAILS = 1, FOR_REPLAY = false).* from "./spending"
}
