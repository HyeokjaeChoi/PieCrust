# PieCrust v1 master plan

Written 2026-12-23. It received two independent reviews, whose results are included. All of the owner's decisions are made, and the owner's remaining tasks are in the list in section 8.

How to read: a sentence with a link is a confirmed fact. **(inference)** is a judgment drawn from facts, **(unconfirmed)** is something not run. **(confirmed locally)** was confirmed with a small example on macOS while writing or reviewing this plan. An unmarked "does" or "keeps" is a decision of this plan. Terms follow [GLOSSARY.md](../GLOSSARY.md), with one added. The **session process** is the PieCrust process that holds the boundary manager, the proxy and the session state.

## 1. Scope of v1 and the owner's decisions

**This is v1.** A ratatui TUI and a rune GUI are attached to pi running inside a sandbox. In both UIs, one cycle of a coding conversation (prompt → streamed answer → approval → execution → result shown) works on macOS, Linux and Windows. Both UIs have a session list and a diff screen. The users are the owner and acquaintances, and they build from source.

**This is not v1.** No harness of our own, no pi fork, no multiple agents, no model routing, no installer, no binary distribution. For the harness layer, only a place to put it and one first feature are made.

**There are three processes.** The harness (pi) was a separate process from the UI from the start. D-2 divides the UI and the boundary manager outside the sandbox.

| Process | What it does | Sandbox |
|---|---|---|
| UI (TUI or GUI) | drawing and input | outside |
| Session process | starting the sandbox, policy, approvals, proxy, keys, running approved host commands | outside |
| Harness | pi, extensions, MCP servers, commands that the agent runs | inside |

**Decided earlier.** Nothing inside the sandbox is trusted ([ADR 0001](adr/0001-whole-harness-in-sandbox.md)). pi is the npm release pinned to an exact version, and only one Rust module knows pi RPC ([ADR 0002](adr/0002-pi-from-npm-as-harness.md)). The sandbox itself worked on four CI images (S1, section 8.1). S3 checks whether pi runs inside it ([#14](https://github.com/HyeokjaeChoi/PieCrust/issues/14)).

**The owner's decisions**

| # | Question | Decision | What is lost |
|---|---|---|---|
| D-1 | What fills "TLA+ and the like" | **Quint.** The specification is model-checked, and the execution sequences it produces are replayed on the real Rust state machine | One more language to maintain. The Rust code is checked only on the replayed sequences (section 4.2) |
| D-2 | Are the UI and the boundary manager divided | Yes. One session process per session, and the TUI and GUI attach to it. There is no resident daemon ([ADR 0003](adr/0003-session-process.md)) | More protocol, authentication and lifetime management (section 2.6) |
| D-3 | Where is the agent's work done | The whole harness runs inside. Three things go out, each approved one by one: one push held by the proxy, a new domain for this session, one host command (Docker, iOS simulator and so on; not remembered) ([ADR 0004](adr/0004-boundary-crossings.md)) | **An approved host command runs with all the rights of the user's account.** It means trusting the workspace files that the command reads too (section 2.7). The nuisance of asking every time. A new write path or loopback port needs editing the policy file and resuming |
| D-4 | When the effort exceeds its limit | Stop and ask the owner. **Nothing is cut without the owner.** The limit per milestone applies from when the owner writes it down | The order of cuts decided in advance |
| D-5 | If native isolation on Windows fails in M0 | **It failed. Windows is supported through WSL2** ([ADR 0009](adr/0009-sandbox-per-os.md)) | A native Windows GUI. The whole app runs as the Linux build inside WSL, and the quality of Korean input is unknown |
| D-6 | Is the agent given a separate GitHub account | No. Instead, agents do not merge a PR that changes gate files | This rule is a promise, not enforced (section 6.3) |
| D-7 | Is v1 cut down | No. The session list (M2b, M5), the diff screen (M2b, M5), scheduled tests with a real model (M2b) and automation of rune upgrade PRs (M5) are all included | The milestones get bigger |

An FSD slice is not a crate but a module inside an app crate. The license is `MIT OR Apache-2.0` ([MIT](../LICENSE-MIT), [Apache](../LICENSE-APACHE)).

**Where the requirements are met**

| Owner's requirement | Where it is met | What proves it done |
|---|---|---|
| 1. Monorepo, separated packages, modules per feature | section 2 | `arch-check.mjs` and Biome fail a dependency that does not fit |
| 2. Strong local gate | section 5 | tests of `gate.sh` and the hooks themselves |
| 3. Strong CI/CD gate | section 6 | the required check `ci-required`, a weekly build from a new clone. The owner reads a PR that changes the gate itself |
| 4. No useless tests, critical path first | section 3 | the list of required tests and the naming rule, mutation results |
| 5. Mutation, TLA+ family | section 4 | cargo-mutants, model checking and replay of the Quint specification |
| 6. Performance and idiomatic Rust | section 7 | the lint table, the list where `unsafe` is allowed, budgets made from measurements |

## 2. Structure

### 2.1 Directories

```text
PieCrust/
├── Cargo.toml                 # virtual manifest: crates/*, apps/*
├── Cargo.lock  rust-toolchain.toml  rustfmt.toml  clippy.toml  deny.toml
├── package.json  pnpm-workspace.yaml  pnpm-lock.yaml  biome.json
├── .cargo/{config.toml, mutants.toml}      .config/nextest.toml
├── crates/                    # the parts that do not know the UI. ordinary feature modules
│   ├── policy/                #   path/ domain/ llm/ git/ push/ host_command/ launch/ approval/ recovery/ display/  pure
│   ├── core/                  #   session/ transcript/ diff/ approval/              pure
│   ├── pi/                    #   frame/ rpc/(private) translate/                   pure
│   ├── protocol/              #   messages between UI and session process, version  pure
│   ├── sandbox/               #   macos/ linux/ windows/  (cfg modules)  process_tree/
│   ├── proxy/                 #   llm/ domain/ git/ host_command/
│   ├── boundary/              #   launch/ approvals/ journal/ host_command/ index/
│   ├── session/               #   the session process. executable piecrust-session
│   ├── client/                #   connection and session process start shared by both apps
│   └── testkit/               #   development only: fake model server and git server, probe, allocation counter
├── apps/                      # front-end layers. Feature-Sliced Design
│   ├── tui/src/{main.rs, app/, pages/, features/, shared/}      # ratatui
│   └── gui/src/{main.rs, app/, pages/, features/, shared/}      # rune
├── packages/
│   └── pi-extension/          # harness layer. TypeScript, ordinary feature modules
│       └── src/{index.ts, features/host-command/}
├── specs/                     # Quint specifications: approval protocol, cost limit, undo
├── scripts/                   # gate.sh  check-repo-rules.sh  arch-check.mjs  mutation-floor.mjs
├── .githooks/  .claude/  .github/workflows/
└── docs/{master-plan.md, adr/, critical-paths.md, evidence/}
```

A directory is created in the milestone in which code to go into it appears.

### 2.2 Crates and packages

There are three reasons to make a separate crate: something must be kept from being seen, it must hold a dangerous dependency alone, or it is a pure core to be tested and mutated separately. The rest are modules.

| Package | Responsibility | Allowed internal dependencies | External dependencies used only here | `unsafe` | async |
|---|---|---|---|---|---|
| `piecrust-policy` | every safety judgment: interpreting paths, domains, LLM, git and host command requests, launch, the approval state machine, recovery after a crash, conversion for display | none | | forbidden | forbidden |
| `piecrust-core` | session state that the screen needs: transcript, turn, diff, a copy of the pending approval (without authority) | `policy` | | forbidden | forbidden |
| `piecrust-pi` | converts between pi RPC bytes and core's events and commands. Does no I/O | `core` | | forbidden | forbidden |
| `piecrust-protocol` | types and version exchanged between the UI and the session process | `core` | | forbidden | forbidden |
| `piecrust-sandbox` | starts the sandbox and approved host commands and ends the process tree. Hardens its own process | `policy` | OS FFI crate | **allowed** | |
| `piecrust-proxy` | domain allow list, LLM key and git credentials, holding requests that wait for approval | `policy` | HTTP and TLS client | forbidden | allowed |
| `piecrust-boundary` | session start, approvals, approval records, preparing host commands, session index | `policy`, `sandbox`, `proxy` | | forbidden | allowed |
| `piecrust-session` | connects pi, core and boundary and accepts UI connections | `core`, `pi`, `protocol`, `boundary`, `policy`, `sandbox` | | forbidden | allowed |
| `piecrust-client` | finds or starts the session process and hands the connection to the app as `std` channels | `core`, `protocol` | | forbidden | allowed |
| `piecrust-tui` | terminal screen and input | `core`, `client` | `ratatui`, `crossterm` | forbidden | forbidden |
| `piecrust-gui` | GUI screen and input | `core`, `client` | `rune`, `rune-kit` | forbidden | forbidden |
| `piecrust-testkit` | test tools. Used only as a dev-dependency | none | | allocation counter only | allowed |
| `@piecrust/pi-extension` | harness layer. The only place that pins the pi version | none | pi | not applicable | not applicable |

- **The UI executables do not link `boundary`, `proxy`, `sandbox`, `session` or `pi`.** `arch-check.mjs` checks indirect dependencies too.
- `tokio` is used by `proxy`, `boundary`, `session`, `client` and `testkit`. A UI receives only the changed parts through `std` channels and a wake-up signal. rune can receive them that way without tokio too ([rune README](https://github.com/anomalyco/rune/blob/c91e65b0112133d62a8942afdbf3c16e0aa0daa8/crates/rune/README.md)).
- `policy` **receives already resolved paths as values.** Resolving symlinks and opening files is done by the crate that opens the file. Path rules per OS are chosen with a `PathFlavor` value, not with `cfg`. So mutation on Linux tests the rules of all three OSes.
- The LLM request, the front part of the push request (pkt-line) and the host command request are untrusted bytes. The code that reads them lives in `policy` as pure functions, where bytes go in and a judgment comes out, and is the target of property tests and mutation.
- `sandbox` does not implement it directly but starts from launching the OS's tool: macOS `sandbox-exec` (Seatbelt), Linux `bwrap` and seccomp ([#3](https://github.com/HyeokjaeChoi/PieCrust/issues/3)). Windows uses the Linux build on WSL2, and the native build refuses to start ([ADR 0009](adr/0009-sandbox-per-os.md)). Only one OS implementation is compiled at a time, so there is no trait. No `common` or `utils` crate is made.
- **The way from the sandbox to the proxy differs per OS** (S1). On macOS, Seatbelt opens only one loopback port. Linux uses a network namespace, so the host's loopback is not visible, and one Unix socket is put in. On Linux, the first process inside the sandbox (`piecrust-inside`) joins a loopback port to that passage.
- On Linux the host's `/` is not put in whole; only the needed directories are put in read-only. A network namespace does not block Unix sockets on file paths, and a setup that put `/` in read-only reached `/run/docker.sock` (S1).

### 2.3 Rules and how they are enforced

| Rule | Means of enforcement |
|---|---|
| No internal dependency that is not in the table. `testkit` only as a dev-dependency | the allow list of `arch-check.mjs`. It reads normal, build and dev dependencies from `cargo metadata` |
| Places of external crates: `rune`, `ratatui` and the HTTP client in one place, `tokio` in the places written above | the owner list of `arch-check.mjs` |
| Pure crates (`policy`, `core`, `pi`, `protocol`) use only external crates on the allow list | `arch-check.mjs`. A deny list alone cannot block nondeterminism that comes through `rand` or `chrono` |
| Pure crates do not use files, network, processes or the clock | `disallowed-methods` and `disallowed-types` of each crate's `clippy.toml`. This file **replaces** the root file, so the root entries are copied and `check-repo-rules.sh` finds missing ones. Changing only this file makes the cache give a stale pass, so `gate.sh` empties that crate with `cargo clean -p` |
| The two apps do not open files or the network directly | the same way. What is blocked is `std::fs` and `std::net`; I/O done by dependencies is watched by the CP-10 tests |
| pi RPC types do not leave `piecrust-pi` | `pub(crate)`, and only `session` depends on `pi` |
| Processes are created in only two places: `sandbox` (the sandbox, approved host commands and their watcher process) and `client` (the session process and `--list`) | `disallowed-methods` in the root `clippy.toml`. The two crates open it with an `#[expect]` that states the reason |
| The function that starts a host command takes only `Approved<HostCommand>` | types. Only the approval module makes that value |
| `unsafe` only in `sandbox` and `testkit` | `deny` for the workspace, `#![forbid(unsafe_code)]` in the other crates, a repo rule |
| Untrusted text that reaches the UI goes through conversion | the `DisplayText` type that only `policy::display` can make. It goes through again when read from the protocol. Approval fields are not converted but refused (section 2.7) |
| Slice internals are private | rustc, `arch-check.mjs` (directly importing a slice's segment, or opening it with `pub(crate) mod`) |
| A layer does not import the layer above or a neighboring slice | `arch-check.mjs` |
| Features of the extension do not import each other. No importing pi's internal paths | Biome `noRestrictedImports` |
| git dependencies only as a `rev` of an allowed source | cargo-deny `sources` |

`arch-check.mjs` starts as a Node script of about 50 lines. **It fails if the number of files checked is 0.** It does not see paths made by macros or `#[path]`. A draft is attached to the M1a ticket.

### 2.4 Modules of `tui`, `gui` and `pi-extension`

FSD does not have to use every layer ([layers](https://fsd.how/docs/reference/layers/)). We found no public example applied to Rust, and the following is this project's variant.

| FSD | In PieCrust |
|---|---|
| layers | the top modules `app`, `pages`, `features`, `shared` of an app crate. `widgets` is added when two pages use the same piece |
| slice, segment | `pages::{chat, sessions, diff}`, `features::approval`. The private modules `ui`, `model` inside them |
| public API | what a slice's `mod.rs` exports with `pub(crate) use` |
| `entities`, business `model`, `shared/api` | not kept in the apps. The first two are `piecrust-core`, the last is the handle of `piecrust-client` |

- An app slice's `model` holds only screen state such as scroll, focus and input being written. Key dispatch and overlays belong to `app`. An approval appears on top of any page, so it is a feature from the start.
- The two UIs share `core`'s data and do not share widgets, line wrapping, colors or key layouts. The dependency check blocks it.
- `crates/` are ordinary feature modules, and the same thing, such as `approval`, has the same name everywhere.
- **The session list** shows the index of `boundary::index`: session ID, workspace, time, the beginning of the first prompt the user wrote. Session files written by the sandbox are not opened to make the list. Apps do not open files, so `piecrust-session --list` reads it for them. Choosing one attaches to a running session and resumes an ended one.
- **Renaming, deleting and searching kept sessions** (M7) need no connection, so they are not in the UI protocol. Each UI's `client` starts `piecrust-session --kept` and gives it one request (`protocol::kept`). The name is kept in the index, that is, outside the sandbox. Deleting is done while holding the session's lock, so a running session is refused, and the folder is renamed first and then removed, so if it dies in the middle the next start finishes removing it. Commits that could not come out are counted with the confined git and reported first. Search reads not pi's records but the conversation (`view.json`) that the session process left outside the sandbox. Its content comes from inside and is not trusted. There is a limit on size per file and on time for the whole, and sessions that were not fully looked through are reported with their number. There is no index: with 400 sessions and 168MB it took 0.2 to 1.6 seconds (2026-12-24, release build).
- The content of the **diff screen** comes out of the sandbox. It is the diff that pi's edit tool returns ([edit.ts](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/src/core/tools/edit.ts)) and `git diff` run with pi RPC's `bash`. With `excludeFromContext` on, the result does not go to the model ([rpc-commands.md](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/rpc-commands.md)). It is untrusted text, so it is not shown as grounds for an approval.
- **Harness layer.** A new feature goes in `src/features/<name>/` and exports only one registration function. Only `index.ts` calls that function. This is the recommendation of [#11](https://github.com/HyeokjaeChoi/PieCrust/issues/11). The first feature is `host-command`, which gives the model a host command tool. It does not judge. What the model must know is put in with pi's `--append-system-prompt`: the allowed repositories and domains, that a push waiting for approval needs a long timeout, the git commands that fail (section 2.7), how to use `gh`.

**How to add a panel** (M7). Each track keeps its own module and adds only one line each to shared files. There are three places.

| What is to be shown | Place | Lines to add |
|---|---|---|
| what is found out or done outside (policy, git, files) | a module in `protocol` with one type. The work is a module of `boundary` or `session` | one arm each in the variants of `Ask` and `Found`, `Found::failed` and `find` in `session/src/asks.rs` |
| what pi says (model, cost, compaction) | `Report` in `core/src/status.rs`; pi's words in `pi/src/status.rs` | a variant of `Report`, one arm each in `Status::take` and `pi` |
| what a feature of the extension knows (to-dos, jobs inside) | `src/features/<name>/` says it with `ctx.ui.setStatus(key, text)` and the screen reads it with `Status::note(key)` | the call in `index.ts`, `EXTENSION_FILES` in `boundary/src/macos.rs` |

- `Ask` runs outside the session loop, so even a long one does not block the conversation. Asking the same thing again while the answer is being made makes it once more. When a message is added, a line is also added to the example files (`protocol/messages/`).
- A type to be shown on screen states **where the value came from** with `core::Sourced`: confirmed outside the sandbox (`Outside`) or from inside (`Inside`). What came from inside is read as `Text`, so its length is limited and it is cleaned, and it is not used as grounds for an approval.
- TUI: `pages/<name>` implements `Overlay` and exports `ENTRY`. One line in `MENU` of `app/menu.rs`. Name, command, key and help come from there. The key is Ctrl and one letter, and a test fails if it collides with the approval's Ctrl+Y, Ctrl+N or Ctrl+X.
- GUI: the screen of `pages/<name>`, and the `PANEL` of `app/panels/<name>.rs` that connects it to the app. One line each in `PANELS` of `app/panels.rs`, `Beside` and `Beside::arrived`. The header line and source sentence are drawn by `shared/panel.rs`.
- What is in `MENU` and `PANELS` appears in the slash menu by itself. Both UIs share `client::slash` for the search rules. In the GUI, commands that are not panels are in `app/commands.rs`.
- An approval appears on top of any panel, and meanwhile no other key is heard.

### 2.5 Pure state machines

Every judgment is kept in synchronous functions without side effects.

```rust
// piecrust-policy::approval : the only state machine that has authority
pub fn step(state: &mut Approvals, event: ApprovalEvent) -> Vec<ApprovalEffect>;
// piecrust-core : screen state. The session process and each UI run the same function with the same events
pub fn step(state: &mut Session, event: Event) -> Vec<Effect>;
```

- The state is an `enum`, not a bundle of bools and `Option`s. An answer that comes late to a request already finished does nothing. With two UIs, the first answer winning also follows from this one rule.
- The asynchronous outer layer only executes the effects it gets back. The launch judgment and the recovery judgment are also functions of `policy`. The outer layer passes in observed values and follows the answer.
- The session process makes request IDs, and the `Action` stored under an ID does not change. The ID includes a value drawn anew each time the process comes up. With only a counter, a late answer sent to a request from before a restart could approve a new request with the same number. v1 has three `Action`s.

| `Action` | Stored values | Execution | Scope of the approval |
|---|---|---|---|
| push | repository, branch, previous SHA, new SHA, size of the pack being uploaded | writes a new request with these values and sends the received pack attached | once |
| domain | host | adds it to this session's allow list | this session |
| host command | absolute path of the found program, argument list, working directory (root or an empty directory) | runs it outside the sandbox | once |

- A function that executes takes only `Approved<Action>`. Only the approval module can make it, and it cannot be cloned, so it is used once.
- The state uses only data structures with a fixed order, because it is compared with the state of the specification.

### 2.6 Processes and the trust boundary

```text
trusted (user's rights)
  piecrust-tui ──┐  Unix socket or named pipe, user only
  piecrust-gui ──┴─► piecrust-session (one per session)
                      core state, boundary, policy, approval records
                      approved host commands ──► docker, xcrun ... (no isolation)
                      proxy: checks the session token, LLM key per maker, git credentials, domains
                      GitHub API for pull requests and CI, only on the user's press
        │ stdin/stdout/stderr all pipes              ▲ network: proxy, loopback ports written in the policy
────────┼───────────────── sandbox boundary ─────────┼────────────
        ▼                                             │
not trusted: one sandbox per session
  pi --mode rpc + pi-extension + third-party extensions + MCP servers + commands including git
  writes: workspace, session records    read-only: injected settings
```

Why they are divided and what it costs is in [ADR 0003](adr/0003-session-process.md). Line wrapping and scrolling are all in the UI.

**What dividing still does not prevent.** The UI still runs outside the sandbox with the user's rights. If it is compromised through a memory defect in font, Markdown or GPU code, the attacker reaches the user's files and can press approvals in the user's place. So there are limits on input size and rune's `default-features = false`, and **untrusted content is kept from causing I/O in the UI.** Images are not fetched, and a link is opened only after its full address has been confirmed, and only http(s). If in M5 the GUI dies by a signal while replaying hostile records, or a memory safety vulnerability is reported in a GUI dependency, the matter of confining the UI is opened.

**Connection**

- **Messages.** JSON with the length in front, with a limit. When a UI attaches, the whole `Session` is sent split into several frames, followed by numbered events. The UI updates its copy with the same `core::step`, and if a number is missing it receives the whole again. A UI that does not read is disconnected at the limit, and a UI that has stopped and not answered for 1 minute is disconnected then. A disconnected UI, when it runs again, attaches by itself if there is a session process, and says it has ended if there is not.
- **Version.** The greeting message carries the protocol number and build ID (commit, whether modified, hash of the `piecrust-session` executable). If they differ, the UI offers `세션을 끝내고 다시 시작` ("end the session and start again"). Otherwise the old boundary manager would quietly run even after a rebuild. The format of the greeting and end messages does not change even when the version goes up. A test comparing with committed example messages catches a change made without raising the number.
- **Authentication.** The socket is put in a directory that only the user can enter, and the peer's user ID is checked.
- **The sandbox runs as the same user too.** The user ID does not tell them apart. The sandbox rules block connecting to the socket, and in addition a random token from the same directory must be given. Linux abstract sockets are not used.

**Lifetime**

- The UI starts the `piecrust-session` next to it as a process detached from the UI. If there is none, it tells the build command and ends. `cargo run -p piecrust-tui` does not build it (confirmed locally), so the README has the whole workspace built first.
- **Start order**: lock, delete leftover socket and token, write token, bind, listen. A client trusts leftover files only while the lock is held. One that did not get the lock waits only a set time for the socket to appear and attaches. **End order**: new connections are closed first, and if no UI is attached even after that, it ends. A UI that comes then waits for the lock to be released and starts anew. When the process dies, the lock is released.
- The lock is per session. Two sessions can be opened in one workspace, and the start screen says so.
- **When the last UI leaves**, the turn in progress runs to the end and no new turn starts. A pending approval stays until its original expiry time and a returning UI can answer it; once expired, it is a refusal. When both are over, the session process ends too. There is a limit on time run without a UI, and beyond it the run is stopped. `세션 종료` ("end session") stops and ends at once.
- **With two UIs**, both see the same state and can send prompts, stops and approvals. For approvals the first valid answer wins and both UIs show the result. Prompts are handled in the order the session process received them, and those that arrive while a turn runs are queued with pi's `followUp` ([rpc-commands.md](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/rpc-commands.md)).

**What the session process must keep**

- **The sandbox's environment.** Environment variables are not inherited but made from an allow list. It starts without a controlling terminal or console. stderr is also received through a pipe and goes through `policy::display`.
- **File locations.** Settings are made in a new directory per session and shown read-only. Approval records, index, lock and policy file are kept in the user's settings location that the sandbox cannot reach. The socket and token are kept in a short user-only directory directly under home. macOS accepts socket paths of only up to 104 bytes, and a long name under the settings location did not fit (confirmed locally). The length is checked at start. Files in places the sandbox can write are opened relative to a handle, and symlinks are not followed.
- **proxy.** The fake key that pi holds is a random token made per session. It is given not as a run argument but through an injected settings file. The proxy checks the token and `Host`, and **makes the request to the remote anew.** It carries over only the set method and path and the headers on the allow list, and attaches the real key. It does not follow redirects. This is because **using** the key through the proxy does the same harm even without stealing the key (inference).
- **Model makers.** Who can be sent to is set by a table outside (`policy::makers`). Inside, one calls only a name as `/llm/<maker>/…`, and host, path and the key's header are constants of the table. Only a maker whose model the user chose in that session is opened, and only then is that maker's key read. The model that pi says opens nothing ([ADR 0019](adr/0019-model-makers.md)).
- **The body of an LLM request.** The Anthropic API connects outside on the requester's behalf: server tools such as web fetch and the MCP connector ([tool list](https://platform.claude.com/docs/en/agents-and-tools/tool-use/tool-reference)), images and PDFs given as URLs ([images](https://platform.claude.com/docs/en/build-with-claude/vision), [PDF](https://platform.claude.com/docs/en/build-with-claude/pdf-support)). Left as it is, code inside sends the workspace's content out without approval. So `policy::llm` interprets the body once within a limit and passes **only the top-level fields, content blocks, source kinds and `anthropic-beta` values that pi actually sends.** Only user-defined tool definitions are accepted. Definitions come not only in `tools` but also as `tool_addition` inside messages ([docs](https://platform.claude.com/docs/en/build-with-claude/mid-conversation-system-messages)), and pi uses that way too ([code](https://github.com/earendil-works/pi/blob/v1.10.0/packages/ai/src/api/anthropic-messages.ts)), so both are looked at. Duplicate keys are refused. The list was made by recording the requests that pi 1.10.0 sent for six models ([S4](evidence/m0-s4-approvals-push-llm.md)), and is made again every time pi is upgraded. Only model names in the table are accepted, and whether every model that pi lets one choose passes is tested with the real pi. **Web search does not go this way.** Only in a session where the user turned it on, a new request is made outside with one search query that came from inside ([ADR 0020](adr/0020-web-search.md)).
- **Self-protection.** Starting is refused if the PieCrust executable or the copy of pi is inside the workspace. When fixing PieCrust, one built from another clone is used. Core dumps and debugger attachment are blocked and environment variables used for injection (`LD_*`, `DYLD_*`) are removed.

### 2.7 What is done inside, and what goes out with approval

Why it is set up this way is in [ADR 0004](adr/0004-boundary-crossings.md).

**The three `Action`s go the same way.** The extension also requests from the proxy, not through pi's dialog. Asking with a dialog, a stop by the user could not be known outside, and the approved command ran anyway ([S4](evidence/m0-s4-approvals-push-llm.md)). While waiting, the proxy sends one byte every minute. Otherwise Node gives up at 302 seconds. All of pi's output can be forged, so it is not accepted as an approval. When a request from inside reaches the proxy, the session token is checked, `policy` interprets it, the ID and `Action` are stored, and the UI shows every field without cutting. Once approved, the intent is recorded on disk and then executed. Refusal, expiry, interpretation failure and stop all end on the side of not executing. For push and host commands this also holds when the requester's connection is cut. If it dies after starting and before hearing the result, it is "result unknown" and is not done again. When the same `Action` is requested again, the screen says so. Only one is shown on screen at a time, and when the queue is full it is refused. There is a fixed mark that distinguishes it from a dialog raised by an extension, and `거부하고 세션 중지` ("refuse and stop the session").

**Approval fields are refused rather than altered for display.** If even one field would have its value changed by the conversion for display, interpretation fails. That way what is seen and what is executed are the same. The one exception is a line break in a host command argument. It is needed for PR bodies, and continuation lines are marked so that they do not look like two arguments. Empty strings and leading and trailing spaces are drawn visibly too. A host is stored and shown only in lowercase ASCII. A domain using look-alike letters shows up in its `xn--` form.

**git push**

1. The agent pushes inside as usual. The injected git settings change the addresses of allowed repositories to the loopback proxy. Even if the settings are removed, the sandbox blocks the way of going out directly. git inside uses a directory only for the session, and the session process writes `origin` and upstream from the policy's repository list. The host's URL may hold a token, so it is not carried over. Before showing the push on screen, new commits are taken out into the user's repository (end of section 2.7). Only then can the user look with `git log` and `git diff` before approving.
2. The proxy attaches credentials only to **repositories allowed for this session**. The same for fetch. Otherwise the owner's other private repositories could be read. If the server stores objects shared between forks, git's server gives out objects of neighboring repositories too to a request that knows the ID (confirmed locally). So `.have` lines with neighbors' IDs are removed from the remote's answer, and a fetch can ask only for **IDs that this repository announced in this session**. The repository list is in the policy file and read at session start, and v1 accepts only `github.com`. For a new workspace the start screen asks. The workspace's git settings are untrusted, so it is not filled from them.
3. The proxy accepts only four paths (the two services of `info/refs`, `git-upload-pack`, `git-receive-pack`). From the front of a push request it reads only the command list, within a limit. It accepts only a command that creates or moves one branch, and refuses deletion, tags, two or more commands, `push-options` and `push-cert`, capabilities not on the list and unknown formats. A branch with characters that a shell would interpret in its name is refused too. The empty check request `0000` that comes before a large push is handled separately as "0 commands". For the pack, the header and size (up to 2 GiB) are watched while receiving, and it asks only once the checksum at the end matches too. The remote is not connected yet.
4. Once approved, the proxy makes the request to the remote anew. The headers are a fixed list, the command list is **written anew with the approved values**, and after it the very pack whose size was counted is attached. Passing on what was received as it is would leave room for the remote to read the body's boundaries or compression differently. `Transfer-Encoding` accepts only the single `chunked`, and gzip only a single member. A `Content-Length` that comes with `chunked` is discarded first by the HTTP library so it cannot be refused ([record](evidence/m3-push-proxy.md)), but the body is decoded only once and the outgoing request is made anew, so it is not read two ways. If the object of the new SHA is not in the pack, git's server accepts it only when it already has it. GitHub was not looked at.
5. The proxy reads the remote's report and settles it as one of success, refusal or unknown. Only a report of the set shape is success, and what the remote says to people is not used for the result. For git, the result is written anew in the format git asked for. **A push once sent is not sent again.** The server refuses the same push only while the branch is not at the previous SHA. If it comes back, it is performed again (confirmed locally).

**The screen does not vouch for the content of commits.** The remote enforces repository, branch and previous SHA, but a person cannot look at the new SHA and judge. So the screen always has `PieCrust는 이 커밋의 내용을 확인하지 않았습니다` ("PieCrust has not checked the content of this commit"). The pack may also hold files or history unrelated to this commit. git's server keeps them even after rejecting the push and gives them out to a request that knows the ID (confirmed locally). So next to the size there is `이 커밋과 상관없는 데이터도 올라갈 수 있고, 거부된 뒤에도 원격에 남을 수 있습니다` ("data unrelated to this commit may also be uploaded, and may stay on the remote even after rejection"). For a commit that changes `.github/workflows`, a push alone can run a workflow holding the repository's secrets (inference). For the git token we recommend one narrowed to repositories and **without the Workflows permission**. Whether GitHub rejects such a push is looked at in S4 (unconfirmed).

**The proxy cannot detect a force push.** The request has the same shape as an ordinary push (confirmed locally). So we do not promise to block it. The screen of a push that moves an existing branch always has `기존 커밋이 사라질 수 있습니다` ("existing commits may disappear") as the first warning, and the previous SHA is recorded. A branch that must be protected is protected by branch protection on the remote. An administrator's token may get past that protection, depending on settings (unconfirmed).

**What narrowing fetch makes impossible.** A fetch that gives only a commit ID, some submodules pinned to a commit that is not the tip of a branch or tag, and partial clone using `--filter`. A new partial clone receives everything, and an existing one cannot receive the missing files. git shows the reason.

**What was confirmed** ([S4](evidence/m0-s4-approvals-push-llm.md)). GitHub accepted a push that was held for 420 seconds and then approved, and locally up to 1800 seconds worked. The remote is connected **after** approval. GitHub cuts off an upload that only starts and then stops at 10 seconds. A refusal is done with HTTP 200 and git's `ng` response. With 403 the user does not see the reason.

**Pull requests and CI.** These are no `Action`, because nothing inside asks for them. The user opens a pull request for a pushed branch from a form, and the session process sends GitHub's API one of eight fixed requests. No route of the proxy leads there ([ADR 0023](adr/0023-pull-requests.md), CP-33).

**Host commands**

1. A request is a program name and a list of arguments. Neither a shell string nor a program path is accepted.
2. The session process finds the program **in the host's `PATH`**. Relative paths, empty entries and directories that the sandbox can write are skipped, and it is refused even if the real location of the found file is such a place. **Execution uses the found path.** Running the path with symlinks resolved breaks programs that choose their behavior by looking at their name (rustup's `cargo`, OrbStack's `docker`) ([S7](evidence/m0-s7-host-commands.md)). The `PATH` given to the command's children is this filtered list too. Shims of rustup, asdf and mise can choose another program, and the workspace's `rust-toolchain.toml` can make them point to a program inside. This cannot be prevented. When the GUI is started from Finder, `PATH` has only four places such as `/usr/bin`, so it is read once from the login shell (inference).
3. The working directory is one of two: the root of the workspace, or an empty directory that the session process newly makes outside the sandbox for each run. A subdirectory could be changed into a symlink after approval, so it is not accepted.
4. The screen shows all of these: the found path, the path of the real file if it differs, the arguments one per line, the working directory.
5. An approval is **one execution of that stored `Action`**. It is not remembered and there is no "always allow".
6. It is started with environment variables from an allow list, empty stdin and no controlling terminal. Output is cut at a limit and treated as untrusted text. It runs in its own session (`setsid`) and ends together when stopped or when the session ends. Ending only one process group left `xcodebuild`'s script, so signals are sent to every group of that session.

**What an approval means is written on the screen as it is.** `이 명령은 샌드박스 밖에서 사용자 계정의 모든 권한으로 실행됩니다. 이 명령이 읽는 워크스페이스 파일은 에이전트가 썼을 수 있고, 실행 중에도 바뀔 수 있습니다.` ("This command runs outside the sandbox with all the rights of your user account. The workspace files that this command reads may have been written by the agent, and may change while it runs.") Reading the command line alone does not tell whether it is safe. A compose file can mount home, and `xcodebuild` runs the project's scripts.

- **The Docker socket and simulator services are not opened to the sandbox.** Docker also writes that only trusted users should be allowed to control the daemon ([docs](https://docs.docker.com/engine/security/)).
- **There are things that a stop does not reach.** Containers and simulators are not children of the command, so they remain when the command is ended. On macOS a process that called `setsid` itself also remains, and if the watcher process itself dies by `kill -9`, the command remains. On Linux both end. If the watcher process died, the session process ends it, and if that died too, the next session's start does. What runs as another user (`sudo`) remains on both OSes.
- **There is no list that blocks `sh` or `python`.** It is bypassed by going through another program, so it is not a boundary.
- **The host's git is not run in the workspace.** This is because the workspace's git settings can run commands on the host. `git` is refused by name and answered to do it inside. `gh`, `hub` and `glab` are refused when requested at the root, and answered to request again in an empty directory with `--repo` and `--head` written. `gh pr create` calls git in the working directory even when all arguments are given, but in an empty directory it goes through to the API call without git (confirmed locally, gh 2.105.0). This is guidance, not a boundary. An approved build script can call git too.

**Container ports are written in the policy file in advance.** This is so that tests inside can use a database in Docker. Running the tests in the container too would run the agent's code outside the sandbox and ask for approval every time.

- For each workspace, numbers are written one by one in `loopback_ports`. Ranges are not accepted, and a port that a session process listens on is refused. It is read once at session start, and changing it needs a resume. There is no way to open one by approval during a run.
- The start screen shows it together with the repository list. `이 세션의 샌드박스는 이 컴퓨터의 127.0.0.1:5432에 직접 접속합니다. 그 port에 무엇이 떠 있든 닿고, proxy와 도메인 정책을 거치지 않습니다.` ("This session's sandbox connects directly to 127.0.0.1:5432 on this computer. Whatever is running on that port is reached, without going through the proxy or the domain policy.")
- On macOS it is one line of Seatbelt rule (confirmed locally). On Linux and WSL2 one more passage like the proxy's is made and the session process connects it to that port. If it is 1024 or above, the same number is used (S3).
- If a reachable container has an outside network, one can go out through it. The README states this and "bind ports to `127.0.0.1` only".

**Domains.** The proxy holds a connection to a host that is not allowed and asks. If approved, port 443 of that host is open for this session. **A request is tied to a host, not a connection.** Connections waiting for the same host are merged into one request, and the request stays even if the connection is cut. pip cuts at 15 seconds (confirmed locally), so otherwise the person's answer and a live connection would never meet. The retry after approval passes. A host refused by the policy file and a host already refused in this session are blocked without asking. The LLM host is also blocked without asking, because it becomes a passage for connecting directly with an attacker's key. The proxy resolves the name, refuses a private or loopback address, and connects to that checked address. Going on elsewhere through an allowed host cannot be prevented.

**Traps that remain in the workspace.** When the user later uses git or an editor on the host, a planted command may run. What must be protected is not file names but **which settings and hooks the host's git reads**. Even with `.git/hooks` and `.git/config` read-only, writing `.git/commondir` or replacing `.git` wholesale made the host's `git status` run a planted command (confirmed locally). An allow list of names was not enough either. Dressing up only the content of the allowed `index` made the user's `git checkout .` write outside the workspace and run a planted command. So **the session cannot write the host's `.git` at all**, and each session gets its own git directory ([ADR 0009](adr/0009-sandbox-per-os.md)). Commits are checked and taken out by the session process, and the user's branch is only moved forward. What could not be moved is kept in `refs/piecrust/<session>/` and reported. A commit the user threw away with `git reset` is not brought back, and a commit carrying the name of a file that the sandbox closed is not moved but kept. A bare repository planted in a subfolder is found and disarmed when the session ends. What remains is a bare repository until then and what was planted in `write_paths`, the user's git settings that point to the workspace, and ordinary files such as `Makefile` and editor tasks. The README states this.

### 2.8 Open conflicts and how they are handled

| Conflict | Decision | Smallest test to confirm it, and the alternative |
|---|---|---|
| **Toolchain.** rune pinned 1.99.1 ([file](https://github.com/anomalyco/rune/blob/c91e65b0112133d62a8942afdbf3c16e0aa0daa8/rust-toolchain.toml)). An issue is open that 194 tests fail on rustc 1.100.0 ([#6275](https://github.com/anomalyco/rune/issues/6275)) and the cause is unknown | **Set to 1.100.1** ([ADR 0005](adr/0005-rust-toolchain.md)). The whole workspace uses one toolchain | Both passed in S2. If it has to be reverted later, see the table below |
| **`node:test` and vitest** | `node:test` ([Node 24](https://nodejs.org/docs/latest-v24.x/api/test.html)) | section 4.4 |
| **pi and the 7-day rule.** 1.11.0 was published 2026-12-21T22:22:18Z ([npm](https://registry.npmjs.org/@earendil-works/pi-coding-agent)) | Start with 1.10.0, published 2026-12-11. RPC, settings and diff were confirmed again on that version | 1.11.0 comes as an ordinary upgrade PR after 2026-12-28T22:22:18Z |

Going to 1.99.1 changes what exists only in 1.100 like this: Cargo's unused dependency lint to cargo-shear, the lint inheritance check to `arch-check.mjs`, `registry.global-min-publish-age` to "`Cargo.lock` only by Renovate PRs", `DropGuard` and Windows `main_thread_handle` to small hand-written code.

- 1.100.0 is not used. 1.100.1 fixed a type inference regression ([release notes](https://github.com/rust-lang/rust/blob/main/RELEASES.md)). If 1.99.1 is used, `opt-level = 1` is forbidden on aarch64. It miscompiles safe code ([rune Cargo.toml](https://github.com/anomalyco/rune/blob/c91e65b0112133d62a8942afdbf3c16e0aa0daa8/Cargo.toml)).
- `rust-toolchain.toml` is read only by rustup's cargo. If Homebrew's cargo is earlier in `PATH`, the pin is silently ignored (confirmed locally). `rustup run <pinned value> cargo` does not pin either. It uses the Homebrew `rustc` and clippy earlier in `PATH`. `gate.sh` puts the pinned toolchain's `bin` at the front of `PATH` and stops if `rustc -V` differs.

## 3. Critical path

### 3.1 The table

It was moved to [`critical-paths.md`](critical-paths.md) in M1a. That file is the reference.

### 3.2 The conditions under which a test may exist

All four must hold. A test that breaks even one is not fixed but deleted.

1. **The reason is written in the name.** It starts with one of `cp03_...` (critical path), `issue_123_...` (a bug that was really fixed) or `budget_...` (a performance budget of section 7.4).
2. **It can fail for that reason.** It has been seen red, or it kills a mutant of the code it guards.
3. **The expected value does not come from the code under test.** It is one of a constant, a stated property or a real external system.
4. **It is at the cheapest level where the failure can be seen.** It uses temporary directories and fake clocks and does not use the real network.

Settings, themes, formatting and wiring code get no unit tests. The compiler, lints and CP-12 take care of them.

| What to prevent | Means | Stage |
|---|---|---|
| **Deletion of a needed test** | `docs/critical-paths.md` lists the CPs and the names of required tests per OS. A repo rule compares them with `cargo nextest list`. This file is a gate file, so the owner reads a PR that changes it (section 6.3) | agent stop, CI |
| A test without a reason | the same rule checks the name prefix | agent stop |
| An assert that is always true | Clippy `assertions_on_constants` | agent stop |
| Skipped tests, `.only`, mocks of our own modules | mock crates are forbidden by cargo-deny. `#[ignore]`, TypeScript's `skip` and `only`, and mocks of relative paths by grep | commit, CI |
| Synchronization tuned with `sleep` | Clippy `disallowed-methods` | agent stop |
| Tautological tests, too much mocking | mutants that cargo-mutants misses | CI |

There is no coverage gate. Only five things may be replaced by fakes: the model server, the git server, the clock, the process runner and the UI channel.

**What tools do not catch.** If the code and the test share the same misunderstanding, the mutation score comes out high too. So the owner personally approves `docs/critical-paths.md` and the header of `specs/approval.qnt`.

## 4. Verification strategy

### 4.1 Layers

| Layer | Subject | Tool | Turned on |
|---|---|---|---|
| property | JSONL splitting, paths, domains, pkt-line, host command requests, conversion for display, record recovery, incremental render = full render | proptest | from M1a, when there is a subject |
| specification | every order of the approval protocol (small bounds) | Quint, `quint verify` | M3. Writing goes side by side with M2a |
| replay | orders made by the specification, on the real `policy::approval::step` | a hand-written replay test | M3 |
| mutation | all of `policy`, the `core` state machine, `pi` parsing | cargo-mutants | M1a changed lines of `policy`, M3 floor |
| escape | the real sandbox | the attacking probe of `testkit` | M1b macOS, M4 all |
| e2e | the real app and session process, the pinned pi, the real sandbox, fake servers | nextest | M1b |
| real model | a short conversation through the proxy | weekly job, also by hand | M2b |

Properties that the property tests require: however it is split, the same records and the same push command come out. A broken pkt-line is always a refusal. A resolved path cannot pretend to be inside the workspace through `..`, upper and lower case, Unicode form, or the UNC and device path notations of Windows. Upper and lower case, trailing dots, suffix tricks and IP notations cannot turn a refused domain into an allowed one, and the notation of a repository address cannot turn something outside the list into inside. Every field of an accepted `Action` stays the same after conversion (only the line break of section 2.7 is an exception). An accepted LLM request has no non-user-defined tool, `mcp_servers` or URL source anywhere. Adding a deny rule never widens access. Converted text has no control or bidi characters and converting twice gives the same. Wherever the record is cut, nothing is performed again.

UNC and device paths are refused as strings **before** the file system is touched. Merely opening them may send network authentication out (inference).

### 4.2 Quint specification

1. Write `specs/approval.qnt`. At the head of the file, write the rules in Korean within one page, and the owner approves them.
2. Make it pass model checking.
3. Write the state machine. An agent with a **different context** from the one that wrote the specification writes it.
4. Replay the execution orders made by the specification on the production `step`, and compare the whole `Approvals` state at each step.

| Subject | How it is checked | Limit |
|---|---|---|
| specification | `quint verify --backend tlc`. Visits every state of a finite specification ([Quint](https://quint-lang.org/docs/model-checkers)) | only within the set bounds |
| Rust `step` | a small hand-written test that reads the order files made by the specification and replays them | **only the replayed orders.** The rest is taken by property tests and mutation |
| sandbox, proxy, executor | not checked at this layer | component tests and escape tests |

The default backend, Apalache, looks only up to a set number of steps, so TLC is chosen. It needs Java 21 or later, and even with TLC chosen the Apalache distribution is downloaded at first ([changelog](https://github.com/quint-co/quint/blob/main/CHANGELOG.md)). 20 order files are committed, so `cargo test` and `mutation-critical` need no Quint. Quint is pinned in `package.json`, and files that Quint downloads while running are checked by SHA-256 and fetched first by a script. Why it is set up this way is in [ADR 0008](adr/0008-quint-spec.md).

**Actions.** Arrival of three kinds of requests, approval and refusal by a UI, attaching and leaving of a UI, expiry, the requester's connection ending, stop, recording intent, starting execution, arrival of a result, crash and restart of the session process, a UI holding an answer from before a restart. A PR uses 2 requests, a waiting limit of 2, 2 UIs and 1 crash; when the specification changes and once a week, 3 requests. Refused submissions are not stored, so the queue overflows even with 2 requests.

**Draft of the invariants**

1. A performed `Action` is the same as what was stored under that request ID and shown, and that ID has an approval.
2. A push and a host command start at most once per approval. An approval is not used for another request.
3. A refused, expired or stopped request, and a push or host command whose requester is gone, is not performed later. A request that was waiting before a crash cannot be approved after the restart.
4. There is no start after a stop has been confirmed.
5. The harness's input alone does not create an approval. Inside the specification this is true by definition; the actual guarantee is tested by socket authentication (CP-04).
6. With two UIs there is still only one effective answer, and the attached UIs see the same result.
7. A host on the allow list was allowed by the policy or has an approval. No host refused by the policy or this session is there. An approved domain disappears when the session ends or crashes.
8. The intent is recorded before starting. A request that may have started before a crash is "result unknown".
9. In a state with nothing more to do, every request is finished.

So that an empty specification does not pass, it is checked that eight runs are reached, each is named and **always** replayed: execution after approval, refusal, expiry without a UI, stop wins, approval wins, late answer of the second UI, result unknown after a crash, an old answer after a restart. Two more were added in S6: a domain approval that remains after the connection is cut, and a queue that shows only one at a time. A PR replays 1,000 more random orders with a fixed seed, and the weekly check uses a new seed.

**Details that the specification sets.** The expiry time is counted from submission. So a request in the queue can expire without being shown, and expiry is a refusal. A stop also ends domain questions. An expired host can be asked again. **If the approval record cannot be written, it is refused without performing.** If the result cannot be written after performing, it shows as "result unknown" and is not done again. Until the record can be written again, no new approval is accepted. This failure is also put into the specification.

### 4.3 Mutation testing

- Score = caught / (caught + missed + timed out).
- **Changed lines**: each PR fails if `--in-diff` finds a newly missed mutant. Turned on from M1a, when code appears in `policy`.
- **Ratchet**: in M3, the first score measured per subject is rounded down to a multiple of 5 and made the floor, which only goes up. It may be lowered only in a standalone PR that upgrades cargo-mutants ([Stability](https://mutants.rs/stability.html)).
- `--in-diff` runs no mutant for a PR that changes only tests ([in-diff](https://mutants.rs/in-diff.html)). So when tests, `Cargo.lock` or mutation settings change, all of `policy` is run. From M3 the whole floor check is run.
- CP-01, 02, 03, 05, 07, 14 and the LLM body judgment of CP-06 are all in `policy`, and the goal is 0 missed mutants. Exceptions are written by name with a reason in `.cargo/mutants.toml`, and their number cannot grow.
- Property tests run with a fixed seed and count. e2e, PTY and escape tests are left out.
- **Mutation of boundary code is not run on a developer's computer.** The changed code is really executed, so it runs only in CI ([Cautions](https://mutants.rs/cautions.html)).

### 4.4 Tests of the extension and Stryker

The extension is on the untrusted side, so its bugs do not break safety. The shape of requests is protected by strict parsing on the Rust side and by committed JSON examples that both sides' tests read. So v1 uses only `node:test` and `tsc --noEmit`. Stryker is opened when the extension gets branching logic beyond message conversion or an extension bug slips through. If it does not work with `node:test`, we move to vitest.

### 4.5 Sandbox escape tests

1. The attacking probe is run inside the same execution path as production.
2. Every block has a matching test that allows. This is because a failing `curl` passes even without `curl`.
3. The result is seen from outside, not from the exit code.
4. **A skip in CI is a failure.** Locally it may be skipped with a big message.

Minimum list. The per-OS means ADR of M0 writes, for each item, what blocks it.

| Group | probe |
|---|---|
| files | writing outside the workspace, symlinks and hard links, reading a marker secret, the policy file, approval records, PieCrust settings, the git files set in S3, a symlink aimed at the next start |
| network | direct TCP, UDP, DNS. Allowed domains that resolve to loopback, LAN, link-local or metadata addresses. A loopback port not in the policy. A proxy request without a token. A repository outside the list. An LLM request with a server tool or URL source |
| session | **connecting to the UI protocol's socket or pipe, reading the connection token, another session's socket** |
| host tools | **Docker socket and pipe, simulator services**, a program of the same name placed in the workspace, execution without approval |
| processes | signals, ptrace, reading the parent's memory and environment, inherited handles and handle duplication, descendants that outlive the session |
| terminal | opening the controlling terminal, writing escapes to stderr, `TIOCSTI`, Windows console input |
| macOS | Apple Events, launch services, starting outside processes through Mach and XPC, credential stores |
| Linux | `io_uring`, namespaces, Unix sockets, starting outside services through D-Bus, X11 and Wayland input |
| WSL2 | calling Windows executables, the interop socket, `/init`, `/mnt/c`, WSLg |

[Codex](https://github.com/openai/codex/tree/main/codex-rs/linux-sandbox/tests/suite)'s tests are also consulted. If `landlock` is added on Linux it is set to `HardRequirement`, and it does not replace the network namespace because it cannot block UDP (S1).

### 4.6 Fake servers and real models

- The fake model server imitates the Anthropic HTTP stream from a script. Pointing pi's `baseUrl` at a proxy is a documented setup ([models.md](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/models.md)). The fake git server is `git http-backend`.
- Scripts include mid-stream stalls, `overloaded_error`, cut connections, unknown events, split tool JSON and tool calls that try to escape. Only the received requests and the results at the boundary are checked, not the model's sentences.
- **The real model test (`live-llm`) is a weekly job and not a required check of a PR.** It runs one streaming answer and one tool call through the real sandbox and proxy and looks only at the shape of the protocol. It is also run by hand when pi is upgraded and on release candidates. Authentication is in 6.4.
- A test that passed by retrying is made to fail with `flaky-result = "fail"` ([nextest](https://nexte.st/docs/features/retries/)). Critical path tests cannot be quarantined.

## 5. Local gate

### 5.1 Stages

| Stage | Command | What it runs | Way around |
|---|---|---|---|
| edit (PostToolUse) | `gate.sh format <file>` | `rustfmt` for `.rs` | files edited with Bash |
| agent stop (Stop) | `gate.sh check` | ends if no code changed. Repo rules, format check, `arch-check`, workspace clippy, required test names, tests of the pure crates | user interrupt, limit of 8 in a row, timeout |
| commit (pre-commit) | `gate.sh fast` | repo rules, `cargo fmt --check` | `--no-verify` |
| push (pre-push) | `gate.sh full` | all of the above (`cargo nextest run --workspace`, not only the pure crates, including the replay of the specification from M3), `cargo test --doc`, this OS's escape tests and e2e, TS tests, the extension's `tsc`, `cargo deny check bans licenses sources`. Only the rules if only documents changed | `--no-verify` |
| CI | section 6 | everything again, three OSes. The `rust` job runs `gate.sh full beside-jobs`, while `tsc` and `cargo deny` are run by the `harness` and `deps` jobs. Model checking of the specification. The `rust` jobs on Ubuntu and macOS split the tests in two and run them side by side | section 6.3 |

- **Local hooks are a device against mistakes.** That the commit stage has no lint or test is intended. Stop and push do the same checks.
- `full` first checks whether a sandbox and a loopback listener can be used here. If not, it skips the escape tests and e2e with a big message. This is because they may not work inside the agent's own sandbox, and for the same reason they are not put into Stop. CI runs them without skipping.
- The clippy command is the same everywhere: `CARGO_BUILD_WARNINGS=deny cargo clippy --workspace --all-targets --locked --keep-going`. `-- -Dwarnings` throws away the build cache ([Clippy](https://raw.githubusercontent.com/rust-lang/rust-clippy/master/book/src/usage.md)). The lint table is set to `warn` and made into errors only in the gate.
- `check` uses `CARGO_TARGET_DIR=target/gate` so it does not wait on the editor's build lock. If Stop is slow, the GUI is checked only when `apps/gui` or `core` changes.

### 5.2 Files

The subcommands of `gate.sh` are `fast`, `check`, `full`, `rules` and `format <file>`, and the two files of `.githooks/` are one line each that calls it. `arch-check.mjs` has tests made of examples that break it on purpose. `.claude/settings.json` registers the hooks and sets `core.hooksPath` in SessionStart. `.claude/hooks/` holds `guard-bash`, `guard-files`, `format-lint` and `stop-gate`.

No hook management tool is used. Hook files are committed with execute permission and `.gitattributes` has `eol=lf`. The README also writes `git config core.hooksPath .githooks`. `gate.sh` removes `GIT_DIR` and `GIT_INDEX_FILE` at start.

### 5.3 What to fix when bringing in the existing hook scripts

- **stop-gate.** On failure, instead of exit 2 it prints `{"decision":"block","reason":...}` and ends with exit 0. With `No such file` in stderr, exit 2 does not block ([Hooks](https://code.claude.com/docs/en/hooks.md)), and that phrase is common in Rust compile errors. The root is found from the input's `cwd`, not `CLAUDE_PROJECT_DIR`. The former follows worktrees and the latter does not ([Worktrees](https://code.claude.com/docs/en/worktrees.md)). A hook that times out passes silently, so it ends by itself just before that and reports with block. Formatting is only checked.
- **format-lint.** `rustfmt` on `.rs`. The root is found from the edited file.
- **The two guards.** Without `jq` they allowed everything (confirmed locally). On failure they exit 2, and the settings get `"onFailure": "block"`.
- **guard-bash.** It blocks `--no-v[a-z-]*` (git accepts abbreviations too), `GIT_CONFIG_`, `-c core.hooksPath` and `hook\..*\.enabled`. Nothing beyond that is chased.
- **guard-files.** It compares after turning `\` into `/`. The protected list is `Cargo.lock`.
- There is one guard test per case.

## 6. CI/CD gate

### 6.1 Jobs

On Ubuntu and macOS, `rust` splits the tests with `gate.sh full beside-jobs K/N` (nextest `--partition slice:`). Checks that run only once are in part 1, and so are git 2.34 and the real window. If a part is missing from the matrix, `scripts/ci-parts.test.mjs` fails, and if the sum of the parts differs from the whole list, the `gate.sh` of part 1 fails. The parts read one cache and only part 1 saves it. The cache key includes a hash of the root `Cargo.toml`, because rust-cache's key does not look at the build profile.

There is one required check, `ci-required`. It runs with `if: always()` and checks the other results with a script. `failure` and `cancelled` are failures. `skipped` is accepted only for what the change detection job marked "not affected". A workflow-level `paths` filter is not used, because it leaves a required check pending and blocks merging ([GitHub](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/troubleshooting-required-status-checks)).

| job | When | OS | Required | What it catches | Turned on |
|---|---|---|---|---|---|
| `repo-rules` | PR | `ubuntu-slim` | yes | skipped local hooks, structure that does not fit, dangerous workflows (actionlint, zizmor), `Closes #N` in the PR body. If gate files change, it is marked in the PR summary. From M5 a rune `rev` younger than 7 days | M1a |
| `rust` | PR | `ubuntu-26.04`, `macos-26`, `windows-2025` | yes | per-OS lints and tests, escape tests, e2e | M1a. Escape tests: M1b macOS, the rest in M4 |
| `deps` | PR | Linux | yes | sources and licenses not allowed, known vulnerabilities | M1a |
| `mutation-critical` | PR | Linux | yes. Skipped inside if not affected | weak tests | M1a changed lines, M3 floor |
| `harness` | PR | Linux | yes | TypeScript types, lint, tests, installs that differ from the lockfile | M1b install, M3 code |
| `spec` | PR | Linux | yes. Skipped inside if not affected | specification changes that break an invariant (`quint verify`) | M3 |
| `sandbox-linux-restricted` | PR | `ubuntu-24.04`. Only bubblewrap is installed and no AppArmor profile is put in | yes | whether on a default Ubuntu where AppArmor blocks `bwrap` it gives guidance and refuses. Before installing, the "no bwrap" guidance is also checked (S1) | M4 |
| `sandbox-wsl` | PR | Ubuntu 26.04 in WSL2 installed on `windows-2025` | yes. Skipped if only documents changed | what the same Linux build opens on WSL2: Windows programs, `/mnt/c`, the interop socket. Runs the escape tests and the tests of the whole session, and one of them as root | M4 |
| CodeQL | PR, weekly | GitHub default settings | no | untrusted data flowing into commands and paths | M4. Required after seeing the false positives |
| `advisories` | weekly | Linux | no. Opens an issue | newly disclosed vulnerabilities although the code is unchanged | M1a |
| `live-llm` | weekly, by hand. `main` only | `macos-26` | no. Opens an issue | changes of the real API and pi that the fake server did not imitate | M2b |
| `fresh-clone` | weekly | three OSes, no cache | no | not building as the README says, system packages not written down | M2b |
| `model-deep` | weekly | Linux | no | specification checks in a wider range, more replays and property counts, full mutation | M3 |

- Standard runners are free for public repositories ([GitHub](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)). Up to 5 macOS jobs run at the same time ([limits](https://docs.github.com/en/actions/reference/limits)). Images are pinned by name.
- Ubuntu's AppArmor restriction is not turned off. The `ubuntu-26.04` image already has `bwrap` and a profile that allows only it (S1). If the image changes, it fails rather than being skipped.
- WSL2's escape tests install WSL on the `windows-2025` runner and run. Installing took about 30 seconds (S3). There was a run that failed because the install could not get the distribution list (HTTP 503), so only the install command is tried up to five times, resting 15, 30, 60 and 120 seconds. Tests are not run again. The native Windows job only checks that starting is refused.
- `pull_request` has no branch condition. CI must run on PRs stacked on a branch other than `main` too (section 6.3).
- Every workflow uses `permissions: contents: read`, actions pinned by SHA, `persist-credentials: false`, a time limit, cancellation of earlier runs per PR, and cargo's `--locked`.
- **Not a single secret is stored in CI.** This is because an agent could edit a workflow and read it (inference). `live-llm` uses a short token received at run time instead of a stored key. `pull_request_target` is not used.
- The runner image has Java 21 and 25 for `spec` ([image list](https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2604-Readme.md)).
- The runner's disk is 14GB. Incremental compilation and debug information of tests are turned off, and `rust-cache` saves only on `main`.

### 6.2 Supply chain: one tool per job

| Task | Who does it |
|---|---|
| known vulnerabilities, Rust and npm | osv-scanner. Exceptions have a reason and an expiry date. It checks that the package count per lockfile is not 0 |
| sources, git `rev` pins, licenses, banned crates | cargo-deny `bans licenses sources`. `advisories` is off. git sources are only rune and `psychoscript`, which rune uses |
| freshly published malicious versions | locally Cargo `global-min-publish-age` and pnpm `minimumReleaseAge`, on PRs Renovate. All 7 days |
| changed npm tarballs, install scripts, weakened provenance attestations | pnpm lockfile, empty `allowBuilds`, `trustPolicy: no-downgrade` |
| unused Rust dependencies | Cargo's lint |
| update PRs | Renovate, once a week. pi separately. rune by the rules below. The toolchain is excluded and raised by hand together with rune |
| security alerts, leaked secrets | Dependabot alerts, GitHub push protection. M1a checks that they are on |

- pi is kept as an exact dependency of the extension package and installed with `pnpm install --frozen-lockfile --prod`. Rust runs only that copy. The executable finds pi from the path of the repository that built it.
- **rune: Renovate opens the PR and the owner merges it.** There is no auto-merge. The pass criteria are our GUI tests and a Korean input check per OS; the check is done by hand and written in the PR. rune's own tests are not run (R3).
  - Renovate changes `rev` to the latest commit of the branch, so a new PR always hits the 7-day rule (inference). So for rune, Renovate's age condition is removed, and `repo-rules` looks at the commit date and stays red until it is 7 days old. So that `rev` does not change again meanwhile, the schedule is once a month with `updateNotScheduled` off ([Renovate](https://docs.renovatebot.com/configuration-options/#updatenotscheduled)). Whether it really runs this way is confirmed on the first PR in M5 (unconfirmed).
  - The first `rev` must be after the Windows Korean input fix of 2026-12-19 ([record](https://github.com/anomalyco/rune/blob/c91e65b0112133d62a8942afdbf3c16e0aa0daa8/changelog/unreleased/2026-12-19-win32-korean-ime-preedit-caret.md)).

### 6.3 The ruleset of `main` and the gate files

PRs required, 0 required approvals, `ci-required` required in strict mode, linear history, force push and deletion forbidden.

**Agents do not merge a PR that changes gate files. The owner reads and merges it.** This is a promise, not enforcement. An agent works with the owner's GitHub rights, so GitHub does not stop it from editing CI and merging by itself. To enforce it, the agent would have to be given a separate identity.

**Work does not stop when the owner is away.** The agent leaves a PR that it cannot merge open and stacks the next PR on its branch. Each PR takes the PR right below as its base and writes the order in the body. When the lower PR changes or is merged, the upper one is realigned. The gate is not bypassed or weakened.

Gate files: `.github/`, `scripts/`, `.githooks/`, `.claude/`, `.cargo/`, `.config/`, `AGENTS.md`, `docs/critical-paths.md`, `specs/`, floor and budget files, the root `Cargo.toml`, every `clippy.toml`, `deny.toml`, `biome.json`, `package.json`, `pnpm-workspace.yaml`, `rust-toolchain.toml`, Renovate settings. The list is written in `AGENTS.md` too.

### 6.4 Distribution and authentication of the real model test

| Item | When |
|---|---|
| `fresh-clone` weekly build and the README's build procedure. `--version` prints commit, protocol number, pi version and rune `rev` | M2b, GUI in M5 |
| git tag and a hand-written GitHub release | from M6, when needed |

**Authentication of `live-llm`.** GitHub's identity token is exchanged for a short-lived Claude API token. There is no key to store ([Claude docs](https://platform.claude.com/docs/en/manage-claude/wif-providers/github-actions)). The rule is tied to this repository and a GitHub environment that allows only `main`. A spending limit is put on a dedicated workspace. Whether the limit actually stops the job is confirmed before the schedule is turned on (unconfirmed). An agent that can merge into `main` can use this token, so the limit of loss is the spending limit.

**Bearer authentication is not put into the proxy.** This token must be sent as a bearer, so a small relay of `testkit` is put behind the proxy and changes the header there. Whether a real `x-api-key` is accepted is seen by the owner's use and release candidate tests.

## 7. Rust and performance rules

### 7.1 Rules and how they are enforced

| Rule | Means of enforcement |
|---|---|
| `unsafe` only in `sandbox` and the allocation counter of `testkit`. One `// SAFETY:` per operation | `unsafe_code`, `undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block`, repo rules |
| No `unwrap`, `expect`, `panic!` or `todo!` outside tests | clippy |
| No indexing that can panic in `policy`, `core`, `pi`, `protocol`, `proxy`, `boundary`, which handle untrusted text and bytes | `#![deny(clippy::indexing_slicing)]` in each crate |
| No new state is missed in `policy` and `core` | `#![deny(clippy::wildcard_enum_match_arm)]` in each crate |
| A reason is written to turn off a lint | `allow_attributes`, `allow_attributes_without_reason`. `#![allow(`, group-level `allow` and `cfg(not(clippy))`, which clippy misses, by grep. The exception is one line of `unsafe_code` in `sandbox` and `testkit` |
| Banned APIs: `Command::new` outside, channels without a limit, `LinesCodec::new`, `read_line`, `serde_json::from_reader`, `process::exit`, scattered `env::var` | root `clippy.toml` `disallowed-methods` |
| No `.await` while holding a lock | `await_holding_lock` (default), tokio guards with `await-holding-invalid-types` |
| Untrusted input is checked for length first and parsed only once | newtypes with private fields and one `TryFrom`, CP-09 tests |
| Keys are not printed | `secrecy`'s `SecretString`, CP-06 tests |
| Policy errors and panics are refusals | CP-02 tests. `panic = "unwind"` is kept so that the terminal and children are cleaned up |

Each I/O has one task in charge of it, and `select!` is used only on channel `recv()`, documented as cancel safe ([tokio](https://docs.rs/tokio/latest/tokio/macro.select.html)). We found no lint that catches this.

Cleaning up children is left to the OS, not `Drop` (CP-08).

- **Linux threads.** `bwrap`'s `--die-with-parent` follows the thread that started it. It is started on a thread with the same lifetime as the session (S3).
- **Linux.** A PID namespace is used. If `PDEATHSIG` is used too, it is started from a thread that lives as long as the app. This signal follows the death of the **thread** that created the child ([man7](https://man7.org/linux/man-pages/man2/pr_set_pdeathsig.2const.html)).
- **macOS.** No kernel feature with the same role was found. Cooperative descendants are cleaned up with process groups and children that end when stdin closes.
- **Host commands.** A small watcher process is put in between. When the pipe to the session process closes, on macOS it ends every process group of the session the command belongs to, and on Linux every process that came from the command.

### 7.2 Lint settings

These are settings that a small workspace of cargo 1.100.0 accepted without warnings (confirmed locally). clippy's default groups are left as they are, and pedantic and nursery are not turned on.

| Table | `deny` | `warn` |
|---|---|---|
| `rust` | `unsafe_code`, `unsafe_op_in_unsafe_fn`, `unfulfilled_lint_expectations` | `unreachable_pub`, `let_underscore_drop` |
| `clippy` | `allow_attributes`, `allow_attributes_without_reason`, `undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block` | `unwrap_used`, `expect_used`, `panic`, `let_underscore_must_use`, `print_stdout`, `print_stderr`, `dbg_macro`, `todo`, `unimplemented`, `exit`, `string_slice` |
| `cargo` (1.100 or later) | | `unused_dependencies`, `missing_lints_inheritance` |

- `forbid` cannot be lifted by `sandbox`, and a member cannot inherit workspace lints and keep its own lint table together. So the workspace is `deny` and the other crates write `#![forbid(unsafe_code)]` in their source.
- `rustfmt.toml` is the two lines `edition = "2024"` and `style_edition = "2024"`. `clippy.toml` allows `unwrap`, `expect`, `panic`, `print` and `dbg` in tests.

### 7.3 Build settings

```toml
[profile.release]
lto = "thin"
codegen-units = 1
debug = "line-tables-only"

[profile.dev]
debug = "line-tables-only"
[profile.dev.package."*"]
debug = false
# Crates of the window toolkit that take most of the time of GUI tests. Debug assertions and overflow checks stay on.
[profile.dev.package.rune-el]
opt-level = 2
[profile.dev.package.rune-font]
opt-level = 2
[profile.dev.package.rune-motion]
opt-level = 2
[profile.dev.package.rune-runtime]
opt-level = 2
[profile.dev.package.rune-runtime-paint]
opt-level = 2
[profile.dev.package.rune-unicode]
opt-level = 2
```

`panic = "abort"` is not turned on. If release build time becomes a burden, raise `codegen-units` first. `apps/gui` is left out of `default-members`, and the gate always uses `--workspace`.

### 7.4 Performance budgets: measurement, evidence, ratchet

Processing unchanged content again makes things slower as the conversation grows. Codex fixed it by redrawing only the last markdown block ([PR #34045](https://github.com/openai/codex/pull/34045)). We prevent it first by structure. Merging text pieces, telling finished blocks from open ones and the output limit are kept in `core`. A UI keeps the line layout of finished blocks and draws only the visible part, only when it changed.

pi stops if stdout is not read, so it keeps being read even when the UI is slow. Text pieces are sent merged, and command output beyond the limit is thrown away and then marked as thrown away.

| What is measured | Method | A gate? | Turned on |
|---|---|---|---|
| allocations per text piece: N and 10N messages | allocation counting test | yes. Fails if it grows with length | M2b |
| frames drawn by an idle screen | headless test | yes. Must be 0 | M2b TUI, M5 GUI |
| live heap after replaying a long session | allocation counting test | yes. Within the set limit | M2b |
| release binary size | CI | reported at first, a ratchet from M6 | M5 |
| from start to ready for input, to pi ready, to reattaching to a long session | hyperfine, one set computer | no. Evidence | M0 pi, M2b app |
| from key press to frame, from pi's JSONL line to the UI's frame (passing two processes) | replay of a fixed record | no. Evidence | M2b TUI, M5 GUI |
| build time: clippy, tests, release | as above | no. Evidence | M0 |

1. **PRs are gated on counts, not on time.** The time of shared runners wavers.
2. A numeric budget is set from the largest value of several measurements of the working version on the real CI image.
3. A budget only goes down. To raise it, write the reason and measure again in a standalone PR that changes the toolchain, rune or the image.
4. Before measuring, only about 0.1 second (instant) and about 1 second (the limit for unbroken thought) are used as goals ([Nielsen Norman Group](https://www.nngroup.com/articles/response-times-3-important-limits/)).

## 8. Milestones

Durations are not estimated. `scripts/` and the `piecrust-*` commands are made in the milestone concerned.

- A milestone **starts** when its "needed first" is in place. **Closing** it requires proving all exit conditions.
- The owner's tasks below block only closing that milestone, not starting the next. If something later turns out wrong, the stacked PRs are fixed.

**Tasks only the owner can do**

| Task | Needed to close |
|---|---|
| merging PRs. Gate file PRs always | every milestone |
| repository settings: ruleset, installing Renovate, Dependabot, push protection, CodeQL | M1a, M4 |
| approving `docs/critical-paths.md` and the header of the specification | M1a, M3 |
| checking Korean input, focus and copy by hand. Preparing a desktop per OS | M0 (S2), M2b, M5, every rune PR |
| runs that need a real key | M0 (S5), M2b, M5, M6 |
| counting approvals per day (R16) | M3 |
| a git token without the Workflows permission | M0 (last test of S4), M3 |
| the Anthropic and GitHub settings of `live-llm`, spending limit (section 6.4) | M2b |
| limits per milestone (D-4). The owner picks the unit too. Work starts without them and they apply from when written | blocks nothing |
| checking the terms (R14), outside testers | M6 |

Scheduled jobs (`fresh-clone`, `live-llm`, `advisories`, `model-deep`) run only after merge into `main`. The condition of confirming that they run also waits for the merge.

### 8.1 M0. Try out the riskiest assumptions

**Goal.** Actually check the decisions made by reading documents only. Only measurement results and ADRs go into `main`.

| Spike | Smallest test | Pass | If it fails |
|---|---|---|---|
| **S1. Sandbox of the standard runners** | start a sandbox on four images and test, in pairs, what is blocked and what is allowed | **Done. All four images passed** ([record](evidence/m0-s1-runner-sandbox.md)) | |
| **S2. rune, toolchain, build cost** | run the window and headless tests on three runner images with 1.100.1 and 1.99.1. Measure whether remote images make connections and what the build costs | **Done. Both passed** ([record](evidence/m0-s2-rune-toolchain.md)). Korean input waits for the owner's check | |
| **S3. pi inside the sandbox of three OSes** | run the procedure of [#14](https://github.com/HyeokjaeChoi/PieCrust/issues/14) with a draft of the default policy and directory layout. With a fake model server, once each of prompt, `bash`, file edit, stop and resume. Try what must be blocked, including the UI socket and Docker socket. **Does a planted command run in the host's git** (`commondir`, a `gitdir:` file, a newly made `.git`), and if blocked, which git commands break. How long do pip, npm, cargo and curl wait on a held connection, and which tools do not send the session token (`Proxy-Authorization`) on CONNECT. Record the fields and `anthropic-beta` values of the LLM requests that pi sends. Can detached descendants be found at the next start. Windows is native and WSL2, and also whether WSL2 runs on the runner. Measure start time and memory | **Done.** [macOS](evidence/m0-s3-pi-macos-sandbox.md), [Linux and WSL2](evidence/m0-s3-linux-windows.md) passed. Native Windows failed; D-5 applied | if it works only by fixing pi, test `goose acp` by the same procedure and reopen the harness decision. If only native Windows fails, D-5 |
| **S4. A held git push** | push from inside the sandbox to a test branch of a GitHub repository. Holding for a few minutes until a person answers, a large pack, a chunked body where the command list straddles a piece boundary, a compressed body, a shallow clone, a client that sends a broken pkt-line, a request read two ways (section 2.7), push options, a fetch of a repository outside the list. Record the capabilities that real git sends. Push a workflow file with a token without the Workflows permission | **Done. Passed** ([record](evidence/m0-s4-approvals-push-llm.md)). The token without the Workflows permission is tested by the owner. Pass condition: only the repository, branch and SHA shown on screen arrive and the rest is refused. If the client cuts off while waiting, it is not forwarded | if only holding does not work, refuse right away and accept, after approval, one next push whose repository, branch and two SHAs are all the same. If the credential method does not work, reopen D-3 |
| **S5. Prompt cache behind the proxy** | run the same multi-turn conversation by direct connection and through the proxy and compare cache tokens. Needs the owner's real key | no difference, or one that settings can remove | fix the proxy or settings. If the base URL is not `api.anthropic.com`, message threads are off by default ([pi docs](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/models-configuration.md)) |
| **S6. Quint** | check the specification of the approval protocol with TLC and replay it on Rust. Plant bugs on both sides and see that they are found | **Done. Passed** ([record](evidence/m0-s6-quint.md)). Not yet run on a GitHub runner | |
| **S7. Host commands** | under the conditions of section 2.7, run `docker compose`, `xcrun simctl` and `xcodebuild` on macOS and write down what remains after a stop and `kill -9` | **Done. Passed** ([record](evidence/m0-s7-host-commands.md)). `PATH`, `HOME` and `LANG` were enough as environment variables. The arguments of `gh pr create` and Windows `docker` are looked at in M3 and M4 | |

**Result of S1.** With bwrap on Linux, Seatbelt on macOS, and AppContainer and Job Object on Windows, writing outside the workspace, reading home and the network were blocked and only the way to the proxy was opened. When the parent was killed by force, detached descendants ended on Linux and Windows and remained, confined, on macOS. **Real Windows 11 and desktop Ubuntu were not tested.**

**Result of S2.** The `rev` of rune is `770d5997031ed8b092f0b4903035e06f94d26528`. It becomes 7 days old at 2026-12-26T05:01:01Z, but on 2026-12-23 the owner made an exception for this one `rev` and decided to use it right away. The 7-day rule stays for later rune upgrades and other dependencies. The Windows debug window overflowed the default 1MiB stack, and the headless tests did not catch it. The GUI's `build.rs` raises the stack to 8MiB, and CI actually opens the window once. Remote images and links in Markdown made no connection before being clicked.

S3, S4, S6 and S7 are run right away with pi 1.10.0. S7 is done together with S4. S5 waited for the owner's key and ran on 2027-01-02: there is no difference ([evidence](evidence/s5-prompt-cache.md)).

**Decisions needed before M1b.** They are open items of [#1](https://github.com/HyeokjaeChoi/PieCrust/issues/1) or in no ticket. If the results of S3 agree with the recommendation, the agent closes them with an ADR. If it must be done differently from the recommendation, the owner is asked.

| Decision | Recommendation | Where it is now |
|---|---|---|
| default policy (**decided**: [ADR 0006](adr/0006-default-sandbox-policy.md), file format in M1a): defaults for reading, network, repository list, `loopback_ports`, file format | block home and read only the minimum found in S3. Network only the LLM. Repositories and ports empty | open in #1 |
| directory layout (**decided**: ADR 0006) | section 2.6 | open in #1 |
| where the LLM key and git credentials come from (**decided**: [ADR 0007](adr/0007-credentials.md)) | not taken from environment variables, because a process of the same user can read the parent's environment (inference). For git, a token narrowed to repositories and without the Workflows permission is recommended. The rest is chosen from S3's read-blocking results | [#13](https://github.com/HyeokjaeChoi/PieCrust/issues/13) |
| sandbox means per OS and the handling of each item of section 4.5 | section 2.2 | open in #1, [#8](https://github.com/HyeokjaeChoi/PieCrust/issues/8) |

The limit on time run without a UI (M2a), the wording of the approval screen, CP-13's delay values and the approval expiry time (M3), and the layout of the GUI screen (M5) are drafted by the agent in each milestone's spec, and it proceeds. The owner looks at them in the PR.

**Deliverables.** Seven `docs/evidence/m0-*.md`. ADRs: toolchain, sandbox means per OS, Quint, default policy and directory layout. Add the session process to `GLOSSARY.md`, correct it to say that the UI attaches to the session process and not the harness, and add repositories and loopback ports to the sandbox policy.

**Exit conditions.**

- Each evidence file has pass or fail and the command to run again. The four decisions above and #8, #13, #14 are closed.

**Gates turned on.** None. **Tickets.** Resolve #8, #13, #14. [#12](https://github.com/HyeokjaeChoi/PieCrust/issues/12) answers the cache. Write the results in #1 and hand over to `/to-spec`.

### 8.2 M1a. The gate guards the first crate

**Goal.** Both gates run on real code: the path and domain judgments.

**Needed first.** S1, S2, the toolchain ADR.

**Deliverables.** `path` and `domain` of `policy` (including the ASCII notation of hosts and interpretation of the policy file), the scripts and hooks of section 5, the M1a CI jobs, the ruleset, `AGENTS.md` listing the rules and gate files, `docs/critical-paths.md`.

**Exit conditions.**

- `scripts/gate.sh full` passes on the developer's OS and `ci-required` on three OSes. The `cp07_` tests cover all three `PathFlavor`s.
- `ci-required` fails on a PR with each of these put in one at a time: `std::fs` in `policy`, a disallowed external crate in `policy`, a test that breaks the naming rule, deletion of a required test, one line of `unsafe`, a change that makes a missed mutant.
- The summary of a PR that changed gate files shows that mark. The missed mutants in `policy` are 0 or have a written reason. The time of the full gate is in `docs/evidence/`.

**Gates turned on.** The five local stages, `repo-rules`, `rust`, `deps`, `mutation-critical` (changed lines), `advisories`, the ruleset. The CP-07 judgment.

### 8.3 M1b. One isolated conversation without a screen (macOS)

**Goal.** The trust boundary runs with the real pi. The way of opening by approval is not made yet.

**Needed first.** The code of M1a, the macOS results of S3, the four decisions of section 8.1.

**Deliverables.** `core` (events and commands, minimal transcript), `pi`, `sandbox` (macOS), `proxy` (LLM and domains), `boundary` (launch and its own probe), `session` (wiring, no connections), `testkit`. `launch`, `llm` and `display` of `policy`. `pi-extension/package.json` pinning pi, and the lockfile. The `sandbox` of Linux and Windows refuses to start a session until M4 (CP-05).

**Exit conditions.**

- On macOS, `cargo run -p piecrust-session --example one_turn` prints the fake model's streamed answer and the result of `bash` inside the sandbox and ends with 0. On Linux and Windows it prints the reason and ends with a value other than 0.
- On macOS, all required M1b tests from CP-04 through CP-09 pass. A request with a server tool, `mcp_servers`, a tool definition inside a message or a URL image is refused, and pi's ordinary conversation passes. Only the loopback ports written in the policy connect. Every setup with one sandbox rule removed is refused at start.
- After `one_turn` is killed with `kill -9`, there are 0 cooperative descendants. A probe that did `setsid` and a double fork cannot reach files or the network and is refused by the proxy of the next session.

**Gates turned on.** `harness` (install), macOS escape tests, CP-04, 05, 06 (LLM), 07 (opening files), 08, 09.

**Tickets.** Resolve [#10](https://github.com/HyeokjaeChoi/PieCrust/issues/10). The recommended answer is "pi RPC is used only in `piecrust-pi` and the UI uses `piecrust-protocol`. ACP is not used".

### 8.4 M2a. Attaching to and detaching from the session process (macOS)

**Goal.** Finish the hard part of process separation before making screens. Writing and model checking the specification do not lean on the code, so they start side by side here.

**Needed first.** The code of M1b.

**Deliverables.** `protocol`, `client`, the connections, authentication, lock and lifetime of `session`. `boundary::index`. A test client.

**Exit conditions.**

- Even if the test client is killed with `kill -9` while streaming, the turn runs to the end and the reattached client's state equals that of a client that stayed attached. The same by a property that cuts at random times.
- When the last client leaves, the session process ends by the set rule and 0 processes remain.
- A probe inside the sandbox cannot connect to the socket or read the token. Even in a setup with one socket rule removed on purpose, it is refused for lack of the token.
- If two clients open the same session at once, only one session process comes up and both attach. A client arriving while it ends attaches to a new session process. A socket and token left after `kill -9` do not block the next start. With a long home path it works or shows the reason and ends.
- A client with a different protocol number or build ID knows this and can end the running session and start again. A client that does not read cannot stop the session.

**Gates turned on.** CP-04 (UI socket), CP-08 (death of the UI), CP-11 (connection and lock).

### 8.5 M2b. Conversing in the TUI (macOS)

**Goal.** Converse in the TUI, pick a past session and see what changed.

**Needed first.** The code of M2a.

**Deliverables.** `app`, `pages::{chat, sessions, diff}` and `shared` of `apps/tui`. Block division and incremental processing of the transcript. Korean input and width. Stop. `--resume <ID>`. `--version`. The build procedure in the README. `live-llm`. The event record that e2e leaves and fixed examples: a short session, a long session, a very long single line, a stream without line breaks, images and links, a large diff.

The screen uses the alternate screen and the app holds the conversation record. The terminal's scrollback is lost, so scrolling and copying within the app are added. Copying also uses converted text. ratatui starts at 0.30.2. The Korean redraw fixes are not released yet ([#2804](https://github.com/ratatui/ratatui/pull/2804), [#2968](https://github.com/ratatui/ratatui/pull/2968)), so it is pinned to a git `rev` only if that test fails.

**Exit conditions.**

- From a new clone, the TUI comes up by the order in the README (build the workspace, run). The owner converses with a real model in Korean, stops it, closes the app and **picks it from the session list** to continue.
- After the fake model edits a file, the **diff screen** shows the same lines as `git diff` inside the sandbox. Control characters planted in the diff do not appear on screen, and the result of `git diff` is not in the requests the fake model received.
- A fake model e2e starts the real binary in a PTY and checks start, conversation, resizing, exit and terminal restore, and a screen containing Korean interpreted with `vt100` equals the expectation.
- Allocations per text piece do not grow between N and 10N messages, and an idle screen draws no frames.
- **`live-llm`** succeeds once by hand and once by schedule on `main`. A run started from another branch does not get a token. The behavior of the spending limit has been confirmed.

**Gates turned on.** The FSD rules of `arch-check`, shape budgets, `fresh-clone`, `live-llm`. CP-10 (TUI), CP-12 (conversation).

**Tickets.** Answer [#12](https://github.com/HyeokjaeChoi/PieCrust/issues/12) with product code, not a throwaway prototype. Approvals and extension UI requests are closed in M3.

### 8.6 M3. Approvals open the boundary (macOS)

**Goal.** The three `Action`s travel the way of section 2.7 from request to result.

**Needed first.** The code of M2b, S4, S6, S7.

**Order.** Draft of the specification header → model checking → state machine and replay → push → domains → host commands. The last three are separate PRs.

**Deliverables.** `specs/approval.qnt`, the `approval`, `recovery`, `push`, `git`, `host_command` and `journal` modules of section 2.1, `sandbox::process_tree`, the extension's `features/host-command`, the TUI's `features::approval`.

**Exit conditions.**

- **push.** Approving in the TUI makes the branch and SHA shown on screen arrive at the fake git server. That it arrives at GitHub too is run on a development computer, because CI has no secrets, and written in `docs/evidence/`. Refusing makes nothing arrive. Deletion, tags, two commands, push options, requests read two ways, broken pkt-lines and repositories outside the list are refused without asking.
- **Domains.** Approving opens only that host, and resuming the session finds it closed again. Even if the requesting connection is cut first, the retry after approval passes. Several connections to the same host ask only once.
- **Host commands.** Approving runs one `docker` command and one `xcrun simctl` command, and their output returns to the agent (run on a development computer and written in `docs/evidence/`). Requesting the same command again asks again. A program of the same name placed in the workspace is not run. Arguments arrive exactly as on screen, the environment has no marker secret, and output beyond the limit is cut. Stopping ends the process tree.
- The approval screen has the fixed sentences of section 2.7 and CP-13 passes. A request with a field that the conversion would change is refused without being shown.
- The last UI leaves while an approval is waiting, and if a UI that returns before expiry answers, it is performed.
- Two test clients attached send different answers: only the first takes effect and both receive the same result.
- For each of push and host command, if the session process is killed with `kill -9` right after recording intent and during execution and reopened, "result unknown" shows and it is not performed again. Requesting the same `Action` again, the screen says so.
- The nine invariants of the specification pass and all eight reachability checks are true. Replay passes the eight runs and random runs and catches a bug put into the state machine. State count and time are in `docs/evidence/`.
- The first mutation floor of the other subjects is committed. The owner counts approvals per day (R16).

**Gates turned on.** `spec`, mutation floor, `model-deep`, types and tests of `harness`. CP-01, 02, 03, 06 (git), 07 (domain approval), 08 (races and host commands), 11 (two answers), 12 (TUI approval), 13 (TUI), 14.

**Tickets.** Resolve #11, #12.

### 8.7 M4. Linux and WSL2 keep the same promises

**Goal.** The TUI up to M3 gives the same guarantees on three OSes. It is riskier than the GUI, so it is done first.

**Needed first.** The code of M3, the Linux and Windows results of S3.

**Deliverables.** `linux` of `sandbox` (bwrap, seccomp, relay), the copy `.git` and the step of taking commits out ([ADR 0009](adr/0009-sandbox-per-os.md)), process cleanup, the whole escape test, the guidance sentences for when a sandbox is not possible.

**Exit conditions.**

- On macOS, Linux and WSL2 the escape tests pass without skipping. A probe that tries to reach the UI's socket is among them. On Ubuntu 24.04 without an AppArmor profile it refuses with a sentence that writes how to solve it. The loopback ports written in the policy connect in all three places.
- **Taking commits out.** On Linux and WSL2 the agent's commits are moved to the user's branch, and a commit with a new submodule link is refused. If the user committed meanwhile, it does not overwrite and says so. The 22 planted traps cannot make commands run on the host.
- Killing the session process by force on Linux and WSL2 leaves nothing, not even hostile descendants of the sandbox.
- **Host commands.** Arguments containing spaces, quotes, a trailing backslash, empty strings and Korean arrive at the probe on macOS, Linux and WSL2 exactly as on screen. Stopping ends the process tree.
- **Windows (D-5).** The whole app including UI and session process runs inside WSL, and calling Windows executables and access to `/mnt/c` are blocked inside the sandbox. The "host" is that WSL. The README has the installation procedure. The native build refuses, pointing to that procedure.

**Gates turned on.** CP-04, CP-08, CP-14 on Linux and WSL2, `sandbox-linux-restricted`, CodeQL.

**Tickets.** Implement the decision of #8. If a new decision is needed, revise ADR 0001.

### 8.8 M5. The GUI replays the same records and runs by itself

**Goal.** The rune GUI attaches without changing `core` or the protocol.

**Needed first.** The code of M3. Running itself on three OSes needs the code of M4.

**Order.** First replay on screen the records collected in M2b and M3, then connect `client`.

**Deliverables.** `app`, `pages::{chat, sessions, diff}`, `features::approval` and `shared` of `apps/gui`. `Markdown`, `AnsiLog`, `TextArea` and `DiffView` of `rune-kit`. The Renovate rules for rune and the 7-day check. Colors use `Kit::neutral`.

**Exit conditions.**

- In CI on three OSes, the headless GUI replays the same records, every field tied to an approval is in the accessibility tree, and it sends the same commands as the TUI. The session list and diff screen also show the same items and lines as the TUI on the same examples.
- Replaying hostile records (broken characters, very long lines, deep nesting, images and links) does not die by a signal and makes 0 connections.
- The owner runs one cycle with a real model in the GUI. Korean input, focus and copy are checked by hand on each OS. Headless tests cannot test the input method.
- **Attach the TUI and GUI to one session together.** Approving in one shows the result in the other. Killing the GUI by force, the TUI's conversation continues, and a reopened GUI shows the same state.
- **rune PR.** One rune PR opened by Renovate fails in `repo-rules` before it is 7 days old, is not merged automatically, and after the Korean check per OS is written the owner merges or closes it.
- There are no changes to `core`, `pi`, `protocol`, `boundary` or `policy` because of the GUI. If there are, write the reason. An idle window draws no frames.

**Gates turned on.** CP-10, 11, 12, 13 of the GUI. Binary size report. The 7-day check of rune.

**Tickets.** "The rune GUI's screen layout, the boundary of core, rune pinning and upgrades" of #1.

### 8.9 M6. Closing v1

**Goal.** An acquaintance builds and uses it by reading only the README.

**Needed first.** The code up to M5.

**Deliverables.** The finished README (including remaining risks, the meaning of host command and push approvals, container ports, recommended key and token), third-party notices, the first numeric budgets, a git tag.

**Exit conditions.**

- `fresh-clone` passes without cache on three OSes. A person who is not the author builds from the README only and finishes one cycle in each of the two UIs.
- On the release candidate `live-llm` succeeds, and the owner runs the real model test with their own key and leaves the result.
- CP-01 through CP-14 are all required and `docs/critical-paths.md` has no blanks.
- The numeric budgets and the measurements behind them are in `docs/evidence/`.

**Gates turned on.** The ratchet of numeric budgets.

### 8.10 M7. Panels beside the conversation

**Goal.** Both UIs show and handle the agent's state and work. This is what the owner asked to have released from v1's exclusion list: files, git, runtime environment, background jobs, MCP status, guidance, memory.

**Needed first.** The code of M5. The order with M6 need not be kept.

**Order.** The common frame (section 2.4) and the first two features on it, then six tracks at once: status and slash menu / files and `@` / git / sessions / environment and jobs / guidance, memory, to-dos.

**Deliverables.** What was made first is this.

- **Runtime environment.** Paths read and written, allowed domains, hosts approved in this session, repositories that can be pushed to, ports, sandbox, program versions. All are values confirmed outside. Versions are read from installed files without running programs. Secrets and where they are do not show. The place to turn web search on and off and the list of this session's search queries are here too ([ADR 0020](adr/0020-web-search.md)).
- **git.** The difference between branch and upstream (as of the last fetch), where this session's commits are and why they were kept aside, the result of push, the command to fetch kept commits. The result of push comes only from approval records. "Request a commit" and "request PR text" only put text into the input box. No branch switching, ref deletion or fetch.
- **Pull requests and CI.** The user opens a pull request for a branch that this session has pushed, sees the GitHub Actions and commit statuses of its commit, and can hand the end of a failed log to the agent. The agent only proposes the title and body ([ADR 0023](adr/0023-pull-requests.md), CP-33).
- **Model and cost.** Choose the model and reasoning effort, and see tokens, context, cost, compaction and retries. What is chosen stays in the session and is the same when reopened. Model and tokens are values pi says. Cost is an estimate that the proxy counts from the API's `usage`, and the proxy keeps the session's limit too. Only the fast mode and the fallback model for refusals that the user chose are written into requests by the proxy ([ADR 0015](adr/0015-cost-limit.md), CP-26).

On top of that there is one more entrance that the six tracks share.

- **Slash menu.** Typing `/` at the very start of the text brings up our panels and commands and pi's commands. Matches show even while composing Korean. If names overlap, ours wins. A name that does not exist is not sent to the model.

**Exit conditions.**

- Each feature has one test that runs end to end with a real session process and pi and a fake model. Both UIs show the same.
- Each panel writes where its values came from, and an approval always appears on top of it.
- The owner approves the new CPs.

**Gates turned on.** CP-15, CP-16.

## 9. Risks and what is excluded

### 9.1 Risk register

| # | Risk | Signal | Response |
|---|---|---|---|
| R1 | pi does not run in the sandbox of some OS | S3 fails | the same test with goose. Reopen the harness decision |
| R2 | using the TUI or GUI on WSL2 is uncomfortable | Korean input, clipboard and a workspace on `/mnt/c` were not tested (S3) | checked by hand in M2b and M5. The conditions for looking at native again are in [ADR 0009](adr/0009-sandbox-per-os.md) |
| R3 | rune breaks or stalls. It does not accept outside PRs. It was created on 2026-10-22 and has no release. Of its own last 60 full test runs seen on 2026-12-23, not one succeeded ([macOS](https://github.com/anomalyco/rune/actions/workflows/macos-tests.yml), [Linux, Windows](https://github.com/anomalyco/rune/actions/workflows/linux-windows-tests.yml)). The cause is unknown | our GUI tests fail on a rune PR | upstream's green light is not taken as grounds. rune is not used outside `apps/gui` |
| R4 | the toolchain does not match rune | S2 fails, rune's pin changes | the alternative of section 2.8 |
| R5 | a pi upgrade breaks the extension or RPC. A new LLM field is caught by the allow list | contract tests, `tsc`, `live-llm` fail | stay on the pinned version. If needed, go to the SDK host step of ADR 0002 |
| R6 | the way of holding a push does not work on real GitHub or large repositories | S4, user reports | refuse and have it pushed again (S4) |
| R7 | **A memory defect in the UI loses the host account.** It remains even with separate processes | the signals of section 2.6 | open the matter of confining the UI |
| R8 | the gate is slow and gets turned off | Stop or push time, `--no-verify` | check only changed crates |
| R9 | CI's disk or time is short | out of disk, macOS jobs queueing | split with nextest |
| R10 | an agent lowers the bar | the gate file mark in the PR summary | there is no blocking device, only the owner looking (section 6.3) |
| R11 | the state space of the specification is large. | measurements of S6 and M3, replay failure | small bounds for PRs, large bounds weekly. Replace replay with a hand-written test |
| R12 | the scope that was not cut is large. Unmerged PRs pile up long | limit exceeded, number of stacked PRs | stop and ask the owner (D-4). Merge from the earliest PR |
| R13 | macOS `sandbox-exec` is written as deprecated in the man page (confirmed locally) | escape tests fail on a new macOS | CP-05 refuses to start. Decide a replacement with an ADR |
| R14 | it is unknown whether the competing product clause of Anthropic Commercial Terms D.4 applies ([terms](https://www.anthropic.com/legal/commercial-terms)) | | the owner checks |
| R15 | **An approved host command hands over the whole account.** A compose file or build script written by the agent can read home and send it out. It can also reach the UI socket and approve later requests by itself. "Once each time" means something only up to the first hostile command | not visible on the approval screen | the warning on screen, each approval good for one execution only, README. It cannot be blocked technically |
| R16 | approval fatigue. If `xcodebuild` is asked about every time, one presses without reading (inference) | approvals per day counted in M3 | write the count in `docs/evidence/` and the owner looks again at "not remembered" |
| R17 | the session process stays behind or its state diverges | CP-08, CP-11 fail | make running sessions visible in the session list and able to be ended. Send the whole state again |

### 9.2 What was left out on purpose

What M7 released is in section 8.10. The below stays left out.

- Only the harness layer features in M7's list are made. ACP was put in in M7 ([ADR 0017](adr/0017-editors-over-acp.md)).
- Terminal, subagents, MCP OAuth login. The owner has not decided yet. Web preview was decided to be added as a built-in browser ([design](design-browser.md)).
- A mode that turns approvals off, an "always allow" button, interactive host commands.
- Adding write paths or loopback ports during a session. git remotes outside GitHub. Server tools of the LLM API; only search is done with a request made outside ([ADR 0020](adr/0020-web-search.md)). Calls to the GitHub API from inside; the user's own pull requests and CI go out from outside ([ADR 0023](adr/0023-pull-requests.md)). Git LFS, tags, branch deletion.
- A resident daemon that outlives sessions, remote access, a settings screen.
- Coverage gates, screen pixel comparison, time-based performance gates, real model calls in PRs.
- Regular CI for Intel macOS, arm64 Linux, arm64 Windows. Turned on when users of that platform appear.
- Subscription login, a second model maker as a requirement. Everything must be usable with an Anthropic key alone.

## Appendix A. Tool verdicts

### Adopted now

For each tool, what cheaper ones do not catch is written. When there is nothing left to write, it is removed. CI-only and supply chain tools are in sections 6.1 and 6.2.

| Tool | What only this catches | When |
|---|---|---|
| rustfmt, clippy, Cargo lint | format, banned APIs, an ignored `Result`, panic, exceptions without a reason, unused dependencies | M1a |
| `arch-check.mjs` | newly made dependencies and FSD direction violations. Cargo allows anything declared | M1a |
| cargo-nextest | ends a hung process test and makes flaky a failure | M1a |
| proptest | input splits and path notations that a person did not think of | M1a |
| cargo-mutants | tests that only run and check nothing | M1a |
| Swatinem/rust-cache | only reduces CI time. Removed if no effect is measured | M1a |
| `vt100` and `portable-pty` (dev) | escape output not seen with an in-memory screen, failure to restore the terminal | M2b |
| Quint and TLC | protocols that break in rare orders, a Rust state machine that moves differently from the specification | M3, trial in M0 |
| `tsc --noEmit`, Biome, `node:test` | the extension's types, format and forbidden imports, behavior | M3 |

### Later and rejected

| Tool | Verdict |
|---|---|
| Stateright | if an order bug that replay missed actually appears. Visits every order of the Rust `step` directly in small bounds |
| StrykerJS, vitest | under the conditions of section 4.4 |
| cargo-fuzz, Kani, Miri | when the first bug appears in a parser or pure `unsafe` appears |
| cargo-shear | if the toolchain is pinned to 1.99.1 |
| dist, provenance attestation, macOS and Windows signing | when a binary is first given to others |
| `CODEOWNERS` | if the agent gets a separate GitHub identity (section 6.3) |
| hand-written TLA+ | rejected. Quint uses the same checker and connects to Rust |
| Verus, Creusot, loom | rejected. The cost of maintaining proofs is high, or they solve problems we do not have |
| lefthook, Nx, moon, just | rejected. They give nothing more than `gate.sh` and plain hooks |
| ESLint and typescript-eslint | rejected. 8.77.0 does not support TypeScript 7 ([npm](https://registry.npmjs.org/typescript-eslint/latest)). Biome is used |

## Appendix B. First review (2026-12-23)

Fable 5.2 (xhigh) looked at the earlier design and gave conditional approval. Only what changed afterwards is written.

- B-1 (host git running on an untrusted repository): the design of pushing from the host was dropped and the proxy holds the request. The way back through `gh` was narrowed in 2B-1.
- G-01 (an agent can edit the gate and merge): the owner dropped the separate account proposal. The hole remains (section 6.3).
- S-06 (make `Action` push only): host commands and domains came back by the owner's decision (R15).
- **Rejected**: putting off mutation to M3, deleting the session list, diff and real model test. The owner demanded them.
- **Minor ones not taken**: M-04 (a Linux launcher in M1b), the power cut test of C-06, G-08.

## Appendix C. Second review and third revision (2026-12-23)

The same reviewer looked at the design changed after the first and gave conditional approval. All ten items were accepted. **This revision itself was not reviewed again.**

| ID | What was fixed |
|---|---|
| 2B-1 blocker | the working directory of host commands to the two of root and empty directory. `gh` is refused at the root. The `.git` rule by the results of S3 (section 2.7, CP-14) |
| 2B-2 blocker | what is needed first per milestone, the list of the owner's tasks, stacking PRs (section 8, section 6.3) |
| 2M-1 | header and body of the LLM request by an allow list. Tool definitions inside messages and URL images and PDFs, which the review did not raise, are blocked too (section 2.6, CP-06) |
| 2M-2 | domain requests tied to the host, not the connection (section 2.7, invariants 3 and 7) |
| 2M-3 | the proxy makes the push request anew. Capability allow list (section 2.7, S4) |
| 2M-4 | fixed sentences on the push screen, a token without the Workflows permission (section 2.7) |
| 2M-5 | approval fields whose values the conversion changes are refused. The only exception is a line break in an argument (section 2.7) |
| 2M-6 | `loopback_ports` of the policy file (section 2.7, CP-04, CP-08) |
| 2M-7 | build ID, short socket path, start and end order. On Windows a random pipe name instead of an owner check (section 2.6, section 8.4) |
| 2M-8 | a new value per start in the request ID, an eighth run. Waiting limit: requests 3 and limit 2 instead of the review's 1 (section 4.2) |

Also reflected together: the results of S1, pi 1.10.0, the license, the settling of D-2, D-3 and D-5, minors, and S-18 and A-07 of the first.
