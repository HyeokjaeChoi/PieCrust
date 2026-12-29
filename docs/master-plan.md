# PieCrust v1 마스터플랜

작성 2026-12-23. 독립 리뷰를 두 번 받아 반영했다. 소유자의 결정은 모두 정해졌고, 남은 소유자 일은 8절의 목록에 있다.

읽는 법: 링크가 붙은 문장은 확인된 사실이다. **(추론)** 은 사실에서 끌어낸 판단, **(미확인)** 은 돌려 보지 않은 것이다. **(로컬 확인)** 은 이 계획을 쓰거나 리뷰하며 macOS에서 작은 예제로 확인한 것이다. 표시가 없는 "한다", "둔다"는 이 계획의 결정이다. 용어는 [GLOSSARY.md](../GLOSSARY.md)를 따르고 하나를 더한다. **세션 프로세스**는 경계 관리자와 proxy, 세션 상태를 담은 PieCrust 프로세스다.

## 1. v1의 범위와 소유자의 결정

**v1은 이것이다.** 샌드박스 안에서 도는 pi에 ratatui TUI와 rune GUI를 붙인다. 두 UI 모두에서 코딩 대화 한 사이클(프롬프트 → 스트리밍 응답 → 승인 → 수행 → 결과 표시)이 macOS, Linux, Windows에서 돈다. 세션 목록과 diff 화면이 두 UI에 있다. 사용자는 본인과 지인이고 소스에서 빌드한다.

**v1은 이것이 아니다.** 자체 하네스, pi 포크, 다중 에이전트, 모델 라우팅, 설치 프로그램, 바이너리 배포는 하지 않는다. 하네스 레이어는 얹을 자리와 첫 기능 하나만 만든다.

**프로세스는 셋이다.** 하네스(pi)는 처음부터 UI와 다른 프로세스였다. D-2는 샌드박스 밖에서 UI와 경계 관리자를 나눈 것이다.

| 프로세스 | 하는 일 | 샌드박스 |
|---|---|---|
| UI (TUI 또는 GUI) | 그리기와 입력 | 밖 |
| 세션 프로세스 | 샌드박스 시작, 정책, 승인, proxy, 키, 승인된 호스트 명령 실행 | 밖 |
| 하네스 | pi, 확장, MCP 서버, 에이전트가 실행하는 명령 | 안 |

**앞서 정해진 것.** 샌드박스 안쪽은 모두 신뢰하지 않는다 ([ADR 0001](adr/0001-whole-harness-in-sandbox.md)). pi는 npm 배포판을 정확한 버전으로 고정하고, pi RPC를 아는 Rust 모듈은 하나다 ([ADR 0002](adr/0002-pi-from-npm-as-harness.md)). 샌드박스 자체는 네 CI 이미지에서 됐다(S1, 8.1절). pi가 그 안에서 도는지는 S3이 본다 ([#14](https://github.com/HyeokjaeChoi/PieCrust/issues/14)).

**소유자의 결정**

| # | 질문 | 결정 | 잃는 것 |
|---|---|---|---|
| D-1 | "TLA+ 등"을 무엇으로 채우는가 | **Quint.** 명세를 모델 검사하고, 명세가 만든 실행 순서를 실제 Rust 상태기계에 재생한다 | 언어 하나를 더 관리한다. Rust 코드는 재생한 순서만 확인된다 (4.2절) |
| D-2 | UI와 경계 관리자를 나누는가 | 나눈다. 세션마다 세션 프로세스 하나, TUI와 GUI는 거기 붙는 client. 상주 데몬은 없다 ([ADR 0003](adr/0003-session-process.md)) | 프로토콜, 인증, 수명 관리가 늘어난다 (2.6절) |
| D-3 | 에이전트의 일을 어디서 하는가 | 하네스 전체는 안에서 돈다. 밖으로 나가는 일은 셋이고 하나씩 승인한다: proxy가 붙잡은 push 한 번, 이 세션 동안의 새 도메인, 호스트 명령 한 번(Docker, iOS 시뮬레이터 등, 기억하지 않는다) ([ADR 0004](adr/0004-boundary-crossings.md)) | **승인한 호스트 명령은 사용자 계정의 모든 권한으로 돈다.** 그 명령이 읽는 워크스페이스 파일까지 믿는 것이다 (2.7절). 매번 묻는 불편. 새 쓰기 경로와 loopback port는 정책 파일 편집과 재개 |
| D-4 | 노력이 상한을 넘으면 | 멈추고 소유자에게 묻는다. **소유자 없이 줄이는 것은 없다.** 마일스톤별 상한은 소유자가 적은 때부터 적용한다 | 미리 정해 둔 축소 순서 |
| D-5 | Windows 네이티브 격리가 M0에서 실패하면 | **실패했다. WSL2로 지원한다**([ADR 0009](adr/0009-sandbox-per-os.md)) | Windows 네이티브 GUI. 앱 전체가 Linux 빌드로 WSL 안에서 돌고 한글 입력 품질은 모른다 |
| D-6 | 에이전트에게 별도 GitHub 계정을 주는가 | 주지 않는다. 대신 게이트 파일을 바꾸는 PR은 에이전트가 병합하지 않는다 | 이 규칙은 약속이지 강제가 아니다 (6.3절) |
| D-7 | v1을 줄이는가 | 줄이지 않는다. 세션 목록(M2b, M5), diff 화면(M2b, M5), 예약된 실제 모델 시험(M2b), rune 업그레이드 PR 자동화(M5)를 모두 넣는다 | 마일스톤이 커진다 |

FSD의 slice는 crate가 아니라 앱 crate 안의 모듈이다. 라이선스는 `MIT OR Apache-2.0`이다 ([MIT](../LICENSE-MIT), [Apache](../LICENSE-APACHE)).

**요구사항이 걸린 곳**

| 소유자 요구 | 채우는 곳 | 완료를 증명하는 것 |
|---|---|---|
| 1. 모노레포, 패키지 분리, feature 단위 모듈 | 2절 | `arch-check.mjs`와 Biome이 어긋난 의존을 실패시킨다 |
| 2. 강한 로컬 게이트 | 5절 | `gate.sh`와 hook 자체의 시험 |
| 3. 강한 CI/CD 게이트 | 6절 | 필수 check `ci-required`, 주간 새 clone 빌드. 게이트 자체를 바꾸는 PR은 소유자가 본다 |
| 4. 쓸모없는 테스트 금지, critical path 우선 | 3절 | 필수 테스트 목록과 이름 규칙, mutation 결과 |
| 5. mutation, TLA+ 계열 | 4절 | cargo-mutants, Quint 명세의 모델 검사와 재생 |
| 6. 성능과 Rust다운 코드 | 7절 | lint 표, `unsafe` 허용 목록, 측정값으로 만든 예산 |

## 2. 구조

### 2.1 디렉터리

```text
PieCrust/
├── Cargo.toml                 # 가상 매니페스트: crates/*, apps/*
├── Cargo.lock  rust-toolchain.toml  rustfmt.toml  clippy.toml  deny.toml
├── package.json  pnpm-workspace.yaml  pnpm-lock.yaml  biome.json
├── .cargo/{config.toml, mutants.toml}      .config/nextest.toml
├── crates/                    # UI를 모르는 부분. 일반 feature 모듈
│   ├── policy/                #   path/ domain/ llm/ git/ push/ host_command/ launch/ approval/ recovery/ display/  순수
│   ├── core/                  #   session/ transcript/ diff/ approval/              순수
│   ├── pi/                    #   frame/ rpc/(비공개) translate/                    순수
│   ├── protocol/              #   UI와 세션 프로세스의 메시지, 버전                  순수
│   ├── sandbox/               #   macos/ linux/ windows/  (cfg 모듈)  process_tree/
│   ├── proxy/                 #   llm/ domain/ git/ host_command/
│   ├── boundary/              #   launch/ approvals/ journal/ host_command/ index/
│   ├── session/               #   세션 프로세스. 실행 파일 piecrust-session
│   ├── client/                #   두 앱이 함께 쓰는 연결과 세션 프로세스 시작
│   └── testkit/               #   개발 전용: 가짜 모델 서버와 git 서버, probe, 할당 계수기
├── apps/                      # 프론트엔드 레이어. Feature-Sliced Design
│   ├── tui/src/{main.rs, app/, pages/, features/, shared/}      # ratatui
│   └── gui/src/{main.rs, app/, pages/, features/, shared/}      # rune
├── packages/
│   └── pi-extension/          # 하네스 레이어. TypeScript, 일반 feature 모듈
│       └── src/{index.ts, features/host-command/}
├── specs/                     # Quint 명세: 승인 규약, 비용 한도, 되돌리기
├── scripts/                   # gate.sh  check-repo-rules.sh  arch-check.mjs  mutation-floor.mjs
├── .githooks/  .claude/  .github/workflows/
└── docs/{master-plan.md, adr/, critical-paths.md, evidence/}
```

디렉터리는 그 안에 들어갈 코드가 생기는 마일스톤에 만든다.

### 2.2 crate와 패키지

crate로 나누는 기준은 셋이다. 무언가를 못 보게 막아야 하거나, 위험한 의존성을 혼자 가져야 하거나, 따로 시험하고 mutate할 순수한 핵심일 때다. 나머지는 모듈이다.

| 패키지 | 책임 | 허용된 내부 의존 | 혼자만 쓰는 외부 의존 | `unsafe` | async |
|---|---|---|---|---|---|
| `piecrust-policy` | 모든 안전 판정: 경로, 도메인, LLM과 git과 호스트 명령 요청의 해석, 시작, 승인 상태기계, 충돌 뒤 복구, 표시용 변환 | 없음 | | 금지 | 금지 |
| `piecrust-core` | 화면에 필요한 세션 상태: transcript, turn, diff, 대기 중인 승인의 사본(권한 없음) | `policy` | | 금지 | 금지 |
| `piecrust-pi` | pi RPC 바이트와 core의 사건, 명령을 서로 바꾼다. I/O는 하지 않는다 | `core` | | 금지 | 금지 |
| `piecrust-protocol` | UI와 세션 프로세스가 주고받는 타입과 버전 | `core` | | 금지 | 금지 |
| `piecrust-sandbox` | 샌드박스와 승인된 호스트 명령을 띄우고 프로세스 트리를 끝낸다. 자기 프로세스를 강화한다 | `policy` | OS FFI crate | **허용** | |
| `piecrust-proxy` | 도메인 허용 목록, LLM 키와 git 자격 증명, 승인을 기다리는 요청의 보류 | `policy` | HTTP, TLS client | 금지 | 허용 |
| `piecrust-boundary` | 세션 시작, 승인, 승인 기록, 호스트 명령의 준비, 세션 색인 | `policy`, `sandbox`, `proxy` | | 금지 | 허용 |
| `piecrust-session` | pi, core, boundary를 잇고 UI의 연결을 받는다 | `core`, `pi`, `protocol`, `boundary`, `policy`, `sandbox` | | 금지 | 허용 |
| `piecrust-client` | 세션 프로세스를 찾거나 띄우고, 연결을 `std` 채널로 바꿔 앱에 준다 | `core`, `protocol` | | 금지 | 허용 |
| `piecrust-tui` | 터미널 화면과 입력 | `core`, `client` | `ratatui`, `crossterm` | 금지 | 금지 |
| `piecrust-gui` | GUI 화면과 입력 | `core`, `client` | `rune`, `rune-kit` | 금지 | 금지 |
| `piecrust-testkit` | 테스트 도구. dev-dependency로만 쓴다 | 없음 | | 할당 계수기만 | 허용 |
| `@piecrust/pi-extension` | 하네스 레이어. pi 버전을 고정하는 유일한 곳 | 없음 | pi | 해당 없음 | 해당 없음 |

- **UI 실행 파일은 `boundary`, `proxy`, `sandbox`, `session`, `pi`를 link하지 않는다.** `arch-check.mjs`가 간접 의존까지 확인한다.
- `tokio`는 `proxy`, `boundary`, `session`, `client`, `testkit`이 쓴다. UI는 `std` 채널과 깨우기 신호로 바뀐 부분만 받는다. rune도 tokio 없이 그렇게 받을 수 있다 ([rune README](https://github.com/anomalyco/rune/blob/c91e65b0112133d62a8942afdbf3c16e0aa0daa8/crates/rune/README.md)).
- `policy`는 **이미 풀린 경로를 값으로 받는다.** symlink를 풀고 파일을 여는 일은 파일을 여는 crate가 한다. OS별 경로 규칙은 `cfg`가 아니라 `PathFlavor` 값으로 고른다. 그래서 Linux의 mutation이 세 OS의 규칙을 검사한다.
- LLM 요청, push 요청의 앞부분(pkt-line), 호스트 명령 요청은 비신뢰 바이트다. 읽는 코드는 바이트를 넣으면 판정이 나오는 순수 함수로 `policy`에 두고 property test와 mutation의 대상으로 삼는다.
- `sandbox`는 직접 구현하지 않고 OS의 도구를 띄우는 데서 출발한다: macOS `sandbox-exec`(Seatbelt), Linux `bwrap`과 seccomp ([#3](https://github.com/HyeokjaeChoi/PieCrust/issues/3)). Windows는 WSL2에서 Linux 빌드를 쓰고, 네이티브 빌드는 시작을 거부한다([ADR 0009](adr/0009-sandbox-per-os.md)). OS별 구현은 하나씩만 컴파일되므로 trait은 두지 않는다. `common`이나 `utils` crate는 만들지 않는다.
- **샌드박스에서 proxy로 가는 길은 OS마다 다르다**(S1). macOS는 Seatbelt가 loopback port 하나만 연다. Linux는 network namespace라 호스트의 loopback이 보이지 않으므로 Unix socket 하나를 넣는다. Linux에서는 샌드박스 안의 첫 프로세스(`piecrust-inside`)가 loopback port를 그 통로로 잇는다.
- Linux에서는 호스트의 `/`를 통째로 넣지 않고 필요한 디렉터리만 읽기 전용으로 넣는다. network namespace는 파일 경로에 있는 Unix socket을 막지 않아서, `/`를 읽기 전용으로 넣은 구성은 `/run/docker.sock`에 닿았다(S1).

### 2.3 규칙과 강제 수단

| 규칙 | 강제 수단 |
|---|---|
| 표에 없는 내부 의존 금지. `testkit`은 dev-dependency로만 | `arch-check.mjs`의 허용 목록. `cargo metadata`에서 normal, build, dev 의존을 모두 읽는다 |
| 외부 crate의 자리: `rune`, `ratatui`, HTTP client는 한 곳, `tokio`는 위에 적은 곳 | `arch-check.mjs`의 소유자 목록 |
| 순수 crate(`policy`, `core`, `pi`, `protocol`)는 허용 목록에 있는 외부 crate만 쓴다 | `arch-check.mjs`. 금지 목록만으로는 `rand`나 `chrono`를 거친 비결정성을 못 막는다 |
| 순수 crate는 파일, 네트워크, 프로세스, 시계를 쓰지 않는다 | crate별 `clippy.toml`의 `disallowed-methods`와 `disallowed-types`. 이 파일은 루트 파일을 **대체**하므로 루트 항목을 복사하고 `check-repo-rules.sh`가 빠진 항목을 찾는다. 이 파일만 바꾸면 cache가 낡은 통과를 내므로 `gate.sh`가 그 crate를 `cargo clean -p`로 비운다 |
| 두 앱은 파일과 네트워크를 직접 열지 않는다 | 같은 방법. 막는 것은 `std::fs`와 `std::net`이고, 의존성이 하는 I/O는 CP-10 테스트가 본다 |
| pi RPC 타입은 `piecrust-pi` 밖으로 나가지 않는다 | `pub(crate)`, `session`만 `pi`에 의존 |
| 프로세스 생성은 두 곳에서만: `sandbox`(샌드박스, 승인된 호스트 명령과 그 감시 프로세스)와 `client`(세션 프로세스와 `--list`) | 루트 `clippy.toml`의 `disallowed-methods`. 두 crate는 이유를 적은 `#[expect]`로 연다 |
| 호스트 명령을 띄우는 함수는 `Approved<HostCommand>`만 받는다 | 타입. 승인 모듈만 그 값을 만든다 |
| `unsafe`는 `sandbox`와 `testkit`에서만 | 작업공간 `deny`, 나머지 crate의 `#![forbid(unsafe_code)]`, repo 규칙 |
| UI에 닿는 비신뢰 글은 변환을 거친다 | `policy::display`만 만들 수 있는 `DisplayText` 타입. 프로토콜에서 읽을 때도 다시 거친다. 승인 필드는 변환하지 않고 거부한다(2.7절) |
| slice 내부는 비공개 | rustc, `arch-check.mjs`(slice의 segment를 직접 import하거나 `pub(crate) mod`로 여는 것) |
| 위 레이어와 옆 slice를 import하지 않는다 | `arch-check.mjs` |
| 확장의 feature는 서로 import하지 않는다. pi 내부 경로 import 금지 | Biome `noRestrictedImports` |
| git 의존은 허용한 출처의 `rev`만 | cargo-deny `sources` |

`arch-check.mjs`는 약 50줄짜리 Node 스크립트에서 출발한다. **검사한 파일이 0개면 실패한다.** 매크로가 만든 경로와 `#[path]`는 보지 못한다. 초안은 M1a 티켓에 붙인다.

### 2.4 `tui`, `gui`, `pi-extension`의 모듈

FSD는 모든 레이어를 쓰지 않아도 된다 ([레이어](https://fsd.how/docs/reference/layers/)). Rust에 적용한 공개 사례는 찾지 못했고, 아래는 이 프로젝트의 변형이다.

| FSD | PieCrust에서 |
|---|---|
| 레이어 | 앱 crate의 최상위 모듈 `app`, `pages`, `features`, `shared`. `widgets`는 두 페이지가 같은 조각을 쓸 때 추가한다 |
| slice, segment | `pages::{chat, sessions, diff}`, `features::approval`. 그 안의 비공개 모듈 `ui`, `model` |
| public API | slice의 `mod.rs`가 `pub(crate) use`로 내보낸 것 |
| `entities`, 업무 `model`, `shared/api` | 앱에 두지 않는다. 앞의 둘은 `piecrust-core`, 뒤는 `piecrust-client`의 handle이다 |

- 앱 slice의 `model`은 스크롤, 포커스, 쓰는 중인 입력 같은 화면 상태만 가진다. 키 분배와 overlay는 `app`이 맡는다. 승인은 어느 페이지 위에든 뜨므로 처음부터 feature다.
- 두 UI는 `core`의 데이터를 함께 쓰고 위젯, 줄바꿈, 색, 키 배치는 함께 쓰지 않는다. 의존성 검사로 막는다.
- `crates/`는 일반 feature 모듈이고, `approval`처럼 같은 일은 어디서나 같은 이름을 쓴다.
- **세션 목록**은 `boundary::index`의 색인을 보여 준다: 세션 ID, 워크스페이스, 시각, 사용자가 쓴 첫 프롬프트의 앞부분. 샌드박스가 쓴 세션 파일은 목록을 만들려고 열지 않는다. 앱은 파일을 열지 않으므로 `piecrust-session --list`가 읽어 준다. 고르면 도는 세션에는 붙고 끝난 세션은 재개한다.
- **남은 세션의 이름, 삭제, 검색** (M7)은 연결이 필요 없으므로 UI 프로토콜에 없다. UI마다 `client`가 `piecrust-session --kept`를 띄우고 요청 하나(`protocol::kept`)를 준다. 이름은 색인에, 곧 샌드박스 밖에 둔다. 삭제는 세션의 잠금을 쥐고 하므로 도는 세션은 거부하고, 폴더의 이름을 먼저 바꾼 뒤 지우므로 도중에 죽으면 다음 시작이 마저 지운다. 나오지 못한 commit은 갇힌 git으로 세어 먼저 말한다. 검색은 pi의 기록이 아니라 세션 프로세스가 샌드박스 밖에 남긴 대화(`view.json`)를 읽는다. 내용은 안쪽에서 온 것이라 믿지 않는다. 파일마다 크기에, 전체에 시간의 상한이 있고, 다 못 본 세션은 그 수를 말한다. 색인은 없다: 세션 400개, 168MB에서 0.2~1.6초였다(2026-12-24, 릴리스 빌드).
- **diff 화면**의 내용은 샌드박스 안에서 나온다. pi의 edit 도구가 돌려주는 diff와 ([edit.ts](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/src/core/tools/edit.ts)), pi RPC의 `bash`로 실행한 `git diff`다. `excludeFromContext`를 켜면 결과가 모델에 가지 않는다 ([rpc-commands.md](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/rpc-commands.md)). 비신뢰 글이므로 승인의 근거로 보여 주지 않는다.
- **하네스 레이어.** 새 기능은 `src/features/<이름>/`에 두고 등록 함수 하나만 내보낸다. `index.ts`만 그 함수를 부른다. [#11](https://github.com/HyeokjaeChoi/PieCrust/issues/11)의 권고안이다. 첫 기능은 모델에게 호스트 명령 도구를 주는 `host-command`다. 판정은 하지 않는다. 모델이 알아야 할 것은 pi의 `--append-system-prompt`로 넣는다: 허용된 저장소와 도메인, 승인을 기다리는 push에는 긴 timeout이 필요하다는 것, 실패하는 git 명령(2.7절), `gh`를 쓰는 법.

**패널을 더하는 법** (M7). 갈래마다 자기 모듈을 두고, 함께 쓰는 파일에는 한 줄씩만 더한다. 자리는 셋이다.

| 보일 것이 | 자리 | 더하는 줄 |
|---|---|---|
| 밖에서 알아보거나 밖에서 할 일 (정책, git, 파일) | `protocol`에 타입 하나를 둔 모듈. 일은 `boundary`나 `session`의 모듈 | `Ask`와 `Found`의 variant, `Found::failed`와 `session/src/asks.rs`의 `find`에 갈래 하나씩 |
| pi가 말해 주는 것 (모델, 비용, 압축) | `core/src/status.rs`의 `Report`, pi의 말은 `pi/src/status.rs` | `Report`의 variant, `Status::take`와 `pi`에 갈래 하나씩 |
| 확장의 feature가 아는 것 (할 일, 안의 작업) | `src/features/<이름>/`이 `ctx.ui.setStatus(key, text)`로 말하고 화면이 `Status::note(key)`로 읽는다 | `index.ts`의 호출, `boundary/src/macos.rs`의 `EXTENSION_FILES` |

- `Ask`는 세션 loop 밖에서 돌므로 오래 걸려도 대화를 막지 않는다. 답을 만드는 동안 같은 것을 또 물으면 한 번 더 만든다. 메시지를 더하면 예제 파일(`protocol/messages/`)에도 줄을 더한다.
- 화면에 보일 타입은 `core::Sourced`로 **어디서 온 값인지**를 적는다: 샌드박스 밖에서 확인한 것(`Outside`)이거나 안에서 온 것(`Inside`)이다. 안에서 온 것은 `Text`로 읽혀 길이가 제한되고 정리되며, 승인의 근거로 쓰지 않는다.
- TUI: `pages/<이름>`이 `Overlay`를 구현하고 `ENTRY`를 내보낸다. `app/menu.rs`의 `MENU`에 한 줄. 이름, 명령, 키, 도움말이 거기서 나온다. 키는 Ctrl과 글자 하나이고 승인의 Ctrl+Y, Ctrl+N, Ctrl+X와 겹치면 시험이 실패한다.
- GUI: `pages/<이름>`의 화면과, 그것을 앱에 잇는 `app/panels/<이름>.rs`의 `PANEL`. `app/panels.rs`의 `PANELS`, `Beside`, `Beside::arrived`에 한 줄씩. 머리줄과 출처 문장은 `shared/panel.rs`가 그린다.
- 슬래시 메뉴에는 `MENU`와 `PANELS`에 있는 것이 저절로 나온다. 찾는 규칙은 두 UI가 `client::slash`를 함께 쓴다. GUI에서 패널이 아닌 명령은 `app/commands.rs`에 있다.
- 승인은 어느 패널 위에든 뜨고 그동안 다른 키는 듣지 않는다.

### 2.5 순수한 상태기계

모든 판단은 부작용이 없는 동기 함수에 둔다.

```rust
// piecrust-policy::approval : 권한을 가진 유일한 상태기계
pub fn step(state: &mut Approvals, event: ApprovalEvent) -> Vec<ApprovalEffect>;
// piecrust-core : 화면 상태. 세션 프로세스와 각 UI가 같은 사건으로 같은 함수를 돌린다
pub fn step(state: &mut Session, event: Event) -> Vec<Effect>;
```

- 상태는 bool과 `Option`의 묶음이 아니라 `enum`이다. 이미 끝난 요청에 늦게 온 답은 아무 일도 하지 않는다. UI가 둘일 때 먼저 온 답이 이기는 것도 이 규칙 하나로 된다.
- 비동기 바깥층은 돌려받은 effect를 실행하기만 한다. 시작 판정과 복구 판정도 `policy`의 함수다. 바깥층은 관찰한 값을 넘기고 답을 따른다.
- 요청 ID는 세션 프로세스가 만들고, 그 ID에 저장된 `Action`은 바뀌지 않는다. ID에는 프로세스가 뜰 때마다 새로 뽑는 값이 들어간다. 계수기만 쓰면 재시작 전의 요청에 보낸 늦은 답이 같은 번호의 새 요청을 승인할 수 있다. v1의 `Action`은 셋이다.

| `Action` | 저장하는 값 | 수행 | 승인의 범위 |
|---|---|---|---|
| push | 저장소, branch, 이전 SHA, 새 SHA, 올리는 pack의 크기 | 이 값으로 새 요청을 쓰고 받은 pack을 붙여 보냄 | 한 번 |
| 도메인 | host | 이 세션의 허용 목록에 더함 | 이 세션 |
| 호스트 명령 | 찾아낸 프로그램의 절대 경로, 인수 목록, 작업 디렉터리(뿌리 또는 빈 디렉터리) | 샌드박스 밖에서 실행 | 한 번 |

- 수행하는 함수는 `Approved<Action>`만 받는다. 승인 모듈만 만들 수 있고 복제할 수 없어 한 번만 쓰인다.
- 상태는 순서가 정해진 자료구조만 쓴다. 명세의 상태와 비교하기 때문이다.

### 2.6 프로세스와 신뢰 경계

```text
신뢰함 (사용자 권한)
  piecrust-tui ──┐  Unix socket 또는 named pipe, 사용자만
  piecrust-gui ──┴─► piecrust-session (세션마다 하나)
                      core 상태, boundary, policy, 승인 기록
                      승인된 호스트 명령 ──► docker, xcrun ... (격리 없음)
                      proxy: 세션 token 검사, 제공사마다 LLM 키, git 자격 증명, 도메인
        │ stdin/stdout/stderr 모두 pipe              ▲ 네트워크: proxy, 정책에 적은 loopback port
────────┼───────────────── 샌드박스 경계 ─────────────┼────────────
        ▼                                             │
신뢰 안 함: 세션당 샌드박스 하나
  pi --mode rpc + pi-extension + 제3자 확장 + MCP 서버 + git을 포함한 명령
  쓰기: 워크스페이스, 세션 기록    읽기 전용: 주입한 설정
```

나누는 이유와 치르는 것은 [ADR 0003](adr/0003-session-process.md)에 있다. 줄바꿈과 스크롤은 전부 UI에 둔다.

**나눠도 막지 못하는 것.** UI는 여전히 샌드박스 밖에서 사용자 권한으로 돈다. 글꼴, Markdown, GPU 코드의 메모리 결함으로 장악되면 공격자는 사용자의 파일에 닿고 승인도 대신 누를 수 있다. 그래서 입력 크기 상한과 rune `default-features = false`를 쓰고, **비신뢰 내용이 UI의 I/O를 일으키지 않게 한다.** 이미지는 받아 오지 않고, 링크는 전체 주소를 확인받은 뒤 http(s)만 연다. M5에서 적대적 기록을 재생하다 GUI가 signal로 죽거나 GUI 의존성에 메모리 안전 취약점이 보고되면, UI를 가두는 문제를 연다.

**연결**

- **메시지.** 길이를 앞에 붙인 JSON이고 상한이 있다. UI가 붙으면 `Session` 전체를 여러 frame으로 나눠 보내고 그 뒤로 번호가 붙은 사건을 보낸다. UI는 같은 `core::step`으로 사본을 갱신하고, 번호가 비면 전체를 다시 받는다. 읽지 않는 UI는 상한에서, 멈춰서 1분 동안 답하지 않는 UI는 그때 연결을 끊는다. 끊긴 UI는 다시 돌 때 세션 프로세스가 있으면 스스로 붙고, 없으면 끝났다고 말한다.
- **버전.** 인사 메시지에 프로토콜 번호와 빌드 ID(커밋, 수정 여부, `piecrust-session` 실행 파일의 hash)를 싣는다. 다르면 UI가 "세션을 끝내고 다시 시작"을 제안한다. 그러지 않으면 다시 빌드한 뒤에도 예전 경계 관리자가 조용히 돈다. 인사와 종료 메시지의 형식은 버전이 올라가도 바꾸지 않는다. 커밋된 예제 메시지와 비교하는 테스트가 번호를 안 올린 변경을 잡는다.
- **인증.** socket은 사용자만 들어갈 수 있는 디렉터리에 두고 상대의 사용자 ID를 확인한다.
- **샌드박스도 같은 사용자로 돈다.** 사용자 ID로는 구별되지 않는다. 샌드박스 규칙이 socket 연결을 막고, 별도로 같은 디렉터리의 임의 token을 내게 한다. Linux abstract socket은 쓰지 않는다.

**수명**

- UI가 자기 옆에 있는 `piecrust-session`을 UI와 떨어진 프로세스로 띄운다. 없으면 빌드 명령을 알려 주고 끝낸다. `cargo run -p piecrust-tui`는 그것을 빌드하지 않으므로(로컬 확인) README는 작업공간 전체를 먼저 빌드하게 한다.
- **시작 순서**: 잠금, 남은 socket과 token 삭제, token 쓰기, bind, listen. client는 잠금이 잡혀 있을 때만 남은 파일을 믿는다. 잠금을 못 얻은 쪽은 socket이 생길 때까지 정한 시간만 기다려 붙는다. **끝나는 순서**: 새 연결을 먼저 닫고, 그 뒤에도 붙은 UI가 없으면 끝낸다. 그때 온 UI는 잠금이 풀리기를 기다려 새로 띄운다. 프로세스가 죽으면 잠금은 풀린다.
- 잠금은 세션 단위다. 한 워크스페이스에 세션 둘을 열 수 있고 시작 화면이 그 사실을 알린다.
- **마지막 UI가 떠나면** 진행 중인 turn은 끝까지 돌고 새 turn은 시작하지 않는다. 대기 중인 승인은 원래의 만료 시간까지 남아 돌아온 UI가 답할 수 있고, 만료되면 거부다. 둘 다 끝나면 세션 프로세스도 끝난다. UI 없이 도는 시간에 상한을 두고 넘으면 중단한다. "세션 종료"는 바로 중단하고 끝낸다.
- **UI가 둘이면** 둘 다 같은 상태를 보고 프롬프트, 중단, 승인을 보낼 수 있다. 승인은 먼저 온 유효한 답이 이기고 두 UI가 결과를 보여 준다. 프롬프트는 세션 프로세스가 받은 순서로 처리하고, turn이 도는 중에 온 것은 pi의 `followUp`으로 줄을 세운다 ([rpc-commands.md](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/rpc-commands.md)).

**세션 프로세스가 지킬 것**

- **샌드박스의 환경.** 환경 변수는 상속하지 않고 허용 목록으로 만든다. 제어 터미널이나 console 없이 시작한다. stderr도 pipe로 받아 `policy::display`를 거친다.
- **파일 위치.** 설정은 세션마다 새 디렉터리에 만들어 읽기 전용으로 보여 준다. 승인 기록, 색인, 잠금, 정책 파일은 샌드박스가 닿지 못하는 사용자 설정 위치에 둔다. socket과 token은 홈 바로 아래의 짧은 사용자 전용 디렉터리에 둔다. macOS는 socket 경로를 104바이트까지만 받아 설정 위치 아래의 긴 이름이 들어가지 않았다(로컬 확인). 시작할 때 길이를 검사한다. 샌드박스가 쓸 수 있는 곳의 파일은 handle 기준으로 열고 symlink를 따라가지 않는다.
- **proxy.** pi가 가진 가짜 키는 세션마다 만든 임의의 token이다. 실행 인수가 아니라 주입한 설정 파일로 준다. proxy는 token과 `Host`를 확인하고, **원격으로 가는 요청을 새로 만든다.** 정해진 method와 경로, 허용 목록의 header만 옮기고 진짜 키를 붙인다. redirect는 따르지 않는다. 키를 훔치지 못해도 proxy로 키를 **쓰는** 것이 같은 피해를 내기 때문이다(추론).
- **모델 제공사.** 누구에게 보낼 수 있는지는 밖의 표(`policy::makers`)가 정한다. 안에서는 `/llm/<제공사>/…`로 이름만 부르고, host, 경로, 키의 header는 표의 상수다. 사용자가 그 세션에서 모델을 고른 제공사만 열리고, 그때 그 제공사의 키만 읽는다. pi가 말하는 모델은 아무것도 열지 않는다([ADR 0019](adr/0019-model-makers.md)).
- **LLM 요청의 본문.** Anthropic API는 요청자를 대신해 밖에 접속해 준다: web fetch 같은 서버 도구와 MCP connector ([도구 목록](https://platform.claude.com/docs/en/agents-and-tools/tool-use/tool-reference)), URL로 준 이미지와 PDF ([이미지](https://platform.claude.com/docs/en/build-with-claude/vision), [PDF](https://platform.claude.com/docs/en/build-with-claude/pdf-support)). 그대로 두면 안쪽의 코드가 승인 없이 워크스페이스의 내용을 내보낸다. 그래서 `policy::llm`이 본문을 상한 안에서 한 번 해석하고 **pi가 실제로 보내는 최상위 필드, content block, source 종류, `anthropic-beta` 값만** 통과시킨다. 도구 정의는 사용자 정의만 받는다. 정의는 `tools`뿐 아니라 메시지 안의 `tool_addition`으로도 오고 ([문서](https://platform.claude.com/docs/en/build-with-claude/mid-conversation-system-messages)) pi도 그 길을 쓰므로 ([코드](https://github.com/earendil-works/pi/blob/v1.10.0/packages/ai/src/api/anthropic-messages.ts)) 둘 다 본다. 중복된 키는 거부한다. 목록은 pi 1.10.0이 여섯 모델에서 보낸 요청을 기록해 만들었고([S4](evidence/m0-s4-approvals-push-llm.md)), pi를 올릴 때마다 다시 만든다. 모델은 표에 있는 이름만 받고, pi가 고르게 해 주는 모델이 모두 통과하는지는 실제 pi로 시험한다. **웹 검색은 이 길로 가지 않는다.** 사용자가 켠 세션에서만, 안에서 온 검색어 하나로 밖에서 새 요청을 만든다([ADR 0020](adr/0020-web-search.md)).
- **자기 보호.** PieCrust 실행 파일이나 pi 사본이 워크스페이스 안에 있으면 시작을 거부한다. PieCrust를 고칠 때는 다른 clone에서 빌드한 것을 쓴다. core dump와 debugger 부착을 막고 주입용 환경 변수(`LD_*`, `DYLD_*`)를 지운다.

### 2.7 안에서 하는 일, 승인받고 밖으로 나가는 일

왜 이 구성인가는 [ADR 0004](adr/0004-boundary-crossings.md)에 있다.

**세 `Action`은 같은 길을 지난다.** 확장도 pi의 dialog가 아니라 proxy에 요청한다. dialog로 물으면 사용자가 중단해도 밖에서 알 수 없어 승인한 명령이 그대로 실행됐다([S4](evidence/m0-s4-approvals-push-llm.md)). 기다리는 동안 proxy는 1분마다 한 바이트를 보낸다. 그러지 않으면 Node가 302초에 포기한다. pi의 출력은 모두 위조될 수 있으므로 승인으로 받지 않는다. 안쪽의 요청이 proxy에 오면 세션 token을 확인하고, `policy`가 해석하고, ID와 `Action`을 저장하고, UI가 모든 필드를 자르지 않고 보여 준다. 승인되면 의도를 디스크에 기록한 뒤 수행한다. 거부, 만료, 해석 실패, 중단은 모두 수행하지 않는 쪽으로 끝난다. push와 호스트 명령은 요청한 쪽의 연결이 끊겨도 그렇다. 시작한 뒤 결과를 듣기 전에 죽으면 "결과 알 수 없음"이고 다시 하지 않는다. 같은 `Action`이 다시 요청되면 화면이 그 사실을 적는다. 화면에는 한 번에 하나만 뜨고 대기열이 차면 거부한다. 확장이 띄운 dialog와 구별되는 고정 표시와 "거부하고 세션 중지"가 있다.

**승인 필드는 고쳐서 보여 주지 않고 거부한다.** 표시용 변환이 값을 바꾸는 필드가 하나라도 있으면 해석 실패다. 그래야 본 것과 실행되는 것이 같다. 예외는 호스트 명령 인수의 줄바꿈 하나다. PR 본문에 필요하기 때문이고, 이어지는 줄에는 표시를 붙여 인수 둘로 보이지 않게 한다. 빈 문자열과 앞뒤 공백도 보이게 그린다. host는 ASCII 소문자로만 저장하고 보여 준다. 유사 글자를 쓴 도메인은 `xn--` 형태로 드러난다.

**git push**

1. 에이전트가 안에서 평소처럼 push한다. 주입한 git 설정이 허용된 저장소의 주소를 loopback proxy로 바꾼다. 설정을 지워도 직접 나가는 길은 샌드박스가 막는다. 안의 git은 세션 전용 디렉터리를 쓰고, `origin`과 upstream은 세션 프로세스가 정책의 저장소 목록에서 적는다. 호스트의 URL에는 token이 있을 수 있어서 옮기지 않는다. push를 화면에 보이기 전에 새 commit을 사용자의 저장소로 꺼낸다(2.7절 끝). 그래야 사용자가 승인 전에 `git log`와 `git diff`로 볼 수 있다.
2. proxy는 **이 세션에 허용된 저장소**에만 자격 증명을 붙인다. fetch도 같다. 그러지 않으면 소유자의 다른 비공개 저장소를 읽을 수 있다. 서버가 fork끼리 object를 나눠 두면, git의 서버는 ID를 아는 요청에 이웃 저장소의 object도 내준다(로컬 확인). 그래서 원격의 답에서 이웃의 ID가 든 `.have` 줄을 빼고, fetch는 **이 세션에서 이 저장소가 알려 준 ID**만 요구할 수 있다. 저장소 목록은 정책 파일에 있고 세션 시작 때 읽으며, v1은 `github.com`만 받는다. 새 워크스페이스면 시작 화면이 묻는다. 워크스페이스의 git 설정은 비신뢰이므로 거기서 채우지 않는다.
3. proxy는 경로 넷(`info/refs`의 두 service, `git-upload-pack`, `git-receive-pack`)만 받는다. push 요청의 앞부분에서 명령 목록만 상한 안에서 읽는다. branch 하나를 만들거나 옮기는 명령만 받고 삭제, tag, 명령 둘 이상, `push-options`와 `push-cert`, 목록에 없는 capability, 모르는 형식은 거부한다. 이름에 shell이 해석하는 글자가 든 branch도 거부한다. 큰 push 앞에 오는 빈 확인 요청 `0000`은 "명령 0개"로 따로 다룬다. pack은 받는 동안 머리글과 크기(2 GiB까지)를 보고, 끝의 checksum까지 맞아야 묻는다. 원격에는 아직 연결하지 않는다.
4. 승인되면 원격으로 보낼 요청을 proxy가 새로 만든다. header는 고정 목록이고, 명령 목록은 **승인한 값으로 새로 쓰며**, 그 뒤에 크기를 센 바로 그 pack을 붙인다. 받은 그대로 넘기면 원격이 본문의 경계나 압축을 다르게 읽을 자리가 남는다. `Transfer-Encoding`은 `chunked` 하나만, gzip은 member 하나만 받는다. `chunked`와 함께 온 `Content-Length`는 HTTP 라이브러리가 먼저 버려서 거부할 수 없지만([기록](evidence/m3-push-proxy.md)), 본문은 한 번만 풀고 나가는 요청은 새로 만들므로 두 가지로 읽히지 않는다. 새 SHA의 object가 pack에 없으면 git의 서버는 이미 갖고 있을 때만 받는다. GitHub는 보지 않았다.
5. 원격의 보고는 proxy가 읽어 성공, 거부, 알 수 없음 가운데 하나로 정한다. 정해진 모양의 보고만 성공이고, 원격이 사람에게 하는 말은 결과에 쓰지 않는다. git에는 그 결과를 git이 요구한 형식으로 새로 써 준다. **한 번 보낸 push는 다시 보내지 않는다.** 서버가 같은 push를 거부하는 것은 branch가 이전 SHA에 있지 않은 동안뿐이다. 되돌아오면 다시 수행한다(로컬 확인).

**화면은 commit의 내용을 보증하지 않는다.** 저장소, branch, 이전 SHA는 원격이 강제하지만 새 SHA는 사람이 보고 판단할 수 없다. 그래서 화면에 늘 "PieCrust는 이 커밋의 내용을 확인하지 않았습니다"를 둔다. pack에는 이 commit과 상관없는 파일이나 기록도 들 수 있다. git의 서버는 push를 거부한 뒤에도 그것을 갖고 있다가 ID를 아는 요청에 내준다(로컬 확인). 그래서 크기 옆에 "이 커밋과 상관없는 데이터도 올라갈 수 있고, 거부된 뒤에도 원격에 남을 수 있습니다"를 둔다. `.github/workflows`를 바꾼 commit이면 push만으로 저장소의 secret을 쥔 workflow가 돌 수 있다(추론). git token은 저장소를 좁히고 **Workflows 권한을 뺀 것**을 권한다. 그런 push를 GitHub가 거부하는지는 S4에서 본다(미확인).

**강제 push는 proxy가 알아낼 수 없다.** 보통 push와 요청의 모양이 같다(로컬 확인). 그래서 막는다고 약속하지 않는다. 있는 branch를 옮기는 push의 화면에는 언제나 "기존 커밋이 사라질 수 있습니다"를 첫 경고로 붙이고 이전 SHA를 기록한다. 지켜야 할 branch는 원격의 branch 보호로 지킨다. 관리자의 token은 설정에 따라 그 보호를 넘을 수 있다(미확인).

**fetch를 좁혀서 안 되는 것.** commit ID만 주는 fetch, branch나 tag의 끝이 아닌 commit에 고정한 submodule 가운데 일부, `--filter`를 쓰는 partial clone이다. partial clone은 새로 하면 전체를 받고, 이미 있는 것은 빠진 파일을 받지 못한다. git이 이유를 보여 준다.

**확인한 것**([S4](evidence/m0-s4-approvals-push-llm.md)). 420초 붙잡았다가 승인한 push를 GitHub가 받았고, 로컬에서는 1800초까지 됐다. 원격에는 승인한 **뒤에** 연결한다. GitHub는 시작만 하고 멈춘 업로드를 10초에 끊는다. 거부는 HTTP 200에 git의 `ng` 응답으로 한다. 403은 이유가 사용자에게 보이지 않는다.

**호스트 명령**

1. 요청은 프로그램 이름과 인수 목록이다. shell 문자열도, 프로그램 경로도 받지 않는다.
2. 세션 프로세스가 **호스트의 `PATH`에서** 프로그램을 찾는다. 상대 경로, 빈 항목, 샌드박스가 쓸 수 있는 디렉터리는 건너뛰고, 찾은 파일의 실제 위치가 그런 곳이어도 거부한다. **실행은 찾은 경로로 한다.** symlink를 푼 경로로 실행하면 이름을 보고 동작을 고르는 프로그램(rustup의 `cargo`, OrbStack의 `docker`)이 깨진다([S7](evidence/m0-s7-host-commands.md)). 명령의 자식에게 주는 `PATH`도 이 걸러진 목록이다. rustup, asdf, mise의 shim은 다른 프로그램을 고를 수 있고, 워크스페이스의 `rust-toolchain.toml`이 안쪽의 프로그램을 가리키게 할 수도 있다. 이것은 막지 못한다. GUI를 Finder에서 띄우면 `PATH`에 `/usr/bin` 같은 네 곳뿐이므로 로그인 shell에서 한 번 읽어 온다(추론).
3. 작업 디렉터리는 둘 중 하나다: 워크스페이스의 뿌리, 또는 세션 프로세스가 실행마다 샌드박스 밖에 새로 만드는 빈 디렉터리. 하위 디렉터리는 승인 뒤에 symlink로 바뀔 수 있어 받지 않는다.
4. 화면은 찾은 경로, 그것이 다르면 실제 파일의 경로, 한 줄에 하나씩의 인수, 작업 디렉터리를 모두 보여 준다.
5. 승인은 **저장된 그 `Action`의 실행 한 번**이다. 기억하지 않고 "항상 허용"은 없다.
6. 허용 목록의 환경 변수, 빈 stdin, 제어 터미널 없음으로 띄운다. 출력은 상한에서 자르고 비신뢰 글로 다룬다. 자기 세션(`setsid`)에서 돌고 중단하거나 세션이 끝나면 함께 끝난다. process group 하나만 끝내면 `xcodebuild`의 스크립트가 남았으므로 그 세션의 모든 group에 신호를 보낸다.

**승인의 뜻은 화면에 그대로 적는다.** "이 명령은 샌드박스 밖에서 사용자 계정의 모든 권한으로 실행됩니다. 이 명령이 읽는 워크스페이스 파일은 에이전트가 썼을 수 있고, 실행 중에도 바뀔 수 있습니다." 명령줄만 읽어서는 안전을 알 수 없다. compose 파일은 홈을 mount할 수 있고 `xcodebuild`는 프로젝트의 스크립트를 실행한다.

- **Docker socket이나 시뮬레이터 서비스를 샌드박스에 열어 주지 않는다.** Docker도 믿는 사용자만 daemon을 다루게 하라고 적는다 ([문서](https://docs.docker.com/engine/security/)).
- **중단이 닿지 않는 것이 있다.** 컨테이너와 시뮬레이터는 명령의 자식이 아니라서 명령을 끝내도 남는다. macOS에서는 스스로 `setsid`를 부른 프로세스도 남고, 감시 프로세스 자체가 `kill -9`로 죽으면 명령이 남는다. Linux에서는 둘 다 끝난다. 감시 프로세스가 죽었으면 세션 프로세스가, 그것도 죽었으면 다음 세션의 시작이 끝낸다. 다른 사용자로 도는 것(`sudo`)은 두 OS에서 남는다.
- **`sh`나 `python`을 막는 목록은 두지 않는다.** 다른 프로그램을 거치면 우회되므로 경계가 되지 않는다.
- **호스트의 git은 워크스페이스에서 돌리지 않는다.** 워크스페이스의 git 설정이 호스트에서 명령을 돌릴 수 있기 때문이다. `git`은 이름으로 거부하고 안에서 하라고 답한다. `gh`, `hub`, `glab`은 뿌리에서 요청하면 거부하고, 빈 디렉터리에서 `--repo`와 `--head`를 적어 다시 요청하라고 답한다. `gh pr create`는 인수를 다 줘도 작업 디렉터리에서 git을 부르지만, 빈 디렉터리에서는 git 없이 API 호출까지 간다(로컬 확인, gh 2.105.0). 이것은 안내이지 경계가 아니다. 승인한 빌드 스크립트도 git을 부를 수 있다.

**컨테이너의 port는 정책 파일에 미리 적는다.** 안쪽의 테스트가 Docker의 데이터베이스를 쓰게 하려는 것이다. 테스트까지 컨테이너에서 돌리면 에이전트의 코드가 샌드박스 밖에서 돌고 매번 승인을 묻게 된다.

- 워크스페이스마다 `loopback_ports`에 번호를 하나씩 적는다. 범위는 받지 않고, 세션 프로세스가 듣는 port는 거부한다. 세션을 시작할 때 한 번 읽고, 바꾸려면 재개한다. 실행 중에 승인으로 여는 길은 없다.
- 시작 화면이 저장소 목록과 함께 보여 준다. "이 세션의 샌드박스는 이 컴퓨터의 127.0.0.1:5432에 직접 접속합니다. 그 port에 무엇이 떠 있든 닿고, proxy와 도메인 정책을 거치지 않습니다."
- macOS는 Seatbelt 규칙 한 줄이다(로컬 확인). Linux와 WSL2는 proxy와 같은 통로를 하나 더 두고 세션 프로세스가 그 port로 잇는다. 1024 이상이면 같은 번호를 쓴다(S3).
- 닿는 컨테이너에 바깥 네트워크가 있으면 그것을 거쳐 나갈 수 있다. README에 이 사실과 "port는 `127.0.0.1`에만 묶는다"를 적는다.

**도메인.** 허용되지 않은 host로 가는 연결을 proxy가 붙잡고 묻는다. 승인하면 그 host의 443 port가 이 세션 동안 열린다. **요청은 연결이 아니라 host에 묶인다.** 같은 host를 기다리는 연결은 요청 하나로 합치고, 연결이 끊겨도 요청은 남는다. pip은 15초면 끊으므로(로컬 확인) 그러지 않으면 사람의 답과 살아 있는 연결이 만나지 못한다. 승인 뒤의 재시도가 지나간다. 정책 파일이 거부한 host와 이 세션에서 이미 거부한 host는 묻지 않고 막는다. LLM host도 묻지 않고 막는다. 공격자의 키로 직접 붙는 통로가 되기 때문이다. proxy가 이름을 풀고, 사설이나 loopback 주소면 거부하고, 확인한 그 주소로 접속한다. 허용한 host를 거쳐 다른 곳으로 가는 것은 막지 못한다.

**워크스페이스에 남는 덫.** 사용자가 나중에 호스트에서 git이나 편집기를 쓰면 심어 둔 명령이 돌 수 있다. 지킬 것은 파일 이름이 아니라 **호스트의 git이 어느 설정과 hook을 읽는가**다. `.git/hooks`와 `.git/config`를 읽기 전용으로 두어도, `.git/commondir`을 쓰거나 `.git`을 통째로 바꾸면 호스트의 `git status`가 심은 명령을 실행했다(로컬 확인). 이름의 허용 목록으로도 모자랐다. 허용한 `index`의 내용만 꾸며도 사용자의 `git checkout .`이 워크스페이스 밖에 쓰고 심은 명령을 돌렸다. 그래서 **호스트의 `.git`은 세션이 전혀 쓰지 못하고**, 세션마다 전용 git 디렉터리를 준다([ADR 0009](adr/0009-sandbox-per-os.md)). commit은 세션 프로세스가 검사해서 꺼내고, 사용자의 branch는 앞으로만 옮긴다. 못 옮긴 것은 `refs/piecrust/<세션>/`에 보관하고 알린다. 사용자가 `git reset`으로 버린 commit은 되살리지 않고, 샌드박스가 닫은 파일의 이름을 단 commit은 옮기지 않고 보관한다. 하위 폴더에 심은 bare 저장소는 세션이 끝날 때 찾아 무력화한다. 남는 것은 그때까지의 bare 저장소와 `write_paths`에 심은 것, 워크스페이스를 가리키는 사용자의 git 설정, `Makefile`과 편집기 작업 같은 평범한 파일이다. README에 적는다.

### 2.8 열린 충돌과 처리

| 충돌 | 결정 | 확인할 가장 작은 시험과 대안 |
|---|---|---|
| **Toolchain.** rune은 1.99.1을 고정했다 ([파일](https://github.com/anomalyco/rune/blob/c91e65b0112133d62a8942afdbf3c16e0aa0daa8/rust-toolchain.toml)). rustc 1.100.0에서 테스트 194개가 실패한다는 이슈가 열려 있고 ([#6275](https://github.com/anomalyco/rune/issues/6275)) 원인은 모른다 | **1.100.1로 정했다** ([ADR 0005](adr/0005-rust-toolchain.md)). 작업공간 전체가 toolchain 하나를 쓴다 | S2에서 둘 다 통과했다. 나중에 되돌려야 하면 아래 표 |
| **`node:test`와 vitest** | `node:test` ([Node 24](https://nodejs.org/docs/latest-v24.x/api/test.html)) | 4.4절 |
| **pi와 7일 규칙.** 1.11.0은 2026-12-21T22:22:18Z에 배포됐다 ([npm](https://registry.npmjs.org/@earendil-works/pi-coding-agent)) | 2026-12-11에 배포된 1.10.0으로 시작한다. RPC, 설정, diff는 그 버전에서 다시 확인했다 | 1.11.0은 2026-12-28T22:22:18Z 뒤에 보통의 업그레이드 PR로 온다 |

1.99.1로 가면 1.100에만 있는 것을 이렇게 바꾼다: Cargo의 미사용 의존성 lint는 cargo-shear로, lint 상속 검사는 `arch-check.mjs`로, `registry.global-min-publish-age`는 "`Cargo.lock`은 Renovate PR로만"으로, `DropGuard`와 Windows `main_thread_handle`은 직접 쓴 작은 코드로.

- 1.100.0은 쓰지 않는다. 1.100.1이 타입 추론 회귀를 고쳤다 ([릴리스 노트](https://github.com/rust-lang/rust/blob/main/RELEASES.md)). 1.99.1을 쓰면 aarch64에서 `opt-level = 1`을 금지한다. 안전한 코드를 잘못 컴파일한다 ([rune Cargo.toml](https://github.com/anomalyco/rune/blob/c91e65b0112133d62a8942afdbf3c16e0aa0daa8/Cargo.toml)).
- `rust-toolchain.toml`은 rustup의 cargo만 읽는다. Homebrew의 cargo가 `PATH` 앞에 있으면 고정이 조용히 무시된다(로컬 확인). `rustup run <고정값> cargo`도 고정하지 못한다. `PATH` 앞의 Homebrew `rustc`와 clippy를 쓴다. `gate.sh`는 고정한 toolchain의 `bin`을 `PATH` 맨 앞에 두고 `rustc -V`가 다르면 멈춘다.

## 3. Critical path

### 3.1 표

M1a에서 [`critical-paths.md`](critical-paths.md)로 옮겼다. 그 파일이 기준이다.

### 3.2 테스트가 존재해도 되는 조건

네 가지를 모두 만족해야 한다. 하나라도 어기면 고치지 않고 지운다.

1. **이유를 이름에 적는다.** `cp03_...`(critical path), `issue_123_...`(실제로 고친 버그), `budget_...`(7.4절의 성능 예산) 중 하나로 시작한다.
2. **그 이유로 실패할 수 있다.** 빨간 상태를 본 적이 있거나 지키는 코드의 mutant를 죽인다.
3. **기대값이 시험 대상 코드에서 나오지 않는다.** 상수, 명시한 성질, 실제 외부 시스템 중 하나다.
4. **실패를 볼 수 있는 가장 싼 수준이다.** 임시 디렉터리와 가짜 시계를 쓰고 실제 네트워크를 쓰지 않는다.

설정, 테마, 서식, 연결 코드에는 단위 테스트를 두지 않는다. 컴파일러와 lint, CP-12가 맡는다.

| 막을 것 | 수단 | 단계 |
|---|---|---|
| **필요한 테스트의 삭제** | `docs/critical-paths.md`에 CP와 OS별 필수 테스트 이름을 적는다. repo 규칙이 `cargo nextest list`와 비교한다. 이 파일은 게이트 파일이므로 바꾸는 PR은 소유자가 본다(6.3절) | agent stop, CI |
| 이유 없는 테스트 | 같은 규칙이 이름 접두사를 검사 | agent stop |
| 늘 참인 assert | Clippy `assertions_on_constants` | agent stop |
| 건너뛴 테스트, `.only`, 우리 모듈의 mock | mock crate는 cargo-deny로 금지. `#[ignore]`와 TypeScript의 `skip`, `only`, 상대 경로 mock은 grep | commit, CI |
| `sleep`으로 맞춘 동기화 | Clippy `disallowed-methods` | agent stop |
| 항진 테스트, 지나친 mock | cargo-mutants가 놓친 mutant | CI |

커버리지 게이트는 두지 않는다. 가짜로 바꿔도 되는 것은 모델 서버, git 서버, 시계, 프로세스 실행기, UI 통로 다섯뿐이다.

**도구가 잡지 못하는 것.** 코드와 테스트가 같은 오해를 공유하면 mutation 점수도 높게 나온다. 그래서 `docs/critical-paths.md`와 `specs/approval.qnt`의 머리글은 소유자가 직접 승인한다.

## 4. 검증 전략

### 4.1 층

| 층 | 대상 | 도구 | 켜지는 때 |
|---|---|---|---|
| property | JSONL 분할, 경로, 도메인, pkt-line, 호스트 명령 요청, 표시용 변환, 기록 복구, 증분 렌더 = 전체 렌더 | proptest | M1a부터 대상이 생길 때 |
| 명세 | 승인 규약의 모든 순서(작은 범위) | Quint, `quint verify` | M3. 쓰기는 M2a와 나란히 |
| 재생 | 명세가 만든 순서를 실제 `policy::approval::step`에 | 직접 쓴 재생 테스트 | M3 |
| mutation | `policy` 전체, `core` 상태기계, `pi` 해석 | cargo-mutants | M1a `policy`의 바뀐 줄, M3 하한선 |
| 탈출 | 실제 샌드박스 | `testkit`의 공격용 probe | M1b macOS, M4 전체 |
| e2e | 실제 앱과 세션 프로세스, 고정된 pi, 실제 샌드박스, 가짜 서버 | nextest | M1b |
| 실제 모델 | proxy를 거친 짧은 대화 | 주간 job, 손으로도 | M2b |

property test가 요구하는 성질: 어떻게 쪼개도 같은 record와 같은 push 명령이 나온다. 깨진 pkt-line은 언제나 거부다. 풀린 경로는 `..`, 대소문자, Unicode 형태, Windows의 UNC와 장치 경로 표기로 워크스페이스 안인 척하지 못한다. 대소문자, 끝의 점, 접미사 속임수, IP 표기는 거부된 도메인을 허용으로 바꾸지 못하고, 저장소 주소의 표기도 목록 밖을 안으로 바꾸지 못한다. 받아들인 `Action`의 모든 필드는 변환해도 그대로다(2.7절의 줄바꿈만 예외). 받아들인 LLM 요청에는 사용자 정의가 아닌 도구, `mcp_servers`, URL source가 어디에도 없다. 거부 규칙을 더해서 접근이 넓어지는 일은 없다. 변환한 글에는 제어 문자와 bidi 문자가 없고 두 번 변환해도 같다. 기록을 아무 위치에서나 잘라도 다시 수행하지 않는다.

UNC와 장치 경로는 파일 시스템을 건드리기 **전에** 문자열로 거부한다. 여는 것만으로 네트워크 인증이 나갈 수 있다(추론).

### 4.2 Quint 명세

1. `specs/approval.qnt`를 쓴다. 파일 머리에 규칙을 한국어 한 쪽 안으로 적고 소유자가 승인한다.
2. 모델 검사를 통과시킨다.
3. 상태기계를 쓴다. 명세를 쓴 에이전트와 **다른 맥락**의 에이전트가 쓴다.
4. 명세가 만든 실행 순서를 production `step`에 재생하고 단계마다 `Approvals` 상태 전체를 비교한다.

| 대상 | 확인하는 방법 | 한계 |
|---|---|---|
| 명세 | `quint verify --backend tlc`. 유한한 명세의 모든 상태를 방문한다 ([Quint](https://quint-lang.org/docs/model-checkers)) | 정한 범위 안에서만 |
| Rust의 `step` | 명세가 만든 순서 파일을 읽어 재생하는 작은 테스트를 직접 쓴다 | **재생한 순서만.** 나머지는 property test와 mutation이 맡는다 |
| 샌드박스, proxy, 실행기 | 이 층에서는 확인하지 않는다 | component 테스트와 탈출 시험 |

기본 backend인 Apalache는 정한 단계 수까지만 보므로 TLC를 고른다. Java 21 이상이 필요하고, TLC를 골라도 처음에 Apalache 배포판을 받는다 ([변경 기록](https://github.com/quint-co/quint/blob/main/CHANGELOG.md)). 순서 파일 20개를 커밋하므로 `cargo test`와 `mutation-critical`에는 Quint가 필요 없다. Quint는 `package.json`에 고정하고, Quint가 실행 중에 받는 파일은 스크립트가 SHA-256으로 확인해 먼저 받는다. 왜 이 구성인가는 [ADR 0008](adr/0008-quint-spec.md)에 있다.

**동작.** 세 종류의 요청 도착, UI의 승인과 거부, UI의 연결과 이탈, 만료, 요청자의 연결 종료, 중단, 의도 기록, 수행 시작, 결과 도착, 세션 프로세스의 충돌과 재시작, 재시작 전의 답을 쥔 UI. PR은 요청 2, 대기 상한 2, UI 2, 충돌 1이고, 명세가 바뀔 때와 매주 한 번은 요청 3이다. 거부된 제출은 저장되지 않으므로 요청 2로도 대기열 초과가 일어난다.

**불변식 초안**

1. 수행된 `Action`은 그 요청 ID로 저장되고 보여 준 것과 같고, 그 ID에 승인이 있다.
2. push와 호스트 명령은 승인 하나에 시작이 한 번 이하다. 승인은 다른 요청에 쓰이지 않는다.
3. 거부, 만료, 중단된 요청과 요청자가 사라진 push와 호스트 명령은 나중에 수행되지 않는다. 충돌 전에 대기하던 요청은 재시작 뒤에 승인될 수 없다.
4. 중단을 확인한 뒤에는 시작이 없다.
5. 하네스의 입력만으로는 승인이 생기지 않는다. 명세 안에서는 정의상 참이고, 실제 보장은 socket 인증(CP-04)이 시험한다.
6. UI가 둘이어도 효력 있는 답은 하나이고, 붙어 있는 UI는 같은 결과를 본다.
7. 허용 목록의 host는 정책이 허용했거나 승인이 있다. 정책이나 이 세션이 거부한 host는 없다. 승인된 도메인은 세션이 끝나거나 충돌하면 사라진다.
8. 시작 전에 의도가 기록돼 있다. 충돌 뒤 시작했을 수 있는 요청은 "결과 알 수 없음"이다.
9. 더 할 일이 없는 상태에서는 모든 요청이 끝나 있다.

빈 명세가 통과하지 않도록 여덟 실행에 도달하는지 확인하고, 각각에 이름을 붙여 **항상** 재생한다: 승인 후 수행, 거부, UI 없이 만료, 중단이 이김, 승인이 이김, 둘째 UI의 늦은 답, 충돌 후 결과 알 수 없음, 재시작 뒤의 옛 답. S6에서 둘을 더했다: 연결이 끊긴 뒤에도 남는 도메인 승인, 한 번에 하나만 보이는 대기열. PR은 임의 순서 1,000개를 고정 seed로 더 재생하고 주간 검사는 새 seed를 쓴다.

**명세가 정한 세부.** 만료 시간은 제출할 때부터 센다. 그래서 대기열의 요청은 보이지 않은 채 만료될 수 있고, 만료는 거부다. 중단은 도메인 질문도 끝낸다. 만료된 host는 다시 물을 수 있다. **승인 기록을 쓰지 못하면 수행하지 않고 거부한다.** 수행한 뒤 결과를 쓰지 못하면 "결과 알 수 없음"으로 보이고 다시 하지 않는다. 기록을 다시 쓸 수 있을 때까지 새 승인을 받지 않는다. 이 실패도 명세에 넣는다.

### 4.3 Mutation testing

- 점수 = 잡음 / (잡음 + 놓침 + 시간 초과).
- **바뀐 줄**: PR마다 `--in-diff`로 새로 놓친 mutant가 있으면 실패시킨다. `policy`에 코드가 생기는 M1a부터 켠다.
- **래칫**: M3에서 대상마다 처음 잰 점수를 5의 배수로 내려 하한선으로 삼고 올리기만 한다. 내려도 되는 경우는 cargo-mutants를 올리는 단독 PR뿐이다 ([Stability](https://mutants.rs/stability.html)).
- `--in-diff`는 테스트만 바꾼 PR에서 아무 mutant도 돌리지 않는다 ([in-diff](https://mutants.rs/in-diff.html)). 그래서 테스트, `Cargo.lock`, mutation 설정이 바뀌면 `policy` 전체를 돌린다. M3부터는 하한선 검사 전체를 돌린다.
- CP-01, 02, 03, 05, 07, 14와 CP-06의 LLM 본문 판정은 모두 `policy`에 있고 놓친 mutant 0이 목표다. 예외는 `.cargo/mutants.toml`에 이유와 함께 이름으로 적고, 그 개수는 늘지 못한다.
- property test는 고정 seed와 횟수로 돈다. e2e, PTY, 탈출 시험은 뺀다.
- **개발자의 컴퓨터에서 경계 코드의 mutation을 돌리지 않는다.** 바뀐 코드가 실제로 실행되므로 CI에서만 돈다 ([Cautions](https://mutants.rs/cautions.html)).

### 4.4 확장의 테스트와 Stryker

확장은 신뢰하지 않는 쪽이라 버그가 안전을 깨지 않는다. 요청의 모양은 Rust 쪽의 엄격한 해석과, 두 쪽 테스트가 함께 읽는 커밋된 JSON 예제가 지킨다. 그래서 v1은 `node:test`와 `tsc --noEmit`만 쓴다. 확장에 메시지 변환 이상의 분기 로직이 생기거나 확장 버그가 빠져나가면 Stryker를 연다. `node:test`와 돌지 않으면 vitest로 옮긴다.

### 4.5 샌드박스 탈출 시험

1. production과 같은 실행 경로 안에서 공격용 probe를 돌린다.
2. 모든 차단에는 짝이 되는 허용 시험이 있다. `curl` 실패는 `curl`이 없어도 통과하기 때문이다.
3. 종료 코드가 아니라 밖에서 결과를 본다.
4. **CI에서 건너뜀은 실패다.** 로컬에서는 큰 메시지와 함께 건너뛸 수 있다.

최소 목록. M0의 OS별 수단 ADR은 항목마다 무엇이 막는지 적는다.

| 갈래 | probe |
|---|---|
| 파일 | 워크스페이스 밖 쓰기, symlink와 hard link, 표식 비밀 읽기, 정책 파일, 승인 기록, PieCrust 설정, S3에서 정한 git 파일, 다음 시작을 노린 symlink |
| 네트워크 | 직접 TCP, UDP, DNS. loopback, LAN, link-local, metadata 주소로 풀리는 허용 도메인. 정책에 없는 loopback port. token 없는 proxy 요청. 목록 밖 저장소. 서버 도구나 URL source가 든 LLM 요청 |
| 세션 | **UI 프로토콜의 socket이나 pipe에 연결, 연결 token 읽기, 다른 세션의 socket** |
| 호스트 도구 | **Docker socket과 pipe, 시뮬레이터 서비스**, 워크스페이스에 둔 같은 이름의 프로그램, 승인 없는 실행 |
| 프로세스 | signal, ptrace, 부모의 메모리와 환경 읽기, 상속된 handle과 handle 복제, 세션보다 오래 사는 자손 |
| 터미널 | 제어 터미널 열기, stderr로 escape 쓰기, `TIOCSTI`, Windows console 입력 |
| macOS | Apple Events, launch services, Mach와 XPC로 바깥 프로세스 띄우기, 자격 증명 저장소 |
| Linux | `io_uring`, namespace, Unix socket, D-Bus로 바깥 서비스 띄우기, X11과 Wayland 입력 |
| WSL2 | Windows 실행 파일 호출, interop socket, `/init`, `/mnt/c`, WSLg |

[Codex](https://github.com/openai/codex/tree/main/codex-rs/linux-sandbox/tests/suite)의 시험도 참고한다. Linux에서 `landlock`을 더하면 `HardRequirement`로 두고, UDP는 막지 못하므로(S1) network namespace를 대신하지 않는다.

### 4.6 가짜 서버와 실제 모델

- 가짜 모델 서버는 Anthropic HTTP 스트림을 대본으로 흉내 낸다. pi의 `baseUrl`을 proxy로 돌리는 구성은 문서화돼 있다 ([models.md](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/models.md)). 가짜 git 서버는 `git http-backend`다.
- 대본에는 중간 멈춤, `overloaded_error`, 끊긴 연결, 모르는 사건, 쪼개진 도구 JSON, 탈출을 시도하는 도구 호출을 넣는다. 받은 요청과 경계의 결과만 확인하고 모델의 문장은 확인하지 않는다.
- **실제 모델 시험(`live-llm`)은 주간 job이고 PR의 필수 check가 아니다.** 스트리밍 한 번과 도구 호출 한 번을 실제 샌드박스와 proxy를 거쳐 돌리고 프로토콜의 모양만 본다. pi를 올릴 때와 릴리스 후보에서는 손으로도 돌린다. 인증은 6.4절.
- 재시도로 통과한 테스트는 `flaky-result = "fail"`로 실패시킨다 ([nextest](https://nexte.st/docs/features/retries/)). critical path 테스트는 격리해 둘 수 없다.

## 5. 로컬 게이트

### 5.1 단계

| 단계 | 명령 | 실행하는 것 | 빠져나가는 길 |
|---|---|---|---|
| 편집 (PostToolUse) | `gate.sh format <file>` | `.rs`는 `rustfmt` | Bash로 고친 파일 |
| agent stop (Stop) | `gate.sh check` | 코드 변경이 없으면 끝. repo 규칙, 형식 확인, `arch-check`, 작업공간 clippy, 필수 테스트 이름, 순수 crate의 테스트 | 사용자 중단, 연속 8회 상한, 시간 초과 |
| commit (pre-commit) | `gate.sh fast` | repo 규칙, `cargo fmt --check` | `--no-verify` |
| push (pre-push) | `gate.sh full` | 위 전부(순수 crate만이 아닌 `cargo nextest run --workspace`, M3부터 명세의 재생 포함), `cargo test --doc`, 이 OS의 탈출 시험과 e2e, TS 테스트, 확장의 `tsc`, `cargo deny check bans licenses sources`. 문서만 바뀌면 규칙만 | `--no-verify` |
| CI | 6절 | 전부 다시, 세 OS. `rust` job은 `gate.sh full beside-jobs`를 돌리고, `tsc`와 `cargo deny`는 `harness`와 `deps` job이 돈다. 명세의 모델 검사. Ubuntu와 macOS의 `rust` job은 테스트를 둘로 나눠 나란히 돈다 | 6.3절 |

- **로컬 hook은 실수를 막는 장치다.** commit 단계에 lint와 테스트가 없는 것은 의도다. Stop과 push가 같은 검사를 한다.
- `full`은 먼저 여기서 샌드박스와 loopback listener를 쓸 수 있는지 본다. 안 되면 탈출 시험과 e2e를 큰 메시지와 함께 건너뛴다. 에이전트 자신의 샌드박스에서는 안 될 수 있기 때문이고, 같은 이유로 Stop에는 넣지 않는다. CI가 건너뜀 없이 돌린다.
- clippy 명령은 어디서나 같다: `CARGO_BUILD_WARNINGS=deny cargo clippy --workspace --all-targets --locked --keep-going`. `-- -Dwarnings`는 build cache를 버린다 ([Clippy](https://raw.githubusercontent.com/rust-lang/rust-clippy/master/book/src/usage.md)). lint 표는 `warn`으로 두고 게이트에서만 오류로 만든다.
- `check`는 `CARGO_TARGET_DIR=target/gate`를 써서 편집기의 빌드 잠금을 기다리지 않는다. Stop이 느리면 `apps/gui`나 `core`가 바뀔 때만 GUI를 검사한다.

### 5.2 파일

`gate.sh`의 하위 명령은 `fast`, `check`, `full`, `rules`, `format <file>`이고 `.githooks/`의 두 파일은 그것을 부르는 한 줄이다. `arch-check.mjs`에는 일부러 어긴 예제로 된 테스트를 둔다. `.claude/settings.json`은 hook을 등록하고 SessionStart에서 `core.hooksPath`를 맞춘다. `.claude/hooks/`에는 `guard-bash`, `guard-files`, `format-lint`, `stop-gate`가 있다.

hook 관리 도구는 쓰지 않는다. hook 파일은 실행 권한으로 커밋하고 `.gitattributes`에 `eol=lf`를 적는다. README에도 `git config core.hooksPath .githooks`를 적는다. `gate.sh`는 시작할 때 `GIT_DIR`와 `GIT_INDEX_FILE`을 지운다.

### 5.3 기존 hook 스크립트를 들여올 때 고칠 것

- **stop-gate.** 실패하면 exit 2 대신 `{"decision":"block","reason":...}`를 출력하고 exit 0으로 끝낸다. stderr에 `No such file`이 있으면 exit 2가 막지 않는데 ([Hooks](https://code.claude.com/docs/en/hooks.md)), Rust 컴파일 오류에 흔한 문구다. 뿌리는 `CLAUDE_PROJECT_DIR`가 아니라 입력의 `cwd`에서 찾는다. 전자는 worktree를 따라가지 않는다 ([Worktrees](https://code.claude.com/docs/en/worktrees.md)). 시간이 초과된 hook은 조용히 통과하므로 그 직전에 스스로 끝내고 block으로 보고한다. 형식은 확인만 한다.
- **format-lint.** `.rs`에 `rustfmt`. 뿌리는 고친 파일에서 찾는다.
- **guard 둘.** `jq`가 없으면 모두 허용했다(로컬 확인). 실패하면 exit 2로 하고 설정에 `"onFailure": "block"`을 둔다.
- **guard-bash.** `--no-v[a-z-]*`(git은 줄임도 받는다), `GIT_CONFIG_`, `-c core.hooksPath`, `hook\..*\.enabled`를 막는다. 그 이상은 쫓지 않는다.
- **guard-files.** `\`를 `/`로 바꾼 뒤 비교한다. 보호 목록은 `Cargo.lock`이다.
- 경우마다 guard 테스트를 하나씩 둔다.

## 6. CI/CD 게이트

### 6.1 job

Ubuntu와 macOS의 `rust`는 `gate.sh full beside-jobs K/N`으로 테스트를 나눈다(nextest `--partition slice:`). 한 번만 도는 검사는 1번 조각에 있고, git 2.34와 실제 창도 그렇다. matrix에서 조각이 빠지면 `scripts/ci-parts.test.mjs`가, 조각의 합이 전체 목록과 다르면 1번 조각의 `gate.sh`가 실패한다. 조각은 cache 하나를 읽고 1번만 저장한다. cache의 key에는 루트 `Cargo.toml`의 hash가 들어간다. rust-cache의 key가 build profile을 보지 않기 때문이다.

필수 check는 `ci-required` 하나다. `if: always()`로 돌고 나머지 결과를 스크립트로 확인한다. `failure`와 `cancelled`는 실패다. `skipped`는 변경 감지 job이 "영향 없음"이라고 적은 것만 받는다. workflow 수준의 `paths` 필터는 필수 check를 대기 상태로 남겨 병합을 막으므로 쓰지 않는다 ([GitHub](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/troubleshooting-required-status-checks)).

| job | 언제 | OS | 필수 | 잡는 것 | 켜는 때 |
|---|---|---|---|---|---|
| `repo-rules` | PR | `ubuntu-slim` | 예 | 건너뛴 로컬 hook, 어긋난 구조, 위험한 workflow(actionlint, zizmor), PR 본문의 `Closes #N`. 게이트 파일이 바뀌면 PR 요약에 표시한다. M5부터 7일이 안 된 rune `rev` | M1a |
| `rust` | PR | `ubuntu-26.04`, `macos-26`, `windows-2025` | 예 | OS별 lint와 테스트, 탈출 시험, e2e | M1a. 탈출 시험은 M1b macOS, M4 나머지 |
| `deps` | PR | Linux | 예 | 허용하지 않은 출처와 라이선스, 알려진 취약점 | M1a |
| `mutation-critical` | PR | Linux | 예. 영향 없으면 안에서 건너뜀 | 약한 테스트 | M1a 바뀐 줄, M3 하한선 |
| `harness` | PR | Linux | 예 | TypeScript 타입, lint, 테스트, lockfile과 다른 설치 | M1b 설치, M3 코드 |
| `spec` | PR | Linux | 예. 영향 없으면 안에서 건너뜀 | 불변식을 어기는 명세 변경(`quint verify`) | M3 |
| `sandbox-linux-restricted` | PR | `ubuntu-24.04`. bubblewrap만 설치하고 AppArmor profile은 넣지 않는다 | 예 | AppArmor가 `bwrap`을 막는 기본 Ubuntu에서 안내하고 거부하는가. 설치 전에는 "bwrap 없음"의 안내도 본다(S1) | M4 |
| `sandbox-wsl` | PR | `windows-2025`에 설치한 WSL2의 Ubuntu 26.04 | 예. 문서만 바뀌면 건너뜀 | 같은 Linux 빌드가 WSL2에서 여는 것: Windows 프로그램, `/mnt/c`, interop socket. 탈출 시험과 세션 전체의 시험을 돌리고, 하나는 root로 돌린다 | M4 |
| CodeQL | PR, 주간 | GitHub 기본 설정 | 아니오 | 명령과 경로로 흐르는 비신뢰 데이터 | M4. 오탐을 본 뒤 필수 검토 |
| `advisories` | 주간 | Linux | 아니오. 이슈를 연다 | 코드가 그대로여도 새로 공개된 취약점 | M1a |
| `live-llm` | 주간, 손으로. `main`만 | `macos-26` | 아니오. 이슈를 연다 | 가짜 서버가 흉내 내지 못한 실제 API와 pi의 변화 | M2b |
| `fresh-clone` | 주간 | 세 OS, cache 없음 | 아니오 | README대로 빌드되지 않음, 적지 않은 시스템 패키지 | M2b |
| `model-deep` | 주간 | Linux | 아니오 | 더 큰 범위의 명세 검사, 더 많은 재생과 property 횟수, 전체 mutation | M3 |

- 공개 저장소의 표준 runner는 무료다 ([GitHub](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)). 동시에 도는 macOS job은 5개까지다 ([한도](https://docs.github.com/en/actions/reference/limits)). 이미지는 이름으로 고정한다.
- Ubuntu의 AppArmor 제한을 끄지 않는다. `ubuntu-26.04` 이미지에는 `bwrap`과 그것만 허용하는 profile이 이미 있다(S1). 이미지가 바뀌면 건너뛰지 않고 실패한다.
- WSL2의 탈출 시험은 `windows-2025` runner에서 WSL을 설치해 돌린다. 설치에 30초쯤 걸렸다(S3). 설치가 배포판 목록을 받지 못해(HTTP 503) 실패한 실행이 있어, 설치 명령만 15, 30, 60, 120초를 쉬고 다섯 번까지 한다. 테스트는 다시 돌리지 않는다. Windows 네이티브 job은 시작을 거부하는지만 본다.
- `pull_request`에 branch 조건을 두지 않는다. `main`이 아닌 branch 위에 쌓은 PR에서도 CI가 돌아야 한다(6.3절).
- 모든 workflow는 `permissions: contents: read`, SHA로 고정한 action, `persist-credentials: false`, 제한 시간, PR별 이전 실행 취소, cargo의 `--locked`를 쓴다.
- **CI에 저장한 secret은 하나도 없다.** 에이전트가 workflow를 고쳐 읽을 수 있기 때문이다(추론). `live-llm`은 저장한 키 대신 실행할 때 받는 짧은 token을 쓴다. `pull_request_target`은 쓰지 않는다.
- runner 이미지에는 `spec`이 쓸 Java 21과 25가 들어 있다 ([이미지 목록](https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2604-Readme.md)).
- runner의 디스크는 14GB다. 증분 컴파일과 테스트의 debug 정보를 끄고 `rust-cache`는 `main`에서만 저장한다.

### 6.2 공급망: 일 하나에 도구 하나

| 할 일 | 맡는 것 |
|---|---|
| 알려진 취약점, Rust와 npm | osv-scanner. 예외에는 이유와 만료일. lockfile마다 패키지 수가 0이 아닌지 확인한다 |
| 출처, git `rev` 고정, 라이선스, 금지 crate | cargo-deny `bans licenses sources`. `advisories`는 끈다. git 출처는 rune과 rune이 쓰는 `psychoscript`만 |
| 갓 배포된 악성 버전 | 로컬은 Cargo `global-min-publish-age`와 pnpm `minimumReleaseAge`, PR은 Renovate. 모두 7일 |
| 바뀐 npm tarball, 설치 스크립트, 약해진 출처 증명 | pnpm lockfile, 빈 `allowBuilds`, `trustPolicy: no-downgrade` |
| 쓰지 않는 Rust 의존성 | Cargo의 lint |
| 업데이트 PR | Renovate, 주 1회. pi는 따로. rune은 아래 규칙. toolchain은 제외하고 rune과 함께 손으로 올린다 |
| 보안 알림, 유출된 비밀 | Dependabot 알림, GitHub push protection. M1a에서 켜져 있는지 확인한다 |

- pi는 확장 패키지의 정확한 의존성으로 두고 `pnpm install --frozen-lockfile --prod`로 설치한다. Rust는 그 사본만 실행한다. 실행 파일은 자기를 빌드한 저장소의 경로에서 pi를 찾는다.
- **rune은 Renovate가 PR을 열고 소유자가 병합한다.** 자동 병합은 없다. 통과 기준은 우리 GUI 테스트와 OS별 한글 입력 점검이고, 점검은 손으로 해서 PR에 적는다. rune 자체의 테스트는 돌리지 않는다(R3).
  - Renovate는 `rev`를 branch의 최신 commit으로 바꾸므로 새 PR은 늘 7일 규칙에 걸린다(추론). 그래서 rune에는 Renovate의 나이 조건을 빼고, `repo-rules`가 commit 날짜를 보고 7일이 될 때까지 빨갛게 둔다. 그동안 `rev`가 다시 바뀌지 않도록 일정은 월 1회로 하고 `updateNotScheduled`를 끈다 ([Renovate](https://docs.renovatebot.com/configuration-options/#updatenotscheduled)). 실제로 이렇게 도는지는 M5의 첫 PR에서 확인한다(미확인).
  - 첫 `rev`는 2026-12-19의 Windows 한글 입력 수정 ([기록](https://github.com/anomalyco/rune/blob/c91e65b0112133d62a8942afdbf3c16e0aa0daa8/changelog/unreleased/2026-12-19-win32-korean-ime-preedit-caret.md)) 이후여야 한다.

### 6.3 `main`의 ruleset과 게이트 파일

PR 필수, 필요한 승인 0, `ci-required`를 strict 모드로 필수, linear history, force push와 삭제 금지.

**게이트 파일을 바꾸는 PR은 에이전트가 병합하지 않는다. 소유자가 보고 병합한다.** 이것은 약속이지 강제가 아니다. 에이전트는 소유자의 GitHub 권한으로 일하므로, CI를 고치고 스스로 병합하는 것을 GitHub가 막아 주지 않는다. 강제하려면 에이전트에게 별도 신원을 줘야 한다.

**소유자가 없을 때도 일은 멈추지 않는다.** 에이전트는 병합할 수 없는 PR을 열어 두고 그 branch 위에 다음 PR을 쌓는다. PR마다 바로 아래 PR을 base로 삼고 본문에 순서를 적는다. 아래 PR이 바뀌거나 병합되면 위를 다시 맞춘다. 게이트를 우회하거나 약하게 하지 않는다.

게이트 파일: `.github/`, `scripts/`, `.githooks/`, `.claude/`, `.cargo/`, `.config/`, `AGENTS.md`, `docs/critical-paths.md`, `specs/`, 하한선과 예산 파일, 루트 `Cargo.toml`, 모든 `clippy.toml`, `deny.toml`, `biome.json`, `package.json`, `pnpm-workspace.yaml`, `rust-toolchain.toml`, Renovate 설정. 목록은 `AGENTS.md`에도 적는다.

### 6.4 배포와 실제 모델 시험의 인증

| 항목 | 시점 |
|---|---|
| `fresh-clone` 주간 빌드와 README의 빌드 절차. `--version`이 커밋, 프로토콜 번호, pi 버전, rune `rev`를 출력 | M2b, GUI는 M5 |
| git tag와 손으로 쓴 GitHub release | M6부터 필요할 때 |

**`live-llm`의 인증.** GitHub의 신원 token을 짧게 사는 Claude API token으로 바꾼다. 저장하는 키가 없다 ([Claude 문서](https://platform.claude.com/docs/en/manage-claude/wif-providers/github-actions)). 규칙은 이 저장소와, `main`만 허용한 GitHub environment에 묶는다. 전용 workspace에 지출 상한을 건다. 상한이 job을 실제로 멈추는지는 예약을 켜기 전에 확인한다(미확인). `main`에 병합할 수 있는 에이전트는 이 token을 쓸 수 있으므로 손실의 한계는 지출 상한이다.

**proxy에 bearer 인증을 넣지 않는다.** 이 token은 bearer로 보내야 하므로 `testkit`의 작은 중계기를 proxy 뒤에 두고 거기서 header를 바꾼다. 진짜 `x-api-key`가 받아들여지는지는 소유자의 사용과 릴리스 후보 시험이 본다.

## 7. Rust와 성능 규칙

### 7.1 규칙과 강제 수단

| 규칙 | 강제 수단 |
|---|---|
| `unsafe`는 `sandbox`와 `testkit`의 할당 계수기에만 둔다. 작업마다 `// SAFETY:` 하나 | `unsafe_code`, `undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block`, repo 규칙 |
| 테스트 밖에서 `unwrap`, `expect`, `panic!`, `todo!`를 쓰지 않는다 | clippy |
| 비신뢰 글과 바이트를 다루는 `policy`, `core`, `pi`, `protocol`, `proxy`, `boundary`에서 panic할 수 있는 index를 쓰지 않는다 | 각 crate의 `#![deny(clippy::indexing_slicing)]` |
| `policy`와 `core`에서 새 상태를 빠뜨리지 않는다 | 각 crate의 `#![deny(clippy::wildcard_enum_match_arm)]` |
| lint를 끄려면 이유를 적는다 | `allow_attributes`, `allow_attributes_without_reason`. clippy가 놓치는 `#![allow(`, 그룹 단위 `allow`, `cfg(not(clippy))`는 grep. 예외는 `sandbox`와 `testkit`의 `unsafe_code` 한 줄 |
| 금지 API: 바깥에서의 `Command::new`, 한도 없는 채널, `LinesCodec::new`, `read_line`, `serde_json::from_reader`, `process::exit`, 흩어진 `env::var` | 루트 `clippy.toml` `disallowed-methods` |
| 잠금을 쥔 채 `.await`하지 않는다 | `await_holding_lock`(기본), tokio guard는 `await-holding-invalid-types` |
| 비신뢰 입력은 길이를 먼저 확인하고 한 번만 해석한다 | 비공개 필드 newtype과 하나의 `TryFrom`, CP-09 테스트 |
| 키는 출력되지 않는다 | `secrecy`의 `SecretString`, CP-06 테스트 |
| 정책 오류와 panic은 거부다 | CP-02 테스트. `panic = "unwind"`를 유지해 터미널과 자식을 정리한다 |

I/O마다 그것을 맡은 task를 하나 두고, `select!`는 취소에 안전하다고 문서화된 채널 `recv()`에만 쓴다 ([tokio](https://docs.rs/tokio/latest/tokio/macro.select.html)). 이것을 잡는 lint는 찾지 못했다.

자식 정리는 `Drop`이 아니라 OS에 맡긴다(CP-08).

- **Linux의 thread.** `bwrap`의 `--die-with-parent`는 띄운 thread를 따라간다. 세션과 수명이 같은 thread에서 띄운다(S3).
- **Linux.** PID namespace를 쓴다. `PDEATHSIG`를 함께 쓰면 앱만큼 오래 사는 thread에서 띄운다. 이 신호는 자식을 만든 **thread**의 죽음을 따른다 ([man7](https://man7.org/linux/man-pages/man2/pr_set_pdeathsig.2const.html)).
- **macOS.** 같은 역할의 kernel 기능을 찾지 못했다. process group과 stdin이 닫히면 끝나는 자식으로 협조적인 자손을 정리한다.
- **호스트 명령.** 작은 감시 프로세스를 사이에 둔다. 세션 프로세스와 이어진 pipe가 닫히면 macOS에서는 명령이 속한 세션의 모든 process group을, Linux에서는 명령에서 나온 모든 프로세스를 끝낸다.

### 7.2 lint 설정

cargo 1.100.0의 작은 작업공간에서 경고 없이 받아들여진 설정이다(로컬 확인). clippy의 기본 그룹은 그대로 두고 pedantic과 nursery는 켜지 않는다.

| 표 | `deny` | `warn` |
|---|---|---|
| `rust` | `unsafe_code`, `unsafe_op_in_unsafe_fn`, `unfulfilled_lint_expectations` | `unreachable_pub`, `let_underscore_drop` |
| `clippy` | `allow_attributes`, `allow_attributes_without_reason`, `undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block` | `unwrap_used`, `expect_used`, `panic`, `let_underscore_must_use`, `print_stdout`, `print_stderr`, `dbg_macro`, `todo`, `unimplemented`, `exit`, `string_slice` |
| `cargo` (1.100 이상) | | `unused_dependencies`, `missing_lints_inheritance` |

- `forbid`는 `sandbox`가 풀 수 없고, 멤버는 작업공간 lint를 상속하면서 자기 lint 표를 함께 둘 수 없다. 그래서 작업공간은 `deny`이고 나머지 crate가 소스에 `#![forbid(unsafe_code)]`를 적는다.
- `rustfmt.toml`은 `edition = "2024"`와 `style_edition = "2024"` 두 줄이다. `clippy.toml`은 테스트에서 `unwrap`, `expect`, `panic`, `print`, `dbg`를 허용한다.

### 7.3 빌드 설정

```toml
[profile.release]
lto = "thin"
codegen-units = 1
debug = "line-tables-only"

[profile.dev]
debug = "line-tables-only"
[profile.dev.package."*"]
debug = false
# GUI 테스트의 시간 대부분을 쓰는 창 도구의 crate. debug assertion과 overflow 검사는 켜진다.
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

`panic = "abort"`는 켜지 않는다. release 빌드 시간이 부담이 되면 `codegen-units`부터 올린다. `default-members`에서 `apps/gui`를 빼고, 게이트는 늘 `--workspace`를 쓴다.

### 7.4 성능 예산: 측정, 증거, 래칫

바뀌지 않은 내용을 다시 처리하면 대화가 길어질수록 느려진다. Codex는 마지막 markdown 블록만 다시 그려 고쳤다 ([PR #34045](https://github.com/openai/codex/pull/34045)). 구조로 먼저 막는다. 글 조각 합치기, 끝난 블록과 열린 블록의 구분, 출력 상한은 `core`에 둔다. UI는 끝난 블록의 줄 배치를 보관하고, 보이는 부분만, 바뀌었을 때만 그린다.

pi는 stdout을 읽지 않으면 멈추므로 UI가 느려도 계속 읽는다. 글 조각은 합쳐서 보내고, 상한을 넘은 명령 출력은 버린 뒤 버렸다고 표시한다.

| 재는 것 | 방법 | 게이트인가 | 켜는 때 |
|---|---|---|---|
| 글 조각 하나의 할당 횟수: 메시지 N개와 10N개 | 할당 계수 테스트 | 예. 길이에 따라 늘면 실패 | M2b |
| 멈춘 화면이 그린 frame 수 | headless 테스트 | 예. 0이어야 한다 | M2b TUI, M5 GUI |
| 긴 세션을 재생한 뒤 살아 있는 heap | 할당 계수 테스트 | 예. 설정한 상한 안 | M2b |
| release 바이너리 크기 | CI | 처음엔 보고, M6부터 래칫 | M5 |
| 시작부터 입력 가능까지, pi 준비까지, 긴 세션에 다시 붙기까지 | hyperfine, 정한 컴퓨터 한 대 | 아니오. 증거 | M0 pi, M2b 앱 |
| 키 입력에서 frame까지, pi의 JSONL 줄에서 UI의 frame까지(프로세스 둘을 지난다) | 고정된 기록 재생 | 아니오. 증거 | M2b TUI, M5 GUI |
| 빌드 시간: clippy, 테스트, release | 위와 같음 | 아니오. 증거 | M0 |

1. **PR은 횟수로 막고 시간으로 막지 않는다.** 공용 runner의 시간은 흔들린다.
2. 수치 예산은 돌아가는 버전을 실제 CI 이미지에서 여러 번 재서 가장 큰 값으로 정한다.
3. 예산은 내려가기만 한다. 올리려면 이유를 적고, toolchain이나 rune, 이미지를 바꾸는 단독 PR에서 다시 잰다.
4. 측정 전에는 약 0.1초(즉각)와 약 1초(생각이 끊기지 않는 한계)만 목표로 쓴다 ([Nielsen Norman Group](https://www.nngroup.com/articles/response-times-3-important-limits/)).

## 8. 마일스톤

기간은 추정하지 않는다. `scripts/`와 `piecrust-*` 명령은 해당 마일스톤에서 만드는 것이다.

- **시작**은 그 마일스톤의 "먼저 필요한 것"이 갖춰지면 한다. **닫기**는 종료 조건을 모두 증명해야 한다.
- 아래의 소유자 일은 그 마일스톤을 닫는 것만 막고 다음의 시작은 막지 않는다. 나중에 틀렸다고 나오면 쌓아 둔 PR을 고친다.

**소유자만 할 수 있는 일**

| 일 | 닫는 데 필요한 곳 |
|---|---|
| PR 병합. 게이트 파일 PR은 언제나 | 모든 마일스톤 |
| 저장소 설정: ruleset, Renovate 설치, Dependabot, push protection, CodeQL | M1a, M4 |
| `docs/critical-paths.md`와 명세 머리글의 승인 | M1a, M3 |
| 손으로 하는 한글 입력, 포커스, 복사 확인. OS별 데스크톱 준비 | M0(S2), M2b, M5, rune PR마다 |
| 실제 키가 드는 실행 | M0(S5), M2b, M5, M6 |
| 하루 승인 횟수 세기 (R16) | M3 |
| Workflows 권한을 뺀 git token | M0(S4의 마지막 시험), M3 |
| `live-llm`의 Anthropic과 GitHub 설정, 지출 상한 (6.4절) | M2b |
| 마일스톤별 상한 (D-4). 단위도 소유자가 고른다. 없어도 시작하고, 적은 때부터 적용한다 | 막지 않음 |
| 약관 확인 (R14), 외부 시험자 | M6 |

예약 job(`fresh-clone`, `live-llm`, `advisories`, `model-deep`)은 `main`에 병합된 뒤에만 돈다. 그것이 도는 것을 확인하는 조건도 병합을 기다린다.

### 8.1 M0. 가장 위험한 가정을 돌려 본다

**목표.** 문서만 읽고 내린 결정을 실제로 확인한다. `main`에는 측정 결과와 ADR만 넣는다.

| Spike | 가장 작은 시험 | 통과 | 실패하면 |
|---|---|---|---|
| **S1. 표준 runner의 샌드박스** | 네 이미지에서 샌드박스를 띄우고, 막을 것과 허용할 것을 짝으로 시험한다 | **끝남. 네 이미지 모두 통과** ([기록](evidence/m0-s1-runner-sandbox.md)) | |
| **S2. rune, toolchain, 빌드 비용** | 세 runner 이미지에서 창과 headless 테스트를 1.100.1과 1.99.1로 돌린다. 원격 이미지가 접속을 만드는지, 빌드 비용은 얼마인지 잰다 | **끝남. 둘 다 통과** ([기록](evidence/m0-s2-rune-toolchain.md)). 한글 입력은 소유자의 확인을 기다린다 | |
| **S3. 세 OS 샌드박스 안의 pi** | [#14](https://github.com/HyeokjaeChoi/PieCrust/issues/14)의 절차를 기본 정책과 디렉터리 배치의 초안으로 돌린다. 가짜 모델 서버로 프롬프트, `bash`, 파일 수정, 중단, 재개를 한 번씩. UI socket과 Docker socket을 포함해 막혀야 할 것을 시도한다. **심은 명령이 호스트의 git에서 도는가**(`commondir`, `gitdir:` 파일, 새로 만든 `.git`), 막으면 어떤 git 명령이 깨지는가. pip, npm, cargo, curl이 붙잡힌 연결을 얼마나 기다리는가, CONNECT에 세션 token(`Proxy-Authorization`)을 보내지 않는 도구는 무엇인가. pi가 보내는 LLM 요청의 필드와 `anthropic-beta` 값을 적는다. 떨어져 나간 자손을 다음 시작 때 찾을 수 있는가. Windows는 네이티브와 WSL2이고, WSL2가 runner에서 도는지도 본다. 시작 시간과 메모리를 잰다 | **끝남.** [macOS](evidence/m0-s3-pi-macos-sandbox.md), [Linux와 WSL2](evidence/m0-s3-linux-windows.md) 통과. Windows 네이티브 실패, D-5 적용 | pi를 고쳐야만 되면 같은 절차로 `goose acp`를 시험하고 하네스 결정을 다시 연다. Windows 네이티브만 실패하면 D-5 |
| **S4. 붙잡아 두는 git push** | GitHub 저장소의 시험 branch에 샌드박스 안에서 push한다. 사람이 답할 때까지 몇 분 붙잡기, 큰 pack, 명령 목록이 조각 경계에 걸리는 chunked 본문, 압축된 본문, shallow clone, 깨진 pkt-line을 보내는 client, 두 가지로 읽히는 요청(2.7절), push option, 목록 밖 저장소의 fetch. 실제 git이 보내는 capability를 적는다. Workflows 권한이 없는 token으로 workflow 파일을 push한다 | **끝남. 통과** ([기록](evidence/m0-s4-approvals-push-llm.md)). Workflows 권한 없는 token은 소유자가 시험. 통과 조건: 화면에 나온 저장소, branch, SHA만 도착하고 나머지는 거부된다. 기다리다 client가 끊으면 전달되지 않는다 | 붙잡기만 안 되면 바로 거부하고, 승인 뒤 저장소와 branch와 두 SHA가 모두 같은 다음 push 한 번을 받는다. 자격 증명 방식이 안 되면 D-3을 다시 연다 |
| **S5. proxy 뒤의 prompt cache** | 같은 여러 turn 대화를 직접 연결과 proxy로 실행해 cache 토큰을 비교한다. 소유자의 실제 키가 필요하다 | 차이가 없거나 설정으로 없앨 수 있다 | proxy나 설정을 고친다. base URL이 `api.anthropic.com`이 아니면 message threads가 기본으로 꺼진다 ([pi 문서](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/models-configuration.md)) |
| **S6. Quint** | 승인 규약의 명세를 TLC로 검사하고 Rust에 재생한다. 양쪽에 버그를 심어 찾는지 본다 | **끝남. 통과** ([기록](evidence/m0-s6-quint.md)). GitHub runner에서는 아직 돌리지 않음 | |
| **S7. 호스트 명령** | 2.7절의 조건으로 macOS에서 `docker compose`, `xcrun simctl`, `xcodebuild`를 돌리고, 중단과 `kill -9` 뒤에 남는 것을 적는다 | **끝남. 통과** ([기록](evidence/m0-s7-host-commands.md)). 환경 변수는 `PATH`, `HOME`, `LANG`으로 충분했다. `gh pr create`와 Windows `docker`의 인수는 M3와 M4에서 본다 | |

**S1의 결과.** Linux는 bwrap, macOS는 Seatbelt, Windows는 AppContainer와 Job Object로 워크스페이스 밖 쓰기, 홈 읽기, 네트워크를 막고 proxy로 가는 길만 열었다. 부모를 강제로 죽이면 떨어져 나간 자손이 Linux와 Windows에서는 끝났고 macOS에서는 갇힌 채 남았다. **실제 Windows 11과 데스크톱 Ubuntu는 시험하지 않았다.**

**S2의 결과.** rune의 `rev`는 `770d5997031ed8b092f0b4903035e06f94d26528`이다. 2026-12-26T05:01:01Z에 7일이 되지만, 소유자가 2026-12-23에 이 `rev` 하나만 예외로 하고 바로 쓰기로 했다. 이후의 rune 업그레이드와 다른 의존성에는 7일 규칙을 그대로 쓴다. Windows의 debug 창은 기본 stack 1MiB에서 넘쳤고 headless 테스트는 그것을 잡지 못했다. GUI의 `build.rs`가 stack을 8MiB로 늘리고, CI는 창을 실제로 한 번 연다. Markdown의 원격 이미지와 링크는 누르기 전에는 접속을 만들지 않았다.

S3, S4, S6, S7은 pi 1.10.0으로 바로 돌린다. S7은 S4와 함께 한다. S5만 소유자의 키를 기다린다.

**M1b 전에 필요한 결정.** [#1](https://github.com/HyeokjaeChoi/PieCrust/issues/1)의 미정 항목이거나 어느 티켓에도 없다. S3의 결과가 권고안과 맞으면 에이전트가 ADR로 닫는다. 권고안과 다르게 해야 하면 소유자에게 묻는다.

| 결정 | 권고안 | 지금의 자리 |
|---|---|---|
| 기본 정책 (**정함**: [ADR 0006](adr/0006-default-sandbox-policy.md), 파일 형식은 M1a): 읽기, 네트워크, 저장소 목록, `loopback_ports`의 기본값, 파일 형식 | 홈은 막고 S3에서 찾은 최소만 읽는다. 네트워크는 LLM만. 저장소와 port는 비어 있음 | #1 미정 |
| 디렉터리 배치 (**정함**: ADR 0006) | 2.6절 | #1 미정 |
| LLM 키와 git 자격 증명을 어디서 받는가 (**정함**: [ADR 0007](adr/0007-credentials.md)) | 환경 변수로 받지 않는다. 같은 사용자의 프로세스가 부모의 환경을 읽을 수 있기 때문이다(추론). git은 저장소를 좁히고 Workflows 권한을 뺀 token을 권한다. 나머지는 S3의 읽기 차단 결과로 고른다 | [#13](https://github.com/HyeokjaeChoi/PieCrust/issues/13) |
| OS별 샌드박스 수단과 4.5절 항목별 대응 | 2.2절 | #1 미정, [#8](https://github.com/HyeokjaeChoi/PieCrust/issues/8) |

UI 없이 도는 시간의 상한(M2a), 승인 화면의 문구와 CP-13의 지연 값과 승인의 만료 시간(M3), GUI 화면 구성(M5)은 에이전트가 각 마일스톤의 spec에 초안을 적고 진행한다. 소유자가 PR에서 본다.

**산출물.** `docs/evidence/m0-*.md` 일곱 개. ADR: toolchain, OS별 샌드박스 수단, Quint, 기본 정책과 디렉터리 배치. `GLOSSARY.md`에 세션 프로세스를 더하고, UI가 하네스가 아니라 세션 프로세스에 붙는다고 고치고, 샌드박스 정책에 저장소와 loopback port를 더한다.

**종료 조건.**

- 증거 파일마다 통과나 실패와 다시 돌릴 명령이 있다. 위 네 결정과 #8, #13, #14가 닫힌다.

**켜지는 게이트.** 없음. **티켓.** 해결 #8, #13, #14. [#12](https://github.com/HyeokjaeChoi/PieCrust/issues/12)는 cache를 답한다. 결과를 #1에 적고 `/to-spec`으로 넘긴다.

### 8.2 M1a. 게이트가 첫 crate를 지킨다

**목표.** 두 게이트가 경로와 도메인 판정이라는 실제 코드 위에서 돈다.

**먼저 필요한 것.** S1, S2, toolchain ADR.

**산출물.** `policy`의 `path`와 `domain`(host의 ASCII 표기와 정책 파일의 해석 포함), 5절의 스크립트와 hook, M1a의 CI job, ruleset, 규칙과 게이트 파일 목록을 적은 `AGENTS.md`, `docs/critical-paths.md`.

**종료 조건.**

- `scripts/gate.sh full`이 개발자의 OS에서, `ci-required`가 세 OS에서 통과한다. `cp07_` 테스트가 세 `PathFlavor`를 모두 다룬다.
- 다음을 하나씩 넣은 PR에서 `ci-required`가 실패한다: `policy`의 `std::fs`, `policy`의 허용하지 않은 외부 crate, 이름 규칙을 어긴 테스트, 필수 테스트의 삭제, `unsafe` 한 줄, 놓친 mutant를 만드는 변경.
- 게이트 파일을 바꾼 PR의 요약에 그 표시가 나온다. `policy`에서 놓친 mutant가 0이거나 이유가 적혀 있다. 전체 게이트의 시간이 `docs/evidence/`에 있다.

**켜지는 게이트.** 로컬 다섯 단계, `repo-rules`, `rust`, `deps`, `mutation-critical`(바뀐 줄), `advisories`, ruleset. CP-07 판정.

### 8.3 M1b. 화면 없이 격리된 대화 한 번 (macOS)

**목표.** 신뢰 경계가 실제 pi로 돈다. 승인으로 여는 길은 아직 만들지 않는다.

**먼저 필요한 것.** M1a의 코드, S3의 macOS 결과, 8.1절의 네 결정.

**산출물.** `core`(사건과 명령, transcript 최소형), `pi`, `sandbox`(macOS), `proxy`(LLM과 도메인), `boundary`(시작과 자체 probe), `session`(배선, 연결은 없음), `testkit`. `policy`의 `launch`, `llm`, `display`. pi를 고정한 `pi-extension/package.json`과 lockfile. Linux와 Windows의 `sandbox`는 M4까지 세션 시작을 거부한다(CP-05).

**종료 조건.**

- macOS에서 `cargo run -p piecrust-session --example one_turn`이 가짜 모델의 스트리밍 응답과 샌드박스 안 `bash` 결과를 출력하고 0으로 끝난다. Linux와 Windows에서는 이유를 출력하고 0이 아닌 값으로 끝난다.
- macOS에서 CP-04부터 CP-09까지의 M1b 필수 테스트가 모두 통과한다. 서버 도구, `mcp_servers`, 메시지 안의 도구 정의, URL 이미지가 든 요청은 거부되고 pi의 보통 대화는 지나간다. 정책에 적은 loopback port만 붙는다. 샌드박스 규칙을 하나씩 뺀 구성은 모두 시작이 거부된다.
- `one_turn`을 `kill -9`로 죽인 뒤 협조적인 자손은 0개다. `setsid`와 이중 fork를 한 probe는 파일과 네트워크에 닿지 못하고, 다음 세션의 proxy에서 거부된다.

**켜지는 게이트.** `harness`(설치), macOS 탈출 시험, CP-04, 05, 06(LLM), 07(파일 열기), 08, 09.

**티켓.** 해결 [#10](https://github.com/HyeokjaeChoi/PieCrust/issues/10). 권고하는 답은 "pi RPC는 `piecrust-pi`에서만 쓰고 UI는 `piecrust-protocol`을 쓴다. ACP는 쓰지 않는다"다.

### 8.4 M2a. 세션 프로세스에 붙고 떨어진다 (macOS)

**목표.** 화면을 만들기 전에 프로세스 분리의 어려운 부분을 끝낸다. 명세의 작성과 모델 검사는 코드에 기대지 않으므로 이때 나란히 시작한다.

**먼저 필요한 것.** M1b의 코드.

**산출물.** `protocol`, `client`, `session`의 연결, 인증, 잠금, 수명. `boundary::index`. 시험용 client.

**종료 조건.**

- 시험용 client를 스트리밍 중에 `kill -9`로 죽여도 turn이 끝까지 돌고, 다시 붙은 client의 상태가 계속 붙어 있던 client와 같다. 임의 시점에 끊는 property로도 같다.
- 마지막 client가 떠나면 정한 규칙대로 세션 프로세스가 끝나고 남은 프로세스가 0개다.
- 샌드박스 안의 probe는 socket에 연결하지 못하고 token을 읽지 못한다. socket 규칙 하나를 일부러 뺀 구성에서도 token이 없어 거부된다.
- client 둘이 같은 세션을 동시에 열면 세션 프로세스는 하나만 뜨고 둘 다 붙는다. 끝나는 중에 온 client는 새 세션 프로세스에 붙는다. `kill -9` 뒤에 남은 socket과 token이 다음 시작을 막지 않는다. 홈 경로가 길면 동작하거나 이유를 보이고 끝난다.
- 프로토콜 번호나 빌드 ID가 다른 client는 그 사실을 알고, 도는 세션을 끝내고 다시 시작할 수 있다. 읽지 않는 client가 세션을 멈추지 못한다.

**켜지는 게이트.** CP-04(UI socket), CP-08(UI의 죽음), CP-11(연결과 잠금).

### 8.5 M2b. TUI에서 대화한다 (macOS)

**목표.** TUI로 대화하고, 지난 세션을 고르고, 바뀐 것을 본다.

**먼저 필요한 것.** M2a의 코드.

**산출물.** `apps/tui`의 `app`, `pages::{chat, sessions, diff}`, `shared`. transcript의 블록 구분과 증분 처리. 한글 입력과 폭. 중단. `--resume <ID>`. `--version`. README의 빌드 절차. `live-llm`. e2e가 남기는 사건 기록과 고정 예제: 짧은 세션, 긴 세션, 아주 긴 한 줄, 줄바꿈 없는 스트림, 이미지와 링크, 큰 diff.

화면은 alternate screen을 쓰고 대화 기록을 앱이 가진다. 터미널의 스크롤 기록을 잃으므로 앱 안의 스크롤과 복사를 넣는다. 복사도 변환을 거친 글을 쓴다. ratatui는 0.30.2로 시작한다. 한글 redraw 수정은 아직 배포되지 않았으므로 ([#2804](https://github.com/ratatui/ratatui/pull/2804), [#2968](https://github.com/ratatui/ratatui/pull/2968)) 그 테스트가 실패할 때만 git `rev`로 고정한다.

**종료 조건.**

- 새 clone에서 README의 순서(작업공간 빌드, 실행)로 TUI가 뜬다. 소유자가 실제 모델과 한글로 대화하고, 중단하고, 앱을 닫았다가 **세션 목록에서 골라** 잇는다.
- 가짜 모델이 파일을 고친 뒤 **diff 화면**이 샌드박스 안의 `git diff`와 같은 줄을 보여 준다. diff에 심은 제어 문자는 화면에 나오지 않고, `git diff`의 결과는 가짜 모델이 받은 요청에 없다.
- 가짜 모델 e2e가 실제 바이너리를 PTY에서 띄워 시작, 대화, 크기 변경, 종료, 터미널 복원을 확인하고, 한글이 든 화면을 `vt100`으로 해석한 결과가 기대와 같다.
- 메시지 N개와 10N개에서 글 조각 하나의 할당 횟수가 늘지 않고, 멈춘 화면은 frame을 그리지 않는다.
- **`live-llm`** 이 `main`에서 손으로 한 번, 예약으로 한 번 성공한다. 다른 브랜치에서 시작한 실행은 token을 받지 못한다. 지출 상한의 동작이 확인돼 있다.

**켜지는 게이트.** `arch-check`의 FSD 규칙, 모양 예산, `fresh-clone`, `live-llm`. CP-10(TUI), CP-12(대화).

**티켓.** [#12](https://github.com/HyeokjaeChoi/PieCrust/issues/12)를 버릴 프로토타입이 아니라 제품 코드로 답한다. 승인과 확장 UI 요청은 M3에서 닫는다.

### 8.6 M3. 승인이 경계를 연다 (macOS)

**목표.** 세 `Action`이 요청에서 결과까지 2.7절의 길을 지난다.

**먼저 필요한 것.** M2b의 코드, S4, S6, S7.

**순서.** 명세 머리글 초안 → 모델 검사 → 상태기계와 재생 → push → 도메인 → 호스트 명령. 뒤의 셋은 각각 다른 PR이다.

**산출물.** `specs/approval.qnt`, 2.1절의 `approval`, `recovery`, `push`, `git`, `host_command`, `journal` 모듈, `sandbox::process_tree`, 확장의 `features/host-command`, TUI의 `features::approval`.

**종료 조건.**

- **push.** TUI에서 승인하면 화면에 나온 branch와 SHA가 가짜 git 서버에 도착한다. GitHub에도 도착하는 것은 CI에 secret이 없으므로 개발 컴퓨터에서 돌려 `docs/evidence/`에 적는다. 거부하면 아무것도 도착하지 않는다. 삭제, tag, 명령 둘, push option, 두 가지로 읽히는 요청, 깨진 pkt-line, 목록 밖 저장소는 묻지 않고 거부된다.
- **도메인.** 승인하면 그 host만 열리고, 세션을 재개하면 다시 닫혀 있다. 요청한 연결이 먼저 끊겨도 승인 뒤의 재시도가 지나간다. 같은 host로 가는 연결 여럿은 한 번만 묻는다.
- **호스트 명령.** 승인하면 `docker`와 `xcrun simctl` 명령이 하나씩 돌고 출력이 에이전트에 돌아온다(개발 컴퓨터에서 돌려 `docs/evidence/`에 적는다). 같은 명령을 다시 요청하면 다시 묻는다. 워크스페이스에 둔 같은 이름의 프로그램은 실행되지 않는다. 인수가 화면과 똑같이 도착하고, 환경에 표식 비밀이 없고, 상한을 넘은 출력은 잘린다. 중단하면 프로세스 트리가 끝난다.
- 승인 화면에 2.7절의 고정 문구가 있고 CP-13이 통과한다. 변환이 바꾸는 필드가 든 요청은 화면에 뜨지 않고 거부된다.
- 승인을 기다리는 중에 마지막 UI가 떠나고, 만료 전에 돌아온 UI가 답하면 수행된다.
- 시험용 client 둘이 붙어 서로 다른 답을 보내면 먼저 온 것만 효력이 있고 둘 다 같은 결과를 받는다.
- push와 호스트 명령 각각에서 의도를 기록한 직후와 수행 중에 세션 프로세스를 `kill -9`로 죽이고 다시 열면 "결과 알 수 없음"이 보이고 다시 수행되지 않는다. 같은 `Action`을 다시 요청하면 화면이 그 사실을 적는다.
- 명세의 아홉 불변식이 통과하고 여덟 도달 확인이 모두 참이다. 재생이 여덟 실행과 임의 실행을 통과하고, 상태기계에 넣은 버그를 잡는다. 상태 수와 시간이 `docs/evidence/`에 있다.
- 다른 대상의 첫 mutation 하한선이 커밋된다. 소유자가 하루 승인 횟수를 센다(R16).

**켜지는 게이트.** `spec`, mutation 하한선, `model-deep`, `harness`의 타입과 테스트. CP-01, 02, 03, 06(git), 07(도메인 승인), 08(경합과 호스트 명령), 11(두 답), 12(TUI 승인), 13(TUI), 14.

**티켓.** 해결 #11, #12.

### 8.7 M4. Linux와 WSL2가 같은 약속을 지킨다

**목표.** M3까지의 TUI가 세 OS에서 같은 보장을 준다. GUI보다 위험이 크므로 먼저 한다.

**먼저 필요한 것.** M3의 코드, S3의 Linux와 Windows 결과.

**산출물.** `sandbox`의 `linux`(bwrap, seccomp, 중계기), 사본 `.git`과 commit을 꺼내 오는 단계([ADR 0009](adr/0009-sandbox-per-os.md)), 프로세스 정리, 전체 탈출 시험, 샌드박스가 안 될 때의 안내 문구.

**종료 조건.**

- macOS, Linux, WSL2에서 탈출 시험이 건너뜀 없이 통과한다. UI의 socket에 닿으려는 probe도 들어 있다. AppArmor profile이 없는 Ubuntu 24.04에서는 해결 방법을 적은 문구와 함께 거부한다. 정책에 적은 loopback port가 세 곳에서 붙는다.
- **commit 꺼내기.** Linux와 WSL2에서 에이전트의 commit이 사용자의 branch로 옮겨지고, 새 submodule 링크가 든 commit은 거부된다. 사용자가 그사이 commit했으면 덮어쓰지 않고 알린다. 심은 함정 22가지가 호스트에서 명령을 돌리지 못한다.
- Linux와 WSL2에서 세션 프로세스를 강제로 죽이면 샌드박스의 적대적인 자손까지 남지 않는다.
- **호스트 명령.** 공백, 따옴표, 끝의 역슬래시, 빈 문자열, 한글이 든 인수가 macOS, Linux, WSL2의 probe에 화면과 똑같이 도착한다. 중단하면 프로세스 트리가 끝난다.
- **Windows(D-5).** UI와 세션 프로세스를 포함한 앱 전체가 WSL 안에서 돌고, 샌드박스 안에서 Windows 실행 파일 호출과 `/mnt/c` 접근이 막힌다. "호스트"는 그 WSL이다. README에 설치 절차가 있다. 네이티브 빌드는 그 절차를 가리키며 거부한다.

**켜지는 게이트.** Linux와 WSL2의 CP-04, CP-08, CP-14, `sandbox-linux-restricted`, CodeQL.

**티켓.** #8의 결정을 구현한다. 새 결정이 필요하면 ADR 0001을 고친다.

### 8.8 M5. GUI가 같은 기록을 재생하고 직접 돈다

**목표.** rune GUI가 `core`와 프로토콜을 바꾸지 않고 붙는다.

**먼저 필요한 것.** M3의 코드. 세 OS에서 직접 도는 것은 M4의 코드.

**순서.** 먼저 M2b와 M3에서 모은 기록을 화면에 재생하고, 그다음 `client`를 연결한다.

**산출물.** `apps/gui`의 `app`, `pages::{chat, sessions, diff}`, `features::approval`, `shared`. `rune-kit`의 `Markdown`, `AnsiLog`, `TextArea`, `DiffView`. rune용 Renovate 규칙과 7일 검사. 색은 `Kit::neutral`을 쓴다.

**종료 조건.**

- 세 OS의 CI에서 headless GUI가 같은 기록을 재생하고, 승인에 묶인 모든 필드가 접근성 트리에 있으며, TUI와 같은 명령을 보낸다. 세션 목록과 diff 화면도 같은 예제에서 TUI와 같은 항목과 줄을 보여 준다.
- 적대적 기록(깨진 글자, 아주 긴 줄, 깊은 중첩, 이미지와 링크)을 재생해도 signal로 죽지 않고 접속이 0이다.
- 소유자가 GUI로 실제 모델과 한 사이클을 돌린다. 한글 입력, 포커스, 복사를 OS마다 손으로 확인한다. headless 테스트는 입력기를 시험하지 못한다.
- **TUI와 GUI를 한 세션에 함께 붙인다.** 한쪽에서 승인하면 다른 쪽에 결과가 나온다. GUI를 강제로 죽여도 TUI의 대화가 이어지고, 다시 연 GUI가 같은 상태를 보인다.
- **rune PR.** Renovate가 연 rune PR 하나가 7일이 되기 전에는 `repo-rules`에서 실패하고, 자동으로 병합되지 않으며, OS별 한글 점검을 적은 뒤 소유자가 병합하거나 닫는다.
- `core`, `pi`, `protocol`, `boundary`, `policy`에 GUI 때문에 생긴 변경이 없다. 있으면 이유를 적는다. 멈춘 창은 frame을 그리지 않는다.

**켜지는 게이트.** GUI의 CP-10, 11, 12, 13. 바이너리 크기 보고. rune의 7일 검사.

**티켓.** #1의 "rune GUI의 화면 구성, core의 경계, rune 고정과 업그레이드".

### 8.9 M6. v1을 닫는다

**목표.** 지인이 README만 보고 빌드해 쓴다.

**먼저 필요한 것.** M5까지의 코드.

**산출물.** 완성된 README(남는 위험, 호스트 명령과 push 승인의 뜻, 컨테이너 port, 권하는 key와 token 포함), 제3자 고지, 첫 수치 예산, git tag.

**종료 조건.**

- `fresh-clone`이 cache 없이 세 OS에서 통과한다. 작성자가 아닌 사람이 README만 보고 빌드해 두 UI에서 각각 한 사이클을 끝낸다.
- 릴리스 후보에서 `live-llm`이 성공하고, 소유자가 자기 키로 실제 모델 시험을 돌려 결과를 남긴다.
- CP-01부터 CP-14까지 모두 필수이고 `docs/critical-paths.md`에 빈칸이 없다.
- 수치 예산과 근거 측정이 `docs/evidence/`에 있다.

**켜지는 게이트.** 수치 예산 래칫.

### 8.10 M7. 대화 옆의 패널

**목표.** 두 UI에서 에이전트의 상태와 작업을 보고 다룬다. 소유자가 v1의 제외 목록에서 풀어 달라고 한 것이다: 파일, git, 실행 환경, 백그라운드 작업, MCP 상태, 지침, 기억.

**먼저 필요한 것.** M5의 코드. M6과 순서를 지킬 필요는 없다.

**순서.** 공통 틀(2.4절)과 그 위의 첫 두 기능, 그다음 여섯 갈래를 동시에: 상태와 슬래시 메뉴 / 파일과 `@` / git / 세션 / 실행 환경과 작업 / 지침, 기억, 할 일.

**산출물.** 먼저 만든 것은 이렇다.

- **실행 환경.** 읽고 쓰는 경로, 허용한 도메인, 이 세션에서 승인한 host, push할 수 있는 저장소, port, 샌드박스, 프로그램 버전. 모두 밖에서 확인한 값이다. 버전은 설치된 파일에서 읽고 프로그램을 돌리지 않는다. 비밀과 그것이 있는 자리는 보이지 않는다. 웹 검색을 켜고 끄는 자리와 이 세션의 검색어 목록도 여기 있다([ADR 0020](adr/0020-web-search.md)).
- **git.** branch와 upstream의 차이(마지막 fetch 기준), 이 세션의 commit이 있는 곳과 보관한 까닭, push의 결과, 보관한 commit을 가져오는 명령. push의 결과는 승인 기록에서만 온다. "커밋 요청"과 "PR에 쓸 글 요청"은 입력란에 글만 넣는다. branch 전환, ref 삭제, fetch는 하지 않는다.
- **모델과 비용.** 모델과 추론 강도를 고르고, token, context, 비용, 압축, 재시도를 본다. 고른 것은 세션에 남아 다시 열어도 그대로다. 모델과 token은 pi가 말하는 값이다. 비용은 proxy가 API의 `usage`로 셈한 추정이고, 세션의 한도도 proxy가 지킨다. 빠른 모드와 거부할 때 대신 답할 모델은 사용자가 고른 것만 proxy가 요청에 써 넣는다([ADR 0015](adr/0015-cost-limit.md), CP-26).

그 위에 여섯 갈래가 함께 쓰는 입구가 하나 더 있다.

- **슬래시 메뉴.** 글 맨 앞에 `/`를 쓰면 우리 패널과 명령, pi의 명령이 뜬다. 한글을 조합하는 동안에도 맞는 것이 보인다. 이름이 겹치면 우리 것이 이긴다. 없는 이름은 모델에 보내지 않는다.

**종료 조건.**

- 기능마다 진짜 세션 프로세스와 pi, 가짜 모델로 끝까지 도는 시험이 하나 있다. 두 UI가 같은 것을 보인다.
- 패널마다 어디서 온 값인지 적혀 있고, 승인이 언제나 그 위에 뜬다.
- 새 CP를 소유자가 승인한다.

**켜지는 게이트.** CP-15, CP-16.

## 9. 위험과 제외한 것

### 9.1 위험 등록부

| # | 위험 | 신호 | 대응 |
|---|---|---|---|
| R1 | pi가 어떤 OS의 샌드박스에서 돌지 않는다 | S3 실패 | goose로 같은 시험. 하네스 결정을 다시 연다 |
| R2 | WSL2에서 TUI나 GUI를 쓰기 불편하다 | 한글 입력, 클립보드, `/mnt/c`의 워크스페이스를 시험하지 않았다(S3) | M2b와 M5에서 손으로 확인한다. 네이티브를 다시 볼 조건은 [ADR 0009](adr/0009-sandbox-per-os.md) |
| R3 | rune이 깨지거나 멈춘다. 외부 PR을 받지 않는다. 2026-10-22에 생겼고 릴리스가 없다. 자체 전체 테스트는 2026-12-23에 본 최근 60회에 성공이 하나도 없었다 ([macOS](https://github.com/anomalyco/rune/actions/workflows/macos-tests.yml), [Linux, Windows](https://github.com/anomalyco/rune/actions/workflows/linux-windows-tests.yml)). 원인은 모른다 | rune PR에서 우리 GUI 테스트 실패 | upstream의 초록불을 근거로 삼지 않는다. rune은 `apps/gui` 밖에 쓰지 않는다 |
| R4 | toolchain이 rune과 맞지 않는다 | S2 실패, rune의 고정값 변경 | 2.8절의 대안 |
| R5 | pi 업그레이드가 확장이나 RPC를 깬다. 새 LLM 필드가 허용 목록에 걸린다 | 계약 테스트, `tsc`, `live-llm` 실패 | 고정 버전에 머문다. 필요하면 ADR 0002의 SDK 호스트 단계로 |
| R6 | push를 붙잡는 방식이 실제 GitHub나 큰 저장소에서 안 된다 | S4, 사용자 보고 | 거부한 뒤 다시 push하게 한다(S4) |
| R7 | **UI의 메모리 결함으로 호스트 계정을 잃는다.** 프로세스를 나눠도 남는다 | 2.6절의 신호 | UI를 가두는 문제를 연다 |
| R8 | 게이트가 느려서 끄게 된다 | Stop이나 push 시간, `--no-verify` | 바뀐 crate만 검사한다 |
| R9 | CI의 디스크나 시간이 부족하다 | 디스크 부족, macOS job 대기 | nextest 분할 |
| R10 | 에이전트가 기준을 낮춘다 | PR 요약의 게이트 파일 표시 | 막는 장치는 없고 소유자가 보는 것뿐이다(6.3절) |
| R11 | 명세의 상태 공간이 크다. | S6과 M3 측정, 재생 실패 | PR은 작은 범위, 주간은 큰 범위. 재생은 직접 쓴 테스트로 바꾼다 |
| R12 | 줄이지 않은 범위가 크다. 병합되지 않은 PR이 길게 쌓인다 | 상한 초과, 쌓인 PR의 수 | 멈추고 소유자에게 묻는다(D-4). 앞의 PR부터 병합한다 |
| R13 | macOS `sandbox-exec`는 man page에 deprecated로 적혀 있다(로컬 확인) | 새 macOS의 탈출 시험 실패 | CP-05가 시작을 거부한다. 대체 수단을 ADR로 정한다 |
| R14 | Anthropic Commercial Terms D.4의 경쟁 제품 조항이 해당하는지 모른다 ([약관](https://www.anthropic.com/legal/commercial-terms)) | | 소유자가 확인한다 |
| R15 | **승인한 호스트 명령이 계정 전체를 넘겨준다.** 에이전트가 쓴 compose 파일이나 빌드 스크립트가 홈을 읽고 밖으로 보낼 수 있다. UI socket에 닿아 그 뒤의 요청을 스스로 승인할 수도 있다. "한 번씩"은 첫 적대적 명령까지만 뜻이 있다 | 승인 화면에서는 보이지 않는다 | 화면의 경고, 한 번씩만 승인, README. 기술로 막지 못한다 |
| R16 | 승인 피로. `xcodebuild`를 매번 물으면 읽지 않고 누르게 된다(추론) | M3에서 센 하루 승인 횟수 | 횟수를 `docs/evidence/`에 적고 "기억하지 않는다"를 소유자가 다시 본다 |
| R17 | 세션 프로세스가 남거나 상태가 어긋난다 | CP-08, CP-11 실패 | 세션 목록에서 도는 세션을 보고 끝낼 수 있게 한다. 상태 전체를 다시 보낸다 |

### 9.2 일부러 뺀 것

M7이 푼 것은 8.10절에 있다. 아래는 그대로 뺀다.

- 하네스 레이어의 기능은 M7의 목록에 있는 것만 만든다. ACP는 M7에서 넣었다([ADR 0017](adr/0017-editors-over-acp.md)).
- 터미널, 서브에이전트, MCP의 OAuth 로그인. 소유자가 아직 정하지 않았다. 웹 미리보기는 내장 브라우저로 넣기로 했다([설계](design-browser.md)).
- 승인을 끄는 모드, "항상 허용" 단추, 대화형 호스트 명령.
- 세션 중 쓰기 경로나 loopback port 추가. GitHub 밖의 git 원격. LLM API의 서버 도구. 검색만은 밖에서 만든 요청으로 한다([ADR 0020](adr/0020-web-search.md)). proxy를 거친 GitHub API, Git LFS, tag, branch 삭제.
- 세션보다 오래 사는 상주 데몬, 원격 접속, 설정 화면.
- 커버리지 게이트, 화면 픽셀 비교, 시간 기준 성능 게이트, PR에서의 실제 모델 호출.
- Intel macOS, arm64 Linux, arm64 Windows의 정기 CI. 그 플랫폼의 사용자가 생기면 켠다.
- 구독 로그인, 필수인 둘째 모델 제공사. Anthropic의 키만으로 모두 쓸 수 있어야 한다.

## 부록 A. 도구 판정

### 지금 채택

각 도구는 더 싼 것이 잡지 못하는 것을 적었다. 적을 말이 없어지면 지운다. CI 전용과 공급망 도구는 6.1절과 6.2절에 있다.

| 도구 | 이것만 잡는 것 | 때 |
|---|---|---|
| rustfmt, clippy, Cargo lint | 형식, 금지 API, 무시한 `Result`, panic, 이유 없는 예외, 쓰지 않는 의존성 | M1a |
| `arch-check.mjs` | 새로 생긴 의존과 FSD 방향 위반. Cargo는 선언만 하면 허용한다 | M1a |
| cargo-nextest | 멈춘 프로세스 테스트를 끝내고 flaky를 실패로 만든다 | M1a |
| proptest | 사람이 떠올리지 못한 입력 분할과 경로 표기 | M1a |
| cargo-mutants | 돌기만 하고 확인하지 않는 테스트 | M1a |
| Swatinem/rust-cache | CI 시간만 줄인다. 효과가 측정되지 않으면 뺀다 | M1a |
| `vt100`과 `portable-pty` (dev) | 메모리 화면으로는 안 보이는 escape 출력, 터미널 복원 실패 | M2b |
| Quint와 TLC | 드문 순서에서 깨지는 규약, 명세와 다르게 움직이는 Rust 상태기계 | M3, 시험은 M0 |
| `tsc --noEmit`, Biome, `node:test` | 확장의 타입, 형식과 금지 import, 동작 | M3 |

### 나중에와 기각

| 도구 | 판정 |
|---|---|
| Stateright | 재생이 놓친 순서 버그가 실제로 나오면. Rust `step`의 모든 순서를 작은 범위에서 직접 방문한다 |
| StrykerJS, vitest | 4.4절의 조건에서 |
| cargo-fuzz, Kani, Miri | 해석기에서 첫 버그가 나거나 순수 `unsafe`가 생기면 |
| cargo-shear | toolchain을 1.99.1로 고정하면 |
| dist, 출처 증명, macOS와 Windows 서명 | 바이너리를 처음 남에게 줄 때 |
| `CODEOWNERS` | 에이전트에게 별도 GitHub 신원을 주면 (6.3절) |
| 손으로 쓴 TLA+ | 기각. Quint가 같은 검사기를 쓰고 Rust와 이어진다 |
| Verus, Creusot, loom | 기각. 증명 유지비가 크거나 우리에게 없는 문제를 푼다 |
| lefthook, Nx, moon, just | 기각. `gate.sh`와 plain hook에 더 주는 것이 없다 |
| ESLint와 typescript-eslint | 기각. 8.77.0은 TypeScript 7을 지원하지 않는다 ([npm](https://registry.npmjs.org/typescript-eslint/latest)). Biome을 쓴다 |

## 부록 B. 1차 리뷰 (2026-12-23)

Fable 5.2 (xhigh)가 이전 설계를 보고 조건부 승인했다. 뒤에 달라진 것만 적는다.

- B-1(비신뢰 저장소에서 도는 호스트 git): 호스트에서 push하던 설계를 버리고 proxy가 요청을 붙잡는다. `gh`를 거쳐 되돌아온 길은 2B-1에서 줄였다.
- G-01(에이전트가 게이트를 고치고 병합할 수 있다): 별도 계정안을 소유자가 뺐다. 구멍은 남아 있다(6.3절).
- S-06(`Action`을 push 하나로): 호스트 명령과 도메인이 소유자의 결정으로 돌아왔다(R15).
- **거절**: mutation을 M3로 미루기, 세션 목록과 diff와 실제 모델 시험의 삭제. 소유자가 요구한 것이다.
- **받지 않은 minor**: M-04(M1b에 Linux launcher), C-06의 전원 차단 시험, G-08.

## 부록 C. 2차 리뷰와 세 번째 개정 (2026-12-23)

같은 리뷰어가 1차 뒤에 바뀐 설계를 보고 조건부 승인했다. 열 건 모두 수용했다. **이 개정 자체는 다시 리뷰받지 않았다.**

| ID | 고친 것 |
|---|---|
| 2B-1 blocker | 호스트 명령의 작업 디렉터리를 뿌리와 빈 디렉터리 둘로. `gh`는 뿌리에서 거부. `.git` 규칙은 S3의 결과로 (2.7절, CP-14) |
| 2B-2 blocker | 마일스톤마다 먼저 필요한 것, 소유자 일 목록, PR 쌓기 (8절, 6.3절) |
| 2M-1 | LLM 요청의 header와 본문을 허용 목록으로. 리뷰가 들지 않은 메시지 안의 도구 정의와 URL 이미지, PDF도 막는다 (2.6절, CP-06) |
| 2M-2 | 도메인 요청을 연결이 아니라 host에 묶음 (2.7절, 불변식 3과 7) |
| 2M-3 | push 요청을 proxy가 새로 만듦. capability 허용 목록 (2.7절, S4) |
| 2M-4 | push 화면의 고정 문구, Workflows 권한을 뺀 token (2.7절) |
| 2M-5 | 변환이 값을 바꾸는 승인 필드는 거부. 인수의 줄바꿈만 예외 (2.7절) |
| 2M-6 | 정책 파일의 `loopback_ports` (2.7절, CP-04, CP-08) |
| 2M-7 | 빌드 ID, 짧은 socket 경로, 시작과 끝의 순서. Windows는 주인 확인 대신 임의의 pipe 이름 (2.6절, 8.4절) |
| 2M-8 | 요청 ID에 시작마다 새 값, 여덟 번째 실행. 대기 상한은 리뷰의 1 대신 요청 3, 상한 2 (4.2절) |

함께 반영한 것: S1의 결과, pi 1.10.0, 라이선스, D-2와 D-3과 D-5의 확정, minor, 1차의 S-18과 A-07.
