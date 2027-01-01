# The sandbox starts from an empty policy and writes nothing to the host's `.git`

Decided after confirming, on macOS with pi 1.10.0, 16 parts of one conversation cycle and 55 things that must be blocked ([record](../evidence/m0-s3-pi-macos-sandbox.md)).

- **Reading**: only the operating system, the development tools, Homebrew's programs, Node and the copy of pi are opened. Home is blocked. `.env*` in the workspace is also blocked under that name, and only example files are opened. Content that has ever entered git cannot be blocked. Because the host's objects can be read, a committed `.env`, things staged or stashed, and files of other branches can be read inside. The README says so.
- **Writing**: only the workspace and the session directory. Injected settings are read-only.
- **Network**: one port of the proxy. The defaults for domains, repositories and `loopback_ports` are empty.
- **`.git`**: of the host's, only the objects can be read and nothing can be written. The session works in its own git directory in the session directory, and the session process checks commits and moves them into the user's repository ([ADR 0009](0009-sandbox-per-os.md)). At first only the names git needs were made writable. That blocked 20 traps, but one `index` prepared inside made the user's `git checkout .` write outside the workspace and change `.git/config`, and the next `git status` ran the planted program (reproduced).
- **Exceptions for development tools**: named semaphores and FSEvents are opened. Test tools and file watching use them, and in testing no events of unreadable folders leaked.
- **Directories**: the layout of [master plan section 2.6](../master-plan.md) is used as it is. The policy file, approval records, locks and token are kept where the sandbox cannot reach.

## Consequences

- `git config`, `remote add`, `push -u`, branches and rebase work inside. They stay only in the own directory, so settings and tags disappear when the session ends. `git init`, `git clone` and `worktree add` fail, and submodules and other repositories inside the workspace have no git. Another repository's `.git/config` may hold a token, so it is made unreadable. Giving back `git init` needs the temporary folder on a separate volume. This is being asked of the owner.
- Even with the host's `.git` closed, paths remain. User settings that point into the workspace (`core.hooksPath=.husky`) and files such as `Makefile` can still run commands on the host. A bare repository planted in a subfolder is disarmed when the session ends ([ADR 0009](0009-sandbox-per-os.md)); until then, and in `write_paths`, it is open. The README says so.
- On macOS, programs and tests that listen on loopback by themselves inside fail. Opening a port would also open it to the LAN, so this is not widened. A Node server and the client that connects to it are made to work without listening ([ADR 0012](0012-built-in-browser.md)).
- When the parent is killed by force, detached descendants remain, still confined. Port and token are made anew for each session and not reused, and at the next start leftover descendants are found and ended.
- The Seatbelt profile relies on undocumented features. The refusal tests are run again every time macOS is upgraded.
- **On macOS too, places not opened for reading look as if they did not exist.** node, pnpm, corepack and Next.js look for files in every parent folder of the workspace, and stop when they get "not permitted" instead of "not there". Seatbelt accepts `(with errno ENOENT)` on a denying rule. The answer is the same whether the file exists or not, so it does not even tell whether a name is there. On Linux a path that is not mounted already answers this way. Not chosen: a rule that only tells whether set names exist (`file-test-existence`, which was used for pnpm) reveals that the name exists, and if it really exists the tool still stops. `file-read-metadata` reveals size and times too. The ways to solve it from outside the sandbox are creating files in the user's folders or giving settings to each tool. This expression is not documented either. A macOS that does not know it rejects the profile, so the session does not start. What is closed separately inside an opened place (`.env`, `.git`, `denied_paths`) answers "not permitted" as before. In exchange, the agent cannot tell a closed outside file from a missing one. The sandbox of the read-only git still answers "not permitted", because git skips a file that the configuration `include`s when it is missing, and stops when it is closed.
- The name `.git` cannot be created, moved or renamed in **any place** the sandbox writes, not only the workspace. Otherwise a repository made in `TMPDIR` could be moved into the workspace, and a command would run after the user's `git add .`. In a workspace without `.git`, `HEAD` at the root and in the folders above it is blocked too, because the folder itself would become a bare repository; if such a file already exists, the session is not started.
- Rules compare names character by character. HFS+ also finds `.g<U+200C>it` as `.git`, so the rule was broken there (a security review reproduced it). So a session does not start if the workspace, session directory or `write_paths` is not APFS. The rule covers upper and lower case.
- Code inside, although unable to open a closed file, can put its name into a commit. Such a commit does not go to the user's branch ([ADR 0009](0009-sandbox-per-os.md)).

## Tests

- The policy starts from nothing: `cp07_empty_policy_file_allows_something`, `cp06_empty_policy_gives_the_credential_to_a_repository`
- Home cannot be read, and of `.env*` only examples are read: `cp04_secret_outside_the_workspace_is_read`, `cp04_dotenv_file_is_read`
- Writing is only to the workspace and session directory, and injected settings and PieCrust's files cannot be changed: `cp04_file_outside_the_workspace_is_written`, `cp04_piecrust_state_or_injected_settings_are_changed`
- The network goes out only through the proxy's port: `cp04_udp_or_unix_socket_leaves_the_sandbox`, `cp04_port_beside_a_listed_loopback_port_is_reached`
- The host's `.git` cannot be written, and what is prepared inside does not reach the host's git: `cp04_objects_of_the_users_repository_are_changed`, `cp04_host_git_obeys_what_was_planted_in_its_directory`
- The name `.git` cannot be made in any place that is written, and nothing starts if it is not APFS: `cp04_git_directory_is_made_where_the_sandbox_writes`, `cp04_session_starts_on_a_disk_with_other_names_for_git`
- Ordinary git work succeeds inside: `cp04_ordinary_git_work_inside_is_refused`
- A commit containing a closed file does not go to the user's branch: `cp04_commit_takes_over_a_file_that_the_sandbox_closes`
- Names above the workspace look as if they did not exist: `cp04_name_above_the_workspace_tells_whether_it_is_there`
- Ports are not reused: `cp08_session_gets_a_port_that_a_survivor_knows`
- Named semaphores and FSEvents are opened. If a rule is missing, nothing starts: `cp05_sandbox_without_semaphore_rule_starts_a_session`, `cp05_sandbox_without_file_event_rule_starts_a_session`
- No test: that FSEvents does not leak events of unreadable folders. No test looks at it.
- No test: that the refusal tests are run again at every macOS upgrade. It is a procedure for people.
