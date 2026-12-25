# Linux는 bwrap과 seccomp로 가두고 Windows는 WSL2로 지원한다

pi 1.10.0을 세 환경의 샌드박스에 넣고 대화 한 사이클과 막혀야 할 것을 시험해서 정했다([기록](../evidence/m0-s3-linux-windows.md)). Linux와 WSL2에서는 사이클 17가지와 거부가 모두 통과했다. 다만 WSL2에서 본 것은 `/mnt/c`가 mount되지 않는다는 것뿐이다. 워크스페이스가 `/mnt/c`에 있으면 열려 있었고, M4부터 시작을 거부한다. Windows 네이티브의 AppContainer는 막을 것은 막았지만 pi가 프롬프트 하나를 끝내지 못했다. Git Bash가 뜨지 않고 `NUL`이 닫혀 있으며, Node의 자식 pipe와 경로 해석도 깨진다. 우리가 고칠 수 없는 곳이 다섯 군데다.

- **macOS**: Seatbelt. 규칙은 [ADR 0006](0006-default-sandbox-policy.md)에 있다.
- **Linux**: 설치된 `bwrap`에 seccomp 필터를 더한다. `bwrap`만으로는 vsock socket, 물려받은 session keyring, io_uring이 열려 있다.
- **Windows**: 앱 전체를 Linux 빌드로 WSL2 안에서 돌린다. "호스트"는 그 WSL 배포판이다. 워크스페이스와 `write_paths`도 그 안에 있어야 한다. Windows 드라이브에서는 대소문자만 바꾼 이름이 가린 파일을 연다. Windows 네이티브 빌드는 이유를 보이고 시작을 거부한다.
- **두 OS의 `.git`**: 세션마다 **전용 git 디렉터리**를 준다. 호스트의 object는 읽기 전용으로 빌리고 config, hook, index, ref는 넣지 않는다. 호스트의 `.git`에는 아무것도 쓰지 못한다. mount는 이미 있는 경로만 막을 수 있어서 Linux에서는 이름별 허용 목록을 만들 수 없었다. macOS에서는 만들 수 있었지만, 이름이 맞는 `index`의 **내용**으로 호스트의 git을 속일 수 있어서 버렸다([ADR 0006](0006-default-sandbox-policy.md)).
- **보이는 방법은 OS마다 다르다.** Linux는 전용 디렉터리를 `.git` 자리에 mount한다. macOS에는 mount가 없어서 `PATH` 맨 앞의 작은 `git`이 `--git-dir`과 `--work-tree`를 붙인다. 안전은 Seatbelt 규칙이 지키고 이 파일은 기능만 맡는다. 그것을 거치지 않는 도구는 저장소를 읽지 못할 뿐이다. Linux에도 같은 자리에 같은 `git`이 있다. 워크스페이스 안의 닫힌 저장소에서 부른 git은 위로 올라가 워크스페이스의 저장소에 commit하므로, 멈추고 까닭을 말한다. `GIT_DIR` 환경 변수는 쓰지 않는다. 임시 폴더의 `git add .`이 워크스페이스의 파일을 세션의 branch에 commit했다.
- **꺼내는 단계는 하나다.** `boundary`의 `Commits::bring_out`을 두 OS가 같이 쓴다.

## Consequences

- 에이전트의 commit이 바로 보이지 않는다. 세션 프로세스가 turn이 끝날 때, 붙잡은 push를 보이기 전에, 세션이 끝날 때, 그리고 죽은 세션이 남긴 것은 다음 시작 때 꺼낸다. bundle은 샌드박스 안에서 만들고, 빈 저장소에서 `git index-pack --strict`로 푼다. `git fetch`는 2.46 전까지 bundle에 `fetch.fsckObjects`를 쓰지 않아서(`transport.c`로 확인했다) 버전마다 검사가 달라진다. git은 2.34부터 쓴다. 그 전의 `update-ref --stdin`은 답을 바로 내보내지 않아 branch를 잠근 채 기다릴 수 없다. 더 오래된 git이면 git 없이 시작하고 알린다. submodule 링크를 더하거나 바꾼 commit은 거부한다. 작업 파일은 쓰지 않는다. 예외는 사용자가 확인한 되돌리기 하나다([ADR 0013](0013-undo-opens-a-new-session.md)). 세션이 끝날 때는 안에서 `git stash`한 것도 꺼내 보관한다. 파일을 함께 쓰므로 사용자가 고치던 것이 거기에만 있을 수 있다. tag와 submodule 안의 commit은 나오지 않는다.
- 사용자의 branch는 지금의 끝이 에이전트 commit의 조상일 때만 비교 후 교체로 앞으로 옮긴다. 어긋나거나, 다른 branch나 worktree가 걸려 있거나, 사용자가 stage한 것과 부딪치면 `refs/piecrust/<세션>/`에 보관하고 알린다. 합치는 것은 사용자나 에이전트가 한다. branch는 `git update-ref --stdin`으로 먼저 잠그고 index를 고친 뒤에 옮긴다. index를 먼저 고치고 되돌리던 때에는, 같은 순간에 사용자가 한 commit이 index에서 되돌려졌다.
- 샌드박스가 닫은 파일(`.env*`, 워크스페이스 안의 `denied_paths`)을 더하거나 바꾼 commit은 앞으로 옮길 수 있어도 보관한다. branch에 오르면 그 파일이 tracked가 되어, 사용자의 다음 `git commit -a`가 내용을 세션에 내주고 `git checkout .`이 덮어쓴다(재현했다). 에이전트는 그런 파일을 열 수 없으므로 정직한 일은 잃지 않는다. 밖에서 받은 merge가 그런 파일을 바꾼 때가 예외이고, 알림이 파일 이름을 댄다. 그 파일을 저장소에서 빼는 commit은 옮긴다. commit 하나하나와, 사용자의 branch에 있던 것과의 전체 차이를 모두 본다. merge는 어느 부모와도 다르지 않게 옛 파일을 되살릴 수 있어서다.
- 사용자가 버린 commit은 되살리지 않는다. branch의 지금 끝이 PieCrust가 거기서 마지막으로 본 세션 commit의 **조상**이면 사용자가 일부러 뒤로 옮긴 것이다. 그러면 새 commit은 앞으로 옮길 수 있어도 보관한다. 보관한 것을 사용자가 합치면 ref를 지우고 그 commit부터 다시 센다. fast-forward로 합쳤으면 branch는 다시 에이전트를 따라간다. merge commit으로 합쳤으면 세션에 없는 commit이 생겼으므로 그 뒤도 보관한다.
- 저장소의 뿌리가 아닌 워크스페이스와 sparse checkout은 git 없이 시작하고 까닭을 알린다. 정책의 `read_paths`에 없는 곳에서 object를 빌리는 저장소도 같다.
- "사본에서는 함정이 하나도 돌지 않았다"는 사용자의 `git add`를 시험하지 않은 결과였다. 세션이 작업 폴더에 남긴 저장소는 사용자가 `git add .`이나 `git add -A`를 하면 다음 `git status`가 프로그램을 돌린다. macOS는 `.git`이라는 이름을 막는다. Linux는 막을 수 없고, bare 저장소로 꾸민 폴더는 두 OS 모두 막지 못한다. 그래서 `boundary::repositories`가 시작할 때 워크스페이스의 저장소를 적어 두고, 세션이 끝난 뒤나 다음 시작 전에 새로 생긴 것의 이름을 바꿔 무력화하고 알린다. macOS에서는 새 `.git`이 사용자의 것뿐이므로 건드리지 않는다. **세션이 도는 동안에는 열려 있다.** `write_paths`와 commit 안에 든 것은 찾지 않는다.
- 샌드박스를 띄운 thread가 끝나면 `bwrap`도 죽는다. 세션과 수명이 같은 thread에서 띄운다. AppArmor의 profile이 바뀌는 순간 kernel이 `bwrap`의 `--die-with-parent`를 지우므로, 안쪽의 첫 프로세스가 스스로 다시 건다.
- 세션을 시작한 뒤에 생긴 `.env`는 Linux에서 읽을 수 있고, 워크스페이스 안에 호스트가 만든 Unix socket에도 닿는다. mount의 한계라 README에 적는다.
- `loopback_ports`는 Linux에서 1024 이상만 쓸 수 있다. 샌드박스 안에서 loopback에 서버를 띄우는 일은 Linux에서는 되고 macOS에서는 안 된다.
- Windows named pipe, Job Object, Windows용 GUI 설정은 만들지 않는다. WSL2의 TUI와 GUI에서 한글 입력이 되는지는 아직 모른다.
- Node가 libuv 1.53.0을 담아 나오고 나머지 네 군데가 풀리면 Windows 네이티브를 다시 본다.

## 검사

- Linux는 bwrap에 seccomp를 더한다: `cp05_sandbox_without_system_call_filter_starts_a_session`, `cp04_kernel_interface_past_the_namespaces_is_used`, `cp04_key_of_the_user_is_listed`
- Windows 네이티브는 시작을 거부하고, WSL의 `/mnt/c`도 거부한다: `cp05_session_starts_where_no_sandbox_exists`, `cp04_name_in_another_spelling_reaches_what_is_covered`
- 세션마다 전용 git 디렉터리를 쓰고 `PATH` 앞의 `git`이 그것을 고른다: `cp04_objects_of_the_users_repository_are_changed`, `cp04_git_in_front_of_path_takes_another_repository_for_the_workspaces`
- commit은 검사해서 꺼내고, 오래된 git이면 git 없이 시작하며, submodule 링크는 거부한다: `cp04_bringing_commits_out_takes_what_git_cannot_read`, `cp04_git_too_old_for_bringing_commits_out_is_used`, `cp04_submodule_link_is_brought_out`
- 사용자의 branch는 앞으로만 옮기고, 버린 commit은 되살리지 않으며, 작업 파일은 쓰지 않는다: `cp04_commit_of_the_session_does_not_reach_the_users_branch`, `cp04_branch_that_the_user_moved_is_moved_back`, `cp04_commit_that_the_user_threw_away_comes_back_with_the_next`, `cp04_uncommitted_work_of_the_user_is_lost`
- 닫힌 파일을 담은 commit은 보관하고, stash도 꺼낸다: `cp04_commit_takes_over_a_file_that_the_sandbox_closes`, `cp04_work_that_the_session_put_aside_is_lost`
- 뿌리가 아닌 워크스페이스, sparse checkout, 밖의 object를 빌리는 저장소는 git 없이 시작한다: `cp04_session_without_git_shows_another_repository_or_is_not_explained`
- 세션이 남긴 저장소를 무력화한다: `cp04_repository_left_in_the_workspace_runs_code_on_the_host`
- Linux의 `loopback_ports`는 1024 이상이다: `cp05_port_that_nobody_may_listen_on_starts_a_session`
- 검사 없음: `bwrap`의 `--die-with-parent`를 다시 거는 것, 샌드박스를 띄우는 thread. 그 순간을 만드는 시험이 없다.
- 검사 없음: WSL2의 한글 입력. 적은 대로 아직 모른다.
