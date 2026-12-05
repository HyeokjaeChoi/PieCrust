# pi의 실행 경로 조사 (issue #4)

질문: pi에서 호스트에 영향을 주는 실행은 하나의 seam을 지나는가? 확장 하나로 모두 가로챌 수 있는가, 빠져나가는 경로는 무엇인가? opencode v2도 짧게 답한다.

## 조사 기준

소스는 읽기 전용으로 clone해서 읽었다. 설치나 빌드는 하지 않았다. 아래 경로의 SHA는 이 표를 따른다.

| 저장소 | 커밋 | 비고 |
|---|---|---|
| `earendil-works/pi` | `6dbe47746159f9f46519b48c62e49adcc3b3be89` (`main`, 2026-12-05) | `packages/coding-agent/package.json` 의 version = `1.8.0` |
| `anomalyco/opencode` | `5b2875caf8c39163786e06fdcbad434b052fed55` (`main`, 2026-12-05) | v2 코드는 `packages/core`, `packages/plugin` |

표기: `pi@6dbe477:packages/coding-agent/src/core/tools/bash.ts:133` 는 해당 커밋의 파일과 줄이다. 아래에서는 `pi@` 와 커밋을 생략하고 `coding-agent/...` 처럼 패키지 경로만 쓴다.

앞선 조사 노트의 "pi 1.8.0, permission model 없음"은 확인됐다. 버전은 위 `package.json` 이 증명한다. 권한 모델이 없다는 점은 `coding-agent/docs/security.md` 가 직접 말한다: "does not ask for approval before every tool call", "lack of a built-in sandbox" 는 보안 경계 밖이다. `SECURITY.md` 도 사용자가 컨테이너나 VM으로 직접 가두라고 한다.

## 결론

pi에는 모든 호스트 실행이 지나는 단일 seam이 없다. 대신 층이 나뉜다.

1. 모델이 부르는 도구 호출은 하나의 훅(`tool_call`)을 지난다. 이 훅은 `agent-core` 의 `beforeToolCall` 에 걸려 있어 내장 도구, 확장 도구, MCP 도구, codemode 안쪽의 중첩 호출을 모두 막거나 인자를 바꿀 수 있다.
2. 그 훅 뒤에서 일어나는 실제 실행은 도구마다 따로 구현돼 있다. 바꿔 끼우는 방법도 도구마다 다르다. 확장 하나가 `registerTool` 로 내장 8개를 모두 덮어쓰고 `user_bash` 도 가로채면 모델과 사용자가 시작하는 bash, 파일, 검색 실행은 샌드박스로 보낼 수 있다.
3. 확장 코드 자신, pi 본체의 보조 spawn, MCP stdio 서버, 설정 값의 `!command` 는 이 경로 밖이다. 사용자 코드가 하나라도 호스트에 남는 한 "샌드박스 안에서만 실행"은 보장되지 않는다.

그래서 PieCrust의 목표("에이전트가 실행하는 모든 명령을 샌드박스에서")에는 확장 하나로는 부족하다. 현실적인 방식은 둘이다.

- A. pi 프로세스 전체를 샌드박스에 넣는다. pi 문서가 "usually the strongest practical option" 이라 부르는 방식이다 (`coding-agent/docs/security.md`, `coding-agent/docs/containerization.md`). 확장 코드와 MCP까지 경계 안에 들어온다.
- B. pi는 호스트에 두고 하네스 레이어 확장이 도구만 샌드박스로 보낸다. 이 경우 확장 코드와 MCP는 경계 밖이다. 확장 로딩을 PieCrust가 통제하고, MCP는 별도로 처리해야 한다 (아래 표 6, 7행).

어느 쪽이든 샌드박스 경계는 pi가 아니라 PieCrust가 책임진다.

## 경로 목록

"가로채기"는 확장이 코드 변경 없이 개입할 수 있는가를 뜻한다.

| # | 경로 | 호스트에 닿는 곳 | 가로채기 |
|---|---|---|---|
| 1 | `bash` 도구 (`powershell` 은 같은 구조) | `coding-agent/src/core/tools/bash.ts:116-140` `createLocalShellOperations` 가 `spawn(shell, ...)`. 기본 `ops` 는 `bash.ts:288` | 가능. `tool_call` 로 차단/인자 변경, `registerTool("bash")` 로 대체, `createBashTool(cwd, { operations })` 또는 `spawnHook` 로 실행기만 교체 (`docs/extensions.md:2375-2442`) |
| 2 | `read`, `write`, `edit`, `ls` | 기본 구현이 `fs/promises` 를 직접 호출 (`read.ts:3,69`, `edit.ts:2,88`, `ls.ts:1`). 각 도구가 `ReadOperations` 등 pluggable operations 를 가진다 (`read.ts:53`, `write.ts:26`, `edit.ts:78`, `ls.ts:33`) | 가능. 위와 같은 세 방식 |
| 3 | `grep`, `find` | `find.ts:254` 와 `grep.ts:175` 가 `fd`, `rg` 를 로컬 `spawn`. `GrepOperations` 는 디렉터리 존재 확인만 바꾼다 (`docs/extensions.md:2440`) | 가능하되 `grep` 은 operations 로는 부족. `execute()` 를 통째로 덮어써야 한다. `FindOperations.glob` 은 커스텀 구현을 주면 `fd` 를 쓰지 않는다 (`find.ts:~115`) |
| 4 | RPC `bash` 명령 (`pi --mode rpc`) 과 TUI의 `!`, `!!` | `coding-agent/src/modes/rpc/rpc-mode.ts:578-603` 이 `emitUserBash` 후 `session.executeBash`. 기본 backend 는 `createLocalBashOperations` (`core/agent-session.ts:4084`). TUI도 `interactive-mode.ts:7337-7345` 에서 같은 이벤트 | 가능. `user_bash` 이벤트(`core/extensions/types.ts:1184`) 가 `{ operations }` 또는 `{ result }` 를 돌려주면 대체된다 (`types.ts:1495`). 이 경로에는 `tool_call` 이 걸리지 않으므로 `user_bash` 핸들러를 따로 등록해야 한다 |
| 5 | 확장 코드 자체 | `coding-agent/src/core/extensions/loader.ts:611-616` 이 `jiti` 로 불러 같은 Node 프로세스에서 실행. `pi.exec()` (`core/exec.ts:60` 의 `spawn`, `types.ts:1827`) 와 `node:fs`, `fetch` 를 그대로 쓴다 | 불가. 확장은 호스트 권한으로 도는 코드다. `docs/security.md`: "Extensions execute inside the Pi process" |
| 6 | MCP stdio 서버 | `coding-agent/src/extensions/mcp/runtime.ts:115-136` `createDefaultTransport` 가 `StdioTransport` 생성, `mcp/src/transports/stdio.ts:101` 이 `crossSpawn`. `pi.registerMcpServer(name, config)` 의 `config.command` 가 그대로 쓰인다 (`docs/extensions.md` "MCP Servers") | 부분. spawn 자체에 훅은 없다. 그 서버의 도구 호출은 `tool_call` 이 막는다. 서버 프로세스를 감싸려면 `command` 를 래퍼로 바꾸는 방법과, `/mcp` 를 등록해 내장 MCP를 통째로 대체하는 방법이 있다 (`docs/mcp.md:293-297`). `createTransport` 주입 옵션은 `extensions/mcp/index.ts:569` 에 있으나 SDK용이다 (아래 미확인) |
| 7 | MCP HTTP 서버 | `StreamableHttpTransport` (`runtime.ts:124`). 네트워크만 사용 | 호스트 쪽 네트워크 egress. `tool_call` 은 도구 이름만 안다 |
| 8 | 내장 `codemode` | 모델이 쓴 JS를 QuickJS(wasm)에서 실행. 파일과 프로세스 권한은 없고 pi 도구를 `ctx.executeTool()` 로 호출 (`docs/codemode.md`, `docs/extensions.md` "Calling Other Tools"). `codemode/src` 에서 `child_process` grep 결과 없음 | 가능. 중첩 호출도 `tool_call` 과 `tool_result` 를 거치며 `parentToolCallId` 를 가진다 |
| 9 | 설정 값의 `!command` (API 키, 헤더, MCP `env`) | `coding-agent/src/core/resolve-config-value.ts:189` `execSync`, `:158` `spawnSync`. 10초 timeout, 결과 캐시 | 불가. 설정 파일에 쓴 값이 pi 프로세스 권한으로 실행된다. 프로젝트 `.pi/mcp.json` 은 trust 가 필요하다 (`docs/security.md`) |
| 10 | 패키지 설치와 갱신 (`npm`, `git`) | `coding-agent/src/core/package-manager.ts:2912,2926,2999,3020` `spawnProcess`. 확장 패키지를 받는다 | 불가 |
| 11 | pi 본체의 보조 shell-out | `git symbolic-ref` (`core/footer-data-provider.ts:53`, 읽기), `gh gist create` (`modes/interactive/session-share.ts:189`), 브라우저 열기 (`utils/open-browser.ts:24`), 외부 편집기 (`modes/interactive/external-editor.ts:33`), 클립보드 (`utils/clipboard-command.ts:16`), `fd`/`rg` 내려받기 (`utils/tools-manager.ts:183`), `tmux` (`interactive-mode.ts:1445`) | 불가. 모델이 인자를 정하지 않는 UI 쪽 부작용이다. 가장 영향이 큰 것은 도구 내려받기 |
| 12 | 스킬, 프롬프트, `AGENTS.md`, 세션 파일, `auth.json`, 설정 | 모두 pi 프로세스가 호스트 파일로 직접 읽고 쓴다 (예: `export_html` 의 `outputPath`, `rpc-mode.ts` 의 case 목록) | 불가. 단 스킬이 가리키는 스크립트를 모델이 돌리면 1행으로 들어온다. 스킬 본문 읽기는 `read` 도구를 거치는 경우만 2행이다 |
| 13 | 모델 호출 (`pi-ai`) | `ai/src` 에는 `child_process` 사용이 없고 `fs` 는 `cli.ts`, `env-api-keys.ts`, `auth/context.ts`, `utils/provider-env.ts` 4곳뿐이다. 네트워크 HTTP | 확장 이벤트 `before_provider_headers` 로 헤더 수정 정도 (`docs/extensions.md:848`). 호스트 쓰기는 없다 |

## 근거 상세

### `tool_call` 은 어디에 걸리는가

- `agent-core` 의 루프가 인자 검증 후 `config.beforeToolCall` 을 부르고 `block` 이 오면 도구를 실행하지 않는다 (`agent/src/agent-loop.ts:737-760`).
- `AgentSession` 이 이 훅을 `_beforeToolCall` 로 연결해 `extensionRunner.emitToolCall` 을 부른다 (`coding-agent/src/core/agent-session.ts:744-770`). 핸들러는 순서대로 돌고 첫 `block` 에서 멈춘다 (`core/extensions/runner.ts:1262-1278`). 인자는 제자리에서 바꿀 수 있고 재검증은 없다 (`types.ts:1280-1286`).
- 도구 종류 구분이 없다. 내장, 확장, MCP(`mcp__server__tool`), 중첩 호출이 같은 이벤트다. 그래서 허가, 승인, 경로 제한은 한 곳에서 걸 수 있다. 이것이 PieCrust의 **승인** 절차를 붙일 자리다.
- 한계: `tool_call` 은 "무엇을 실행하려는가"를 판단하는 자리이지 "어디서 실행하는가"를 바꾸는 자리가 아니다. 인자를 바꿔 `bash` 명령을 감쌀 수는 있지만 문자열 조작이라 쉽게 깨진다. 실행 위치는 operations 나 도구 대체로 바꿔야 한다.

### 내장 도구 대체

- `registerTool` 을 내장과 같은 이름으로 호출하면 경고 없이 대체된다 (`docs/extensions.md:2375-2377`). 레지스트리에서 확장 도구가 base 도구를 덮는다 (`core/agent-session.ts:3736-3785`).
- 내장 도구 8개(`read`, `bash`, `powershell`, `edit`, `write`, `grep`, `find`, `ls`) 이름이 문서에 명시돼 있다. 새 내장 도구가 늘면 같은 대체 목록에 추가해야 한다.
- 대체 도구는 내장과 같은 `details` 모양을 돌려줘야 한다 (`docs/extensions.md:2398`).
- 대체 대신 `--no-builtin-tools` 로 내장을 끄는 방법도 있다 (`docs/extensions.md:2384`).
- 공식 예제 `examples/extensions/gondolin/index.ts` 가 정확히 이 모양이다. `registerTool` 7개(`:440-506`)과 `on("user_bash")` (`:514`)로 내장 도구와 `!` 명령을 micro-VM으로 보낸다. `docs/containerization.md` 의 표는 이를 "Built-in tools and `!` commands" 만 격리되고 "other extension tools still run on the host" 라고 명시한다.

### `user_bash` 는 `tool_call` 과 별개다

RPC `bash` 와 TUI `!` 는 에이전트 루프를 거치지 않는다 (`rpc-mode.ts:578-603`). 확장이 `tool_call` 만 구현하면 이 경로는 호스트에서 그대로 돈다. 반대로 `emitUserBash` 에서 핸들러가 던지면 TUI는 로컬로 폴백하지 않고 멈춘다 (`interactive-mode.ts:7345-7355` 주석). RPC 쪽 `emitUserBash` 예외 처리는 확인하지 않았다.

### 확장을 신뢰해야 하는 이유

`SECURITY.md` 와 `docs/security.md` 는 확장, 스킬, 저장소 파일을 같은 신뢰 경계에 둔다. "Pi relies on users installing trustworthy extensions". 프로젝트 trust 는 어떤 리소스를 불러올지 정할 뿐 도구 접근을 제한하지 않는다 (`docs/security.md` "Project trust does not limit what tool calls can access").

## 확장 하나로 모두 샌드박스에 보낼 수 있는가

보낼 수 있는 것: 1, 2, 3, 4행. 모델과 사용자가 시작하는 bash, 읽기, 쓰기, 편집, 검색 전부. 조건은 다음과 같다.

- 내장 8개 도구를 모두 대체한다. 특히 `grep` 은 operations 가 아니라 `execute()` 대체가 필요하다.
- `user_bash` 를 `{ operations }` 로 처리한다.
- `tool_call` 은 승인과 정책용으로 따로 둔다.
- 다른 확장이 같은 이름으로 도구를 다시 등록하면 누가 이기는지 순서 보장이 필요하다. 이 순서는 확인하지 않았다.

빠져나가는 것:

- 확장 코드와 `pi.exec` (5행). 같은 프로세스에서 도는 코드는 가로챌 수 없다.
- MCP stdio 서버 (6행). `command` 래핑이나 `/mcp` 대체로 막을 수 있으나 pi 쪽 훅은 아니다.
- 설정의 `!command` (9행), 패키지 설치 (10행), 보조 shell-out (11행), pi 자신의 파일 접근 (12행).
- 네트워크. 도구를 샌드박스로 보내도 pi 프로세스와 MCP HTTP는 호스트 네트워크를 쓴다.

함의: PieCrust가 **하네스 레이어**를 확장으로 만들면 도구 쪽 경로는 덮을 수 있다. 하지만 **샌드박스** 정의("에이전트가 실행하는 모든 명령")를 엄밀히 만족하려면 pi 프로세스 자체를 가두는 구성이 필요하다. 이는 설계 결정이므로 map(#1)에 넘긴다.

## opencode v2 (요약)

대상: `anomalyco/opencode@5b2875caf8c39163786e06fdcbad434b052fed55`.

opencode v2에는 pi에 없는 내부 seam이 있다. `Environment` 드라이버(`packages/core/src/environment/driver.ts`)가 `spawner` 와 파일 연산을 함께 제공한다. `environment/local.ts` 주석은 "Nothing above the environment seam touches node:fs" 라고 말한다. `shell`, `ripgrep` (`ripgrep.ts:162`), MCP stdio (`mcp/stdio.ts:105`) 는 환경의 spawner 를 쓰고, 원격 환경은 `WorkspaceConnector` (`environment/workspace-connector.ts`) 로 붙는다. 다만 이 드라이버는 core 내부 서비스다. `packages/plugin/src` 에서 `environment` 를 참조하는 곳이 없어서 플러그인이 드라이버를 등록하는 공개 API는 확인되지 않는다.

플러그인 훅:

| 훅 | 위치 | 할 수 있는 것 |
|---|---|---|
| `tool.execute.before/after` | `packages/core/src/tool.ts:231-295`, 타입 `packages/plugin/src/effect/tool.ts:26-60` | `input` 변경, `Tool.Error` 로 거부 (`before` 만 실패 가능). codemode 호출도 포함 (`codemode: boolean`) |
| `shell.hook("create.before")` | `packages/core/src/shell.ts:898`, 타입 `packages/plugin/src/effect/shell.ts` | `command`, `cwd`, `timeout`, `shell`, `env` 변경. 모델의 shell 도구와 사용자 `!` 명령 (`session/shell.ts:20`), automation (`automation/shell.ts:70`), plugin shell 도구 (`tool/plugin/shell.ts:528`) 가 `Shell.create` 를 지난다 |
| `permission.hook("evaluate")` | `packages/core/src/permission.ts:258`, 타입 `packages/plugin/src/effect/permission.ts` | 규칙 평가 결과의 `effect` (`allow`/`ask`/`deny`) 와 `message` 변경 |

빠져나가는 것 (모두 `packages/core/src` 기준):

- 플러그인 코드 자체. 같은 프로세스에서 돈다.
- `pty.ts:196-197`. 사용자 터미널 PTY가 훅 없이 `spawn` 한다. `persistent-pty/daemon.ts:1` 도 `node:child_process` 를 직접 쓴다.
- 서버 호스트 쪽 spawn: `worktree.ts:246` (`bash -lc`, worktree 시작 명령), `formatter.ts:71` (코드 주석: "A formatter is the server's own child, acting on the server's own disk"), `integration.ts:660` (로그인 명령), `config/plugin/command.ts:202` (설정 명령의 shell 확장), `git.ts:400`, `plugin/vcs/git.ts:212`, `project.ts:409`.

판정: 도구 호출은 `tool.execute.before` 와 `permission.evaluate` 로 정책을 걸 수 있다. 셸 실행은 `create.before` 로 `shell` 과 `command` 를 샌드박스 래퍼로 바꿀 수 있어 pi의 `user_bash` 보다 한 군데에서 걸린다는 점이 낫다. 파일 읽기와 쓰기에는 플러그인용 대체 seam이 없다. `tool.execute.before` 로 경로를 막는 방법밖에 없다. 파일 시스템 격리는 환경 드라이버가 해야 하는데 공개 확장점이 아니다. pi와 마찬가지로 호스트 쪽 보조 spawn 은 훅 밖이다.

## 확인하지 못한 것

- 이 조사는 정적 소스 읽기다. 어떤 패키지도 설치하거나 실행하지 않았으므로 위 동작은 코드와 문서 근거이고 실행으로 재현하지 않았다.
- 내장 도구를 대체하는 확장이 둘 이상일 때 누가 이기는지의 순서.
- RPC 모드에서 `user_bash` 핸들러가 예외를 던질 때 로컬 실행으로 폴백하는지. TUI 쪽은 폴백하지 않는다.
- `packages/coding-agent/src/extensions/mcp/index.ts:569` 의 `createTransport` 옵션을 CLI 확장이 주입할 수 있는지. 문서는 SDK 사용을 말하고(`docs/mcp.md` "Use MCP from the SDK") 확장 API 에서는 찾지 못했다.
- `ShellSelect.args()` 가 임의의 래퍼 실행 파일을 `shell` 로 받는지(opencode `shell/select.ts` 는 이름 `bash` 등으로 분기). `create.before` 로 `shell` 을 바꾸는 방식이 실제로 통하는지는 실행해 보지 않았다.
- opencode의 `tool.execute.before` 가 `read`, `write` 의 경로 인자까지 정규화된 형태로 주는지.
- `main` 브랜치 기준이다. 태그 고정 버전과 다를 수 있다. 위 SHA 로 재현할 것.
