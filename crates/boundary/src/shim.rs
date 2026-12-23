//! The `git` in front of `PATH` on macOS.
//!
//! The workspace's `.git` is closed inside, and nothing can be put in its place. So a small
//! program adds the names of the session's git directory and of the workspace, but only where
//! git would have found the workspace's own repository: a session whose environment said so
//! would commit the workspace's files from every temporary repository.
//!
//! It keeps nothing safe. What goes around it finds a repository that it cannot read.
//!
//! Hooks, aliases and `rebase --exec` do not meet it: git puts its own directory first in their
//! `PATH` and tells them the repository in `GIT_DIR`, as for every repository that is named.
//! They work, but one that goes to another repository has to unset `GIT_DIR` first.

use std::path::PathBuf;

/// Follows lines that set `real`, `workspace` and `session`, and `submodule`, which says whether a
/// folder is one.
const SCRIPT: &str = r##"
# Whoever names a repository gets that one.
[ -z "${GIT_DIR-}" ] || exec "$real" "$@"

folder=$(pwd -P) || exec "$real" "$@"
next=
for word; do
  case $next in
    folder)
      # An empty name changes nothing.
      [ -z "$word" ] || folder=$(cd "$folder" 2>/dev/null && cd "$word" 2>/dev/null && pwd -P) || exec "$real" "$@"
      next=
      continue
      ;;
    skip)
      next=
      continue
      ;;
  esac
  case $word in
    -C) next=folder ;;
    -c | --config-env | --namespace | --attr-source | --shallow-file) next=skip ;;
    --git-dir | --git-dir=* | --work-tree | --work-tree=* | --bare) exec "$real" "$@" ;;
    -*) ;;
    # These make another one.
    init | clone) exec "$real" "$@" ;;
    *) break ;;
  esac
done

closed() {
  echo "PieCrust: git does not work in the $1 $folder in this session, because its settings can hold a password" >&2
  exit 128
}
while [ ! -e "$folder/.git" ]; do
  if submodule "$folder"; then
    closed submodule
  fi
  [ "$folder" != / ] || exec "$real" "$@"
  # A bare repository.
  [ -f "$folder/HEAD" ] && [ -d "$folder/objects" ] && [ -d "$folder/refs" ] && exec "$real" "$@"
  folder=${folder%/*}
  folder=${folder:-/}
done
case $folder in
  "$workspace") ;;
  "$workspace"/*) closed repository ;;
  *) exec "$real" "$@" ;;
esac
exec "$real" --git-dir="$session" --work-tree="$workspace" "$@"
"##;

/// The text of the program. All paths are resolved. `submodules` are the `.git` of each.
pub(crate) fn text(real: &str, workspace: &str, session: &str, submodules: &[PathBuf]) -> String {
    let quoted = |word: &str| format!("'{}'", word.replace('\'', r"'\''"));
    let folders: String = submodules
        .iter()
        .filter_map(|file| file.parent()?.to_str())
        .map(|folder| format!("    {}) return 0 ;;\n", quoted(folder)))
        .collect();
    format!(
        "#!/bin/sh\n\
         # Written by PieCrust. The .git of the workspace is closed in this sandbox, and this session\n\
         # has a git directory of its own. This adds its name where git would find the workspace's.\n\
         real={}\nworkspace={}\nsession={}\n\
         submodule() {{\n  case $1 in\n{folders}  esac\n  return 1\n}}\n{SCRIPT}",
        quoted(real),
        quoted(workspace),
        quoted(session),
    )
}
