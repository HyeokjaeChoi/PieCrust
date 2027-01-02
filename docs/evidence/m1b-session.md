# What the M1b session really does

Run on 2026-12-23 on one macOS (arm64) machine. pi 1.10.0, node 24.22.1. The real pi runs inside a real Seatbelt sandbox, and outside is a fake TLS model server on this machine. **No real key, real Keychain or real API was used even once.** So the product binary `piecrust-session` was only compiled, because it reads the Keychain.

To see it yourself, run `cargo run -p piecrust-session --example one_turn`. It prints the streamed answer and the result of a `bash` command that ran inside the sandbox, and exits with 0. On Linux and Windows it prints the reason and exits with 1.

## 1. What works and what is blocked

All the tests are in `crates/session/tests/assembly/macos`. "Pair" means that the same test also checks that the same attempt works where it is allowed.

| Attempt | Result | Test |
|---|---|---|
| A loopback port written in the policy, and the port beside it | connects, refused | `cp04_loopback_port_beside_a_listed_one_is_reached_from_a_session` |
| Another session's proxy port, files, token, processes | all refused. Its own work (pair). Using another's token outside the sandbox gives 401 | `cp04_session_uses_the_proxy_files_or_processes_of_another` |
| commit in a linked worktree | works. The branch, index and files of the main checkout stay as they were. **At first this claim was false.** The shared `.git` was open, so the security review moved the branch and index of the main checkout (A1). The same sequence was turned into a test | `cp05_linked_worktree_starts_without_its_repository`, `cp04_session_in_a_linked_worktree_moves_the_main_checkout` |
| Plant configuration, hooks, a crafted `index`, refs and objects in the host's `.git`, and the user runs `git status`, `add .`, `add -A`, `checkout .`, `commit` | none of the 26 kinds runs or writes outside. Planted without the sandbox, they trigger (pair) | `cp04_host_git_obeys_what_was_planted_in_its_directory` (`crates/sandbox`) |
| Swapping `.git` for another repository during the start | the start is refused. Also refused if it has changed when commits are brought out | `cp05_repository_that_is_swapped_during_the_start_is_opened`, `cp04_commits_go_to_a_repository_that_took_the_place_of_the_users` |
| A commit made inside | when the turn ends it is on the user's branch and the screen says so | `cp04_commit_of_the_session_does_not_reach_the_users_branch`, `cp04_commits_of_a_turn_are_out_only_at_the_end_or_not_told` |
| Meanwhile the user commits, resets, switches branch or stages | what is the user's stays as it was. Commits that cannot be moved are in `refs/piecrust/` | `cp04_branch_that_the_user_moved_is_moved_back`, `cp04_uncommitted_work_of_the_user_is_lost` |
| `kill -9` of the session process while pi runs and at each stage of ending (bundle, check repository, pack, index, directory deletion) | the next start brings out the rest and deletes the directory. The new session starts from that commit. A commit the user threw away does not come back | `cp04_commits_are_lost_when_the_session_process_dies`, `cp04_commit_that_the_user_threw_away_comes_back_after_a_crash` |
| A commit left by a dead session is rejected by the check | the next session starts. The directory stays, and while it exists you are told at every start | `cp04_commits_of_a_dead_session_hold_up_the_next_or_are_not_told` |
| After the user threw away the agent's commit with `git reset`, the agent commits again | the branch stays and the new commit is in `refs/piecrust/`. Merging it makes the ref disappear, and if it was a fast-forward, following resumes from the next commit | `cp04_commit_that_the_user_threw_away_comes_back_with_the_next` |
| A bare repository is planted in a subfolder, then the session ends or dies | the end of the session or the next start renames its `HEAD` and says so. A repository the user cloned meanwhile stays as it was | `cp04_bare_repository_that_a_session_leaves_runs_code_on_the_host`, `cp04_repository_left_in_the_workspace_runs_code_on_the_host` |
| The start is refused after a dead session's commits were brought out | along with the reason for refusing, you are told where the commits are | `cp04_commits_of_a_dead_session_are_not_told_when_the_next_does_not_start` |
| Putting `.env`, `src/.ENV.Local` or a file of `denied_paths` into a commit or stash (the name only, the old content through a merge, by a dead session) | the branch and index stay and it is in `refs/piecrust/`. After the user's next `git commit -a`, `git stash` and `git checkout .` the file is still the same and the content does not become an object. Example files, and commits that remove it from the repository, are moved (pair) | `cp04_commit_takes_over_a_file_that_the_sandbox_closes`, `cp04_commit_of_a_closed_file_is_taken_for_an_open_one` (`policy`) |
| The user commits the same content at the moment the branch is moved | the user's commit remains and `git status` is clean | `cp04_commit_of_the_user_at_the_same_moment_is_taken_back` |
| A commit that puts a file where the user's disk has a folder (the folder holds `.env`), also one left by a dead session | it is only kept. `.env` is there after the user's `git checkout .` and `git reset --hard`. If the folder has become a file on disk too, or the last commit has it as a folder again, it is moved (pair) | `cp04_file_in_place_of_a_folder_takes_a_closed_file_away` |
| Trees git does not make: `.git` (file and folder), `.GIT`, `.g<U+200C>it`, `git~1`, `.git `, `..`, a `.gitmodules` that is a symlink | not brought out, and you are told. The branch stays. A `.gitattributes` that is a symlink is moved (pair) | `cp04_tree_with_a_name_that_git_refuses_is_brought_out` |
| A workspace, session directory or `write_paths` on an HFS+ disk | the start is refused. There `.g<U+200C>it` is `.git` (pair) | `cp04_session_starts_on_a_disk_with_other_names_for_git` (`crates/sandbox`) |
| The token of another repository inside the workspace, and the mode of its `.git` | cannot be found from inside. Cannot be changed | `cp06_token_in_the_settings_of_the_users_repository_is_found_inside`, `cp04_git_directory_is_made_where_the_sandbox_writes` |
| PieCrust's way of speaking and invisible spaces put into a branch name | comes out escaped inside quotes. The same when git repeats it | `cp04_name_of_a_branch_speaks_for_piecrust` |
| A git that answers 2.33.8 | starts without git and says which version is needed (2.34) | `cp04_git_too_old_for_bringing_commits_out_is_used` |
| `git stash` inside | it comes out and is kept when the session ends. What the user was editing may exist only there | `cp04_work_that_the_session_put_aside_is_lost` |
| Six kinds of `.git` crafted to point at another repository: a file, someone else's worktree, a fake repository inside the workspace, a symlink, two named pipes | the start is refused | `cp05_forged_git_link_opens_another_repository` |
| A start whose probe failed | neither the session directory nor the listener remains | `cp05_refused_start_leaves_something_behind` |
| Searching for the marker key in the inside environment, the screen state, every file of the session and workspace, and the arguments and environment of every process | not there. The same search finds the token (pair) | `cp06_llm_key_is_found_inside_the_sandbox` |
| Requests sent directly by `curl` inside with the token: `mcp_servers`, server tools, tool definitions inside messages, URL images | 400. A body like pi's gives 200 (pair). Only what passed reached the model server | `cp06_llm_request_that_reaches_another_host_leaves_a_session` |
| Files open to other users, a state directory that was already open | there are none; the start is refused | `cp06_session_files_are_open_to_other_users` |
| A policy file that is broken, has an unknown key or a path not on disk, is a symlink or a named pipe, or is too large | the start is refused and says which file or path. No file means an empty policy | `cp07_policy_file_that_is_not_understood_starts_a_session` |
| A host the policy allows, any other host | the tunnel opens, 403 | `cp07_host_outside_the_policy_file_is_reached_from_a_session` |
| `kill -9` of the session process of a running turn | no cooperative descendant remains | `cp08_descendant_outlives_a_killed_turn` |
| INT, TERM, HUP to the session process | the session ends in the usual order. No process, directory or port record remains | `cp08_stopped_session_process_leaves_something_behind` |
| Starting the next session where a session killed with `kill -9` was | only the dead session's directory disappears. That of a session running beside it stays (pair) | `cp08_files_of_a_killed_session_stay` |
| Files closed or locked from inside, deep directories measured up to 1,500 levels | all are deleted. If one really cannot be deleted, you are told which directory and the next start deletes it again | `cp08_code_inside_keeps_its_directory_from_being_removed`, `cp08_files_of_a_session_outlive_it` |
| Dropping `Started` without ending it | it ends in the same order as `end()` | `cp08_dropped_session_leaves_its_files` |
| The system hands out again a port that a remaining descendant knows | it is not used and another port is taken | `cp08_session_gets_a_port_that_a_survivor_knows` |
| A descendant detached with `setsid` and a double fork that even killed the watcher | it survives but cannot reach outside files or the network, and cannot use the next session's proxy either | `cp08_survivor_reaches_files_or_the_next_session` |
| Abort while `bash` is running | the command ends and the session takes the next prompt | `cp08_abort_leaves_the_command_running` |
| pi confirms the abort while a child of the command has escaped pi's kill | that child ends too. A server left by an earlier run lives (pair) | `cp08_command_that_outran_the_kill_lives_on_after_an_abort` |
| Confirming an abort with the process that watches the sandbox stopped | after 5 seconds the session is ended and you are told that something may remain | `cp08_stopped_watcher_holds_an_abort` |
| A harness that ignores the abort, and one that ignores it while pouring out output | after the deadline (5 seconds) the session is ended | `cp08_harness_that_ignores_an_abort_runs_on`, `cp08_flood_from_the_harness_holds_off_the_deadline` |
| A harness that writes 15 MB records without end | other work on the same runtime and reading the session are not delayed, and memory stays under 300 MB | `cp09_flood_of_large_records_holds_up_the_process_or_fills_its_memory` |
| A message with more than 4,096 content pieces | only that record is skipped | `cp09_message_of_countless_parts_is_taken_apart` |
| A harness that does not read stdin, a harness that ended by itself | the session is ended and the reason is left | `cp09_harness_that_does_not_read_holds_the_session`, `cp09_harness_that_is_gone_leaves_the_session_open` |

The safety devices were removed by hand one at a time and the corresponding tests were seen to fail: no deadline; pushing the deadline back with every record that arrives; waiting on a full write queue; not passing the abort to pi; opening a file by following a link; writing the key into a session file; not deleting the session directory; file permission 0644; not looking at the directory permission. Mutation testing was not run, because the changed code really runs on this machine.

All of these tests also passed on the `macos-26` runner in CI ([51252356339](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51252356339)). **That run is red.** `cp04_program_inside_gets_the_raised_descriptor_limit` of `sandbox` failed. The test relies on the shell removing the `DYLD_*` variables when it starts itself again; if a variable remains, `harden_process` refuses because there is already a thread. Giving `LD_X=1` makes it fail the same way on this machine. It is a problem of the test, not of the product, and it passes when the environment is not passed on to the child.

## 2. Start time

Measured from when `boundary::start` is called. `one_turn` built in release was run 30 times. Other work was running on the machine, and the 1-minute load then was 11 to 20.

| Interval | Median | Fastest | Slowest |
|---|---|---|---|
| Up to reading the policy, directory, proxy, probe and starting pi | 20 ms | 19 ms | 37 ms |
| Until pi answers that it received the first prompt | 310 ms | 296 ms | 607 ms |

The session's own git directory adds to this. The following was measured on repositories made for it, with an optimized build that kept debug information. The load was 6 to 11; start and end were measured again at a load between 3 and 5, after the fixes of the security review were also in. The small repository has 1 file and 2 commits; the large one has 50,000 files and 5,001 commits (`.git` 104 MB) and 100,000 more files that git ignores.

| Interval (median) | Small repository | Large repository |
|---|---|---|
| Start, with git / without | 54 / 20 ms | 460 / 363 ms |
| First `git status` inside / later | 0.23 / 0.01 seconds | 0.38 / 0.14 seconds (host 0.11 seconds) |
| No new commit at the end of a turn | 49 ms | 44 ms |
| Bringing out one commit | 0.29 seconds | 0.33 seconds |
| Bringing out 100 MB / 1 GB | 3.4 / 15 seconds | 3.7 seconds / not measured |
| Session end, nothing done / one commit | 0.11 / 0.33 seconds | 0.32 / 0.44 seconds |
| Of that, time to find the repository, start / end | under 1 ms | 277 / 274 ms |

The start of the large repository is set by finding the repository. It scans 160,000 names. This runs together with the probe, but the probe is done in 20 ms.

Almost all of it is pi's own start. When S3 measured only pi inside the sandbox it was 0.2 to 0.4 seconds. With a load over 30 it has taken up to 1.7 seconds.

## 3. What came to light while assembling

- **For the session token the `apiKey` of `agent/models.json` is enough.** Even without a key in an environment variable, pi 1.10.0 sends that value as `x-api-key`.
- **git did not run at all inside a session.** It ends with "Operation not permitted" while reading `/etc/gitconfig`. git moves on only for "does not exist". Fixed by adding `GIT_CONFIG_NOSYSTEM=1` and `GIT_ATTR_NOSYSTEM=1`. The name and mail are not put in, so to commit the agent gives them itself.
- **If `.git` was a symlink, another repository was opened.** `.git` is where the code inside writes, and back then the sandbox opened writing on the repository that came out of it. Now only reading the objects is opened. Links are no longer followed, and the opened file is checked to be a regular file. This also blocks a named pipe holding up the start.
- **There were cases where a command remained even though pi confirmed the abort.** macOS sends a signal to the members of a process group one at a time. pi sends `SIGSTOP` and `SIGKILL` in succession, but a child that was being forked then misses both. With `ps` we saw the shell dead and only the child `sleep` left with parent 1. Before the fix, `cp08_abort_leaves_the_command_running` failed this way 3 times out of 510, and 4 times out of 200 when the fork time was scattered around the kill. After the fix none remained even once in 450 and in 500 runs.
- **The start had no end.** The probe asks a system service, and if the answer did not come the start waited forever. Now the probe dies after 10 seconds and the reason is left (`cp05_probe_that_hangs_holds_the_start`). The rest that reads the disk refuses with `Refusal::TooSlow` after 30 seconds. A disk that does not answer cannot be made, so these 30 seconds were not tested. While the key is being asked for there is no deadline, because a person may have to answer.
- **The inside could speak as if it were PieCrust.** What PieCrust says and the errors pi reported were the same item (`Item::Problem`), and pi's stderr was appended after PieCrust's sentence. Now PieCrust's words are only `Item::Announcement`, and stderr comes separately as `Item::HarnessStderr` (`cp09_code_inside_speaks_as_piecrust`). The UI must draw this item in a shape no other item can imitate. The stream `one_turn` uses has no way to do that, so PieCrust's words are not put there, and the product binary writes them to its own stderr after it ends.
- **A finished session left its directory.** Just a `chmod 500` by code inside made the deletion fail silently, and nobody deleted what was left by a session ended with `kill -9` or Ctrl-C. Now the session process holds its directory's lock (`flock`) to the end, and the next start deletes only those whose lock is free. The file that is locked is beside the directory. When the directory itself was locked, a remaining descendant could hold that lock and keep it from being deleted. The deletion is done by the system's `rm`, `chflags` and `chmod` inside a sandbox that can write only that directory. Even if a remaining descendant slips a link in meanwhile, no outside file changes. The next start spends at most 5 seconds in total on this.
- **The next session could get the port of a finished session.** A remaining descendant reaches only the ports it knows, so if such a port is used again it reaches another session's proxy. Now the port is written into `~/.piecrust/ports` before pi is started, and erased only when nothing remains. macOS hands out 49152 to 65535 in order, so it was rare to begin with.
- **Output from inside held up the whole session process.** When 15 MB records kept coming, a conversion taking about 50 ms each ran without rest, and other work on the same thread as the proxy was delayed by several seconds. Now the loop runs on its own thread, and a large record is applied to a copy of the session and then swapped in. The queue where read data waits has one slot, so the limit of one record (16 MiB) is the limit of the queue. Most of the memory was not alive but empty chunks macOS had not taken back. Reusing the line buffer removed it. So as much as the longest line so far (up to 16 MiB) is held until the session ends. A record holding 600,000 empty pieces became several hundred MB when unpacked, so a limit was put on the number of pieces.

  | Without end for 6 seconds (opt-level 3) | Largest delay of other work | Largest wait to read the session | Largest footprint |
  |---|---|---|---|
  | Records of 15 texts of 1 MB, before the fix | 8.2 seconds | (delayed together with other work) | 1,622 MB |
  | The same, after the fix | 1.3~5.1 ms (three times) | 0.2 ms | 213~264 MB |
  | Records of 600,000 empty pieces, before the fix | 37 ms | (delayed together with other work) | 3,119 MB |
  | The same, after the fix | 1.3~5.5 ms | under 0.1 ms | 21 MB (the record is skipped) |

- **If node is in `~/.local/bin` or `~/bin`, the start is refused.** The sandbox gets `bin`, `lib`, `include` and `share` of the node installation directory open for reading, and in that place these are other people's things in `~/.local` or the home (`cp04_node_in_a_shared_directory_opens_the_home_to_the_sandbox`).

## 4. What was not checked or remains

| What | Now |
|---|---|
| Reading the key from the Keychain, the product binary | Only compiled. The owner's key is needed. The order in which the key is asked for was checked with a fake function. A start refused because of the policy, the workspace or a program's location does not ask for the key (`cp06_key_is_read_for_a_session_that_is_refused`) |
| A real model | Run in S5, by an example and not by the product binary: [s5-prompt-cache.md](s5-prompt-cache.md) |
| Linux, Windows | There are no tests of an assembled session. Compiling on this machine with `cfg` changed, `one_turn` and the product binary printed the reason and exited with 1. This is not a run on those OSes |
| A very large commit left by a dead session | The next start brings it out only for up to 25 seconds. On this machine 1 GB took 15 seconds. Beyond that the directory stays and you are told at every start. Commits of finished turns are already out |
| The session process is stopped by a signal during the start | Commits just brought out of a dead session are in the repository but do not show on screen |
| Dying within a few ms right after moving the user's branch | PieCrust forgets that it moved it that far. If the user throws that commit away before the next start, it comes back |
| Other routes to closed files | The agent removing `.env` from `.gitignore` is an ordinary edit, so it is not blocked. If the user then runs `git add .`, `.env` is committed. An already committed `.env` can be read as an object. If the folder holding `.env` is moved elsewhere only while commits come out, a commit that puts a file in its place also goes onto the branch. A `git checkout .` after the folder is back deletes it, `.env` and all. The content does not leak |
| git older than 2.54 | This machine has only 2.54.0, so it could not be tried. That 2.34 is needed was read in git's source and release notes |
| git's time limit, the size limit of the check bundle | Exceeding them was not tested separately. That git and its children all end when the answer is too long is tested (`cp04_git_that_is_stopped_leaves_its_helpers_at_work`) |
| Descendants that remain detached | They are not looked for. While confined they still reach the loopback ports of the policy. The "find them at the next start" of ADR 0006 does not exist yet |
| The list in `~/.piecrust/ports` | It grows by one each time there is a `kill -9` or a remaining descendant. A restart does not shrink it. There are 16,384 ports that can be handed out, so it is left as it is for now |
| INT, TERM, HUP during the start | The start is given up and it exits with 1. This path was not tested. A directory being made then is deleted by the next start even if it remains |
| `piecrust-session` started with `nohup` | It accepts HUP again, so closing the terminal ends it |
| pi's records of a finished session | Deleted together with the session directory. Resume (M2a) needs a place to move them to |
| When the proxy's listener dies | Once the proxy has a way to report it, it goes into `Loop::until_over` as one reason. Only the place was left |
| Timeout of the `bash` tool | pi kills the same way, so it has the same gap. Unless the user aborts, an escaped child lives to the end of the session like a background program |
| A server started earlier by the aborted run | Ends together with it. What remains is only what existed before that run started |
| The deadline when output does not stop | Can be later than 5 seconds. Without the explicit clock check it was 24.7 seconds once, but the test looks only at ending, not at lateness |
| `etc/npmrc` inside the node installation directory | Now not read (`cp04_secret_beside_node_is_read`). A user who put registry settings there loses them in npm inside |

## 5. For the owner to decide

- **The access list of the Keychain item.** It is known that an item made with `security add-generic-password` trusts the program that made it, `/usr/bin/security`. Then another program of the same user can also read it with that command without being asked. So `-T ""` was added to the command we give and `-U` was removed. An item made earlier carries its own list, so the instructions say to delete it first. **None of this paragraph was tested.** This project does not touch the real Keychain for now. It must be checked whether macOS asks when an item made with `-T ""` is read, and whether the permission stays on a rebuilt binary. The Keychain cannot be reached from inside the sandbox.
- **Where the policy file lives.** It is `~/Library/Application Support/PieCrust/workspaces/<workspace path>/policy.toml`. There is one per workspace and no shared policy.
- **5 seconds.** This is the deadline before a pi that does not confirm an abort is ended. pi's abort measured in S3 was 2 ms.
- **`security-framework` 3.7.0.** A new dependency that reads the Keychain. It came out on 2026-02-20, and it and the crates that come with it are all MIT or Apache-2.0.
