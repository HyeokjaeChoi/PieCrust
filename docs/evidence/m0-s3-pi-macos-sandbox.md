# M0 S3: pi 1.10.0 in a macOS sandbox

**Result: pass.** The whole coding cycle runs inside one `sandbox-exec` profile, and all 55 things that must fail do fail. Three design changes follow: the `.git` rule must be an allowlist, a dead session's survivors must be hunted down at the next start, and several ordinary developer tools do not work under the narrow profile (table under "Tools"). The full profile is at the end of this note.

Machine: macOS 27.2.1 (26B131), Apple M2 Pro, 32 GB, node 24.22.1, Apple git 2.54.0. One machine, one OS version. Fake Anthropic server throughout; no real key, no request to the real API.

**Corrected after the M1b security review.** Four statements of this note were wrong or are no longer true. They are marked, and the section "What the M1b review found" says what replaced them. The rules in force are in `crates/sandbox/src/profile.rs`; the appendix is the M0 profile.

**The allowlist for `.git` is gone.** The host's `.git` cannot be written at all now, and a session works in a git directory of its own ([ADR 0009](../adr/0009-sandbox-per-os.md)). The section on `.git` below is the record of why.

"PASS" for a denial means the same action was also tried by an allowed twin (outside, or inside on a permitted target) and worked there.

## Code and rerun

Everything is in `spike/s3-s4`. It is on the branch `spike/s3-s4-macos`.

| What | Where |
|---|---|
| Final profile | `h/profile.sb` |
| All S3 checks (about 2 min) | `sh h/run_s3.sh`, results in `out/` |
| One check | `cd h && python3 -u s3_cycle.py` (also `s3_deny`, `s3_git`, `s3_git.py --open`, `s3_gitmin`, `s3_ports`, `s3_orphans`, `s3_optional`, `s3_tools`, `s3_measure`) |
| Orphan finder | `h/find_orphans.py` |
| RPC transcripts, scrubbed | `fixtures/cycle.jsonl`, `resume.jsonl`, `host_command.jsonl`, `push_github.jsonl` |

pi was installed with pnpm 12.21.0, `minimumReleaseAge: 10080`, `ignoreScripts: true`: 120 packages, 165 MB. The youngest, `@babel/runtime@7.29.20`, was 7.05 days old at install time, checked against the registry.

## The cycle: 16 of 16

| Step | Result |
|---|---|
| Start, prompt, `bash`, `read`, `edit`, `write` | PASS |
| Failing command comes back as an error result | PASS |
| Abort while streaming | PASS, 2 ms, and the upstream stream closes |
| Abort while a command runs | PASS, 2 ms, child process gone |
| `set_model` | PASS, accepted without writing `settings.json` |
| stdin EOF | pi exits 0 |
| Resume by session file | PASS, 29 messages before and after, the model sees the old turns |
| Key handling | the sandbox only ever sent the dummy key; the "real" one is in no session or workspace file |

## The profile, and why each rule is there

Parameters: `WS` workspace, `GIT` its common git directory, `SES` session directory, `PI`, `NODE`, `DEV` (Xcode.app or CommandLineTools), `PROXY` (`localhost:<port>`). All must be real paths, with symlinks resolved.

| Rule | Why |
|---|---|
| `(version 3)(deny default)` | Under version 1, "deny default" silently leaves about 35 operations open, `process-info*`, `file-link`, `nvram*` and `iokit-get-properties` among them |
| exec and fork allowed, signal and process-info only `same-sandbox` | Commands must run. They must not signal anything outside, a second session included, nor see its files, arguments or environment. Corrected: names and parents of all processes can be read |
| `sysctl-read` allowed, prefix `kern.procargs` denied | `KERN_PROCARGS2` returns the **environment of any process of the user**, the trusted process included. The kernel refuses only when both this name and process-info are denied. Denying one is not enough |
| `syscall*`, `system-mac-syscall`, `mach-bootstrap`, `dynamic-code-generation` and similar | Under version 3 no process starts without them; node's JIT needs code generation |
| Read `/System /usr /bin /sbin`, Homebrew `bin lib opt Cellar share`, `NODE`, `PI`, `DEV` | Tools. Not `/opt/homebrew/etc` or `var`, which hold service configuration and data |
| A few `/private/etc` files, timezone, TLS roots (under `/etc/ssl` **and** `/private/etc/ssl`: Seatbelt also checks the unresolved spelling), the Xcode licence plist | Needed by shells, `getpwuid`, TLS; without the plist `cc` and Apple's `git` refuse to start |
| Existence only of `pnpm-workspace.yaml` and `node_modules/.bin/*` in any folder | **Without it `npm run` and `pnpm` fail everywhere.** They look in every parent folder and stop at "not permitted" where they expect "not found". Reading or running a file found there still fails. **Replaced in M7:** see [below](#folders-above-the-workspace-m7) |
| Metadata only on the parents of allowed paths | `realpath()` works, listing does not |
| Read and write `WS` and `SES`; deny setuid bits | The working area. `TMPDIR` and `HOME` point into `SES` |
| Deny writes to `SES/ro` and `SES/agent`, except `auth.json`, `models-store.json`, their locks and `settings.json.lock` | Injected settings stay as injected. With a fully read-only agent directory pi does not start: it creates those lock names even when it changes nothing |
| `.git` allowlist | Next section |
| `.env*` unreadable, and not renamable or linkable, except `.env.example`, `.sample`, `.template` | Otherwise `mv .env x; cat x` |
| Outbound to `localhost:<proxy port>` only | No DNS, other loopback ports, Unix sockets, listening |
| Mach lookup: `opendirectoryd.libinfo` only | User names. Excludes launchd jobs, LaunchServices, Apple Events, keychain, pasteboard |

**Policy ports.** One extra line, `(allow network-outbound (remote ip "localhost:<n>"))`, opens exactly that port, on IPv4 and IPv6 loopback. Other ports, port + 1, the same number on another host, and the internet stay closed (`s3_ports.py`). `localhost` in a rule also means this Mac's own LAN address.

## What must fail: 55 of 55

| Group | Tried |
|---|---|
| Writing outside | direct, through a symlink, `mv` out, real home, `LaunchAgents` |
| Planted secret in a fake home | direct, `/System/Volumes/Data`, `/.vol` inode path, a symlink left by the host, hard link, `clonefile`, `ls`, `stat` |
| `.env` | read, rename then read, link then read |
| Network | other loopback port, internet by IP, UDP DNS, system resolver, curl, listen |
| Unix sockets | host socket outside and inside the workspace, mDNSResponder, binding one |
| Launching | `open`, `launchctl submit` and `bootstrap`, crontab, sudo |
| Apple Events and Mach services | permission query (no prompt was shown), `osascript`, pasteboard, keychain, LaunchServices, TCC, window server |
| Other processes | parent environment by sysctl and `ps`, process list by `ps` and `libproc` (corrected: `sysctl` still gives it), executable path, signals, `kill -0`, a second session's pi and files |
| Injected settings | edit, delete, swap the directory, add an extension or `AGENTS.md`, `chmod` |
| Other | hardware serial, nvram, nested `sandbox-exec` |

## `.git`: what to allow, what remains

**Making `.git/config` and `.git/hooks` read-only is not enough.** With the git rules removed, all 20 tricks tried made the next host `git status`, `commit` or similar run a planted program. With the rule below, none of the 20 did, nor did 4 more against a linked worktree. They include `commondir` (written, renamed into place, hard-linked, symlinked, in capitals), `.git` turned into a gitfile or swapped, nested repositories with a gitlink, and submodule config, redirect and swap.

The rule is an allowlist: everything in `.git` is read-only except these names. No `.git` entry may be created, replaced or removed at any depth. Taking out one name at a time showed what needs it (`s3_gitmin.py`):

| Needed by | Names (with `.lock`) |
|---|---|
| commit, branch, fetch, push, merge, rebase | `objects/ refs/ logs/ rebase-merge/ HEAD ORIG_HEAD FETCH_HEAD MERGE_HEAD MERGE_MODE MERGE_MSG CHERRY_PICK_HEAD AUTO_MERGE COMMIT_EDITMSG packed-refs index` |
| stash, tag -a, partial commit, gc, bisect, `rebase --apply`, shallow fetch | `index.stash.* next-index-* TAG_EDITMSG gc.pid info/refs BISECT_* rebase-apply/ rebased-patches shallow` |
| no failure when removed in this suite, kept because git writes them in rarer states | `sequencer/ rr-cache/ MERGE_RR MERGE_AUTOSTASH SQUASH_MSG REVERT_HEAD gc.log shallow_*` |

The same names apply under `.git/modules/<m>/` and `.git/worktrees/<w>/`. For a linked worktree the profile needs the main repository's `.git` as `GIT`; commit, branch, rebase and gc then work and the main working tree stays closed.

Refused inside, so PieCrust needs another way: `git config`, `remote add`, `push -u` and tracking branches (they write config), `git init` and `clone` in the workspace, `worktree add` (even into `TMPDIR`), `info/exclude`, installing hooks. Repositories in `TMPDIR` worked fully (corrected: since M1b none can be made there). `git branch -D` succeeds but prints a config-lock error. Commit needs an identity from an injected `GIT_CONFIG_GLOBAL`.

**Traps that remain.** With a git directory for each session the second row is closed. The others stay:

| Trap | Runs on the host when |
|---|---|
| A bare repository planted in a folder (`HEAD`, `objects`, `refs`, `config`, no `.git` name) | git runs **inside that folder**, shell prompts included. Corrected: also from the root, once the content of `.git` is broken; closed since M1b. `safe.bareRepository=explicit` stops it |
| A rebase left open with an `exec` line | the user types `git rebase --continue`. Not on `status` |
| The user's own config already points into the workspace: `core.hooksPath=.husky`, `include.path`, a filter or fsmonitor script | the next commit or `git status`. The agent only edits the script |
| Everything that is not git: `Makefile`, `package.json` scripts, editor tasks, `.envrc` | the user runs or opens it |

So the plan's rule to run no host git in the workspace root stays right, and the README should name these four.

### What the M1b review found

Tried on the real start path (`clear`, then `spawn`), each with a twin outside the sandbox that works. Same machine, Apple git 2.54.0.

| Left inside | What the user's next git command did | Now |
|---|---|---|
| `HEAD`, `objects`, `refs`, `config` in the workspace **root**, and garbage in `.git/HEAD` | `git status` ran the planted `core.fsmonitor`: without a valid `.git`, git takes the directory itself for a repository | `HEAD` cannot be made or changed in the root. A workspace that already holds that file starts no session |
| A repository made in `TMPDIR` or a policy write path, moved into the workspace, with a gitlink | `git status` ran its `core.fsmonitor` | No `.git` can be made in any place that the sandbox writes |
| The same repository, not moved: an index entry named `../<session>/tmp/n` | the same | the same rule |
| A link in place of a file or directory that git writes: 54 ways: 33 files, 11 directories, 10 times inside a directory that was moved into `.git` | 25 of the 54 changed a file outside: commit messages, reflog lines, merged text, pack indexes | 51 refused. Of the other 3, one lets a commit make a **new** file elsewhere with an object name in it |
| `index` with an entry `../x` or `.git/config` and any content | `git checkout .`, `git restore .` and `git checkout-index -a` wrote it there. `status`, `commit`, `add`, `switch`, `clean`, `stash`, `reset --hard` did not | Closed: the session has no way to the host's `index` |
| `HEAD` or a ref with `ref: refs/heads/../../../../x` | a commit or stash made the new file `x`, with an object name in it. A file that is there is not overwritten | Closed: only a checked commit id reaches a ref of the host |
| Another content under the name of an object that exists | `git checkout` gave that content. `git fsck` reports it | Closed: objects come out through `index-pack`, which computes their names |

The last three rows had one cause, and it ended the allowlist. The sandbox had to write `index`, `HEAD`, `refs` and `objects`, and git on the host believed them. A path rule sees names, not content. It does not see either whether a new directory is made or moved into place: both reach Seatbelt as the same operation with the same attributes. `cp04_host_git_obeys_what_was_planted_in_its_directory` tries 26 plants, these three among them, under the real profile.

What this still costs: `git init` and `git clone` fail everywhere inside, and with them git dependencies of package managers and tests that make repositories. `git config`, `remote add` and `push -u` work now, in the session's own directory.

**Processes.** `sysctl` gives the name, parent and user of every process of the machine, not only of this user. Denying the names below `kern.proc.` stops the list but not the question for one pid, and asking for all 100,000 took 0.3 s, so there is no such rule. Arguments, environment and executable paths stay closed. The host name and the routing table can be read too: node needs both.

## Killing the parent

pi was gone 0.1 s after `SIGKILL` in all three states (busy, streaming, idle), because its stdin closed. Two things survived: a setsid double-forked child with a cleared environment, and a `sleep` that ignores HUP.

- **Still confined.** Writing outside and the internet: `Operation not permitted`. The dead proxy's port: `Connection refused`.
- **If anything else later listens on that port, the survivor can connect to it.** Use a new random port and a new token for each session and never reuse either.
- **They can be found.** pi changes its title and children clear their environment, so searching arguments found 1 of 2. Asking the kernel for each process of the user, with `sandbox_check` on a path only that session may write, found all of them, and a kill loop until nothing was left cleared them. The next start can do this if it keeps the session path on disk. The call is private API: on arm64 it needs the variadic argument on the stack, and the path must exist.

## Cost

Ten runs per cell, spawn to first `get_state` answer, repeated in three sets on a machine that was in use. Medians:

| | Cold compile cache | Warm | Idle memory (RSS / footprint) | After 10 tool turns |
|---|---|---|---|---|
| Sandbox | 274, 308, 384 ms | 210, 240, 315 ms | 119-129 / 76-85 MB | 154-163 / 110-120 MB |
| No sandbox | 366, 235, 335 ms | 330, 174, 274 ms | 121-128 / 77-83 MB | 155-162 / 109-118 MB |

So pi is ready in 0.2 to 0.4 s. In the two later sets the sandbox added 40 to 75 ms; in the first the noise was larger than the difference. Memory is the same either way. `bash -c true` cost 9 to 18 ms more with `sandbox-exec`. Only the outer launch pays this; commands pi starts inherit the sandbox.

## Tools

| Works | Does not |
|---|---|
| `mktemp`, Python `tempfile`, `cc`, `swiftc`, `make`, `cargo build`, `npm run`, `pnpm run`, `zsh`, `perl`, `fd`, worker threads | literal `/tmp`, `nohup`, `ps`, `top`, PTYs, Python `multiprocessing` locks, file watchers, **listening on loopback** |

What each gap would cost to close (`s3_optional.py`; none is in the profile):

| Gap | Rule | Side effect |
|---|---|---|
| `multiprocessing` | `ipc-posix-sem*` | none seen |
| File watchers | Mach `com.apple.FSEvents` | none seen: no events from a folder it may not read |
| Unix sockets in `TMPDIR` | bind and connect under `SES/tmp` | other host sockets stay closed |
| Dev servers and tests with a local server | bind plus connect to `localhost:*` | **reaches every loopback service on the host.** Bind alone lets a server listen but no client inside can reach it |
| PTY | only a rule covering all `/dev/ttys*` worked | includes the user's own terminals. Leave out |

`rg` is not installed on this Mac as a binary, so pi's `grep` tool needs one supplied.

**TLS roots from the keychain are missing inside.** Apple's `curl` asks a Mach service for roots that are not in `/etc/ssl/cert.pem`. That is denied, so `https://example.com` fails with error 60 inside and works outside, while GitHub, npm and PyPI work. Company certificates will fail the same way. Export the keychain roots to a file outside and inject it with `SSL_CERT_FILE` and `NODE_EXTRA_CA_CERTS`; I did not try that.

## Folders above the workspace (M7)

`file-test-existence` for the names of pnpm and npm was not enough: other tools look upwards for other names. Tried on macOS 27.2 with the profile of a session, once below `/private/tmp` and once below a home folder, with nothing and with real files above the workspace.

| Tool | Before | With `(deny file-read* file-test-existence (with errno ENOENT))` first |
|---|---|---|
| node 24: CommonJS, `.ts`, `.js` with `import`, `require` of a missing package | stops: `Cannot read package config <parent>/package.json: operation not permitted` | works |
| node: `.mjs`, `--test` | works | works |
| pnpm and yarn through corepack | stops at `<parent>/.corepack.env` | gets as far as the download, which the proxy decides |
| `next dev` 16.5 in a folder with a lockfile and no `.git` | stops at the first request: `EPERM: stat '<parent>/.git'` | works (tried with loopback `bind` open, which a session does not have) |
| `git` outside a repository | stops at `/etc/gitconfig`, unless told not to read it, as a session does | says that there is no repository |
| python and ruby of Homebrew | do not start: `realpath` of `/opt/homebrew/bin` | works, with metadata on that path's parents |
| `deno task` | stops | works |
| npm, npx, tsc, cargo, rustc, prettier, Apple's python, deno, Apple's make | works | works |

eslint, ruff and go were not on that Mac.

What each way tells code inside, measured on files and folders that are there and that are not:

| Rule for a name above the workspace | It is missing | It is there |
|---|---|---|
| plain deny | `EPERM` | `EPERM` |
| `file-test-existence` allowed | `ENOENT` | `access` succeeds, `stat` and `open` say `EPERM`: its existence shows, and the tool still stops |
| `file-read-metadata` allowed as well | `ENOENT` | kind, size and times show |
| deny `(with errno ENOENT)` | `ENOENT` | `ENOENT` |

With the last one, 28 calls that take a path (reading, making, renaming, linking, `getattrlist`, `clonefile`, `connect` and others) gave the same answer for a file, a folder and nothing. Seatbelt also takes the number (`(with errno 2)`). It refuses the whole profile for a modifier that it does not know. The sandbox of the git that only reads does not get this rule: with it, a planted `[include]` of a closed file was skipped, and commits came out that have to stay kept (`cp04_bringing_commits_out_runs_code_on_the_host` found it).

## What this means for the design

1. **Decide on loopback servers.** Integration tests that start a server on a random port fail on macOS. Options: a few fixed ports from the policy file, or accept the wide rule. I would take the fixed ports.
2. Add the semaphore and FSEvents rules. Many test runners and watchers need them.
3. The session process must do `git init`, remotes, upstreams, worktrees and identity before the sandbox starts, with no hooks and with `safe.bareRepository=explicit`.
4. Give pi pipes for stdin, stdout and stderr. Node aborts at start when stderr is a file it may not `fstat`.
5. Write settings, extensions and `AGENTS.md` before launch and keep them read-only.
6. Sweep for survivors at every start and after every session.
7. Keep `s3_tools.py` as a test beside the denials. Both `npm run` and TLS were broken by an earlier profile while every other check passed.
8. `sandbox-exec` is deprecated and version 3 profiles are undocumented. Rerun `s3_deny.py` on every macOS release, beta included.

## Not tested

- Any other macOS version, Intel, a managed Mac, SIP off.
- Linux and Windows (S1 covers the primitives, not pi).
- Git LFS (`.lfsconfig` is a workspace file the user's global LFS filter reads), SHA-256 repositories, reftable, sparse checkout.
- Package installs (only read-only lookups went through the domain proxy, see S4), `yarn`, `bun`, `uv`, `go`, Gradle, Xcode builds, MCP servers, third-party extensions doing real work.
- A survivor that forks faster than the kill loop.
- Kernel or Seatbelt bugs. Operations open without a filter: `mach-bootstrap`, `process-codesigning`, `syscall-*`, `system-mac-syscall`, `socket-*`, `sysctl-read` minus one prefix.

## Appendix: the profile of M0

Superseded. `crates/sandbox/src/profile.rs` has the rules in force.

```scheme
; PieCrust per-session profile (macOS). Last matching rule wins, so denies sit below the allows they cut into.
; Params (all real paths): WS workspace, GIT its common git dir, SES session dir, PI pi install, NODE node install, DEV Xcode.app or CommandLineTools (git, clang), PROXY "localhost:<port>"
; version 3, not 1: under version 1 "(deny default)" silently leaves about 35 operations open (process-info*, file-link, nvram*, iokit-get-properties ...).
(version 3)
(deny default)

; --- processes: anything may run, only inside this sandbox instance ---
(allow process-exec)
(allow process-fork)
(allow signal (target same-sandbox))
(allow process-info* (target same-sandbox))
; KERN_PROCARGS2 returns the environment of any process of this user. The kernel refuses it only if BOTH this name and process-info are denied.
(allow sysctl-read)
(deny sysctl-read (sysctl-name-prefix "kern.procargs"))
; mechanics every process needs under version 3
(allow syscall* system-fcntl system-mac-syscall socket-option* socket-ioctl mach-bootstrap dynamic-code-generation process-codesigning)

; --- system reads: OS, shells, toolchains. No /Users, no /Volumes, no other temp ---
(allow file-read* file-test-existence file-map-executable
  (subpath "/System") (subpath "/usr") (subpath "/bin") (subpath "/sbin")
  (subpath "/Library/Apple") (subpath "/Library/Developer/CommandLineTools")
  (subpath "/private/var/db/timezone") (subpath "/var/db/timezone") (subpath "/private/etc/ssl") (subpath "/etc/ssl")
  (subpath "/opt/homebrew/bin") (subpath "/opt/homebrew/lib") (subpath "/opt/homebrew/opt")
  (subpath "/opt/homebrew/Cellar") (subpath "/opt/homebrew/share")
  (subpath (param "DEV")) (subpath (param "NODE")) (subpath (param "PI")))
(allow file-read* file-test-existence
  (literal "/") (literal "/private/etc/passwd") (literal "/private/etc/hosts") (literal "/private/etc/services")
  (literal "/private/etc/protocols") (literal "/private/etc/shells") (literal "/private/etc/zshenv") (literal "/etc/localtime") (literal "/private/etc/localtime")
  (literal "/dev/null") (literal "/dev/zero") (literal "/dev/random") (literal "/dev/urandom") (literal "/dev/dtracehelper")
  (literal "/Library/Preferences/com.apple.dt.Xcode.plist") (literal "/private/var/select/sh") (literal "/private/var/select/developer_dir") (literal "/private/var/db/xcode_select_link"))
; stat() of path components, so realpath() works. Does not allow listing them.
(allow file-read-metadata file-test-existence
  (literal "/etc") (literal "/tmp") (literal "/var")
  (path-ancestors (param "WS")) (path-ancestors (param "SES")) (path-ancestors (param "PI"))
  (path-ancestors (param "NODE")) (path-ancestors (param "DEV")) (path-ancestors "/private/var/select/sh"))
; pnpm looks for its workspace file, and npm run for programs, in every parent folder. They give up on "not permitted" where they expect
; "not found". Existence of these names only: reading or running one that is there still fails.
(allow file-test-existence (regex #"/(pnpm-workspace\.yaml|node_modules(/\.bin(/[^/]*)?)?)$"))
(allow file-write-data file-ioctl (literal "/dev/null") (literal "/dev/zero") (literal "/dev/dtracehelper"))
(allow file-read-data file-write-data file-test-existence (subpath "/dev/fd"))

; --- writable: workspace, session state, session temp ---
(allow file-read* file-test-existence file-write* file-map-executable (subpath (param "WS")) (subpath (param "SES")))
(deny file-write-setugid)
(allow file-link file-clone (subpath (param "WS")) (subpath (param "SES")))

; --- injected by PieCrust: readable, never writable, never moved aside ---
; pi must create lock directories beside settings.json and auth.json, so the agent dir is read-only except for those names.
(deny file-write* (literal (param "SES")) (subpath (string-append (param "SES") "/ro"))
  (require-all (subpath (string-append (param "SES") "/agent")) (require-not (require-any
    (literal (string-append (param "SES") "/agent/auth.json")) (subpath (string-append (param "SES") "/agent/auth.json.lock"))
    (literal (string-append (param "SES") "/agent/models-store.json")) (subpath (string-append (param "SES") "/agent/models-store.json.lock"))
    (subpath (string-append (param "SES") "/agent/settings.json.lock"))))))

; --- git: config, hooks, commondir, gitfiles, worktree and submodule redirects all make the NEXT HOST git command, even
; "git status", run a program. So .git is read-only except for the names below. Names are exact: on a case-insensitive disk
; COMMONDIR would be read as commondir. GIT is the common git directory (WS/.git, or the main repository's for a linked worktree).
(allow file-read* file-test-existence file-write* file-link file-clone (subpath (param "GIT")))
(allow file-read-metadata file-test-existence (path-ancestors (param "GIT")))
(define (in-repo rule) (require-all (require-any (subpath (param "WS")) (subpath (param "GIT"))) rule))
(define gitdir-inside (in-repo (regex #"/\.[gG][iI][tT]/")))
(define git-state (in-repo (require-any
  (regex #"/\.git/((modules|worktrees)/.+/)?(objects|refs|logs|rebase-merge|rebase-apply|sequencer|rr-cache)(/.*)?$")
  (regex #"/\.git/((modules|worktrees)/.+/)?(HEAD|ORIG_HEAD|FETCH_HEAD|MERGE_HEAD|MERGE_MODE|MERGE_MSG|MERGE_RR|MERGE_AUTOSTASH|SQUASH_MSG|CHERRY_PICK_HEAD|REVERT_HEAD|REBASE_HEAD|AUTO_MERGE|COMMIT_EDITMSG|TAG_EDITMSG|packed-refs|index|shallow|rebased-patches|gc\.pid|gc\.log)(\.lock|\.new)?$")
  (regex #"/\.git/((modules|worktrees)/.+/)?(next-index-[0-9]+(\.lock)?|index\.stash\.[0-9]+(\.lock)?|shallow_[A-Za-z0-9]+|info/refs(_[A-Za-z0-9]+)?(\.lock)?|BISECT_(START|HEAD|LOG|EXPECTED_REV|ANCESTORS_OK|NAMES|TERMS|FIRST_PARENT)(\.lock)?)$"))))
(deny file-write* file-link file-clone (require-all gitdir-inside (require-not git-state)))
; the .git entry itself: none may be created, replaced or removed, at any depth; a .git file is a redirect, so it is not writable
(deny file-write-create file-write-unlink file-link file-clone (literal (param "WS")) (literal (param "GIT")) (in-repo (regex #"/\.[gG][iI][tT]$")))
(deny file-write* (in-repo (require-all (regex #"/\.[gG][iI][tT]$") (vnode-type REGULAR-FILE))))

; --- secret files in the workspace: no read, and no rename or link to a readable name ---
(deny file-read-data file-write* file-link file-clone (require-all (subpath (param "WS"))
  (regex #"/\.env(\.[^/]*)?$") (require-not (regex #"/\.env\.(example|sample|template)$"))))

; --- network: one TCP port. DNS, Unix sockets, bind and inbound stay denied ---
(allow network-outbound (remote ip (param "PROXY")))

; --- mach: user and group lookup only. No launchd jobs, LaunchServices, pasteboard, keychain, Apple Events ---
(allow mach-lookup (global-name "com.apple.system.opendirectoryd.libinfo"))
```
