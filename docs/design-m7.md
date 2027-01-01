# M7 설계: 기억, MCP, 되돌리기, 터미널, 서브에이전트, 훅과 플러그인

[마스터플랜](master-plan.md) 8.10의 기능 가운데 신뢰 경계를 건드리는 것들의 설계다. 오래 갈 결정은 ADR에 있고 여기에는 만들 때 필요한 나머지를 적는다. 다 만든 절은 지운다.

- 여기 적은 CP와 테스트 이름은 **계획**이다. `critical-paths.md`에는 그것을 만드는 PR이 더한다(소유자가 병합한다). CP-19는 `m7/guidance`의 계획 모드다. 다른 갈래와 번호가 겹치면 만드는 PR이 다음 빈 번호를 쓴다.
- "안"은 샌드박스 안, "밖"은 세션 프로세스다. 안에서 온 것은 모두 위조될 수 있다.
- 크기: S는 하루 안, M은 이삼일, L은 그 이상의 한 사람 몫이다.
- 4절, 6절, 7절, 8절, 9절은 마스터플랜 9.2의 "소유자가 아직 정하지 않은 것"이다. 소유자가 정하면 그 줄을 고친다.
- 이 문서가 쓰는 번호: CP-17, 18, 20~23, 27, 29. ADR 0010, 0011, 0013, 0014, 0018.

| 순서 | 일 | 크기 | 먼저 있어야 하는 것 |
|---|---|---|---|
| 1 | [로컬 MCP와 MCP 패널](#2-로컬-mcp-서버) | S~M | 없음 |
| 2 | [기억](#1-기억) | S~M | 지침 패널(`m7/guidance`) |
| 3 | [원격 MCP와 네 번째 승인](#3-token이-있는-원격-mcp-서버) | L | 1 |
| 4 | [탐색자](#7-서브에이전트) | S~M | `m7/jobs`, `m7/guidance` |
| 5 | [갈라내기](#5-갈라내기와-되돌리기) | M | 세션 목록(`m7/sessions`) |
| 6 | [파일 되돌리기](#5-갈라내기와-되돌리기) | L | 5 |
| 7 | [MCP 로그인](#4-로그인oauth이-필요한-mcp-서버) | L | 3이 실제로 쓰인 뒤 |
| 소유자가 정한 뒤 | [웹 검색](#8-웹-검색) | M | 비용 한도([ADR 0015](adr/0015-cost-limit.md)) |
| 소유자가 정한 뒤 | [훅, 그다음 플러그인](#9-훅과-플러그인) | L | 스킬과 명령, 1 |
| 뒤로 미루기를 권함 | [터미널](#6-터미널) | L | `!명령` |

---

## 1. 기억

결정과 이유: [ADR 0010](adr/0010-memory-only-by-the-user.md).

### 사용자가 보는 것

- 에이전트가 `remember`를 부르면 대화에 도구 호출로 보인다. 저장된 것은 아직 없다.
- 레일의 `지침과 기억`은 `지침`과 `기억` 두 탭이다(GUI ⇧⌘M은 이 패널을 열고 `기억` 탭으로 간다. `/기억`도 같다). TUI는 `/기억`. 위에 저장한 기억, 아래에 이 세션의 제안.
- 제안과 저장한 글은 두 UI에서 **Markdown이 아니라 있는 글자 그대로** 그린다.
- 저장한 기억마다 글 전체, 날짜, 온 세션의 이름(목록에 없으면 `지워진 세션`). `지우기`와 `이 세션에서 온 것 모두 지우기`.
- 제안마다 글 전체와 그 아래의 `저장`. 저장한 제안은 빼지 않고 그 자리에 `저장됨`으로 둔다. 그 위에 늘: "다음에 여는 세션부터 이 폴더의 모든 대화에 들어갑니다. 비밀은 넣지 마세요. 모델 제공자에게 전달됩니다."
- 지우면: "지운 글은 지금 열려 있는 세션과 제안한 대화에는 남아 있습니다."

**버튼과 키가 듣는 때**는 승인 카드의 규칙을 따른다.

- 목록이 움직인 뒤 1초 동안 `저장`, `지우기`, `이 세션에서 온 것 모두 지우기`를 받지 않는다. 저장하거나 지운 것, 제안이 붙거나 사라진 것, 목록 위에 안내가 생기거나 없어진 것, 목록이 화면에 새로 온 것은 움직인 것이다. 앱이 처리한 때가 아니라 누른 때로 센다. 처리가 늦어 그사이 눌린 키를 알 수 없으면 새로 그린 뒤 다시 센다.
- `저장`은 그 제안의 마지막 줄이 화면에 있었던 뒤에만 받는다. GUI는 버튼을 글 아래에 두고, TUI는 마지막 줄이 그려졌는지 센다.

### 어디서 무엇이 도나

| 조각 | 자리 | 하는 일 |
|---|---|---|
| `features/remember/index.ts` | 안 | 도구 `remember({text})`. `text`는 UTF-8 1~1,024바이트(저장 상한과 같다), 다른 필드는 거부. 하는 일은 바로 답하는 것뿐이다: "Proposed. The user decides whether to keep it. It takes effect in a later session." |
| `piecrust_client::memory::proposals(&Session, &Memory)` | UI | transcript에서 이름이 `remember`이고 성공한 도구 호출의 `input`을 JSON으로 읽어 `text`를 꺼내고 `DisplayText`로 바꾼다. 같은 글은 한 번. 온 순서로 앞에서부터, 저장하지 않은 것 20개까지(그 사이의 저장한 것은 그 자리에). 나머지는 수만 |
| `policy::memory` | 밖, 순수 | 형식, 상한, 더하기와 지우기, prompt에 넣을 글 |
| `boundary::memory` | 밖 | 잠그고 읽고 바꿔 쓴다. 시작할 때 모델에게 줄 글을 만든다 |

**안에서 밖으로 가는 새 길은 없다.** 제안은 지금도 오는 transcript에 있다. 안의 코드가 도구 호출을 위조해도 제안이 하나 더 보일 뿐이다.

### 데이터

`<정책 폴더>/memory.json`. 워크스페이스마다 하나다.

```json
{"version":1,"entries":[{"text":"…","session":"16 hex","kept":1766500000}]}
```

- **글이 곧 열쇠다.** 같은 글은 한 번만 저장된다. 그래서 ID가 없고, 같은 요청이 두 번 와도 결과가 같다(`Ask`의 규칙).
- 글 하나 1 KiB, 모두 합쳐 16 KiB. 넘으면 저장을 거절하고 까닭을 말한다. 자르지 않는다. 파일은 64 KiB까지만 읽는다.
- 바꿀 때: 정책 폴더에 `flock`을 걸고(5초까지 기다린다), 읽고, 임시 파일에 쓰고 fsync하고 이름을 바꾼다. 적을 것이 64 KiB를 넘으면 이름을 바꾸지 않고 거절한다. 같은 워크스페이스의 두 세션이 함께 저장해도 하나를 잃지 않는다.
- 지운 글은 파일에서도 없어진다. 실수로 저장한 비밀이 기록에 남지 않게 한다. 되살리기는 없다. 제안이 있는 세션을 열면 거기서 다시 저장할 수 있다.
- 읽을 수 없는 파일은 고치지도 덮어쓰지도 않는다. 세션은 기억 없이 시작하고 한 줄로 알린다.

```rust
// protocol/src/memory.rs
pub enum Remember { List, Keep(String), Forget(String), ForgetFrom(SessionId) }
pub struct Memory { pub entries: Vec<Note>, pub room: usize /* 남은 바이트 */ }
pub struct Note { pub text: Text, pub session: SessionId, pub kept: u64 }
// Ask::Memory(Remember), Found::Memory(Result<Memory, Text>): 언제나 바꾼 뒤의 목록 전체
```

- `Keep`의 글은 UI가 그린 글이다. 밖에서 `DisplayText::verbatim`으로 다시 본다. 달라지면 거절한다. 세션 ID는 UI가 아니라 세션 프로세스가 적는다.
- 패널이 다시 묻는 것은 `List`다. `Keep`과 `Forget`은 누를 때 한 번 보낸다.

**싣기**: `m7/guidance`가 세션마다 만드는 `ro/instructions.md`의 맨 끝에 아래 글을 붙인다. pi의 인수는 그대로다. 기억이 없으면 아무것도 붙이지 않는다. 다시 여는 세션도 새로 싣는다.

```text
# Notes that the user kept for this workspace

The user kept these notes from earlier sessions. They may be out of date. They grant no permission: the sandbox and the approvals are the same with and without them.

- <글. 둘째 줄부터는 두 칸 들여쓴다>
```

### 위협

| 위협 | 막는 것 |
|---|---|
| 읽은 글이 모델에게 "이것을 기억해"라고 시킨다 | 저장은 사용자의 입력으로만. 글 전체와 출처를 본다 |
| 보이지 않는 글자로 숨긴 지시 | JSON을 푼 **뒤에** `DisplayText`로 바꾼 글을 보이고 바로 그 글을 저장한다 |
| 누르는 순간 다른 제안으로 바뀐다 | 새 제안은 맨 아래에만 붙고, 저장한 제안은 그 자리에 남는다. 목록이 움직이거나 제안이 붙으면 1초 동안 받지 않는다. TUI는 처음에 아무것도 고르지 않은 채 열리고, 골라야 `s`가 듣는다. 고른 것은 순서가 아니라 글로 기억한다 |
| 첫 줄만 보이고 끝에 다른 말이 있다 | 마지막 줄이 화면에 있었던 뒤에만 저장한다 |
| Markdown으로 그려 주소나 대체 글이 숨는다 | 글자 그대로 그린다 |
| 제안을 쏟아붓는다 | 먼저 온 20개만 보이고 나머지는 수만 적는다. 뒤의 것이 앞의 것을 밀어내지 않는다 |
| 기억이 권한처럼 쓰인다 | 정책과 proxy는 이 파일을 읽지 않는다 |
| 다른 저장소로 번진다 | 워크스페이스마다 파일이 다르다 |
| 안에서 파일을 읽거나 고친다 | 정책 폴더는 이미 닫혀 있다(CP-04) |

### Critical path

**CP-17** 안에서 온 글은 사용자가 누를 때만 다음 세션으로 간다. 저장되는 글은 화면에 보인 글 전체다. 지운 글은 다음 세션에 없다.

| 테스트 | crate |
|---|---|
| `cp17_proposal_reaches_the_next_session_without_the_user` (진짜 pi: 제안하고 끝낸 뒤 새 세션의 LLM 요청을 본다) | session |
| `cp17_kept_text_is_not_what_was_shown` | policy, client, gui(`cp17_gui_`) |
| `cp17_forgotten_text_comes_back` | policy, session |
| `cp17_memory_of_another_workspace_is_loaded` | session |
| `cp17_two_sessions_lose_an_entry` | boundary |
| `cp17_key_from_before_the_page_keeps_a_proposal` | tui |
| `cp17_click_after_the_list_moved_keeps_another_proposal` | tui, gui(`cp17_gui_`) |
| `cp17_proposal_is_kept_before_its_end_was_on_the_screen` | client, tui(`cp17_tui_`) |
| `cp17_memory_file_is_reached_from_inside` (안의 명령이 읽고 덮어써 본다) | session |
| `cp04_workspace_or_policy_opens_the_directories_of_piecrust`가 `memory.json`이 있는 정책 폴더에 쓰기를 여는 정책을 더 본다 | session |

### 뺀 것

패널에서 직접 쓰기(모델에게 "기억해"라고 하면 제안이 온다), 고치기(지우고 다시 제안받는다), 전역 기억, 자동 요약, 검색, 다른 도구의 기억 가져오기, 제안 숨기기.

### 파일

새로: `crates/policy/src/memory.rs`, `crates/boundary/src/memory.rs`, `crates/protocol/src/memory.rs`, `packages/pi-extension/src/features/remember/index.ts`, `apps/{tui,gui}/src/pages/memory/`. 한두 줄: `ask.rs`, `asks.rs`, `client/src/lib.rs`, `EXTENSION_FILES`, `start.rs`에서 `ro/instructions.md`를 쓰는 자리, 메뉴와 레일.

---

## 2. 로컬 MCP 서버

결정과 이유: [ADR 0011](adr/0011-mcp-servers.md).

### 실험으로 본 것 (pi 1.10.0, macOS, 진짜 Seatbelt 샌드박스)

| 물음 | 결과 |
|---|---|
| `--no-extensions`에서 PieCrust의 확장이 `createMcpExtension`을 부르면 | 내장 MCP만 켜진다. `createTransport`를 주면 pi가 그 transport로 서버를 띄운다 |
| 읽기 전용 `agent/`를 견디나 | 견딘다. 안에서 `mcp.json`을 고치거나 옮기는 것은 `Operation not permitted` |
| 저장소의 `.pi/mcp.json`은 | `--no-approve`에서 무시된다. 심어 둔 명령이 돌지 않았다 |
| MCP 도구가 든 LLM 요청이 `policy::llm`을 지나나 | 지난다(`exposure: "direct"`). pi가 더하는 `__pi_deferred_placeholder__`도 |
| 도는 중에 중단하면 | 그 전부터 있던 서버는 산다. 부르던 호출만 `MCP request aborted` |
| 쉬는 중에 중단하면(`Settle::All`) | 서버가 죽고, 다음 호출에 pi가 새로 띄운다 |
| 서버가 스스로 죽으면 | 그 호출은 `MCP connection closed`, 다음 호출에 새로 띄운다 |
| 상태를 어떻게 읽나 | pi는 확장에 상태를 주지 않는다. 확장이 준 transport의 시작, `initialize`와 `tools/list`의 답, 닫힘을 본다 |
| 없는 프로그램과 못 읽는 프로그램 | 둘 다 `spawn EPERM`이다. 샌드박스 안에서는 구별되지 않는다 |

### 사용자가 보는 것

- 레일의 `MCP 서버`(⇧⌘K), TUI는 `/MCP`. 설정 파일의 경로와 그 옆에 "command에 적은 글은 모두 샌드박스 안에서 읽힙니다".
- 서버마다 이름, `로컬`, 명령, 상태(시작하는 중, 실행 중과 도구 수, 꺼짐, 시작하지 못함)를 "샌드박스 안의 보고"로. 도구의 이름과 설명(300자까지). 시작하지 못했거나 꺼진 서버는 오류와 stderr의 마지막 20줄.
- 첫 `tools/list`가 실패하면 그 세션에는 그 서버의 도구가 없다. 그렇게 말하고 `read_paths`를 보라고 한다.
- 도구의 `inputSchema`에 든 글은 모델이 읽지만 패널은 보이지 않는다. 패널이 그렇게 말한다.
- 설정이 없으면: "MCP 서버가 없습니다. 이 파일에 적으면 다음 세션부터 씁니다"와 `mcp.toml`의 경로(홈은 `~`). 실행 환경 패널은 PieCrust의 폴더를 보이지 않지만(CP-15) 여기서는 사용자가 만들 파일이라 보인다.
- 저장소에 `.mcp.json`, `.pi/mcp.json`, `.cursor/mcp.json`, `.vscode/mcp.json`이 있으면: "이 폴더에 MCP 설정이 있습니다. PieCrust는 읽지 않습니다." 버튼은 없다. 있는지만 보고(링크를 따르지 않는다) 내용은 읽지 않는다.
- pi의 `/mcp`는 메뉴에서 뺀다. 이름이 같으면 PieCrust의 것이 이긴다.

### 설정

`<정책 폴더>/mcp.toml`. 세션을 시작할 때 한 번 읽는다. 정책 파일과 같은 규칙이다: 모르는 key, 틀린 형, 읽을 수 없는 파일이면 까닭을 말하고 시작하지 않는다. 없으면 서버가 없는 것이다.

```toml
[servers.docs]
command = ["/opt/homebrew/bin/docs-mcp", "--quiet"]

[servers.linear]
url = "https://mcp.example.com/mcp"
token = true
allow = ["get_issue", "list_issues"]
```

| 필드 | 규칙 |
|---|---|
| 이름 | `[a-z0-9]+(-[a-z0-9]+)*`, 32자까지. pi가 `-`와 `_`를 같게 보고 `__`로 이름을 나누므로 `_`, `--`, 양 끝의 `-`는 받지 않는다. 16개까지 |
| `command` | 문자열 1~64개, 하나에 4 KiB. shell은 없다. 환경이 필요하면 `/usr/bin/env A=b 프로그램`(여기 적은 글도 안에서 읽힌다). `~`로 시작하는 항목은 거부한다: pi가 샌드박스의 홈으로 바꾼다 |
| `url` | 3절 |
| `command`와 `url` | 정확히 하나 |
| `env`, `headers`와 그 밖의 key | 오류. "비밀은 샌드박스에 넣지 않습니다"와 "command에 적은 글도 안에서 모두 읽힙니다"라고 말한다 |

밖이 `agent/mcp.json`을 만든다: `{"mcpServers":{"docs":{"command":…,"args":[…],"exposure":"direct"}}}`. pi가 값을 푸는 자리는 `env`와 `headers`뿐이라 `${…}`를 따로 막을 것이 없다. 로컬 서버가 하나도 없으면 이 파일을 쓰지 않고, 확장은 아무것도 하지 않는다. pi의 시작 인수는 바뀌지 않는다.

### 데이터

```rust
// protocol/src/mcp.rs — Ask::Mcp, Found::Mcp(Result<Box<Mcp>, Text>)
pub struct Mcp { pub file: Text, pub servers: Vec<Server>, pub not_read: Vec<Text> }
pub struct Server { pub name: Text, pub place: Place }
pub enum Place { Inside { command: Vec<Text> }, Remote(Box<Remote>) } // Remote는 3절
```

`Sourced`는 `Outside`다. 안의 상태는 여기 없고 서버마다의 note `piecrust.mcp.<서버>`에서 읽는다: `{"state","error","output","tools":[[이름, 설명]],"more"}`, 14,000바이트 안(넘는 도구는 `more`에 센다). note는 한 세션에 32개까지다. UI는 밖이 아는 이름의 것만 쓰고 글을 다시 다듬는다(`piecrust_client::mcp_servers`).

### 안의 확장

`mcp-tools`는 `agent/mcp.json`이 있을 때만 `createMcpExtension`을 부르고, pi가 쓰는 것과 같은 `StdioTransport`를 만들어 감싼다. 이 class는 패키지 이름으로 가져올 수 없어 pi의 `cli.js` 옆의 `pi-mcp`에서 읽는다. pi의 판을 올려 자리가 바뀌면 session 시험이 실패한다.

### 위협

| 위협 | 막는 것 |
|---|---|
| 저장소가 서버를 띄운다 | 저장소의 설정은 읽지 않는다. `agent/mcp.json`은 읽기 전용이다 |
| 서버가 밖을 건드린다 | pi의 자식이라 같은 샌드박스, 같은 proxy, 같은 종료다 |
| 서버가 비밀을 원한다 | 줄 key가 없다. 원격 HTTP를 권한다. `command`에 적으면 안에서 읽힌다고 말한다 |
| 상태나 도구를 위조한다 | 안의 보고라고 적고, 밖이 아는 이름만 쓴다 |
| 도구 설명이 모델을 조종한다 | 막지 못한다. 조종된 모델이 할 수 있는 일은 그대로다 |

### Critical path

**CP-18** 사용자가 `mcp.toml`에 적은 서버와, 내용을 읽고 켠 플러그인의 로컬 서버만 뜬다(플러그인은 9절). 로컬 서버는 pi와 같은 샌드박스 안에서만 돈다. `mcp.toml`에는 token 값, `env`, `headers`를 받는 key가 없다. `command`에 적은 글은 모두 샌드박스 안에서 읽힌다.

| 테스트 | crate |
|---|---|
| `cp18_server_of_the_repository_starts` | session |
| `cp18_local_server_runs_outside_the_sandbox` | session |
| `cp18_sandbox_changes_the_servers` | session |
| `cp18_session_starts_with_an_unreadable_configuration` | session |
| `cp18_unreadable_configuration_starts_a_session` | policy |
| `cp18_secret_has_a_place_in_the_configuration` (`env`, `headers`, `token = "…"`) | policy |
| `cp08_local_server_outlives_its_session` | session |
| `cp12_panel_of_the_servers_shows_another_state_than_theirs` | session |

### 뺀 것

모든 폴더에 쓰는 전역 목록, 세션 중에 켜고 끄기와 다시 시작, `env`, 제한 시간 설정(pi의 60초), `codemode`와 `deferred`(호출이 script 속에 숨는다), 저장소 설정을 가져오는 버튼.

### 파일

새로: `crates/policy/src/mcp.rs`, `crates/boundary/src/mcp.rs`, `crates/protocol/src/mcp.rs`, `crates/client/src/mcp.rs`, `packages/pi-extension/src/features/mcp-tools/index.ts`, `apps/{tui,gui}/src/pages/mcp/`. 한두 줄: 1절과 같은 자리와 `lib.rs`의 `Refusal::Mcp`.

---

## 3. token이 있는 원격 MCP 서버

결정과 이유: [ADR 0011](adr/0011-mcp-servers.md). 기준은 [MCP 2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http)과 그 전 판([2025-11-25](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports))이다. 새 판은 `initialize`와 세션을 없앴지만 지금 있는 서버 대부분은 옛 판이라 둘 다 말한다.

### 사용자가 보는 것

- 승인 카드(push와 같은 색, 1초):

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

- `token = false`면 첫 문장은 "이 요청은 서버에 전달되고 되돌릴 수 없습니다."
- 패널: 주소, 상태, token, 도구 목록(이름, 서버의 설명, `매번 물음` 또는 `자동 허용`, 묻지 않고 보낸 수). 수는 도구마다 센다. 마지막 이름은 안에서 고를 수 있기 때문이다. `allow`에 있는데 서버의 목록에 없는 이름도 적어서 오타와 바뀐 이름이 보인다. 모두 밖에서 안다. 설명은 "서버의 말"이라고 적는다.
- 묻지 않는 호출은 대화에 한 줄을 남긴다: `묻지 않고 보냅니다 · MCP · linear · get_issue {"id":7}.` 인수는 200자까지다.
- 상태: `아직 부르지 않음`, `응답함 · 14:03`, `token 없음`, `token을 받지 않음`, `오류 · 까닭`. "연결됨"이라고 하지 않는다. 새 판에는 이어진 연결이 없다.
- `token 없음`이면 넣는 명령을 보인다. PieCrust의 화면은 token을 받지 않는다. 주소는 아래 글자만 되므로 붙여 넣어도 안전하다.

```sh
security add-generic-password -s PieCrust -a 'mcp https://mcp.example.com/mcp' -T "" -w
```

### 규칙은 하나다

**`tools/call`은 `allow`에 그 이름이 없으면 묻는다.** token이 없는 서버도, 읽기만 하는 도구도 같다. 주소의 경로에 비밀이 든 서버가 있어서 "token이 없으니 아무나"라고 할 수 없고, 서버가 붙인 `readOnlyHint`는 서버의 말이다. 자주 쓰는 읽기 도구는 사용자가 `allow`에 적는다.

**`allow`가 뜻하는 것.** 그 도구는 안의 모든 코드가 아무 인수로 부른다. 안의 자료를 그 서버로 보낼 수 있고, **읽는 도구라면 token이 읽을 수 있는 모든 것을 안으로 꺼낼 수 있다.** 모델이 부르지 않아도 된다. 꺼낸 것은 허용한 도메인과 LLM으로 다시 나갈 수 있다. 그래서 줄이 남고, 아래의 수를 넘지 못하고, 계획하는 동안에는 나가지 않는다.

### 흐름

```mermaid
sequenceDiagram
  participant P as pi (안)
  participant X as proxy (밖)
  participant A as 승인 (밖)
  participant S as 원격 서버
  P->>X: initialize
  X-->>P: 상수로 만든 답
  P->>X: tools/list
  X->>S: tools/list (세션마다 한 번, token을 붙여)
  S-->>X: 도구들
  X-->>P: 이름, 설명, inputSchema만
  P->>X: tools/call
  X->>A: McpCall
  X-->>P: SSE로 시작해 60초마다 주석 줄
  A->>A: 승인, 의도를 디스크에
  A->>X: Approved<McpCall>
  X->>S: 새로 만든 tools/call, 한 번
  S-->>X: 결과
  X->>A: 결과를 디스크에
  X-->>P: 결과
```

### 안쪽 얼굴: `POST /mcp/<이름>`

proxy의 listener에 경로 하나를 더한다. `Origin`이 있거나 `Host`가 틀리거나 `x-api-key`가 세션 token이 아니면 지금처럼 거부한다. 모르는 이름은 404.

밖이 `agent/mcp.json`에 적는 것: `url`은 `http://127.0.0.1:<port>/mcp/<이름>`, `headers`는 `x-api-key: <세션 token>`과 `authorization: none`, `exposure: direct`, `timeout`. `Authorization`이 있으면 pi는 OAuth를 시작하지 않는다. 그 값은 버린다.

**`timeout`은 식이다: `WAIT`(1,800초) + `proxy::MCP_TIME`.** pi의 시계는 보낸 때부터 재는 전체 시간이고 주석 줄로 감기지 않는다. 그보다 짧으면 pi는 마지막 순간에 승인한 호출을 실패로 알고, 모델이 같은 일을 다시 청한다. `MCP_TIME`은 정직한 호출 하나가 사용자를 기다리는 시간 말고 쓰는 가장 긴 시간이다: 앞에 선 질문마다 5초, 세션을 다시 시작하는 60초, 답 600초, 연결 여섯 번. 안의 코드가 질문을 쏟아부어 차례를 더 늦추는 것까지 덮지는 않는다.

| method | 답 |
|---|---|
| `initialize` | 상수: 받은 판(`2025-03-26`~`2025-11-25`, 모르면 `2025-11-25`), `{"tools":{}}`, 이름 `PieCrust` |
| `notifications/cancelled` | 202. `requestId`가 이 서버의 아직 나가지 않은 호출이면 거둔다. 나갔으면 바꾸지 못한다 |
| `notifications/initialized`와 다른 알림 | 202. 버린다 |
| `ping` | `{}` |
| `tools/list` | 이 세션의 목록. 서버에는 처음 한 번만 묻고, 실패도 기억한다. 첫 목록이 실패하거나 token이 없으면 그 세션에는 그 서버의 도구가 없다 |
| `tools/call` | 아래 |
| 그 밖의 method, batch, 중복 key, 128 KiB가 넘는 본문 | JSON-RPC 오류 |
| GET, DELETE | 405 |

**안에서 온 것 가운데 서버에 닿는 것은 승인했거나 이름으로 허용한 호출의 도구 이름과 인수뿐이다.** 헤더, `_meta`, `progressToken`, cursor, client 정보는 읽고 버린다. pi가 스스로 다시 보내는 것은 세션 ID가 있을 때의 404뿐이라 세션 ID를 주지 않는다. 거부와 실패는 `isError: true`인 결과로 답한다.

pi는 옛 판의 얼굴에서 중단하거나 시간이 넘어도 HTTP 요청을 닫지 않는다. 대신 `notifications/cancelled`를 새 POST로 보낸다. 그래서 MCP 호출에서 "요청한 쪽이 떠남"은 이 알림이거나 끊긴 연결이다. 호출보다 먼저 도착한 취소는 서버마다 64개까지 10초 기억하고, 그 번호의 다음 호출 하나를 묻지 않고 끝낸다. pi는 client마다 번호를 1부터 세므로, 새 client가 `initialize`를 보내면 모두 잊는다.

한꺼번에 붙잡는 요청은 32개, 그 가운데 묻는 호출은 여덟까지다.

**침묵하면 끊긴다(실험).** 붙잡힌 호출에 아무것도 보내지 않으면 pi의 HTTP client가 302초에 끊는다. SSE 주석 줄(`:`)을 보내면 400초를 넘겨도 결과를 받았다. 간격은 호스트 명령과 같은 `Limits::breath`(60초)다. 330초 뒤에 승인한 호출이 진짜 pi에 결과를 준 것을 손으로 한 번 보았다. 이 SSE에는 `id:` 줄을 쓰지 않는다. 쓰면 pi가 끊긴 뒤에 이어받으려 한다.

### 바깥 client

- `https`, 443, 공인 주소, redirect 없음. `tunnel::https`를 쓴다(host가 `&'static str`인 것을 `Host`로 넓힌다). `denied_domains`에 든 host면 세션을 시작하지 않는다.
- `url`: 사용자 이름, port, query, fragment는 받지 않는다. 경로는 `[A-Za-z0-9._~/-]`.
- 보내는 헤더는 상수와 밖의 값뿐이다: `Accept: application/json, text/event-stream`, `Content-Type`, `Authorization: Bearer <token>`, `MCP-Protocol-Version`, `Mcp-Method`, `Mcp-Name`(도구 이름), 옛 판이면 `Mcp-Session-Id`. 새 판의 `_meta`에는 판, client 이름과 버전, 빈 capability만 넣는다. 그래서 서버는 사용자의 경로(roots)를 묻지 못한다.
- **판 고르기**: 어떤 호출보다 먼저, 세션에서 한 번 정한다. 새 판의 `tools/list`를 먼저 보낸다. 연결 실패, 3xx, 401, 403과 새 판에만 있는 오류(-32020부터 -32022까지)는 그대로 실패다. 다른 오류면 옛 판의 `initialize`부터 한다. 빈 capability와 상수인 client 정보를 보내고 `notifications/initialized`가 뒤따른다. 세션 없이 답하는 옛 서버는 첫 요청으로 끝난다. 받은 세션 ID는 보이는 ASCII이고 4,096자 안이어야 한다.
- 쪽 나누기는 밖이 한다. 10쪽, 256 KiB, 도구 64개까지. 도구 이름은 `[A-Za-z0-9_.-]{1,64}`. 맞지 않거나 넘치는 도구, `inputSchema`가 object가 아닌 것, `x-mcp-header`가 든 것은 빼고 수를 패널에 적는다. pi는 이름의 `.`과 `-`를 `_`로 바꾸므로 그렇게 겹치는 도구는 먼저 온 것만 남긴다. 설명은 `DisplayText`로 바꿔 4 KiB까지다. 모델이 받는 맨 위 설명과 패널의 설명이 같다. **`inputSchema` 안의 글(속성의 설명, enum)은 서버가 쓴 그대로 모델에게 가고 패널에 보이지 않는다.**
- `x-mcp-header`는 인수의 일부를 헤더로도 보내라는 새 판의 표시다. 명세는 client가 지원해야 한다고(MUST) 하지만 그런 도구를 아예 내놓지 않는 것으로 갈음한다. 쓰는 서버를 만나면 승인한 인수에서 헤더를 계산해 더한다.
- 답은 JSON 하나이거나 SSE다. SSE에서는 우리 `id`의 응답 하나만 꺼낸다. 서버의 요청, 알림, 진행 상황은 버리고 답하지 않는다. 답은 8 MiB, 10분까지.
- 결과에서 `content`, `structuredContent`, `isError`만 새로 적어 안에 준다. `text`는 그대로, `image`와 `audio`는 base64와 형식을 확인한 것만, `resource_link`와 `resource`는 글로 바꿔 준다. 모르는 종류는 정해진 한 문장이 된다. 아무도 링크를 열지 않는다.
- 401이면 한 번도 다시 시도하지 않고 상태를 `token을 받지 않음`으로 바꾼다.

token은 처음 쓸 때 한 번 읽고 세션 동안 기억한다(git token의 `OnceLock`과 같은 모양). 안에서 불러도 Keychain 질문이 되풀이되지 않는다. 계정 이름이 주소이므로 `mcp.toml`에서 주소를 바꾸면 옛 token이 가지 않는다. 보이는 ASCII이고 4 KiB 안이어야 한다. 넣은 뒤에 여는 세션부터 쓴다. Linux에서 Secret Service가 없으면 git token 옆의 파일이고, 이름의 `/`는 `%2F`로 적는다.

### 네 번째 Action

```rust
// policy::mcp
pub struct McpCall { server: Name, address: Address, tool: ToolName, arguments: String }
impl McpCall { pub fn parse(server: &Remote, tools: &Tools, params: &Json) -> Result<Decision, Refusal> }
pub enum Decision { Ask(McpCall), Allowed(AllowedCall) } // AllowedCall은 여기서만 만들어진다
```

- `arguments`는 해석한 JSON을 다시 적은 한 줄이다. **이 글이 화면에 보이고, 기록되고, 그대로 나간다.** `DisplayText`가 바꿀 글자, 문자열 맨 앞이나 넷이 넘게 이어지는 결합 문자는 `\uXXXX`로 적는다. JSON으로는 같은 값이라 emoji가 든 글도 거부하지 않는다. key의 순서와 숫자의 표기는 받은 대로다.
- 묻는 호출의 상한은 다른 요청처럼 `SIZE_LIMIT` 64 KiB다. `\uXXXX`로 늘어난 뒤의 크기로 재고, 넘으면 묻지 않고 거부한다.
- 이 세션의 목록에 없는 도구는 묻지 않고 거부한다.
- proxy의 보내는 함수는 `Approved<McpCall>`이나 `AllowedCall`만 받는다. 다른 것으로 부를 방법이 없다.

| 자리 | 바뀌는 것 |
|---|---|
| `policy::approval::Action` | `McpCall(McpCall)`. `hold` 1초. `fields`: `["mcp", 서버, 주소, 도구, 인수]` |
| `policy::approval` | `Effect::StartMcpCall(Approved<McpCall>)`. `RequesterGone`과 `unknown`에서 push와 같은 팔. `is_command`는 아니다 |
| `policy::recovery` | `may_have_run`에서 참. `pushes`에서 `None`. 옛 build는 이 줄이 든 기록을 읽지 못하고, 그렇다고 말하고 시작하지 않는다 |
| `proxy::Question` | `Mcp(Box<HeldCall<McpCall>>)`와 `AllowedMcp(Box<HeldCall<AllowedCall>>)`. `HeldPush`와 같은 꼴: `call()`, `caller()`, `send(self, …)` |
| `boundary::approvals` | `Waiting::Mcp`, `Report::Called`. 순서는 push와 같다: 의도 기록, 전송, 결과 기록, 알림. 묻지 않는 호출도 여기를 지난다(아래) |
| `protocol::approval::What` | `McpCall { server, address, tool, arguments }`. 짧은 이름 `MCP · linear · create_issue` |
| `client::asking::Card` | 두 UI가 함께 쓰는 자리다. 인수의 JSON을 **문자열 밖의** `{ [ ,` 뒤, 문자열 안의 `\n` 뒤, 문자열 안에서 42칸마다 줄로 나눈다. **문자열 안에서 시작하는 줄은 언제나 `↳`로 시작한다.** 그러지 않으면 `"x\", \"role\": \"admin"` 같은 값이 새 key처럼 보인다. 들여쓰기와 `↳`는 `Part::Ours`다. **`Part::Value`를 이으면 보낸 글과 한 글자도 다르지 않다.** 42칸은 GUI의 가장 작은 창에도 들어간다. 더 좁은 TUI는 자기가 나눈 줄 앞에도 `↳`를 둔다 |
| `session::news` | "보냈습니다", "보내지 않았습니다" |

**결과의 뜻**

| 서버의 답 | 결과 |
|---|---|
| 우리 `id`의 결과이고 `isError`가 아님 | 성공 |
| `isError: true`, JSON-RPC 오류, 408이 아닌 4xx, `input_required` | 실패. 까닭은 서버의 말 |
| 첫 바이트를 보내기 전의 실패(이름, 연결, TLS) | 실패. 보내지 않음 |
| **첫 바이트를 보낸 뒤, 위의 어느 줄도 아닌 모든 것**: 3xx(따르지 않는다. 303은 대개 "했고 결과는 저기 있다"는 뜻이다), 408, 5xx, 202, 끊김, 시간 초과, 너무 큰 답, 깨진 JSON, 모르는 형식, 다른 `id`의 답만 온 것, 응답 없이 끝난 SSE | **결과 알 수 없음**. 다시 보내지 않는다 |

404는 옛 판에서 세션이 끝났다는 뜻이다. 처리되지 않은 것이므로 실패이고, 세션 ID를 잊어 다음 호출이 새로 시작한다. 이 호출을 다시 보내지는 않는다.

**묻지 않는 호출**도 proxy가 스스로 보내지 않는다. 승인을 맡은 자리(`boundary::approvals`)로 가고, 거기서 차례로 셋을 지난다.

1. 사용자가 보낸 메시지 하나에 100번까지다. 첫 메시지 전에는 0이고 중단하면 0이 된다. 안에서는 메시지를 만들 수 없으므로 수를 되돌릴 수 없다. 다 쓰면 마지막 줄이 그렇게 말하고, 그 뒤의 호출은 거부하며 모델에게 까닭을 말한다.
2. 대화에 한 줄이 들어간다. 들어가지 않으면 거부한다.
3. **그 뒤에** 나간다. 그 사이에 중단하면 나가지 않는다.

승인 기록에는 적지 않는다. 서버 하나에 한꺼번에 넷까지이고, 다섯째는 기다리지 않고 거부한다. 기다리게 하면 중단한 뒤에 나갈 수 있기 때문이다.

**계획 모드**(CP-19): 계획하는 동안에는 원격 `tools/call`을 **모두** 거부한다. `allow`에 적은 것도 같다. 허용한 도메인과 달리 밖이 사용자의 token을 붙여 보내는 일이고, PieCrust는 그 도구가 읽기만 하는지 모른다. 두 가지 모두 `Approvals`가 받는 `Question`이라 거부하는 자리는 하나다. 대화의 줄을 기다리던 호출도 거둔다. `tools/list`는 된다.

**중단**: 기다리는 호출은 사라진다. 나간 호출은 push처럼 되돌릴 수 없고 `이미 시작했습니다`라고 답한다. 새 판에서는 stream을 닫는 것이 취소지만 서버가 이미 한 일을 없애지는 못하므로 쓰지 않는다.

**Quint**: 상태기계에서 MCP 호출은 push와 똑같이 움직인다. 그래서 `Action`에 이름을 더하지 않고 `Push`가 "한 번 나가면 되돌릴 수 없는 것: push와 원격 MCP 호출"을 뜻한다고 적는다. 상태 수가 늘지 않는다. 고칠 글은 머리말의 "요청은 셋이다", 5번과 8번의 "push", 69행의 주석이다. `policy`의 재생 시험은 같은 기록을 `Push` 자리에 `McpCall`을 넣고 한 번 더 돈다. 두 동작이 갈라지면 그 시험이 깨진다.

### 데이터

```rust
pub struct Remote {
    pub address: Text, pub token: Token, pub state: State, pub tools: Vec<Tool>,
    /// `allow`에 있는데 서버의 목록에 없는 이름.
    pub missing: Vec<Text>, pub left_out: u64,
}
pub enum Token { NotUsed, NotRead, Missing { account: Text }, Stored }
pub enum State { NotCalled, Works { at: u64 }, TokenRefused { at: u64 }, Failed { why: Text, at: u64 } }
pub struct Tool { pub name: Text, pub about: Text, pub asks: bool, pub sent: u64 }
```

`Start`와 `World`에 `mcp_token: Arc<dyn Fn(&Address) -> Result<Option<SecretString>, String> + Send + Sync>`를 더한다. 시험은 자기 것을 준다.

### 악의적이거나 바뀐 서버

| 하는 일 | 되는 일 |
|---|---|
| 도구 설명에 지시를 숨긴다 | 모델이 읽는다. 막지 못한다. 보이지 않는 글자만 드러난다. 할 수 있는 일은 안의 일과 묻는 일뿐이다. 승인 카드에는 설명이 없다 |
| 세션 중에 도구를 바꾼다 | 목록은 세션마다 한 번 받은 것이다. 바뀐 이름은 거부한다 |
| 다음 세션에 같은 이름의 뜻을 바꾼다 | 알 수 없다. 정의를 고정해도 같은 정의로 다른 일을 할 수 있어서 비교하지 않는다. `allow`의 설명이 이렇게 적는다 |
| 다른 서버의 도구를 부르게 한다 | 그 서버의 도구도 `allow`에 없으면 묻는다. 카드에 서버의 이름과 주소가 있다 |
| 답에 링크나 resource를 넣는다 | 글로만 간다. 모델이 열려고 하면 도메인 정책이 본다 |
| redirect로 token을 옮긴다 | 따르지 않는다 |
| SSE로 요청(sampling, elicitation, roots)을 보낸다 | 버린다. capability를 알리지 않았다 |
| 끝없이 말하거나 침묵한다 | 8 MiB, 10분 |
| 가짜 `id`나 여러 응답 | 우리 `id`의 첫 응답만 |
| 오류 글로 화면을 속인다 | `DisplayText`. 대화에 "서버의 말"로 |

안의 공격자 쪽: 호출을 쏟아부으면 push와 호스트 명령이 함께 쓰는 5초 간격과 줄 16개에 걸린다. 그래서 정직한 호출도 5초에 하나만 묻는다. `allow`에 적은 도구로는 안의 자료를 그 서버에 보낼 수 있다. 허용한 도메인과 같은 위험이다.

### Critical path

CP-01과 06의 문장에 "MCP 호출"을, 02, 03, 08에는 "**묻는** MCP 호출"을 더한다. 새 **CP-20**: 안에서 온 것 가운데 원격 MCP 서버에 닿는 것은 승인했거나 `allow`에 이름이 있는 호출의 도구 이름과 인수뿐이다. `allow`에 이름이 있는 호출은 승인도 승인 기록도 없이 나간다. 대신 대화에 한 줄이 먼저 남고, 메시지 하나에 정한 수까지만 나가고, 중단한 뒤와 계획하는 동안에는 나가지 않는다. 서버의 답에서 안에 닿는 것은 도구의 목록과 그 호출의 결과뿐이다.

테스트의 목록은 [critical-paths.md](critical-paths.md)에 있다.

시험은 loopback의 가짜 MCP 서버와 `Outside`의 가짜 TLS만 쓴다. 진짜 서버와 계정은 쓰지 않는다. `testkit`에 옛 판과 새 판을 말하는 가짜 서버 하나를 두고, 표의 줄마다 어긋나는 서버는 `proxy`의 시험이 흉내 낸다.

### 뺀 것

- **이 컴퓨터의 HTTP 서버**(`http://127.0.0.1`. Figma 데스크톱 앱이 이런 꼴이다). proxy는 공인 주소에만 붙는다는 규칙에 예외를 만드는 일이라 뺐다. 원하면 `url`이 loopback일 때만 정한 port로 붙는 길을 더한다. 묻는 규칙은 같다.
- `Bearer`가 아닌 헤더, 443이 아닌 port, 사설망의 서버.
- resource, prompt, elicitation, sampling, 목록 변경 알림, 끊긴 SSE 이어받기. 이어받기에 기대는 옛 서버의 긴 호출은 "결과 알 수 없음"이 된다.
- 도구 정의의 고정과 비교, "이번 세션 동안 허용".

### 파일과 순서

1. `policy/src/llm.rs`의 `Json`, `parse`, `write`, `quote`를 함께 쓴다. 옮기지 않는다.
2. `policy/src/mcp.rs`와 `mcp/{call,tools,message}.rs`: `url` 해석, 안쪽 요청, 도구 목록, 답. 순수하고 mutant 0.
3. `policy::approval`, `recovery`, `specs/approval.qnt`의 글.
4. `proxy/src/mcp.rs`와 `mcp/{held,upstream}.rs`, `tunnel.rs`의 host.
5. `boundary/src/approvals.rs`, `lib.rs`의 token, `mcp.rs`.
6. `protocol`, `client::asking`, 두 UI의 카드 색과 패널.

3번은 승인과 명세라 따로 검토받는다. `specs/`와 `critical-paths.md`가 든 PR은 소유자가 병합한다.

---

## 4. 로그인(OAuth)이 필요한 MCP 서버

결정과 이유: [ADR 0014](adr/0014-mcp-sign-in.md). 기준은 [MCP 2026-07-28의 Authorization](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization), [RFC 8252](https://www.rfc-editor.org/rfc/rfc8252)(loopback), [RFC 9207](https://www.rfc-editor.org/rfc/rfc9207)(`iss`), [RFC 7009](https://www.rfc-editor.org/rfc/rfc7009)(끊기)다. **3절이 실제로 쓰인 뒤 맨 마지막에 만든다.** 새로 묻는 일도, 안의 새 길도 없다. 3절의 token이 오는 자리만 하나 는다.

### 사용자가 보는 것

```toml
[servers.notes]
url = "https://mcp.example.com/mcp"
oauth = true
# issuer = "https://auth.example.com"   client_id를 받은 로그인 서버. 둘은 함께 적는다
# client_id = "…"   서버가 프로그램 등록을 받지 않을 때. 비밀이 아니다
# scope = "read"    서버가 달라는 것보다 좁힐 때
```

1. MCP 패널의 서버에 `로그인 필요`와 `로그인`.
2. 누르면 밖에서 로그인할 곳을 알아낸다. 다 되면 `로그인 계속`이 나오고, 그것이 아래를 보인다. 여기서 아직 아무것도 열지 않는다. 여는 키는 Enter가 아니고(TUI는 `y`), 두 번 누른 클릭의 둘째도 열지 않는다.

```text
로그인하는 곳     https://auth.example.com
token을 받는 곳   https://mcp.example.com/mcp
로그인 결과를 받는 곳   https://…        로그인하는 곳과 host가 다를 때만
달라는 권한       notes:read notes:write
이 token은 … https://mcp.example.com 전체에서 쓸 수 있습니다.   그럴 때만
이 시스템에는 로그인을 둘 저장소가 없습니다. …                   그럴 때만
이 곳들이 같은 서비스인지 보세요. 아니면 그만두세요.
[브라우저에서 열기]
```

3. 사용자의 브라우저에서 로그인하면 브라우저에 "PieCrust로 돌아가세요", 패널에 `로그인됨`, 로그인한 곳, 권한. 세션을 열 때 목록을 받지 못했으면 "이 서버의 도구는 작업과 계획 모드가 끝나면 불러옵니다. 그래도 나오지 않으면 다음 세션부터 쓸 수 있습니다". 그때 세션 프로세스가 pi에게 `/mcp reconnect <server>`를 한 번 보낸다. 모델을 부르지 않고, 사용자의 메시지로 보이지 않으며, 로그인을 누른 것만이 이를 시작한다.
4. `로그아웃`. 서버가 끊었다고 답하지 않으면: "이 컴퓨터에서는 지웠습니다. 서버에서는 아직 쓸 수 있으니 그 서비스의 설정에서 끊으세요."

도는 중에 끊기면 그 호출은 실패하고 패널이 `로그인 필요`가 된다. 서버가 권한이 모자란다고 하면(403 `insufficient_scope`) `권한이 더 필요함`과 `다시 로그인`. **브라우저가 저절로 열리는 일은 없다.** 안에서 부르는 호출은 로그인을 시작하지 못한다.

### 어디서 무엇이 도나

| 조각 | 자리 | 하는 일 |
|---|---|---|
| `policy::mcp::oauth` | 순수 | `WWW-Authenticate`, metadata 둘, 등록 답, token 답, 돌아온 요청 줄을 읽는다. 열 주소와 보낼 본문을 만든다 |
| `proxy::mcp::oauth` | 밖 | 요청(https, 443, 공인 주소, `denied_domains` 밖, redirect 없음. 답 64 KiB, 10초). 돌아올 자리의 listener. 로그인 하나의 상태, 갱신, 로그아웃 |
| `boundary::oauth` | 밖 | Keychain이나 Secret Service에 읽고 쓰기, 세션 사이의 잠금 |
| UI | 사용자의 화면 | 사용자가 누르면 주소를 연다. GUI는 `Tx::open_url`, TUI는 `/usr/bin/open`이나 `xdg-open`에 인수 하나로. 열지 못하면 주소를 보인다 |

새 의존성은 없다. SHA-256과 난수는 이미 있는 rustls의 것, base64는 proxy의 것이다.

### 로그인

1. token 없이 `tools/list`를 보내 401을 받는다. `resource_metadata`가 같은 host면 그것을, 아니면 `/.well-known/oauth-protected-resource<경로>`와 뿌리의 것을 차례로 읽는다. 다른 host의 `resource_metadata`는 읽지 않는다(ADR 0014). 문서의 `resource`는 `url`과 글자가 같아야 한다. 뿌리의 문서는 origin만 적어도 되고, 그러면 token이 그 host 전체에서 통한다고 보인다. 다르면 서버가 적은 것과 우리가 기다린 것을 함께 말한다. 비교하기 전에 하는 일은 `mcp.toml`의 주소를 읽을 때와 같다: host를 소문자로 하고, 그 끝의 점을 뺀다. `:443`, 끝의 `/`, `%` 표기, 경로의 대소문자, 사용자 이름, `#`은 맞추어 주지 않는다.
2. `authorization_servers`의 **첫째**로 간다. `issuer`를 적었으면 글자가 같은 것으로 가고, 없으면 그만둔다. RFC 8414와 OpenID의 자리를 명세의 순서로 읽는다. 문서의 `issuer`가 요청한 것과 한 글자라도 다르거나, `code_challenge_methods_supported`에 `S256`이 없거나, endpoint가 https와 443이 아니면 그만둔다.
3. `127.0.0.1`의 아무 port에 listener를 연다. 돌아올 주소는 `http://127.0.0.1:<port>/callback`.
4. `client_id`가 있으면 쓴다. 없으면 **로그인할 때마다** 등록한다(이름 `PieCrust`, `token_endpoint_auth_method: none`, `application_type: native`, 위의 주소 하나). 그래서 등록을 따로 기억할 것이 없고 port가 바뀌어도 된다. 서버가 비밀이 있는 client만 주면 "이 서버는 아직 지원하지 않습니다".
5. 권한: `scope`가 있으면 그것, 없으면 401이 말한 것, 없으면 `scopes_supported`. 다시 로그인할 때는 앞의 것과 서버가 더 달라고 한 것을 합친다(`scope`를 적었으면 그것만). 로그인 서버가 `offline_access`를 알리면 더한다.
6. 주소: `state`와 PKCE verifier는 32바이트 난수. `resource`는 여기와 token 요청에 모두 넣는다. 로그인 서버가 알린 주소에 IANA의 OAuth 목록에 있는 이름(`request_uri`, `response_mode` 같은 것)이 이미 있으면 그만둔다: 화면에 보인 것과 다른 요청이 될 수 있다.
7. 돌아온 요청은 `GET /callback?…`이고 `Host`가 그 주소이고 `state`가 같을 때만 본다. 아니면 400을 주고 **계속 기다린다.** `iss`가 있으면 적어 둔 `issuer`와 글자대로 비교하고, 서버가 준다고 알렸는데 없으면 버린다. 이때 함께 온 오류 글은 보이지 않는다.
8. code를 token으로 바꾸고, 저장소에 쓰고, 다시 읽어 확인하고, 그다음 `로그인됨`이라고 한다.

브라우저에 주는 것은 상수로 된 쪽 하나다(`Content-Security-Policy: default-src 'none'`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`). 로그인은 세션에 한 번에 하나, 10분. 다른 서버의 로그인을 시작하면 앞의 것은 버린다. code를 이미 보냈으면 그 로그인은 끝까지 간다.

### 데이터

Keychain(Linux는 Secret Service)의 `PieCrust` / `mcp-oauth <주소>`에 JSON 하나, 16 KiB까지. Linux에서는 `secret-tool`의 stdin으로 쓴다: 인수는 모든 프로세스가 본다. 쓰지 못하면 그 세션에서만 로그인된다.

```json
{"version":1,"issuer":"…","token_endpoint":"…","revocation_endpoint":null,"client_id":"…",
 "resource":"…","scope":"…","access":"…","expires":1766500000,"refresh":null}
```

```rust
// Ask에 더한다. 답은 언제나 Found::Mcp(지금의 전체)다.
McpFollow(u64), McpSignIn(Text), McpSignOut(Text)
// Mcp에 더한다. 로그인이 한 걸음 갈 때마다 다른 수
version: u64
// Remote에 더한다. oauth가 아닌 서버는 None
sign_in: Option<SignIn { step: Option<Step>, said: Option<Text>, tools_come_later: bool }>
enum Step { FindingOut, Ready(Ready { at, result_to, scope, whole_host, lasts, page }) }
// 3절의 Token에 더한다
SignedOut, SignedIn { at: Text, scope: Text, kept: bool, missing: Option<Text> }
```

`McpFollow(version)`은 그 뒤로 달라졌을 때, 도는 로그인이 없으면 바로 답한다. UI는 로그인이 도는 동안 답을 받을 때마다 다시 보낸다. 두 번 온 `SignIn`은 기다리는 로그인의 같은 주소를 답한다. 두 번 온 `SignOut`은 할 일이 없다.

**갱신**: 보내기 직전에 남은 시간이 60초가 안 되면 한다. `~/…/oauth.lock`(PieCrust의 상태 폴더, 모든 세션이 함께 쓴다)을 잡고, Keychain을 다시 읽고, 다른 세션이 이미 바꿨으면 그것을 쓴다. 새 token은 **쓰기 전에 저장한다.** 새 token은 저장된 token endpoint에만 묻는다. `invalid_grant`면 항목을 지우고 `로그인 필요`. refresh token이 없는 로그인은 access token이 끝나야 지운다. 401 하나로는 지우지 않는다. 세션마다, 서버마다 로그인 서버에 물은 뒤 60초 안에는 다시 묻지 않는다. 묻는 데 실패했거나 새 token도 거절당하기를 되풀이하면 그 시간이 두 배씩, 16분까지 는다: 안의 코드가 로그인 서버를 부르는 빠르기를 정하면 안 된다. 서버가 새 token을 받으면 처음으로 돌아간다. 그동안은 남은 token을 정말 끝날 때까지 쓴다. 거절당한 것도 그렇다: 안의 코드가 보낸 인수 때문에 거절했을 수 있고, 그것으로 사용자의 호출을 막게 하면 안 된다. 끝났으면 앞서 한 말을 되풀이한다. 저장에 실패하면 이 세션에서만 쓰고 그렇게 말한다. 그런 세션은 저장소에 남은 옛 로그인으로 돌아가지 않는다. 저장소가 답하지 않는 것은 항목이 없는 것으로 보지 않는다.

**401을 받은 `tools/call`은 갱신한 뒤에도 다시 보내지 않는다.** 승인 하나는 한 번이다(CP-03). 실패라고 답하고, 다음 호출이 새 token을 쓴다.

**로그아웃**: refresh token과 access token을 `revocation_endpoint`에 보내고, 답과 상관없이 지운다. 지우지 못하면 이 세션은 더 쓰지 않고, 다음 세션이 다시 쓸 수 있다고 말한다. code를 token으로 바꾸는 중이면 그것이 끝나기를 기다렸다가 그 token을 끊는다. 그 host가 token endpoint와 다르면 없는 것으로 본다: refresh token은 그것을 준 곳에만 간다. 다른 세션은 다음 요청 전에 `oauth.lock`의 길이가 바뀐 것을 보고 저장소를 다시 읽는다.

### 위협

| 위협 | 막는 것 |
|---|---|
| 서버가 남의 로그인 서버를 가리켜 다른 서비스의 token을 얻는다 | 두 곳을 나란히 보인다. `resource`. 서버의 주소는 사용자가 적은 것이다. **나머지는 남는다**(ADR 0014) |
| 안에서 로그인을 일으킨다 | 시작은 UI의 `SignIn`뿐이다. 401은 상태만 바꾼다 |
| 로그인 서버가 authorization endpoint만 남의 것으로 적어 code를 받는다 | host가 다르면 `로그인 결과를 받는 곳`을 보인다. PKCE와 `iss`는 이것을 막지 못한다 |
| 서버가 밖의 요청을 아무 host에나 보내게 한다 | 다른 host의 `resource_metadata`는 읽지 않는다. 공인 주소와 443만, `denied_domains` 밖만, redirect 없음. 로그인 서버의 host는 서버가 고른다: **사용자가 누르면 문서를 읽는 GET 셋까지와 등록 하나는 간다** |
| 다른 프로그램이나 웹페이지가 돌아올 자리에 답을 넣는다 | 32바이트 `state`, `Host` 확인. 틀린 답은 기다림을 끝내지 못한다 |
| 안에서 그 자리에 닿는다 | 샌드박스는 proxy의 port에만 닿는다(CP-04). `loopback_ports`에 우연히 같은 port가 있어도 `state`를 모른다 |
| code를 훔친다 | PKCE. verifier는 프로세스 밖으로 token 요청에만 간다 |
| 로그인 서버를 바꿔친다(mix-up) | `issuer`와 `iss` 비교, 로그인마다 다른 `state` |
| 서버가 열게 할 주소로 다른 것을 연다 | https와 443, 보이는 ASCII만. shell 없이 인수 하나. 사용자가 누른 뒤에만 |
| 화면이나 로그에 token이 남는다 | `SecretString`. token endpoint의 답은 오류 code(`[a-z_]`)만 보인다 |

### Critical path

CP-06의 문장에 "OAuth의 code, verifier, refresh token"을 더한다. 새 **CP-22**: 로그인은 사용자가 누를 때만 시작하고 그 로그인에 온 답만 받는다. refresh token은 로그인한 곳의 token endpoint에만 간다.

| 테스트 | crate |
|---|---|
| `cp22_sandbox_has_a_sign_in_started` | proxy |
| `cp22_answer_of_somebody_else_is_taken` (`state`, `Host`, `iss`, 두 번째 답, 다른 method) | proxy |
| `cp22_wrong_answer_ends_the_wait` | proxy |
| `cp22_metadata_of_another_is_used` (`issuer`, `resource`, S256 없음, http, 다른 port, redirect) | policy, proxy |
| `cp22_code_goes_to_a_host_that_nobody_was_shown` | proxy, client |
| `cp22_refresh_token_goes_to_another_place` | proxy |
| `cp22_two_sessions_refresh_at_once` | proxy, 잠금은 boundary |
| `cp22_sign_out_leaves_something_behind` | proxy |
| `cp22_sign_in_opens_without_the_users_word` | 두 UI |
| `cp06_oauth_secret_is_shown_or_seen_inside` | session |
| `cp03_mcp_call_is_sent_again_after_a_refresh` | proxy |

모두는 `docs/critical-paths.md`에 있다.

시험은 loopback의 가짜 로그인 서버와 메모리의 가짜 저장소만 쓴다.

### 확인하지 않은 것

진짜 로그인 서버와는 한 번도 해 보지 않았다. 세션 프로세스가 만든 Keychain 항목을 다시 빌드한 프로그램이 읽을 때 물음이 뜨는지도 보지 않았다(에이전트는 Keychain을 쓰지 않는다). 만든 뒤 소유자가 진짜 서버 하나로 손으로 해 봐야 한다.

### 뺀 것

client 비밀, 기기 코드 로그인, 저절로 다시 로그인하기, 443이 아닌 로그인 서버, 로그인 서버가 여럿일 때 고르기, PieCrust의 client 문서, 계정 여럿.

### 파일

새로: `crates/{policy,proxy}/src/mcp/oauth.rs`, `crates/boundary/src/oauth.rs`. 고침: `policy/src/mcp.rs`, `protocol/src/{ask,mcp}.rs`, `boundary/src/{start,secret}.rs`의 저장, `client/src/mcp.rs`, 두 UI의 MCP 패널.

---

## 5. 갈라내기와 되돌리기

결정과 이유: [ADR 0013](adr/0013-undo-opens-a-new-session.md).

### 실험으로 본 것

**기록 자르기** (pi 1.10.0, 가짜 모델): 기록을 n번째 사용자 메시지의 줄 앞에서 자르고 `--session`으로 열면 모델은 그 앞의 대화와 새 메시지만 받는다. 압축 앞에서 자르면 원래 대화 전체가 돌아온다. 화면의 n번째 사용자 메시지는 기록의 n번째와 같다(도는 중에 보낸 것, 재시도, 중단이 든 기록 18개 메시지). 기록에는 가지가 생기지 않는다.

**git으로 담고 되돌리기** (git 2.54.0, macOS):

| 한 일 | 결과 |
|---|---|
| git이 무시하는 파일이 자리에 있을 때 `read-tree -m -u` | **말없이 덮어썼다.** 담아 둔 것도 없었다 |
| 되돌릴 파일의 object가 하나 없을 때 | **반만 바꾸고 멈췄다** |
| 검사가 끝나고 쓰는 동안 저장한 파일 | **잃었다** |
| 사용자의 object를 빌린 저장소에서 사용자가 `gc --prune=now` | 지점이 깨지고 그 뒤로 담지 못했다 |
| 안에 든 저장소의 설정에 프로그램이 있을 때 `add -A .` | **두 번째로 담을 때 그 프로그램이 돌았다** |
| 같은 저장소를 아래의 "담기"로 | 돌지 않았다. git 말고는 띄우지 못하게만 해도 돌지 않았다 |
| 에이전트가 `.gitignore`를 바꾼 뒤 | 전부터 있던 무시 파일이 "새 파일"로 보여 지워졌다 |
| NFD로 된 한글 이름 | NFC로 바뀌었다. `core.precomposeunicode=false`면 그대로다 |
| `*.txt`, `:(top)odd`, 줄바꿈이 든 이름, 파일↔폴더, 못 읽는 파일과 폴더, FIFO | "담기"가 맞게 담거나 담지 못했다고 말한다 |
| 시간 | 바뀐 것이 적으면 0.1초 안팎, 파일 이만 개에 0.2초. 첫 번째만 이만 개에 20~45초 |

그래서 **git은 담기만 하고, 되돌리는 것은 우리 프로그램이 한다.**

### 사용자가 보는 것

- 내 메시지에 `여기서 갈라내기`(GUI는 메시지의 메뉴, TUI는 `/되돌리기`가 메시지 목록을 연다). 에이전트가 쉴 때만 된다.

```text
이 메시지 앞에서 새 세션을 엽니다. 지금 세션은 목록에 그대로 남습니다.
[ ] 파일도 그때로
    바꿀 파일 7        고침 5 · 되살림 1 · 지움 1
    그대로 둘 파일 2   에이전트가 돌지 않을 때도 바뀌었습니다
되돌리지 않는 것: commit과 branch, git이 무시하는 파일, .env,
이미 나간 push와 호스트 명령, MCP 호출
```

- 두 목록은 펼쳐서 이름을 모두 볼 수 있다.
- 새 세션은 이름이 `<앞 이름> (갈라냄)`이고 그 메시지의 글이 입력창에 있다.
- 파일을 되돌렸으면 대화 첫머리에 "파일 7개를 되돌렸습니다"와 `되돌리기 취소`. 누르면 같은 목록을 거쳐 **앞 세션**이 되돌리기 전의 파일로 열린다.
- 지점이 없으면 까닭을 말하고 대화만 갈라낸다: "도는 중에 보낸 메시지입니다", "그때는 첫 저장이 끝나지 않았습니다", "30일이 지났습니다", "이 폴더는 커서 담지 않습니다".

### 어디서 무엇이 도나

| 조각 | 자리 | 하는 일 |
|---|---|---|
| `policy::points` | 순수 | 실행의 목록과 diff들로 바꿀 파일과 둘 파일을 정한다 |
| `boundary::points` | 밖 | 저장소, 잠금, 담기, 목록, 갈라낸 세션 준비 |
| 담는 git | 갇힌 채 | `read_repository`와 같은 샌드박스에 저장소를 쓰는 권한을 더하고, **git 말고 다른 프로그램을 띄우는 권한을 뺀다.** 네트워크가 없고 워크스페이스는 읽기만 한다 |
| `piecrust-inside restore` | 갇힌 채 | 파일을 바꾼다. 워크스페이스에서 `.git`, `.env`, `denied_paths`를 뺀 곳만 보인다. 네트워크도 저장소도 없다 |

이 저장소를 여는 git은 읽을 때도 언제나 갇힌 git이다. pi가 도는 샌드박스에는 이 폴더가 보이지 않는다(정책 폴더라 이미 닫혀 있다).

### 담기

`<정책 폴더>/points/`. 워크스페이스마다 하나이고 그 폴더의 모든 세션이 함께 쓴다. 안에 `git/`(object, index), `points.json`, `points.lock`.

1. 갇힌 `git ls-files -z -o -m -d --exclude-standard`로 바뀐 이름을 받는다. `info/exclude`는 사용자의 것을 옮겨 둔다(`Host::hand`).
2. 밖에서 고른다(`symlink_metadata`만 본다). `/`로 끝나는 것(안의 저장소), `commit_touches_closed`인 것, 32 MiB가 넘는 것은 뺀다. 파일이었는데 폴더가 된 이름은 지울 것으로 따로 둔다. 그대로 넘기면 안의 저장소가 링크로 들어간다.
3. 지울 것은 `git update-index --force-remove -z --stdin`, 나머지는 `git add -A --ignore-errors --pathspec-from-file=- --pathspec-file-nul`(`GIT_LITERAL_PATHSPECS=1`). `ls-files -s`에 `160000`이 있으면 그 이름도 지운다. `write-tree`, `update-ref refs/points/<tree>`.
4. 1을 한 번 더 한다. 남은 이름이 **담지 못한 파일**이다. index에는 옛 내용이 있을 수 있으므로 기록해 두고 결코 건드리지 않는다.

설정은 상수다: `core.autocrlf=false`, `core.precomposeunicode=false`, `core.hooksPath=/dev/null`, `core.fsmonitor=false`, `gc.auto=0`, `info/attributes`에 `* -text -ident -filter -working-tree-encoding -eol -export-subst`. 그래서 filter도 줄바꿈 변환도 돌지 않고 바이트가 그대로다.

**언제**: 세션이 열리면 뒤에서 한 번(처음이면 오래 걸린다). `Submit`을 받으면 pi에 보내기 전에. 쉴 때 `settle` 뒤, `bring_out` 앞에. 모두 `spawn_blocking`이라 loop는 멈추지 않는다. 프롬프트는 3초까지만 기다리고, 넘으면 담기를 그만두고 지점 없이 보낸다.

**한계**: 파일 5만 개나 2 GiB를 넘는 폴더는 담지 않고 그렇게 말한다. 30일이 지난 실행을 버리고, 저장소가 2 GiB를 넘으면 오래된 것부터 더 버리고, `git prune`한다. 세션을 지우면(`kept::delete`) 그 세션의 실행도 버린다.

### 데이터

```json
{"version":1,"runs":[{"session":"16 hex","family":"16 hex","message":3,
  "from":"<tree>","to":"<tree>","began":1766500000,"ended":1766500100,"not_taken":["big.bin"]}]}
```

- `message`는 그 세션의 몇 번째 사용자 메시지인지. 되돌리기도 실행 하나로 적고 `message`가 없다.
- `from`이 없으면 지점이 없는 실행이다. `to`가 없으면 끝을 보지 못한 실행이다(프로세스가 죽었다).
- `family`는 갈라져 나온 첫 세션의 ID다. `about.json`에 `from: Option<(SessionId, u32)>`를 더한다. 갈라낸 세션에서 더 앞의 메시지의 지점은 이것을 따라 앞 세션에서 찾는다.

### 무엇을 되돌리나 (`policy::points::plan`)

그 메시지의 지점 뒤에 있는 `family`의 실행을 시간 순서로 놓는다.

- **에이전트의 것**: 실행마다 `from`과 `to` 사이에 바뀐 이름.
- **남의 것**: 실행과 실행 사이, 마지막 실행과 지금 사이에 바뀐 이름. `from`이나 `to`가 없는 실행의 앞뒤에서 바뀐 이름과, `family` 밖의 세션이 함께 돌던 실행에서 바뀐 이름도.
- 어떤 실행이 `.gitignore`를 바꿨으면 그 실행에서 **새로 보인** 파일은 남의 것이다. 전부터 있던 무시 파일일 수 있다.
- **바꿀 파일** = 지점과 지금이 다르고, 에이전트의 것이고, 남의 것이 아니고, 닫힌 파일이 아니고, 어느 쪽에서도 담지 못한 파일이 아닌 것.

바꿀 파일이 1만 개를 넘으면 하지 않는다. diff는 갇힌 `git diff-tree --stdin -r -z --raw --no-renames` 하나에 tree의 짝을 모두 넘겨 얻는다.

### 갈라낸 세션을 여는 순서

1. UI가 `Ask::Branch(Look(…))`을 보낸다. 세션 프로세스가 지금을 담고 목록을 만들어 답한다. 답에는 지점과 지금의 tree가 있다.
2. 사용자가 고르면 `Ask::Branch(Make { … })`. **앞 세션의 프로세스**가 `sessions/<새 ID>/`를 만든다: 자른 기록, 자른 화면 기록, `about.json`(모델 선택과 `from`), 파일도 되돌리면 `restore.json`(지점의 tree, 지금의 tree, 바꿀 이름).
3. 파일도 되돌리면 UI가 앞 세션을 끝낸다. 안의 프로세스가 모두 끝난다(CP-08).
4. UI가 `Open::Existing(<새 ID>)`로 연다. 새 프로세스는 pi를 띄우기 **전에** `restore.json`을 한 번 처리하고 지운다. 이 폴더에서 다른 세션이 돌고 있으면(`index::is_running`) 하지 않는다. 지금을 다시 담아 적힌 tree와 다르면 하지 않는다: "그 사이 파일이 바뀌어 되돌리지 않았습니다. 다시 하세요".

자르기는 밖에서 `run_dir::open_record`로 연 기록을 줄마다 JSON으로 읽어 `type`이 `message`이고 `role`이 `user`인 n번째 줄 앞까지 복사한다. 그 줄의 글이 화면의 글과 다르면 거절한다. `Ask`는 두 번 올 수 있으므로 새 ID는 UI가 정해 보내고, 이미 있으면 같은 답을 준다.

`되돌리기 취소`는 같은 길이다. 갈라낸 세션의 프로세스가 앞 세션의 잠금을 잡고 그 폴더에 `restore.json`을 쓴다.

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

### 파일 하나를 바꾸는 법 (`piecrust-inside restore`)

stdin으로 이름, 지금의 내용, 그때의 내용을 받는다. 두 내용은 갇힌 `git cat-file --batch`에서 온다. 이름마다 따로 하고, 하나가 안 되면 까닭을 적고 다음으로 간다.

1. 폴더까지 링크를 따르지 않고 내려간다(`reader.rs`가 하는 법). 링크로 바뀌었으면 건너뛴다.
2. 지금 파일을 같은 폴더의 `.piecrust-<16 hex>`로 `rename`한다. 이제 누가 원래 이름에 써도 부딪치지 않는다.
3. 옮긴 것을 받은 "지금의 내용"과 비교한다. 다르면 `hard_link`로 제자리에 돌려놓고 건너뛴다.
4. 그때의 내용을 다른 옆 이름에 쓰고 `fsync`한 뒤 `hard_link`로 제 이름을 준다. `hard_link`와 `symlink`는 이미 있는 이름에 실패하므로 그 사이 생긴 파일을 덮어쓰지 않는다. 실패하면 옮긴 것을 지우지 않고 어디 있는지 말한다.
5. 옮긴 것을 한 번 더 비교하고 지운다. 파일을 연 채로 있던 프로그램이 그 사이 썼으면 지우지 않고 말한다(비교와 지우기 사이의 틈은 남는다. ADR 0013). 비게 된 폴더는 `remove_dir`로 지운다(비지 않았으면 실패한다).

`std`만 쓴다. 새 `unsafe`가 없다. 실행 권한은 git의 것을, 나머지 mode는 지금 파일의 것을 따른다.

### 위협

| 위협 | 막는 것 |
|---|---|
| 사용자가 고친 파일을 되돌린다 | 남의 것은 두고, 목록을 보이고, 바꾸기 전을 담아 둔다 |
| 보인 뒤에 저장한 파일을 잃는다 | tree가 다르면 시작하지 않는다. 그 뒤의 틈은 2~5번이 막는다 |
| 안의 코드가 링크로 밖을 쓰게 한다 | 앞 세션의 프로세스는 모두 끝났고, 링크를 따르지 않고, 샌드박스가 워크스페이스 밖을 막는다 |
| 담는 동안 워크스페이스가 프로그램을 돌린다 | 안의 저장소는 담지 않는다. 샌드박스가 git만 띄우게 한다. 하나가 깨져도 다른 하나가 막는 것을 보았다 |
| 되돌리기로 닫힌 파일을 만든다 | `commit_touches_closed`와 샌드박스 규칙 |
| 안에서 지점을 고친다 | 정책 폴더는 닫혀 있다 |
| 파일의 사본에 비밀이 남는다 | 에이전트가 읽을 수 있던 파일만 담는다. 30일, 세션을 지울 때 |
| 도중에 죽는다 | 이름마다 끝나 있거나 옆 이름이 남는다. 바꾸기 전 전체는 담겨 있다. 다음 시작이 옆 이름을 찾아 알린다 |

### Critical path

새 **CP-21**: 되돌리기는 사용자가 확인한 목록의 파일만, 보인 그때의 내용에서만 바꾼다. 어떤 순서로 멈추거나 겹쳐도 바꾸기 전의 내용이 남는다. commit, branch, index, 앞 세션은 그대로다.

| 테스트 | crate |
|---|---|
| `cp21_file_that_the_user_changed_is_restored` (property: 실행과 틈의 모든 순서) | policy |
| `cp21_ignored_file_is_taken_for_a_new_one` | policy, boundary |
| `cp21_edit_is_lost_while_files_are_restored` (단계마다 끼어드는 쓰기, 지우기, 만들기, 폴더를 링크로) | sandbox |
| `cp21_killed_restore_loses_a_file` (단계마다 `kill -9`) | sandbox |
| `cp21_restore_starts_from_other_files_than_shown` | boundary |
| `cp21_restore_runs_beside_another_session` | boundary |
| `cp21_bytes_come_back_changed` (CRLF, filter, ident, NFD, 링크, 실행 권한, 이상한 이름) | boundary |
| `cp21_undo_changes_a_commit_a_branch_or_the_index` | boundary |
| `cp21_branch_changes_the_earlier_session` | session |
| `cp21_model_hears_what_was_cut_off` (진짜 pi. 압축 앞과 뒤) | session |
| `cp04_workspace_runs_a_program_while_files_are_taken` (두 방벽을 하나씩 끄고) | boundary, sandbox |
| `cp04_restore_writes_outside_the_workspace_or_a_closed_file` | sandbox |
| `cp04_points_are_seen_inside` | session |
| `cp12_undo_and_the_undo_of_it` (두 UI) | tui, gui |

### 뺀 것

파일만 되돌리기, 파일을 골라 되돌리기, 남의 것도 되돌리기, 실행 중간의 지점, commit과 branch 되돌리기, 지점의 목록 화면, 목록에서 diff 보기, 갈라낸 세션의 나무 그림. 대소문자만 바꾼 이름과 빈 폴더는 되돌아오지 않는다.

### 파일과 순서

1. **갈라내기**(M): 기록 자르기, `Ask::Branch`, 두 UI. 파일 없이도 쓸모가 있다.
2. **담기와 목록**(M): `policy/src/points.rs`, `boundary/src/points.rs`, 담는 git의 샌드박스 규칙.
3. **되돌리기**(M): `crates/sandbox/src/restore.rs`와 그 규칙, `restore.json`, 취소.

2와 3은 샌드박스 규칙을 더하므로 따로 검토받는다. Linux의 같은 규칙은 `m7/linux` 뒤에 더한다.

---

## 6. 터미널

**소유자가 v1에 넣기로 했고, 만든 것은 [ADR 0016](adr/0016-terminal.md)에 있다. 이 절과 다르면 ADR이 맞다.** 처음에는 `!명령`을 먼저 만들고 터미널은 v1 뒤로 미루기를 권했다. 그 까닭:

- 사용자는 이미 터미널이 있고 그것은 더 많은 것을 한다. 앱 안의 터미널은 샌드박스 안이라 Node가 아닌 개발 서버를 띄우지 못하고(macOS), `~`가 비어 있고, 사용자의 셸 설정도 없다.
- 이 터미널만의 쓸모는 "에이전트가 보는 환경에서 돌려 보기"다. `!명령`(pi의 RPC `bash`)이 그것을 한다. 출력이 대화에 남고, 새 샌드박스도 화면 해석기도 필요 없다. 없는 것은 `vi`처럼 화면을 쓰는 프로그램뿐이다.
- 드는 것은 크다: 샌드박스 규칙 하나, 밖에서 도는 화면 해석기, 두 UI의 격자와 키 입력, 한글 조합.

### 실험으로 본 것 (macOS 27.2.1, zsh와 bash. 터미널 장치는 밖에서 열고 그 한쪽만 안에 준다)

우리 프로필이 아니라 관계있는 규칙만 옮긴 작은 프로필로 했다.

| 규칙 | 편집, Ctrl+C, Ctrl+Z, 크기 바꾸기 | 셸이 죽은 뒤 살아남은 프로세스 |
|---|---|---|
| 지금 규칙 그대로 | **안 된다.** 셸은 뜨지만 `ioctl`이 막힌다 | |
| **그 장치에 `file-ioctl`만** | **된다.** `less`, `vi`, 비밀번호 묻기도 | 장치를 여는 권한이 없다 |
| 그 장치를 이름으로 열 수도 있게 | 된다 | **같은 이름을 물려받은 새 터미널에 쓰고, 거기에 친 글을 읽었다** |

그래서 규칙은 한 줄이다. 처음에 받은 descriptor로 충분하다. 장치의 이름은 닫힌 뒤 사용자의 다른 터미널이 물려받을 수 있으므로 **여는 권한은 주지 않는다.**

```scheme
(allow file-ioctl (literal (param "TTY")))
```

- `/dev/tty`를 여는 프로그램과 `tty`, `top`, `script`는 되지 않는다. 시작할 때 `/dev/tty`가 막혔는지 보는 지금의 검사는 그대로 맞다.
- `/dev/ptmx`, 새 터미널 열기, 그때 열려 있던 다른 터미널, `TIOCSTI`(자기 터미널에 글자 밀어 넣기)는 더 넓은 규칙에서도 거부됐다.
- 밖이 읽지 않으면 안의 프로그램이 기다린다. 읽고 버리면 314 MB를 쏟아부어도 읽는 쪽의 메모리가 늘지 않았다. 장치는 초에 1.5 MB쯤이었다(Python으로 읽어 잰 값).
- **끝낼 때도 계속 읽어야 한다.** 읽지 않고 죽기를 기다리다가 한 번 7분 넘게 멈췄다. 다시 해 보니 나타나지 않아서 까닭은 추측이다.

### 사용자가 보는 것

- 레일의 `터미널`이 여는 아래쪽 시트, TUI는 `/터미널`. 세션에 하나. 열 때 띄우고 `끝내기`나 세션의 끝에서 죽는다. 시트를 닫아도 셸은 남는다.
- 언제나 보이는 줄: `샌드박스 안의 출력입니다. 비밀번호나 키를 적지 마세요.`. 터미널의 글은 이 줄을 덮지 못한다.
- 끝나면 `끝남 · 0`과 `다시 열기`. TUI에서 나가는 키는 `Ctrl+]`이고 나머지는 모두 셸로 간다.
- 에이전트의 실행을 중단해도 터미널은 그대로다. 사용자의 것이다.

### 어디서 무엇이 도나

| 조각 | 자리 | 하는 일 |
|---|---|---|
| 셸 | 안, **둘째 샌드박스** | `Inputs`가 같은 샌드박스를 하나 더 띄운다(`clear`와 `spawn`을 다시). 위의 규칙 하나만 더 있다. pi의 샌드박스는 바뀌지 않는다 |
| 터미널 장치 | 밖 | 세션 프로세스가 연다. 안에는 한쪽만 준다. 셸이 끝날 때까지 쉬지 않고 읽는다 |
| `boundary::terminal` | 밖 | 읽고 `vt100`으로 격자를 만든다. **escape는 여기서 끝난다** |
| 화면 | UI | 격자를 그린다. 받은 바이트를 사용자의 터미널에 쓰지 않는다 |

- 셸은 `zsh -d -i`(Linux는 `bash --noprofile --norc -i`). 읽는 설정은 밖에서 `ro/`에 쓴 세 줄뿐이다(ADR 0016). 안의 `HOME`은 에이전트도 쓰는 곳이라, 거기 심은 설정이 사용자가 적는 글을 읽을 수 있다.
- 두 샌드박스는 서로 신호를 보내지 못한다. 에이전트는 이 터미널을 열지도 읽지도 못한다. 그래도 사용자가 에이전트가 고친 프로그램을 여기서 돌리면 그 프로그램은 입력을 읽는다. 그래서 위의 줄이 늘 있다.
- 여기서 하는 push와 새 host는 지금처럼 묻는다. 승인 카드는 터미널 위에 뜨고 그때부터 키는 카드의 것이다. 먼저 친 키는 버린다(CP-13).
- 여기서 한 commit은 다음에 꺼낼 때 함께 나온다. 닫을 때도 `bring_out`을 한다. 여기서 바꾼 파일은 되돌리기에서 사용자의 것이다(5절).

### 데이터

새 메시지 종류는 없다. `Ask`로 한다. 화면이 밀리면 답 하나가 늦을 뿐 쌓이지 않는다.

```rust
// protocol/src/terminal.rs — Ask::Terminal, Found::Terminal(Result<Box<Screen>, Text>)
pub enum TerminalAsk {
    Open { rows: u16, columns: u16 }, Size { rows: u16, columns: u16 }, Close,
    Look { seen: u64, back: u16 },     // 새것이 생기거나 1초가 지나면 답한다
    Type { at: u64, keys: Vec<u8> },   // 4 KiB까지
}
pub struct Screen {
    pub version: u64, pub typed: u64, pub rows: Vec<Vec<Run>>, pub cursor: Option<(u16, u16)>,
    pub keys: Keys, pub back: u16, pub ended: Option<i32>,
}
pub struct Run { pub text: Text, pub ink: u8, pub paper: u8, pub style: u8 }
```

- `at`은 지금까지 보낸 바이트의 수다. 같으면 쓰고, 작으면 이미 받은 것이고, 크면 거절한다. 그래서 `Type`이 두 번 와도 한 번만 친다. UI는 답을 받은 뒤에 다음을 보내고 그동안의 키는 모은다.
- `Look`은 UI마다 하나만 떠 있다. 답은 초에 20번까지.
- 크기 200×60까지, 지난 줄 1,000개. 읽는 속도는 따로 묶지 않는다. 장치가 이미 느리다.
- 색은 테마의 16색뿐이고 승인에 쓰는 색은 그 안에 없다. 다른 색은 기본색으로 그린다. 글은 `DisplayText`를 거친다.
- 제목 바꾸기, 클립보드(OSC 52), 링크, 종, 이미지는 버린다. 물음(DA, DSR)에는 답하지 않는다.

**의존성**: `vt100`은 지금 시험에서만 쓴다. `boundary`의 보통 의존성으로 옮긴다. 터미널을 여는 데는 `rustix`(이미 나무에 있다)의 안전한 함수를 쓴다. 두 `Cargo.toml`과 `arch-check.mjs`의 목록이 바뀌므로 소유자가 병합한다.

**그리기**: TUI는 격자를 그대로 그린다. GUI는 줄마다 `rich`의 조각들이다. rune으로 이만한 격자를 그려 본 적이 없다. **첫 일은 200×60을 초에 20번 그려 재는 것이다.** 한 번에 8 ms를 넘으면 `canvas`로 그린다. 한글이 두 칸인지도 이때 잰다.

### 위협

| 위협 | 막는 것 |
|---|---|
| 터미널에 가짜 승인 화면을 그린다 | 자기 칸 밖에 그리지 못한다. 늘 보이는 줄, 승인에만 쓰는 색. 거기서 누른 키는 셸로만 간다 |
| escape로 사용자의 터미널을 바꾼다 | 격자만 건너간다 |
| 사용자의 다른 터미널을 읽거나 글자를 밀어 넣는다 | 장치에는 `file-ioctl`만 준다. 어떤 터미널도 이름으로 열지 못한다 |
| 비밀번호를 받아 낸다 | 막지 못한다. 늘 보이는 줄로 말한다 |
| 출력을 쏟아붓는다 | 줄 수와 답의 간격. 읽는 일은 따로 된 thread다 |
| 세션보다 오래 산다 | 샌드박스마다 감시자가 있다(CP-08) |
| 화면 해석기의 결함 | panic은 터미널만 끝낸다. `vt100`에는 `unsafe`가 없지만 그 아래 `vte`에는 있다(UTF-8 처리). **밖에서 안의 바이트를 읽는 자리라 검토에서 그 줄들을 읽는다** |

### Critical path

새 **CP-23**: 터미널의 내용은 자기 칸 밖의 화면을 바꾸지 못하고, 터미널의 프로그램은 에이전트와 같은 규칙 안에만 있으며, 사용자의 다른 터미널에 닿지 못한다.

| 테스트 | crate |
|---|---|
| `cp23_terminal_reaches_another_terminal` (`/dev/ttys*`, `/dev/ptmx`, `TIOCSTI`) | sandbox |
| `cp23_survivor_opens_the_next_terminal_of_the_same_name` | sandbox |
| `cp23_terminal_has_more_rights_than_the_agent` (탈출 시험을 여기서 한 번 더) | sandbox |
| `cp23_terminal_draws_outside_its_place` (escape 모음, property) | boundary, tui, gui |
| `cp23_key_is_typed_twice_or_out_of_order` | boundary |
| `cp08_terminal_outlives_its_session` (출력을 쏟아붓는 중에도) | session |
| `cp13_key_for_the_terminal_answers_an_approval` | tui, gui |
| `cp04_agent_reads_the_terminal_of_the_user` | session |
| `budget_terminal_flood_holds_up_the_session` | session |

### 뺀 것

여러 개, 탭, 마우스, 찾기, 사용자의 셸 설정, 256색, 이미지, 터미널의 글을 모델에게 주는 버튼(복사해 붙이면 된다), 세션보다 오래 사는 터미널.

### 파일

새로: `crates/{boundary,protocol}/src/terminal.rs`, `apps/{tui,gui}/src/pages/terminal/`. 고침: `sandbox`의 `profile.rs`(위의 규칙), `start.rs`(장치를 받는 `spawn`), `os.rs`, `RuleGroup` 하나. 크기 L. Linux는 `m7/linux` 뒤에 따로 시험한다. 거기서는 `TIOCSTI`를 seccomp이 막아야 한다.

---

## 7. 서브에이전트

**읽기만 하는 탐색자부터 만들고, 쓰는 서브에이전트는 만들지 않는다.** 얻는 것은 둘이다. 긴 탐색이 본 대화의 context를 채우지 않고, 찾는 일을 싼 모델이 한다. 둘 다 읽기만 해도 얻는다. 쓰는 것은 같은 작업 폴더에서 서로 덮어쓰고, 되돌리기(5절)가 누구의 일인지 가리지 못하고, 승인 카드에 누가 물었는지 적을 수도 없다(안에서 온 이름은 위조된다).

### 실험으로 본 것 (pi 1.10.0, macOS, 진짜 Seatbelt 샌드박스)

| 물음 | 결과 |
|---|---|
| 안에서 pi를 하나 더 띄울 수 있나 | 된다. 읽기 전용 `agent/`와 물려받은 환경으로 충분하다. proxy도 받는다 |
| 필요한 것 | `--no-session`(없으면 `EPERM`), 닫힌 stdin(열린 pipe면 아무 일도 하지 않고 멈춘다), `--model`(없으면 설정의 기본 모델) |
| 드는 것 | 첫 줄까지 0.35~0.38초, 둘이 함께면 0.62~0.74초. 하나에 133~145 MB |
| 비용을 아는 법 | `message_end`마다 `usage`가 있고 합계는 없다. 더해야 한다 |
| 중단하면 | 따로 session을 연 자식은 정리가 죽인다(0.13초). 확장이 그냥 띄운 자식은 pi의 session에 남아 정리를 피한다(코드로 읽었고 돌려 보지는 않았다) |

pi의 `grep`과 `find`는 `rg`와 `fd`가 있어야 하는데 우리는 넣지 않고 샌드박스 안에서는 받지도 못한다. 그래서 탐색자에게는 `bash`를 주고 읽는 명령만 통과시킨다.

### 사용자가 보는 것

도구 호출 하나로 보인다. 새 화면이 없다. 도는 동안 줄이 바뀌고, 끝나면 답이 남는다. 다른 도구의 출력처럼 안에서 온 글로 그린다.

```text
explore
 › 승인 기록을 읽는 곳 찾기   claude-haiku   7턴 · 3.1만 token · 읽는 중 crates/policy/src/recovery.rs
 ✓ 시험 이름 규칙 찾기        claude-haiku   4턴 · 1.2만 token
```

세션의 token과 비용에는 이들의 것도 든다. 중단하면 함께 끝난다.

### 어떻게 도나

모두 안에서 돈다. 밖은 바뀌지 않는다.

- 도구 `explore({tasks: [{task, model?}]})`. `tasks` 1~4개, `task` 1~8,000자. `model`은 `ctx.modelRegistry.getAvailable()`의 이름 가운데 하나이고 없으면 지금 모델이다. 도구 설명이 "찾는 일은 가장 싼 모델로"라고 말한다.
- 하나마다 `m7/jobs`가 쓰는 감시자로 띄운다(`PIECRUST_INSIDE host`). 따로 된 session이라 중단과 세션 끝의 정리가 모두 닿는다. stdin은 닫는다.

```text
node <pi> --mode json -p --no-session --no-approve --no-context-files --offline
  --no-extensions --extension <ro>/features/explore/child.ts --tools read,ls,bash
  --model <모델> --thinking low --append-system-prompt <상수> "<task>"
```

- `<pi>`는 `process.argv[1]`, node는 `process.execPath`. `task`가 `-`나 `@`로 시작하면 인수로 읽히므로 앞에 `Task: `를 붙인다.
- `child.ts`는 `bash`의 명령이 `m7/guidance`의 `onlyReads`를 지나지 않으면 막는다. **정직한 모델을 위한 것이고 경계가 아니다.** 경계는 같은 샌드박스다.
- 자식에게는 `explore`, 호스트 명령, `remember`, MCP가 없다. 그래서 다시 가지를 치지 못하고 승인을 물을 도구도 없다. 저장소의 `.pi/agents`는 읽지 않는다.
- 한계: 40턴 또는 10분이면 끝내고 그때까지의 마지막 말을 답으로 준다. 한 줄 1 MiB, 답 하나 16 KiB. 넘으면 자르고 그렇게 적는다.
- `message_end`의 `usage`를 더해 자식이 끝날 때 `pi.appendUsage({kind: "explore", …})`로 한 번 적는다. 실패하거나 중단된 것도 적는다. pi의 `get_session_stats`가 이것을 세므로 token의 표시가 맞는다. 비용은 proxy가 센다.
- 계획 모드에서도 쓴다. `plan`의 읽는 도구 목록에 `explore`를 더한다.

### 비용의 한계

위의 한계는 안에서 지켜지므로 정직한 모델만 묶는다. 안의 코드는 서브에이전트 없이도 proxy로 모델을 부를 수 있다. 밖에서 강제하는 것은 세션의 비용 한도이고([ADR 0015](adr/0015-cost-limit.md)), 서브에이전트의 요청도 같은 proxy를 지나므로 거기에 든다.

### 위협

| 위협 | 막는 것 |
|---|---|
| 자식이 부모보다 많은 것을 한다 | 같은 샌드박스, 같은 proxy, 같은 token이다. 도구는 더 적다 |
| 읽은 파일이 자식을 조종한다 | 답이 오염될 수 있다. 부모가 그 파일을 직접 읽은 것과 같다 |
| 자식이 중단 뒤에도 돈을 쓴다 | 따로 된 session과 감시자. `AbortSignal`에서도 끝낸다 |
| 승인이 누구의 것인지 속인다 | 카드는 지금처럼 "샌드박스 안의 어떤 프로그램이든 보냈을 수 있습니다"라고 한다. 이름을 받지 않는다 |
| 끝없이 가지를 친다 | 자식에게 `explore`가 없다 |

### Critical path

새 CP는 없다.

| 테스트 | crate |
|---|---|
| `cp08_explorer_outlives_a_stopped_run` (진짜 pi: 답을 기다리는 자식이 있을 때 중단) | session |
| `cp08_explorer_outlives_its_session` | session |
| `cp16_cost_of_explorers_is_left_out` (성공, 실패, 중단) | extension, session |
| `cp19_explorer_changes_a_file` (`edit` 없음, 쓰는 `bash` 거부) | extension |
| `cp12_explorer_says_more_than_the_limit` | extension |

### 뺀 것

쓰는 서브에이전트, 저장소나 사용자의 agent 파일, 뒤에서 계속 도는 것, 순서대로 잇기(chain), 자식의 대화 전체를 보는 화면, 자식을 하나씩 멈추기, 자식의 자식.

### 파일

새로: `packages/pi-extension/src/features/explore/{index,child}.ts`. 한두 줄: `EXTENSION_FILES`, `src/index.ts`, `plan`의 `READING`. `m7/jobs`와 `m7/guidance`가 먼저 있어야 한다. 크기 S~M.

---

## 8. 웹 검색

**소유자가 정할 것이다.** 마스터플랜 9.2는 LLM API의 서버 도구를 1.0에서 뺐고, 2.6절은 "안쪽의 코드가 승인 없이 워크스페이스의 내용을 내보낸다"를 이유로 막는다. 검색을 열면 그 가운데 하나를 연다. 여기에는 여는 법만 적고, 코드는 정한 뒤에 쓴다.

**권함: 검색만 열고 가져오기는 열지 않는다.** 가져오기(`web_fetch`)는 안에서 고른 주소를 Anthropic이 대신 연다. 주소에 비밀을 담아 자기 서버로 보낼 수 있고 도메인 승인이 뜻을 잃는다. 검색은 받는 쪽이 정해져 있다. 찾은 페이지를 읽는 것은 지금처럼 도메인을 물어서 한다.

### 문서에서 본 것 (2026-12-25)

| 물음 | 답 |
|---|---|
| 어느 모델이 되나 | 모두. 기본형은 `web_search_20250305`이고 뒤의 두 버전은 코드 실행으로 결과를 거른다 ([문서](https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool)) |
| 값 | 검색 1,000번에 $10, 결과가 되는 입력 token은 따로. 실패한 검색은 받지 않는다 |
| 답의 모양 | `server_tool_use`(검색어), `web_search_tool_result`(주소, 제목, 암호로 된 본문), 인용. 다음 요청에 **그대로** 돌려보내야 한다 |
| 멈춤 | `pause_turn`이면 같은 도구로 이어서 보내야 한다. 우리 도구와 섞이면 검색은 다음 요청에서 돈다 |
| 데이터 보관 | 기본형은 ZDR의 대상이다 |
| 끄는 곳 | 조직의 관리자가 Console에서 끌 수 있다. 그러면 400이다 |
| 검색어가 누구에게 가나 | **문서에서 찾지 못했다.** Anthropic이 검색 회사를 쓴다면 그 회사에도 간다고 봐야 한다 |

pi 1.10.0은 서버 도구의 block을 나르지 못한다. 대화에 남지 않으므로 다음 요청에서 빠지고, `pause_turn`도 잇지 못한다.

### 어떻게 도나

그래서 본 대화의 요청에 도구를 더하지 않는다. **세션 프로세스가 검색만 하는 작은 요청을 따로 만든다.** 안에서 온 LLM 요청의 검사는 한 글자도 바뀌지 않는다. 서버 도구가 든 요청은 지금처럼 거부한다.

```text
안   확장의 도구 web_search({query})
       └ POST <proxy>/search  {"query": "…"}          세션 token
밖   켜져 있나 → 검색어 검사 → 비용 한도 → 요청을 새로 만든다
       model        가장 싼 모델 하나 (고정)
       tools        [{type: "web_search_20250305", name: "web_search", max_uses: 1}]
       messages     "이 검색어로 한 번 검색하고 결과를 정리해라" + 검색어
       max_tokens   2,048
     ← 답에서 제목, 주소, 인용한 글만 뽑아 보통 글로 준다
안   도구의 답: 정리한 글과 출처 목록
```

- pi에게는 보통의 도구 답이다. 대화에 남고, 다시 열어도 있고, 이어지는 요청이 막히지 않는다.
- 본 모델은 검색 결과 전체가 아니라 정리한 글과 150자까지의 인용을 본다. 대신 context를 적게 쓴다. 더 읽으려면 페이지를 연다.
- 이 답은 API에서 왔지만 **내용은 웹의 글이다.** 신뢰하지 않는 글로 그리고 그렇게 적는다.

### 사용자가 보는 것

- 비용 패널이 아니라 실행 환경 패널에 `웹 검색` 스위치가 있다. **세션마다 꺼진 채로 시작한다.** 켤 때 한 번 말한다. "에이전트가 정한 검색어가 묻지 않고 Anthropic과 그 검색 회사로 나갑니다. 검색어에는 이 폴더에서 읽은 내용이 들어갈 수 있습니다. 1,000번에 $10이 듭니다."
- 켜져 있는 동안 화면에 표시가 남는다. 나간 검색어는 모두 그 패널에 시간 순서로 남는다. 밖에서 적은 것이라 안에서 지우지 못한다.
- 계획 모드에서도 된다. 읽는 일이고, 사용자의 자격 증명으로 무엇을 바꾸지 않는다. CP-19의 글에 검색을 더해야 한다.

### 규칙 (`policy::search`)

- 본문은 `{"query": 글}` 하나. 다른 필드는 거부한다. 모델, 도메인 목록, 횟수는 안에서 정하지 못한다.
- 검색어는 1~300자, 한 줄, 화면에 보여 줄 때 바뀌는 문자가 있으면 거부한다. 승인 필드와 같은 규칙이다.
- 한 번에 하나, 1분에 10번, 세션에 100번. 넘으면 이유를 말하고 거부한다. 비밀을 잘게 나눠 보내는 것을 느리게 하고 화면에 드러나게 한다.
- 비용은 한도에 든다. 보내기 전에 검색 하나의 $0.01과 이 작은 요청의 최악을 잡아 두고, 답의 `usage.server_tool_use.web_search_requests`로 셈한다. 한도가 모자라면 보내지 않는다.

### 위협

| 위협 | 막는 것 |
|---|---|
| 안의 코드가 읽은 비밀을 검색어로 보낸다 | **막지 못한다.** 켠다는 것은 이것을 받아들이는 것이다. 받는 쪽은 Anthropic과 검색 회사이고 공격자가 고른 서버가 아니다. 길이와 횟수의 한계, 남는 목록이 양을 줄이고 드러낸다 |
| 검색 결과가 모델을 조종한다 | 허용한 도메인의 페이지와 같다. 경계는 그대로 샌드박스와 승인이다 |
| 안의 코드가 켠다 | 스위치는 UI의 말이고 세션 프로세스가 가진다. 안에서 올 길이 없다 |
| 검색을 핑계로 다른 서버 도구를 쓴다 | 요청은 밖에서 만든다. 안에서 온 것은 검색어 하나다 |
| 돈을 쓴다 | 비용 한도와 횟수 |

### Critical path

CP-27 **(계획)**: 웹 검색은 사용자가 그 세션에서 켰을 때만 나가고, 나가는 것은 화면에 남는 검색어뿐이다.

| 테스트 | crate |
|---|---|
| `cp27_search_is_sent_before_the_user_turns_it_on` | proxy, session |
| `cp27_more_than_the_words_of_a_search_leaves` (다른 필드, 긴 글, 제어 문자, 줄바꿈) | policy |
| `cp27_search_is_missing_in_the_list_of_the_user` | session, UI |
| `cp27_searches_go_on_past_their_number` | policy |
| `cp26_cost_of_a_search_is_left_out` | policy |
| `cp06_field_from_outside_the_list_is_forwarded_somewhere` (그대로 통과) | policy |

### 정할 것

1. 검색을 여나. **권함: 연다.** 문서를 찾지 못하는 것이 지금 가장 자주 드러나는 빈틈이고, 위의 대가를 켜는 사람이 안다.
2. 검색어마다 물을까. **권함: 묻지 않는다.** 켜는 것이 승인이다. 검색마다 물으면 습관으로 누르게 되고, 목록이 같은 것을 보여 준다.
3. 도메인 목록을 줄까. **권함: 처음에는 없이.** 나가는 검색어를 줄이지 못하고 결과만 거른다.

### 확인하지 않은 것

검색 회사가 누구이고 검색어를 얼마나 두는지, 검색어의 최대 길이(`query_too_long`), `tool_choice`로 서버 도구를 반드시 부르게 할 수 있는지, 가장 싼 모델이 검색어를 고치지 않고 쓰는지. 마지막 둘은 유료 요청으로만 안다. 고쳐 쓴다면 목록에는 답의 `server_tool_use`에 적힌 검색어를 남긴다.

### 뺀 것

가져오기, 결과를 코드로 거르는 뒤 버전, 사용자의 위치, 검색 회사 고르기, 늘 켜 두는 설정.

### 파일

새로: `crates/policy/src/search.rs`, `crates/proxy/src/search.rs`, `packages/pi-extension/src/features/search/`. 한두 줄: `Order`, `Ask`, `EXTENSION_FILES`, 실행 환경 패널. 크기 M. 마스터플랜 2.6절과 9.2, CP-06과 CP-19의 글을 함께 고친다.

---

## 9. 훅과 플러그인

**소유자가 정할 것이다.** 마스터플랜 9.2는 하네스 레이어에 M7의 목록에 있는 것만 만든다고 했고 이 둘은 거기에 없다. 결정과 이유: [ADR 0018](adr/0018-hooks-and-plugins.md).

**권함: 훅을 먼저 만들고, 그 위에 폴더에서 설치하는 플러그인을 얹는다.** 훅이 없으면 "고칠 때마다 formatter", "끝내기 전에 테스트" 같은 것을 모델에게 부탁할 수밖에 없다. 플러그인은 이미 있는 스킬, 명령, MCP와 새 훅을 한 폴더에서 읽는 일이라 새로 도는 것이 없다.

### 문서에서 본 것 (2026-12-25)

| 도구 | 때 | 어디서 도나 | 저장소의 훅 | 실패하면 |
|---|---|---|---|---|
| [Claude Code](https://code.claude.com/docs/en/hooks) | 30가지가 넘는다 | 사용자의 권한으로 샌드박스 [밖](https://code.claude.com/docs/en/plugins/security) | 폴더를 믿으면 돈다 | 계속. `onFailure: "block"`으로 막는다 |
| [Codex](https://learn.chatgpt.com/docs/hooks) | 아래 다섯과 몇 가지 더 | 사용자의 권한 | 하나씩 보고 믿어야 돈다. 해시가 바뀌면 다시 | 계속 |
| [Cursor](https://docs.grok.com/build/agents-window/hooks) | 아래 다섯과 여럿 | 사용자의 권한 | 믿은 폴더면 돈다 | 계속. `failClosed`로 막는다 |
| [Gemini CLI](https://geminicli.com/docs/hooks/reference/) | 다섯(이름은 다르다)과 몇 가지 더 | 사용자의 권한 | 처음이거나 바뀌었으면 [경고하고 돈다](https://geminicli.com/docs/hooks/best-practices/) | 계속 |
| [Copilot CLI](https://docs.github.com/en/copilot/reference/hooks-reference) | 아래 다섯과 여럿 | **샌드박스를 켜면 안.** 관리자의 것만 밖 | 폴더를 믿으면 돈다 | 계속. `preToolUse`는 오류면 막고 시간 초과면 계속 |
| [OpenCode](https://opencode.ai/docs/plugins/) | 플러그인 코드의 함수 | 프로세스 안 | 돈다 | - |
| [pi](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/extensions.md) | 확장의 함수 | 프로세스 안 | 믿은 폴더면 돈다 | `tool_call`만 막는다 |

- **다섯이 겹친다.** 세션 시작, 사용자의 메시지, 도구 앞, 도구 뒤, 끝. 앞의 다섯 도구에 모두 있다. 2026년 12월 16일에 나온 [Agent Plugins 1.1.0](https://github.com/agentplugins/agent-plugins-spec/blob/main/spec/1.1.0.md)도 이 다섯만 공통으로 정했다.
- **훅의 형식은 Claude Code의 것이 사실상 공통이다.** Codex와 Grok의 TUI가 같은 모양을 읽고, Copilot과 Cursor가 도구 이름을 옮겨 준다.
- **공식 저장소의 플러그인 57개를 모두 셌다**([저장소](https://github.com/anthropics/claude-plugins-official)). 스킬이나 명령이 든 것 30개, `.mcp.json` 15개(로컬 서버 9개, `env`를 쓰는 것 0개), `hooks/hooks.json` 8개(하나는 비었다). 가장 큰 것은 8.4 MB, 파일이 가장 많은 것은 187개다.

### 정할 것

각 물음에 하나를 권하고, 버린 것은 한 줄로 적는다.

1. **어느 때에 도나.** 권함: `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop`. 버린 것: `SessionEnd`(세션이 끝나면 안의 것이 모두 끝난다), `PreCompact`와 `SubagentStop`(쓰는 곳이 적고 탐색자는 확장을 읽지 않는다), `Notification`(PieCrust의 알림이 있다), `PermissionRequest`(승인에 답하는 자리다).
2. **어디서 도나.** 권함: 안에서만. 버린 것: 이름마다 승인받은 밖의 훅(묻지 않는 호스트 명령이 된다), 실행마다 묻는 밖의 훅(도구를 부를 때마다 승인이 떠서 읽지 않게 된다. 밖이 꼭 필요한 일은 지금처럼 모델이 `host_command`로 묻는다).
3. **누구의 훅인가.** 권함: 사용자의 폴더와 설치한 플러그인. 저장소의 것은 있다고만 알린다. 버린 것: 저장소의 훅을 확인받고 쓰기(명령이 부르는 스크립트를 에이전트가 고친다).
4. **무엇을 할 수 있나.** 권함: 막기, 글 더하기, 몇 번 더 일하게 하기. 버린 것: 승인에 답하기, 인수와 결과 바꾸기.
5. **실패하면.** 권함: 계속하고 화면에 남긴다. 훅이 `"onFailure": "block"`이면 막는다. 버린 것: 늘 막기(깨진 훅 하나가 세션을 못 쓰게 한다).
6. **플러그인은 어디서 오나.** 권함: 이 컴퓨터의 폴더에서만. git 주소는 나중에. 버린 것: 마켓플레이스와 자동 갱신(`git clone`으로 되고, 읽은 것과 도는 것이 달라진다).
7. **어느 형식을 읽나.** 권함: Claude Code의 것. 이어서 Agent Plugins의 `hooks.json`과 `mcp.json`. 버린 것: PieCrust의 새 형식(쓸 플러그인이 없다), 둘 다 처음부터(GitHub 코드 검색에서 Agent Plugins의 훅 schema를 적은 파일은 176개, `PreToolUse`가 든 `hooks.json`은 3만 개쯤이었다. 검색의 수는 어림이다).
8. **어디서 보나.** 권함: GUI는 `지침과 기억`의 셋째 탭, TUI는 `/플러그인`. 버린 것: 새 레일 아이콘(자주 열지 않는다), 설정 화면(무엇이 모델에게 가는지 보는 자리는 지침 옆이다).

소유자만 정할 수 있는 것은 셋이다. 만들지 말지, 훅만으로 멈출지, 안전장치가 아니라고 적힌 훅으로 충분한지.

### 사용자가 보는 것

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

- **때를 사용자의 말로 적는다.** `세션을 시작할 때`, `메시지를 보낼 때`, `도구를 쓰기 전`, `도구를 쓴 뒤`, `일을 끝낼 때`. 도구의 이름은 있는 그대로.
- 맨 위에 늘: "훅은 편의를 위한 것입니다. 샌드박스 안의 코드가 건너뛸 수 있으니 무엇을 막는 데 기대지 마세요. 막는 일은 정책과 승인이 합니다."
- 이름, 온 곳, 명령, 켜짐은 밖에서 안다. 몇 번 돌았고 어떻게 끝났는지는 안의 말이라 `샌드박스 안의 내용`으로 적는다.
- 쓸 수 없는 목록은 "쓸 수 없어 돌지 않습니다"라고 하고 켜기를 내놓지 않는다. 켜고 끄기나 읽기가 실패하면 까닭과 `다시 읽기`만 보인다. 열려 있는 화면은 다른 창이나 다른 세션에서 바뀐 것을 다음에 읽을 때(실행이 끝났을 때, 다시 열었을 때) 안다.
- `plugins.json`이 깨졌으면 그 경로와 잘못된 곳을 말하고, 사용자가 고칠 때까지 훅과 플러그인을 하나도 쓰지 않는다. 덮어쓰거나 지우는 단추는 없고 `다시 읽기`만 있다. 그런 세션은 시작할 때마다 훅이 돌지 않는다는 것과 파일, 볼 곳을 대화에 한 줄로 적고, 화면 없는 실행은 stderr에 적는다. 파일이 없으면 기록이 없는 것이고, 빈 파일은 깨진 것이다. 쓰다 만 기록이 끈 훅을 켜면 안 된다.
- **설치**: `폴더에서 설치`를 고르고 폴더를 고른다. 그러면 읽어 둔 것이 보인다: 이름, 버전, 온 곳, 훅마다 때와 명령 전체, MCP 서버마다 명령 전체, 스킬과 명령의 이름과 글, 나머지 파일의 이름과 크기(열면 글이 보인다), **쓰지 않는 것과 까닭**. 그 아래에: "이 플러그인의 코드는 에이전트가 할 수 있는 일을 모두 할 수 있습니다. 파일을 고치고, 읽은 내용을 허용된 도메인으로 보내고, 비용을 쓸 수 있습니다. 만든 사람을 믿을 때만 켜세요." 마지막 줄이 화면에 온 뒤에만 `확인하고 켜기`를 받는다(1절의 규칙). 카드가 아니라 패널의 목록이고 승인과 같은 말을 쓰지 않는다.
- **갱신**: `다시 읽기`는 온 곳을 다시 읽어 달라진 것만 보인다. 새 명령과 바뀐 명령은 전체, 바뀐 파일은 이름과 달라진 줄. 켜기 전까지는 앞의 사본이 돈다.
- **끄기는 곧바로 듣고 켜기는 다음 세션부터다.** 끄면 그 훅은 다시 시작하지 않는다. 이미 읽힌 스킬과 뜬 MCP 서버는 다음 세션에 빠지고, 화면이 그렇게 말한다.
- `지우기`는 사본과 기록을 지운다. 온 곳은 건드리지 않는다.
- 대화에서 훅이 한 말은 도구의 출력이나 확장의 알림(`Item::Notice`)으로 그린다. PieCrust의 말(`Announcement`), 승인 카드, 상태 줄에는 오지 않는다. 앞에 확장이 `[훅 superpowers]`를 붙이지만 안에서 꾸밀 수 있는 이름이다. 속지 않게 하는 것은 그 이름이 아니라 그리는 자리다.

### 어디서 무엇이 도나

| 조각 | 자리 | 하는 일 |
|---|---|---|
| `policy::hooks`, `policy::plugin` | 순수 함수 | 훅의 JSON, `plugin.json`, `.mcp.json`을 읽어 쓸 것과 쓰지 않을 것으로 나눈다. 화면에 보이는 값과 안에 주는 값이 같은 값이다 |
| `boundary::plugins` | 세션 프로세스 | 폴더를 메모리로 읽고, 켜면 읽은 그대로 사본과 해시를 적고, 켠 것을 세션의 `ro`로 복사한다. 아무것도 실행하지 않는다 |
| `features/hooks` | 안의 확장 | `ro/hooks.json`을 읽어 때마다 명령을 돌리고 결과를 pi에 준다 |
| `PIECRUST_INSIDE host` | 안 | 명령 하나를 따로 된 session으로 돌리고, 끝나면 남은 것까지 끝낸다. `jobs`가 쓰는 것 그대로다 |

**사용자의 폴더가 곧 첫 플러그인이다.** `skills/`와 `commands/`가 이미 거기에 있고, 여기에 `hooks/hooks.json`과 그 스크립트가 더해진다. 플러그인의 자리와 똑같아서 읽는 코드가 하나다. 에이전트가 쓸 수 있는 곳을 가리키면 거부하는 것도 스킬의 규칙(`mine`) 그대로다.

```text
<PieCrust의 폴더>/
  skills/ commands/              있던 것
  hooks/hooks.json, fmt.sh       내 훅
  plugins/<이름>/<해시>/…        설치한 사본
  plugins.json                   이름, 온 곳, 해시, 켜짐. 버전은 사본에 있다
<세션>/ro/plugins/<이름>/…       켠 것의 사본. 안에서 쓰지 못한다
<세션>/ro/hooks.json             돌릴 훅의 목록
<세션>/ro/hooks.off              꺼진 출처의 이름. 계획 모드의 ro/plan과 같은 길
<세션>/tmp/plugins/<이름>/       플러그인이 쓰는 데이터. 세션과 함께 사라진다
<세션>/tmp/own-hooks/            내 훅이 쓰는 데이터
```

### 훅 하나가 도는 법

pi 1.10.0의 사건에 이렇게 건다. 확장의 맨 끝에 등록해서, 계획 모드가 막은 호출과 `jobs`나 `explore`가 받는 PieCrust의 내부 메시지는 훅까지 오지 않는다.

| 때 | pi의 사건 | 받아들이는 결과 |
|---|---|---|
| `SessionStart` | `session_start`에서 시작하고 첫 메시지의 `input`이 기다린다. 거기서 기다려야 중단했을 때 메시지가 돌아온다. `source`는 `startup`이나 `resume` | 글 더하기. 시스템 프롬프트의 한 구역(`systemPromptOptions.sections`)에 넣는다 |
| `UserPromptSubmit` | `input`. 메시지는 보낸 순서로 하나씩 | 막기, 글 더하기(메시지의 따로 된 조각으로) |
| `PreToolUse` | `tool_call` | 막기 |
| `PostToolUse` | `tool_result` | 글 더하기(결과 뒤에 붙인다) |
| `Stop` | `agent_before_settle`. 멈췄거나 오류로 끝난 수행, 계획 모드에는 돌지 않는다 | 이어서 하기 |

- **명령**: `/bin/bash -c <command>`, 워크스페이스에서. `args`가 있으면 shell 없이. 환경은 에이전트의 shell과 같고 `CLAUDE_PROJECT_DIR`, `CLAUDE_PLUGIN_ROOT`, `CLAUDE_PLUGIN_DATA`를 더한다. `HOME`은 세션의 것이라 `~/`에 둔 스크립트는 없다.
- **stdin**: JSON 하나. `session_id`, `cwd`, `hook_event_name`, `permission_mode`(`plan`이나 `default`)와 때마다의 것: `source`, `prompt`, `tool_name`, `tool_input`, `tool_use_id`, `tool_response`, `stop_hook_active`, `last_assistant_message`. `transcript_path`는 주지 않는다. pi의 기록은 모양이 달라 틀린 답을 읽게 된다.
- **도구의 이름**: `bash`는 `Bash`, `read`는 `Read`, `edit`는 `Edit`, `write`는 `Write`로 옮기고 `path`는 `file_path`로 준다. 나머지는 pi의 이름과 인수 그대로다. `matcher`는 옮긴 이름과 원래 이름 가운데 하나가 맞으면 된다.
- **결과**: 종료 코드 0이면 stdout의 JSON을 읽는다. `SessionStart`와 `UserPromptSubmit`은 JSON이 아닌 글도 더할 글이다. 2면 막기이고 까닭은 stderr다(`PostToolUse`에서는 더할 글, `Stop`에서는 이어서 할 일). 다른 코드는 실패다.
- 읽는 칸: `decision: "block"`과 `reason`, `hookSpecificOutput`의 `permissionDecision: "deny"`와 그 까닭(없으면 `systemMessage`), `additionalContext`, `systemMessage`(알림으로). `allow`, `updatedInput`, `updatedToolOutput`은 버리고 패널에 "이 훅이 준 `allow`를 쓰지 않았습니다"라고 센다. `PreToolUse`와 `UserPromptSubmit`의 `ask`와 `continue: false`는 막기로 본다. 사람에게 묻거나 멈추려던 것을 그냥 지나가게 하지 않는다.
- 모델에게 갈 때는 늘 `[Hook superpowers] …`로 시작한다.
- **`SessionStart`의 글은 시스템 프롬프트에 있다.** 세션 동안 한 글자도 바뀌지 않으므로 프롬프트 캐시가 그대로 맞고, 대화를 압축해도 남는다. 훅마다 이름을 적고 10,000자까지다. 훅의 출력에는 저장소의 글이 섞일 수 있는데, 저장소의 `AGENTS.md`도 이미 그 자리에 있다.
- **`UserPromptSubmit`의 글은 사용자의 말과 섞이지 않는다.** pi의 기록에서 메시지의 `content`에 따로 된 조각으로 들어가고, 그 조각에는 `"hook": "<이름>"`이라는 칸이 있다. 글을 뒤져 나누지 않는다. `crates/pi`는 그 칸이 있는 조각을 사용자의 말로 읽지 않으므로 대화, 제목, 되돌리기, 입력칸에는 사용자가 쓴 것만 온다. 훅의 글은 훅의 알림으로 따로 보인다. 확장은 `input`에서 그 세션만 아는 표식을 붙여 두었다가 `message_end`에서 조각으로 바꾼다.

**시간, 양, 되풀이**

| 무엇 | 값 | 까닭 |
|---|---|---|
| 한 번의 시간 | 60초. `timeout`으로 1~600초 | 다른 도구는 5초에서 600초까지다. 600초를 기본으로 두면 멈춘 훅이 10분을 먹는다 |
| 명령이나 인수 하나 | 4,096바이트. 인수를 모두 이은 한 줄은 4,096자. 넘으면 그 훅을 쓰지 않는다 | 화면은 더 긴 줄을 나눠 그리므로 도는 그대로 보일 수 없다. 긴 것은 스크립트로 둔다 |
| stdout | 1 MiB. 넘으면 실패 | |
| 모델에게 갈 글 | 훅 하나에 10,000자. 넘으면 자르고 그렇게 적는다 | Claude Code와 같다 |
| 훅의 수 | 세션에 64개 | |
| `Stop`이 이어 시키기 | 사용자의 메시지 하나에 5번. 넘으면 끝내고 알린다 | Claude Code와 Copilot은 8번, Cursor는 5번이다 |
| 시간 초과가 세 번 이어지면 | 그 세션에서는 그 훅을 쉬게 하고 알린다. `onFailure: "block"`인 것은 쉬지 않고 계속 막는다 | 도구를 부를 때마다 60초를 기다리지 않는다 |

- 한 때의 훅은 적힌 순서로 하나씩 돈다. 막는 것이 나오면 나머지는 돌지 않는다. 훅이 부른 것은 훅을 부르지 않는다. 훅은 pi의 도구가 아니라 보통 프로그램이기 때문이다.
- **중단.** pi는 `tool_call`과 `tool_result`에서만 `ctx.signal`을 준다. 그래서 도는 훅이 있는 세션에서는 세션 프로세스가 pi에 보내는 중단 앞에 한 줄(`stop`)을 더한다. 다른 처리기가 기다리는 중에도 확장의 `input`에 닿는다. 기다리는 메시지를 되돌릴 때는 도는 도구의 훅은 두고 메시지만 놓는 줄(`back`)을 보낸다. 두 줄에는 세션마다 다른 값이 들어 있어서 사용자가 같은 말을 쳐도 보통 메시지로 간다. 훅이 없으면 보내지 않는다. 확장은 곧바로 훅을 놓고, 나머지 훅을 시작하지 않고, `Stop`에서 이어 가지 않는다. 남은 프로세스는 세션 프로세스의 정리가 끝낸다(CP-08). 감시자만으로는 TERM을 듣지 않는 훅이 15초쯤 산다. TERM, HUP, INT를 모두 듣지 않는 훅과 그 자식으로 다섯 때를 모두 해 봤다(macOS, 진짜 세션): pi는 1~11 ms 안에 쉬었고, 프로세스는 늦어도 37 ms 뒤에 없었고, 세션은 이어졌다. 수행보다 먼저 시작한 `SessionStart`의 훅도 같다.
- **보내지 않은 말은 입력칸으로 돌아온다.** 훅이 막은 메시지와 훅이 도는 중에 멈춘 메시지에 pi는 `handled`라고 답한다. 그러면 밖에 있던 사본을 입력칸에 돌려놓고 "보내지 않은 메시지를 입력란에 돌려놓았습니다"라고 한다. 까닭은 훅의 알림에 있다.
- 이 한계들은 안에서 지켜지므로 정직한 훅만 묶는다. 밖의 한계는 사용자의 중단과 비용 한도다.
- 확장의 처리기는 스스로 예외를 잡는다. pi는 `tool_call` 처리기가 던지면 도구를 막으므로, 우리 버그가 모든 도구를 막게 된다.

**승인과의 관계.** 훅은 도구보다 먼저 돌고, 승인은 그 도구나 안의 프로그램이 경계를 넘으려 할 때 밖에서 묻는다. 훅이 `allow`라고 해도 물을 것은 묻는다. 훅이 스스로 push하거나 새 도메인에 가면 그때도 묻고, 카드는 지금처럼 "샌드박스 안의 어떤 프로그램이든 보냈을 수 있습니다"라고 한다. 훅이 물었다고 적지 않는다. 안에서 온 이름이기 때문이다.

### 플러그인을 읽는 법

- **자리**: `.claude-plugin/plugin.json`, `skills/`, `commands/`, `hooks/hooks.json`, `.mcp.json`. `plugin.json`이 `skills`, `commands`, `hooks`, `mcpServers`에 `./`로 시작하는 경로나 그 목록을 적었으면 [그 뜻대로](https://code.claude.com/docs/en/plugins/manifest-reference) 따라간다. `..`이나 절대 경로는 거부한다. `.claude-plugin/`이 없고 Agent Plugins의 `plugin.json`이 있으면 이름과 `skills/`를 읽는다.
- **읽기**: 워크스페이스 안의 폴더는 파일 패널의 갇힌 reader로, 다른 곳은 내 스킬을 읽는 코드로 읽는다. 링크는 따르지 않고, `.git`과 `node_modules`는 뺀다(`node_modules`는 뺐다고 적는다). **읽은 것은 세션 프로세스의 메모리에만 있고, 화면이 보이는 것도 켤 때 디스크에 쓰는 것도 그것이다.** 켜지 않은 것은 디스크에 남지 않고, 읽는 사이에 폴더가 바뀌어도 상관없다. `확인하고 켜기`는 화면이 보인 온 곳과 해시를 함께 보내고, 들고 있는 것과 다르면 거부한다. 사본의 폴더 이름이 해시라서 갱신이 쓰이던 사본 위에 쓰이지 않는다. 사본을 다 쓴 뒤에 기록을 바꾸고, 앞의 사본은 그다음에 지운다.
- **한계**: 플러그인 하나에 16 MiB와 파일 1,024개, 켠 것을 모두 더해 32 MiB. 스킬과 명령은 스킬의 한계(32개, 64개)를 함께 쓴다. 넘으면 일부가 아니라 그 플러그인을 쓰지 않는다.
- **이름**: 소문자와 숫자를 `-`, `_`, `.` 하나로 이어 64자까지. 폴더의 이름이 되고, 비슷해 보이는 두 이름이 없다. 다른 곳에서 온 같은 이름의 플러그인이 있으면 거부하고 먼저 지우라고 한다. 같은 곳이면 갱신이다. 스킬, 명령, MCP 서버의 이름이 내 것이나 앞의 플러그인 것과 겹치면 앞의 것이 이기고, 빠진 것을 적는다.
- **세션을 시작할 때** 사본의 해시를 다시 세어 기록과 다르면 끄고 "확인한 뒤에 바뀌어 꺼졌습니다"라고 한다. 스킬의 말과 같다.
- **MCP** (소유자가 2026-12-27에 승인했다): 사용자가 내용을 읽고 켠 플러그인의, `command`가 있는 로컬 서버만 [2절](#2-로컬-mcp-서버)의 길로 띄운다. `${CLAUDE_PLUGIN_ROOT}`, `${CLAUDE_PLUGIN_DATA}`, `${CLAUDE_PROJECT_DIR}`만 바꿔 넣는다. `env`가 있으면 쓰지 않는다. 원격 서버는 주소를 보이고 "`mcp.toml`에 직접 적으세요"라고 한다. token과 `allow`는 사용자가 정할 것이기 때문이다. `mcp.toml`의 이름과 겹치면 `mcp.toml`이 이긴다.
- 스킬과 명령의 글에 있는 위의 세 변수도 복사할 때 경로로 바꾼다. 공식 저장소의 글 229개 가운데 43개가 `CLAUDE_PLUGIN_ROOT`를 쓴다.

### Claude Code의 것을 그대로 쓸 수 있나

| 무엇 | 되나 |
|---|---|
| `type: "command"`인 다섯 때의 훅, `matcher`, `timeout`, `args`, `onFailure` | 된다 |
| 스킬, 명령, 로컬 MCP 서버 | 된다 |
| `type`이 `http`, `prompt`, `agent`, `mcp_tool` | 쓰지 않는다 |
| `async`, `asyncRewake`, `if`, `once`, 그 밖의 모르는 칸 | 그 훅을 쓰지 않는다. `if`를 모른 척하면 막지 않을 것까지 막는다. 뜻이 바뀌지 않는 `statusMessage`, `shell: "bash"`, `async: false`, `powershell`은 넘긴다 |
| 다른 때(`PermissionRequest`, `SubagentStart`, `SessionEnd` 등) | 쓰지 않는다 |
| agent, LSP, monitor, output style, mod, `${user_config.*}` | 쓰지 않는다 |

쓰지 않는 것은 모두 설치 화면에 이름과 까닭이 나온다. 말없이 빠지는 것은 없다.

공식 저장소의 훅이 든 여덟과 널리 쓰는 둘을 **종이로만** 맞춰 봤다. 돌려 보지는 않았다.

| 플러그인 | 결과 |
|---|---|
| `explanatory-output-style`, `learning-output-style`, [superpowers](https://github.com/obra/superpowers) | 그대로 된다(`SessionStart`가 글을 더한다) |
| `hookify` | 네 훅 모두. 안에서 `python3`가 열려 있어야 한다 |
| [ponytail](https://github.com/DietrichGebert/ponytail) | `SessionStart`와 `UserPromptSubmit`. `SubagentStart`와 mod는 빠진다. 안에 `node`가 있어야 한다 |
| `claude-security` | `PreToolUse` 하나와 스킬. 나머지 훅은 `if`나 다른 때다 |
| `ralph-loop` | 되지 않는다. `transcript_path`를 읽는다 |
| `code-modernization`, `security-guidance` | 훅은 거의 빠진다(`asyncRewake`). 앞의 것은 명령이 남는다 |
| `theme-examples` | 비었다. mod만 있다 |

### 위협

| 위협 | 막는 것 |
|---|---|
| 저장소가 훅을 넣어 두고 폴더를 열게 한다 | 저장소의 훅은 읽지 않는다. pi에는 `--no-extensions`와 `--no-approve`를 준다 |
| 에이전트가 훅이나 플러그인을 고쳐 다음 세션에 남는다 | 폴더와 사본은 안에서 쓰지 못한다. 안에서 쓸 수 있는 곳을 가리키면 거부한다. 데이터 폴더는 세션과 함께 사라진다 |
| 설치한 뒤에 온 곳이 바뀐다 | 사본만 돈다. 갱신은 달라진 것을 보고 켠다 |
| 화면을 읽는 사이에 폴더가 바뀌거나 링크가 된다 | 화면에 보인 바로 그 바이트를 쓴다. 링크를 따르지 않는다. 워크스페이스는 갇힌 reader가 읽는다. 켜는 말에 해시가 든다 |
| 훅이 승인을 대신 답한다 | 답은 UI에서만 온다. `allow`를 버린다. 안에서 승인으로 가는 길이 없다 |
| 훅의 말이 승인이나 PieCrust의 말처럼 보인다 | 도구의 출력과 확장의 알림으로만 그린다. 글은 `Text`의 규칙으로 닦인다. 이름과 명령은 보이는 그대로가 아니면 거부한다 |
| 훅이 경고를 지운다 | 밖의 경고는 안에서 온 어떤 말로도 사라지지 않는다. 훅은 표시 자리에 쓰지 못하고, 확장이 쓰는 자리는 `안의 보고`로 그린다 |
| 훅이 모델을 조종한다 | 막지 못한다. 저장소의 글과 같다. 경계는 샌드박스와 승인이다 |
| 훅이 읽은 비밀을 보낸다 | 안의 코드와 같다. 허용된 도메인으로는 보낼 수 있다. 설치 화면이 그렇게 말한다 |
| 악의적인 코드가 막는 훅을 피한다 | **막지 못한다.** 확장을 거치지 않고 하면 된다. 탐색자의 도구 호출에도 훅은 돌지 않는다. 그래서 안전장치라고 부르지 않는다 |
| `Stop`이 끝없이 일을 시켜 돈을 쓴다 | 5번, 그리고 밖의 비용 한도 |
| 중단했는데 훅이 계속 돈다 | 중단 앞의 한 줄과 세션의 정리(CP-08) |

### Critical path

CP-29 **(계획)**: 훅과 플러그인은 pi와 같은 샌드박스 안에서만 돌고, 사용자가 자기 폴더에 두었거나 이름, 온 곳, 명령을 보고 켠 바로 그 내용만 돈다. 훅은 승인에 답하지 못하고, 정책을 넓히지 못하고, 밖의 경고를 지우지 못한다. 훅의 말은 PieCrust의 말로 그려지지 않는다.

| 테스트 | crate |
|---|---|
| `cp29_hook_of_the_repository_runs` (진짜 pi: 다른 도구 넷의 설정 파일) | session (macos, linux) |
| `cp29_hook_runs_outside_the_sandbox` (쓰기, 읽기, 네트워크) | session (macos, linux) |
| `cp29_hook_answers_an_approval` (`allow`를 준 뒤의 push, 새 host, 호스트 명령, MCP) | session (macos, linux) |
| `cp29_hook_changes_what_a_tool_gets_or_gave` | extension |
| `cp29_unused_part_of_a_hook_is_not_named` (모르는 칸, `if`, 다른 때, 다른 `type`) | policy |
| `cp29_shown_command_is_not_the_one_that_runs` (property) | policy |
| `cp29_changed_plugin_is_loaded_without_a_yes` (사본, 기록) | session (macos, linux) |
| `cp29_yes_to_one_content_turns_on_another` (온 곳이 바뀐다) | session (macos, linux) |
| `cp29_plugin_reads_through_a_link_or_out_of_its_folder` | session (macos, linux) |
| `cp29_plugin_is_run_while_it_is_installed` | session (macos, linux) |
| `cp29_agent_changes_a_plugin` | session (macos, linux) |
| `cp29_plugin_takes_the_place_of_what_the_user_has` | session (macos, linux) |
| `cp18_server_of_a_plugin_runs_outside_the_sandbox` | session (macos, linux) |
| `cp29_agent_writes_a_hook_for_later` | session (macos, linux) |
| `cp29_turned_off_hook_runs_again` | extension, session |
| `cp29_broken_hook_stops_all_tools` (없는 명령, 틀린 JSON, 긴 출력, 시간 초과, 우리 예외) | extension |
| `cp29_failed_hook_that_should_block_lets_through` | extension |
| `cp29_stop_hook_never_ends` | extension |
| `cp29_tui_words_of_a_hook_look_like_piecrust`, `cp29_gui_…` | tui, gui |
| `cp29_tui_plugin_is_turned_on_before_it_was_shown_whole`, `cp29_gui_…` | tui, gui |
| `cp08_hook_outlives_a_stopped_run` | session (macos, linux) |
| `cp19_hook_goes_on_working_in_plan_mode` (`Stop`) | extension |

**Quint는 쓰지 않는다.** 훅은 승인의 상태를 바꾸지 않고 읽지도 않는다. 상태는 켜짐과 꺼짐 둘뿐이고 해시를 비교하는 단위 시험이 더 싸다. 파서는 순수 함수라 놓친 mutant 0을 요구한다.

### 확인하지 않은 것

진짜 pi 1.10.0에 시험용 확장과 가짜 모델을 붙여 본 것(2026-12-26). 샌드박스 밖의 macOS에서 했다.

- 감시자는 stdin을 명령에 넘긴다(200 kB까지 봤다). Linux에서는 보지 않았다.
- `ctx.signal`은 `input`, `before_agent_start`, `agent_before_settle`에서 `undefined`다. `input`에서 기다리는 동안 중단하면 pi는 곧바로 멈췄다고 답하고, 처리기가 끝나면 그 메시지로 모델을 부른다. 위의 한 줄을 보내면 세 곳 모두 수 ms 안에 놓았다.
- `Stop`이 이어 시키면 `agent_end`와 `agent_start`가 더 오고 `agent_settled`는 맨 끝에 한 번 온다. 그래서 되돌리기의 한 턴은 사용자의 메시지부터 `Turn::Idle`까지고, 이어 한 일도 그 안에 든다.
- 도는 중에 `sendMessage`로 더한 글은 따로 한 턴이 되어 모델을 한 번 더 부른다. 메시지의 조각으로 넣으면 그러지 않고, 조각의 `hook` 칸은 디스크의 기록에도 남는다.
- 시스템 프롬프트의 구역은 `/compact` 뒤에도, 수행 도중에 저절로 한 압축 뒤에도 글자 수까지 같았다.
- 첫 메시지가 `before_agent_start`에서 기다리면 pi는 둘째 메시지에 먼저 답한다. 훅과 상관없는 버그라 먼저 고쳤다([#127](https://github.com/HyeokjaeChoi/PieCrust/issues/127)).

아직 보지 않은 것:

1. Linux에서 `python3`, `node`, `jq`가 안에서 열리나. macOS의 진짜 세션에서는 훅이 셋을 모두 돌렸다(시스템의 `python3`와 `jq`, 사용자의 `node`).
2. 위 표의 플러그인들이 정말 도나. Codex, Gemini CLI, Copilot, OpenCode, pi의 자리와 실패의 규칙은 문서에서 읽은 것이고 돌려 보지 않았다. Cursor의 문서는 지금 `docs.grok.com`으로 넘어간다.

### 뺀 것

밖에서 도는 훅, 저장소의 훅 켜기, 마켓플레이스, git 주소로 설치(사용자가 `git clone`하고 그 폴더를 고른다. 자주 쓰이면 commit 해시에 묶어 더한다), 자동 갱신, 의존성 설치, 플러그인의 설정과 비밀, 폴더마다 다른 켜기, 훅을 화면에서 쓰고 고치기, 훅 하나씩 끄기(`내 훅`은 파일에서 지우고 플러그인은 통째로 끈다), 나란히 돌리기, 탐색자 안의 훅.

### 파일과 순서

| PR | 파일 | 크기 | 먼저 있어야 하는 것 |
|---|---|---|---|
| 1. 내 훅 | 새로: `crates/policy/src/hooks.rs`, `crates/boundary/src/hooks.rs`, `crates/protocol/src/plugins.rs`, `packages/pi-extension/src/features/hooks/index.ts`. 한두 줄: `ask.rs`, `start.rs`, `EXTENSION_FILES`, `src/index.ts`(맨 끝), `GLOSSARY.md`의 `훅`과 `플러그인` | M | 위의 실험(했다) |
| 2. TUI | 새로: `apps/tui/src/pages/plugins/`. 한두 줄: `menu.rs`, `asks.rs`, `pages/mod.rs` | S | 1의 `protocol` |
| 3. GUI | 새로: `apps/gui/src/pages/plugins/`. 한두 줄: `지침과 기억`의 탭 | S | 1의 `protocol` |
| 4. 플러그인 | 새로: `crates/policy/src/plugin.rs`, `crates/boundary/src/plugins.rs`. 고침: `skills.rs`(사본을 만드는 부분을 함께 쓴다), `mcp.rs`(서버의 목록을 더한다) | M | 1 |
| 5. 설치 화면 | 2와 3의 폴더에 두 UI를 | M | 4, 2, 3 |
| 6. Agent Plugins의 `hooks.json`과 `mcp.json` | `policy::hooks`, `policy::plugin` | S~M | 4, 쓰려는 플러그인이 있을 때 |

2와 3은 나란히, 4는 2, 3과 나란히 할 수 있다. 1의 첫 commit이 `protocol`의 타입이어야 한다. 훅은 PR 3까지 들어온 뒤에 켠다. 보이지 않는 훅이 먼저 나가지 않는다. 3에서 멈춰도 쓸모가 있다. CP-29와 마스터플랜 9.2의 글은 소유자가 병합한다.
