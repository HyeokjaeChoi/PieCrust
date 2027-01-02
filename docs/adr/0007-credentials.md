# LLM keys and the git token are read from the OS credential store by the session process only

The LLM key and git token are kept in the macOS Keychain, Windows Credential Manager or Linux Secret Service, and only the session process reads them. The LLM key is read when the session starts, the git token at the first fetch or push. The sandbox cannot reach these stores, and on macOS we confirmed that it is actually blocked ([record](../evidence/m0-s3-pi-macos-sandbox.md)). The harness gets only a token made anew for each session, and the real credential is attached by the proxy only to the request sent outside.

## Considered Options

- **Environment variables**: another process of the same user can read them. On macOS they were blocked only with two sandbox rules together.
- **A settings file**: stays in plain text and travels with backups and sync. Used only on Linux where the Secret Service does not answer.
- **`gh auth token`**: convenient, but usually a broad right that can change every repository and workflow. Not used by default.

## Consequences

- The user has to make a separate fine-grained token narrowed to repositories and without the Workflows permission. GitHub refuses such a push and leaves the branch where it was. This was seen on 2027-01-02 with the token of an Actions run, which can never have that permission, and not with a personal token ([record](../evidence/m0-s4-approvals-push-llm.md)).
- On Linux, `secret-tool` is asked first and waited for up to 30 seconds. "Not there" is an answer too. The file is read only when `secret-tool` is absent, gives an error or does not finish in time. This keeps a deleted key from coming back to life out of an old file.
- That file is in `~/.local/share/piecrust/` under the name of the credential. The LLM key is `anthropic-api-key`, the git token `github-token`. It is PieCrust's directory, the same as the policy file's, so it is not opened to the sandbox, and starting is refused if the workspace or policy opens that place. PieCrust does not create this file. The user creates it, and the guidance message says the key stays in plain text.
- The file must belong to the user with mode 0600, and the directory too must belong to the user with 0700. If either is a symlink or fails the conditions, starting is refused. The judgment is made on the opened file, so it cannot change after the check.
- On Linux the git token also follows the same order through the same function. If it is not there, the answer says so and the session continues. If it exists but cannot be used, or `secret-tool` does not finish in time, the first fetch or push fails giving that reason. Treating a locked store and an empty store as the same would leave the user not knowing what to fix. `secret-tool lookup` ends silently both when there is no item and when the user has not unlocked. So one more question is asked with `secret-tool search`, which does not unlock. Confirmed on 2026-12-24 with GNOME Keyring on Ubuntu 26.04: when empty and when locked, `lookup` ends alike with code 1 and empty output, and `search` shows the name of the locked item.
- MCP server tokens are in the same place. They are tied to the server's address, not its name ([ADR 0011](0011-mcp-servers.md)).
- Tokens obtained by signing in (OAuth) are also written by the session process ([ADR 0014](0014-mcp-sign-in.md)).

## Tests

- The LLM key is not in the sandbox, and the harness gets only a session token: `cp06_llm_key_is_found_inside_the_sandbox`
- The real credential is attached only to the checked request: `cp06_key_is_used_on_another_target`, `cp06_llm_request_that_reaches_another_host_leaves_a_session`
- The git token is read when a git request comes, and does not stay on screen or in files: `cp06_git_token_is_read_too_early_or_again`, `cp06_git_token_is_in_a_question_or_a_file_or_reaches_git`
- On Linux the file is read only when `secret-tool` does not answer, and the file must be readable by the user only: `cp06_key_file_counts_although_the_secret_service_answers`, `cp06_key_file_that_others_can_get_at_is_used`, `cp06_secret_that_nobody_could_read_counts_as_none`
- No test: actually reading from the macOS Keychain. The tests do not use the Keychain.
- MCP tokens are tied to the server's address and are not in the sandbox: `cp06_mcp_token_of_one_address_is_used_for_another`, `cp06_mcp_token_goes_to_another_address`, `cp06_mcp_token_is_seen_inside`
- No test: OAuth tokens. There is no implementation yet.
- No test: that the user makes a fine-grained token. It is a procedure for people.
