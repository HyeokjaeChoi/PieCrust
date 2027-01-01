# A session works in its own folder if wanted

If the user chooses it when starting a new session, PieCrust makes one git worktree of that repository and the session works there. This is called the **own folder**. Without choosing it, the session works in the workspace as now, and the choice is not remembered. Several sessions in the same repository run without touching each other's files, and the files the user was editing stay as they are.

- **branch**: `piecrust/<short ID>` is newly made from the current HEAD. The agent's commits pile up on this branch through the taking-out step of [ADR 0009](0009-sandbox-per-os.md) as it is. Merging is done by the user. The screen shows the branch name and lets one copy `git merge piecrust/…`.
- **Place**: `~/.piecrust-work/<folder name>-<short ID>`, which only this user can enter. Put inside the repository, the session of the original folder could write there and search and build tools would read it twice. Put inside another PieCrust folder, the rule "the sandbox does not reach PieCrust's folders" would break.
- **Making**: the git outside makes only the name and index (`worktree add --no-checkout`). hooks and fsmonitor are off. **The files are unpacked inside the sandbox** by the session's own git. Unpacking outside would run the filters written in the repository's settings on the host. No new rule is made: the very sandbox the session will use is started once before pi.
- **Settings**: policy, MCP servers, memory and checked skills are those of the original workspace. Of the policy's `read_paths` and `write_paths`, those inside the original folder are removed. Of `denied_paths`, those inside the original folder are closed **in two places**: the original place and the same place in the own folder.
- **What was checked is counted by content.** The record of checking a skill is the hash of its content. If the skill on the branch differs from what was checked, it is asked again. The list of MCP servers is outside the workspace, so a branch cannot change it.
- **Closed files**: `.env*` that are in git and blocked paths are not unpacked. They are written as skip-worktree in the index so that `git add -A` does not commit them as deleted. Linux can only hide what exists, so when making it, an empty file or folder is put at the blocked place and hidden. What is added to the policy later is closed from the next time the session is opened. Files already unpacked stay on disk and only the session cannot reach them. On Linux, if it is not in the folder, that session does not start and says to make it.
- **What does not come along**: uncommitted changes and files that git ignores (`node_modules`, `.env`). This is said at start.
- **Undo**: the store and "is another session running" are separate per folder. A forked session uses the same own folder.
- **Deleting**: an own folder belongs to the sessions that worked in it. It is deleted together when the last session is deleted, and before that it says what will disappear. Uncommitted files are counted. So are things only staged in the index, and what was put by hand in `.env*` and blocked paths. Files that git ignores are not counted, and it says they disappear together. For other git repositories inside (a submodule fetched even once, a repository the user made), the number is said. Their settings can call programs, so their inside is not looked into, and it says it was not checked. An unfinished rebase, merge or cherry-pick is said too. The changes git had put aside then are in neither files nor a branch. The branch is kept. If it is still at the commit of when it was made and no other folder uses it, the branch is deleted too.
- **What was not said is not deleted**: counting, deciding and deleting are done holding one lock for the whole own folder. Just before deleting, it looks again. If there is more than was said, another repository newly appeared or changed, there is a commit on no branch, there is a commit of only this folder in `refs/worktree/`, `git worktree lock` is set, or another folder uses that branch, **the folder is kept and this is said**. From then on the folder is the user's ordinary worktree.
- **What was not seen is not counted as 0**: if there is a folder that cannot be opened or not everything is seen in time, it says it could not count. If the original repository is gone or cannot be opened, it says that too. If you hear that and say to delete, it deletes.
- **Unasked cleanup does not overrule git**: a session that never received a prompt is cleared by the next start. Since nobody is asked, only when, as far as we see, it is as it was made does it have git delete it with `git worktree remove` without `--force`. If git refuses or we cannot see it, the folder is kept and this is said once. git reads the files again before deleting, so the filters written by the repository are turned off here too. `--force` is used only on a folder that died before it was fully made, because git locks such a folder by itself.
- **Names**: macOS Finder writes Korean names decomposed into letters, and git writes them composed. The own folder's name is composed. Only macOS treats the two forms as the same when comparing. On Linux they are different folders.
- **When stopped**: before making, the record is written to disk first. When deleting, the folder is renamed first, so a half-deleted folder is not taken to be changed by the user. One that died before being fully made is cleared by the next start. Until then nobody worked there. Because git can finish what it was doing even if the session dies, git holds a share of the session's lock. Until that git ends, the next start does not touch that session, and the start after that clears it.
- **Refusals**: not a git repository or not its root, no first commit, sparse checkout, already an own folder, not enough space. The reason is said, and it does not silently start in the original folder. Starting a new ordinary session in an own folder is refused too, because the original folder's policy would not apply there. `새 세션` ("new session") on screen starts in the original folder.

## Two sessions sharing one repository

The session of an own folder and the session of the original folder share the objects and refs of one repository. What is separate is files, index and HEAD.

- **Reading**: a session can read all of the repository's objects. So can it another session's commits once they have come out to the repository. This is no different from the own git directory of [ADR 0009](0009-sandbox-per-os.md).
- **Moving**: a session can move **only the one branch checked out in its folder**. For a session of an own folder, its `piecrust/<short ID>`; for a session of the original folder, what the user checked out there. Changing another branch inside with `git update-ref` changes only the session's own git directory, and in the repository it is kept under `refs/piecrust/<session>/`.

## Two sessions running at once in one own folder

A forked session shares the earlier session's own folder. Running both at once is exactly the same as two sessions in one workspace. Nothing new is promised.

- Files are not separated. Each sees the other's changes and can overwrite them. The screen says another session is running in the same folder.
- There is an own git directory per session and one branch. The first commit to come out moves the branch. If the other session's commit does not continue from there, the branch is not moved and it is kept in `refs/piecrust/<session>/`. Neither disappears.
- The folder disappears only when both are deleted. Even if deleted from two windows at once, the later one asks again about the files left in the folder.
- No test: there is no test for this case alone. The rules are the same code as for two sessions in one workspace.

## Considered Options

- **Copying the whole folder (APFS clone)**: convenient, as ignored files come along. `.env` comes along too, a new way of giving commits back would have to be made, and it is slow on Linux.
- **Always an own folder**: one would start in a folder without installed dependencies, and merging the result would come up every time. Claude's desktop app also has it off at first.
- **Detached HEAD without a branch** (Codex): does not take a branch name. Our taking-out step moves a branch forward, so a name is needed for the user to find the result.
- **`.worktreeinclude`** (in Claude Code and Codex): copies selected ignored files. Not in the first version. Even if added, `.env` is closed by the sandbox, so it is not copied.
- **A merge button**: not in the first version. Merging changes the user's working files, so it needs a separate design that handles conflicts and files being edited.

## Consequences

- Dependencies have to be installed again in an own folder. Ports, databases and caches of other folders are not separated.
- The repository's filters are not run, so Git LFS files stay as pointers. submodules are empty, and the user can fetch them.
- The user can do `git merge piecrust/…` in the original folder, but cannot check out that branch there while the own folder exists, because git attaches one branch to only one worktree.
- It uses as much more disk as the folder, and one more undo store appears.
- If the policy opened a path that **wraps** the original folder, the original folder is open too. The user set it, so it is followed. Even then the blocked paths are closed at the original place.
- There is one record of checking a skill per name. Checking different content in an own folder makes the original folder ask again too. It errs only toward asking.
- If the user deletes an own folder by hand, that session does not start and says why. The conversation stays.
- A kept folder has no session. An ordinary session cannot be started there either. The user deletes it.
- Unasked cleanup is deleted by git on the spot. If the computer goes off during it, the half-remaining folder looks like a changed folder, and the next start keeps it. What disappeared is only files that are in the commit.
- Uncommitted work disappears with the last session. Saying so before deleting is the only protection.

## Tests

- While making, deleting and counting, hooks, fsmonitor and filters written by the repository do not run: `cp04_folder_of_its_own_runs_what_the_repository_names`
- Even with two sessions working at once, each moves only its own branch, and the original folder's files, index and branch stay as they are. The same when trying to move another branch inside with `git update-ref`: `cp04_session_in_a_folder_of_its_own_changes_the_users_or_another_branch`
- Blocked paths and `.env*` are closed in two places, and a commit does not take them as deleted. An ordinary session does not start in an own folder: `cp07_what_the_policy_denies_is_open_in_a_folder_of_its_own`, `cp04_what_the_policy_denies_is_open_in_a_folder_of_its_own`
- What is added to the policy after making is closed on reopening, and what was not in the folder cannot be made either: `cp07_what_the_policy_denies_later_is_open_in_a_folder_that_is_there`
- A checked skill counts only for the same content: `cp12_yes_to_a_skill_counts_for_another_content_in_a_folder_of_its_own`
- If it dies while making or deleting, the next start clears it without remainder, and leaves a folder where the user put files: `cp21_folder_of_its_own_is_left_half_made_or_goes_with_work_in_it`, `cp21_removal_of_a_folder_that_is_killed_leaves_half_of_it`
- A folder made by a git that outlived a dead session is cleared too: `cp21_git_that_outlives_a_killed_start_leaves_a_folder_behind`
- The folder goes with the last session, it asks again if files increased after counting, and commits stay on the branch: `cp21_folder_of_its_own_goes_with_more_than_the_user_was_told`, `cp21_more_than_was_told_goes_with_the_folder`
- Even if two processes delete two sessions sharing a folder at once, the folder does not disappear without being said: `cp21_two_deletions_at_once_take_a_folder_along_unsaid`
- A commit on no branch, `git worktree lock` and a branch used by another folder keep the folder: `cp21_commit_on_no_branch_goes_with_the_folder`, `cp21_folder_that_git_is_to_keep_goes`
- A file put by hand where the sandbox closes is counted: `cp21_file_that_the_sandbox_closes_goes_uncounted`
- Other git repositories inside do not disappear unsaid. For a session without a prompt the folder stays, and when the user deletes it, it asks again. Even if the number is the same, it asks again if it is a different repository or its inside changed: `cp21_work_in_a_submodule_goes_with_the_folder_unsaid`, `cp21_one_repository_in_the_folder_goes_for_another`
- Changes that an unfinished rebase or merge put aside and commits only in `refs/worktree/` do not disappear unsaid: `cp21_change_that_git_has_put_aside_goes_with_the_folder_unsaid`
- Changes only in the index, folders that cannot be opened and a vanished repository are said: `cp21_staged_change_goes_with_the_folder_uncounted`, `cp21_folder_that_cannot_be_opened_counts_as_empty`, `cp21_folder_whose_repository_is_gone_stays_unsaid`
- What became of a kept folder does not disappear even if deletion asks again or a start is refused: `cp21_what_became_of_a_folder_is_not_said_when_the_answer_is_another`
- A folder with a decomposed name is deleted too, and on Linux the two forms are not seen as one: `cp21_folder_with_a_name_in_parts_never_goes`, `cp21_two_folders_are_taken_for_one`
- If it is not a whole repository, it is not made and the reason is said: `cp05_folder_of_its_own_is_made_of_what_is_no_whole_repository`
- Choosing an own folder on the desktop screen starts from the original folder (asks for a folder if none), the branch and copy button show in the conversation bar and are not cut off in a narrow window. A branch that a shell reads as more than a name has no copy button, and the delete dialog says what will disappear and does not delete with Enter: `cp12_gui_folder_of_its_own_is_not_offered_or_starts_in_another_folder`, `cp12_gui_folder_of_its_own_is_started_without_a_folder_of_the_user`, `cp12_gui_branch_of_the_session_is_not_seen_beside_its_folder`, `cp12_gui_merge_command_is_not_copied_or_only_by_the_pointer`, `cp21_gui_branch_that_a_shell_reads_as_more_than_a_name_can_be_copied`, `cp21_gui_folder_of_its_own_is_deleted_without_saying_what_goes_with_it`
- No test: refusing for lack of space, Git LFS, when the power goes off. The tests only kill processes.
