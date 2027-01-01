# Each session has its own session process, and both UIs attach to it

The UI and the harness (pi) are separate processes from the start. What this decides is where the boundary manager lives. At first it was to be a crate inside the UI binary ([#7](https://github.com/HyeokjaeChoi/PieCrust/issues/7)); we change that to a separate process, one per session. The session process holds the boundary manager, the proxy, the approval records and the session state, and starts the harness inside the sandbox. The TUI and the GUI attach to it over a Unix socket or named pipe that only the user can access. There is no daemon shared by several sessions.

There are three reasons. The API keys and git credentials are not in the process that draws the screen. The session carries on when the GUI dies. Both UIs can attach to one session.

## Consequences

- We have to build a versioned UI protocol, authentication of connections, and the start and end of the session process ourselves, and test them on three operating systems.
- The UI still runs outside the sandbox with the user's rights. A compromised UI reaches the user's files and can also press approvals in the user's place. This separation does not prevent that.
- Code inside the sandbox runs as the same user, so the user ID alone does not tell it apart from a UI. The sandbox blocks the socket, and a token is also checked on connection.

## Tests

- There is one session process per session: `cp11_two_uis_start_two_processes_for_one_session`
- The session carries on when a UI dies or leaves: `cp08_killed_ui_takes_its_turn_along`, `cp08_session_outlives_its_last_ui`
- The TUI and the GUI attach to one session: `cp12_two_uis_of_one_session_differ_or_one_cannot_end_it`
- Only the user can open the socket, the token is checked, and it cannot be reached from inside the sandbox: `cp06_session_files_are_open_to_other_users`, `cp11_connection_without_the_token_is_answered`, `cp04_command_reaches_the_ui_socket_or_its_token`
- The UI protocol has a version: `cp11_message_changes_without_a_new_version`
- No test: that the API keys and git credentials are not in the UI process. No test looks at the memory of the UI process.
- No test: that there is no daemon. No test guards something that is absent.
- No test: named pipes and the three operating systems. There are no sessions on native Windows (ADR 0009).
