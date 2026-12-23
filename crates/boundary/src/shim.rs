//! The `git` in front of `PATH`.
//!
//! In a repository below the workspace, whose `.git` is closed inside, git would go on to the
//! workspace's own and commit there. This says instead why git does not work.
//!
//! On macOS the workspace's `.git` is closed as well, and nothing can be put in its place. So
//! this adds the names of the session's git directory and of the workspace, but only where git
//! would have found the workspace's own repository: a session whose environment said so would
//! commit the workspace's files from every temporary repository.
//!
//! It keeps nothing safe. What goes around it finds a repository that it cannot read.
//!
//! On macOS hooks, aliases and `rebase --exec` do not meet it: git puts its own directory first in their
//! `PATH` and tells them the repository in `GIT_DIR`, as for every repository that is named.
//! They work, but one that goes to another repository has to unset `GIT_DIR` first.

use std::path::PathBuf;

/// Follows lines that set `real`, `workspace` and `session`, and `submodule`, which says whether a
/// folder is one. `session` is empty where git finds the session's git directory by itself.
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
while :; do
  if submodule "$folder"; then
    closed submodule
  fi
  [ ! -e "$folder/.git" ] || break
  [ "$folder" != / ] || exec "$real" "$@"
  # A bare repository.
  [ -f "$folder/HEAD" ] && [ -d "$folder/objects" ] && [ -d "$folder/refs" ] && exec "$real" "$@"
  folder=${folder%/*}
  folder=${folder:-/}
done
case $folder in
  "$workspace") ;;
  "$workspace"/*)
    # Linux covers the closed ones with a folder that cannot be written, or with a device. The
    # session itself can make others there. On macOS all are closed.
    if [ -n "$session" ] || [ -c "$folder/.git" ] || [ ! -w "$folder/.git" ]; then
      closed repository
    fi
    exec "$real" "$@"
    ;;
  *) exec "$real" "$@" ;;
esac
[ -z "$session" ] || set -- --git-dir="$session" --work-tree="$workspace" "$@"
exec "$real" "$@"
"##;

/// The text of the program. All paths are resolved. `submodules` are the `.git` of each.
pub(crate) fn text(real: &str, workspace: &str, session: &str, submodules: &[PathBuf]) -> String {
    let quoted = |word: &str| format!("'{}'", word.replace('\'', r"'\''"));
    let folders: String = submodules
        .iter()
        // Where there is none, git works on the repository above.
        .filter(|dot_git| dot_git.symlink_metadata().is_ok())
        .filter_map(|dot_git| dot_git.parent()?.to_str())
        .map(|folder| format!("    {}) return 0 ;;\n", quoted(folder)))
        .collect();
    format!(
        "#!/bin/sh\n\
         # Written by PieCrust. This session has a git directory of its own, and the .git of other\n\
         # repositories is closed in this sandbox.\n\
         real={}\nworkspace={}\nsession={}\n\
         submodule() {{\n  case $1 in\n{folders}  esac\n  return 1\n}}\n{SCRIPT}",
        quoted(real),
        quoted(workspace),
        quoted(session),
    )
}
