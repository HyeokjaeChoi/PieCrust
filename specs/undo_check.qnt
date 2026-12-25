/// The sizes to check. Pull requests check `undo_small`.
module undo_small {
  import undo(FILES = Set(1, 2), CONFIRMS = 2, SAVES = 2, STOPS = 2).* from "./undo"
}
module undo_large {
  import undo(FILES = Set(1, 2, 3), CONFIRMS = 3, SAVES = 2, STOPS = 3).* from "./undo"
}
