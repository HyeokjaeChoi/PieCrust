# 샌드박스는 비어 있는 정책에서 시작하고 `.git`은 허용 목록으로만 쓰게 한다

macOS에서 pi 1.10.0으로 대화 한 사이클 16가지와 막혀야 할 것 55가지를 확인하고 정했다([기록](../evidence/m0-s3-pi-macos-sandbox.md)).

- **읽기**: 운영체제, 개발 도구, Homebrew의 프로그램, Node와 pi 사본만 연다. 홈은 막는다. 워크스페이스의 `.env*`도 막고 예제 파일만 연다.
- **쓰기**: 워크스페이스와 세션 디렉터리뿐이다. 주입한 설정은 읽기 전용이다.
- **네트워크**: 프록시의 port 하나. 도메인, 저장소, `loopback_ports`의 기본값은 비어 있다.
- **`.git`**: 전부 읽기 전용이고 commit, branch, fetch, push, rebase에 필요한 이름만 쓴다. `.git/config`와 `.git/hooks`만 막는 방법은 시험한 함정 20가지를 막지 못했다.
- **개발 도구를 위한 예외**: 이름 있는 semaphore와 FSEvents를 연다. 테스트 도구와 파일 감시가 쓰고, 시험에서 읽을 수 없는 폴더의 사건은 새지 않았다.
- **디렉터리**: [마스터플랜 2.6절](../master-plan.md)의 배치를 그대로 쓴다. 정책 파일, 승인 기록, 잠금, token은 샌드박스가 닿지 못하는 곳에 둔다.

## Consequences

- `git config`, `remote add`, `push -u`, `git init`, `worktree add`가 안에서 실패한다. 사용자가 밖에서 하거나 세션을 시작하기 전에 준비한다.
- 이름별 `.git` 허용 목록은 macOS에서만 만들 수 있다. Linux의 규칙은 [ADR 0009](0009-sandbox-per-os.md)가 정한다.
- `.git` 규칙은 보강이지 경계가 아니다. 하위 폴더에 심은 bare 저장소, 열어 둔 rebase의 `exec`, 워크스페이스를 가리키는 사용자 설정, `Makefile` 같은 파일은 여전히 호스트에서 명령을 돌릴 수 있다. README에 적는다.
- macOS에서는 안에서 loopback에 서버를 띄우는 테스트가 실패한다. 넓히려면 소유자의 결정이 필요하다.
- 부모가 강제로 죽으면 떨어져 나간 자손이 갇힌 채 남는다. port와 token은 세션마다 새로 만들고 다시 쓰지 않으며, 다음 시작 때 남은 자손을 찾아 끝낸다.
- Seatbelt profile은 문서화되지 않은 기능에 기댄다. macOS를 올릴 때마다 거부 시험을 다시 돌린다.
- M1b 보안 검토 뒤 `.git` 규칙은 워크스페이스만이 아니라 샌드박스가 쓰는 **모든 곳**에 걸린다. `TMPDIR`에 만든 저장소를 옮기거나 index에서 `..`로 가리키면 호스트의 `git status`가 명령을 돌렸다. 그래서 `git init`과 `git clone`은 `TMPDIR`에서도 실패한다. 워크스페이스 뿌리도 bare 저장소가 될 수 있어서 뿌리의 `HEAD`를 막고, 그 파일이 이미 있으면 세션을 시작하지 않는다.
- 경로 규칙으로 닫지 못한 것이 남아 있다. 안에서 꾸민 `index`에 `../x`나 `.git/config`가 있으면 호스트의 `git checkout .`과 `git restore .`이 그 자리에 쓴다. 꾸민 ref는 commit이 밖에 새 파일을 만들게 한다. 샌드박스가 써야 하는 파일의 내용이라 이름으로는 막을 수 없다([기록](../evidence/m0-s3-pi-macos-sandbox.md)).
