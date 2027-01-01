# The two screens running with a real session in M2b and M5

Run on 2026-12-23 on one macOS (arm64) machine. pi 1.10.0. Linux and WSL2 are in section 5. The session process, Seatbelt sandbox and pi are real; the home, key and model server are fake. **No real key, real Keychain or real API was used.** So nobody has yet run the path where the product `piecrust-session` reads the key and receives the first answer.

The TUI was the product binary `piecrust` started on a real terminal (PTY). The binary starts the `piecrust-session` next to it, so a test session program that knows the fake outside was put in that place. The product has no switch for tests. The GUI ran the same code as `piecrust-gui` without a display. No session was opened in a real window.

## 1. What runs from start to end

| What | TUI (`apps/tui/tests/real.rs`) | GUI (`apps/gui/src/tests/real.rs`) |
|---|---|---|
| Start, a turn that uses tools, abort, reopen and continue, end the session | `cp12_user_cannot_work_with_the_agent_in_the_terminal` | `cp12_gui_user_cannot_work_with_the_agent_in_the_window` |
| The work goes to the end even if the screen disappears while it runs | `cp12_killed_ui_takes_the_run_with_it_or_cannot_be_reopened` (`kill -9`) | `cp12_gui_closed_window_takes_the_run_with_it` (the window closed) |
| Reconnect after the session process dies | `cp12_crash_of_the_session_process_loses_the_conversation` | `cp12_gui_crash_of_the_session_process_loses_the_conversation` |
| Ask about a session of a different build and restart | `cp11_new_build_cannot_open_the_session_of_the_old_one` | Only with a fake connection: `cp11_gui_session_of_another_build_is_restarted_without_a_yes` |
| The reason it could not start | `cp12_reason_why_no_session_starts_is_not_said` | Only with a fake connection: `cp12_gui_reason_of_a_failure_is_cut_or_hides_the_conversation` |
| A new file appears in the changes | Same test as the first row | Same test as the first row |
| Approving and denying a push and a host command, stopping a running host command | `cp13_push_or_host_command_does_not_wait_for_the_answer_in_the_terminal` | `cp13_gui_push_or_host_command_does_not_wait_for_the_answer` |
| Two screens watch one session together, and when one ends it the other knows | `cp12_two_uis_of_one_session_differ_or_one_cannot_end_it` | Same test |

Nine safety devices of the GUI and `client` were removed by hand one at a time and the corresponding tests were seen to fail: sending an abort while idle; sending an abort twice; putting the keyboard on the dangerous answer; returned text overwriting text being written; not waking the window for news; not marking the open session; putting PieCrust's mark on the agent's words; leaving the previous diff; continuing to ask a finished session.

## 2. Decisions

- **Both screens use the types of `piecrust-client` as they are.** One `Desk` of `client` knows what may be sent and when. Recorded sessions and the fake connection exist only once, in `testkit`.
- **Esc while idle sends nothing.** Because an abort also ends servers that earlier work left running. The screen says there is no work to stop and points to ending the session.
- **It asks before ending a session or restarting a different build.** The answer selected at first is the one that changes nothing.
- **PieCrust's own words have a mark in a place the agent's text cannot reach.** The first column in the TUI, the left margin in the GUI. pi's stderr is labelled `샌드박스 안 pi의 오류 출력` ("error output of pi inside the sandbox").
- **The changes are the difference between the commit at the time the session was opened and the folder now.** If the session is reopened, the commit of that time is the base. Uncommitted things and new files show too. The session process answers only the screen that asked. The screen asks when it opens, and each time work ends while it is open. The GUI asks each time work ends even when closed, because it writes the number of changed files on the icon.
- **Only git inside its own sandbox reads the folder's files.** That git can write nothing and has no network. PieCrust makes the git directory anew every time it looks, so there are no filters, textconv or external diff of the user or the agent, and the attributes used are those of the commit being compared. The outside git puts only the names of new files into the index.
- **`.env`, files the policy closed, files git ignores and changes inside a submodule do not show, and the screen says so.** The content of a `.env` in an old commit does not show either. `.env.example`, `.env.sample` and `.env.template` show, because the sandbox leaves them open. The agent can edit `.gitignore` to hide a new file, but that edit is visible. A new `.gitignore` that ignores even itself does not show, as in the user's `git status`.
- **Beyond 1 MiB or 10 seconds it is cut and the screen says why.** Meanwhile, bringing out commits waits.
- **The rules of approval are in one place, `Asking` of `piecrust-client`.** An approval counts only after 1 second (2 seconds for a host command) has passed since the question actually appeared on screen and it has been visible to the end. An approval key before that is discarded. A denial counts as soon as it appears. If the question changes, is lowered and reopened, or you leave the GUI window and return, the count starts again from the beginning. The GUI counts from when the display reports that it has presented a frame.
- **While another session is being opened it is as if there were no question.** A key or press then was meant for the new session. If it cannot be opened and you stay in the original session, the question appears again and the time counts from the beginning.
- **While you are writing, the question does not cover the screen and is announced in one line only.** This is so that the Enter meant to send a prompt does not land on "Deny" in the GUI. It is opened with Tab in the TUI and with a button in the GUI. The answers are Ctrl+Y, Ctrl+N and Ctrl+X, and the GUI has no approval shortcuts.
- **An abort names the number of the work to stop.** The number is counted by `Session::run()` of `core`. The session and the screen must get the same number from the same events, so there is no other place. An abort sent at the very moment work ends does nothing in an idle session (`cp08_abort_that_comes_after_its_run_ends_a_server`).
- **Delivery of `Command` waits up to 1 second on close.** A prompt and an abort sent right before closing the window do not disappear.

## 3. Measurements

release build, a 500 turn conversation (`replay long`). Numeric budgets are set at release, as planned. The values here are from one machine.

| | TUI, 80x24 | GUI, 1120x760 (2x density, without a display) |
|---|---|---|
| From process start to the first screen with the conversation | 15 ms | Not measured. 37 ms to the first pixel, of which the first frame is 22 ms |
| Memory (footprint) | 7.2 MB; short conversation 1.7 MB | 108 MB; short conversation 104 MB |
| A still screen | 0 bytes over 10 seconds | draws no frames (`budget_gui_idle_window_draws_frames`) |
| Binary | 1.8 MB | 45 MB |

The GUI's memory includes a 13.6 MB buffer that reads the screen out as PNG. Terminals of 80x24 and smaller are covered by `cp12_state_of_the_connection_breaks_a_small_screen`, and the smallest window (480x520) by the tests in `apps/gui/src/tests/connection.rs`.

## 4. What was not checked or remains

| What | Now |
|---|---|
| A real model, the dialog the Keychain asks with | The owner tries it |
| Korean input in a real window, closing the window, starting from Finder | The owner tries it. From Finder `PATH` may lack node, and then the window says so |
| The reason of an approval | The reason for a refusal that goes to pi is in English. The screen writes it in its own words |
| Choosing a model, deleting a session | None |

## 5. Linux and WSL2

Run on 2026-12-24 on GitHub's runners: one Ubuntu 26.04, and one Ubuntu 26.04 inside WSL2 of Windows Server 2025. **The 11 tests in the table of section 1 pass unchanged in both places.** On Ubuntu they were the same over five repetitions. The home, key and model server are fake here too. Native Windows has no session, and the screen points to WSL2.

| What | On Linux |
|---|---|
| The git that reads the folder's files | Runs inside `bwrap`. The workspace is read-only. It covers `.env`, files the policy closed, sockets, the user's `.git` and the `.git` of other repositories inside the workspace |
| What the test checks | Removing any one of the five protections (read-only, secrets, policy, `.git`, other repositories) makes `cp04_git_that_compares_the_workspace_reads_a_closed_file_or_writes` fail |
| git | With a git older than 2.41 the changes cannot be seen and the screen says so. `--attr-source`, which makes the workspace's `.gitattributes` be ignored, appeared there. The 2.34 of Ubuntu 22.04 is such a case. Bringing out commits works on 2.34 too |
| Author of a commit | The `user.name` and `user.email` the user's git reports in this folder. Both operating systems are the same. Without them, `PieCrust <piecrust@localhost>`. If nothing is given, the first commit of this test fails on Linux with "Please tell me who you are", and the git of macOS makes one up from the account and computer names |
| What the window needs | Ubuntu on WSL2 already has everything. A real window opened on the Wayland of WSLg. Opening on X11 also needs `libxkbcommon-x11-0` |

Not checked: Windows and desktop Linux used by a person, Korean input, clipboard, screens with other scale factors, screen redraw speed, the dialog Secret Service asks with.
