# oh-my-pi와 oh-my-openagent가 pi 확장 API 대신 포크를 택한 이유

이슈: #6. 조사일: 2026-12-05.

## 결론 요약

- 두 프로젝트 모두 "확장 API로 안 된다"를 근거로 포크한 것이 아니다. 포크한 이유를 직접 밝힌 문장은 oh-my-pi 쪽에서는 찾지 못했다.
- oh-my-openagent 쪽은 명시된 이유가 있다. 다만 그 이유는 pi 확장 API의 한계가 아니라 opencode 플러그인 API의 한계다.
- oh-my-openagent는 pi를 확장 API로 쓰지 않는 쪽이 아니다. `omo-senpi`는 senpi 위에 얹는 pi 확장(extension)이다. 포크(senpi)는 확장 API 아래의 엔진 내부를 고치는 데 쓰인다.
- senpi는 변경마다 "Why an extension could not handle it"을 적는다. 이 문서의 한계 목록은 대부분 거기서 가져왔다. 이 항목은 작성자 본인의 진술이므로 `stated-by-author`로 표시한다.
- 확장 API의 한계로 분류되는 것은 대부분 에이전트 루프 내부, 세션/큐 상태, 확장 로더, TUI 입력/렌더 계층, 코어 도구, 프로바이더 어댑터다. 권한(permission)은 예외다. senpi도 권한을 확장으로 구현했다.

PieCrust 함의: 하네스 레이어를 확장 API만으로 쌓으면 위 목록의 영역은 건드릴 수 없다. 이 영역의 변경이 필요해지면 포크 또는 upstream PR이 유일한 길이다. 그러나 pi upstream은 훅 추가에도 보수적이다(아래 3절).

## 1. 조사 대상과 시점

| 대상 | 커밋 | 비고 |
|---|---|---|
| earendil-works/pi (구 badlogic/pi-mono) | `6dbe47746159f9f46519b48c62e49adcc3b3be89` | 이전 URL `badlogic/pi-mono`는 이 저장소로 리다이렉트된다. |
| can1357/oh-my-pi | `58e87edba3be352c97a133d852ff45a255d54c35` | |
| code-yeongyu/oh-my-openagent | `b6d10d4b4856e2b33fcb401992d8cb7b0e3a7e08` | |
| code-yeongyu/senpi | `f25447c6e6e9a97fe12fffb475c2fe0587d0713f` | oh-my-openagent가 쓰는 pi 포크 |

세 저장소 모두 GitHub 상 `fork: false`다. pi-mono의 git 히스토리를 가져와 그 위에 커밋을 쌓은 형태다(oh-my-pi와 senpi의 첫 커밋은 2025-08-09 Mario Zechner의 pi-mono 커밋이다). 출처: `gh api repos/<owner>/<repo>`.

## 2. oh-my-pi

### 2.1 작성자가 밝힌 이유

- README 첫 부분은 "Fork of Pi by @mariozechner"라고만 적는다. 이유는 없다. (oh-my-pi `README.md`)
- 포크 시점의 README(`fe81397cc2`, 2026-01-11, "docs(readme): added unique features vs upstream pi-mono")는 기능 목록(LSP, TTSR, MCP, SSH 도구, Cursor provider, 다중 credential, Bun 런타임 등)만 나열한다. 왜 확장으로 만들지 않았는지는 쓰지 않았다.
- 작성자 블로그 "The harness problem"(https://blog.can.ac/2026/02/12/the-harness-problem/, 현재 https://stencil.so/blog/the-harness-problem 으로 리다이렉트)은 hashline 편집 포맷의 벤치마크 글이다. 포크나 확장 API는 언급하지 않는다. (2차: WebFetch 요약으로 확인했고 원문 전체 정독은 아니다.)
- 이슈, 디스커션, 커밋 메시지에서 "확장 API로 안 돼서"라는 문장은 찾지 못했다. `gh search issues`로 `fork`, `upstream pi`, `why fork`를 검색했다.

결론: oh-my-pi의 포크 이유는 `unverified`다. 아래는 diff에서 추론한 것이다.

### 2.2 diff에서 보이는 것 (inferred-from-diff)

- 포크 직후 첫 작업이 런타임 교체다. `1cee37cf92` (2026-01-02) "build: migrated from Node.js to Bun for native TypeScript support". 런타임은 확장이 바꿀 수 없다.
- 같은 날 `560c9670a8` "feat: added MCP support and plugin system for external tool integration", `cf5c4286f1` "feat(tui): overhauled UI with welcome screen and powerline footer"가 코어에 들어갔다. 이 시점은 pi가 훅 API를 막 정비하던 때다(pi 커밋 `e568ef6bb0` 2025-12-27 "Hook API: replace send() with sendMessage()..."). 따라서 포크 시점의 확장 API는 지금보다 좁았다.
- 현재 oh-my-pi는 `crates/`(Rust natives: ast, shell, vfs, vcs, web 등)와 자체 bash 엔진, 인프로세스 grep/glob을 갖는다. README: "omp links the real implementations into the process", "58 command-line utilities ... run in-process, zero fork/exec". 이는 도구 실행 계층 교체이고, 확장 도구로도 일부 흉내낼 수는 있으나 네이티브 애드온 로더와 빌드 체인은 패키지 수준 변경이다.
- TTSR(스트림 중간 중단, 규칙 주입, 같은 지점에서 재시도)은 `packages/coding-agent/src/session/agent-session.ts`와 `ttsr-coordinator.ts`에 있다. 즉 세션 코어 안에서 구현됐다. (`docs/ttsr-injection-lifecycle.md`)
- 프로바이더 계층: `packages/ai`에 Claude Code 지문, `anthropic-beta` 헤더 재현, reply resumption 등이 있다. (`docs/provider-quirks.md`)
- 승인 모드는 도구 선언 `approval` 티어와 `ExtensionToolWrapper.execute`에서 모든 레지스트리 도구를 감싼다. (`docs/approval-mode.md`) 권한 게이트가 코어에 내장돼 있다.
- 성능: README의 "benchmaxxed" 주장은 도구와 편집 포맷에 관한 것이다. 에이전트 루프 속도에 대한 주장은 아니다.

### 2.3 upstream과의 관계

- can1357은 pi에 PR을 냈다. #390, #433, #710, #1004, #1084는 병합됐고 #719(hardware cursor)는 닫혔다. #719는 Mario가 "Needs vetting on my end. Cursor stuff is brittle."이라 하고 자체 구현(`07fad136`)으로 대체했다. 거부가 포크 사유라는 증거는 아니다. (https://github.com/earendil-works/pi/pull/719)
- pi `CONTRIBUTING.md`: "pi's core is minimal. If your feature does not belong in the core, it should be an extension." 그리고 "Even hook points for extensions however should be well considered and discussed to avoid adding unmaintainable bloat". pi README도 "skips features like sub-agents and plan mode"라고 쓴다. 이것은 포크 쪽 진술이 아니라 upstream 방침이다. 코어 변경이나 새 훅이 필요한 쪽이 포크를 택하게 만드는 구조라는 점은 `inferred`다.

## 3. oh-my-openagent (omo)

### 3.1 opencode를 떠난 이유 (stated-by-author)

`ROADMAP.md`의 "Why Not OpenCode-Native" (2026-05-19, `ff78aedad3`에서 추가):

- opencode 플러그인 API는 메인 에이전트 루프를 깨기 쉽다.
- `session.prompt`, `session.promptAsync`는 프롬프트가 영속적으로 수락되기 전에 반환한다. 이후 실패는 `session.error`로 온다.
- 여러 훅이 같은 idle/error 에지를 보고 같은 내부 메시지를 살아 있는 부모 세션에 주입한다. 중복 작업, 무한 루프, 상태 손상이 생긴다.
- "The TUI burns CPU." "Breaking changes are frequent."
- 이는 opencode만의 결함이 아니다. 메인 루프를 임의 주입에 노출하는 플러그인 시스템 전반의 문제라고 쓴다.

`CHANGELOG.md` 5.0.0 (2026-09-26):

- "The OMO extension loads into it directly instead of negotiating with a host's plugin API, so hooks, tools and the TUI behave the same on every platform."
- "Cold start to ready fell from 5.8 s to 850 ms across three profiling rounds, and `omo --help` answers in 28 ms."
- "some never reach the plugins because the hosts cannot carry them" (호스트가 못 실어 나르는 기능이 있다).
- 비교표 "What you get that the plugins could not give you"의 첫 행: 런타임이 "a plugin inside someone else's host, restarted to apply"에서 "one `omo` binary"로 바뀐다. 둘째 행: 도구 호출이 "one tool per model turn"에서 CodeMode(코드가 도구를 병렬 호출)로 바뀐다.
- 서브에이전트는 "sessions inside one shared daemon instead of one engine process each".

### 3.2 pi 포크(senpi)를 고른 이유

- README: "It runs on senpi, our fork of pi". (`README.md`)
- senpi README: "senpi is a senpai-name pun and a more sane pi with extra batteries included". "keeps the surface as light as possible so it can stay close to upstream pi-mono". "a light version of OMO that runs as a single pi CLI binary instead of an opencode plugin". senpi는 OMO의 아이디어를 가져와 단일 CLI 바이너리로 만든 것이다.
- senpi의 원 저장소 설명(2026-03-06 생성): "opinionated fork of badlogic/pi-mono with extension-first additions".
- 왜 다른 하네스가 아니라 pi였는지에 대한 직접 문장은 찾지 못했다. `unverified`.

### 3.3 구조: 확장 + 포크

- `packages/omo-senpi/`는 "Senpi native TS extension adapter (local-path Pi package)"다. (`AGENTS.md`) 즉 omo의 동작은 pi 확장 API로 로드된다.
- `packages/senpi-task/`는 "Senpi-coupled task engine"이다. DAG 엔진 등을 포함한다. 확장 쪽 패키지에 속하지만 senpi 엔진 API에 결합돼 있다.
- `packages/omo-native/`는 고정된(pinned) senpi 엔진을 띄우는 런처다.
- CHANGELOG는 "Needs a senpi engine with code-yeongyu/senpi#7270"처럼 omo 기능이 특정 senpi PR에 의존한다고 적는다. 확장만 배포해서는 안 되고 엔진 버전을 같이 올려야 한다.

### 3.4 senpi의 포크 정책 (stated-by-author)

senpi README "Fork Strategy":

1. Extension-first: 모든 기능은 pi 확장 시스템의 builtin extension으로 만든다.
2. upstream 파일을 고칠 때마다 해당 디렉터리에 `changes.md`를 두고 무엇이, 왜 바뀌었는지, 예상 충돌 지점을 적는다.
3. 주기적으로 `upstream/main`에 rebase한다.

`changes.md` 항목 수는 저장소 전체에서 약 5,500개다(`## ` 헤더 수 집계). 각 항목에 "Why an extension could not handle it" 절이 있다. 대형 트리별 항목 수: `packages/agent/src` 157, `packages/tui/src` 98, `packages/ai/src` 315, `packages/coding-agent/src/core` 958, `.../core/extensions` 281, `.../core/tools` 62.

주의: 이 절은 상당수가 "테스트 설정", "패키지 매니페스트", "CI 스크립트"처럼 어차피 확장 대상이 아닌 항목이다. 아래 목록은 그런 것을 제외하고 런타임 동작을 바꾼 항목만 골랐다.

README의 주요 수정 파일 표(`f25447c6e6`의 README):

| 파일 | 변경 |
|---|---|
| `agent-session.ts` | `buildSystemPrompt()` 대신 `buildDynamicSystemPrompt()`; 통합 compaction 파이프라인 |
| `resource-loader.ts` | SYSTEM.md 탐색 제거, builtin 확장 로딩 추가 |
| `interactive-mode.ts` | 업데이트 확인 비활성화, 논블로킹 시작 도구 |
| `model-registry.ts` | `upstreamModelId`, `serviceTier`, 프로바이더/모델 허용 차단 목록 |
| `agent-loop.ts` (packages/agent) | `executeToolCallsParallel()` |
| `tui.ts` (packages/tui) | 차등 렌더링 빠른 경로와 flicker 예산 |

## 4. 확장 API로 부족한 능력 목록

표기 규칙. `stated-by-author`: 포크 작성자가 문서/커밋에 명시. `inferred-from-diff`: 코드 위치로부터 내가 추론. `unverified`: 근거 없음. 인용 출처는 senpi `changes.md`(커밋 `f25447c6e6e9a97fe12fffb475c2fe0587d0713f` 기준)이며 파일 경로를 적는다. 한 행은 같은 종류의 여러 항목을 대표하는 예시다.

| # | 능력 | 표기 | 근거 |
|---|---|---|---|
| 1 | 에이전트 루프 내부 큐 소비 시점 제어(steer/follow-up 큐 드레인, 첫 턴 경계 훅) | stated-by-author | `packages/agent/src/changes.md`: "Queue polling inside a run and the queue snapshot are agent-loop internals; no extension hook runs at a run's first turn boundary or owns the native queues." (2026-11-20) |
| 2 | 루프가 만든 최종 메시지에 필드 기록(응답 타이밍 등) | stated-by-author | 같은 파일: "Extensions see `message_update` events but cannot write a field onto the persisted final message before it is appended." (2026-10-21) |
| 3 | 프로바이더 컨텍스트 조립과 요청 시작 전 구간(타임아웃, 중단 처리) | stated-by-author | 같은 파일: "Provider context assembly in `packages/agent/src/agent-loop.ts` has no extension seam." / "no hook sees that request before its stream starts." |
| 4 | 도구 호출 이름 해석(잘못된 이름, 접두어 보정) | stated-by-author | 같은 파일: "Tool-call name resolution runs inside the agent loop before any hook sees the call." (2026-09-24) |
| 5 | 세션 큐/실행 시작 결정(입력이 실행 종료 시점에 도착하는 경쟁 조건) | stated-by-author | `packages/coding-agent/src/core/changes.md`: "The queue decision and the run start are private to `AgentSession._prompt`; an extension cannot see that its own awaited `input` handler outlived the run." (2026-12-02) |
| 6 | 컴팩션 후 대기 입력 보관/해제 등 세션 상태 | stated-by-author | 같은 파일: "The exemption, the deferred queues, the start claim and the continuation decision are private `AgentSession` state" (2026-10-23) |
| 7 | 시스템 프롬프트 조립 전체 교체 | stated-by-author | `dynamic-prompt/changes.md`: "Core rendering receives these inputs before extension appends." 확장은 덧붙이기만 가능하다는 뜻이다. |
| 8 | 코어 도구의 경로 해석, 출력 누적/잘라내기/비밀 마스킹 | stated-by-author | `core/tools/changes.md`: "Path resolution happens inside the builtin read tool before any extension hook sees the file." / "The accumulator ... is the output path of the built-in bash/exec tools; extensions receive already-truncated results" |
| 9 | 도구 호출의 기원(모델이 냈는지 등) | stated-by-author | `core/extensions/changes.md`: "A tool sees only its call id; the origin of the call is known only to the session that ran it." (2026-11-17) |
| 10 | TUI 입력 정규화(키 디코딩, 붙여넣기, Shift+Enter) | stated-by-author | `packages/tui/src/changes.md`: "Input normalization runs in `ProcessTerminal` before keybinding matching; extensions only see the submitted text." (2026-11-03) |
| 11 | TUI 차등 렌더링과 폴백 판단 | stated-by-author | 같은 파일: "The renderer's differential path and its fallback decisions are internal to `TuiBase.doRender()`; components only return lines." (2026-11-02) |
| 12 | 터미널 직접 쓰기(OSC 시퀀스) | stated-by-author | `core/extensions/changes.md`: "Raw terminal writes belong to the host's TUI terminal; an extension has no handle on it and its stdout is redirected." (2026-11-01) |
| 13 | 확장 로더(모듈 그래프 링크, 임포트 재작성, 라이브러리 인스턴스 공유) | stated-by-author | 같은 파일: "The importer runs before any extension code is evaluated ... it is engine-owned." / "Which module instance an extension import resolves to is decided by the loader's virtual-module table." |
| 14 | 확장 API 자체에 새 이벤트/메서드 추가 | stated-by-author | 같은 파일: "extensions cannot add methods to that public contract themselves." (2026-09-09) 포크가 곧 새 확장 표면을 만드는 수단이다. |
| 15 | 프로바이더/인증 계층(OAuth 라우트, 자격 증명 상태, 모델 레지스트리 필드) | stated-by-author | `packages/ai/src/providers/changes.md`: "Provider composition owns credential-route dispatch before terminal or RPC interaction." |
| 16 | CLI 시작 검사, 내장 루트 명령 | stated-by-author | `packages/coding-agent/src/changes.md`: "run before any extension loads." |
| 17 | 영속 전달/멱등성이 있는 알림 주입 | stated-by-author | `core/changes.md`: "`sendMessage({ deliverAs: "nextTurn" })` has no delivery id, idempotency or durability." (2026-12-04) |
| 18 | 코드 실행 커널(eval) 안쪽의 권한 가로채기 | stated-by-author | `packages/senpi-codemode/changes.md`: "The extension cannot interpose already-created builtin namespaces or carry authority into worker-local async contexts." 확장 수준 권한 게이트(`tool_call` 차단)로는 커널 내부 호출에 닿지 않는다. |
| 19 | 런타임 교체(Node에서 Bun), 네이티브 애드온, 인프로세스 bash/grep | inferred-from-diff | oh-my-pi `1cee37cf92`, `crates/`, README. 작성자의 이유 설명은 없다. |
| 20 | 세션 코어 안의 스트림 중단/재시도(TTSR) | inferred-from-diff | oh-my-pi `docs/ttsr-injection-lifecycle.md`. pi 확장 API에 `message_update`와 `ctx.abort()`는 있으나(pi `docs/extensions.md`) 동일 동작이 확장으로 가능한지는 직접 시험하지 않았다. 가능 여부는 `unverified`. |
| 21 | 호스트 플러그인 API가 주는 프로세스 모델(서브에이전트를 한 데몬의 세션으로) | stated-by-author | omo `CHANGELOG.md` 5.0.0. pi 확장 API의 한계가 아니라 엔진 소유권의 문제다. |
| 22 | 콜드 스타트 성능 | stated-by-author(수치) | omo 5.0.0: 5.8 s에서 850 ms. 원인 분해(opencode 호스트 대 senpi 엔진)는 문서에 없다. 포크 때문인지 호스트 교체 때문인지 `unverified`. |
| 23 | 권한(승인) 게이트 | **해당 없음** | senpi는 `permission-system`을 builtin 확장으로 만들었다(senpi README "Already builtin" 표). 권한은 확장 API로 가능하다는 반증이다. 단 #18의 커널 내부 가로채기는 예외다. |
| 24 | hashline 편집 | **해당 없음/부분** | senpi는 확장 도구(`gpt-apply-patch` 등)로 편집 도구를 제공하며 hashline은 senpi에 없다고 밝힌다. pi는 내장 도구 덮어쓰기를 지원한다(pi `docs/extensions.md` "Overriding Built-in Tools"). oh-my-pi가 hashline을 코어에 넣은 이유는 `unverified`. |

인용문은 `changes.md`의 "Why an extension could not handle it" 절을 그대로 옮긴 것이다(괄호의 날짜는 해당 항목 날짜). #7은 해당 문장에 대한 내 해석이다.

### 4.1 해석

- 확장 API가 "못 하는 것"의 대부분은 기능 부재라기보다 **관측/개입 지점 부재**다. 루프 내부, 세션 큐, 로더, 입력 계층에는 훅이 없다. 훅이 추가되면 포크 없이도 가능해지는 종류다.
- 실제로 senpi는 포크로 새 확장 표면을 만든다(#14). 즉 포크는 "확장 API를 쓰지 않는" 것이 아니라 "확장 API를 upstream보다 앞서 넓히는" 수단으로도 쓰인다.
- 코어 변경 항목 수가 매우 많다(약 5,500). PieCrust가 비슷한 수준의 변경을 필요로 할지는 이 조사만으로는 알 수 없다.
- 반대로 권한/승인과 도구 추가/교체, 프로바이더 등록(`pi.registerProvider`), MCP 서버 등록은 pi 확장 API가 현재 다룬다(pi `docs/extensions.md`).

## 5. 확인하지 못한 것

- oh-my-pi 작성자의 포크 동기에 대한 1차 진술. README, 블로그, 이슈에서 찾지 못했다. Discord나 X 글은 확인하지 못했다.
- omo가 Codex CLI, opencode v2 등을 두고 pi를 고른 직접 근거. (CHANGELOG는 "We know about OpenCode v2. Our answer to it is coming"이라고만 쓴다.)
- 콜드 스타트 개선분 중 포크 몫과 opencode 탈출 몫의 분리.
- oh-my-pi TTSR이 포크 시점 pi 확장 API만으로 가능했는지(시험하지 않음).
- senpi `changes.md`의 "Why an extension could not handle it"은 자기 진술이다. 항목마다 실제로 확장으로 불가능한지를 독립적으로 검증하지는 않았다.
- pi 확장 API는 시점에 따라 바뀐다. 이 조사는 2026-12-05 시점의 pi 문서를 읽었고 포크 시점(2026-01, 2026-03)의 API는 git 히스토리로 일부만 확인했다.
