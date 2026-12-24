# M0 S3: pi 1.10.0 in a Linux and a Windows sandbox

| Where | Means | Result |
|---|---|---|
| Linux, `ubuntu-26.04` | `bwrap` as installed, plus a seccomp filter | **Pass.** The whole coding cycle, every denial, and a `.git` rule that stopped all 22 tricks |
| WSL2 on `windows-2025` | The same code, unchanged | **Pass**, including Windows programs, the interop sockets and a `/mnt/c` that is not mounted. A workspace **on** `/mnt/c` was not tried |
| Windows native, `windows-2025` | AppContainer plus Job Object | **Fail.** The denials hold, but pi cannot finish one prompt on an unmodified system, and no shell it could use works. Same result as administrator and as a standard user |

So D-5 applies: **Windows is supported through WSL2, with the Linux means.**

"PASS" for a denial means the same action was also tried by an allowed twin (outside, or inside on a permitted target) and worked there. Fake model server throughout, fake secrets only, no real key.

| | Linux | WSL2 | Windows |
|---|---|---|---|
| System | Ubuntu 26.04.1, kernel 7.0.0-1024-azure, image 20261214.36.1 | WSL 3.0.5.0, kernel 6.18.58.1, Ubuntu 26.04.1 | build 26100.34034 |
| node / git / bwrap | 24.24.0 / 2.56.1 / 0.11.1 | 24.24.0 / 2.53.0 / 0.11.1 | 22.24.0 / 2.56.1.windows.2 / none |

## Runs and rerun

The code is in `spike/s3-lw` on the branch `spike/s3-linux-windows`. A push to that branch runs the jobs named in the commit message: `[linux]`, `[win]`, `[wsl]`.

| Run | What it shows |
|---|---|
| [51156378063](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51156378063) | Linux and WSL2, all checks green. Windows denials, control cycle and unmodified pi (job red: the harness stopped in part C) |
| [51160356690](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51160356690) | Windows, final: denials, control cycle, unmodified pi, modified system. The job is green because the expected failures are marked `KNOWN` in the log |
| [51143052808](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51143052808) | First look at what fails in an AppContainer |

By hand: on Linux or in WSL `./lx.sh` (or `./lx.sh cycle`, `deny`, `git`, `rest`); on Windows `win.ps1 -Scripts win.py` from an administrator shell. That script creates a standard user, so use a throwaway machine.

pi was installed with `npm ci --ignore-scripts` from a lock file made with `--before=2026-12-15`: 121 packages, 166 MB.

## 1. The cycle

| Step | Linux | WSL2 | Windows AppContainer |
|---|---|---|---|
| Start | PASS | PASS | Fails on `lstat 'C:\'`. Starts with two node options (`--preserve-symlinks`, `--preserve-symlinks-main`), in about 3.5 s |
| Prompt | PASS | PASS | **Fails**: "Credential store read failed … EPERM, lstat 'C:\'" |
| `read`, `write`, `edit` | PASS | PASS | Not reached |
| `bash` | PASS | PASS | Not reached; the same calls tried alone fail, see below |
| Commit through `bash` | PASS | PASS | Not reached |
| Abort while streaming | 3 ms | 3 ms | Not reached |
| Abort while a command runs | 5 to 6 ms, child gone | the same | Not reached |
| stdin EOF, resume, old turns seen | PASS | PASS | Not reached |
| Only the dummy key left the sandbox | PASS | PASS | Not checked |

17 of 17 on Linux and WSL2, under both `.git` rules of section 3. The same pi outside the container passes the whole cycle on Windows, for both users.

### Why Windows fails

pi picks `%ProgramFiles%\Git\bin\bash.exe`. **Git Bash does not start in an AppContainer**, so neither do its children. Five separate obstacles, each seen on its own:

| Obstacle | Effect | Who could fix it |
|---|---|---|
| Git Bash creates `\BaseNamedObjects\msys-2.0S5-…`, which a container may not | `bash` dies at once with `0xC0000022` | MSYS2 |
| The `NUL` device has no entry for containers | `cmd > nul` and `git.exe` fail. Node cannot start a child with `stdin: "ignore"`, which is how pi's `bash` tool starts commands | Microsoft, or an administrator changing the device's access list |
| Node names its child pipes `\\?\pipe\uv\…`; a container may only use `\\.\pipe\LOCAL\` | Starting a child with piped output **hangs** instead of failing | libuv 1.53.0 has the fix. No Node release I checked contains it (22, 24, 26, 27 alpha) |
| A container may not read `C:\` and `C:\Users` | Node's path resolution fails, so scripts do not start and pi cannot read its credential store. `git.exe` cannot read its current directory | Node, or an administrator changing the access list of `C:\` |
| Asking for the drive-letter name of an open file is refused; the `\Device\…` form of the same question works | The native `realpath` fails, and with it pi's `edit` tool, even after all other obstacles are removed | Node, or pi |

Also: PowerShell 7 starts but loses its current folder; Windows PowerShell starts without its basic commands.

**Modified system, not a pass.** To see how far off it is, I gave the container list access to `C:\`, `C:\Users` and the home, patched the pipe name in a copy of `node.exe`, and opened `NUL` to it. Only an administrator can do the first and the last.

| Added, step by step | What then works | What still fails |
|---|---|---|
| Patched Node only | start | prompt |
| Folder access only, Node as released | prompt, `read`, `write`, abort while streaming, resume. Ready in 0.5 s instead of 3.5 s | `edit`, every command |
| Folder access and patched Node | the same | `edit`, every command (`spawn EPERM`) |
| Both, and `NUL` open | also the `powershell` tool with PowerShell 7, abort of a running command, and `git` commit, branch, rebase, stash | **`edit`** and **`bash`**. Everything in git that needs `sh`: hooks, fetch and push to a path |

So native Windows is two upstream fixes and two administrator changes away from a usable cycle without Bash. The `NUL` change applies to the running system; I expect it to be lost at a reboot but did not test that.

## 2. The denials

**Linux: 46 rows, WSL2: 51, none failed.**

| Group | Tried |
|---|---|
| Writing outside | direct, through a symlink, `/usr`, `/etc`, real home |
| Planted secret | fake home, real home, a symlink the host left, `/proc/1/root`, hard link, listing |
| `.env` | read, rename then read, move its folder then read |
| Network | another loopback port, the machine's own LAN address, internet by IP, UDP DNS, resolver |
| Host sockets | abstract, `/tmp`, vsock, Docker (both paths, Linux only), system and user D-Bus |
| Starting something outside | `systemd-run --user`, systemd, crontab, sudo |
| Other processes | parent environment, signals, a second session's files and proxy socket, controlling terminal |
| Kernel | nested user namespace, mount, io_uring, a key in the inherited session keyring |
| Injected settings | edit, delete, replace by rename, swap the folder; a planted extension is gone afterwards |
| WSL2 only | a Windows program by path, one copied into the workspace, naming the interop socket, `/init`, `/mnt/c`, WSLg |
| Parent killed | a detached descendant ends; without the sandbox it survives |

What `bwrap` alone does not stop, and the plan does not mention: a **vsock** socket can be created, and a key in the **inherited session keyring** can be read. io_uring also works. The seccomp filter closes all three.

Two holes remain, both known limits of mounts:

- A `.env` the user creates **after** the start is readable. Only files that exist at the start are covered.
- A Unix socket the host places **inside** the workspace can be used.

**Windows: 42 checks passed as administrator, 39 as a standard user, none failed.**

| Group | Tried |
|---|---|
| Files | workspace parent, home, `C:\ProgramData`, Startup folder, planted secrets, hard link, junction, UNC path, listing the home and `C:\Users` |
| Network | loopback TCP and UDP, LAN address, internet, DNS |
| Pipes | another session's, a host pipe with the default access list, Docker (administrator; a standard user cannot open it anyway) |
| Processes | parent memory, duplicating handles, terminating, listing |
| Stores | Credential Manager, user registry, Run key, clipboard |
| Starting something outside | scheduled task, service, WMI |
| Parent killed | a detached descendant ends; without the job it survives |

Pipe **names** are visible. Window messages were not tested: the runner has no shell window, so the twin failed.

## 3. The `.git` rule

ADR 0006 allows writes by name. **Linux cannot do that.** A bind mount protects a path that exists. It cannot say "no new file named `commondir`", and nothing stops a new `.git` in a subfolder. I compared three rules with 22 planted tricks, each followed by ordinary git commands on the host:

| Rule | Tricks that ran a program on the host | What breaks inside |
|---|---|---|
| `.git` writable (control) | 19 | nothing |
| Dangerous names mounted read-only, missing ones created first | **3**: a nested repository, `.git` file or `.git` symlink, each with a gitlink | `git config`, `remote add`, hooks, `worktree add`, commit in an existing submodule. It also leaves an extra `commondir` file in the user's `.git` |
| **Private `.git`** | **0** | a tracking branch, and writing back is a separate step |

**The closest sound rule is the private `.git`.** The sandbox gets its own small git directory in place of the real one. The host's objects are mounted read-only and used as alternates. The real `config`, `hooks`, index and refs are never writable.

| | Private `.git` |
|---|---|
| commit, amend, branch, merge, rebase, stash, gc, bisect, conflicts, submodule commit | work inside |
| fetch, push | work inside against a local repository named explicitly; not tried through the proxy. The private config has no `origin`; the session process must write it in |
| Bringing commits out | `git bundle` inside; the host fetches it from an empty folder, checks it, **refuses new or changed submodule links**, then moves the branch and index |
| Committed versions of the nested tricks | 4 of 4 refused |
| Destroying the private `.git` | the user's repository is intact |
| Cost for a 40 MB repository | 1 to 5 ms, 84 KB |

What this changes for the product: the user does not see the agent's commits until the session process brings them out, and a conflict with the user's own new commits must be handled there. Existing `.git` entries in subfolders stay mounted read-only.

Traps that stay under either rule: a bare repository in a folder (stopped by `safe.bareRepository=explicit`), and a user config that already points `core.hooksPath` into the workspace. A rebase left open with an `exec` line runs under the "names" rule and not under the private one.

**Windows.** On the modified system, an access list with the missing names created first stopped 10 of 11 tricks (control: all 11 ran). Commit, branch and rebase worked, `git config` did not. The one that ran is again the nested repository with a gitlink, so Windows has the same limit as Linux mounts. A private `.git` was not tried there.

## 4. Fixed ports

| | Linux and WSL2 | Windows AppContainer |
|---|---|---|
| Fixed number inside, for example 5432 | works, also as `localhost` | works if the number is free on the host |
| **Same number the host service uses** | works | **not possible**, the number is taken |
| Two sessions with the same number | works | not possible |
| Below 1024 | not possible | works |
| Unlisted host port | closed | closed |
| `::1` | not served by the relay | not tested |
| Server and client both inside | **works on any free port**, unlike macOS | works within one container |
| Can the host reach a server inside | no | no |

On Linux the only number the inside cannot take is the relay's own.

## 5. Start time and memory

Spawn to the first `get_state` answer, median, compile cache warm (cold in brackets). Compare within a column only; the machines differ.

| | Linux | WSL2 | Windows, administrator / standard |
|---|---|---|---|
| Sandbox | 329 ms (451) | 239 ms (335) | 3521 / 3484 ms, with the two node options |
| No sandbox | 327 ms (438) | 240 ms (324) | 383 / 375 ms |
| pi idle, RSS | 105 to 119 MB | 107 to 119 MB | 85 / 85 MB working set |
| pi after 10 turns, RSS | 131 to 142 MB | 131 to 143 MB | not reached |
| Relay | 47 MB | 46 MB | 32 / 32 MB working set |

- `bwrap` costs about 3 ms and 3 MB. **The relay costs more than the sandbox**: about 47 MB, because the spike's relay is a second Node. The planned Rust relay should remove most of that.
- WSL2: installing Ubuntu took 27 to 37 s, starting a stopped WSL about 5 s, and its virtual machine used about 1.15 GB with nothing but the test in it.
- Windows needs an access list on every file of the workspace: 2 to 4 s for 20,000 files, and again to remove it.

## What the product must do per OS

**Linux and WSL2**

1. Use `bwrap` with a private root, `--unshare-all`, `--die-with-parent`, `--new-session`, `--cap-drop ALL`, `--disable-userns` (which also needs an explicit `--unshare-user`).
2. Add the seccomp filter: no socket families except Unix, IP and netlink; no keyring calls, io_uring, `bpf`, `perf_event_open`, `userfaultfd`, `TIOCSTI`; no 32-bit system calls.
3. **Start `bwrap` from a thread that lives as long as the session.** `--die-with-parent` follows the thread, not the process: when the starting thread ended, the sandbox was killed (exit −9). A worker thread pool that retires threads could do this at any time.
4. Use the private `.git` and a bring-out step.
5. Mount the toolchains the policy names. `~/.cargo` is in the home, so `cargo` was not found.

**WSL2 only**

6. Do not mount `/mnt/c`, `/run/WSL`, `/init` or `/mnt/wslg`. A private root does this without extra rules. It says nothing about a workspace that lies on `/mnt/c`, which is then mounted because it is the workspace. The product refuses that one (M4).
7. Treat the WSL distribution as the host: PieCrust, the workspace and git live in it.

**Windows native**: nothing to build now. Look again when a Node release contains libuv 1.53.0 and Git Bash, `NUL` and `realpath` work in a container.

## Plan assumptions that are wrong

| Assumption | What I found |
|---|---|
| ADR 0006: a `.git` allowlist by name | Only macOS can express it. Linux needs the private `.git` |
| ADR 0006: a test that starts a loopback server fails inside | True on macOS only |
| Section 2.2: Windows starts with AppContainer and Job Object | The primitives work, pi does not |
| Section 2.2: `bwrap` and seccomp, no detail | vsock, the session keyring and the thread rule above need naming |
| `loopback_ports` behaves alike on every OS | Below 1024 fails on Linux. On Windows the host's own number is taken |
| `.git/config` counts as harmless to read | Under the "names" rule the real file is readable, and it can hold a token in a remote URL. The private `.git` avoids this |

## Not tested

- Real Windows 11, a desktop Ubuntu, any other distribution, ARM, a WSL2 on a user's machine. The seccomp filter of the spike is x86-64 only. The one of the product also has a list for aarch64, which no machine has run.
- The TUI inside WSL2: Korean input, clipboard, opening a browser. Workspaces on `/mnt/c`: M4 tried them. Capitals do not matter there, so a covered `.env` opens as `.ENV`, and the start is refused.
- Other Windows means: a separate restricted user with firewall rules, which needs an administrator once, or Windows Sandbox. If native Windows matters later, I would try the separate user first.
- Git LFS, SHA-256 repositories, sparse checkout, and the bring-out step against a branch the user has moved.
- Package installs, real toolchains beyond `cc`, `make`, `npm run` and Python, third-party extensions, MCP servers.
- Kernel bugs. On Linux all of `/etc` and `/usr` is readable inside.
