# M1b session이 실제로 하는 것

2026-12-23에 macOS(arm64) 한 대에서 돌렸다. pi 1.10.0, node 24.22.1. 실제 pi가 실제 Seatbelt 샌드박스 안에서 돌고, 바깥은 이 기계의 가짜 TLS 모델 서버다. **실제 키, 실제 Keychain, 실제 API는 한 번도 쓰지 않았다.** 따라서 제품 바이너리 `piecrust-session`은 컴파일만 했다. Keychain을 읽기 때문이다.

직접 보려면 `cargo run -p piecrust-session --example one_turn`. 스트리밍한 답과, 샌드박스 안에서 돈 `bash` 명령의 결과를 찍고 0으로 끝난다. Linux와 Windows에서는 까닭을 찍고 1로 끝난다.

## 1. 되는 것과 막히는 것

테스트는 모두 `crates/session/tests/assembly/macos`에 있다. "짝"은 같은 시도가 허용된 곳에서는 된다는 것도 같은 테스트가 본다는 뜻이다.

| 시도 | 결과 | 테스트 |
|---|---|---|
| 정책에 적은 loopback port, 그 옆 port | 붙는다, 거부 | `cp04_loopback_port_beside_a_listed_one_is_reached_from_a_session` |
| 다른 세션의 proxy port, 파일, token, 프로세스 | 모두 거부. 자기 것은 된다(짝). 샌드박스 밖에서 남의 token을 쓰면 401 | `cp04_session_uses_the_proxy_files_or_processes_of_another` |
| linked worktree에서 commit | 된다. 주 checkout의 branch, index, 파일은 그대로다. **처음에는 틀린 말이었다.** 공용 `.git`이 열려 있어서 보안 검토가 주 checkout의 branch와 index를 옮겼다(A1). 같은 순서를 테스트로 옮겼다 | `cp05_linked_worktree_starts_without_its_repository`, `cp04_session_in_a_linked_worktree_moves_the_main_checkout` |
| 호스트의 `.git`에 설정, hook, 꾸민 `index`, ref, object를 심고 사용자가 `git status`, `add .`, `add -A`, `checkout .`, `commit`을 부름 | 26가지 모두 돌지 않고 밖에 쓰지 않는다. 샌드박스 없이 심으면 걸린다(짝) | `cp04_host_git_obeys_what_was_planted_in_its_directory` (`crates/sandbox`) |
| 시작 도중에 `.git`을 다른 저장소로 바꿔치기 | 시작을 거부. commit을 꺼낼 때 바뀌어 있어도 거부 | `cp05_repository_that_is_swapped_during_the_start_is_opened`, `cp04_commits_go_to_a_repository_that_took_the_place_of_the_users` |
| 안에서 한 commit | turn이 끝나면 사용자의 branch에 있고 화면이 알린다 | `cp04_commit_of_the_session_does_not_reach_the_users_branch`, `cp04_commits_of_a_turn_are_out_only_at_the_end_or_not_told` |
| 그사이 사용자가 commit, reset, branch 전환, stage를 함 | 사용자의 것은 그대로다. 옮길 수 없는 commit은 `refs/piecrust/`에 있다 | `cp04_branch_that_the_user_moved_is_moved_back`, `cp04_uncommitted_work_of_the_user_is_lost` |
| pi가 도는 동안과 끝나는 단계마다(bundle, 검사용 저장소, pack, index, 디렉터리 삭제) 세션 프로세스를 `kill -9` | 다음 시작이 나머지를 꺼내고 디렉터리를 지운다. 새 세션은 그 commit에서 시작한다. 사용자가 버린 commit은 돌아오지 않는다 | `cp04_commits_are_lost_when_the_session_process_dies`, `cp04_commit_that_the_user_threw_away_comes_back_after_a_crash` |
| 죽은 세션이 남긴 commit이 검사에서 거부됨 | 다음 세션은 시작한다. 디렉터리는 남고, 있는 동안 시작할 때마다 알린다 | `cp04_commits_of_a_dead_session_hold_up_the_next_or_are_not_told` |
| 사용자가 에이전트의 commit을 `git reset`으로 버린 뒤 에이전트가 또 commit | branch는 그대로이고 새 commit은 `refs/piecrust/`에 있다. 합치면 ref가 사라지고, fast-forward였으면 다음 commit부터 다시 따라간다 | `cp04_commit_that_the_user_threw_away_comes_back_with_the_next` |
| 하위 폴더에 bare 저장소를 심고 끝나거나 죽음 | 세션 끝이나 다음 시작이 `HEAD`의 이름을 바꾸고 알린다. 사용자가 그사이 clone한 저장소는 그대로다 | `cp04_bare_repository_that_a_session_leaves_runs_code_on_the_host`, `cp04_repository_left_in_the_workspace_runs_code_on_the_host` |
| 죽은 세션의 commit을 꺼낸 뒤 그 시작이 거부됨 | 거부하는 까닭과 함께 commit이 어디 있는지 알린다 | `cp04_commits_of_a_dead_session_are_not_told_when_the_next_does_not_start` |
| `.env`, `src/.ENV.Local`, `denied_paths`의 파일을 commit이나 stash에 넣음(이름만, merge로 옛 내용을, 죽은 세션이) | branch와 index는 그대로이고 `refs/piecrust/`에 있다. 사용자의 다음 `git commit -a`, `git stash`, `git checkout .` 뒤에도 파일은 그대로이고 내용은 object가 되지 않는다. 예제 파일과, 저장소에서 빼는 commit은 옮긴다(짝) | `cp04_commit_takes_over_a_file_that_the_sandbox_closes`, `cp04_commit_of_a_closed_file_is_taken_for_an_open_one` (`policy`) |
| branch를 옮기는 순간에 사용자가 같은 내용을 commit | 사용자의 commit이 남고 `git status`가 깨끗하다 | `cp04_commit_of_the_user_at_the_same_moment_is_taken_back` |
| 사용자의 디스크에 폴더로 있는 자리에 파일을 넣은 commit(그 폴더에 `.env`가 있다), 죽은 세션이 남긴 것도 | 보관만 한다. 사용자의 `git checkout .`과 `git reset --hard` 뒤에도 `.env`가 있다. 폴더가 디스크에서도 파일로 바뀌었거나 마지막 commit에서 다시 폴더면 옮긴다(짝) | `cp04_file_in_place_of_a_folder_takes_a_closed_file_away` |
| git이 만들지 않는 tree: `.git`(파일과 폴더), `.GIT`, `.g<U+200C>it`, `git~1`, `.git `, `..`, symlink인 `.gitmodules` | 꺼내지 않고 알린다. branch는 그대로다. symlink인 `.gitattributes`는 옮긴다(짝) | `cp04_tree_with_a_name_that_git_refuses_is_brought_out` |
| HFS+ 디스크의 워크스페이스, 세션 디렉터리, `write_paths` | 시작을 거부. 거기서는 `.g<U+200C>it`이 `.git`이다(짝) | `cp04_session_starts_on_a_disk_with_other_names_for_git` (`crates/sandbox`) |
| 워크스페이스 안 다른 저장소의 token, 그 `.git`의 mode | 안에서 찾지 못한다. 바꾸지 못한다 | `cp06_token_in_the_settings_of_the_users_repository_is_found_inside`, `cp04_git_directory_is_made_where_the_sandbox_writes` |
| branch 이름에 넣은 PieCrust의 말투와 보이지 않는 공백 | 따옴표 안에 escape로 나온다. git이 되풀이한 것도 같다 | `cp04_name_of_a_branch_speaks_for_piecrust` |
| 2.33.8이라고 답하는 git | git 없이 시작하고 필요한 버전(2.34)을 알린다 | `cp04_git_too_old_for_bringing_commits_out_is_used` |
| 안에서 `git stash` | 세션이 끝날 때 나와 보관된다. 사용자가 고치던 것이 거기에만 있을 수 있다 | `cp04_work_that_the_session_put_aside_is_lost` |
| 다른 저장소를 가리키게 꾸민 `.git` 여섯 가지: 파일, 남의 worktree, 워크스페이스 안의 가짜 저장소, symlink, named pipe 둘 | 시작을 거부 | `cp05_forged_git_link_opens_another_repository` |
| probe가 실패한 시작 | 세션 디렉터리도 listener도 남지 않는다 | `cp05_refused_start_leaves_something_behind` |
| 표식 키를 안쪽 환경, 화면 상태, 세션과 워크스페이스의 모든 파일, 모든 프로세스의 인수와 환경에서 찾기 | 없다. 같은 검색이 token은 찾는다(짝) | `cp06_llm_key_is_found_inside_the_sandbox` |
| 안쪽의 `curl`이 token으로 직접 보낸 요청: `mcp_servers`, 서버 도구, 메시지 안의 도구 정의, URL 이미지 | 400. pi와 같은 본문은 200(짝). 모델 서버에는 통과한 것만 닿았다 | `cp06_llm_request_that_reaches_another_host_leaves_a_session` |
| 다른 사용자에게 열린 파일, 이미 열려 있던 상태 디렉터리 | 없다, 시작을 거부 | `cp06_session_files_are_open_to_other_users` |
| 깨졌거나 모르는 key나 디스크에 없는 경로가 있거나 symlink이거나 named pipe이거나 너무 큰 정책 파일 | 시작을 거부하고 어느 파일이나 경로인지 말한다. 파일이 없으면 빈 정책이다 | `cp07_policy_file_that_is_not_understood_starts_a_session` |
| 정책이 허용한 host, 그 밖의 host | tunnel이 열린다, 403 | `cp07_host_outside_the_policy_file_is_reached_from_a_session` |
| 도는 turn의 세션 프로세스를 `kill -9` | 협조적인 자손이 남지 않는다 | `cp08_descendant_outlives_a_killed_turn` |
| 세션 프로세스에 INT, TERM, HUP | 세션을 평소 순서로 끝낸다. 프로세스도 디렉터리도 port 기록도 남지 않는다 | `cp08_stopped_session_process_leaves_something_behind` |
| `kill -9`로 죽은 세션이 있던 자리에서 다음 세션을 시작 | 죽은 세션의 디렉터리만 사라진다. 옆에서 도는 세션의 것은 그대로다(짝) | `cp08_files_of_a_killed_session_stay` |
| 안쪽에서 닫거나 잠근 파일, 1,500단까지 재 본 깊은 디렉터리 | 모두 지운다. 정말 지울 수 없으면 어느 디렉터리인지 알리고 다음 시작이 다시 지운다 | `cp08_code_inside_keeps_its_directory_from_being_removed`, `cp08_files_of_a_session_outlive_it` |
| `Started`를 끝내지 않고 버림 | `end()`와 같은 순서로 끝난다 | `cp08_dropped_session_leaves_its_files` |
| 남은 자손이 아는 port를 시스템이 다시 줌 | 쓰지 않고 다른 port를 받는다 | `cp08_session_gets_a_port_that_a_survivor_knows` |
| `setsid`와 이중 fork로 떨어져 watcher까지 죽인 자손 | 살아남지만 바깥 파일과 네트워크에 닿지 못하고, 다음 세션의 proxy도 쓰지 못한다 | `cp08_survivor_reaches_files_or_the_next_session` |
| `bash`가 도는 동안 중단 | 명령이 끝나고 세션은 다음 프롬프트를 받는다 | `cp08_abort_leaves_the_command_running` |
| 명령의 자식이 pi의 kill을 빠져나간 채 pi가 중단을 확인 | 그 자식도 끝난다. 그 전 실행이 남긴 서버는 산다(짝) | `cp08_command_that_outran_the_kill_lives_on_after_an_abort` |
| 샌드박스를 지켜보는 프로세스를 멈춰 놓고 중단을 확인 | 5초 뒤 세션을 끝내고 남은 것이 있을 수 있다고 알린다 | `cp08_stopped_watcher_holds_an_abort` |
| 중단을 무시하는 하네스, 무시하면서 출력을 쏟는 하네스 | 기한(5초)이 지나면 세션을 끝낸다 | `cp08_harness_that_ignores_an_abort_runs_on`, `cp08_flood_from_the_harness_holds_off_the_deadline` |
| 15 MB짜리 기록을 끝없이 쓰는 하네스 | 같은 runtime의 다른 일과 세션을 읽는 일이 밀리지 않고, 메모리는 300 MB 아래다 | `cp09_flood_of_large_records_holds_up_the_process_or_fills_its_memory` |
| 내용 조각이 4,096개보다 많은 메시지 | 그 기록만 건너뛴다 | `cp09_message_of_countless_parts_is_taken_apart` |
| stdin을 읽지 않는 하네스, 스스로 끝난 하네스 | 세션을 끝내고 까닭을 남긴다 | `cp09_harness_that_does_not_read_holds_the_session`, `cp09_harness_that_is_gone_leaves_the_session_open` |

안전장치를 손으로 하나씩 빼서 해당 테스트가 실패하는 것을 보았다. 기한 없음, 기록이 올 때마다 기한을 미룸, 가득 찬 쓰기 줄을 기다림, 중단을 pi에 전하지 않음, 링크를 따라 파일을 엶, 키를 세션 파일에 씀, 세션 디렉터리를 지우지 않음, 파일 권한 0644, 디렉터리 권한을 보지 않음. mutation 시험은 돌리지 않았다. 바꾼 코드가 이 기계에서 실제로 돌기 때문이다.

CI의 `macos-26` runner에서도 이 테스트가 모두 통과했다([51252356339](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51252356339)). **그 실행은 빨강이다.** `sandbox`의 `cp04_program_inside_gets_the_raised_descriptor_limit`가 실패했다. 그 테스트는 자기를 다시 띄울 때 shell이 `DYLD_*` 변수를 지워 준다고 믿는데, 변수가 남으면 `harden_process`가 이미 thread가 있다며 거부한다. `LD_X=1`을 주면 이 기계에서도 똑같이 실패한다. 제품이 아니라 테스트의 문제이고, 자식에게 환경을 물려주지 않으면 통과한다.

## 2. 시작 시간

`boundary::start`를 부른 때부터 잰다. release로 빌드한 `one_turn`을 30번 돌렸다. 다른 작업이 함께 도는 기계였고 그때 1분 load는 11에서 20이었다.

| 구간 | 중앙값 | 가장 빠름 | 가장 느림 |
|---|---|---|---|
| 정책 읽기, 디렉터리, proxy, probe, pi 띄우기까지 | 20 ms | 19 ms | 37 ms |
| pi가 첫 프롬프트를 받았다고 답할 때까지 | 310 ms | 296 ms | 607 ms |

세션 전용 git 디렉터리가 이 값에 더해진다. 아래는 debug 정보를 둔 채 최적화한 빌드로 직접 만든 저장소에서 쟀다. load는 6에서 11이었고, 시작과 끝은 보안 검토의 수정까지 넣은 뒤 load 3에서 5 사이에 다시 쟀다. 작은 저장소는 파일 1개와 commit 2개, 큰 저장소는 파일 5만 개와 commit 5,001개(`.git` 104 MB)이고 git이 무시하는 파일 10만 개가 더 있다.

| 구간 (중앙값) | 작은 저장소 | 큰 저장소 |
|---|---|---|
| 시작, git 있음 / 없음 | 54 / 20 ms | 460 / 363 ms |
| 안에서 첫 `git status` / 그 뒤 | 0.23 / 0.01초 | 0.38 / 0.14초 (호스트 0.11초) |
| turn 끝에 새 commit이 없음 | 49 ms | 44 ms |
| commit 하나를 꺼냄 | 0.29초 | 0.33초 |
| 100 MB / 1 GB를 꺼냄 | 3.4 / 15초 | 3.7초 / 재지 않음 |
| 세션 끝, 한 것이 없음 / commit 하나 | 0.11 / 0.33초 | 0.32 / 0.44초 |
| 그 가운데 저장소를 찾는 시간, 시작 / 끝 | 1 ms 미만 | 277 / 274 ms |

큰 저장소의 시작은 저장소를 찾는 일이 정한다. 이름 16만 개를 훑는다. probe와 같이 돌지만 probe는 20 ms면 끝난다.

거의 전부가 pi 자신의 시작이다. S3에서 샌드박스 안의 pi만 쟀을 때 0.2에서 0.4초였다. load가 30을 넘을 때는 1.7초까지 걸린 적이 있다.

## 3. 조립하다가 드러난 것

- **세션 token은 `agent/models.json`의 `apiKey`로 충분하다.** 환경 변수의 키가 없어도 pi 1.10.0은 그 값을 `x-api-key`로 보낸다.
- **git이 세션 안에서 전혀 돌지 않았다.** `/etc/gitconfig`를 읽다가 "Operation not permitted"로 끝난다. git은 "없음"만 넘어간다. `GIT_CONFIG_NOSYSTEM=1`과 `GIT_ATTR_NOSYSTEM=1`을 넣어 고쳤다. 이름과 메일은 넣지 않으므로 commit하려면 에이전트가 직접 준다.
- **`.git`이 symlink이면 다른 저장소가 열렸다.** `.git`은 안쪽 코드가 쓰는 곳에 있고, 그때 샌드박스는 거기서 나온 저장소에 쓰기를 열었다. 지금은 object를 읽는 것만 연다. 이제 링크를 따라가지 않고, 연 파일이 보통 파일인지 본다. named pipe가 시작을 붙잡던 것도 이것으로 막는다.
- **pi가 중단을 확인해도 명령이 남는 일이 있었다.** macOS는 프로세스 그룹의 구성원에게 signal을 하나씩 보낸다. pi는 `SIGSTOP`과 `SIGKILL`을 잇달아 보내지만, 그때 fork 중이던 자식은 둘 다 놓친다. 셸이 죽고 자식 `sleep`만 부모 1로 남은 것을 `ps`로 보았다. 고치기 전에는 `cp08_abort_leaves_the_command_running`이 510번 중 3번, fork 시점을 kill 언저리에 흩어 놓으면 200번 중 4번 이렇게 실패했다. 고친 뒤에는 450번과 500번 중 한 번도 남지 않았다.
- **시작에 끝이 없었다.** probe는 시스템 서비스에 묻고, 그 답이 오지 않으면 시작이 끝없이 기다렸다. 이제 probe는 10초 뒤에 죽고 까닭이 남는다(`cp05_probe_that_hangs_holds_the_start`). 디스크를 읽는 나머지 부분은 30초 뒤에 `Refusal::TooSlow`로 거부한다. 답하지 않는 디스크를 만들 수 없어서 이 30초는 시험하지 않았다. 키를 묻는 동안에는 기한이 없다. 사람이 답해야 할 수 있기 때문이다.
- **안쪽에서 PieCrust인 척 말할 수 있었다.** PieCrust가 하는 말과 pi가 알린 오류가 같은 항목(`Item::Problem`)이었고, pi의 stderr는 PieCrust의 문장 뒤에 이어 붙었다. 이제 PieCrust의 말은 `Item::Announcement`뿐이고, stderr는 `Item::HarnessStderr`로 따로 온다(`cp09_code_inside_speaks_as_piecrust`). UI는 이 항목을 다른 항목이 흉내 낼 수 없는 모양으로 그려야 한다. `one_turn`이 쓰는 stream에는 그럴 방법이 없어서 PieCrust의 말을 넣지 않고, 제품 바이너리가 끝난 뒤 자기 stderr에 쓴다.
- **끝난 세션이 디렉터리를 남겼다.** 안쪽 코드가 `chmod 500`만 해도 지우기가 조용히 실패했고, `kill -9`나 Ctrl-C로 끝난 세션의 것은 아무도 지우지 않았다. 이제 세션 프로세스는 자기 디렉터리의 잠금(`flock`)을 끝까지 쥐고, 다음 시작은 잠금이 풀린 것만 지운다. 잠그는 파일은 디렉터리 옆에 있다. 디렉터리 자체를 잠그던 때에는 남은 자손이 그 잠금을 쥐고 지워지지 않게 할 수 있었다. 지우는 일은 시스템의 `rm`, `chflags`, `chmod`가 그 디렉터리에만 쓸 수 있는 샌드박스 안에서 한다. 남은 자손이 그 사이에 링크를 끼워 넣어도 바깥 파일은 바뀌지 않는다. 다음 시작이 여기에 쓰는 시간은 모두 5초까지다.
- **끝난 세션의 port를 다음 세션이 받을 수 있었다.** 남은 자손은 자기가 아는 port에만 닿으므로, 그 port가 다시 쓰이면 다른 세션의 proxy에 닿는다. 이제 pi를 띄우기 전에 port를 `~/.piecrust/ports`에 적고, 아무것도 남지 않았을 때만 지운다. macOS는 49152부터 65535까지를 차례로 주므로 원래도 드문 일이었다.
- **안쪽의 출력이 세션 프로세스 전체를 붙잡았다.** 15 MB짜리 기록이 이어지면 하나에 50 ms쯤 걸리는 변환이 쉬지 않고 돌아, proxy와 같은 thread의 다른 일이 몇 초씩 밀렸다. 이제 loop는 제 thread에서 돌고, 큰 기록은 세션의 사본에 적용한 뒤 바꿔 넣는다. 읽은 것이 기다리는 줄은 한 칸이라 기록 하나의 상한(16 MiB)이 줄의 상한이다. 메모리의 대부분은 살아 있는 것이 아니라 macOS가 돌려받지 않은 빈 덩어리였다. 줄 buffer를 다시 써서 없앴다. 그래서 가장 길었던 줄만큼(16 MiB까지)은 세션 끝까지 쥐고 있다. 빈 조각 60만 개를 담은 기록은 풀면 몇백 MB가 되어서 조각 수에 상한을 두었다.

  | 6초 동안 끝없이(opt-level 3) | 다른 일이 밀린 최댓값 | 세션을 읽으려고 기다린 최댓값 | footprint 최댓값 |
  |---|---|---|---|
  | 1 MB 글 15개짜리 기록, 고치기 전 | 8.2초 | (다른 일과 함께 밀림) | 1,622 MB |
  | 같은 것, 고친 뒤 | 1.3~5.1 ms (세 번) | 0.2 ms | 213~264 MB |
  | 빈 조각 60만 개짜리 기록, 고치기 전 | 37 ms | (다른 일과 함께 밀림) | 3,119 MB |
  | 같은 것, 고친 뒤 | 1.3~5.5 ms | 0.1 ms 아래 | 21 MB (기록을 건너뛴다) |

- **node가 `~/.local/bin`이나 `~/bin`에 있으면 시작을 거부한다.** 샌드박스에는 node 설치 디렉터리의 `bin`, `lib`, `include`, `share`가 읽기로 열리는데, 그 자리에서는 `~/.local`이나 홈에 있는 남의 것이 된다(`cp04_node_in_a_shared_directory_opens_the_home_to_the_sandbox`).

## 4. 확인하지 못했거나 남는 것

| 무엇 | 지금 |
|---|---|
| Keychain에서 키 읽기, 제품 바이너리 | 컴파일만 했다. 소유자의 키가 필요하다. 키를 묻는 순서는 가짜 함수로 확인했다. 정책이나 워크스페이스, 프로그램의 자리로 거부되는 시작은 키를 묻지 않는다(`cp06_key_is_read_for_a_session_that_is_refused`) |
| 실제 모델 | 돌리지 않았다. S5에서 본다 |
| Linux, Windows | 조립한 세션의 테스트는 없다. 이 기계에서 `cfg`를 바꿔 컴파일해 보니 `one_turn`과 제품 바이너리가 까닭을 찍고 1로 끝났다. 그 OS에서 돌린 것은 아니다 |
| 죽은 세션이 남긴 아주 큰 commit | 다음 시작은 25초까지만 꺼낸다. 이 기계에서 1 GB가 15초였다. 넘으면 디렉터리가 남고 시작할 때마다 알린다. 끝난 turn의 commit은 이미 나와 있다 |
| 시작하는 도중에 세션 프로세스가 signal로 멈춤 | 죽은 세션에서 막 꺼낸 commit은 저장소에 있지만 화면에 뜨지 않는다 |
| 사용자의 branch를 옮긴 직후 수 ms 안에 죽음 | PieCrust가 거기까지 옮겼다는 것을 잊는다. 다음 시작 전에 사용자가 그 commit을 버리면 되살아난다 |
| 닫힌 파일에 닿는 다른 길 | 에이전트가 `.gitignore`에서 `.env`를 빼는 것은 평범한 편집이라 막지 않는다. 그 뒤 사용자가 `git add .`을 하면 `.env`가 commit된다. 이미 commit한 `.env`는 object로 읽힌다. `.env`가 든 폴더를 commit이 나올 때만 다른 데로 옮겨 두면 그 자리에 파일을 넣은 commit도 branch에 오른다. 폴더가 돌아온 뒤의 `git checkout .`은 그것을 `.env`째 지운다. 내용은 새지 않는다 |
| 2.54보다 오래된 git | 이 기계에는 2.54.0뿐이라 돌려 보지 못했다. 2.34가 필요하다는 것은 git의 소스와 release note에서 읽었다 |
| git의 시간 제한, 검사용 bundle의 크기 제한 | 넘었을 때를 따로 시험하지 않았다. 답이 너무 길 때 git과 그 자식이 모두 끝나는 것은 시험한다(`cp04_git_that_is_stopped_leaves_its_helpers_at_work`) |
| 떨어져 나간 채 남은 자손 | 찾지 않는다. 갇힌 채 정책의 loopback port에는 계속 닿는다. ADR 0006의 "다음 시작 때 찾기"는 아직 없다 |
| `~/.piecrust/ports`의 목록 | `kill -9`나 남은 자손이 있을 때마다 하나씩 는다. 재시작해도 줄지 않는다. 줄 수 있는 port가 16,384개라 지금은 그대로 둔다 |
| 시작하는 도중의 INT, TERM, HUP | 시작을 그만두고 1로 끝난다. 이 길은 시험하지 않았다. 그때 만들던 디렉터리는 남더라도 다음 시작이 지운다 |
| `nohup`으로 띄운 `piecrust-session` | HUP을 다시 받아들이므로 터미널을 닫으면 끝난다 |
| 끝난 세션의 pi 기록 | 세션 디렉터리와 함께 지운다. 재개(M2a)에는 옮길 곳이 필요하다 |
| proxy의 listener가 죽었을 때 | proxy가 알리는 길이 생기면 `Loop::until_over`에 까닭 하나로 넣는다. 자리만 남겼다 |
| `bash` 도구의 시간 초과 | pi가 같은 방법으로 죽이므로 같은 틈이 있다. 사용자가 중단하지 않으면 빠져나간 자식은 배경 프로그램처럼 세션 끝까지 산다 |
| 중단한 실행이 앞서 띄운 서버 | 함께 끝난다. 남는 것은 그 실행이 시작되기 전부터 있던 것뿐이다 |
| 출력이 끊이지 않을 때의 기한 | 5초보다 늦을 수 있다. 명시적인 시계 확인을 빼면 한 번은 24.7초였지만, 테스트는 늦음이 아니라 끝남만 본다 |
| node 설치 디렉터리 안의 `etc/npmrc` | 이제 읽히지 않는다(`cp04_secret_beside_node_is_read`). 거기에 registry 설정을 둔 사용자는 안쪽 npm에서 그 설정을 잃는다 |

## 5. 소유자가 정할 것

- **Keychain 항목의 접근 목록.** `security add-generic-password`로 만든 항목은 만든 프로그램인 `/usr/bin/security`를 믿는다고 알려져 있다. 그러면 같은 사용자의 다른 프로그램도 그 명령으로 묻지 않고 읽을 수 있다. 그래서 안내하는 명령에 `-T ""`를 붙이고 `-U`를 뺐다. 전에 만든 항목은 제 목록을 지니므로 먼저 지우라고 안내한다. **이 문단은 모두 시험하지 않았다.** 이 프로젝트는 지금 실제 Keychain을 건드리지 않는다. `-T ""`로 만든 항목을 읽을 때 macOS가 묻는지, 허락이 다시 빌드한 바이너리에도 남는지 확인해야 한다. 샌드박스 안에서는 Keychain에 닿지 못한다.
- **정책 파일의 자리.** `~/Library/Application Support/PieCrust/workspaces/<워크스페이스 경로>/policy.toml`로 했다. 워크스페이스마다 하나이고 공통 정책은 없다.
- **5초.** 중단을 확인하지 않는 pi를 끝낼 때까지의 기한이다. S3에서 잰 pi의 중단은 2 ms였다.
- **`security-framework` 3.7.0.** Keychain을 읽는 새 의존성이다. 2026-02-20에 나왔고, 함께 오는 crate까지 모두 MIT 또는 Apache-2.0이다.
