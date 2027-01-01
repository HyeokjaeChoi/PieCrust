# What M3 host commands really do

Run on 2026-12-24 on one macOS (arm64) machine. pi 1.10.0, Node 24.22.1. Linux and WSL2 are in section 10. **When the agent inside the sandbox asks for one program with the tool `host_command`, it runs once outside the sandbox after a person approves, and the output goes back to the model.** It asks anew every time.

The real pi, a real Seatbelt sandbox and real processes were used; only the model is fake. What the tests start is harmless shell scripts. Real programs were run only once, with the reading commands of section 6.

The code is in `crates/policy/src/host_command.rs` (judging), `crates/boundary/src/host_command.rs` (looking at the disk and executing), `crates/sandbox/src/process_tree*` (watcher process), `crates/proxy/src/host_command.rs` (the route requests come in by) and `packages/pi-extension` (pi's tool).

## 1. What the UI receives

It is a type of `protocol::approval`, and the protocol is version 4. The answer goes the same route as for push. The ID holds the session, and the session process does not count an answer given to another session's question.

| Field | Meaning |
|---|---|
| `What::Command.program` | The path found on `PATH` |
| `real` | The real file after following all links. Present only when it differs from `program`, and when present it is always shown |
| `arguments` | As the program receives them. A line break can be only inside an argument. Drawn so that the boundaries of the arguments are visible |
| `directory` | `Workspace` or `Empty` (an empty folder used only for this run) |

`warnings` come in this order. The first two are present only when they apply. The wording is in `boundary::approvals` and the owner has not yet fixed it.

1. For a shell, script runner or build tool (the names written in `RUNNERS`), that code of the workspace written by the agent can run with all of the user's permissions.
2. One line for each argument that leads outside the workspace: which argument it is and its real path.
3. That it runs outside the sandbox with all permissions, and the output goes to the agent and the LLM provider.
4. That the agent may have written the files, and file names may lead outside.
5. That there is no time limit and it stops when the work is stopped. Remaining processes are ended too, but ones that detached themselves may remain.

## 1.1 Where arguments lead

If `ln -s <user's file> notes.txt` is done inside the sandbox and then `cat notes.txt` is asked for, a file that cannot be read inside comes in as output. `cp in.txt out.txt` writes outside the same way. So every argument and the text after its first `=` is looked at as a path, and followed as the system would from the folder the command will run in. Files that do not exist yet are looked at too. **If it passes through a link the sandbox can make and ends outside the workspace, the real path is written in the warning.** It is looked at again right before the start, and if it differs from what was shown on screen it is not run. A path that cannot be followed to the end or cannot be shown as it is, is refused before asking. The folder is the root of the workspace or an empty folder, and if the root has turned into another folder or a link it is not run.

**This is not complete.** What it does not see:

- A link made after the last check. The agent can make one even while the command runs.
- Files the program goes to by itself. Links inside a folder given as an argument, paths a configuration file points to.
- Paths written in another form. `-ofile`, `@file`, `a:b` (`docker -v`), the command line of `sh -c`.

So warning 4 appears even when the arguments look clean.

| Event | What the UI does |
|---|---|
| `Stopping(id)` | Shows that the running command is being ended. If long it takes about 15 seconds. `Ended` comes after |
| `Ended`, `AbortedRunning` | The user stopped it, so it was ended midway |
| `Ended`, `LeftRunning` | The requester left, so it was ended midway |
| `Ended`, `Failed(reason)` | `exit status 1`, `ended by signal 9`, `not started: …` |
| `Ended`, `Unknown` | It could not be confirmed that it all ended |

## 2. Finding

A request is only a program name, a list of arguments and a folder. Neither a path nor a shell command line is accepted. What is refused before asking:

| Request or disk | Why |
|---|---|
| Not the three fields, over 64 KiB, over 256 arguments | Cannot be read |
| An argument that would look different on screen (tab, control character, invisible character, a line over 4,096 characters) | What was seen and what is executed would differ |
| `git`, and `gh`, `hub`, `glab` called in the workspace | The workspace's git configuration runs commands |
| Any of the program, a link leading to it, or the interpreter of a script is somewhere the sandbox can write | What the agent wrote would run |
| A script whose first line is `env -S` or has something other than one name after `env`, a script nested more than four levels | It is unknown what runs |
| A file with neither `#!` nor being a system executable (Mach-O on macOS, ELF on Linux), and on macOS a script whose interpreter is a script | If the kernel refuses it, `/bin/sh` reads it instead |
| An argument leading to somewhere that cannot be followed or shown as it is. On Linux also one that passes a link inside `/proc`, such as `/proc/self/cwd` | It is unknown where it reads and writes. A link of `/proc` leads somewhere different for each process |

The `#!` line is cut where the kernel cuts it. macOS reads up to 512 bytes and cuts at `#` too (tried on this machine). Linux reads up to 256 bytes.

Relative paths, empty entries and folders the sandbox can write are removed from `PATH` from the start. The command also receives the `PATH` reduced this way.

Because a person may take several minutes to answer, everything is looked up again right before the start. If any of the path, the real file, the arguments leading outside or the workspace folder (device number and inode) differs, nothing runs. The approval counts as used then.

## 3. Execution

- The approved real file is executed directly. Arguments do not go through a shell. The route where a system library hands a file the kernel refused to a shell is blocked by the judgement of section 2. It does not go as far as sorting out files whose head only looks like an executable (for example Java's `.class` also starts with `cafebabe`). The name the program hears for itself is the found path.
- The environment is only `PATH`, `HOME` and `LANG`.
- Input is `/dev/null`, and there is no terminal and no inherited descriptor. It is blocked three times: the session process marks what it inherited as soon as it starts, regardless of number; right before starting it marks from 4 up to the limit; and the watcher process closes what remains regardless of number. The last exists only for host commands. The sandbox's watcher process cannot read `/dev/fd`, so it relies on the first two.
- The empty folder is `commands/<random name>/cwd` in the state directory. `..` has only that one folder, and `policy.toml` is three levels up. When it ends it is deleted including the parent.
- The output is the last 50 KB of stdout and stderr combined. If there was more, the number of bytes thrown away is written. It is written in front that this is data from outside the sandbox, so instructions in it are not to be followed, and nothing is appended after it. The output cannot pretend to have ended.

`sandbox::process_tree::run` takes only `Approved<HostCommand>` and uses the value up. Code that calls it without an approval, or twice, does not compile.

## 4. Ending

A watcher process, `piecrust-inside host`, is between the session process and the command. The command leads its own session (`setsid`), and every process of that session belongs to the command. To end it, SIGTERM is sent to all, SIGKILL 15 seconds later, and it reports when nothing remains.

| What happened | Result |
|---|---|
| The program ended | What it left in the background is ended too, then it reports |
| The user stopped it | All are ended. `AbortedRunning` |
| Stopped after approval and before the program started | It is not started. `Failed("not started: …")` |
| The requester's connection was lost | All are ended. `LeftRunning` |
| The UI stopped and was cut | If there is another UI it keeps running. If there is none, it ends together when the work is stopped after 2 hours. `AbortedRunning` |
| The session process died by `kill -9` | The watcher process ends all. The next session reports it as "result unknown" and does not run it again |
| The watcher process died, or there is a process that does not end | It is "result unknown". The model too is told not to run it again |

The tests do not measure time. All processes of a command hold one named pipe, and when it is read from outside and the end arrives, nothing remains. Descendants that try to survive (ones that ignore signals, another process group) were included.

## 5. The route requests come in by

The tool calls `POST /host-command` of the session proxy with the session token. While waiting for the answer the proxy sends a space once a minute and one JSON at the end. So node's default time limit is not hit.

| Limit | Value |
|---|---|
| Commands waiting or running in one session | 8. The next is refused |
| Time waiting for an answer | 30 minutes (the same as other approvals) |
| Between questions for a push or a command | 5 seconds. The two are counted together |
| Command time | No limit |

pi's extension is inside `piecrust-session`. At start it is unpacked into a read-only place of the session directory and given with `--extension`. Extensions pi finds by itself are still turned off (`--no-extensions`). With the token one can ask without going through the tool. The same question still appears.

## 6. Real programs

These five were approved and run in an assembled session. `PATH` was that of this machine and the home was an empty folder.

| Command | Real file on screen | Result |
|---|---|---|
| `docker version` (empty folder) | `docker-tools` inside the app bundle | 1. The client's information came out and it did not reach the daemon. The daemon was off on this machine, and was not turned on |
| `xcrun simctl list runtimes` | `/usr/bin/xcrun` | 0. The runtime list came out |
| `cargo --version` | `cargo` of the pinned toolchain | 0 |
| `pnpm --version` | `pnpm.js` of corepack | 0. It followed `#!/usr/bin/env node`. The home was empty, so corepack downloaded pnpm |
| `npx --version` | `npx-cli.js` of npm | 0 |

**Talking to a running Docker daemon was not seen.** S7 (`docs/evidence/m0-s7-host-commands.md`) saw it in a different configuration.

## 7. What still gets through

- An approved command does everything the user can do. The agent changes workspace files even while it runs. Approving `docker compose up` or `make` is approving the content of that file.
- `git` is refused only by name. If another program calls git in the workspace, its configuration is read. Because a session does not start in a folder shaped like a repository and the sandbox blocks the name, the only routes known now are a repository planted in a subfolder and `write_paths`.
- A program picks another program. rustup, asdf and mise decide what to run from files in the working folder, and `sh` and `xcrun` run what the arguments say. The screen shows only the first one.
- Not all arguments leading outside are found (section 1.1). A program not in `RUNNERS` can also run code of the workspace. `docker compose up` is one.
- On macOS a process that called `setsid` itself remains. If the watcher process dies by `kill -9`, the whole command remains. Linux is as in section 10. Work handed to a daemon (containers, simulators) is not part of the command from the start.
- A descendant running as another user (`sudo`) cannot be ended. Then it is "result unknown".
- There are a few ms between the last check and the start. The sandbox cannot write where the program was found, so what can change it is another program of the user. A link an argument points to can be changed by the sandbox.
- If the session process dies by `kill -9`, a folder remains inside `commands` of the state directory. It may contain what the command wrote there.
- Secrets in the output are not hidden. The model reads them and they go to the LLM provider.

## 8. Differences from the plan

- Section 2.7 says "execute by the found path". The approved real file is executed and the found path is given as `argv[0]`. This removes the route where the link changes between the two. The `docker-tools` that broke in S7 runs this way (section 6). In exchange, the `$0` of a shell script installed by a link is the real path.
- `Outcome::Cut(Stop)` appeared in the state machine. Ended midway is neither "unknown" nor "failed". In the record it stays as `cut-aborted` or `cut-abandoned`. The word to end the command is also said by the state machine (`EndCommand`). The specification has the same rule and the replay covers it (`docs/evidence/m3-approval.md`).
- The record has no arguments leading outside. When the next session shows "result unknown", the command is shown as it was and that warning is not there.
- The real file and the folder were added to the command line of the record. A command line written by an old build is not read. No build has been shipped yet.
- Biome, which would look at the import rules of the extension, was not added. There is only one feature folder, so there is nothing to block. Types are checked by `tsc`, behaviour by `node --test`.

## 9. What was not tested

- In a native Windows build commands do not run. PieCrust refuses to start there and points to WSL2.
- The `PATH` of an app started from Finder is short. Reading the shell's `PATH` is M5. Until then the GUI may not find Homebrew programs.
- There is no system prompt telling the model when to use this tool. There is only the tool's description.
- Whether the two screens really draw `real`, the argument boundaries and the warnings is each UI's job (CP-11, CP-13).

## 10. Linux and WSL2

Run on 2026-12-24 on GitHub's runners: one Ubuntu 26.04, and one Ubuntu inside WSL2 of Windows Server 2025. Sections 1~5 are the same and only the way of ending differs.

| What | On Linux |
|---|---|
| What belongs to the command | Every process that came from the command. One that lost its parent comes to the watcher process (`PR_SET_CHILD_SUBREAPER`). So one that called `setsid` itself also ends |
| Proof that nothing remains | The kernel says the watcher process has no child at all (`ECHILD`) |
| Ending | SIGTERM to all, and after 15 seconds SIGSTOP and SIGKILL repeated for 5 seconds. If something still remains it is "result unknown" |
| Inherited descriptors | Marked all at once from 3 to the end right before starting (`close_range`). There is no limit on the number |
| Signals to the watcher process | Other than SIGKILL and SIGSTOP it does not listen |
| The watcher process died by `kill -9` | The session process finds what remains, ends it and reports "result unknown" |
| Both died by `kill -9` | The next session finds and ends them when it starts. If something does not obey, the start is delayed by up to 20 seconds |

What remains is found by an inherited mark. The soft limit of the POSIX message queue is set to a fixed number a few bytes smaller than the default. Neither a new parent nor `setsid` erases this mark. Anything under a live watcher process or sandbox is not touched. So even if code inside the sandbox puts on this mark, it cannot hold up the next session's start.

**Difference from macOS.** A server that detaches itself, like the daemon `./gradlew` starts, ends together with the command on Linux. On macOS it remains.

What still gets through is this.

- A descendant running as another user (`sudo`) cannot be ended. If the watcher process is alive it is "result unknown".
- When even the watcher process has died, a process that changed that limit itself is not found.
- Work handed to a daemon, as with `systemd-run` or `docker`, is not part of the command from the start.
- A file that starts as ELF but that the kernel refuses is read by `/bin/sh`. Checked on Ubuntu 26.04 with a file carrying the header of another architecture. `execvp` of glibc does this. Only programs in places the sandbox cannot write are run, so such a file is only one the user installed.
