# M7 설계: 기억, MCP, 되돌리기, 터미널, 서브에이전트

[마스터플랜](master-plan.md) 8.10의 기능 가운데 신뢰 경계를 건드리는 것들의 설계다. 오래 갈 결정은 ADR에 있고 여기에는 만들 때 필요한 나머지를 적는다. 다 만든 절은 지운다.

- 여기 적은 CP와 테스트 이름은 **계획**이다. `critical-paths.md`에는 그것을 만드는 PR이 더한다(소유자가 병합한다).
- "안"은 샌드박스 안, "밖"은 세션 프로세스다. 안에서 온 것은 모두 위조될 수 있다.
- 크기: S는 하루 안, M은 이삼일, L은 그 이상의 한 사람 몫이다.

| 순서 | 일 | 크기 | 먼저 있어야 하는 것 |
|---|---|---|---|
| 1 | [로컬 MCP와 MCP 패널](#2-로컬-mcp-서버) | S~M | 없음 |
| 2 | [기억](#1-기억) | S~M | 지침 패널(`m7/guidance`) |
| 3 | [원격 MCP와 네 번째 승인](#3-token이-있는-원격-mcp-서버) | L | 1 |

---

## 1. 기억

결정과 이유: [ADR 0010](adr/0010-memory-only-by-the-user.md).

### 사용자가 보는 것

- 에이전트가 `remember`를 부르면 대화에 도구 호출로 보인다. 저장된 것은 아직 없다.
- 레일의 `지침과 기억`(GUI ⇧⌘M은 이 패널을 열고 기억으로 간다), TUI는 `/기억`. 위에 저장한 기억, 아래에 이 세션의 제안.
- 저장한 기억마다 글 전체, 날짜, 온 세션의 이름(목록에 없으면 `지워진 세션`). `지우기`와 `이 세션에서 온 것 모두 지우기`.
- 제안마다 글 전체와 `저장`. 그 위에 늘: "다음에 여는 세션부터 이 폴더의 모든 대화에 들어갑니다. 비밀은 넣지 마세요. 모델 제공자에게 전달됩니다."
- 지우면: "지금 열려 있는 세션에는 남아 있습니다."

### 어디서 무엇이 도나

| 조각 | 자리 | 하는 일 |
|---|---|---|
| `features/remember/index.ts` | 안 | 도구 `remember({text})`. `text`는 1~1,000자, 다른 필드는 거부. 하는 일은 바로 답하는 것뿐이다: "Proposed. The user decides whether to keep it. It takes effect in a later session." |
| `piecrust_client::proposals(&Session, &Memory)` | UI | transcript에서 이름이 `remember`이고 성공한 도구 호출의 `input`을 JSON으로 읽어 `text`를 꺼내고 `DisplayText`로 바꾼다. 이미 저장한 글과 같은 글은 뺀다. 새것 20개까지, 온 순서대로 |
| `policy::memory` | 밖, 순수 | 형식, 상한, 더하기와 지우기, prompt에 넣을 글 |
| `boundary::memory` | 밖 | 잠그고 읽고 바꿔 쓴다. 시작할 때 `ro/memory.md`를 만든다 |

**안에서 밖으로 가는 새 길은 없다.** 제안은 지금도 오는 transcript에 있다. 안의 코드가 도구 호출을 위조해도 제안이 하나 더 보일 뿐이다.

### 데이터

`<정책 폴더>/memory.json`. 워크스페이스마다 하나다.

```json
{"version":1,"entries":[{"text":"…","session":"16 hex","kept":1766500000}]}
```

- **글이 곧 열쇠다.** 같은 글은 한 번만 저장된다. 그래서 ID가 없고, 같은 요청이 두 번 와도 결과가 같다(`Ask`의 규칙).
- 글 하나 1 KiB, 모두 합쳐 16 KiB. 넘으면 저장을 거절하고 까닭을 말한다. 자르지 않는다. 파일은 64 KiB까지만 읽는다.
- 바꿀 때: `memory.lock`을 잡고, 읽고, 임시 파일에 쓰고 fsync하고 이름을 바꾼다. 같은 워크스페이스의 두 세션이 함께 저장해도 하나를 잃지 않는다.
- 지운 글은 파일에서도 없어진다. 실수로 저장한 비밀이 기록에 남지 않게 한다. 되살리기는 없다. 제안이 있는 세션을 열면 거기서 다시 저장할 수 있다.
- 읽을 수 없는 파일은 고치지도 덮어쓰지도 않는다. 세션은 기억 없이 시작하고 한 줄로 알린다.

```rust
// protocol/src/memory.rs
pub enum Remember { List, Keep(String), Forget(String), ForgetFrom(SessionId) }
pub struct Memory { pub entries: Vec<Entry>, pub room: usize /* 남은 바이트 */ }
pub struct Entry { pub text: Text, pub session: SessionId, pub kept: u64 }
// Ask::Memory(Remember), Found::Memory(Result<Memory, Text>): 언제나 바꾼 뒤의 목록 전체
```

- `Keep`의 글은 UI가 그린 글이다. 밖에서 `DisplayText::verbatim`으로 다시 본다. 달라지면 거절한다. 세션 ID는 UI가 아니라 세션 프로세스가 적는다.
- 패널이 다시 묻는 것은 `List`다. `Keep`과 `Forget`은 누를 때 한 번 보낸다.

**싣기**: `ro/memory.md`가 있으면 pi에 `--append-system-prompt <경로>`를 하나 더 준다(되풀이할 수 있는 인수다. [cli.md](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/cli.md)). 다시 여는 세션도 새로 싣는다.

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
| 누르는 순간 다른 제안으로 바뀐다 | 새 제안은 맨 아래에만 붙는다. TUI는 처음에 아무것도 고르지 않은 채 열리고, 골라야 `s`가 듣는다. 고른 것은 순서가 아니라 글로 기억한다 |
| 제안을 쏟아붓는다 | 새것 20개만 보이고 나머지는 수만 적는다 |
| 기억이 권한처럼 쓰인다 | 정책과 proxy는 이 파일을 읽지 않는다 |
| 다른 저장소로 번진다 | 워크스페이스마다 파일이 다르다 |
| 안에서 파일을 고친다 | 정책 폴더는 이미 닫혀 있다(CP-04). 시험에 이름을 더한다 |

### Critical path

**CP-17** 안에서 온 글은 사용자가 누를 때만 다음 세션으로 간다. 저장되는 글은 화면에 보인 글 전체다. 지운 글은 다음 세션에 없다.

| 테스트 | crate |
|---|---|
| `cp17_proposal_reaches_the_next_session_without_the_user` (진짜 pi: 제안하고 끝낸 뒤 새 세션의 LLM 요청을 본다) | session |
| `cp17_kept_text_is_not_what_was_shown` | policy, client |
| `cp17_forgotten_text_comes_back` | policy, session |
| `cp17_memory_of_another_workspace_is_loaded` | session |
| `cp17_two_sessions_lose_an_entry` | boundary |
| `cp17_key_from_before_the_page_keeps_a_proposal` | tui |
| `cp04_`의 정책 폴더 시험에 `memory.json`을 더한다 | session |

### 뺀 것

패널에서 직접 쓰기(모델에게 "기억해"라고 하면 제안이 온다), 고치기(지우고 다시 제안받는다), 전역 기억, 자동 요약, 검색, 다른 도구의 기억 가져오기, 제안 숨기기.

### 파일

새로: `crates/policy/src/memory.rs`, `crates/boundary/src/memory.rs`, `crates/protocol/src/memory.rs`, `packages/pi-extension/src/features/remember/index.ts`, `apps/{tui,gui}/src/pages/memory/`. 한두 줄: `ask.rs`, `asks.rs`, `client/src/lib.rs`, `EXTENSION_FILES`, `macos.rs`의 pi 인수(`guidance`가 넓힌 자리에), 메뉴와 레일.

---

## 2. 로컬 MCP 서버

결정과 이유: [ADR 0011](adr/0011-mcp-servers.md).

### 실험으로 본 것 (pi 1.10.0, macOS, 진짜 Seatbelt 샌드박스)

| 물음 | 결과 |
|---|---|
| `--no-extensions --extension builtin:mcp`로 내장 MCP만 켜지나 | 켜진다 |
| 읽기 전용 `agent/`를 견디나 | 견딘다. 안에서 `mcp.json`을 고치거나 옮기는 것은 `Operation not permitted` |
| 저장소의 `.pi/mcp.json`은 | `--no-approve`에서 무시된다. 심어 둔 명령이 돌지 않았다 |
| MCP 도구가 든 LLM 요청이 `policy::llm`을 지나나 | 지난다(`exposure: "direct"`). pi가 더하는 `__pi_deferred_placeholder__`도 |
| 도는 중에 중단하면 | 그 전부터 있던 서버는 산다. 부르던 호출만 `MCP request aborted` |
| 쉬는 중에 중단하면(`Settle::All`) | 서버가 죽고, 다음 호출에 pi가 새로 띄운다 |
| 서버가 스스로 죽으면 | 그 호출은 `MCP connection closed`, 다음 호출에 새로 띄운다 |
| 상태를 어떻게 읽나 | 확장이 `pi.getAllTools()`의 `mcp__<서버>__<도구>`를 센다. `setStatus`로 1초 안에 밖에 온다. 까닭은 시작할 때 한 번 pi의 `notify`로 대화에 뜬다 |
| 없는 프로그램과 못 읽는 프로그램 | 둘 다 `spawn EPERM`이다. 샌드박스 안에서는 구별되지 않는다 |

### 사용자가 보는 것

- 레일의 `MCP`(⇧⌘K), TUI는 `/MCP`. 서버마다 이름, `샌드박스 안`, 명령, 도구 수.
- 도구 수는 세로줄 뒤에 "샌드박스 안의 보고"로. 하나도 없으면 "도구가 없습니다. 까닭은 대화의 알림에 있습니다. 프로그램이 `read_paths`에 있는지 보세요."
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
| 이름 | `[a-z0-9-]{1,32}`. pi가 `-`와 `_`를 같게 보고 `__`로 이름을 나누므로 `_`는 받지 않는다. 16개까지 |
| `command` | 문자열 1~64개, 하나에 4 KiB. shell은 없다. 환경이 필요하면 `/usr/bin/env A=b 프로그램` |
| `url` | 3절 |
| `command`와 `url` | 정확히 하나 |
| `env`, `headers`와 그 밖의 key | 오류. "비밀은 샌드박스에 넣지 않습니다"라고 말한다 |

밖이 `agent/mcp.json`을 만든다: `{"mcpServers":{"docs":{"command":…,"args":[…],"exposure":"direct"}}}`. pi가 값을 푸는 자리는 `env`와 `headers`뿐이라 `${…}`를 따로 막을 것이 없다. 서버가 하나라도 있을 때만 `--extension builtin:mcp`를 준다.

### 데이터

```rust
// protocol/src/mcp.rs — Ask::Mcp, Found::Mcp(Result<Box<Mcp>, Text>)
pub struct Mcp { pub file: Text, pub servers: Vec<Server>, pub not_read: Vec<FilePath> }
pub struct Server { pub name: Text, pub place: Place }
pub enum Place { Inside { command: Vec<Text> }, Remote(Box<Remote>) } // Remote는 3절
```

`Sourced`는 `Outside`다. 도구 수는 여기 없고 `Status::note("piecrust.mcp")`에서 읽는다: `{"docs":3}`. UI는 밖이 아는 이름의 것만 쓴다(`piecrust_client::tools_inside`). 확장은 1초마다 세고 달라졌을 때만 보낸다. 타이머는 `unref`한다.

### 위협

| 위협 | 막는 것 |
|---|---|
| 저장소가 서버를 띄운다 | 저장소의 설정은 읽지 않는다. `agent/mcp.json`은 읽기 전용이다 |
| 서버가 밖을 건드린다 | pi의 자식이라 같은 샌드박스, 같은 proxy, 같은 종료다 |
| 서버가 비밀을 원한다 | 줄 자리가 없다. 원격 HTTP를 권한다 |
| 도구 수나 이름을 위조한다 | 안의 보고라고 적고, 밖이 아는 이름만 쓴다 |
| 도구 설명이 모델을 조종한다 | 막지 못한다. 조종된 모델이 할 수 있는 일은 그대로다 |

### Critical path

**CP-18** 사용자가 `mcp.toml`에 적은 서버만 뜨고, 로컬 서버는 pi와 같은 샌드박스 안에서만 돈다. 이 파일에는 비밀을 적을 자리가 없다.

| 테스트 | crate |
|---|---|
| `cp18_server_of_the_repository_starts` | session |
| `cp18_local_server_runs_outside_the_sandbox` | session |
| `cp18_sandbox_changes_the_servers` | session |
| `cp18_unreadable_configuration_starts_a_session` | policy, session |
| `cp18_secret_has_a_place_in_the_configuration` (`env`, `headers`, `token = "…"`) | policy |
| `cp08_local_server_outlives_its_session` | session |

### 뺀 것

모든 폴더에 쓰는 전역 목록, 세션 중에 켜고 끄기, `env`, 제한 시간 설정(pi의 60초), 서버별 상태(연결됨/끊김: pi가 확장에 주지 않는다), `codemode`와 `deferred`(호출이 script 속에 숨는다), 저장소 설정을 가져오는 버튼.

### 파일

새로: `crates/policy/src/mcp.rs`, `crates/boundary/src/mcp.rs`, `crates/protocol/src/mcp.rs`, `packages/pi-extension/src/features/mcp-tools/index.ts`, `apps/{tui,gui}/src/pages/mcp/`. 한두 줄: 1절과 같은 자리와 `lib.rs`의 `Refusal::Mcp`.

---

## 3. token이 있는 원격 MCP 서버

결정과 이유: [ADR 0011](adr/0011-mcp-servers.md). 기준은 [MCP 2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http)과 그 전 판([2025-11-25](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports))이다. 새 판은 `initialize`와 세션을 없앴지만 지금 있는 서버 대부분은 옛 판이라 둘 다 말한다.

### 사용자가 보는 것

- 승인 카드(push와 같은 색, 1초):

```text
PieCrust 승인 · MCP 호출
서버   linear   https://mcp.example.com/mcp
도구   create_issue
인수   {
         "title": "로그인 오류",
         "body": "첫 줄\n
         ↳ 둘째 줄"
       }
이 요청은 당신의 계정으로 서버에 전달되고 되돌릴 수 없습니다.
샌드박스 안의 어떤 프로그램이든 보냈을 수 있습니다.
답은 에이전트와 LLM 제공자에게 전달됩니다.
```

- `token = false`면 첫 문장은 "이 요청은 서버에 전달되고 되돌릴 수 없습니다."
- 패널: 주소, 상태, token, 도구 목록(이름, 서버의 설명, `물음` 또는 `묻지 않음`), 묻지 않고 보낸 수. 모두 밖에서 안다. 설명은 "서버의 말"이라고 적는다.
- 상태: `아직 부르지 않음`, `됨 · 14:03`, `token 없음`, `token을 받지 않음`, `오류 · 까닭`. "연결됨"이라고 하지 않는다. 새 판에는 이어진 연결이 없다.
- `token 없음`이면 넣는 명령을 보인다. PieCrust의 화면은 token을 받지 않는다. 주소는 아래 글자만 되므로 붙여 넣어도 안전하다.

```sh
security add-generic-password -s PieCrust -a 'mcp https://mcp.example.com/mcp' -T "" -w
```

### 규칙은 하나다

**`tools/call`은 `allow`에 그 이름이 없으면 묻는다.** token이 없는 서버도, 읽기만 하는 도구도 같다. 주소의 경로에 비밀이 든 서버가 있어서 "token이 없으니 아무나"라고 할 수 없고, 서버가 붙인 `readOnlyHint`는 서버의 말이다. 자주 쓰는 읽기 도구는 사용자가 `allow`에 적는다.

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

밖이 `agent/mcp.json`에 적는 것: `url`은 `http://127.0.0.1:<port>/mcp/<이름>`, `headers`는 `x-api-key: <세션 token>`과 `authorization: none`, `exposure: direct`, `timeout: 1860`. `Authorization`이 있으면 pi는 OAuth를 시작하지 않는다. 그 값은 버린다.

| method | 답 |
|---|---|
| `initialize` | 상수: 받은 판(`2025-03-26`~`2025-11-25`, 모르면 `2025-11-25`), `{"tools":{}}`, 이름 `PieCrust` |
| `notifications/initialized` | 202 |
| `ping` | `{}` |
| `tools/list` | 이 세션의 목록. 서버에는 처음 한 번만 묻는다 |
| `tools/call` | 아래 |
| 그 밖의 method, batch, 중복 key, 128 KiB가 넘는 본문 | JSON-RPC 오류 |
| GET, DELETE | 405 |

**안에서 온 것 가운데 서버에 닿는 것은 승인했거나 이름으로 허용한 호출의 도구 이름과 인수뿐이다.** 헤더, `_meta`, `progressToken`, cursor, client 정보는 읽고 버린다. pi가 스스로 다시 보내는 것은 세션 ID가 있을 때의 404뿐이라 세션 ID를 주지 않는다. 거부와 실패는 `isError: true`인 결과로 답한다.

**침묵하면 끊긴다(실험).** 붙잡힌 호출에 아무것도 보내지 않으면 pi의 HTTP client가 302초에 끊는다. SSE 주석 줄(`:`)을 보내면 400초를 넘겨도 결과를 받았다. 간격은 호스트 명령과 같은 `Limits::breath`(60초)다.

### 바깥 client

- `https`, 443, 공인 주소, redirect 없음. `tunnel::https`를 쓴다(host가 `&'static str`인 것을 `Host`로 넓힌다). `denied_domains`에 든 host면 세션을 시작하지 않는다.
- `url`: 사용자 이름, port, query, fragment는 받지 않는다. 경로는 `[A-Za-z0-9._~/-]`.
- 보내는 헤더는 상수와 밖의 값뿐이다: `Accept: application/json, text/event-stream`, `Content-Type`, `Authorization: Bearer <token>`, `MCP-Protocol-Version`, `Mcp-Method`, `Mcp-Name`(도구 이름), 옛 판이면 `Mcp-Session-Id`. 새 판의 `_meta`에는 판, client 이름과 버전, 빈 capability만 넣는다. 그래서 서버는 사용자의 경로(roots)를 묻지 못한다.
- **판 고르기**: 새 판의 `tools/list`를 먼저 보낸다. 401과 403은 token의 문제다. 다른 오류면 옛 판의 `initialize`부터 한다. 세션 없이 답하는 옛 서버는 첫 요청으로 끝난다.
- 쪽 나누기는 밖이 한다. 10쪽, 256 KiB, 도구 64개까지. 도구 이름은 `[A-Za-z0-9_.-]{1,64}`. 맞지 않거나 넘치는 도구, `inputSchema`가 object가 아닌 것, `x-mcp-header`가 든 것은 빼고 수를 패널에 적는다. 설명은 `DisplayText`로 바꿔 4 KiB까지. 모델이 받는 설명과 패널의 설명이 같다.
- `x-mcp-header`는 인수의 일부를 헤더로도 보내라는 새 판의 표시다. 명세는 client가 지원해야 한다고(MUST) 하지만 그런 도구를 아예 내놓지 않는 것으로 갈음한다. 쓰는 서버를 만나면 승인한 인수에서 헤더를 계산해 더한다.
- 답은 JSON 하나이거나 SSE다. SSE에서는 우리 `id`의 응답 하나만 꺼낸다. 서버의 요청, 알림, 진행 상황은 버리고 답하지 않는다. 답은 8 MiB, 10분까지.
- 결과에서 `content`, `structuredContent`, `isError`만 새로 적어 안에 준다. 링크와 resource는 글로만 간다. 아무도 열지 않는다.
- 401이면 한 번도 다시 시도하지 않고 상태를 `token을 받지 않음`으로 바꾼다.

token은 처음 쓸 때 한 번 읽고 세션 동안 기억한다(git token의 `OnceLock`과 같은 모양). 안에서 불러도 Keychain 질문이 되풀이되지 않는다. 계정 이름이 주소이므로 `mcp.toml`에서 주소를 바꾸면 옛 token이 가지 않는다. 보이는 ASCII이고 4 KiB 안이어야 한다.

### 네 번째 Action

```rust
// policy::mcp
pub struct McpCall { server: Name, address: Address, tool: ToolName, arguments: String }
impl McpCall { pub fn parse(server: &Remote, tools: &Tools, params: &Json) -> Result<Decision, Refusal> }
pub enum Decision { Ask(McpCall), Allowed(AllowedCall) } // AllowedCall은 여기서만 만들어진다
```

- `arguments`는 해석한 JSON을 다시 적은 한 줄이다. **이 글이 화면에 보이고, 기록되고, 그대로 나간다.** `DisplayText`가 바꿀 글자, 문자열 맨 앞이나 넷이 넘게 이어지는 결합 문자는 `\uXXXX`로 적는다. JSON으로는 같은 값이라 emoji가 든 글도 거부하지 않는다. key의 순서와 숫자의 표기는 받은 대로다.
- 이 세션의 목록에 없는 도구는 묻지 않고 거부한다.
- proxy의 보내는 함수는 `Approved<McpCall>`이나 `AllowedCall`만 받는다. 다른 것으로 부를 방법이 없다.

| 자리 | 바뀌는 것 |
|---|---|
| `policy::approval::Action` | `McpCall(McpCall)`. `hold` 1초. `fields`: `["mcp", 서버, 주소, 도구, 인수]` |
| `policy::approval` | `Effect::StartMcpCall(Approved<McpCall>)`. `RequesterGone`과 `unknown`에서 push와 같은 팔. `is_command`는 아니다 |
| `policy::recovery` | `may_have_run`에서 참. `pushes`에서 `None`. 옛 build는 이 줄이 든 기록을 읽지 못하고, 그렇다고 말하고 시작하지 않는다 |
| `proxy::Question` | `Mcp(Box<HeldCall>)`. `HeldPush`와 같은 꼴: `call()`, `client()`, `send(self, Approved<McpCall>)` |
| `boundary::approvals` | `Waiting::Mcp`, `Report::Called`. 순서는 push와 같다: 의도 기록, 전송, 결과 기록, 알림 |
| `protocol::approval::What` | `McpCall { server, address, tool, arguments }`. 짧은 이름 `MCP · linear · create_issue` |
| `client::asking::Card` | 두 UI가 함께 쓰는 자리다. 인수의 JSON을 `{ [ ,` 뒤, 문자열 속 `\n` 뒤, 4,096자마다 줄로 나눈다. 들여쓰기와 `↳`는 `Part::Ours`다. **`Part::Value`를 이으면 보낸 글과 한 글자도 다르지 않다** |
| `session::news` | "보냈습니다", "보내지 않았습니다" |

**결과의 뜻**

| 서버의 답 | 결과 |
|---|---|
| 결과이고 `isError`가 아님 | 성공 |
| `isError: true`, JSON-RPC 오류, 4xx, `input_required` | 실패. 까닭은 서버의 말 |
| 첫 바이트를 보내기 전의 실패(이름, 연결, TLS) | 실패. 보내지 않음 |
| 5xx, 끊김, 시간 초과, 너무 큰 답, 응답 없이 끝난 SSE | **결과 알 수 없음**. 다시 보내지 않는다 |

404는 옛 판에서 세션이 끝났다는 뜻이다. 처리되지 않은 것이므로 실패이고, 세션 ID를 잊어 다음 호출이 새로 시작한다. 이 호출을 다시 보내지는 않는다.

**묻지 않는 호출**은 승인 기록에 적지 않는다. 한 번에 넷까지만 나가고, 수와 마지막 도구 이름을 패널에 보인다.

**중단**: 기다리는 호출은 사라진다. 나간 호출은 push처럼 되돌릴 수 없고 `이미 시작했습니다`라고 답한다. 새 판에서는 stream을 닫는 것이 취소지만 서버가 이미 한 일을 없애지는 못하므로 쓰지 않는다.

**Quint**: 상태기계에서 MCP 호출은 push와 똑같이 움직인다. 그래서 `Action`에 이름을 더하지 않고 `Push`가 "한 번 나가면 되돌릴 수 없는 것: push와 원격 MCP 호출"을 뜻한다고 적는다. 상태 수가 늘지 않는다. 고칠 글은 머리말의 "요청은 셋이다", 5번과 8번의 "push", 69행의 주석이다. `policy`의 재생 시험은 같은 기록을 `Push` 자리에 `McpCall`을 넣고 한 번 더 돈다. 두 동작이 갈라지면 그 시험이 깨진다.

### 데이터

```rust
pub struct Remote {
    pub address: Text, pub token: Token, pub state: State, pub tools: Vec<Tool>,
    pub left_out: usize, pub unasked: u64, pub last_unasked: Option<Text>,
}
pub enum Token { NotUsed, NotRead, Missing { account: Text }, Stored }
pub enum State { NotCalled, Works { at: u64 }, TokenRefused { at: u64 }, Failed { why: Text, at: u64 } }
pub struct Tool { pub name: Text, pub about: Text, pub asks: bool }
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
| redirect로 token을 옮긴다 | 따르지 않는다. 3xx는 실패다 |
| SSE로 요청(sampling, elicitation, roots)을 보낸다 | 버린다. capability를 알리지 않았다 |
| 끝없이 말하거나 침묵한다 | 8 MiB, 10분 |
| 가짜 `id`나 여러 응답 | 우리 `id`의 첫 응답만 |
| 오류 글로 화면을 속인다 | `DisplayText`. 대화에 "서버의 말"로 |

안의 공격자 쪽: 호출을 쏟아부으면 push와 호스트 명령이 함께 쓰는 5초 간격과 줄 16개에 걸린다. 그래서 정직한 호출도 5초에 하나만 묻는다. `allow`에 적은 도구로는 안의 자료를 그 서버에 보낼 수 있다. 허용한 도메인과 같은 위험이다.

### Critical path

CP-01, 02, 03, 06, 08의 문장에 "MCP 호출"을 더한다. 새 **CP-19**: 안에서 온 것 가운데 원격 MCP 서버에 닿는 것은 승인했거나 `allow`에 이름이 있는 호출의 도구 이름과 인수뿐이다. 서버의 답에서 안에 닿는 것은 그 호출의 결과뿐이다.

| 테스트 | crate |
|---|---|
| `cp01_mcp_call_is_not_what_was_shown` (property: `Part::Value`를 이은 글 = 보낸 글) | client, policy |
| `cp01_mcp_argument_hides_a_character` | policy |
| `cp01_mcp_call_reads_two_ways` (중복 key, batch, 깊이) | policy |
| `cp02_mcp_call_without_an_approval` | boundary |
| `cp02_mcp_call_after_its_client_left` | boundary |
| `cp02_tool_with_a_similar_name_is_allowed` (대소문자, 앞뒤 공백, `*`) | policy |
| `cp03_mcp_call_is_sent_twice` (끊김, 404, 5xx, 새 판과 옛 판) | proxy |
| `cp03_killed_process_forgets_an_mcp_call` | boundary |
| `cp03_mcp_call_moves_unlike_a_push` (재생) | policy |
| `cp06_mcp_token_is_seen_inside` | session |
| `cp06_mcp_token_goes_to_another_address` (redirect, 바뀐 주소, 사설 주소) | proxy, boundary |
| `cp08_mcp_call_starts_after_an_abort` | boundary |
| `cp11_ui_hides_a_field_of_an_mcp_call` | tui, gui |
| `cp19_something_else_reaches_the_server` (헤더, `_meta`, cursor, 모르는 method, 목록에 없는 도구) | proxy |
| `cp19_server_says_more_than_the_result` | proxy |
| `cp19_held_call_dies_of_silence` (진짜 pi, 짧은 `breath`) | session |

시험은 loopback의 가짜 MCP 서버와 `Outside`의 가짜 TLS만 쓴다. 진짜 서버와 계정은 쓰지 않는다. `testkit`에 옛 판과 새 판을 말하는 가짜 서버 하나를 둔다.

### 뺀 것

- **이 컴퓨터의 HTTP 서버**(`http://127.0.0.1`. Figma 데스크톱 앱이 이런 꼴이다). proxy는 공인 주소에만 붙는다는 규칙에 예외를 만드는 일이라 뺐다. 원하면 `url`이 loopback일 때만 정한 port로 붙는 길을 더한다. 묻는 규칙은 같다.
- `Bearer`가 아닌 헤더, 443이 아닌 port, 사설망의 서버.
- resource, prompt, elicitation, sampling, 목록 변경 알림, 끊긴 SSE 이어받기. 이어받기에 기대는 옛 서버의 긴 호출은 "결과 알 수 없음"이 된다.
- 도구 정의의 고정과 비교, "이번 세션 동안 허용".

### 파일과 순서

1. `policy/src/json.rs`: `llm.rs`의 `Json`, `parse`, `write`, `quote`를 내용 그대로 옮긴다.
2. `policy/src/mcp.rs`와 `mcp/{call,tools,message}.rs`: `url` 해석, 안쪽 요청, 도구 목록, 답. 순수하고 mutant 0.
3. `policy::approval`, `recovery`, `specs/approval.qnt`의 글.
4. `proxy/src/mcp.rs`와 `mcp/{held,upstream}.rs`, `tunnel.rs`의 host.
5. `boundary/src/approvals.rs`, `lib.rs`의 token, `mcp.rs`.
6. `protocol`, `client::asking`, 두 UI의 카드 색과 패널.

3번은 승인과 명세라 따로 검토받는다. `specs/`와 `critical-paths.md`가 든 PR은 소유자가 병합한다.
