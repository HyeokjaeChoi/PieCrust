# What attaching and detaching a screen does in M2a

Run on 2026-12-23 on one macOS (arm64) machine. pi 1.10.0, node 24.22.1. The test client is the product's `piecrust-client`, and the session process is the test binary starting itself again. The lock, socket, token, Seatbelt sandbox and pi are real; only the model server is a fake on this machine. **No real key, real Keychain or real API was used.** With the product binary `piecrust-session`, only the paths that need no key were run: `--list`, a session that does not exist, a wrong ID.

## 1. Exit conditions (master plan section 8.4)

The tests are in `crates/session/tests/assembly/macos` and `crates/protocol/tests`.

| Exit condition | Result | Test |
|---|---|---|
| `kill -9` of the client while it is streaming | Even when the client that started the session is killed with its whole process group, the turn runs to the end. A client that reattached while it ran and one that attached after it ended are the same as a client that stayed attached | `cp08_killed_ui_takes_its_turn_along` |
| The same when cut at any moment | Arbitrary event sequences and arbitrary positions (property), and a test where two come and go on a real turn with thousands of events flowing | `cp11_ui_that_attaches_late_holds_another_state`, `cp11_ui_that_attaches_during_a_turn_shows_another_state` |
| After the last client leaves | An idle session ends by itself at once, a running one after the turn ends. There are 0 processes, including ones sent to the background inside, and no session directory, socket or token | `cp08_session_outlives_its_last_ui` |
| A probe inside | It cannot attach through the real path of the socket, a symlink or a hard link. It cannot read the token through the same three routes and cannot delete it either. Outside, the same script does all of these (pair) | `cp04_command_reaches_the_ui_socket_or_its_token` |
| A configuration without the socket rule | It does attach, but gets no answer because it has no token. The same connection gets an answer when it gives the token (pair) | `cp04_sandbox_without_the_socket_rule_gets_in_without_the_token` |
| Two open the same session at the same time | There is one session directory, and what one says is seen by the other | `cp11_two_uis_start_two_processes_for_one_session` |
| Arriving while it is ending | It attaches to a new session process and the conversation continues | `cp11_ui_that_comes_while_the_session_ends_finds_none` |
| `kill -9` of the session process | The leftover socket, token and directory do not block the next start and are cleared away. An attached UI is told the reason | `cp11_files_of_a_killed_process_block_the_next_one` |
| Starting another session before reopening a dead one | The dead session's directory disappears and pi's record remains. When reopened, pi knows the earlier conversation | `cp11_start_of_another_session_loses_the_record_of_a_killed_one` |
| INT, TERM, HUP to a running session process | An attached UI sees the end, and no process inside, directory, socket or token remains. The conversation continues. The commits come out, and the attached UI or the next UI sees that message | `cp08_stopped_session_process_leaves_something_behind`, `cp04_signal_or_a_ui_that_left_loses_commits_or_the_word_about_them` |
| A long home path | It shows the reason and exits | `cp11_start_that_fails_gives_no_reason` |
| A different protocol number, a different build | It notices, ends it, and continues the same conversation in a new process | `cp11_process_of_another_build_is_not_noticed` |
| A client that does not read | It is cut off. Other clients and the session do not stop. When it reads again it receives the whole thing anew and reaches the same state | `cp11_ui_that_does_not_read_holds_the_session`, `cp11_ui_that_was_cut_goes_on_with_an_old_state` |
| A stopped client (^Z) | It is cut off between 1 and 2 minutes and is not counted as a watching screen. Even with eight stopped, a new client attaches after that. When it runs again it attaches by itself, and if the session has ended meanwhile it says so | `cp08_stopped_ui_keeps_its_turn_running_or_starts_the_session_again`, `cp11_silent_uis_keep_the_user_out`, `cp11_session_is_started_again_unasked` |

In addition: attaching takes less than 1 second even while pi pours out output without rest (`cp11_flood_from_pi_keeps_a_ui_out`). A connection that comes without the token hears no answer at all, and cannot silently occupy a slot either (`cp11_connection_without_the_token_is_answered`). Sending prompts without end does not end the session, and the overflow is given back (`cp11_prompts_without_end_stop_the_session`). Even if the session process is stopped or dies, all sent prompts come back (`cp11_prompts_that_come_back_hold_the_link`). Aborting and opening another session right away still delivers the abort (`cp08_abort_is_lost_when_the_ui_opens_another_session`).

Twenty-two safety devices were removed by hand one at a time and the corresponding tests were seen to fail: not comparing the token; accepting words attached after the greeting; no time limit on the greeting; not deleting a leftover socket; not deleting the token at the end; the socket and the session loop on one thread; an event number off by one; skipping over a missing number; not cutting a slow UI; not waiting for a cut UI; no limit on time without a UI; ending a running turn too when the UI leaves; treating a different build as the same build; not clearing away a dead process's directory; filling the queue with prompts; not handing over pi's record; not keeping the screen; allowing PieCrust's directory to be opened; not looking at the length of the socket path; trusting a leftover file without a lock; not writing the remaining words before switching session; piling up without end what is to be given to a session process that does not read. Because the changed code really runs, this was done only in `session` and `client`. The new code of `boundary` has only pair tests. After merging with the M1b cleanup, two more were removed: not writing down where the record goes, and not receiving signals. In both the corresponding test failed.

## 2. Decisions

- **Running without a screen lasts at most 2 hours.** Beyond that it is aborted and the reason is left in the conversation (`cp08_turn_without_any_ui_never_ends`). The longest thing that must survive is a turn of about an hour with one 30 minute wait for approval in it. 30 minutes is the longest time a request was held in S4. Without a limit, a model going in circles spends money all night. The clock also stops while the computer sleeps.
- **An idle session ends without waiting.** The conversation is on disk and continues when reopened, so a process left up gives nothing. There are two exceptions. A session just started, and a session that has cut a slow UI even once, wait up to 30 seconds, because it cannot tell whether a UI that comes back is the one that was cut.
- **A stopped UI is not a screen (protocol 4, 2026-12-24).** Before, a UI stopped with ^Z also kept its connection, so the 2 hour limit did not apply and an idle session did not end. Now the session process asks each UI once a minute (`Ping`) and disconnects it if there is no answer within 1 minute. The time to write the whole first screen is also within this limit. The answer is given not by the user but by a thread of the client. A UI of a different build does not know this message, so a connection that has not said to end the session is closed after 1 minute. If it is still alive, it attaches again without telling the UI.
- **A finished session does not come back by itself.** A cut UI attaches by itself only while the session process is still running. An idle session that had only a stopped UI ends, and another UI may have ended it. Then the UI is in the same state as one that saw the end, and starts a new process only when the user starts it again. This is so that no unasked Keychain dialog appears. A session that died by `kill -9` or a bug says, as before, that the process ended. The token tells the two apart. Only a process that ended in order deletes its token. A session of a different build says the process ended in either case.
- **Prompts queued after the last UI left also run.** The plan says "no new turn is started", but pi's `followUp` is part of the running run and the user has already sent it. If dropped, it vanishes without a word. It runs only within the 2 hours.
- **Two things are used to continue a conversation.** The screen continues from `view.json`, pi from its own record. The record is written by the code inside, so nobody outside reads its content. It is taken out of the session directory only when it is a regular file, has one name, has no link anywhere and does not exceed 256 MiB, and it goes back only into the next sandbox (`cp04_link_in_place_of_the_record_takes_a_file_out_of_the_home`, `cp11_continued_session_has_forgotten_the_conversation`).
- **Where the record goes is written down in the session directory.** Now every start clears away dead sessions' directories, so the process doing it may not know that session. So right before starting pi the place is written into `ro`, which the inside cannot write, and the one function that clears away reads it and takes the record out first. If the record already there is newer than the time written, it is not touched, so even if a directory is not deleted and stays, an old record does not overwrite a new one. A session being reopened waits up to 30 seconds if another process is clearing it away. **The same function also brings out commits.** If one of the two fails the other still comes out, and the directory is deleted only when both are out. If the record cannot be kept, that session does not start and says why. Continuing with the end missing would give one conversation two ends (`cp04_killed_session_process_takes_the_commits_or_the_record_along`, `cp04_commits_that_stay_lose_the_record_or_bring_an_old_one_back`).
- **A session that would open PieCrust's directory does not start.** If the path of the workspace, `.git`, a program or the policy overlaps `~/.piecrust` or `~/Library/Application Support/PieCrust`, it is refused. `policy` judges the former and the policy's directory by name, and `boundary` judges the whole of what follows, including the record, by comparing files (`cp04_workspace_or_policy_opens_the_directories_of_piecrust`).
- **The location of the policy file changed.** The whole workspace path is one name: `workspaces/%2FUsers%2Fme%2Fwork/policy.toml`. Before, the place of an inner workspace was inside the place of an outer workspace (`cp07_policy_of_one_workspace_lies_where_another_looks`). A name is at most 255 bytes, so for a longer path the session does not start and says why.
- **The build ID is one hash of the executable.** The plan's commit and modified flag were not included. The same file is the same build, and a different one is a different build even with the same commit.
- **An abort while idle also ends servers left behind.** As M1b decided. An abort repeated after reattaching can do so too. Only pi says it is idle, so this is better than losing an abort.
- **The protocol is still 1.** PieCrust's own words and pi's stderr were added as events, but no build using 1 has ever shipped, so the example messages were fixed. After shipping, the number is raised.
- **The places for diff and approval.** Both go in not as numbered events but as messages sent to one UI. The place is written in the documentation of `piecrust_protocol`, and the messages do not exist yet. `approvals` in the list is 0 until M3.

## 3. What came to light while building

- **If the UI cut for being slow was the only UI, the session ended.** To an idle session it becomes "nobody is there". The UI lost the session while coming back. At first, waiting was given up when any UI came after the cut, but the same thing happened when another UI came and went. It showed on the macOS runner, and now a test makes that sequence.
- **An abort could disappear.** The time output pours out is the time an abort is needed, and also the time a UI gets cut. The client sends an unanswered abort or termination once more after reattaching. An unconfirmed prompt is not sent again but returned to the input field.
- **Sent words could disappear on the way.** This was so for a prompt not yet read when the connection ended, and for an abort right before switching session. Now the prompt comes back and the abort is written first.
- **A refused start was being reported two ways.** All tests passed with the socket way removed, and stderr alone was enough, so it was deleted.

## 4. What was not checked or remains

| What | Now |
|---|---|
| A session opened with the product binary | Not run, because it reads the Keychain |
| A connection from another user ID | The checking code exists and there is no test. Another user account is needed |
| Time limits other than the 30 seconds waiting for the first UI and the 5 seconds of the greeting | Their expiry was not tested |
| A signal during the start, the 30 seconds of waiting for the process that clears away | Not tested |
| A stall where each side waits for the other to read | The client writes while reading. We could not make a test that fails with this removed |
| A session that takes over 30 seconds to bring out commits while ending | Meanwhile a UI reopening it sees `응답하지 않습니다` ("not responding"). 1 GB took 15 seconds |
| A GUI started from Finder | node may not be on `PATH`. To be seen when the GUI is attached |
| A session that ended without a prompt | Hidden from the list, but a few hundred bytes stay on disk |
| A way to delete a session | None. The list only grows |
| Choice of model | Still a constant. There is no screen to choose yet |
| Other messages of `boundary` and `session` | Only the policy file errors and the connection messages are in Korean |

## 5. For the owner to decide

- **2 hours.** If you do not agree with the reason above, change the one `piecrust_session::UNATTENDED`.
- **A pi record larger than 256 MiB is not kept.** The conversation on screen remains. The agent knows only up to the record kept before it. The screen is told of this only when nothing at all has been kept.
