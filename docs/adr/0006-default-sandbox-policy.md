# 샌드박스는 비어 있는 정책에서 시작하고 호스트의 `.git`에는 아무것도 쓰지 못한다

macOS에서 pi 1.10.0으로 대화 한 사이클 16가지와 막혀야 할 것 55가지를 확인하고 정했다([기록](../evidence/m0-s3-pi-macos-sandbox.md)).

- **읽기**: 운영체제, 개발 도구, Homebrew의 프로그램, Node와 pi 사본만 연다. 홈은 막는다. 워크스페이스의 `.env*`도 그 이름으로는 막고 예제 파일만 연다. git에 들어간 적이 있는 내용은 막지 못한다. 호스트의 object를 읽을 수 있어서 commit한 `.env`, stage하거나 stash한 것, 다른 branch의 파일이 안에서 읽힌다. README에 적는다.
- **쓰기**: 워크스페이스와 세션 디렉터리뿐이다. 주입한 설정은 읽기 전용이다.
- **네트워크**: 프록시의 port 하나. 도메인, 저장소, `loopback_ports`의 기본값은 비어 있다.
- **`.git`**: 호스트의 것은 object만 읽을 수 있고 아무것도 쓰지 못한다. 세션은 세션 디렉터리에 있는 전용 git 디렉터리에서 일하고, commit은 세션 프로세스가 검사해서 사용자의 저장소로 옮긴다([ADR 0009](0009-sandbox-per-os.md)). 처음에는 git에 필요한 이름만 쓰게 했다. 함정 20가지를 막았지만, 안에서 꾸민 `index` 하나로 사용자의 `git checkout .`이 워크스페이스 밖에 쓰고 `.git/config`를 바꿨고 다음 `git status`가 심은 프로그램을 돌렸다(재현했다).
- **개발 도구를 위한 예외**: 이름 있는 semaphore와 FSEvents를 연다. 테스트 도구와 파일 감시가 쓰고, 시험에서 읽을 수 없는 폴더의 사건은 새지 않았다.
- **디렉터리**: [마스터플랜 2.6절](../master-plan.md)의 배치를 그대로 쓴다. 정책 파일, 승인 기록, 잠금, token은 샌드박스가 닿지 못하는 곳에 둔다.

## Consequences

- `git config`, `remote add`, `push -u`, branch와 rebase가 안에서 된다. 전용 디렉터리에만 남으므로 설정과 tag는 세션이 끝나면 사라진다. `git init`, `git clone`, `worktree add`는 실패하고 submodule과 워크스페이스 안의 다른 저장소에는 git이 없다. 다른 저장소의 `.git/config`에는 token이 있을 수 있어서 읽지 못하게 한다. `git init`을 돌려주려면 임시 폴더를 별도 볼륨에 둬야 한다. 소유자에게 묻는 중이다.
- 호스트의 `.git`을 닫아도 남는 길이 있다. 워크스페이스를 가리키는 사용자 설정(`core.hooksPath=.husky`)과 `Makefile` 같은 파일은 여전히 호스트에서 명령을 돌릴 수 있다. 하위 폴더에 심은 bare 저장소는 세션이 끝날 때 무력화하고([ADR 0009](0009-sandbox-per-os.md)), 그때까지와 `write_paths`에서는 열려 있다. README에 적는다.
- macOS에서는 안에서 스스로 loopback에 듣는 프로그램과 테스트가 실패한다. port를 열어 주면 LAN에도 열리므로 넓히지 않는다. Node의 서버와 거기에 붙는 client는 듣지 않고도 되게 한다([ADR 0012](0012-built-in-browser.md)).
- 부모가 강제로 죽으면 떨어져 나간 자손이 갇힌 채 남는다. port와 token은 세션마다 새로 만들고 다시 쓰지 않으며, 다음 시작 때 남은 자손을 찾아 끝낸다.
- Seatbelt profile은 문서화되지 않은 기능에 기댄다. macOS를 올릴 때마다 거부 시험을 다시 돌린다.
- **읽기를 열지 않은 곳은 macOS에서도 없는 것처럼 보인다.** node, pnpm, corepack, Next.js는 워크스페이스의 모든 위 폴더에서 파일을 찾고, "없다" 대신 "허용하지 않는다"를 받으면 멈춘다. Seatbelt는 거부하는 규칙에 `(with errno ENOENT)`를 받는다. 파일이 있든 없든 답이 같아서 이름이 있는지도 알려 주지 않는다. Linux에서는 mount하지 않은 경로가 이미 그렇게 답한다. 고르지 않은 것: 정한 이름이 있는지만 알려 주는 규칙(`file-test-existence`, pnpm에 쓰던 것)은 그 이름이 있다는 사실을 알리고, 실제로 있으면 도구가 여전히 멈춘다. `file-read-metadata`는 크기와 시각까지 알린다. 샌드박스 밖에서 푸는 방법은 사용자의 폴더에 파일을 만들거나 도구마다 설정을 준다. 이 표현도 문서에 없다. 모르는 macOS는 profile을 거절해서 세션이 시작하지 않는다. 열린 곳 안에서 따로 닫은 것(`.env`, `.git`, `denied_paths`)은 전처럼 "허용하지 않는다"고 답한다. 대신 에이전트는 닫힌 바깥 파일과 없는 파일을 구별하지 못한다. 읽기만 하는 git의 샌드박스는 그대로 "허용하지 않는다"고 답한다. git은 설정이 `include`한 파일이 없으면 건너뛰고, 닫혀 있으면 멈추기 때문이다.
- `.git`이라는 이름은 워크스페이스만이 아니라 샌드박스가 쓰는 **모든 곳**에서 만들거나 옮기거나 바꿀 수 없다. `TMPDIR`에서 만든 저장소를 워크스페이스로 옮기면 사용자의 `git add .` 뒤에 명령이 돌기 때문이다. `.git`이 없는 워크스페이스에서는 뿌리와 그 위 폴더의 `HEAD`도 막는다. 폴더 자체가 bare 저장소가 되기 때문이고, 그 파일이 이미 있으면 세션을 시작하지 않는다.
- 규칙은 이름을 글자로 견준다. HFS+는 `.g<U+200C>it`도 `.git`으로 찾아 주므로 거기서는 뚫렸다(보안 검토가 재현했다). 그래서 워크스페이스, 세션 디렉터리, `write_paths`가 APFS가 아니면 시작하지 않는다. 대소문자는 규칙이 가린다.
- 안의 코드는 닫힌 파일을 열지 못해도 그 이름을 commit에 넣을 수 있다. 그런 commit은 사용자의 branch로 가지 않는다([ADR 0009](0009-sandbox-per-os.md)).

## 검사

- 정책은 비어 있는 것에서 시작한다: `cp07_empty_policy_file_allows_something`, `cp06_empty_policy_gives_the_credential_to_a_repository`
- 홈은 읽지 못하고 `.env*`는 예제만 읽는다: `cp04_secret_outside_the_workspace_is_read`, `cp04_dotenv_file_is_read`
- 쓰기는 워크스페이스와 세션 디렉터리뿐이고, 넣은 설정과 PieCrust의 파일은 바꾸지 못한다: `cp04_file_outside_the_workspace_is_written`, `cp04_piecrust_state_or_injected_settings_are_changed`
- 네트워크는 proxy의 port로만 나간다: `cp04_udp_or_unix_socket_leaves_the_sandbox`, `cp04_port_beside_a_listed_loopback_port_is_reached`
- 호스트의 `.git`에 쓰지 못하고, 안에서 꾸민 것이 호스트의 git에 닿지 않는다: `cp04_objects_of_the_users_repository_are_changed`, `cp04_host_git_obeys_what_was_planted_in_its_directory`
- `.git`이라는 이름은 쓰는 곳 어디에도 만들지 못하고, APFS가 아니면 시작하지 않는다: `cp04_git_directory_is_made_where_the_sandbox_writes`, `cp04_session_starts_on_a_disk_with_other_names_for_git`
- 안에서 평소의 git 일이 된다: `cp04_ordinary_git_work_inside_is_refused`
- 닫힌 파일을 담은 commit은 사용자의 branch로 가지 않는다: `cp04_commit_takes_over_a_file_that_the_sandbox_closes`
- 워크스페이스 위의 이름은 없는 것처럼 보인다: `cp04_name_above_the_workspace_tells_whether_it_is_there`
- port는 다시 쓰지 않는다: `cp08_session_gets_a_port_that_a_survivor_knows`
- 이름 있는 semaphore와 FSEvents를 연다. 규칙이 빠지면 시작하지 않는다: `cp05_sandbox_without_semaphore_rule_starts_a_session`, `cp05_sandbox_without_file_event_rule_starts_a_session`
- 검사 없음: FSEvents로 읽을 수 없는 폴더의 사건이 새지 않는 것. 그것을 보는 시험이 없다.
- 검사 없음: macOS를 올릴 때마다 거부 시험을 다시 돌리는 것. 사람의 절차다.
