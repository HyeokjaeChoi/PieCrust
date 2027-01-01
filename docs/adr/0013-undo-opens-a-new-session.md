# Undo opens a new session, and files are changed only after being moved aside

Taking a conversation back and forking it are the same thing. A **new session** is opened with the record up to just before that message. The current session stays in the list with its record. So nothing is lost by taking the conversation back, and cancelling an undo is opening the earlier session.

Files are returned too only when wanted. There is one promise. **The user's files and commits are not lost.** This holds even if the user saves while files are being returned.

- Just before sending a prompt and when the agent rests, the workspace's files are put into PieCrust's repository. This repository is outside the workspace and shares nothing with the user's `.git`.
- The list of what will change is shown first. What is selected at first is **files that changed only while the agent was running and that the agent's edit tool changed**. Files changed by commands, and files that also changed while the agent rested or while another session ran, are only shown, and the user can select them. If anything changed after it was shown, it is not done.
- When changing, the current file is first **moved to a name beside it**, checked to be the same as what was stored, and then removed. There is no step that writes over an existing file.
- The program that writes is **the same one** that the changes panel uses. It runs in a sandbox that sees only the workspace, and it is called from two places. This program is the one exception to "working files are not written" in [ADR 0009](0009-sandbox-per-os.md).
- The files from before the undo stay for 30 days as **the way back**, and are left out of the cleanup that reduces size. The undo can be cancelled from either the earlier or the new session. Deleting both sessions removes it, and this is said before deleting.
- If it stops in the middle (kill, full disk), it is not continued. The next start looks at the files one by one and says what was returned and what was not. The undo can be cancelled from that state too.
- Commits, branches and the index are not touched. The agent's commits stay. Returned files look modified to git.

## Considered Options

- **Having git return the files** (`read-tree -m -u`, `git stash apply`): tried, and it silently overwrote files that git ignores, stopped with only half returned when one object was missing, and lost files saved while it was writing. pi's example `git-checkpoint` does not store new files.
- **Borrowing the user's objects** (alternates): the first save is fast and small. When the user ran `git gc --prune=now`, the points broke and after that nothing could even be stored.
- **Recording only the agent's edit tool**: light, but does not know what `bash` changed.
- **Editing the current session's record**: the undo cannot be undone.
- **Using pi's `fork`**: a new record appears in the same session directory and diverges from the record we keep. We confirmed that cutting the record line by line is enough.

## Consequences

- Files the user edited while the agent was running cannot be told apart from the agent's. They show in the list, and the content from before the undo stays in the repository.
- One gap remains. What a program that kept a moved file **open** writes after the last comparison is lost. So is what it keeps writing after the undo. Programs that save by name, like editors, do not have this gap.
- Files that git ignores (also those ignored by the user's `core.excludesFile`), files blocked by the policy or sandbox (`.env`), links and files over 16 MiB are not returned. The `.git` of other repositories inside is not stored either; their files are stored as ordinary files.
- Files that the policy blocked at that time are not returned either. What was stored may not be the content of that time. Files that `.git/info/exclude` ignored at that time look newly created. They are not selected at first.
- If a bare repository made by the agent is selected together, at first it is not returned because "a file changed meanwhile", since PieCrust renames that repository when the earlier session ends. Look at the list again and select.
- If the workspace is a subfolder of the repository, the `.gitignore` above it is not seen.
- One more copy of the files appears outside the workspace. It disappears after 30 days and when that session is deleted.
- A folder with more than 50,000 files or 2 GiB is not stored. The first save of a folder with many files takes long (16 seconds for 20,000). A prompt sent meanwhile has no point, and the screen says so.
- On Linux, the sandbox cannot stop the git that stores files from launching a program. All the settings that git reads are PieCrust's, so there is no reason to launch one, and a test that planted all known ways looks at it. Even if it launches one, it cannot write outside this repository and the workspace.
- To undo, the earlier session has to end. Background jobs and the terminal end too. If another session runs in the same folder, files are not returned. Forking without files works.
- A push, host command or MCP call already gone out cannot be undone.

## Tests

- A forked session does not change the earlier one and ends before the picked message: `cp21_branch_changes_the_earlier_session`, `cp21_model_hears_what_was_cut_off`, `cp21_branch_is_made_twice_or_half`
- The user's files are not lost. A file changed meanwhile is not overwritten, and wherever it stops there is a way back: `cp21_undo_takes_a_change_of_the_user_along`, `cp21_undo_overwrites_what_changed_since_it_was_shown`, `cp21_undo_killed_before_a_file_loses_one_or_its_way_back`, `cp21_undo_killed_half_way_loses_a_file_or_its_way_back`, `cp21_undo_killed_after_the_files_loses_one_or_its_way_back`, `cp21_half_an_undo_is_told_as_a_whole_one`
- The files from before the undo are kept for 30 days, and when they disappear is said: `cp21_way_back_goes_early_or_unsaid`
- The git that stores files does not run programs that the workspace wrote down, and a restored repository is not taken to be the user's: `cp04_recording_of_files_runs_a_program`, `cp04_undo_brings_back_a_repository_that_runs_a_program`
- Randomly mixed undo, fork, hand editing and forced termination are compared with a model that keeps every copy: `cp21_first_undos_differ_from_a_model_that_keeps_every_copy`, `cp21_second_undos_differ_from_a_model_that_keeps_every_copy`, `cp21_third_undos_differ_from_a_model_that_keeps_every_copy`, `cp21_first_kills_leave_what_a_model_that_keeps_every_copy_does_not_have`, `cp21_second_kills_leave_what_a_model_that_keeps_every_copy_does_not_have`
- No test: when the power goes off. The tests only kill processes.
