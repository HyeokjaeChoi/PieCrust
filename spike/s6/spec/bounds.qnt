/// Spike only: sizes that were measured.
module b_2_1 { import approval(REQUESTS = 2, QUEUE_LIMIT = 1, UIS = Set("tui", "gui"), CRASHES = 1, FOR_REPLAY = false).* from "./approval" }
module b_2_2_effects { import approval(REQUESTS = 2, QUEUE_LIMIT = 2, UIS = Set("tui", "gui"), CRASHES = 1, FOR_REPLAY = true).* from "./approval" }
module b_2_2_c2 { import approval(REQUESTS = 2, QUEUE_LIMIT = 2, UIS = Set("tui", "gui"), CRASHES = 2, FOR_REPLAY = false).* from "./approval" }
module b_3_2_c0 { import approval(REQUESTS = 3, QUEUE_LIMIT = 2, UIS = Set("tui", "gui"), CRASHES = 0, FOR_REPLAY = false).* from "./approval" }
module b_3_2_ui1 { import approval(REQUESTS = 3, QUEUE_LIMIT = 2, UIS = Set("tui"), CRASHES = 1, FOR_REPLAY = false).* from "./approval" }
module b_3_2 { import approval(REQUESTS = 3, QUEUE_LIMIT = 2, UIS = Set("tui", "gui"), CRASHES = 1, FOR_REPLAY = false).* from "./approval" }
