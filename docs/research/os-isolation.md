# OS별 격리 수단 조사 (issue #3)

조사일: 2026-12-05. 질문: macOS, Linux, Windows에서 프로세스를 격리하는 수단은 무엇이고 무엇을 막을 수 있는가. 출처는 공식 문서·소스 저장소·man page를 우선했고, 2차 출처는 `[2차]`로 표시했다. 확인하지 못한 항목은 `[미확인]`으로 표시했다.

## 요약 표

| 수단 | OS | 파일 시스템 | 네트워크 | 사전 설치 | 시작 지연 | 상태 | 하네스 통째 래핑 |
|---|---|---|---|---|---|---|---|
| Seatbelt (`sandbox-exec`) | macOS | 경로 단위 allow/deny | 가능 (프로파일 규칙) | 없음 (OS 내장) | [미확인] | CLI는 DEPRECATED, 동작은 함 | 가능 (상속 여부는 [미확인]) |
| bubblewrap (bwrap) | Linux | mount namespace로 뷰 구성, ro/rw 선택 | net namespace로 전면 차단, 또는 proxy 경유 | `bwrap`, unprivileged user namespace | [미확인] | 활발 | 가능 |
| Landlock | Linux 5.13+ | 경로 계층 단위 | TCP bind/connect (ABI 4), UDP (ABI 10) | 없음 (커널 기능, 부팅 시 비활성일 수 있음) | [미확인] | 커널 기능, 계속 확장 | 가능 (자기 자신 제한) |
| seccomp | Linux 3.17+ | 직접 제한 불가 (syscall 번호/인자 값만 봄) | socket 계열 syscall 차단으로 간접 제한 | 없음 | [미확인] | 커널 기능 | 가능 (자식에 상속) |
| 컨테이너 (Docker/Podman) | Linux 네이티브, macOS/Windows는 VM 경유 | 이미지 + 선택한 mount | 네트워크 namespace, 설정 가능 | 엔진 설치 | [미확인] | 활발 | 가능하나 harness를 이미지에 넣어야 함 |
| Apple `container` | macOS 26+, Apple silicon | VM 안 Linux 컨테이너 | VM 네트워크 | `container` 설치 | 문서에 수치 없음 | 신규, macOS 26 이상만 지원 | 가능 (harness를 이미지에 넣음) |
| microVM (Firecracker 등) | Linux + KVM | 게스트 디스크 | 게스트 NIC | KVM, VMM | 수치는 2차 출처만 | 활발 | 가능 |
| AppContainer | Windows | ACL로 허용한 곳만 | capability 단위 (Internet, Intranet, server) | 없음 | [미확인] | OS 기능 | 대상을 AppContainer로 시작해야 함 |
| Job Object | Windows | 제한 불가 | 제한 불가 | 없음 | [미확인] | OS 기능 | 가능 (자원/수명 제어 용도) |
| Restricted token | Windows | ACL 검사 대상 축소 | 직접 제한 불가 | 없음 | [미확인] | OS 기능 | 가능 |
| Windows Sandbox | Windows Pro 이상 | 별도 VM, 폴더 매핑 | 기본 켜짐, `.wsb`로 끔 | 기능 활성화 | "몇 초" | OS 기능 | VM 안에 harness 전체 설치 필요 |
| WSL2 | Windows | Linux VM | VM NAT | WSL 설치 | [미확인] | 활발 | harness를 WSL 안에서 돌리면 Linux 수단 사용 |
| 원격 샌드박스 | 전 OS | 원격 VM | 원격 | 계정, 네트워크 | 수백 ms ~ 수 초 `[2차]` | 서비스별 | harness를 원격에 두거나 명령만 원격 실행 |

## macOS

### Seatbelt (`sandbox-exec`)

- `sandbox-exec` man page는 "The `sandbox-exec` command is **DEPRECATED**"라고 명시하고, 대신 App Sandbox를 쓰라고 안내한다. 옵션은 `-f`(프로파일 파일), `-n`(사전 정의 프로파일), `-p`(명령줄 프로파일), `-D`(파라미터). 출처: [sandbox-exec(1)](https://keith.github.io/xcode-man-pages/sandbox-exec.1.html) (Apple man page 미러 `[2차 미러]`).
- 프로파일 언어는 SBPL(Scheme의 부분집합)이며 OS에서 공식 문서화되지 않았다. `sandbox_init_with_parameters` 같은 함수는 공개 헤더에 없다. `(deny default)`로 시작해 `subpath`, `path`, `process-exec*`, `mach-lookup`, `sysctl-read` 등을 허용하는 식이다. 출처: [Chromium Seatbelt design](https://chromium.googlesource.com/chromium/src/+/main/sandbox/mac/seatbelt_sandbox_design.md).
- 실사용 사례: Codex는 macOS에서 내장 Seatbelt 프레임워크를 쓰고 별도 설치 없이 동작한다고 문서화한다. 출처: [Codex sandboxing](https://learn.chatgpt.com/docs/sandboxing). Anthropic `sandbox-runtime`도 macOS에서 `sandbox-exec`와 동적 생성 Seatbelt 프로파일을 쓴다. 출처: [anthropic-experimental/sandbox-runtime](https://github.com/anthropic-experimental/sandbox-runtime).
- 파일 시스템: sandbox-runtime은 읽기는 기본 허용 후 deny, 쓰기는 기본 거부 후 allow 모델을 쓰고, macOS에서는 git 스타일 glob을 지원한다. 같은 출처.
- 네트워크: sandbox-runtime은 macOS 프로파일이 특정 localhost 포트(호스트 측 HTTP/SOCKS5 proxy)로만 통신하도록 허용하고, 도메인 allowlist는 proxy가 강제한다. unix socket은 기본 차단. 같은 출처. 즉 도메인 단위 제어는 Seatbelt가 아니라 proxy 계층의 몫이다.
- 약화 옵션 주의: `allowLocalBinding`은 sandbox된 명령이 proxy를 우회해 localhost에 직접 닿게 하고, `enableWeakerNetworkIsolation`은 `trustd`를 유출 경로로 열고, `allowAppleEvents`는 코드 실행 격리를 없앤다. 같은 출처.
- 유지보수 상태: CLI는 deprecated이지만 Codex와 sandbox-runtime이 현재 의존한다. Apple이 제거 시점을 밝힌 문서는 확인하지 못했다 `[미확인]`.
- 하네스 통째 래핑: 프로파일이 자식 프로세스에 상속되고 되돌릴 수 없다는 것은 일반 지식이며, 위 Chromium 문서는 이를 다루지 않는다 `[미확인]`. 하네스 전체에 적용하면 모델 API 호출용 네트워크가 필요하므로 명령용 프로파일과 달라야 한다 (설계 쟁점, 후속 ticket 대상).

### Apple `container`

- Apple silicon Mac 필요, macOS 26 이상 대상이며 이전 버전은 지원하지 않는다. Linux 컨테이너를 경량 VM으로 실행하고 OCI 이미지를 쓴다. 출처: [apple/container](https://github.com/apple/container). 시작 지연 수치는 문서에 없다.

### 그 외 (macOS)

- Docker Desktop: 최근 3개 메이저 macOS 지원, RAM 4GB 이상, 대기업(직원 250명 초과 또는 매출 1,000만 달러 초과)은 유료. 출처: [Docker Desktop Mac 설치](https://docs.docker.com/desktop/setup/install/mac-install/). 컨테이너가 VM에서 도는지는 이 페이지에 명시되지 않았다 `[미확인]`.
- Podman: daemonless, rootless 지원, VM 관리는 `podman-machine(1)`이 맡는다(macOS에서 VM을 쓴다는 것은 명령 존재로부터의 추론). rootless 네트워크는 `pasta` 필요. 출처: [podman(1)](https://docs.podman.io/en/latest/markdown/podman.1.html).
- Virtualization framework(VM 직접 구동): 문서 본문을 확인하지 못했다 `[미확인]`.

## Linux

### bubblewrap

- unprivileged user namespace 필요, setuid 모드는 제거됨. 빈 mount namespace를 만들고 호출자가 보일 경로를 고른다(ro 가능, 기본 `nodev`). PID/IPC/UTS namespace 분리, 네트워크는 loopback만 제공, seccomp 필터 수용, `PR_SET_NO_NEW_PRIVS` 설정. 출처: [bubblewrap README](https://github.com/containers/bubblewrap).
- 보안은 인자에 전적으로 달려 있다(기성 정책 아님). TIOCSTI 주입은 `--new-session` 또는 seccomp로 막아야 하고, 안으로 bind한 D-Bus 소켓 등은 권한 상승 경로가 될 수 있다. 같은 출처.
- Codex Linux 구현: 기본 파일 시스템 샌드박스는 bwrap, `--ro-bind / /` 위에 쓰기 가능 루트만 bind하고 `.git`, `.codex` 등은 다시 읽기 전용으로 덮는다. user/PID namespace를 분리하고 네트워크 제한 시 net namespace도 분리한다. 이후 `PR_SET_NO_NEW_PRIVS`와 seccomp를 적용해 네트워크 syscall, `io_uring`, (파일 시스템 제한 정책에서) `AF_VSOCK`를 막는다. PATH의 `bwrap`을 먼저 쓰고 없으면 번들본으로 대체하며, 시작 시 bwrap 부재나 user namespace 불가를 경고한다. WSL2는 일반 bwrap 경로, WSL1은 미지원. 출처: [codex-rs/linux-sandbox README](https://github.com/openai/codex/blob/main/codex-rs/linux-sandbox/README.md).
- Codex 문서는 bwrap이 없을 때 번들 helper가 unprivileged user namespace를 요구하고 일부 Ubuntu는 AppArmor 프로파일이 필요하다고 한다. 출처: [Codex sandboxing](https://learn.chatgpt.com/docs/sandboxing). sandbox-runtime은 Ubuntu 24.04+에서 `kernel.apparmor_restrict_unprivileged_userns=0`이 필요할 수 있다고 한다. 출처: sandbox-runtime README.
- 네트워크 우회: Codex와 sandbox-runtime 모두 net namespace 안에서 호스트 proxy(Unix 소켓 + 브리지)로만 나가게 한다. Codex 투명 TCP는 IPv6, `/dev/net/tun`, `bwrap` on PATH를 추가로 요구하며 UDP/QUIC/ICMP는 범위 밖. 출처: 위 두 문서.
- sandbox-runtime 제약: `bubblewrap` 0.5.0+ 권장, `socat`, `ripgrep` 필요. Linux에서 `denyRead` glob은 래핑 시점에 존재하는 항목으로만 전개되어 이후 생성 파일은 보호되지 않는다. 중첩 user namespace(Chromium sandbox, rootless podman, 중첩 bwrap)는 기본 실패. 출처: sandbox-runtime README.
- 하네스 통째 래핑: 가능. 다만 래핑된 안에서는 중첩 sandbox가 막힌다(위).

### Landlock

- Linux 5.13에서 도입. 비특권 프로세스가 스스로를 제한한다(no_new_privs 필요). 파일 시스템 접근 권한(실행, 읽기/쓰기, 디렉터리 조작, truncate 등), TCP bind/connect(ABI 4), UDP(ABI 10), abstract UNIX socket과 signal 범위(ABI 6), capability/namespace 권한(ABI 12)을 다룬다. 지원 여부는 `landlock_create_ruleset(NULL, 0, LANDLOCK_CREATE_RULESET_VERSION)`로 확인하며 ENOSYS는 미지원, EOPNOTSUPP은 부팅 시 비활성이다. 비활성이면 `lsm=landlock,...` 부팅 인자가 필요하다. 출처: [Landlock 커널 문서](https://docs.kernel.org/userspace-api/landlock.html).
- 한계: `chdir`, `stat`, `chmod`, `chown` 등 일부 파일 연산은 아직 제한 불가, `/proc/<pid>/fd/*`는 명시 제한 불가, 중첩 16겹 제한, `chroot`는 막지 않음. 같은 출처.
- Codex는 Landlock을 legacy로 취급한다: 파일 시스템 제한 정책에서는 app-server Unix socket을 격리하지 못해 거부하며 bwrap을 기본으로 쓴다. 출처: Codex linux-sandbox README. 즉 Landlock 단독은 bwrap보다 약한 선택지로 본다.
- 하네스 통째 래핑: 자기 자신을 제한하는 모델이라 가능. 적용 후 해제 불가는 일반 지식 `[미확인]`.

### seccomp

- syscall 번호와 인자 값(포인터가 가리키는 메모리는 못 봄)을 BPF로 필터. `no_new_privs` 또는 `CAP_SYS_ADMIN` 필요. fork/clone/execve를 거쳐 상속. 3.17 도입(`USER_NOTIF` 5.0 등). allow-list 권장. 필터당 4096 명령 한도. 출처: [seccomp(2)](https://man7.org/linux/man-pages/man2/seccomp.2.html).
- 파일 경로 같은 포인터 인자는 검사하지 못하므로 파일 시스템 제한 수단이 아니라 syscall 표면 축소 수단이다 (man page의 "인자 값만 본다"로부터의 추론). 네트워크는 `socket` 등 syscall 차단으로 간접 제한(Codex가 이렇게 사용).

### 컨테이너, gVisor, microVM

- Podman: Linux에서는 VM 없이 rootless로 동작(위 podman(1) 참고).
- gVisor: 유저 공간 커널(Sentry)이 syscall을 가로채고 `runsc`가 OCI 런타임. syscall이 많은 워크로드는 느릴 수 있고 일부 syscall/`/proc`은 미구현. 출처: [gVisor docs](https://gvisor.dev/docs/).
- Firecracker: KVM 사용 microVM, jailer가 cgroup/namespace 장벽을 두고 권한을 버린 뒤 실행, 스레드별 seccomp 필터. 공식 README는 부팅 시간 수치를 주지 않고 지원 호스트는 EC2 metal의 AL2/AL2023로 표기한다. 출처: [Firecracker README](https://github.com/firecracker-microvm/firecracker/blob/main/README.md). 따라서 macOS와 Windows 로컬에서 직접 쓰기 어렵다(지원 표로부터의 추론).

## Windows

- AppContainer: 파일/레지스트리는 허용 부여한 곳만 쓰기 가능(읽기는 덜 제한적), 네트워크는 Internet/Intranet/server 단위로 부여, 프로세스·창·자격증명·장치도 격리. 출처: [AppContainer isolation](https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-isolation). 기존 프로젝트 디렉터리를 쓰게 하려면 ACL 부여가 필요하다(추론).
- Restricted token: `CreateRestrictedToken`으로 privilege 제거, deny-only SID, restricting SID 지정. 일반 앱도 자신의 제한 토큰으로 프로세스를 만들 수 있고, UI 공격 방지를 위해 별도 desktop 사용을 권고. 출처: [Restricted Tokens](https://learn.microsoft.com/en-us/windows/win32/secauthz/restricted-tokens).
- Job Object: 프로세스 묶음의 자원 제한(working set, priority, CPU rate), UI 제한, 일괄 종료(`KILL_ON_JOB_CLOSE`), 회계. 연결은 해제 불가, Windows 8+에서 중첩 가능. 파일 시스템·네트워크 제한 항목은 문서 목록에 없다. 출처: [Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects). 격리가 아니라 수명·자원 관리 수단이다.
- Windows Sandbox: Hyper-V 기반 일회용 VM, Pro/Enterprise/Education만(Home 미지원), 닫으면 모든 상태 삭제, 시작은 "몇 초", 네트워크 기본 켜짐(`.wsb`로 끔), 동시 여러 인스턴스 불가. 호스트 소프트웨어는 안에 없다. 출처: [Windows Sandbox](https://learn.microsoft.com/en-us/windows/security/application-security/application-isolation/windows-sandbox/). 명령 단위 샌드박스로는 부적합하고 일회성 환경용이다(추론).
- WSL2: 경량 유틸리티 VM에서 실제 Linux 커널 실행, 배포판은 PID/mount/user namespace를 따로 갖고 네트워크 namespace와 커널은 공유. WSL2는 Windows 10 1903+ 또는 11. WSL1은 syscall 변환 계층이라 호환성이 낮다. 출처: [WSL 소개](https://learn.microsoft.com/en-us/windows/wsl/about), [WSL 버전 비교](https://learn.microsoft.com/en-us/windows/wsl/compare-versions). WSL 안에서는 위 Linux 수단(bwrap 등)을 쓸 수 있다(Codex가 그렇게 함).
- Codex의 Windows 구현(실사례): `mxc`(Windows 11 24H2/25H2 특정 빌드, 관리자 설정 불필요), `elevated`(전용 저권한 사용자 + 파일 권한 + 방화벽 규칙 + 로컬 정책 변경, 관리자 승인 설정 필요), `unelevated`(제한 토큰 + ACL, 별도 사용자 없음, 네트워크 격리 약함, deny-read 미지원). 레거시 두 모드는 UI 격리용 private desktop 사용. 출처: [Codex Windows sandbox](https://learn.chatgpt.com/docs/windows/windows-sandbox). 이 사례는 Windows에 단일 정답 수단이 없고 환경별로 여러 구현이 필요함을 보여준다.

## 원격 샌드박스

- E2B: sandbox마다 Firecracker microVM, 템플릿은 미리 부팅한 VM 스냅샷이고 생성은 스냅샷 복원. 출처: [E2B infra README](https://raw.githubusercontent.com/e2b-dev/infra/main/README.md)와 검색 결과 요약 `[2차]`.
- 시작 지연 `[2차]`: 벤더 주장 약 150 ms, 제3자 측정 생성 717 ms / 재개 662 ms (LogRocket 비교), 일시중지 재개 약 1초 (Fly.io 비교 글의 E2B 문서 인용). 공식 1차 수치는 확인하지 못했다.
- 로컬 파일 동기화 방식, 비용, 오프라인 사용 불가는 이번 범위 밖이다. UI와 하네스를 원격에 둘지는 후속 결정 대상이다.

## 하네스 통째 래핑 vs 명령 단위

- 명령 단위: Codex가 이 방식이다. 문서상 샌드박스는 에이전트가 띄우는 명령(git, 패키지 매니저, 테스트 러너 포함)에 적용된다. 출처: [Codex sandboxing](https://learn.chatgpt.com/docs/sandboxing). sandbox-runtime도 `wrapWithSandbox(command)`로 명령 문자열을 감싸는 구조다.
- 하네스 통째 래핑은 seccomp(상속), Landlock(자기 제한), bwrap/Seatbelt(실행기), 컨테이너/VM, WSL2 모두 기술적으로 가능하지만, 하네스가 모델 API와 통신하고 자기 설정과 세션을 읽고 써야 하므로 허용 범위가 명령용 정책보다 넓어진다. 따라서 명령 단위 정책이 격리의 본체이고 통째 래핑은 보조라는 것이 이번 조사의 판단이다(추론, 후속 설계 ticket에서 확정).

## 미확인 항목

- 각 수단의 시작 지연 실측: 1차 출처에 수치가 없고 이번에 측정하지 않았다.
- Seatbelt 프로파일의 상속·되돌림 불가 여부, Landlock 적용 후 해제 불가 여부: 가져온 문서에 서술이 없다.
- `sandbox-exec` 제거 시점에 대한 Apple 공지.
- Apple Virtualization framework 문서 본문, Docker Desktop의 VM 구조 서술.
- Codex macOS Seatbelt 프로파일 세부(소스 미열람). Codex가 seccomp를 쓴다는 점은 linux-sandbox README로 확인했으나 sandboxing 문서에는 언급이 없다.
