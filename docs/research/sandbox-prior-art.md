# 기존 샌드박스 사례 조사 (issue #5)

조사 대상: Codex CLI, Claude Code(+ `sandbox-runtime`), oh-my-pi. 소스는 아래 고정 커밋에서 읽었다. 공식 문서는 열람일(2026-12-05) 기준이다.

| 대상 | 저장소 | 고정 커밋 |
| --- | --- | --- |
| Codex | `openai/codex` | `3ce8141ab3590a1afb0e5845e2e1e90647f36910` |
| sandbox-runtime (Claude Code 샌드박스의 오픈소스 부분) | `anthropics/sandbox-runtime` | `0bbebed0aa9a8e628dc4df8bc30293550a1988eb` |
| oh-my-pi | `can1357/oh-my-pi` | `58e87edba3be352c97a133d852ff45a255d54c35` |

표기: [소스] 고정 커밋의 코드, [공식문서] 제1자 문서, [해석] 내가 코드에서 추론한 것. 2차 자료(블로그, 요약)는 쓰지 않았다. Claude Code 본체는 비공개라 그 동작은 [공식문서]로만 확인했다.

## 요약

| | Codex CLI | Claude Code | oh-my-pi |
| --- | --- | --- | --- |
| 격리 경계 | 명령 단위 (에이전트 프로세스는 샌드박스 밖) | 명령 단위 (Bash, PowerShell, Monitor와 그 자식). Read/Edit/Write 도구는 샌드박스 밖 | OS 샌드박스 없음 |
| macOS | Seatbelt (`/usr/bin/sandbox-exec`) | Seatbelt | - |
| Linux | bubblewrap + seccomp (Landlock은 폐기 예정 레거시) | bubblewrap + socat, 선택 seccomp | - |
| Windows | 제한 토큰 / elevated / MXC | 네이티브 Windows는 샌드박스 없음 (WSL2만) | - |
| 네트워크 | 기본 차단, 관리형 프록시로 도메인 허용 | 프록시 경유, `allowedDomains` 기본 빈 목록 | 제한 없음 |
| 승인 연결 | 샌드박스 거부 시 승인 후 재시도 | 샌드박스 자동 허용 모드, `dangerouslyDisableSandbox` 재시도 승인 | 도구 tier 기반 승인만 존재 |
| API 키 | 에이전트 프로세스가 보유, 자식에는 환경 변수 필터(기본값은 필터 끔), 프록시 치환 기능 | 환경 변수 deny/mask, 프록시 치환 | 비밀 난독화, auth broker |

## 1. Codex CLI

### 1.1 격리 경계

명령 단위다. 각 도구 호출이 만든 `SandboxExecRequest`를 플랫폼별 백엔드가 감싸서 실행한다. 에이전트 루프 자체는 샌드박스 안에 있지 않다.

- 백엔드 선택: `get_platform_sandbox`가 macOS는 `MacosSeatbelt`, Linux는 `LinuxSeccomp`, Windows는 설정에 따라 `WindowsRestrictedToken`을 고른다. `codex-rs/sandboxing/src/manager.rs` [소스]
- 종류 enum: `None, MacosSeatbelt, LinuxSeccomp, WindowsRestrictedToken, WindowsMxc`. `codex-rs/protocol/src/sandbox.rs` [소스]
- 필요하면 `ExternalSandbox` 정책이 "이미 외부 샌드박스 안"이라는 상태를 나타낸다 (디스크 전체 접근, 네트워크만 설정 반영). `codex-rs/protocol/src/protocol.rs` (`SandboxPolicy`) [소스]

### 1.2 모드와 승인 정책 검증

이전 노트의 "read-only / workspace-write / danger-full-access"는 맞다. "승인 정책 on-request / never"는 불완전하다.

- `SandboxPolicy`: `danger-full-access`, `read-only`, `external-sandbox`, `workspace-write` (필드: `writable_roots`, `network_access`, `exclude_tmpdir_env_var`, `exclude_slash_tmp`). `codex-rs/protocol/src/protocol.rs` [소스]
- `AskForApproval`: `untrusted`(내부명 `UnlessTrusted`), `on-request`(기본값, 별칭 `on-failure`), `granular`(세부 설정), `never`. 같은 파일 [소스]
- 공식 문서는 `untrusted`를 "retired"라고 적는다 (코드에는 아직 남아 있음). `granular`와 `approvals_reviewer`(`user` 또는 `auto_review`)도 문서화돼 있다. https://learn.chatgpt.com/docs/agent-approvals-security [공식문서] (`developers.openai.com/codex/...`에서 308 리다이렉트된 페이지)
- 보호 경로: `workspace-write`에서도 `.git`, `.agents`, `.codex`, `.aws`는 쓰기 불가. 코드상으로는 `WritableRoot.read_only_subpaths`와 `protected_metadata_names`. 위 문서와 `protocol.rs` [공식문서][소스]

### 1.3 Linux: Landlock 여부 (확정)

결론: Landlock은 기본 경로가 아니다. 기본은 bubblewrap(파일시스템·네임스페이스) + seccomp(네트워크·syscall)이다. Landlock 코드는 남아 있지만 레거시 옵트인이며 폐기 예정이다. "bwrap + seccomp에 더해 Landlock"이라는 노트는 틀리고, "Landlock만"이라는 노트도 이 커밋 기준으로는 틀리다 (과거 버전에는 해당했을 수 있으나 조사하지 않았다).

근거:

- README: "The helper uses bubblewrap for filesystem and namespace isolation, and seccomp for syscall filtering. `src/seccomp.rs` ... also retains the legacy Landlock filesystem implementation." `codex-rs/linux-sandbox/README.md`
- 기본 경로 주석: "Outer stage: bubblewrap first ... This path never falls back to legacy Landlock on failure." `codex-rs/linux-sandbox/src/linux_run_main.rs` 362행 부근 (`if !use_legacy_landlock { ... run_bwrap_with_proc_fallback ... }`)
- 레거시는 `--use-legacy-landlock` 숨김 플래그로만 켠다 (기본값 `false`). 같은 파일 90~92행.
- 기능 플래그 `use_legacy_landlock`: `stage: Stage::Deprecated, default_enabled: false`. 문구는 "is deprecated and will be removed soon". `codex-rs/features/src/lib.rs` 1704행 부근, 971행 부근
- 레거시 모드는 제한된 읽기 정책을 지원하지 않는다 ("Restricted read-only access is not supported by the legacy Linux Landlock filesystem backend"). `codex-rs/linux-sandbox/src/seccomp.rs` 81~92행
- 레거시 모드와 `--apply-seccomp-then-exec`, 투명 TCP 모드는 함께 쓸 수 없다. `linux_run_main.rs` 189행, 486~490행
- 같은 `seccomp.rs`의 파일 헤더: "Filesystem restrictions are enforced by bubblewrap in `linux_run_main`."

기본 경로의 동작:

- bwrap 인자: `--die-with-parent`, `--unshare-user`, `--unshare-pid`, `--unshare-ipc`, 네트워크 차단 시 `--unshare-net`. 루트를 `--ro-bind / /`로 마운트하거나(전체 읽기 허용) `--tmpfs /` 위에 필요한 경로만 `--ro-bind`한다. `codex-rs/linux-sandbox/src/bwrap.rs` 272~292행, 383~392행
- bwrap 안에서 같은 바이너리를 다시 실행해 seccomp를 적용한다 (2단계 구조). `PR_SET_NO_NEW_PRIVS`는 seccomp가 필요할 때만 켠다. setuid bwrap과 충돌하기 때문이다. `seccomp.rs` 62~73행 주석
- seccomp 필터: 네트워크 차단 모드에서 `connect`, `accept`, `bind`, `listen`, `sendto` 등을 막고 `AF_UNIX` 소켓만 허용. `ptrace`, `process_vm_readv/writev`, `io_uring_*`도 막는다. `seccomp.rs` 231~274행
- 시스템에 `bwrap`이 없으면 번들된 `codex-resources/bwrap`을 쓴다. `linux-sandbox/README.md`

### 1.4 macOS와 Windows

- macOS: `/usr/bin/sandbox-exec`를 절대경로로 고정 (PATH 변조 방지 주석). `.sbpl` 정책 파일 세트(`seatbelt_base_policy.sbpl`, `seatbelt_network_policy.sbpl` 등)로 프로파일을 동적 생성. `codex-rs/sandboxing/src/seatbelt.rs` 101~105행, 같은 디렉터리의 `*.sbpl` [소스]
- Windows: `WindowsSandboxLevel`은 `Disabled`, `RestrictedToken`, `Elevated` 세 단계. 구현은 `codex-rs/windows-sandbox-rs`(ACL, WFP 필터, ConPTY 등)에 있다. 별도로 `mxc-sandbox` 크레이트가 "Native Windows MXC helper"로 있다. `codex-rs/protocol/src/config_types.rs` 310~315행, `codex-rs/mxc-sandbox/src/lib.rs` [소스]
- 공식 문서: Windows는 MXC 지원, `elevated`/`unelevated`는 레거시 대체 수단. WSL2는 Linux 구현을 쓰고 WSL1은 `0.115`부터 미지원. `[features] prefer_mxc = true`. https://learn.chatgpt.com/docs/agent-approvals-security [공식문서]
- 확인하지 못한 것: Windows 제한 토큰/elevated/MXC의 내부 동작 세부(사용자 계정 분리 여부 등)는 코드를 정독하지 않았다.

### 1.5 네트워크 정책

- 기본: 네트워크 차단. `workspace-write`에서는 `sandbox_workspace_write.network_access = true`로 켠다. [공식문서] 코드상 `NetworkSandboxPolicy`가 FS 정책과 분리돼 있고, Linux는 불허 시 `--unshare-net`.
- 관리형 프록시(`codex-network-proxy`): HTTP(127.0.0.1:3128)와 SOCKS5(127.0.0.1:8081) 리스너. 도메인 allow/deny 목록(deny 우선, allow가 없으면 전부 차단), `mode = "limited"`는 `GET/HEAD/OPTIONS`만 허용하고 HTTPS는 MITM으로 메서드를 강제. 로컬/사설 주소는 기본 차단. `codex-rs/network-proxy/README.md` [소스]
- 관리형 네트워크에서는 `DangerFullAccess`여도 seccomp를 설치해 fail-closed로 둔다. `seccomp.rs` `should_install_network_seccomp` 주석 [소스]
- 프록시는 샌드박스 안 명령에 `HTTP_PROXY` 등을 주입하는 방식이고, Linux는 bwrap 안 네트워크 네임스페이스에서 브리지로 연결한다. `linux_run_main.rs`의 `prepare_host_proxy_route_spec` [해석]
- 샌드박스가 막은 네트워크 요청은 호스트 단위 승인 흐름(`network_approval.rs`)으로 올라간다. `codex-rs/core/src/tools/network_approval.rs`는 파일 존재만 확인했고 내용은 정독하지 않았다.

### 1.6 샌드박스와 승인 정책의 연결

- `default_exec_approval_requirement`: `Never`는 승인 불필요, `OnRequest`/`Granular`는 파일시스템 정책이 `Restricted`일 때만 승인 필요, `UnlessTrusted`는 항상 승인 필요. `Granular`에서 `sandbox_approval`이 꺼져 있으면 `Forbidden`. `codex-rs/core/src/tools/sandboxing.rs` 208~244행 [소스]
- 오케스트레이터 흐름: 먼저 샌드박스 안에서 실행하고, 샌드박스 거부(denial)가 나면 `escalate_on_failure`와 승인 정책에 따라 샌드박스 없이 재시도하는 승인을 요청한다. `Never`와 `OnRequest`에서는 재시도 없이 거부 결과를 모델에 돌려준다 (단 `OnRequest`에서 네트워크 승인 대상이면 예외). `codex-rs/core/src/tools/orchestrator.rs` 402~470행 [소스]
- 즉 승인은 "이 명령을 샌드박스 밖에서 돌릴지"를 정하는 장치이고, 샌드박스는 승인과 독립으로 항상 켜져 있다.

### 1.7 API 키 관리

- 에이전트 프로세스(샌드박스 밖)가 모델 호출 인증을 가진다. 인증 정보 저장 방식 중 하나는 `CODEX_HOME/auth.json` ("Persist credentials in CODEX_HOME/auth.json"). `codex-rs/config/src/types.rs` 156행 [소스]
- 자식 프로세스 환경은 `ShellEnvironmentPolicy`가 만든다. 단계: `inherit`(기본 `All`) → 기본 제외(`*KEY*`, `*SECRET*`, `*TOKEN*`) → `exclude` → `set` → `include_only`. 중요: 기본 제외 필터는 `ignore_default_excludes`가 `false`일 때만 적용되는데, 기본값이 `true`다. 즉 기본 설정에서는 환경 변수가 그대로 상속되고 키 필터는 꺼져 있다. `codex-rs/protocol/src/shell_environment.rs` 120~152행, `codex-rs/protocol/src/config_types.rs` 276~281행, `codex-rs/config/src/shell_environment_policy.rs` 136행 [소스]
- 기본 샌드박스(`workspace-write`)는 디스크 전체를 읽을 수 있으므로 `auth.json` 같은 파일을 읽지 못하게 막는 기본 규칙이 있는지 찾았으나 이 커밋에서는 찾지 못했다. 단, deny-read 정책 기능(`DenyReadValidator`)은 존재한다. 부재의 증명은 아니다.
- 선택 기능 `credential_masking`: 프록시가 MITM으로 요청의 placeholder를 실제 비밀로 치환하거나(헤더, 본문), AWS SigV4를 재서명한다. 샌드박스 안 명령은 더미 값만 본다. `codex-rs/network-proxy/README.md` "Native AWS signing and exact secret substitution" [소스]

## 2. Claude Code

Claude Code 본체는 비공개다. 아래는 공식 문서와, 문서가 "built on"이라 밝힌 오픈소스 `sandbox-runtime` 소스에 근거한다.

### 2.1 격리 경계

- 샌드박스는 Bash, PowerShell, Monitor가 실행하는 셸 명령과 그 자식 프로세스를 감싼다. Claude Code 프로세스 전체의 경계가 아니다. 기본값은 꺼짐이며 `/sandbox` 또는 `"sandbox": { "enabled": true }`로 켠다.
- Read/Edit/Write 도구는 샌드박스 밖이며 권한 규칙만 따른다. `denyRead`는 Read 도구를 막지 못하고 `allowedDomains`는 WebFetch를 제한하지 않는다. 훅, 로컬 MCP 서버, `apiKeyHelper` 등도 샌드박스 밖이다.
- 출처: https://code.claude.com/docs/en/sandboxing [공식문서]
- 공식문서 페이지의 뒤쪽 일부(문제 해결 절)는 읽지 못했다.

### 2.2 OS별 수단

- 문서: macOS는 Seatbelt, Linux/WSL2는 bubblewrap + socat(+ 선택 seccomp로 Unix 도메인 소켓 차단). 네이티브 Windows는 샌드박스 없이 실행되고 WSL1은 미지원. [공식문서]
- `sandbox-runtime`(srt) 소스: macOS는 `sandbox-exec`용 프로파일을 동적 생성(`src/sandbox/macos-sandbox-utils.ts`), Linux는 `bwrap --unshare-net` 기반(`src/sandbox/linux-sandbox-utils.ts`). Landlock 언급은 코드와 README에서 발견되지 않았다. [소스]
- srt에는 Windows(alpha) 백엔드가 있다. 전용 로컬 사용자 `srt-sandbox`로 프로세스를 실행하고, 그 SID에 대한 WFP egress 필터, write-restricted 토큰, 작업 트리 ACE를 쓴다. README "How It Works", "Platform Support". 문서상 Claude Code 본체의 네이티브 Windows는 아직 샌드박스가 없다고 되어 있어, srt의 Windows 지원이 Claude Code에 적용되는지는 확인하지 못했다. [소스][공식문서]
- 파일시스템: 쓰기는 작업 디렉터리, `$TMPDIR`, 추가 디렉터리에서만 허용. 읽기는 기본적으로 거의 전체 허용(`~/.ssh`, `~/.aws/credentials` 포함)이고 `filesystem.denyRead`로 막는다. `.claude/settings*.json`, `.mcp.json`, `.git/hooks`, `.bashrc` 등은 쓰기 영역 안에서도 쓰기 금지. [공식문서]

### 2.3 네트워크 정책

- 샌드박스 안 명령은 직접 나갈 경로가 없고, 호스트의 프록시를 거친다. 프록시가 `sandbox.network.allowedDomains`(기본 빈 목록)와 대조한다. macOS는 Seatbelt가 프록시 포트로의 연결만 허용, Linux는 네트워크 네임스페이스를 제거하고 Unix 소켓으로 프록시와 연결, Windows(srt)는 WFP 필터. srt README "Network Isolation" [소스][공식문서]
- 프록시를 쓰지 않는 도구(평문 `ssh`, 대부분의 DB 드라이버, UDP, ICMP)는 허용 호스트에도 연결하지 못한다. [공식문서]
- 허용 목록 밖 호스트는 권한 모드에 따라: `bypassPermissions` 허용, 기본/`acceptEdits` 프롬프트, auto 모드는 분류기, `dontAsk` 거부. `strictAllowlist`, `allowManagedDomainsOnly`, `deniedDomains`로 고정할 수 있다. [공식문서]

### 2.4 승인과의 연결

- 샌드박스 모드 두 가지: auto-allow(샌드박스 안 Bash는 프롬프트 없이 실행, deny 규칙과 내용 지정 ask 규칙은 유지)와 일반 권한 흐름. `/sandbox`는 권한 모드가 아니다. [공식문서]
- 탈출구: 샌드박스에서 실패하면 `dangerouslyDisableSandbox` 파라미터로 재시도하고, 이 재시도는 모드에 따라 "Bash command (unsandboxed)" 프롬프트가 뜬다. `"allowUnsandboxedCommands": false`로 끌 수 있고, `excludedCommands`는 영구적으로 샌드박스 밖에서 실행할 명령을 지정한다. 엔터프라이즈는 `failIfUnavailable: true`와 함께 관리형 설정으로 고정한다. [공식문서]
- Codex와 구조가 같다: 샌드박스가 기본, 승인은 "샌드박스 밖 실행" 허가.

### 2.5 API 키 관리

- 환경 변수는 기본적으로 상속된다. 내장 deny 목록은 없다. `sandbox.credentials.envVars`의 `deny`는 명령 전에 변수를 unset하고, `mask`는 프록시가 허용 호스트로 가는 요청에서 실제 값으로 치환한다(`injectHosts`로 범위 지정). `sandbox.credentials.files`도 `deny`/`mask`. 마스킹은 `network.tlsTerminate`가 필요하고, 저장소의 설정 파일이 아닌 사용자/관리형/`--settings` 범위에서만 유효하다. `CLAUDE_CODE_SUBPROCESS_ENV_SCRUB`는 모든 하위 프로세스에서 자격 증명을 제거한다. [공식문서]
- srt 소스에는 이에 대응하는 `credential-mask-env.ts`, `credential-mask-files.ts`, `credential-sentinel.ts`, `tls-terminate-proxy.ts`, `body-substitution.ts`, `aws-sigv4.ts`가 있다. 내용은 정독하지 않고 파일 존재만 확인했다. `src/sandbox/` [소스]
- Codex의 프록시 치환 기능과 같은 발상이다(placeholder를 샌드박스에 주고 프록시가 실제 값을 주입).

## 3. oh-my-pi

결론: OS 수준 샌드박스는 없다. 명령 격리가 아니라 도구 호출 승인과 비밀 난독화, 서브에이전트 작업 트리 격리가 있다. 이 저장소 문서에도 "approval is not a sandbox"라는 문구가 있다.

- OS 샌드박스 부재: 저장소를 `sandbox|seatbelt|bwrap|bubblewrap|landlock`로 검색했을 때 OS 샌드박스 구현은 없었고 매칭은 주로 테스트 픽스처, 일반 용어, "sandbox 디렉터리" 같은 경로 정책이었다. 부재는 검색 기반 판단이다. [소스] 문서의 명시: "approval is not a sandbox" (`docs/bash-tool-runtime.md` 217행), "API isolation, not a security sandbox" (`docs/tools/browser.md` 144행), "not a sandbox or a switch ..." (`docs/extension-loading.md` 144행), 인터셉터는 "best-effort ... not an execution-security boundary" (`docs/tools/bash.md` 181행).
- 승인 모델: 도구가 `read`/`write`/`exec` tier를 선언하고 `tools.approvalMode`가 `always-ask`, `always-ask-cached`, `write`, `yolo`(기본값) 중 하나다. 기본값이 `yolo`라 아무것도 묻지 않는다. `tools.restrictedFolders`는 `yolo`에서도 승인을 강제한다. 단 경로를 지정하지 않는 도구(`bash`, `eval`, `browser`, MCP)는 cwd로만 판정하고 명령 텍스트는 파싱하지 않는다. 위험 패턴(`rm -rf /`, 포크 폭탄, 원격 fetch 후 실행 등)은 override로 프롬프트를 강제한다. `docs/approval-mode.md` [소스]
- 서브에이전트 격리: `task.isolation.enabled`일 때 서브에이전트를 copy-on-write 워크트리(git worktree 또는 `ovnfs` 체크아웃)에서 실행하고 변경분을 패치/브랜치로 캡처한다. 코드 변경의 충돌 방지 장치이며, 호스트에서 명령을 격리하지는 않는다 [해석]. `packages/coding-agent/src/task/isolation-runner.ts`, `docs/tools/task.md` 127행
- 네트워크: 일반 명령에 대한 정책 없음. 브라우저 도구에만 `allowed_domains`가 있고 문서가 "not a sandbox"라고 못박는다. `docs/tools/browser.md` 75행
- API 키: (a) 비밀 난독화는 기본 꺼짐이며, 켜면 환경 변수 중 이름이 `KEY/SECRET/TOKEN/PASSWORD...` 패턴인 값과 여러 토큰 형식을 LLM 제공자로 가는 텍스트에서 placeholder로 바꾸고, 모델이 만든 도구 인자에서는 실행 전에 복원한다. 즉 보호 대상은 모델 쪽 노출이지 실행되는 코드가 아니다. 복원된 값은 명령에 들어간다. `docs/secrets.md` (b) auth broker/gateway: 자격 증명은 broker가 보유하고 gateway가 대신 제공자 요청을 보내며, 컨테이너 안 omp 같은 클라이언트는 액세스 토큰을 보지 못한다. 에이전트 코드로부터의 격리가 아니라 배포 구성이다. `docs/auth-broker-gateway.md` [소스]

## 4. PieCrust에 주는 시사점 (사실 기반 관찰, 결정 아님)

- 두 구현(Codex, Claude Code) 모두 경계는 "에이전트 프로세스 전체"가 아니라 "명령 단위"다. 글로서리의 "에이전트가 실행하는 모든 명령"과 같은 단위다. 하네스(모델 호출, 키 보유)는 샌드박스 밖에 있고, 그래서 키 보호는 자식 환경 변수 제거와 프록시 치환으로 푼다.
- 둘 다 macOS는 Seatbelt, Linux는 bubblewrap으로 수렴했다. Windows는 둘 다 가장 불완전하다.
- 승인과 샌드박스는 독립 축이고, 승인은 "샌드박스 밖 실행/네트워크 허용" 허가로 연결된다.
- oh-my-pi는 PieCrust가 하네스 후보로 삼을 때 샌드박스를 공급하지 않으므로 PieCrust가 전부 얹어야 한다. 이 항은 #1 지도의 판단 몫이다.

## 5. 확인하지 못한 것

- Codex Windows 백엔드(제한 토큰, elevated, MXC)의 내부 구현 세부.
- Codex `network_approval.rs`, `credential_broker` 코드의 정독(README 수준으로만 확인).
- Claude Code 본체(비공개) 동작은 공식문서로만 확인. 문서 뒤쪽 일부(문제 해결 절)는 읽지 못했다.
- srt의 자격 증명 마스킹 구현은 파일 존재만 확인.
- Codex `auth.json`이 기본 샌드박스에서 읽히는지 실측하지 않았다.
- 모든 검증은 소스 읽기이며 실행해보지 않았다.
