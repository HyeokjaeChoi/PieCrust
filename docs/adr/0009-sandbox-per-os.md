# Linux는 bwrap과 seccomp로 가두고 Windows는 WSL2로 지원한다

pi 1.10.0을 세 환경의 샌드박스에 넣고 대화 한 사이클과 막혀야 할 것을 시험해서 정했다([기록](../evidence/m0-s3-linux-windows.md)). Linux와 WSL2에서는 사이클 17가지와 거부가 모두 통과했다. Windows 네이티브의 AppContainer는 막을 것은 막았지만 pi가 프롬프트 하나를 끝내지 못했다. Git Bash가 뜨지 않고 `NUL`이 닫혀 있으며, Node의 자식 pipe와 경로 해석도 깨진다. 우리가 고칠 수 없는 곳이 다섯 군데다.

- **macOS**: Seatbelt. [ADR 0006](0006-default-sandbox-policy.md)의 규칙을 그대로 쓴다.
- **Linux**: 설치된 `bwrap`에 seccomp 필터를 더한다. `bwrap`만으로는 vsock socket, 물려받은 session keyring, io_uring이 열려 있다.
- **Windows**: 앱 전체를 Linux 빌드로 WSL2 안에서 돌린다. "호스트"는 그 WSL 배포판이다. Windows 네이티브 빌드는 이유를 보이고 시작을 거부한다.
- **Linux의 `.git`**: 세션마다 **사본 `.git`** 을 준다. 호스트의 object는 읽기 전용으로 빌리고 config, hook, index, ref는 넣지 않는다. mount는 이미 있는 경로만 막을 수 있어서 ADR 0006의 이름별 허용 목록을 만들 수 없다. 이름을 막는 방식에서는 함정 22가지 중 셋이 호스트에서 명령을 돌렸고 사본에서는 하나도 돌지 않았다.

## Consequences

- Linux와 WSL2에서는 에이전트의 commit이 바로 보이지 않는다. 세션 프로세스가 bundle로 받아 검사하고 사용자의 branch로 옮긴다. 새 submodule 링크가 든 commit은 거부한다. 사용자가 그사이 만든 commit과 어긋나는 경우를 M4에서 정한다.
- 샌드박스를 띄운 thread가 끝나면 `bwrap`도 죽는다. 세션과 수명이 같은 thread에서 띄운다.
- 세션을 시작한 뒤에 생긴 `.env`는 Linux에서 읽을 수 있고, 워크스페이스 안에 호스트가 만든 Unix socket에도 닿는다. mount의 한계라 README에 적는다.
- `loopback_ports`는 Linux에서 1024 이상만 쓸 수 있다. 샌드박스 안에서 loopback에 서버를 띄우는 일은 Linux에서는 되고 macOS에서는 안 된다.
- Windows named pipe, Job Object, Windows용 GUI 설정은 만들지 않는다. WSL2의 TUI와 GUI에서 한글 입력이 되는지는 아직 모른다.
- Node가 libuv 1.53.0을 담아 나오고 나머지 네 군데가 풀리면 Windows 네이티브를 다시 본다.
