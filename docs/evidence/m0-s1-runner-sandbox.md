# M0 S1: sandbox primitives on standard GitHub-hosted runners

**Result: pass on all four images.** Each can run a sandbox that denies what it should. Only `ubuntu-24.04` needs a system change. Throwaway code, branch `spike/s1-runner-sandbox` (commit `51b06f0`), no PR, `main` and repository settings untouched.

## Runs

| Run | Outcome |
|---|---|
| [51111441265](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51111441265) | All four jobs green. All results below come from here |
| [51111016612](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51111016612) | Linux and macOS green. Windows failed on two harness bugs (see "Traps") |

Jobs: [ubuntu-26.04](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51111441265/job/157832544034) (16 s), [ubuntu-24.04](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51111441265/job/157832543882) (48 s), [macos-26](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51111441265/job/157832543428) (25 s), [windows-2025](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51111441265/job/157832544104) (3 min 7 s).

| Label | OS | Image version |
|---|---|---|
| `ubuntu-26.04` | 26.04.1 LTS, kernel 7.0.0-1024-azure | 20261214.36.1 |
| `ubuntu-24.04` | 24.04.5 LTS, kernel 7.0.0-1018-aws (7.0.0-1020-azure in the first run) | 20261129.29.1 |
| `macos-26` | 26.7.3 (25G342), arm64 | 20261215.0569.1 |
| `windows-2025` | Server 2025 Datacenter, build 26100.34034 (`win25-vs2026`) | 20261213.340.1 |

How to read the tables: "PASS" means the effect was checked from outside the sandbox (a file exists or not, a host listener got the tag or not) with a paired allowed case, plus an unsandboxed control that could do everything. One exception: internet denial (1.1.1.1:443) is judged by the probe's own error, with the control connecting.

## Linux

### State of the unmodified images

| | ubuntu-26.04 | ubuntu-24.04 |
|---|---|---|
| `apparmor_restrict_unprivileged_userns` | 1 | 1 |
| `apparmor_restrict_unprivileged_unconfined` | 1 | 0 |
| `unprivileged_userns_clone` / `max_user_namespaces` | 1 / 58121 | 1 / 58109 |
| `unshare -U -r true` | fails, `Operation not permitted` | fails, same |
| bubblewrap | **0.11.1** (`0.11.1-1ubuntu0.3`), not setuid | **absent** |
| bwrap AppArmor profile | `bwrap-userns-restrict` **already loaded** | none |
| apparmor | `5.0.2-0ubuntu1~26.04.1` | `4.0.1really4.0.1-0ubuntu0.24.04.9` |
| Landlock ABI | 8 | 8 |

### bubblewrap with user, pid and net namespaces

| Step | ubuntu-26.04 | ubuntu-24.04 |
|---|---|---|
| Unmodified | **PASS** | FAIL: no binary |
| `apt-get install bubblewrap`, no profile | not needed | FAIL: `bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted` |
| Plus `bwrap-userns-restrict` loaded | not needed | **PASS** |
| Restriction sysctl afterwards | still 1 | still 1; `unshare -U` for other programs still fails |

The narrowest documented fix on 24.04 (the profile ships in Ubuntu's `apparmor-profiles` package; [Zed documents the same steps](https://zed.dev/docs/preview/ai/sandboxing.md)):

```sh
sudo apt-get install -y --no-install-recommends bubblewrap apparmor-profiles
sudo install -m 0644 /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/
sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict
```

The profile attaches to `/usr/bin/bwrap` only, so a bundled or relocated `bwrap` is not covered. It lets any local user run `bwrap`; processes inside are put in `unpriv_bwrap`, which has `audit deny capability`. Package versions installed were published 2026-09-17/18 (bubblewrap) per Launchpad, well over 7 days old.

### Denials (same on both images)

Root used: `/usr`, `/etc` read-only, `/proc`, `/dev`, tmpfs `/tmp`, the workspace read-write. No home, no `/run`.

| Check | Result |
|---|---|
| Workspace write / read allowed | PASS |
| Write outside workspace has no effect on host; `/etc` write refused | PASS |
| Home secret unreadable (`errno=2`) | PASS |
| Host loopback unreachable (`errno=111`), internet unreachable (`errno=101`) | PASS |
| One way out: host Unix socket bound in, a small Python forwarder on `127.0.0.1:18080` in the netns, `curl` with `http_proxy` reached the host listener (`GET http://origin.invalid/through-proxy`) and got `pong` | PASS |
| Parent SIGKILLed: detached (setsid, double-fork) descendant stops (pid namespace + `--die-with-parent`) | PASS |

`--ro-bind / /` is not enough: with it, and `--unshare-net`, the sandbox still got `HTTP/1.0 200 OK` from `/run/docker.sock` (host root equivalent on these runners). With the private root the socket does not exist. A net namespace does not block path-based Unix sockets.

### Landlock, unprivileged, image unmodified (both images)

| Check | Result |
|---|---|
| Workspace write allowed, write outside and home read denied (`errno=13`) | PASS |
| TCP connect to the one allowed port works, another port refused | PASS |
| UDP | **not blocked**: the datagram reached the host listener |

Landlock is a working layer with no setup, but not a substitute for the netns: UDP gets out, and per the kernel API the TCP rule names a port, not an address (not tested).

## macOS (`macos-26`, unmodified)

`sandbox-exec` with `(deny default)`, `file-read*` minus `$HOME` plus the workspace and probe dirs, `file-write*` on the workspace only, `network-outbound (remote ip "localhost:18111")`.

| Check | Result |
|---|---|
| Workspace write / read allowed | PASS |
| Write outside workspace, home read | PASS (denied, `errno=1`) |
| Allowed loopback port reachable | PASS |
| Other loopback port, internet | PASS (denied, `errno=1`) |
| Detached descendant after the parent is SIGKILLed | **survives** (`ppid=1`, still writing in the workspace) |
| ... write outside, other port | PASS, still denied |
| ... allowed port | still reachable |
| Kill-on-close | **none** |

Control without the sandbox: the same descendant survived, wrote outside and reached the other port.

```
INFO sandboxed: detached descendant pid=1368 ppid=1; its last attempts:
probe write-outside: DENIED errno=1 Operation not permitted
probe net-allowed: ok HTTP/1.1 200 OK
probe net-denied: DENIED errno=1 Operation not permitted
```

Consequence: restrictions persist, processes do not die. A survivor keeps reaching the allowed port, so the proxy must reject a dead session (per-session token or port). This matches CP-08.

## Windows (`windows-2025`, unmodified)

Same results as **administrator** and as a **newly created standard user** (`user_is_admin=False`, started with `Start-Process -Credential`). Launcher and probe: one std-only Rust file.

| | AppContainer (no capabilities) | Write-restricted token | Full restricted token |
|---|---|---|---|
| Starts, workspace read and write | PASS | PASS | PASS |
| Write outside workspace denied | PASS | PASS | PASS |
| Home read denied | **PASS** | FAIL (reads it) | PASS |
| Loopback and internet denied | **PASS** (loopback: connect times out; internet: `os=10013`) | FAIL | FAIL |
| Named pipe to a host listener | PASS | PASS | PASS |
| In-sandbox forwarder: `127.0.0.1:18080` to pipe to host | PASS | works (network is open anyway) | works (same) |

| Kill-on-close (Job Object, launcher terminated) | With job | Without job (control) |
|---|---|---|
| Unsandboxed, AppContainer, write-restricted; both users | descendant **stops** | descendant survives |

`CREATE_BREAKAWAY_FROM_JOB` was refused (`Access is denied`) in every case, including the no-job control, so the runner's own job also forbids it. Full restricted token was not run in the kill test.

**"Network denial except one loopback port": demonstrated in this form.** The AppContainer has no network. A second process inside it listens on a loopback port and relays to a named pipe whose DACL grants the container SID. Needs no administrator. The sandbox therefore reaches exactly one host channel, the pipe.

**A direct host loopback port only: not demonstrated.** `CheckNetIsolation LoopbackExempt -a` opens every loopback port (both 18111 and 18222 reachable, internet still denied). Narrowing that needs a WFP filter, which was not tested. Unexpected: the exemption command also succeeded ("OK.", and took effect) for the standard user; I did not find out why, and did not try it from inside a sandbox.

```
MATRIX [std] appcontainer homeRead=0 homeWrite=0 internet=0 lo18111=0 lo18222=0 pipe=1 ran=1 sibWrite=0 viaForwarder=1 wsRead=1 wsWrite=1
MATRIX [std] appcontainer+loopback-exempt ... lo18111=1 lo18222=1 ...
KILL [std] appcontainer job descendant_running_before=True running_after_launcher_killed=False breakaway: refused (Access is denied. (os error 5))
KILL [std] appcontainer nojob descendant_running_before=True running_after_launcher_killed=True
```

**Process Security Environment: not usable on this image.** `processmodel.dll` does not load (`os error 126`), so there is no `CreateProcessSecurityEnvironment`. [Zed's docs](https://zed.dev/docs/preview/ai/sandboxing.md) require Windows 11 24H2+ with recent updates, and Zed's own CI checks for the export on the hosted `windows-11-arm` runner ([workflow](https://github.com/zed-industries/zed/blob/main/.github/workflows/run_tests.yml), `run_sandbox_tests_windows_arm`). I did not run that label.

Traps found while building the harness, relevant to S3:
- `icacls` refuses to grant a SID that maps to no account. Use `Set-Acl` / the security API.
- An AppContainer cannot open `NUL`, so spawning a child with `Stdio::null()` fails with `os error 5`.
- The container needs an ACL entry on the workspace and on the executable's directory (here `ALL APPLICATION PACKAGES` read+execute).

## Required CI job per OS

| Job | Setup | Note |
|---|---|---|
| `ubuntu-26.04` | none | `bwrap` and its profile are in the image. Preflight must fail, not skip, if that changes |
| `macos-26` | none | Test "survivor is still confined", not "survivor is dead" |
| `windows-2025` | none for AppContainer + Job Object | Keep the standard-user leg; it can create its own AppContainer profile. No PSEC on this image |
| `ubuntu-24.04` enforcement (if wanted) | the three commands above | Narrow profile, sysctl untouched |
| `sandbox-linux-restricted` (`ubuntu-24.04`) | **change the plan** | As written ("settings unchanged") the stock image has no `bwrap`, so it only tests "bwrap missing". To test the AppArmor refusal that a real user hits, the job must `apt-get install bubblewrap` without the profile |

The master plan's M0 failure branch ("choose another required CI method") is not triggered for any OS.

## How to rerun

```sh
gh run rerun 51111441265 -R HyeokjaeChoi/PieCrust      # same commit, needs Actions logs retention
git fetch origin spike/s1-runner-sandbox                # or push any commit to that branch
```

Files on the branch: `.github/workflows/s1-spike.yml`, `spike/s1/{linux.sh,macos.sh,win.ps1,winbox.rs,probe.py,landlock.py,lib.sh}`. Workflow: `permissions: contents: read`, `actions/checkout` pinned to `3d3c42e5aac5ba805825da76410c181273ba90b1` (v7.0.1), `persist-credentials: false`, no secrets, 15 min timeout. `macos.sh` also runs on a developer Mac (tried on macOS 27.2.1, all PASS). Delete the branch once the ADR is written.

## Not tested

- Real desktops: Windows 11, desktop Ubuntu, a physical Mac other than the one above. `ubuntu-*-arm`, `windows-11-arm`, Intel macOS, WSL2.
- Whether pi or Node runs inside any of these profiles (S3). The probes are Python or a native Rust exe; the macOS profile will likely need more allowances.
- Escape through outside services: launchd / `open` / Mach on macOS; WMI, scheduled tasks, COM, window messages on Windows. D-Bus on Linux beyond the socket being absent.
- UDP and DNS on macOS and Windows. Windows named pipes other than ours.
- Whether a host process or another sandbox can connect to the Windows in-container forwarder port.
- WFP filtering, firewall rules, PSEC.
- seccomp.
