# The whole harness runs inside the sandbox

Codex and Claude Code keep the agent process on the host and put a sandbox around each command. PieCrust runs the whole harness process inside one sandbox per session. A PieCrust process outside the sandbox starts the sandbox, enforces the sandbox policy and decides approvals. The reason: the harness (pi) has no single point that every host execution passes through, so extension code, MCP servers, `!command` in settings and package installs get past interception at the level of tools.

## Consequences

- The harness gets no LLM API key and no git credentials. The outside process attaches the keys and performs what runs beyond the boundary.
- The enforcing side trusts nothing inside the sandbox (including the harness itself and PieCrust's own extension). The approval screen shows what will actually be run or allowed outside, not the harness's description of it.
- No third-party extensions are loaded. pi is started with `--no-extensions`, which turns off the extensions pi finds on its own and its built-in ones, and only PieCrust's one extension is loaded. That extension starts MCP servers through pi's MCP; [ADR 0011](0011-mcp-servers.md) sets the rules.
- There is no inner sandbox for commands. A command that the harness runs can read and write the harness's session files.

## Tests

- The whole harness runs inside one sandbox: `cp04_session_uses_the_proxy_files_or_processes_of_another`, `cp04_command_reaches_the_ui_socket_or_its_token`
- The LLM API key and the git credentials are not in the harness; the outside process attaches them: `cp06_llm_key_is_found_inside_the_sandbox`, `cp06_git_token_is_in_a_question_or_a_file_or_reaches_git`
- The inside is not trusted. The approval screen shows what will run outside, and text from inside cannot become PieCrust's own words: `cp14_command_runs_without_a_yes_or_with_more_than_was_shown`, `cp09_code_inside_speaks_as_piecrust`
- MCP servers run inside the sandbox: `cp18_local_server_runs_outside_the_sandbox`
- No test: that no third-party extension is loaded. There is no test that looks at it.
- No test: that there is no inner sandbox for commands. No test guards something that is absent.
