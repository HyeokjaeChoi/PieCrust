# M7 design: memory, MCP, undo, terminal, subagents, hooks and plugins

This is the design of those features in [master plan](master-plan.md) 8.10 that touch a trust boundary. Long-lasting decisions are in the ADRs, and the rest of what is needed when building is written here. A section whose work is fully built is deleted.

- The CP and test names written here are a **plan**. The PR that builds them adds them to `critical-paths.md` (the owner merges it). CP-19 is the plan mode of `m7/guidance`. If a number collides with another line of work, the PR that builds it uses the next free number.
- "Inside" is inside the sandbox, "outside" is the session process. Everything that comes from inside can be forged.
- Size: S is within a day, M is two or three days, L is more than that for one person.
- Sections 4, 6, 7, 8 and 9 are among the "things the owner has not yet decided" of master plan 9.2. When the owner decides, that line is changed.
- Numbers this document uses: CP-17, 18, 20~23, 27, 29. ADR 0010, 0011, 0013, 0014, 0018.

| Order | Work | Size | What must exist first |
|---|---|---|---|
| 1 | [Local MCP and the MCP panel](#2-local-mcp-servers) | S~M | nothing |
| 2 | [Memory](#1-memory) | S~M | guidance panel (`m7/guidance`) |
| 3 | [Remote MCP and the fourth approval](#3-remote-mcp-servers-with-a-token) | L | 1 |
| 4 | [Explorer](#7-subagents) | S~M | `m7/jobs`, `m7/guidance` |
| 5 | [Fork](#5-fork-and-undo) | M | session list (`m7/sessions`) |
| 6 | [File undo](#5-fork-and-undo) | L | 5 |
| 7 | [MCP login](#4-mcp-servers-that-need-a-login-oauth) | L | after 3 is actually in use |
| after the owner decides | [Web search](#8-web-search) | M | cost limit ([ADR 0015](adr/0015-cost-limit.md)) |
| after the owner decides | [Hooks, then plugins](#9-hooks-and-plugins) | L | skills and commands, 1 |
| recommended to postpone | [Terminal](#6-terminal) | L | `!command` |

---

## 1. Memory

Decision and reasons: [ADR 0010](adr/0010-memory-only-by-the-user.md).

### What the user sees

- When the agent calls `remember`, it appears in the conversation as a tool call. Nothing is saved yet.
- The rail's `지침과 기억` ("guidance and memory") has two tabs, `지침` ("guidance") and `기억` ("memory") (GUI ⇧⌘M opens this panel and goes to the `기억` tab. `/기억` ("/memory") does the same). The TUI has `/기억`. Saved memory is on top, this session's proposals below.
- Proposals and saved text are drawn in both UIs **as the literal characters, not as Markdown**.
- For each saved memory: the whole text, the date, and the name of the session it came from (`지워진 세션` ("deleted session") if it is not in the list). `지우기` ("delete") and `이 세션에서 온 것 모두 지우기` ("delete all that came from this session").
- For each proposal: the whole text and `저장` ("save") below it. A saved proposal is not removed; it stays in place as `저장됨` ("saved"). Always above them: "다음에 여는 세션부터 이 폴더의 모든 대화에 들어갑니다. 비밀은 넣지 마세요. 모델 제공자에게 전달됩니다." ("From the next session you open, this goes into every conversation in this folder. Do not put secrets in it. It is sent to the model maker.")
- On deletion: "지운 글은 지금 열려 있는 세션과 제안한 대화에는 남아 있습니다." ("The deleted text remains in sessions that are open now and in the conversation that proposed it.")

**When buttons and keys are accepted** follows the rules of the approval card.

- For 1 second after the list moves, `저장`, `지우기` and `이 세션에서 온 것 모두 지우기` are not accepted. Saving or deleting something, a proposal being added or disappearing, a notice appearing or going away above the list, and the list newly arriving on the screen all count as moving. It is counted from when the key or button was pressed, not from when the app handled it. If handling was late and the keys pressed in the meantime cannot be known, it redraws and counts again.
- `저장` is accepted only after the last line of that proposal has been on the screen. The GUI puts the button below the text, and the TUI tracks whether the last line has been drawn.

### What runs where

| Piece | Place | What it does |
|---|---|---|
| `features/remember/index.ts` | inside | The tool `remember({text})`. `text` is 1~1,024 bytes of UTF-8 (the same as the save limit), other fields are rejected. All it does is answer at once: "Proposed. The user decides whether to keep it. It takes effect in a later session." |
| `piecrust_client::memory::proposals(&Session, &Memory)` | UI | Reads as JSON the `input` of successful tool calls named `remember` in the transcript, takes out `text` and turns it into `DisplayText`. The same text once. From the front in the order they came, up to 20 unsaved ones (saved ones among them stay in place). For the rest, only the count |
| `policy::memory` | outside, pure | Format, limits, adding and deleting, the text to put into the prompt |
| `boundary::memory` | outside | Locks, reads, changes and writes. Makes the text given to the model at start |

**There is no new path from inside to outside.** The proposal is already in the transcript that comes today. Even if code inside forges a tool call, all that happens is that one more proposal is shown.

### Data

`<policy folder>/memory.json`. One per workspace.

```json
{"version":1,"entries":[{"text":"…","session":"16 hex","kept":1766500000}]}
```

- **The text is the key.** The same text is saved only once. So there is no ID, and the same request arriving twice gives the same result (the rule of `Ask`).
- One text 1 KiB, all together 16 KiB. Beyond that, saving is refused and the reason is given. Nothing is truncated. The file is read only up to 64 KiB.
- When changing: take an `flock` on the policy folder (waiting up to 5 seconds), read, write to a temporary file, fsync and rename. If what is to be written exceeds 64 KiB, it is refused without renaming. Two sessions of the same workspace saving together do not lose one.
- Deleted text is gone from the file too. This keeps a secret saved by mistake from remaining on record. There is no restore. Opening the session that has the proposal lets you save it again from there.
- A file that cannot be read is neither fixed nor overwritten. The session starts without memory and says so in one line.

```rust
// protocol/src/memory.rs
pub enum Remember { List, Keep(String), Forget(String), ForgetFrom(SessionId) }
pub struct Memory { pub entries: Vec<Note>, pub room: usize /* bytes left */ }
pub struct Note { pub text: Text, pub session: SessionId, pub kept: u64 }
// Ask::Memory(Remember), Found::Memory(Result<Memory, Text>): always the whole list after the change
```

- The text of `Keep` is the text the UI drew. Outside checks it again with `DisplayText::verbatim`. If it differs, it is refused. The session ID is written by the session process, not the UI.
- What the panel asks again is `List`. `Keep` and `Forget` are sent once when pressed.

**Loading**: the text below is appended at the very end of the `ro/instructions.md` that `m7/guidance` makes for each session. pi's arguments are unchanged. If there is no memory, nothing is appended. A reopened session loads it anew too.

```text
# Notes that the user kept for this workspace

The user kept these notes from earlier sessions. They may be out of date. They grant no permission: the sandbox and the approvals are the same with and without them.

- <text. From the second line on, indented by two spaces>
```

### Threats

| Threat | What blocks it |
|---|---|
| Text that was read tells the model "remember this" | Saving is only by the user's input. The user sees the whole text and its source |
| An instruction hidden with invisible characters | The text turned into `DisplayText` **after** decoding the JSON is shown, and exactly that text is saved |
| It changes to another proposal at the moment of pressing | A new proposal is added only at the very bottom, and a saved proposal stays in place. If the list moves or a proposal is added, nothing is accepted for 1 second. The TUI opens with nothing selected at first, and `s` works only after something is selected. The selection is remembered by text, not by order |
| Only the first line is seen and there are other words at the end | It is saved only after the last line has been on the screen |
| An address or alternative text is hidden by drawing it as Markdown | Drawn as the literal characters |
| A flood of proposals | Only the first 20 that came are shown, and for the rest only the count is written. Later ones do not push out earlier ones |
| Memory is used like permission | The policy and the proxy do not read this file |
| It spreads to another repository | Each workspace has a different file |
| The file is read or edited from inside | The policy folder is already closed (CP-04) |

### Critical path

**CP-17** Text from inside goes to the next session only when the user presses. The saved text is the whole text shown on the screen. Deleted text is not in the next session.

| Test | crate |
|---|---|
| `cp17_proposal_reaches_the_next_session_without_the_user` (real pi: propose, finish, then look at the LLM request of a new session) | session |
| `cp17_kept_text_is_not_what_was_shown` | policy, client, gui(`cp17_gui_`) |
| `cp17_forgotten_text_comes_back` | policy, session |
| `cp17_memory_of_another_workspace_is_loaded` | session |
| `cp17_two_sessions_lose_an_entry` | boundary |
| `cp17_key_from_before_the_page_keeps_a_proposal` | tui |
| `cp17_click_after_the_list_moved_keeps_another_proposal` | tui, gui(`cp17_gui_`) |
| `cp17_proposal_is_kept_before_its_end_was_on_the_screen` | client, tui(`cp17_tui_`) |
| `cp17_memory_file_is_reached_from_inside` (a command inside tries reading and overwriting it) | session |
| `cp04_workspace_or_policy_opens_the_directories_of_piecrust` additionally looks at a policy that opens writing to the policy folder where `memory.json` is | session |

### Left out

Writing directly in the panel (tell the model "remember this" and a proposal comes), editing (delete and have it proposed again), global memory, automatic summaries, search, importing other tools' memory, hiding proposals.

### Files

New: `crates/policy/src/memory.rs`, `crates/boundary/src/memory.rs`, `crates/protocol/src/memory.rs`, `packages/pi-extension/src/features/remember/index.ts`, `apps/{tui,gui}/src/pages/memory/`. A line or two: `ask.rs`, `asks.rs`, `client/src/lib.rs`, `EXTENSION_FILES`, the place in `start.rs` that writes `ro/instructions.md`, the menu and the rail.

---

## 2. Local MCP servers

Decision and reasons: [ADR 0011](adr/0011-mcp-servers.md).

### What experiments showed (pi 1.10.0, macOS, real Seatbelt sandbox)

| Question | Result |
|---|---|
| With `--no-extensions`, if PieCrust's extension calls `createMcpExtension` | Only the built-in MCP is turned on. If `createTransport` is given, pi starts the server with that transport |
| Does it tolerate a read-only `agent/` | It does. Editing or moving `mcp.json` from inside gives `Operation not permitted` |
| The repository's `.pi/mcp.json` | Ignored with `--no-approve`. The planted command did not run |
| Does an LLM request containing MCP tools pass `policy::llm` | It passes (`exposure: "direct"`). So does the `__pi_deferred_placeholder__` that pi adds |
| Interrupting while running | A server that existed from before stays alive. Only the call in progress gets `MCP request aborted` |
| Interrupting while idle (`Settle::All`) | The server dies, and pi starts it anew at the next call |
| If a server dies by itself | That call gets `MCP connection closed`, and it is started anew at the next call |
| How to read the state | pi does not give the extension the state. Watch the start, the answers to `initialize` and `tools/list`, and the close of the transport that the extension gave |
| A missing program and an unreadable program | Both are `spawn EPERM`. They cannot be told apart inside the sandbox |

### What the user sees

- The rail's `MCP 서버` ("MCP servers") (⇧⌘K), in the TUI `/MCP`. The path of the settings file and next to it "command에 적은 글은 모두 샌드박스 안에서 읽힙니다" ("All text written in command can be read inside the sandbox").
- For each server, the name, `로컬` ("local"), command and state (starting, running with the tool count, off, failed to start), as a "report from inside the sandbox". The tools' names and descriptions (up to 300 characters). For a server that failed to start or is off, the error and the last 20 lines of stderr.
- If the first `tools/list` fails, that session has no tools of that server. It says so and says to look at `read_paths`.
- The model reads the text inside a tool's `inputSchema`, but the panel does not show it. The panel says so.
- If there is no configuration: "MCP 서버가 없습니다. 이 파일에 적으면 다음 세션부터 씁니다" ("There are no MCP servers. Write them in this file and they are used from the next session") and the path of `mcp.toml` (home is `~`). The execution environment panel does not show PieCrust's folders (CP-15), but here it is shown because it is a file the user will make.
- If the repository has `.mcp.json`, `.pi/mcp.json`, `.cursor/mcp.json` or `.vscode/mcp.json`: "이 폴더에 MCP 설정이 있습니다. PieCrust는 읽지 않습니다." ("This folder has MCP configuration. PieCrust does not read it.") There is no button. Only whether it exists is checked (links are not followed); the content is not read.
- pi's `/mcp` is removed from the menu. If names are the same, PieCrust's wins.

### Configuration

`<policy folder>/mcp.toml`. Read once when a session starts. The same rules as the policy file: for an unknown key, a wrong type or an unreadable file, it says why and does not start. If it does not exist, there are no servers.

```toml
[servers.docs]
command = ["/opt/homebrew/bin/docs-mcp", "--quiet"]

[servers.linear]
url = "https://mcp.example.com/mcp"
token = true
allow = ["get_issue", "list_issues"]
```

| Field | Rule |
|---|---|
| name | `[a-z0-9]+(-[a-z0-9]+)*`, up to 32 characters. pi treats `-` and `_` as the same and splits names with `__`, so `_`, `--` and `-` at either end are not accepted. Up to 16 servers |
| `command` | 1~64 strings, 4 KiB each. There is no shell. If an environment is needed, `/usr/bin/env A=b program` (text written here can also be read inside). An item starting with `~` is rejected: pi replaces it with the sandbox's home |
| `url` | Section 3 |
| `command` and `url` | Exactly one |
| `env`, `headers` and other keys | Error. It says "비밀은 샌드박스에 넣지 않습니다" ("Secrets are not put into the sandbox") and "command에 적은 글도 안에서 모두 읽힙니다" ("Text written in command can also all be read inside") |

Outside makes `agent/mcp.json`: `{"mcpServers":{"docs":{"command":…,"args":[…],"exposure":"direct"}}}`. The only places where pi expands values are `env` and `headers`, so there is nothing extra to block for `${…}`. If there is not a single local server, this file is not written and the extension does nothing. pi's start arguments do not change.

### Data

```rust
// protocol/src/mcp.rs — Ask::Mcp, Found::Mcp(Result<Box<Mcp>, Text>)
pub struct Mcp { pub file: Text, pub servers: Vec<Server>, pub not_read: Vec<Text> }
pub struct Server { pub name: Text, pub place: Place }
pub enum Place { Inside { command: Vec<Text> }, Remote(Box<Remote>) } // Remote is in section 3
```

`Sourced` is `Outside`. The state from inside is not here; it is read from each server's note `piecrust.mcp.<server>`: `{"state","error","output","tools":[[name, description]],"more"}`, within 14,000 bytes (tools beyond that are counted in `more`). Up to 32 notes per session. The UI uses only those with a name that outside knows, and sanitizes the text again (`piecrust_client::mcp_servers`).

### The extension inside

`mcp-tools` calls `createMcpExtension` only when `agent/mcp.json` exists, and makes the same `StdioTransport` that pi uses and wraps it. This class cannot be imported by package name, so it is read from `pi-mcp` next to pi's `cli.js`. If raising pi's version changes its place, the session test fails.

### Threats

| Threat | What blocks it |
|---|---|
| The repository starts a server | The repository's configuration is not read. `agent/mcp.json` is read-only |
| A server touches the outside | It is pi's child, so the same sandbox, the same proxy, the same termination |
| A server wants a secret | There is no key to give. Remote HTTP is recommended. It says that what is written in `command` can be read inside |
| State or tools are forged | They are marked as a report from inside, and only names that outside knows are used |
| A tool description steers the model | Not blocked. What the steered model can do stays the same |

### Critical path

**CP-18** Only the servers that the user wrote in `mcp.toml`, and the local servers of plugins whose content the user read and turned on, are started (plugins are in section 9). Local servers run only inside the same sandbox as pi. `mcp.toml` has no key that takes a token value, `env` or `headers`. All text written in `command` can be read inside the sandbox.

| Test | crate |
|---|---|
| `cp18_server_of_the_repository_starts` | session |
| `cp18_local_server_runs_outside_the_sandbox` | session |
| `cp18_sandbox_changes_the_servers` | session |
| `cp18_session_starts_with_an_unreadable_configuration` | session |
| `cp18_unreadable_configuration_starts_a_session` | policy |
| `cp18_secret_has_a_place_in_the_configuration` (`env`, `headers`, `token = "…"`) | policy |
| `cp08_local_server_outlives_its_session` | session |
| `cp12_panel_of_the_servers_shows_another_state_than_theirs` | session |

### Left out

A global list used for all folders, turning on and off and restarting during a session, `env`, a time limit setting (pi's 60 seconds), `codemode` and `deferred` (calls are hidden inside a script), a button that imports the repository's configuration.

### Files

New: `crates/policy/src/mcp.rs`, `crates/boundary/src/mcp.rs`, `crates/protocol/src/mcp.rs`, `crates/client/src/mcp.rs`, `packages/pi-extension/src/features/mcp-tools/index.ts`, `apps/{tui,gui}/src/pages/mcp/`. A line or two: the same places as in section 1, and `Refusal::Mcp` in `lib.rs`.

---

## 3. Remote MCP servers with a token

Decision and reasons: [ADR 0011](adr/0011-mcp-servers.md). The reference is [MCP 2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http) and the version before it ([2025-11-25](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)). The new version removed `initialize` and sessions, but most servers that exist now are on the old version, so both are spoken.

### What the user sees

- The approval card (same color as push, 1 second):

```text
PieCrust 승인 · MCP 호출
이 도구를 부를까요?
서버         linear
주소         https://mcp.example.com/mcp
도구         create_issue
인수의 크기  57바이트
인수         {
               "title":"로그인 오류",
               "body":"첫 줄\n
               ↳ 둘째 줄"
             }
이 요청은 사용자의 계정으로 서버에 전달되고 되돌릴 수 없습니다.
샌드박스 안의 어떤 프로그램이든 보냈을 수 있습니다.
답은 에이전트와 LLM 제공자에게 전달됩니다.
```

In English the card reads: "PieCrust approval · MCP call. Call this tool? Server, address, tool, size of the arguments (57 bytes), arguments (the sample title means \"login error\", the body \"first line, second line\"). This request is sent to the server with the user's account and cannot be undone. Any program inside the sandbox could have sent it. The answer is passed to the agent and the LLM maker."

- With `token = false` the first sentence is "이 요청은 서버에 전달되고 되돌릴 수 없습니다." ("This request is sent to the server and cannot be undone.")
- The panel: address, state, token, tool list (name, the server's description, `매번 물음` ("asks every time") or `자동 허용` ("allowed automatically"), number sent without asking). The number is counted per tool. This is because the last name can be chosen from inside. A name that is in `allow` but not in the server's list is written too, so that typos and renamed tools are visible. All of this is known outside. The description is marked as "서버의 말" ("the server's words").
- A call that does not ask leaves one line in the conversation: `묻지 않고 보냅니다 · MCP · linear · get_issue {"id":7}.` ("sending without asking"). The arguments are up to 200 characters.
- States: `아직 부르지 않음` ("not called yet"), `응답함 · 14:03` ("answered"), `token 없음` ("no token"), `token을 받지 않음` ("token not accepted"), `오류 · 까닭` ("error · reason"). It does not say "연결됨" ("connected"). The new version has no lasting connection.
- With `token 없음`, the command that puts it in is shown. PieCrust's screen does not accept a token. The address can only consist of the characters below, so pasting it is safe.

```sh
security add-generic-password -s PieCrust -a 'mcp https://mcp.example.com/mcp' -T "" -w
```

### There is one rule

**`tools/call` asks unless its name is in `allow`.** A server without a token and a tool that only reads are the same. Some servers have a secret in the path of the address, so one cannot say "no token, so anyone may", and the `readOnlyHint` that a server attaches is the server's word. The user writes frequently used read tools in `allow`.

**What `allow` means.** All code inside can call that tool with any arguments. It can send inside material to that server, and **if it is a read tool, it can pull everything the token can read into the inside.** The model does not have to be the caller. What was pulled out can go out again to allowed domains and the LLM. So a line is left, it cannot exceed the number below, and it does not go out while planning.

### Flow

```mermaid
sequenceDiagram
  participant P as pi (inside)
  participant X as proxy (outside)
  participant A as approval (outside)
  participant S as remote server
  P->>X: initialize
  X-->>P: answer made from constants
  P->>X: tools/list
  X->>S: tools/list (once per session, with the token)
  S-->>X: the tools
  X-->>P: only name, description, inputSchema
  P->>X: tools/call
  X->>A: McpCall
  X-->>P: start as SSE, a comment line every 60 seconds
  A->>A: approval, intent to disk
  A->>X: Approved<McpCall>
  X->>S: newly made tools/call, once
  S-->>X: result
  X->>A: result to disk
  X-->>P: result
```

### The inner face: `POST /mcp/<name>`

One path is added to the proxy's listener. If there is an `Origin`, the `Host` is wrong, or `x-api-key` is not the session token, it is rejected as now. An unknown name is 404.

What outside writes in `agent/mcp.json`: `url` is `http://127.0.0.1:<port>/mcp/<name>`, `headers` are `x-api-key: <session token>` and `authorization: none`, `exposure: direct`, `timeout`. If there is an `Authorization`, pi does not start OAuth. Its value is discarded.

**`timeout` is a formula: `WAIT` (1,800 seconds) + `proxy::MCP_TIME`.** pi's clock measures the whole time from when it sent and is not rewound by comment lines. If it is shorter than that, pi takes a call approved at the last moment to have failed, and the model asks for the same thing again. `MCP_TIME` is the longest time one honest call spends apart from waiting for the user: 5 seconds for each question ahead of it, 60 seconds for restarting a session, 600 seconds for the answer, six connections. It does not go as far as covering code inside that floods questions and delays its turn further.

| method | Answer |
|---|---|
| `initialize` | A constant: the version received (`2025-03-26`~`2025-11-25`, if unknown `2025-11-25`), `{"tools":{}}`, the name `PieCrust` |
| `notifications/cancelled` | 202. If `requestId` is a call of this server that has not gone out yet, it is withdrawn. If it has gone out, it cannot be changed |
| `notifications/initialized` and other notifications | 202. Discarded |
| `ping` | `{}` |
| `tools/list` | This session's list. The server is asked only the first time, and failure is remembered too. If the first list fails or there is no token, that session has no tools of that server |
| `tools/call` | Below |
| other methods, batches, duplicate keys, bodies over 128 KiB | JSON-RPC error |
| GET, DELETE | 405 |

**Of what comes from inside, only the tool name and arguments of calls that were approved or allowed by name reach the server.** Headers, `_meta`, `progressToken`, cursor and client information are read and discarded. The only thing pi resends on its own is on a 404 when there is a session ID, so no session ID is given. Refusals and failures are answered as a result with `isError: true`.

On the old-version face, pi does not close the HTTP request even when it aborts or times out. Instead it sends `notifications/cancelled` in a new POST. So for an MCP call, "the requester left" is this notification or a dropped connection. A cancel that arrives before its call is remembered for 10 seconds, up to 64 per server, and the next single call with that number is ended without asking. pi counts numbers from 1 for each client, so all are forgotten when a new client sends `initialize`.

Up to 32 requests are held at once, of which up to eight are calls that ask.

**Silence gets cut off (experiment).** If nothing is sent on a held call, pi's HTTP client cuts it at 302 seconds. With SSE comment lines (`:`) sent, the result was received even past 400 seconds. The interval is `Limits::breath` (60 seconds), the same as for host commands. It was seen once by hand that a call approved after 330 seconds gave its result to real pi. No `id:` line is written in this SSE. If it is, pi tries to resume after a cut.

### The outside client

- `https`, 443, public addresses, no redirects. `tunnel::https` is used (the host that is `&'static str` is widened to `Host`). If the host is in `denied_domains`, the session is not started.
- `url`: a user name, port, query or fragment is not accepted. The path is `[A-Za-z0-9._~/-]`.
- The headers sent are only constants and outside values: `Accept: application/json, text/event-stream`, `Content-Type`, `Authorization: Bearer <token>`, `MCP-Protocol-Version`, `Mcp-Method`, `Mcp-Name` (the tool name), and for the old version `Mcp-Session-Id`. The new version's `_meta` gets only the version, client name and version, and empty capabilities. So the server cannot ask for the user's paths (roots).
- **Choosing the version**: decided before any call, once per session. The new version's `tools/list` is sent first. A connection failure, 3xx, 401, 403 and the errors that exist only in the new version (-32020 through -32022) are a failure as they are. For another error, it starts with the old version's `initialize`. Empty capabilities and constant client information are sent, followed by `notifications/initialized`. An old server that answers without a session is done with the first request. The received session ID must be visible ASCII within 4,096 characters.
- Pagination is done outside. Up to 10 pages, 256 KiB, 64 tools. A tool name is `[A-Za-z0-9_.-]{1,64}`. Tools that do not match or are over the limit, those whose `inputSchema` is not an object and those containing `x-mcp-header` are left out, and their number is written in the panel. pi turns `.` and `-` in names into `_`, so of tools that collide that way only the first to come is kept. The description is turned into `DisplayText`, up to 4 KiB. The top-level description the model receives and the description in the panel are the same. **Text inside `inputSchema` (property descriptions, enum) goes to the model as the server wrote it and is not shown in the panel.**
- `x-mcp-header` is the new version's mark saying to send part of the arguments in a header too. The specification says the client MUST support it, but this is substituted by not offering such tools at all. If a server that uses it is met, the header is computed from the approved arguments and added.
- The answer is one JSON or SSE. From SSE, only the response with our `id` is taken out. The server's requests, notifications and progress are discarded and not answered. The answer is up to 8 MiB and 10 minutes.
- From the result, only `content`, `structuredContent` and `isError` are written anew and given inside. `text` as is, `image` and `audio` only after checking the base64 and the format, `resource_link` and `resource` turned into text. An unknown kind becomes one set sentence. Nobody opens links.
- On a 401, it does not retry even once and changes the state to `token을 받지 않음`.

The token is read once at first use and remembered for the session (the same shape as the git token's `OnceLock`). Even if called from inside, the Keychain question is not repeated. The account name is the address, so if the address is changed in `mcp.toml`, the old token does not go. It must be visible ASCII within 4 KiB. It is used from sessions opened after it was put in. On Linux without the Secret Service, it is a file next to the git token, and `/` in the name is written as `%2F`.

### The fourth Action

```rust
// policy::mcp
pub struct McpCall { server: Name, address: Address, tool: ToolName, arguments: String }
impl McpCall { pub fn parse(server: &Remote, tools: &Tools, params: &Json) -> Result<Decision, Refusal> }
pub enum Decision { Ask(McpCall), Allowed(AllowedCall) } // AllowedCall is made only here
```

- `arguments` is the parsed JSON written out again as one line. **This text is shown on screen, recorded, and sent out exactly.** Characters that `DisplayText` would change, and combining characters at the very start of a string or more than four in a row, are written as `\uXXXX`. As JSON it is the same value, so text containing emoji is not rejected either. The key order and number notation are as received.
- The limit of a call that asks is `SIZE_LIMIT` 64 KiB, like other requests. It is measured on the size after growing with `\uXXXX`, and beyond it the call is refused without asking.
- A tool that is not in this session's list is refused without asking.
- The proxy's sending function takes only `Approved<McpCall>` or `AllowedCall`. There is no way to call it with anything else.

| Place | What changes |
|---|---|
| `policy::approval::Action` | `McpCall(McpCall)`. `hold` 1 second. `fields`: `["mcp", server, address, tool, arguments]` |
| `policy::approval` | `Effect::StartMcpCall(Approved<McpCall>)`. The same arm as push in `RequesterGone` and `unknown`. `is_command` does not hold for it |
| `policy::recovery` | True in `may_have_run`. `None` in `pushes`. An old build cannot read a record containing this line, and says so and does not start |
| `proxy::Question` | `Mcp(Box<HeldCall<McpCall>>)` and `AllowedMcp(Box<HeldCall<AllowedCall>>)`. The same shape as `HeldPush`: `call()`, `caller()`, `send(self, …)` |
| `boundary::approvals` | `Waiting::Mcp`, `Report::Called`. The order is the same as for push: record intent, send, record result, notify. Calls that do not ask also pass through here (below) |
| `protocol::approval::What` | `McpCall { server, address, tool, arguments }`. Short name `MCP · linear · create_issue` |
| `client::asking::Card` | This is the place both UIs share. The arguments' JSON is split into lines after `{ [ ,` **outside strings**, after `\n` inside a string, and every 42 columns inside a string. **A line that starts inside a string always starts with `↳`.** Otherwise a value like `"x\", \"role\": \"admin"` looks like a new key. Indentation and `↳` are `Part::Ours`. **Joining the `Part::Value` gives text that differs from the sent text by not a single character.** 42 columns fits even the GUI's smallest window. A narrower TUI also puts `↳` before the lines it splits itself |
| `session::news` | "보냈습니다" ("sent"), "보내지 않았습니다" ("not sent") |

**What the result means**

| The server's answer | Result |
|---|---|
| A result with our `id` that is not `isError` | Success |
| `isError: true`, a JSON-RPC error, a 4xx that is not 408, `input_required` | Failure. The reason is the server's words |
| Failure before sending the first byte (name, connection, TLS) | Failure. Not sent |
| **Everything after the first byte was sent that is none of the lines above**: 3xx (not followed. 303 usually means "done, and the result is over there"), 408, 5xx, 202, a dropped connection, a timeout, too large an answer, broken JSON, an unknown format, only answers with another `id` arriving, SSE that ended without a response | **Result unknown**. Not sent again |

A 404 in the old version means the session has ended. It was not processed, so it is a failure, and the session ID is forgotten so that the next call starts anew. This call is not sent again.

**Calls that do not ask** are not sent by the proxy on its own either. They go to the place in charge of approvals (`boundary::approvals`), and there pass three things in turn.

1. Up to 100 per message the user sent. It is 0 before the first message and becomes 0 on interrupt. A message cannot be made from inside, so the number cannot be reset. When it is used up, the last line says so, and later calls are refused and the model is told why.
2. One line goes into the conversation. If it does not go in, the call is refused.
3. **After that** it goes out. If interrupted in between, it does not go out.

It is not written in the approval record. Up to four at once per server, and the fifth is refused without waiting. This is because if it were made to wait, it could go out after an interrupt.

**Plan mode** (CP-19): while planning, **all** remote `tools/call` are refused. Those written in `allow` too. Unlike allowed domains, this is something outside sends with the user's token attached, and PieCrust does not know whether the tool only reads. Both kinds are a `Question` that `Approvals` receives, so there is one place that refuses. A call that was waiting for its conversation line is also withdrawn. `tools/list` works.

**Interrupt**: a waiting call disappears. A call that has gone out cannot be undone, like a push, and is answered `이미 시작했습니다` ("it has already started"). In the new version closing the stream is cancellation, but it cannot remove what the server has already done, so it is not used.

**Quint**: in the state machine an MCP call moves exactly like a push. So no name is added to `Action`, and it is written that `Push` means "something that cannot be undone once it goes out: push and remote MCP calls". The number of states does not grow. The text to fix is the header's "there are three requests", the "push" of items 5 and 8, and the comment on line 69. The replay test of `policy` runs the same record once more with `McpCall` put in the place of `Push`. If the two behaviors diverge, that test breaks.

### Data

```rust
pub struct Remote {
    pub address: Text, pub token: Token, pub state: State, pub tools: Vec<Tool>,
    /// Names that are in `allow` but not in the server's list.
    pub missing: Vec<Text>, pub left_out: u64,
}
pub enum Token { NotUsed, NotRead, Missing { account: Text }, Stored }
pub enum State { NotCalled, Works { at: u64 }, TokenRefused { at: u64 }, Failed { why: Text, at: u64 } }
pub struct Tool { pub name: Text, pub about: Text, pub asks: bool, pub sent: u64 }
```

`mcp_token: Arc<dyn Fn(&Address) -> Result<Option<SecretString>, String> + Send + Sync>` is added to `Start` and `World`. Tests give their own.

### A malicious or changed server

| What it does | What happens |
|---|---|
| Hides instructions in a tool description | The model reads them. Not blocked. Only invisible characters are exposed. All it can do is the inside's work and things that ask. The approval card has no description |
| Changes tools during a session | The list is the one received once per session. A changed name is refused |
| Changes the meaning of the same name in the next session | Cannot be known. Even with the definition pinned, the same definition can do something else, so definitions are not compared. The description of `allow` says so |
| Gets another server's tool called | That server's tools also ask if not in `allow`. The card has the server's name and address |
| Puts a link or resource in the answer | It goes only as text. If the model tries to open it, the domain policy looks at it |
| Moves the token with a redirect | Not followed |
| Sends requests over SSE (sampling, elicitation, roots) | Discarded. Capabilities were not announced |
| Talks or stays silent endlessly | 8 MiB, 10 minutes |
| A fake `id` or several responses | Only the first response with our `id` |
| Deceives the screen with error text | `DisplayText`. In the conversation as "서버의 말" ("the server's words") |

On the side of an attacker inside: flooding calls runs into the 5-second interval and the 16-place queue that push and host commands share. So even honest calls ask only one per 5 seconds. With a tool written in `allow`, inside material can be sent to that server. It is the same risk as an allowed domain.

### Critical path

"MCP call" is added to the sentences of CP-01 and 06, and "MCP calls **that ask**" to 02, 03 and 08. A new **CP-20**: of what comes from inside, only the tool name and arguments of calls that were approved or whose name is in `allow` reach a remote MCP server. A call whose name is in `allow` goes out without an approval or an approval record. Instead, one line is left in the conversation first, it goes out only up to a set number per message, and it does not go out after an interrupt or while planning. Of the server's answer, only the tool list and the result of that call reach the inside.

The list of tests is in [critical-paths.md](critical-paths.md).

Tests use only a fake MCP server on loopback and the fake TLS of `Outside`. No real servers or accounts are used. `testkit` gets one fake server that speaks the old and new versions, and the tests of `proxy` imitate a misbehaving server for each line of the table.

### Left out

- **HTTP servers on this computer** (`http://127.0.0.1`. The Figma desktop app is like this). It was left out because it makes an exception to the rule that the proxy connects only to public addresses. If wanted, a path is added that connects to a set port only when `url` is loopback. The rule for asking is the same.
- Headers other than `Bearer`, ports other than 443, servers on a private network.
- resource, prompt, elicitation, sampling, list change notifications, resuming a dropped SSE. A long call of an old server that relies on resuming becomes "result unknown".
- Pinning and comparing tool definitions, "allow for this session".

### Files and order

1. `Json`, `parse`, `write` and `quote` of `policy/src/llm.rs` are shared. They are not moved.
2. `policy/src/mcp.rs` and `mcp/{call,tools,message}.rs`: `url` parsing, inner requests, tool list, answers. Pure, with 0 mutants.
3. The text of `policy::approval`, `recovery`, `specs/approval.qnt`.
4. `proxy/src/mcp.rs` and `mcp/{held,upstream}.rs`, the host in `tunnel.rs`.
5. `boundary/src/approvals.rs`, the token in `lib.rs`, `mcp.rs`.
6. `protocol`, `client::asking`, the card color and panel of both UIs.

Item 3 is about approvals and the specification, so it is reviewed separately. A PR that contains `specs/` and `critical-paths.md` is merged by the owner.

---

## 4. MCP servers that need a login (OAuth)

Decision and reasons: [ADR 0014](adr/0014-mcp-sign-in.md). The references are [MCP 2026-07-28's Authorization](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization), [RFC 8252](https://www.rfc-editor.org/rfc/rfc8252) (loopback), [RFC 9207](https://www.rfc-editor.org/rfc/rfc9207) (`iss`) and [RFC 7009](https://www.rfc-editor.org/rfc/rfc7009) (revocation). **Built last of all, after section 3 is actually in use.** There is nothing new to ask about and no new path inside. There is only one more place where section 3's token comes from.

### What the user sees

```toml
[servers.notes]
url = "https://mcp.example.com/mcp"
oauth = true
# issuer = "https://auth.example.com"   the login server that gave the client_id. The two are written together
# client_id = "…"   when the server does not accept program registration. Not a secret
# scope = "read"    when narrowing below what the server asks for
```

1. The server in the MCP panel has `로그인 필요` ("login needed") and `로그인` ("sign in").
2. On pressing, outside finds out where to sign in. When that is done, `로그인 계속` ("continue sign-in") appears, and it shows what is below. Nothing is opened here yet. The key that opens is not Enter (in the TUI it is `y`), and the second click of a double click does not open either.

```text
로그인하는 곳     https://auth.example.com
token을 받는 곳   https://mcp.example.com/mcp
로그인 결과를 받는 곳   https://…        only when the host differs from the place to sign in
달라는 권한       notes:read notes:write
이 token은 … https://mcp.example.com 전체에서 쓸 수 있습니다.   only in that case
이 시스템에는 로그인을 둘 저장소가 없습니다. …                   only in that case
이 곳들이 같은 서비스인지 보세요. 아니면 그만두세요.
[브라우저에서 열기]
```

In English: "Where you sign in; where the token is received; where the sign-in result is received; permissions asked for; this token can be used on all of https://mcp.example.com; this system has no store to keep a sign-in in; check that these places are the same service, and stop if not; [Open in browser]."

3. When you sign in in the user's browser, the browser shows "PieCrust로 돌아가세요" ("Go back to PieCrust") and the panel shows `로그인됨` ("signed in"), where you signed in, and the scopes. If the list was not received when the session was opened: "이 서버의 도구는 작업과 계획 모드가 끝나면 불러옵니다. 그래도 나오지 않으면 다음 세션부터 쓸 수 있습니다" ("This server's tools are loaded when the work and plan mode end. If they still do not appear, they can be used from the next session"). At that time the session process sends pi `/mcp reconnect <server>` once. It does not call the model, it does not appear as a user message, and only pressing sign-in starts it.
4. `로그아웃` ("sign out"). If the server does not answer that it revoked: "이 컴퓨터에서는 지웠습니다. 서버에서는 아직 쓸 수 있으니 그 서비스의 설정에서 끊으세요." ("It has been deleted on this computer. It can still be used on the server, so revoke it in that service's settings.")

If it is cut off while running, that call fails and the panel becomes `로그인 필요`. If the server says the scope is insufficient (403 `insufficient_scope`), `권한이 더 필요함` ("more permission needed") and `다시 로그인` ("sign in again"). **The browser never opens by itself.** A call made from inside cannot start a sign-in.

### What runs where

| Piece | Place | What it does |
|---|---|---|
| `policy::mcp::oauth` | pure | Reads `WWW-Authenticate`, the two metadata documents, the registration answer, the token answer and the returning request line. Makes the address to open and the bodies to send |
| `proxy::mcp::oauth` | outside | Requests (https, 443, public addresses, outside `denied_domains`, no redirects. Answer 64 KiB, 10 seconds). The listener for the return. The state of one sign-in, refresh, sign-out |
| `boundary::oauth` | outside | Reading and writing to the Keychain or Secret Service, the lock between sessions |
| UI | the user's screen | Opens the address when the user presses. The GUI uses `Tx::open_url`, the TUI passes it as one argument to `/usr/bin/open` or `xdg-open`. If it cannot open, it shows the address |

There are no new dependencies. SHA-256 and random numbers are those of the rustls already there, base64 is the proxy's.

### Sign-in

1. Send `tools/list` without a token and receive a 401. If `resource_metadata` is on the same host, read that; otherwise read `/.well-known/oauth-protected-resource<path>` and then the root one, in turn. A `resource_metadata` of another host is not read (ADR 0014). The document's `resource` must be the same string as `url`. The root document may write only the origin, and then it is shown that the token works for that whole host. If they differ, both what the server wrote and what we expected are said. What is done before comparing is the same as when reading the address in `mcp.toml`: lowercase the host and drop the dot at its end. `:443`, a trailing `/`, `%` notation, the case of the path, a user name and `#` are not reconciled.
2. Go to the **first** of `authorization_servers`. If `issuer` was written, go to the one with the same string, and if there is none, stop. Read the RFC 8414 and OpenID places in the specification's order. Stop if the document's `issuer` differs from the requested one by even one character, if `code_challenge_methods_supported` has no `S256`, or if an endpoint is not https and 443.
3. Open a listener on any port of `127.0.0.1`. The return address is `http://127.0.0.1:<port>/callback`.
4. If there is a `client_id`, use it. If not, register **every time you sign in** (name `PieCrust`, `token_endpoint_auth_method: none`, `application_type: native`, the one address above). So there is no registration to remember separately, and the port may change. If the server gives only clients with a secret, "이 서버는 아직 지원하지 않습니다" ("This server is not supported yet").
5. Scopes: `scope` if present, otherwise what the 401 said, otherwise `scopes_supported`. When signing in again, combine the previous ones with what the server asked for in addition (if `scope` was written, only that). If the login server announces `offline_access`, add it.
6. The address: `state` and the PKCE verifier are 32 random bytes. `resource` is put both here and in the token request. If the address the login server announced already has a name that is in IANA's OAuth list (such as `request_uri`, `response_mode`), stop: it could become a request different from what was shown on screen.
7. A returning request is looked at only when it is `GET /callback?…`, the `Host` is that address and the `state` is the same. Otherwise give a 400 and **keep waiting.** If there is an `iss`, compare it character for character with the noted `issuer`, and if the server announced it gives one but there is none, discard it. An error text that came with it is then not shown.
8. Exchange the code for a token, write it to the store, read it again to check, and only then say `로그인됨`.

What the browser is given is one page made of constants (`Content-Security-Policy: default-src 'none'`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`). One sign-in at a time per session, 10 minutes. Starting another server's sign-in discards the earlier one. If the code has already been sent, that sign-in goes through to the end.

### Data

One JSON in `PieCrust` / `mcp-oauth <address>` in the Keychain (Secret Service on Linux), up to 16 KiB. On Linux it is written through the stdin of `secret-tool`: every process sees the arguments. If it cannot be written, the sign-in holds only for that session.

```json
{"version":1,"issuer":"…","token_endpoint":"…","revocation_endpoint":null,"client_id":"…",
 "resource":"…","scope":"…","access":"…","expires":1766500000,"refresh":null}
```

```rust
// Added to Ask. The answer is always Found::Mcp (the current whole).
McpFollow(u64), McpSignIn(Text), McpSignOut(Text)
// Added to Mcp. A different number each time the sign-in goes one step
version: u64
// Added to Remote. None for a server that is not oauth
sign_in: Option<SignIn { step: Option<Step>, said: Option<Text>, tools_come_later: bool }>
enum Step { FindingOut, Ready(Ready { at, result_to, scope, whole_host, lasts, page }) }
// Added to the Token of section 3
SignedOut, SignedIn { at: Text, scope: Text, kept: bool, missing: Option<Text> }
```

`McpFollow(version)` answers when things have changed since then, and at once if no sign-in is running. While a sign-in runs, the UI sends it again each time it receives an answer. A `SignIn` that comes twice answers with the same address of the waiting sign-in. A `SignOut` that comes twice has nothing to do.

**Refresh**: done if less than 60 seconds remain just before sending. Take `~/…/oauth.lock` (PieCrust's state folder, shared by all sessions), read the Keychain again, and if another session has already changed it, use that. A new token is **saved before it is used.** A new token is asked only of the saved token endpoint. On `invalid_grant`, delete the item and `로그인 필요`. A sign-in without a refresh token is deleted only when the access token ends. One 401 alone does not delete it. Per session and per server, after asking the login server, it does not ask again within 60 seconds. If asking fails, or the new token being refused too repeats, that time doubles, up to 16 minutes: code inside must not set how fast the login server is called. When the server accepts a new token, it goes back to the beginning. In the meantime the remaining token is used until it really ends. A refused one too: it may have been refused because of arguments sent by code inside, and that must not be allowed to block the user's calls. If it has ended, what was said before is repeated. If saving fails, it is used only in this session and this is said. Such a session does not go back to the old sign-in left in the store. A store that does not answer is not taken to mean there is no item.

**A `tools/call` that received a 401 is not sent again even after a refresh.** One approval is one time (CP-03). It answers failure, and the next call uses the new token.

**Sign-out**: send the refresh token and the access token to `revocation_endpoint`, and delete them regardless of the answer. If deleting fails, this session uses them no more, and it says that the next session may use them again. If a code is being exchanged for a token, wait for that to finish and then revoke that token. If that host differs from the token endpoint, it is treated as absent: the refresh token goes only to the place that gave it. Other sessions see before their next request that the length of `oauth.lock` changed and read the store again.

### Threats

| Threat | What blocks it |
|---|---|
| A server points to someone else's login server to obtain another service's token | The two places are shown side by side. `resource`. The server's address is what the user wrote. **The rest remains** (ADR 0014) |
| A sign-in is triggered from inside | Only the UI's `SignIn` starts it. A 401 only changes the state |
| A login server writes only the authorization endpoint as someone else's to receive the code | If the host differs, `로그인 결과를 받는 곳` ("where the login result is received") is shown. PKCE and `iss` do not block this |
| A server makes outside send requests to any host | A `resource_metadata` of another host is not read. Only public addresses and 443, only outside `denied_domains`, no redirects. The server chooses the login server's host: **when the user presses, up to three GETs that read documents and one registration do go** |
| Another program or web page puts an answer into the return place | 32-byte `state`, `Host` check. A wrong answer cannot end the wait |
| The place is reached from inside | The sandbox reaches only the proxy's port (CP-04). Even if `loopback_ports` happens to have the same port, it does not know the `state` |
| The code is stolen | PKCE. The verifier goes outside the process only in the token request |
| The login server is swapped (mix-up) | Comparison of `issuer` and `iss`, a different `state` per sign-in |
| Something else is opened through the address the server has opened | Only https and 443, visible ASCII. One argument without a shell. Only after the user presses |
| A token remains on screen or in logs | `SecretString`. Of the token endpoint's answer only the error code (`[a-z_]`) is shown |

### Critical path

"OAuth's code, verifier, refresh token" is added to the sentence of CP-06. A new **CP-22**: a sign-in starts only when the user presses, and only the answer that came to that sign-in is accepted. The refresh token goes only to the token endpoint of the place signed in to.

| Test | crate |
|---|---|
| `cp22_sandbox_has_a_sign_in_started` | proxy |
| `cp22_answer_of_somebody_else_is_taken` (`state`, `Host`, `iss`, a second answer, another method) | proxy |
| `cp22_wrong_answer_ends_the_wait` | proxy |
| `cp22_metadata_of_another_is_used` (`issuer`, `resource`, no S256, http, another port, redirect) | policy, proxy |
| `cp22_code_goes_to_a_host_that_nobody_was_shown` | proxy, client |
| `cp22_refresh_token_goes_to_another_place` | proxy |
| `cp22_two_sessions_refresh_at_once` | proxy, the lock is boundary |
| `cp22_sign_out_leaves_something_behind` | proxy |
| `cp22_sign_in_opens_without_the_users_word` | both UIs |
| `cp06_oauth_secret_is_shown_or_seen_inside` | session |
| `cp03_mcp_call_is_sent_again_after_a_refresh` | proxy |

All of them are in `docs/critical-paths.md`.

Tests use only a fake login server on loopback and a fake store in memory.

### What was not checked

It has never been tried with a real login server. Whether a prompt appears when a rebuilt program reads a Keychain item made by the session process was not checked either (the agent does not use the Keychain). After it is built, the owner has to try it by hand with one real server.

### Left out

Client secrets, device code sign-in, signing in again by itself, login servers that are not on 443, choosing when there are several login servers, PieCrust's client document, multiple accounts.

### Files

New: `crates/{policy,proxy}/src/mcp/oauth.rs`, `crates/boundary/src/oauth.rs`. Changed: `policy/src/mcp.rs`, `protocol/src/{ask,mcp}.rs`, the saving in `boundary/src/{start,secret}.rs`, `client/src/mcp.rs`, the MCP panel of both UIs.

---

## 5. Fork and undo

Decision and reasons: [ADR 0013](adr/0013-undo-opens-a-new-session.md).

### What experiments showed

**Cutting the record** (pi 1.10.0, fake model): if the record is cut before the line of the nth user message and opened with `--session`, the model receives only the conversation before it and the new message. Cutting before a compaction brings the whole original conversation back. The nth user message on screen is the same as the nth one in the record (a record of 18 messages that includes ones sent while a run was going, retries and stops). The record grows no branches.

**Taking and restoring with git** (git 2.54.0, macOS):

| What was done | Result |
|---|---|
| `read-tree -m -u` with a file that git ignores in the way | **Overwrote it without a word.** No saved copy existed either |
| One object of a file to restore was missing | **Changed half and stopped** |
| A file saved after the check ended, while writing | **Was lost** |
| The user runs `gc --prune=now` in a repository whose objects were borrowed | The point broke, and nothing could be taken after that |
| `add -A .` when the settings of a repository inside name a program | **That program ran on the second take** |
| The same repository with "Taking" below | It did not run. It also did not run with only the block on starting anything but git |
| After the agent changed `.gitignore` | Ignored files that had been there before looked like "new files" and were deleted |
| A Korean name in NFD | Changed to NFC. With `core.precomposeunicode=false` it stays as it is |
| `*.txt`, `:(top)odd`, names with newlines, file↔folder, unreadable files and folders, FIFO | "Taking" takes them correctly or says that it could not |
| Time | About 0.1 s when little changed, 0.2 s with twenty thousand files. Only the first time takes 20 to 45 s for twenty thousand |

So **git only takes, and our program does the restoring.**

### What the user sees

- `여기서 갈라내기` ("fork from here") on my message (in the GUI the message's menu; in the TUI `/되돌리기` ("/undo") opens the list of messages). It works only when the agent is idle.

```text
이 메시지 앞에서 새 세션을 엽니다. 지금 세션은 목록에 그대로 남습니다.
[ ] 파일도 그때로
    바꿀 파일 7        고침 5 · 되살림 1 · 지움 1
    그대로 둘 파일 2   에이전트가 돌지 않을 때도 바뀌었습니다
되돌리지 않는 것: commit과 branch, git이 무시하는 파일, .env,
이미 나간 push와 호스트 명령, MCP 호출
```

In English: "A new session opens before this message. The present session stays in the list. [ ] Files back to that time too: 7 files to change (5 modified, 1 restored, 1 deleted), 2 files to leave (they changed also while the agent was not running). Not undone: commits and branches, files git ignores, .env, pushes, host commands and MCP calls already sent."

- Both lists can be expanded to see every name.
- The new session is named `<앞 이름> (갈라냄)` ("<earlier name> (forked)"), and the text of that message is in the input box.
- If files were restored, the start of the conversation says "파일 7개를 되돌렸습니다" ("7 files were restored") with `되돌린 파일을 다시 살리기` ("bring the files back"). Pressing it goes through the same list, and **the earlier session** opens with the files from before the undo.
- If there is no point, it says why and only forks the conversation: "도는 중에 보낸 메시지입니다" ("this message was sent while a run was going"), "그때는 첫 저장이 끝나지 않았습니다" ("the first save had not finished then"), "30일이 지났습니다" ("30 days have passed"), "이 폴더는 커서 담지 않습니다" ("this folder is too large, so it is not taken").

### What runs where

| Piece | Place | What it does |
|---|---|---|
| `policy::points` | pure | Decides the files to change and the files to leave, from the list of runs and the diffs |
| `boundary::points` | outside | The store, the lock, taking, the list, preparing the forked session |
| git that takes | confined | The same sandbox as `read_repository`, plus the right to write the store, **minus the right to start any program other than git.** No network, and the workspace is read-only |
| `piecrust-inside restore` | confined | Changes the files. It sees only the workspace without `.git`, `.env` and `denied_paths`. No network and no store |

The git that opens this store is always a confined git, even for reading. The sandbox that pi runs in does not see this folder (it is the policy folder, so it is already closed).

### Taking

`<policy folder>/points/`. There is one per workspace, shared by all sessions of that folder. Inside are `git/` (objects, index), `points.json` and `points.lock`.

1. Get the changed names with a confined `git ls-files -z -o -m -d --exclude-standard`. The user's `info/exclude` is copied over (`Host::hand`).
2. Choose outside (looking only at `symlink_metadata`). Leave out names ending in `/` (repositories inside), those that are `commit_touches_closed`, and those over 32 MiB. A name that was a file and became a folder is set aside as one to delete. Passed on as it is, a repository inside goes in as a link.
3. Deletions go through `git update-index --force-remove -z --stdin`, the rest through `git add -A --ignore-errors --pathspec-from-file=- --pathspec-file-nul` (`GIT_LITERAL_PATHSPECS=1`). If `ls-files -s` has `160000`, that name is removed too. `write-tree`, `update-ref refs/points/<tree>`.
4. Do 1 once more. The names that remain are **files that could not be taken**. The index may hold their old content, so they are recorded and never touched.

The settings are constants: `core.autocrlf=false`, `core.precomposeunicode=false`, `core.hooksPath=/dev/null`, `core.fsmonitor=false`, `gc.auto=0`, and `* -text -ident -filter -working-tree-encoding -eol -export-subst` in `info/attributes`. So no filter and no line-ending conversion runs, and the bytes stay as they are.

**When**: once in the background when the session opens (the first time takes long). On receiving `Submit`, before sending to pi. When idle, after `settle` and before `bring_out`. All are `spawn_blocking`, so the loop does not stall. A prompt waits only up to 3 s; past that, taking is given up and the prompt is sent without a point.

**Limits**: a folder with more than 50 thousand files or more than 2 GiB is not taken, and this is said. Runs older than 30 days are dropped; if the store exceeds 2 GiB, more are dropped, oldest first; then `git prune`. Deleting a session (`kept::delete`) also drops that session's runs.

### Data

```json
{"version":1,"runs":[{"session":"16 hex","family":"16 hex","message":3,
  "from":"<tree>","to":"<tree>","began":1766500000,"ended":1766500100,"not_taken":["big.bin"]}]}
```

- `message` is which user message of that session it is. An undo is also recorded as one run and has no `message`.
- A run without `from` has no point. A run without `to` is one whose end was not seen (the process died).
- `family` is the ID of the first session that it was forked from. `from: Option<(SessionId, u32)>` is added to `about.json`. In a forked session, the point of an earlier message is found in the earlier session by following this.

### What gets restored (`policy::points::plan`)

Put the runs of the `family` that come after that message's point in time order.

- **The agent's**: the names that changed between `from` and `to` of each run.
- **Someone else's**: the names that changed between one run and the next, and between the last run and now. Also the names that changed before or after a run without `from` or `to`, and the names that changed in a run during which a session outside the `family` was also running.
- If a run changed `.gitignore`, the files that **newly appeared** in that run are someone else's. They may be ignored files that had been there before.
- **Files to change** = those that differ between the point and now, are the agent's, are not someone else's, are not closed files, and are not files that could not be taken on either side.

If there are more than 10 thousand files to change, it is not done. The diffs come from passing all the tree pairs to a single confined `git diff-tree --stdin -r -z --raw --no-renames`.

### Order of opening a forked session

1. The UI sends `Ask::Branch(Look(…))`. The session process takes the present, makes the list and answers. The answer has the trees of the point and of the present.
2. When the user chooses, `Ask::Branch(Make { … })`. **The earlier session's process** makes `sessions/<new ID>/`: the cut record, the cut screen record, `about.json` (model choice and `from`), and, if files are restored too, `restore.json` (the point's tree, the present tree, the names to change).
3. If files are restored too, the UI ends the earlier session. All processes inside end (CP-08).
4. The UI opens it with `Open::Existing(<new ID>)`. The new process handles `restore.json` once **before** starting pi, then deletes it. If another session is running in this folder (`index::is_running`), it does not do it. It takes the present again, and if that differs from the written tree, it does not do it: "그 사이 파일이 바뀌어 되돌리지 않았습니다. 다시 하세요" ("files changed in the meantime, so nothing was restored. Try again").

The cut is made by reading, outside, the record opened with `run_dir::open_record` line by line as JSON and copying up to just before the nth line whose `type` is `message` and `role` is `user`. If the text of that line differs from the text on screen, it refuses. An `Ask` can arrive twice, so the UI picks the new ID and sends it, and if it already exists, the same answer is given.

`되돌린 파일을 다시 살리기` ("bring the files back") takes the same path. The forked session's process takes the earlier session's lock and writes `restore.json` in its folder.

```rust
// protocol/src/branch.rs — Ask::Branch, Found::Branch(Result<Box<Branch>, Text>)
pub enum BranchAsk { Look(Place), Make { id: SessionId, place: Place, files: Option<Trees> } }
pub enum Place { Before(u32), BeforeUndo }
pub struct Trees { pub then: TreeId, pub now: TreeId }
pub struct Branch {
    pub trees: Option<Trees>, pub changes: Vec<(FilePath, Change)>, pub stays: Vec<(FilePath, Text)>,
    pub why_not: Option<Text>, pub made: Option<SessionId>,
}
```

### How one file is changed (`piecrust-inside restore`)

It receives on stdin the name, the present content and the content back then. Both contents come from a confined `git cat-file --batch`. Each name is done separately; if one fails, the reason is written and it goes on to the next.

1. Go down, folders included, without following links (the way `reader.rs` does it). If it has turned into a link, skip it.
2. `rename` the present file to `.piecrust-<16 hex>` in the same folder. Now no one writing to the original name collides with it.
3. Compare what was moved with the "present content" received. If it differs, put it back in place with `hard_link` and skip.
4. Write the content back then to another side name, `fsync`, then give it its own name with `hard_link`. `hard_link` and `symlink` fail on a name that already exists, so a file created in the meantime is not overwritten. If it fails, what was moved is not deleted, and it says where it is.
5. Compare what was moved once more and delete it. If a program that had the file open wrote to it in the meantime, it is not deleted, and this is said (a gap between the comparison and the deletion remains. ADR 0013). Folders that became empty are deleted with `remove_dir` (it fails if not empty).

Only `std` is used. There is no new `unsafe`. The execute permission follows git's, and the rest of the mode follows the present file's.

### Threats

| Threat | What stops it |
|---|---|
| Restoring a file that the user edited | Someone else's is left alone, the list is shown, and the state before the change is taken |
| Losing a file saved after it was shown | It does not start if the tree differs. Steps 2 to 5 close the gap after that |
| Code inside makes it write outside through a link | The earlier session's processes have all ended, links are not followed, and the sandbox blocks outside the workspace |
| The workspace runs a program while taking | Repositories inside are not taken. The sandbox lets only git start. We saw that when one is broken the other still stops it |
| Creating a closed file through an undo | `commit_touches_closed` and the sandbox rules |
| Editing a point from inside | The policy folder is closed |
| Secrets remain in copies of files | Only files that the agent could read are taken. 30 days, and on deleting the session |
| Dying partway | Each name is either finished or leaves a side name. The whole state before the change is taken. The next start finds the side names and reports them |

### Critical path

New **CP-21**: an undo changes only the files in the list that the user confirmed, and only from the content they had when shown. Whatever order it stops or overlaps in, the content from before the change remains. Commits, branches, the index and the earlier session stay as they are.

| Test | crate |
|---|---|
| `cp21_file_that_the_user_changed_is_restored` (property: every order of runs and gaps) | policy |
| `cp21_ignored_file_is_taken_for_a_new_one` | policy, boundary |
| `cp21_edit_is_lost_while_files_are_restored` (writes, deletes, creates and folder-to-link cutting in at each step) | sandbox |
| `cp21_killed_restore_loses_a_file` (`kill -9` at each step) | sandbox |
| `cp21_restore_starts_from_other_files_than_shown` | boundary |
| `cp21_restore_runs_beside_another_session` | boundary |
| `cp21_bytes_come_back_changed` (CRLF, filter, ident, NFD, links, execute permission, odd names) | boundary |
| `cp21_undo_changes_a_commit_a_branch_or_the_index` | boundary |
| `cp21_branch_changes_the_earlier_session` | session |
| `cp21_model_hears_what_was_cut_off` (real pi. Before and after a compaction) | session |
| `cp04_workspace_runs_a_program_while_files_are_taken` (with each of the two barriers turned off in turn) | boundary, sandbox |
| `cp04_restore_writes_outside_the_workspace_or_a_closed_file` | sandbox |
| `cp04_points_are_seen_inside` | session |
| `cp12_undo_and_the_undo_of_it` (both UIs) | tui, gui |

### Left out

Restoring only files, restoring chosen files, restoring someone else's too, points in the middle of a run, undoing commits and branches, a screen listing the points, viewing diffs from the list, a tree drawing of forked sessions. Names where only the letter case changed, and empty folders, do not come back.

### Files and order

1. **Fork** (M): cutting the record, `Ask::Branch`, both UIs. It is useful even without files.
2. **Taking and the list** (M): `policy/src/points.rs`, `boundary/src/points.rs`, the sandbox rules of the git that takes.
3. **Undo** (M): `crates/sandbox/src/restore.rs` and its rules, `restore.json`, cancel.

2 and 3 add sandbox rules, so they are reviewed separately. The same rules for Linux are added after `m7/linux`.

---

## 6. Terminal

**The owner decided to put it in v1, and what was built is in [ADR 0016](adr/0016-terminal.md). Where this section differs, the ADR is right.** At first the recommendation was to build `!command` first and put the terminal off until after v1. The reasons:

- The user already has a terminal, and it does more. A terminal in the app is inside the sandbox, so it cannot start a dev server that is not Node (macOS), `~` is empty, and the user's shell settings are not there.
- The one use of this terminal is "trying things in the environment that the agent sees". `!command` (pi's RPC `bash`) does that. The output stays in the conversation, and neither a new sandbox nor a screen interpreter is needed. The only thing missing is programs that use the screen, such as `vi`.
- The cost is high: one sandbox rule, a screen interpreter running outside, a grid and key input in both UIs, Korean input composition.

### What experiments showed (macOS 27.2.1, zsh and bash. The terminal device is opened outside and only one end of it is given inside)

This was done not with our profile but with a small profile carrying over only the relevant rules.

| Rule | Editing, Ctrl+C, Ctrl+Z, resizing | Processes that survived after the shell died |
|---|---|---|
| The current rules as they are | **Does not work.** The shell starts but `ioctl` is blocked | |
| **Only `file-ioctl` on that device** | **Works.** `less`, `vi` and password prompts too | No right to open the device |
| Also able to open that device by name | Works | **Wrote to a new terminal that inherited the same name, and read the text typed there** |

So the rule is one line. The descriptor received at the start is enough. A device name can be inherited by another terminal of the user after it closes, so **the right to open is not given.**

```scheme
(allow file-ioctl (literal (param "TTY")))
```

- Programs that open `/dev/tty`, and `tty`, `top` and `script`, do not work. The current check at start that `/dev/tty` is blocked stays correct.
- `/dev/ptmx`, opening a new terminal, other terminals open at the time, and `TIOCSTI` (pushing characters into one's own terminal) were denied even under the wider rule.
- If the outside does not read, the program inside waits. With read-and-discard, pouring in 314 MB did not grow the reader's memory. The device ran at about 1.5 MB per second (measured by reading with Python).
- **Reading must go on while ending, too.** Once, waiting for it to die without reading stalled for over 7 minutes. It did not show up on a retry, so the cause is a guess.

### What the user sees

- A bottom sheet opened by `터미널` ("Terminal") in the rail; in the TUI, `/터미널` ("/terminal"). One per session. It starts when opened and dies on `끝내기` ("End") or at the end of the session. Closing the sheet leaves the shell alive.
- A line that is always visible: `샌드박스 안의 출력입니다. 비밀번호나 키를 적지 마세요.` ("This is output from inside the sandbox. Do not type passwords or keys."). Text from the terminal cannot cover this line.
- When it ends, `끝남 · 0` ("ended · 0") and `다시 열기` ("Open again"). The key to get out in the TUI is `Ctrl+]`, and all others go to the shell.
- Stopping the agent's run leaves the terminal as it is. It is the user's.

### What runs where

| Piece | Place | What it does |
|---|---|---|
| Shell | inside, **a second sandbox** | `Inputs` starts one more of the same sandbox (`clear` and `spawn` again). It has only the one rule above in addition. pi's sandbox does not change |
| Terminal device | outside | Opened by the session process. Only one end is given inside. It is read without pause until the shell ends |
| `boundary::terminal` | outside | Reads and builds the grid with `vt100`. **Escapes end here** |
| Screen | UI | Draws the grid. It does not write the received bytes to the user's terminal |

- The shell is `zsh -d -i` (on Linux `bash --noprofile --norc -i`). The only settings it reads are three lines written to `ro/` from outside (ADR 0016). The `HOME` inside is a place that the agent also writes to, so settings planted there could read the text the user types.
- The two sandboxes cannot send signals to each other. The agent can neither open nor read this terminal. Still, if the user runs here a program that the agent edited, that program reads the input. That is why the line above is always there.
- A push or a new host from here asks as it does now. The approval card appears over the terminal, and from then the keys belong to the card. Keys typed earlier are discarded (CP-13).
- A commit made here comes out with the next one that is brought out. `bring_out` is also done on closing. Files changed here count as the user's in an undo (section 5).

### Data

There is no new message kind. It is done with `Ask`. If the screen falls behind, one answer is just late; nothing piles up.

```rust
// protocol/src/terminal.rs — Ask::Terminal, Found::Terminal(Result<Box<Screen>, Text>)
pub enum TerminalAsk {
    Open { rows: u16, columns: u16 }, Size { rows: u16, columns: u16 }, Close,
    Look { seen: u64, back: u16 },     // answers when there is something new or 1 second passes
    Type { at: u64, keys: Vec<u8> },   // up to 4 KiB
}
pub struct Screen {
    pub version: u64, pub typed: u64, pub rows: Vec<Vec<Run>>, pub cursor: Option<(u16, u16)>,
    pub keys: Keys, pub back: u16, pub ended: Option<i32>,
}
pub struct Run { pub text: Text, pub ink: u8, pub paper: u8, pub style: u8 }
```

- `at` is the number of bytes sent so far. If equal, they are written; if smaller, they were already received; if larger, it is refused. So a `Type` that arrives twice is typed only once. The UI sends the next one after receiving the answer and collects the keys in the meantime.
- Only one `Look` is outstanding per UI. Up to 20 answers per second.
- Size up to 200×60, 1,000 past lines. The reading speed is not limited separately. The device is already slow.
- Colors are only the theme's 16, and the color used for approvals is not among them. Other colors are drawn in the default color. Text goes through `DisplayText`.
- Title changes, the clipboard (OSC 52), links, the bell and images are discarded. Queries (DA, DSR) are not answered.

**Dependencies**: `vt100` is currently used only in tests. It is moved to a normal dependency of `boundary`. Opening a terminal uses the safe functions of `rustix` (already in the tree). The two `Cargo.toml` files and the list in `arch-check.mjs` change, so the owner merges.

**Drawing**: the TUI draws the grid as it is. In the GUI it is `rich` spans per line. A grid of this size has never been drawn with rune. **The first task is to draw 200×60 at 20 times per second and measure.** If one draw exceeds 8 ms, draw with `canvas`. Whether Korean takes two cells is also measured then.

### Threats

| Threat | What stops it |
|---|---|
| Drawing a fake approval screen in the terminal | It cannot draw outside its own area. The always-visible line, a color used only for approvals. Keys pressed there go only to the shell |
| Changing the user's terminal with escapes | Only the grid crosses over |
| Reading the user's other terminals or pushing characters into them | Only `file-ioctl` is given on the device. No terminal can be opened by name |
| Getting a password out of the user | Cannot be stopped. The always-visible line says it |
| Flooding output | Line count and answer interval. Reading is on a separate thread |
| Outliving the session | Each sandbox has a watcher (CP-08) |
| A defect in the screen interpreter | A panic ends only the terminal. `vt100` has no `unsafe`, but `vte` under it does (UTF-8 handling). **This is where bytes from inside are read outside, so review reads those lines** |

### Critical path

New **CP-23**: the terminal's content cannot change the screen outside its own area, programs in the terminal are only under the same rules as the agent, and they cannot reach the user's other terminals.

| Test | crate |
|---|---|
| `cp23_terminal_reaches_another_terminal` (`/dev/ttys*`, `/dev/ptmx`, `TIOCSTI`) | sandbox |
| `cp23_survivor_opens_the_next_terminal_of_the_same_name` | sandbox |
| `cp23_terminal_has_more_rights_than_the_agent` (the escape tests once more here) | sandbox |
| `cp23_terminal_draws_outside_its_place` (a collection of escapes, property) | boundary, tui, gui |
| `cp23_key_is_typed_twice_or_out_of_order` | boundary |
| `cp08_terminal_outlives_its_session` (also while output is flooding) | session |
| `cp13_key_for_the_terminal_answers_an_approval` | tui, gui |
| `cp04_agent_reads_the_terminal_of_the_user` | session |
| `budget_terminal_flood_holds_up_the_session` | session |

### Left out

More than one, tabs, the mouse, search, the user's shell settings, 256 colors, images, a button that gives the terminal's text to the model (copy and paste does it), a terminal that outlives the session.

### Files

New: `crates/{boundary,protocol}/src/terminal.rs`, `apps/{tui,gui}/src/pages/terminal/`. Changed: `profile.rs` of `sandbox` (the rule above), `start.rs` (a `spawn` that takes the device), `os.rs`, one `RuleGroup`. Size L. Linux is tested separately after `m7/linux`. There, seccomp has to block `TIOCSTI`.

---

## 7. Subagents

**Build a read-only explorer first, and do not build a subagent that writes.** There are two gains. A long exploration does not fill the context of the main conversation, and a cheap model does the looking-up. Both are gained with reading alone. Writing ones overwrite each other in the same working folder, undo (section 5) cannot tell whose work it was, and an approval card cannot even say who asked (a name from inside can be forged).

### What experiments showed (pi 1.10.0, macOS, real Seatbelt sandbox)

| Question | Result |
|---|---|
| Can one more pi be started inside | Yes. The read-only `agent/` and the inherited environment are enough. It gets the proxy too |
| What is needed | `--no-session` (without it, `EPERM`), a closed stdin (with an open pipe it does nothing and hangs), `--model` (without it, the default model from the settings) |
| What it costs | 0.35 to 0.38 s to the first line, 0.62 to 0.74 s when two run together. 133 to 145 MB each |
| How to know the cost | Each `message_end` has `usage`, and there is no total. It has to be added up |
| On stop | The cleanup kills a child that opened its own session (0.13 s). A child that an extension simply started stays in pi's session and escapes the cleanup (read from the code, not run) |

pi's `grep` and `find` need `rg` and `fd`, which we do not include and which cannot be downloaded inside the sandbox. So the explorer is given `bash`, and only reading commands are let through.

### What the user sees

It shows as one tool call. There is no new screen. The lines change while it runs, and the answers remain when it ends. It is drawn as text from inside, like other tool output.

```text
explore
 › 승인 기록을 읽는 곳 찾기   claude-haiku   7턴 · 3.1만 token · 읽는 중 crates/policy/src/recovery.rs
 ✓ 시험 이름 규칙 찾기        claude-haiku   4턴 · 1.2만 token
```

The two lines mean "find where the approval record is read" (7 turns, 31 thousand tokens, reading) and "find the rules of test names" (4 turns, 12 thousand tokens).

The session's tokens and cost include theirs. A stop ends them together.

### How it runs

Everything runs inside. The outside does not change.

- The tool `explore({tasks: [{task, model?}]})`. 1 to 4 `tasks`, `task` of 1 to 8,000 characters. `model` is one of the names from `ctx.modelRegistry.getAvailable()`; without it, the current model. The tool description says "use the cheapest model for looking things up".
- Each one is started with the watcher that `m7/jobs` uses (`PIECRUST_INSIDE host`). It is a separate session, so both a stop and the cleanup at session end reach it. stdin is closed.

```text
node <pi> --mode json -p --no-session --no-approve --no-context-files --offline
  --no-extensions --extension <ro>/features/explore/child.ts --tools read,ls,bash
  --model <model> --thinking low --append-system-prompt <constant> "<task>"
```

- `<pi>` is `process.argv[1]`, node is `process.execPath`. A `task` that starts with `-` or `@` would be read as an argument, so `Task: ` is put in front.
- `child.ts` blocks a `bash` command that does not pass `onlyReads` of `m7/guidance`. **It is for an honest model and is not a boundary.** The boundary is the same sandbox.
- The child has no `explore`, host commands, `remember` or MCP. So it cannot branch again and has no tool that could ask for an approval. The repository's `.pi/agents` is not read.
- Limits: it is ended at 40 turns or 10 minutes, and the last thing said by then is given as the answer. 1 MiB per line, 16 KiB per answer. Beyond that it is cut and this is written.
- The `usage` of each `message_end` is added up and recorded once with `pi.appendUsage({kind: "explore", …})` when the child ends. Failed and stopped ones are recorded too. pi's `get_session_stats` counts this, so the token display is right. The cost is counted by the proxy.
- It is used in plan mode too. `explore` is added to `plan`'s list of reading tools.

### Limits of cost

The limits above are kept inside, so they bind only an honest model. Code inside can call a model through the proxy without any subagent. What is enforced outside is the session's cost limit ([ADR 0015](adr/0015-cost-limit.md)), and a subagent's requests go through the same proxy, so they fall under it.

### Threats

| Threat | What stops it |
|---|---|
| The child does more than the parent | Same sandbox, same proxy, same token. It has fewer tools |
| A file that was read steers the child | The answer can be tainted. It is the same as the parent reading that file directly |
| The child spends money after a stop | A separate session and a watcher. It is also ended on `AbortSignal` |
| Deceiving about whose an approval is | The card says, as now, "샌드박스 안의 어떤 프로그램이든 보냈을 수 있습니다" ("any program inside the sandbox could have sent this"). No name is accepted |
| Branching without end | The child has no `explore` |

### Critical path

There is no new CP.

| Test | crate |
|---|---|
| `cp08_explorer_outlives_a_stopped_run` (real pi: stop while there is a child waiting for an answer) | session |
| `cp08_explorer_outlives_its_session` | session |
| `cp16_cost_of_explorers_is_left_out` (success, failure, stop) | extension, session |
| `cp19_explorer_changes_a_file` (no `edit`, a writing `bash` refused) | extension |
| `cp12_explorer_says_more_than_the_limit` | extension |

### Left out

Subagents that write, agent files of the repository or the user, ones that keep running in the background, chaining in sequence (chain), a screen to see a child's whole conversation, stopping children one by one, children of children.

### Files

New: `packages/pi-extension/src/features/explore/{index,child}.ts`. A line or two: `EXTENSION_FILES`, `src/index.ts`, `READING` of `plan`. `m7/jobs` and `m7/guidance` have to be there first. Size S to M.

---

## 8. Web search

**This is for the owner to decide.** Master plan 9.2 left the server tools of the LLM API out of 1.0, and section 2.6 blocks them on the ground that "code inside sends out the content of the workspace without approval". Opening search opens one of those. Only how to open it is written here; the code is written after the decision.

**Recommended: open only search, and do not open fetching.** With fetching (`web_fetch`), Anthropic opens on our behalf an address chosen inside. A secret can be put in the address and sent to one's own server, and domain approval loses its meaning. With search the receiver is fixed. Reading a found page is done as now, by asking for the domain.

### What the documentation showed (2026-12-25)

| Question | Answer |
|---|---|
| Which models can do it | All. The basic form is `web_search_20250305`, and the two later versions filter results by code execution ([docs](https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool)) |
| Price | $10 per 1,000 searches, input tokens that the results become are extra. Failed searches are not charged |
| Shape of the answer | `server_tool_use` (the query), `web_search_tool_result` (address, title, encrypted body), citations. They have to be sent back **as they are** in the next request |
| Pausing | On `pause_turn`, it has to be continued by sending with the same tools. When mixed with our tools, the search runs on the next request |
| Data retention | The basic form is covered by ZDR |
| Where to turn it off | An organization admin can turn it off in the Console. Then it is a 400 |
| Who the query goes to | **Not found in the documentation.** If Anthropic uses a search company, it should be assumed to go to that company too |

pi 1.10.0 cannot carry the blocks of server tools. They do not stay in the conversation, so they are missing from the next request, and it cannot continue a `pause_turn` either.

### How it runs

So no tool is added to the requests of the main conversation. **The session process makes a separate small request that only searches.** The checking of LLM requests from inside does not change by a single character. A request with a server tool is refused as now.

```text
inside   the extension's tool web_search({query})
       └ POST <proxy>/search  {"query": "…"}          session token
outside  is it on → check the query → cost limit → make a new request
       model        the one cheapest model (fixed)
       tools        [{type: "web_search_20250305", name: "web_search", max_uses: 1}]
       messages     "search once with this query and sum up the results" + query
       max_tokens   2,048
     ← take only titles, addresses and cited text from the answer and give them as plain text
inside   the tool's answer: the summed-up text and the list of sources
```

- To pi it is an ordinary tool answer. It stays in the conversation, is there when reopened, and following requests are not blocked.
- The main model sees not the whole search results but the summed-up text and citations of up to 150 characters. In return it uses less context. To read more, it opens the page.
- This answer came from the API, but **its content is text from the web.** It is drawn as untrusted text and marked as such.

### What the user sees

- There is a `웹 검색` ("Web search") switch in the run environment panel, not the cost panel. **It starts off in every session.** When turned on, it says once: "에이전트가 정한 검색어가 묻지 않고 Anthropic과 그 검색 회사로 나갑니다. 검색어에는 이 폴더에서 읽은 내용이 들어갈 수 있습니다. 1,000번에 $10이 듭니다." ("Queries chosen by the agent go out to Anthropic and its search company without asking. A query can contain content read from this folder. It costs $10 per 1,000.")
- A mark stays on screen while it is on. Every query sent out stays in that panel in time order. It is written outside, so it cannot be erased from inside.
- It works in plan mode too. It is reading, and it changes nothing with the user's credentials. Search has to be added to the text of CP-19.

### Rules (`policy::search`)

- The body is one `{"query": text}`. Other fields are refused. The inside cannot set the model, the domain list or the count.
- The query is 1 to 300 characters, one line, and refused if it has characters that change when shown on screen. The same rule as approval fields.
- One at a time, 10 per minute, 100 per session. Beyond that it is refused with the reason. This slows sending a secret out in small pieces and makes it show on screen.
- The cost falls under the limit. Before sending, the $0.01 of one search and the worst case of this small request are set aside, and it is counted with `usage.server_tool_use.web_search_requests` of the answer. If the limit does not suffice, it is not sent.

### Threats

| Threat | What stops it |
|---|---|
| Code inside sends a secret it read as a query | **Cannot be stopped.** Turning it on means accepting this. The receivers are Anthropic and the search company, not a server the attacker chose. The limits on length and count and the list that remains reduce the amount and expose it |
| Search results steer the model | The same as a page from an allowed domain. The boundary is still the sandbox and approvals |
| Code inside turns it on | The switch is the UI's word and the session process holds it. There is no way for it to come from inside |
| Using another server tool under the cover of search | The request is made outside. What comes from inside is one query |
| Spending money | The cost limit and the count |

### Critical path

CP-27 **(planned)**: a web search goes out only when the user turned it on in that session, and the only thing that goes out is the query that stays on screen.

| Test | crate |
|---|---|
| `cp27_search_is_sent_before_the_user_turns_it_on` | proxy, session |
| `cp27_more_than_the_words_of_a_search_leaves` (other fields, long text, control characters, newlines) | policy |
| `cp27_search_is_missing_in_the_list_of_the_user` | session, UI |
| `cp27_searches_go_on_past_their_number` | policy |
| `cp26_cost_of_a_search_is_left_out` | policy |
| `cp06_field_from_outside_the_list_is_forwarded_somewhere` (passes unchanged) | policy |

### To decide

1. Whether to open search. **Recommended: open it.** Not being able to find documentation is the gap that shows up most often now, and whoever turns it on knows the price above.
2. Whether to ask for each query. **Recommended: do not ask.** Turning it on is the approval. Asking at every search leads to pressing out of habit, and the list shows the same thing.
3. Whether to give a domain list. **Recommended: none at first.** It does not reduce the queries that go out and only filters results.

### Not checked

Who the search company is and how long it keeps queries, the maximum length of a query (`query_too_long`), whether `tool_choice` can force the server tool to be called, whether the cheapest model uses the query without changing it. The last two can only be learned with paid requests. If it does change it, the list keeps the query written in the answer's `server_tool_use`.

### Left out

Fetching, the later versions that filter results by code, the user's location, choosing the search company, a setting that keeps it always on.

### Files

New: `crates/policy/src/search.rs`, `crates/proxy/src/search.rs`, `packages/pi-extension/src/features/search/`. A line or two: `Order`, `Ask`, `EXTENSION_FILES`, the run environment panel. Size M. The text of master plan sections 2.6 and 9.2, CP-06 and CP-19 is changed along with it.

---

## 9. Hooks and plugins

**This is for the owner to decide.** Master plan 9.2 said that the harness layer builds only what is in the M7 list, and these two are not there. Decision and reasons: [ADR 0018](adr/0018-hooks-and-plugins.md).

**Recommended: build hooks first, and put plugins installed from a folder on top of them.** Without hooks, things like "a formatter after every edit" or "tests before finishing" can only be asked of the model. A plugin is reading existing skills, commands, MCP and the new hooks from one folder, so nothing new runs.

### What the documentation showed (2026-12-25)

| Tool | Times | Where it runs | Hooks of a repository | On failure |
|---|---|---|---|---|
| [Claude Code](https://code.claude.com/docs/en/hooks) | More than 30 | With the user's rights, [outside](https://code.claude.com/docs/en/plugins/security) the sandbox | Run if the folder is trusted | Goes on. `onFailure: "block"` blocks |
| [Codex](https://learn.chatgpt.com/docs/hooks) | The five below and a few more | The user's rights | Each has to be seen and trusted to run. Again if the hash changes | Goes on |
| [Cursor](https://docs.grok.com/build/agents-window/hooks) | The five below and many | The user's rights | Run in a trusted folder | Goes on. `failClosed` blocks |
| [Gemini CLI](https://geminicli.com/docs/hooks/reference/) | Five (named differently) and a few more | The user's rights | If first seen or changed, [warns and runs](https://geminicli.com/docs/hooks/best-practices/) | Goes on |
| [Copilot CLI](https://docs.github.com/en/copilot/reference/hooks-reference) | The five below and many | **Inside if the sandbox is on.** Only the administrator's outside | Run if the folder is trusted | Goes on. `preToolUse` blocks on error and goes on after a timeout |
| [OpenCode](https://opencode.ai/docs/plugins/) | Functions of plugin code | Inside the process | Run | - |
| [pi](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/extensions.md) | Functions of extensions | Inside the process | Run in a trusted folder | Only `tool_call` blocks |

- **Five overlap.** Session start, the user's message, before a tool, after a tool, end. The first five tools above have all of them. [Agent Plugins 1.1.0](https://github.com/agentplugins/agent-plugins-spec/blob/main/spec/1.1.0.md), released on December 16, 2026, also defined only these five as common.
- **Claude Code's hook format is the de facto common one.** Codex and Grok's TUI read the same shape, and Copilot and Cursor translate the tool names.
- **All 57 plugins in the official repository were counted** ([repository](https://github.com/anthropics/claude-plugins-official)). 30 contain skills or commands, 15 `.mcp.json` (9 local servers, 0 that use `env`), 8 `hooks/hooks.json` (one is empty). The largest is 8.4 MB, and the one with the most files has 187.

### To decide

For each question one option is recommended, and what was dropped is written in one line.

1. **At which times it runs.** Recommended: `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop`. Dropped: `SessionEnd` (when a session ends, everything inside ends), `PreCompact` and `SubagentStop` (few use them, and the explorer does not read extensions), `Notification` (PieCrust has its own notifications), `PermissionRequest` (it is the place that answers approvals).
2. **Where it runs.** Recommended: only inside. Dropped: outside hooks approved name by name (they become host commands that do not ask), outside hooks that ask at every run (an approval pops up at every tool call and stops being read. Work that really needs the outside is asked for by the model with `host_command`, as now).
3. **Whose hooks.** Recommended: the user's folder and installed plugins. The repository's are only reported as existing. Dropped: using the repository's hooks after confirmation (the agent edits the scripts that the commands call).
4. **What it can do.** Recommended: block, add text, make it work a few more times. Dropped: answering approvals, changing arguments and results.
5. **On failure.** Recommended: go on and leave it on screen. It blocks if the hook has `"onFailure": "block"`. Dropped: always block (one broken hook makes the session unusable).
6. **Where plugins come from.** Recommended: only from folders on this computer. git addresses later. Dropped: a marketplace and automatic updates (`git clone` does it, and what was read and what runs diverge).
7. **Which format is read.** Recommended: Claude Code's. Then Agent Plugins' `hooks.json` and `mcp.json`. Dropped: a new PieCrust format (there are no plugins to use it), both from the start (in GitHub code search, the files stating the Agent Plugins hook schema numbered 176, and `hooks.json` files containing `PreToolUse` about 30 thousand. Search counts are rough).
8. **Where it is seen.** Recommended: in the GUI, the third tab of `지침과 기억` ("Instructions and memory"); in the TUI, `/플러그인` ("/plugins"). Dropped: a new rail icon (not opened often), a settings screen (the place to see what goes to the model is next to the instructions).

Only the owner can decide three things: whether to build it, whether to stop at hooks alone, and whether a hook that is written as not being a safety device is enough.

### What the user sees

```text
플러그인                                              샌드박스 안에서만 돕니다
  내 훅                                  켜짐
    도구를 쓴 뒤   Edit, Write   "${CLAUDE_PLUGIN_ROOT}/hooks/fmt.sh"
      샌드박스 안의 내용: 12번 돌았습니다. 마지막은 0.2초
  superpowers   7.1.0   ~/src/superpowers     켜짐
    세션을 시작할 때   "${CLAUDE_PLUGIN_ROOT}/hooks/run-hook.cmd" session-start
    스킬 15개
  hookify   0.1.1   ~/src/hookify             꺼짐

  이 폴더에 다른 도구의 훅이 있습니다. PieCrust는 돌리지 않습니다: .codex/hooks.json
```

In English: "Plugins; they run only inside the sandbox. My hooks, on: after a tool is used; content from inside the sandbox: ran 12 times, the last took 0.2 s. superpowers, on: when a session starts; 15 skills. hookify, off. This folder has hooks of other tools; PieCrust does not run them."

- **Times are written in the user's words.** `세션을 시작할 때` ("when a session starts"), `메시지를 보낼 때` ("when a message is sent"), `도구를 쓰기 전` ("before a tool is used"), `도구를 쓴 뒤` ("after a tool is used"), `일을 끝낼 때` ("when work ends"). Tool names are as they are.
- Always at the top: "훅은 편의를 위한 것입니다. 샌드박스 안의 코드가 건너뛸 수 있으니 무엇을 막는 데 기대지 마세요. 막는 일은 정책과 승인이 합니다." ("Hooks are for convenience. Code inside the sandbox can skip them, so do not rely on them to block anything. Blocking is done by the policy and approvals.")
- The name, origin, commands and on/off state are known from outside. How many times it ran and how it ended are the inside's word, so they are written as `샌드박스 안의 내용` ("content from inside the sandbox").
- A list that cannot be used says "쓸 수 없어 돌지 않습니다" ("it cannot be used, so it does not run") and offers no turning on. If turning on or off or reading fails, only the reason and `다시 읽기` ("Read again") are shown. An open screen learns of changes from another window or another session at its next read (when a run ends, when reopened).
- If `plugins.json` is broken, it says its path and what is wrong, and no hook or plugin at all is used until the user fixes it. There is no button to overwrite or delete, only `다시 읽기`. Such a session writes one line in the conversation at every start saying that hooks do not run, with the file and where to look, and a run without a screen writes it to stderr. If there is no file, there is no record; an empty file is a broken one. A half-written record must not turn on a hook that was turned off.
- **Install**: choose `폴더에서 설치` ("Install from folder") and pick a folder. Then what was read is shown: name, version, origin, the time and whole command of each hook, the whole command of each MCP server, the names and text of skills and commands, the names and sizes of the other files (opening shows the text), and **what is not used and why**. Below that: "이 플러그인의 코드는 에이전트가 할 수 있는 일을 모두 할 수 있습니다. 파일을 고치고, 읽은 내용을 허용된 도메인으로 보내고, 비용을 쓸 수 있습니다. 만든 사람을 믿을 때만 켜세요." ("This plugin's code can do everything the agent can. It can edit files, send what it read to allowed domains, and spend money. Turn it on only if you trust its maker.") `확인하고 켜기` ("Confirm and turn on") is accepted only after the last line has come on screen (the rule of section 1). It is a list in a panel, not a card, and does not use the same words as approvals.
- **Update**: `다시 읽기` reads the origin again and shows only what differs. New and changed commands in full, changed files by name and changed lines. The earlier copy runs until it is turned on.
- **Turning off takes effect at once, and turning on from the next session.** Once off, the hook does not start again. Skills already loaded and MCP servers already started drop out in the next session, and the screen says so.
- `지우기` ("Delete") deletes the copy and the record. It does not touch the origin.
- What a hook says in the conversation is drawn as tool output or an extension notification (`Item::Notice`). It does not come to PieCrust's own words (`Announcement`), approval cards or the status line. The extension puts `[훅 superpowers]` ("[hook superpowers]") in front, but that is a name that can be made up inside. What prevents being fooled is not that name but where it is drawn.

### What runs where

| Piece | Place | What it does |
|---|---|---|
| `policy::hooks`, `policy::plugin` | pure functions | Read the hooks JSON, `plugin.json` and `.mcp.json` and split them into what is used and what is not. The values shown on screen and the values given inside are the same values |
| `boundary::plugins` | session process | Reads the folder into memory, writes the copy and hash exactly as read when turned on, and copies the turned-on ones to the session's `ro`. Executes nothing |
| `features/hooks` | extension inside | Reads `ro/hooks.json`, runs the commands at each time and gives the results to pi |
| `PIECRUST_INSIDE host` | inside | Runs one command as a separate session, and when it ends, ends what remains too. The same thing that `jobs` uses |

**The user's folder is the first plugin.** `skills/` and `commands/` are already there, and `hooks/hooks.json` and its scripts are added to it. It is laid out exactly like a plugin, so there is one piece of reading code. Refusing when it points to a place the agent can write is also the same as the rule for skills (`mine`).

```text
<PieCrust's folder>/
  skills/ commands/              already there
  hooks/hooks.json, fmt.sh       my hooks
  plugins/<name>/<hash>/…        installed copies
  plugins.json                   name, origin, hash, on/off. The version is in the copy
<session>/ro/plugins/<name>/…    copies of the turned-on ones. Not writable from inside
<session>/ro/hooks.json          list of hooks to run
<session>/ro/hooks.off           names of the turned-off sources. The same way as plan mode's ro/plan
<session>/tmp/plugins/<name>/    data that a plugin writes. Disappears with the session
<session>/tmp/own-hooks/         data that my hooks write
```

### How one hook runs

It is hooked to pi 1.10.0's events as follows. It is registered at the very end of the extension, so calls blocked by plan mode and PieCrust's internal messages received by `jobs` or `explore` do not reach the hooks.

| Time | pi's event | Accepted results |
|---|---|---|
| `SessionStart` | Starts on `session_start`, and the first message's `input` waits. It has to wait there so that the message comes back when stopped. `source` is `startup` or `resume` | Add text. Put into a section of the system prompt (`systemPromptOptions.sections`) |
| `UserPromptSubmit` | `input`. Messages one at a time in the order sent | Block, add text (as a separate part of the message) |
| `PreToolUse` | `tool_call` | Block |
| `PostToolUse` | `tool_result` | Add text (appended after the result) |
| `Stop` | `agent_before_settle`. Does not run for a run that was stopped or ended in error, or in plan mode | Continue |

- **Command**: `/bin/bash -c <command>`, in the workspace. With `args`, without a shell. The environment is the same as the agent's shell plus `CLAUDE_PROJECT_DIR`, `CLAUDE_PLUGIN_ROOT` and `CLAUDE_PLUGIN_DATA`. `HOME` is the session's, so scripts kept in `~/` are not there.
- **stdin**: one JSON. `session_id`, `cwd`, `hook_event_name`, `permission_mode` (`plan` or `default`) and what belongs to each time: `source`, `prompt`, `tool_name`, `tool_input`, `tool_use_id`, `tool_response`, `stop_hook_active`, `last_assistant_message`. `transcript_path` is not given. pi's record has a different shape, so wrong answers would be read.
- **Tool names**: `bash` is translated to `Bash`, `read` to `Read`, `edit` to `Edit`, `write` to `Write`, and `path` is given as `file_path`. The rest keep pi's names and arguments. A `matcher` only needs to match either the translated name or the original one.
- **Results**: on exit code 0, the JSON on stdout is read. For `SessionStart` and `UserPromptSubmit`, text that is not JSON is also text to add. 2 means block, and the reason is stderr (for `PostToolUse` the text to add, for `Stop` what to continue with). Other codes are failures.
- Fields read: `decision: "block"` and `reason`, `permissionDecision: "deny"` of `hookSpecificOutput` and its reason (or else `systemMessage`), `additionalContext`, `systemMessage` (as a notification). `allow`, `updatedInput` and `updatedToolOutput` are discarded and counted in the panel as "이 훅이 준 `allow`를 쓰지 않았습니다" ("the `allow` given by this hook was not used"). `ask` and `continue: false` of `PreToolUse` and `UserPromptSubmit` are treated as block. Something that meant to ask a person or to stop is not just let through.
- What goes to the model always starts with `[Hook superpowers] …`.
- **The text of `SessionStart` is in the system prompt.** It does not change by a single character during the session, so the prompt cache still matches, and it remains when the conversation is compacted. The name is written for each hook, up to 10,000 characters. A hook's output may mix in text from the repository, but the repository's `AGENTS.md` is already in that place too.
- **The text of `UserPromptSubmit` is not mixed with the user's words.** In pi's record it goes into the message's `content` as a separate part, and that part has a field `"hook": "<name>"`. Text is not searched to split it. `crates/pi` does not read a part with that field as the user's words, so only what the user wrote comes to the conversation, title, undo and input field. The hook's text is shown separately as a hook notification. The extension attaches in `input` a marker that only that session knows, and turns it into a part in `message_end`.

**Time, amount, repetition**

| What | Value | Reason |
|---|---|---|
| Time of one run | 60 s. 1 to 600 s with `timeout` | Other tools range from 5 s to 600 s. With 600 s as the default, a stuck hook eats 10 minutes |
| One command or argument | 4,096 bytes. One line joining all arguments is 4,096 characters. Beyond that the hook is not used | The screen splits longer lines when drawing, so they cannot be shown as they run. Long things go into a script |
| stdout | 1 MiB. Beyond that it is a failure | |
| Text that goes to the model | 10,000 characters per hook. Beyond that it is cut and this is written | Same as Claude Code |
| Number of hooks | 64 per session | |
| `Stop` making it continue | 5 times per user message. Beyond that it ends and says so | Claude Code and Copilot have 8, Cursor 5 |
| Three timeouts in a row | That hook is rested in that session and this is said. One with `onFailure: "block"` does not rest and keeps blocking | So as not to wait 60 s at every tool call |

- The hooks of one time run one at a time in the written order. Once a block comes, the rest do not run. What a hook calls does not call hooks, because a hook is not a pi tool but an ordinary program.
- **Stop.** pi gives `ctx.signal` only in `tool_call` and `tool_result`. So in a session that has hooks that run, the session process adds one line (`stop`) before the stop it sends to pi. It reaches the extension's `input` even while another handler is waiting. When returning waiting messages, it sends a line (`back`) that lets the hooks of running tools go on and releases only the messages. Both lines contain a value that differs per session, so if the user types the same words, they go as an ordinary message. Without hooks they are not sent. The extension at once lets go of the hook, does not start the remaining hooks, and does not continue from `Stop`. Remaining processes are ended by the session process's cleanup (CP-08). With the watcher alone, a hook that ignores TERM lives for about 15 s. All five times were tried with a hook and child that ignore all of TERM, HUP and INT (macOS, real session): pi became idle within 1 to 11 ms, the processes were gone at most 37 ms later, and the session went on. The same holds for the `SessionStart` hook that started before the run.
- **What was not sent comes back to the input field.** pi answers `handled` for a message that a hook blocked and for a message stopped while a hook was running. Then the copy that was outside is put back in the input field, with "보내지 않은 메시지를 입력란에 돌려놓았습니다" ("the unsent message was put back in the input field"). The reason is in the hook notification.
- These limits are kept inside, so they bind only an honest hook. The limits outside are the user's stop and the cost limit.
- The extension's handlers catch exceptions themselves. pi blocks the tool when a `tool_call` handler throws, so our bug would block every tool.

**Relation to approvals.** A hook runs before the tool, and an approval is asked outside when that tool or a program inside tries to cross the boundary. Even if a hook says `allow`, what has to be asked is asked. If a hook itself pushes or goes to a new domain, it is asked then too, and the card says, as now, "샌드박스 안의 어떤 프로그램이든 보냈을 수 있습니다" ("any program inside the sandbox could have sent this"). It does not say that a hook asked, because that is a name from inside.

### How a plugin is read

- **Places**: `.claude-plugin/plugin.json`, `skills/`, `commands/`, `hooks/hooks.json`, `.mcp.json`. If `plugin.json` gives paths starting with `./`, or lists of them, in `skills`, `commands`, `hooks` or `mcpServers`, they are followed [as meant](https://code.claude.com/docs/en/plugins/manifest-reference). `..` and absolute paths are refused. If there is no `.claude-plugin/` and there is an Agent Plugins `plugin.json`, the name and `skills/` are read.
- **Reading**: folders inside the workspace are read with the file panel's confined reader, other places with the code that reads my skills. Links are not followed, and `.git` and `node_modules` are left out (that `node_modules` was left out is written). **What was read exists only in the session process's memory, and that is what the screen shows and what is written to disk on turning on.** What was not turned on does not stay on disk, and it does not matter if the folder changes while reading. `확인하고 켜기` sends the origin and hash that the screen showed, and is refused if they differ from what is held. The folder name of a copy is the hash, so an update does not write over a copy in use. The record is changed after the copy is fully written, and the earlier copy is deleted after that.
- **Limits**: 16 MiB and 1,024 files per plugin, 32 MiB for all turned-on ones together. Skills and commands share the limits of skills (32, 64). Beyond that, not a part of it but the whole plugin is not used.
- **Names**: lowercase letters and digits joined by single `-`, `_`, `.`, up to 64 characters. It becomes the folder name, and there are no two similar-looking names. If there is a plugin of the same name from another place, it is refused and asks to delete that one first. From the same place it is an update. If the name of a skill, command or MCP server collides with one of mine or of an earlier plugin, the earlier one wins, and what was dropped is written.
- **When a session starts**, the hash of the copy is computed again, and if it differs from the record, it is turned off with "확인한 뒤에 바뀌어 꺼졌습니다" ("changed after confirmation, so it was turned off"). Same wording as skills.
- **MCP** (the owner approved on 2026-12-27): only local servers with a `command`, of plugins that the user read and turned on, are started by the path of [section 2](#2-local-mcp-servers). Only `${CLAUDE_PLUGIN_ROOT}`, `${CLAUDE_PLUGIN_DATA}` and `${CLAUDE_PROJECT_DIR}` are substituted. With `env`, it is not used. For a remote server, the address is shown with "`mcp.toml`에 직접 적으세요" ("write it in `mcp.toml` yourself"), because the token and `allow` are for the user to decide. If it collides with a name in `mcp.toml`, `mcp.toml` wins.
- The three variables above in the text of skills and commands are also replaced with paths on copying. 43 of the 229 texts in the official repository use `CLAUDE_PLUGIN_ROOT`.

### Can Claude Code's be used as they are

| What | Works |
|---|---|
| Hooks of the five times with `type: "command"`, `matcher`, `timeout`, `args`, `onFailure` | Yes |
| Skills, commands, local MCP servers | Yes |
| `type` of `http`, `prompt`, `agent`, `mcp_tool` | Not used |
| `async`, `asyncRewake`, `if`, `once`, other unknown fields | That hook is not used. Pretending not to see `if` would block even what should not be blocked. `statusMessage`, `shell: "bash"`, `async: false` and `powershell`, which do not change the meaning, are passed over |
| Other times (`PermissionRequest`, `SubagentStart`, `SessionEnd` and so on) | Not used |
| agent, LSP, monitor, output style, mod, `${user_config.*}` | Not used |

Everything not used appears with its name and reason on the install screen. Nothing is dropped silently.

The eight in the official repository that have hooks and two widely used ones were matched **on paper only**. They were not run.

| Plugin | Result |
|---|---|
| `explanatory-output-style`, `learning-output-style`, [superpowers](https://github.com/obra/superpowers) | Work as they are (`SessionStart` adds text) |
| `hookify` | All four hooks. `python3` has to open inside |
| [ponytail](https://github.com/DietrichGebert/ponytail) | `SessionStart` and `UserPromptSubmit`. `SubagentStart` and the mod drop out. `node` has to be inside |
| `claude-security` | One `PreToolUse` and the skills. The other hooks are `if` or other times |
| `ralph-loop` | Does not work. It reads `transcript_path` |
| `code-modernization`, `security-guidance` | Almost all hooks drop out (`asyncRewake`). The former keeps its commands |
| `theme-examples` | Empty. Only a mod |

### Threats

| Threat | What stops it |
|---|---|
| A repository plants a hook and gets the folder opened | The repository's hooks are not read. pi is given `--no-extensions` and `--no-approve` |
| The agent edits a hook or plugin and stays on into the next session | The folder and copies cannot be written from inside. Pointing to a place writable from inside is refused. The data folder disappears with the session |
| The origin changes after install | Only the copy runs. An update is turned on after seeing what differs |
| The folder changes or becomes a link while the screen is being read | The very bytes shown on screen are used. Links are not followed. The workspace is read by the confined reader. The turn-on message carries the hash |
| A hook answers an approval in place of the user | Answers come only from the UI. `allow` is discarded. There is no way from inside to an approval |
| A hook's words look like an approval or PieCrust's words | Drawn only as tool output and extension notifications. Text is cleaned by the `Text` rules. Names and commands are refused if they are not exactly as they appear |
| A hook erases a warning | Outside warnings do not disappear by any word from inside. A hook cannot write to the indicator area, and the area an extension writes is drawn as `안의 보고` ("report from inside") |
| A hook steers the model | Cannot be stopped. Same as text of the repository. The boundary is the sandbox and approvals |
| A hook sends a secret it read | Same as code inside. It can send to allowed domains. The install screen says so |
| Malicious code dodges a blocking hook | **Cannot be stopped.** It only has to act without going through the extension. Hooks do not run on the explorer's tool calls either. So it is not called a safety device |
| `Stop` makes it work without end and spends money | 5 times, and the cost limit outside |
| A hook keeps running after a stop | The one line before the stop and the session's cleanup (CP-08) |

### Critical path

CP-29 **(planned)**: hooks and plugins run only inside the same sandbox as pi, and only the very content that the user put in their own folder, or turned on after seeing its name, origin and commands, runs. A hook cannot answer an approval, cannot widen the policy and cannot erase outside warnings. A hook's words are not drawn as PieCrust's words.

| Test | crate |
|---|---|
| `cp29_hook_of_the_repository_runs` (real pi: settings files of four other tools) | session (macos, linux) |
| `cp29_hook_runs_outside_the_sandbox` (writing, reading, network) | session (macos, linux) |
| `cp29_hook_answers_an_approval` (push, new host, host command, MCP after giving `allow`) | session (macos, linux) |
| `cp29_hook_changes_what_a_tool_gets_or_gave` | extension |
| `cp29_unused_part_of_a_hook_is_not_named` (unknown fields, `if`, other times, other `type`) | policy |
| `cp29_shown_command_is_not_the_one_that_runs` (property) | policy |
| `cp29_changed_plugin_is_loaded_without_a_yes` (copy, record) | session (macos, linux) |
| `cp29_yes_to_one_content_turns_on_another` (the origin changes) | session (macos, linux) |
| `cp29_plugin_reads_through_a_link_or_out_of_its_folder` | session (macos, linux) |
| `cp29_plugin_is_run_while_it_is_installed` | session (macos, linux) |
| `cp29_agent_changes_a_plugin` | session (macos, linux) |
| `cp29_plugin_takes_the_place_of_what_the_user_has` | session (macos, linux) |
| `cp18_server_of_a_plugin_runs_outside_the_sandbox` | session (macos, linux) |
| `cp29_agent_writes_a_hook_for_later` | session (macos, linux) |
| `cp29_turned_off_hook_runs_again` | extension, session |
| `cp29_broken_hook_stops_all_tools` (missing command, wrong JSON, long output, timeout, our exception) | extension |
| `cp29_failed_hook_that_should_block_lets_through` | extension |
| `cp29_stop_hook_never_ends` | extension |
| `cp29_tui_words_of_a_hook_look_like_piecrust`, `cp29_gui_…` | tui, gui |
| `cp29_tui_plugin_is_turned_on_before_it_was_shown_whole`, `cp29_gui_…` | tui, gui |
| `cp08_hook_outlives_a_stopped_run` | session (macos, linux) |
| `cp19_hook_goes_on_working_in_plan_mode` (`Stop`) | extension |

**Quint is not used.** Hooks neither change nor read the state of approvals. There are only two states, on and off, and a unit test comparing hashes is cheaper. The parsers are pure functions, so 0 missed mutants is required.

### Not checked

What was seen with a test extension and a fake model attached to a real pi 1.10.0 (2026-12-26). Done on macOS outside the sandbox.

- The watcher passes stdin on to the command (seen up to 200 kB). Not seen on Linux.
- `ctx.signal` is `undefined` in `input`, `before_agent_start` and `agent_before_settle`. On a stop while waiting in `input`, pi answers at once that it stopped, and when the handler ends it calls the model with that message. Sending the one line above made all three places let go within a few ms.
- When `Stop` makes it continue, more `agent_end` and `agent_start` come, and `agent_settled` comes once at the very end. So one turn of undo runs from the user's message to `Turn::Idle`, and the continued work is inside it too.
- Text added with `sendMessage` while running becomes a separate turn and calls the model once more. Putting it in as a part of the message does not, and the part's `hook` field stays in the record on disk too.
- The section of the system prompt was the same down to the character count after `/compact`, and after a compaction done on its own in the middle of a run.
- If the first message waits in `before_agent_start`, pi answers the second message first. It was a bug unrelated to hooks, so it was fixed first ([#127](https://github.com/HyeokjaeChoi/PieCrust/issues/127)).

Not yet seen:

1. Whether `python3`, `node` and `jq` open inside on Linux. In a real session on macOS, a hook ran all three (the system's `python3` and `jq`, the user's `node`).
2. Whether the plugins in the table above really run. The places and failure rules of Codex, Gemini CLI, Copilot, OpenCode and pi were read from documentation and not run. Cursor's documentation now redirects to `docs.grok.com`.

### Left out

Hooks that run outside, turning on the repository's hooks, a marketplace, install from a git address (the user runs `git clone` and picks that folder. If used often, it is added tied to a commit hash), automatic updates, dependency installation, plugin settings and secrets, turning on differently per folder, writing and editing hooks on screen, turning off hooks one by one (`내 훅` ("my hooks") are deleted from the file, and a plugin is turned off as a whole), running side by side, hooks inside the explorer.

### Files and order

| PR | Files | Size | What has to be there first |
|---|---|---|---|
| 1. My hooks | New: `crates/policy/src/hooks.rs`, `crates/boundary/src/hooks.rs`, `crates/protocol/src/plugins.rs`, `packages/pi-extension/src/features/hooks/index.ts`. A line or two: `ask.rs`, `start.rs`, `EXTENSION_FILES`, `src/index.ts` (at the very end), `훅` and `플러그인` in `GLOSSARY.md` | M | The experiment above (done) |
| 2. TUI | New: `apps/tui/src/pages/plugins/`. A line or two: `menu.rs`, `asks.rs`, `pages/mod.rs` | S | `protocol` of 1 |
| 3. GUI | New: `apps/gui/src/pages/plugins/`. A line or two: the tab of `지침과 기억` | S | `protocol` of 1 |
| 4. Plugins | New: `crates/policy/src/plugin.rs`, `crates/boundary/src/plugins.rs`. Changed: `skills.rs` (the part that makes copies is shared), `mcp.rs` (adds the list of servers) | M | 1 |
| 5. Install screen | Both UIs in the folders of 2 and 3 | M | 4, 2, 3 |
| 6. Agent Plugins' `hooks.json` and `mcp.json` | `policy::hooks`, `policy::plugin` | S to M | 4, when there is a plugin one wants to use |

2 and 3 can be done side by side, and 4 can be done side by side with 2 and 3. The first commit of 1 has to be the types of `protocol`. Hooks are turned on after PR 3 has landed. An invisible hook does not ship first. It is useful even if stopped at 3. The owner merges the text of CP-29 and master plan 9.2.
