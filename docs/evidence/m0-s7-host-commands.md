# M0 S7: real host commands under the planned conditions

2026-12-23. **Result: pass for the commands, with three changes to the plan.** Docker, `simctl` and `xcodebuild` finish without input and need only `PATH`, `HOME`, `LANG` on this Mac. But ending the command's process group does not end an Xcode build, resolving a program to its real path breaks some programs, and a `rustup` shim runs a program from the workspace.

Apple M2 Pro, macOS 27.2.1, Xcode 27.2, iOS 27.2 runtime, OrbStack with Docker 29.8.2 and Compose 5.5.0, rustup 1.29.4.

## Conditions used

`spike/s7/run.py` (branch `spike/s7-host-commands`): trusted process, then a supervisor in its own session (no controlling terminal), then the command in its own process group. Program looked up on a filtered `PATH`, argument list without a shell, working directory the workspace or a fresh empty directory, environment `PATH`, `HOME`, `LANG`, stdin `/dev/null`, output capped at 200,000 bytes. When the pipe from the trusted process closes, the supervisor sends `SIGTERM`, waits up to 15 s, then `SIGKILL`. It stops reading output 1 s after the command exits.

## 1. Do they finish without input?

| Command | Result | Needed beyond `PATH`, `HOME`, `LANG` |
|---|---|---|
| `docker compose up -d` (with an anonymous image pull), `ps`, `run --rm`, `exec`, `down -v` | finish; `down` takes 10 s here because PID 1 ignores `SIGTERM` | nothing |
| `docker compose up` (attached) | never finishes by itself; needs a time limit or an abort | nothing |
| `docker run --rm IMAGE echo`, `docker run -i IMAGE cat` | finish; `cat` sees end of file | nothing |
| `docker run -it` | fails at once: `cannot attach stdin to a TTY-enabled container` | n/a |
| `xcrun simctl list`, `create`, `boot`, `bootstatus`, `shutdown`, `delete` | finish; first boot of a new simulator 30 s | nothing |
| `xcodebuild -scheme ... -destination 'platform=iOS Simulator,id=...' -jobs 3 build` (one-file iOS app with a script phase, `-derivedDataPath` in the workspace) | succeeds; did not need the simulator booted | nothing |

`PATH`, `HOME`, `LANG` were enough, also without `TMPDIR`, `USER`, `LOGNAME`, `SHELL`.

`HOME` is what makes Docker work: the daemon address comes from the current context in `~/.docker/config.json`, and Compose is a plugin under `~/.docker/cli-plugins`. With another `HOME` the client tried `/var/run/docker.sock` and failed. The real `HOME` also gives the command the user's registry logins (inferred).

Variables that replace a default. None were needed here; a user who relies on one needs it passed on:

| Variable | Needed when | Checked |
|---|---|---|
| `DOCKER_HOST`, `DOCKER_CONTEXT`, `DOCKER_CONFIG` | the daemon is chosen by environment, not by the stored context | no |
| `DEVELOPER_DIR` | to pick another Xcode; `xcode-select` covers the default. Pointing it at the Command Line Tools made `simctl` fail | that failure only |

## 2. What is left after an abort or `kill -9` of the trusted process

Both cases close the same pipe, so the supervisor does the same thing. "Group" is the planned behaviour (signal the command's process group). "Session" also signals every process group still in the supervisor's session.

| Running command | Left behind (group) | Left behind (session) |
|---|---|---|
| `xcodebuild` in a script phase that sleeps | **the script and its child**, reparented to `launchd`, unconfined. Same after `kill -9` | nothing, abort and `kill -9` |
| command that double-forks into a new group | the grandchild | nothing |
| command that calls `setsid` | the grandchild | the grandchild |
| `docker compose up` attached | containers stopped (exit 130), volume and network stay. With a 5 s grace the client was killed first and the containers showed as running for about 5 s more | same, the daemon owns the containers |
| `docker compose up -d`, finished | containers, network, volume running | same |
| `docker run IMAGE sleep 300` | **container keeps running**: `SIGTERM` is forwarded to PID 1, which ignores it, then the client is killed | same |
| `docker run --init IMAGE sleep 300` | nothing with `--rm` (exit 143) | same |
| `simctl boot` or `bootstatus -b` | **simulator stays booted** (`launchd_sim` and about 200 processes) | same |
| any, with `kill -9` of the **supervisor** | the command keeps running (macOS ends nothing for you) | same |
| empty working directory, `kill -9` of the trusted process | the `piecrust-run-*` directory, because the spike removes it from the trusted process | same |

Apple's build tools start new process groups: `SWBBuildService` is one group and each script phase is another, all in the supervisor's session. `SWBBuildService` exited by itself after `xcodebuild` was ended; the script did not. `CoreSimulatorService` and its helpers were running before the spike and stay.

### How to find leftovers

| Leftover | How | Limit |
|---|---|---|
| Compose containers | `docker ps -a --filter label=com.docker.compose.project.working_dir=<workspace>` | only Compose sets the label |
| `docker run` containers | `docker ps`, or `docker events --filter event=create` for the time of the run | **no owner information**; a list taken before and after is a guess |
| Booted simulators | `xcrun simctl list devices booted` | no owner information |
| Detached processes | `lsof -d cwd` and match the workspace or the empty directory | found the `xcodebuild` script; a process can change directory |
| Detached processes | a marker variable, `ps -Eww` | **not visible for Apple's own binaries** (`sleep`), visible for others |

A command that exits while a detached child holds the output pipe would hang a reader that waits for end of file. The supervisor's 1 s limit after exit avoided this.

## 3. `PATH` from Finder and from a terminal

A test `.app` opened through Finder got `PATH=/usr/bin:/bin:/usr/sbin:/sbin`; `launchctl getenv PATH` was empty. It also got `HOME`, `TMPDIR`, `USER`, `LOGNAME`, `SHELL`, `SSH_AUTH_SOCK`.

| Tool | Terminal (`zsh -lic`) | Finder |
|---|---|---|
| `xcrun`, `xcodebuild`, `git`, `make`, `python3` (Apple's) | `/usr/bin` | `/usr/bin` |
| `docker`, `orbctl` | `/usr/local/bin` | **missing** |
| `gh`, `pnpm`, `adb`, `pod`, `brew`, `cargo` | `/opt/homebrew/bin` | **missing** |
| `node`, `npm` | `~/.nvm/...` | **missing** |

`docker` from the Finder `PATH` is "no such program". `/usr/libexec/path_helper` adds `/usr/local/bin` and `/opt/homebrew/bin` (from `/etc/paths.d`) but not what shell start files add (`nvm`, `~/.local/bin`, `~/.orbstack/bin`, Android, Flutter). A login, non-interactive shell (`zsh -lc`) also misses `nvm`. A script with `#!/usr/bin/env node` (`npm`) fails with `env: node: No such file or directory` when the child `PATH` lacks `node`.

## 4. Shims

| Case | What happens |
|---|---|
| `~/.cargo/bin/cargo` with `rust-toolchain.toml` containing `[toolchain] path = "<workspace>/tc"` | **ran the workspace's `tc/bin/cargo`**. The screen would show `~/.cargo/bin/cargo` or `.../rustup`, both outside the workspace. The path must be absolute, which the agent knows. `rustup which cargo` in the same directory prints the workspace file |
| the same with `RUSTUP_TOOLCHAIN=stable` in the environment | the file is ignored, the installed `cargo` runs |
| running the resolved file: `rustup` for `cargo` | prints rustup's own version, not cargo's |
| running the resolved file: `docker-tools` for `/usr/local/bin/docker` (OrbStack) | **`unsupported argv0 "docker-tools"`** |
| running the resolved file of a Python venv's `python` | silently leaves the venv |
| Homebrew links (`gh`, `node`, `pnpm`, `npm`) | link to a versioned file; `npm` is a script whose interpreter comes from the child's `PATH` |
| Apple's `/usr/bin` stubs | run the file under the selected developer directory (`xcrun --find` names it) |
| asdf | `.tool-versions` accepts `path:<dir>` ([docs](https://asdf-vm.com/manage/configuration.html)), so a workspace file can likely point at its own program. Not run |
| mise | picks the version and sets the project's `[env]` by directory, gated by its trust setting ([docs](https://mise.jdx.dev/dev-tools/shims.html)). Not run |

What the screen should show and the process should run:

1. Execute the path **found on `PATH`** (or set `argv[0]` to its name). Never execute the resolved file.
2. Show that path, and the resolved file when it differs. Use the resolved file for the "writable by the sandbox" refusal.
3. A resolved path cannot reveal what a shim will pick. For `rustup` proxies: in the workspace root, ask `rustup which <name>` and refuse a result the sandbox can write (the file can change between the check and the run), or set `RUSTUP_TOOLCHAIN` to the user's default, which is stronger and ignores the project's pin. For asdf and mise shims: show that the program is chosen by files in the working directory.

The same class includes anything that reads the workspace (`make`, `npm run`, Compose files, script phases); the approval text already says this. The `rustup` case differs because CP-14 promises the program itself is not from a writable place.

## 5. Container port from inside the sandbox

S3's profile plus `(allow network-outbound (remote ip "localhost:47117"))`; two containers published on `127.0.0.1:47117` and `127.0.0.1:47118`.

| From inside | Result |
|---|---|
| `127.0.0.1:47117`, `localhost:47117` | **reached** |
| `[::1]:47117` | refused (the port is bound on IPv4 only) |
| port 47118, not listed | refused |
| this Mac's LAN address, port 47117 | refused |
| Docker socket under `~/.orbstack` | refused |
| `*.orb.local` name | does not resolve |

The listener on the host is the `OrbStack` process.

## Commands to rerun

```sh
cd spike/s7            # copy it to a scratch directory first; it writes ws/ and out/ next to itself
mkdir -p ws out
P=/opt/homebrew/bin/python3          # 3.11 or newer
$P -I run.py -- docker compose up -d                 # needs ws/compose.yaml
$P -I run.py -a 6 -- docker compose up               # abort after 6 s
$P -I run.py -a 6 -k -- docker compose up            # kill -9 the trusted process
S7_TREE=1 $P -I run.py -a 12 -- xcodebuild ...       # "session" column
$P -I run.py -- $P -I $PWD/det.py setpgid            # or setsid
```

Inputs:

- `ws/compose.yaml`: project `piecrust-s7`, two `busybox:1.37.0-musl` services running `httpd -f -p 8000`, published on `127.0.0.1:47117` and `:47118`, one named volume.
- `ws/S7.xcodeproj`: one iOS app target (`objectVersion` 77, synchronized folder `S7App`), one script phase that sleeps 400 s when `ws/hang` exists, `ENABLE_USER_SCRIPT_SANDBOXING = NO`.
- Finder `PATH`: a minimal `.app` whose executable writes `$PATH` to a file, opened with `osascript -e 'tell application "Finder" to open POSIX file "..."'`.

Everything created (containers, volume, network, the pulled image, the simulator, the test app) was removed, and OrbStack was stopped again.

## Not tested

- `docker build` and `compose build` (buildx), private registries and credential helpers (a helper is found on `PATH`), Docker Desktop, Colima.
- `xcodebuild` with the default `DerivedData`, `test`, device builds and signing, package resolution, a fresh Xcode that still asks for its licence or components.
- Daemons that call `setsid` in real tools (Gradle, adb, watchers); only a synthetic one.
- `gh pr create` to the end in an empty directory, and Windows `docker` arguments with spaces and quotes (both in the plan's S7 row). The first would post to GitHub; there was no Windows machine.
- asdf, mise, corepack and Yarn's `yarnPath`.
- A GUI app as the parent of the supervisor (only its `PATH` and variable names were read), sleep of the Mac.
