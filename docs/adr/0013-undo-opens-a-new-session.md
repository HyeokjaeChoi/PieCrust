# 되돌리기는 새 세션을 열고, 파일은 옆으로 옮긴 뒤에만 바꾼다

대화를 앞으로 되돌리는 것과 갈라내는 것은 같은 일이다. 그 메시지 앞까지의 기록으로 **새 세션**을 연다. 지금 세션은 기록과 함께 목록에 그대로 남는다. 그래서 대화를 되돌려도 잃는 것이 없고, 되돌리기를 취소하는 것은 앞 세션을 여는 것이다.

파일은 원할 때만 함께 되돌린다. 약속은 하나다. **사용자의 파일과 commit을 잃지 않는다.** 파일을 되돌리는 도중에 사용자가 저장해도 그렇다.

- 프롬프트를 보내기 직전과 에이전트가 쉴 때 워크스페이스의 파일을 PieCrust의 저장소에 담는다. 이 저장소는 워크스페이스 밖에 있고 사용자의 `.git`과 아무것도 나누지 않는다.
- 바꿀 목록을 먼저 보인다. 처음에 골라 둔 것은 **에이전트가 도는 동안에만 바뀌었고 에이전트의 편집 도구가 고친 파일**이다. 명령이 바꾼 파일, 에이전트가 쉴 때나 다른 세션이 돌 때도 바뀐 파일은 보이기만 하고, 사용자가 고를 수 있다. 보인 뒤에 무엇이든 바뀌었으면 하지 않는다.
- 바꿀 때는 지금 파일을 먼저 **옆 이름으로 옮기고**, 담아 둔 것과 같은지 본 뒤에 지운다. 있는 파일 위에 쓰는 단계가 없다.
- 쓰는 프로그램은 변경 패널이 쓰는 것과 **같은 하나**다. 워크스페이스만 보이는 샌드박스에서 돌고, 부르는 곳이 둘이다. [ADR 0009](0009-sandbox-per-os.md)의 "작업 파일은 쓰지 않는다"에 대한 예외는 이 프로그램 하나다.
- 되돌리기 전의 파일은 **돌아가는 길**로 30일 동안 남고, 용량을 줄이는 정리에서 빠진다. 앞 세션과 새 세션 어느 쪽에서나 되돌리기를 취소할 수 있다. 두 세션을 모두 지우면 없어지고, 지우기 전에 그렇게 말한다.
- 도중에 멈추면(kill, 가득 찬 디스크) 이어서 하지 않는다. 다음 시작이 파일을 하나씩 보고 무엇이 되돌아갔고 무엇이 아닌지 말한다. 그 상태에서도 되돌리기를 취소할 수 있다.
- commit, branch, index는 건드리지 않는다. 에이전트의 commit도 그대로 있다. 되돌린 파일은 git에 고친 것으로 보인다.

## Considered Options

- **git에게 파일을 되돌리게 하기**(`read-tree -m -u`, `git stash apply`): 해 보니 git이 무시하는 파일을 말없이 덮어썼고, object가 하나 없으면 반만 되돌린 채 멈췄고, 쓰는 동안 저장한 파일을 잃었다. pi의 예제 `git-checkpoint`는 새 파일을 담지 않는다.
- **사용자의 object를 빌려 쓰기**(alternates): 첫 저장이 빠르고 작다. 사용자가 `git gc --prune=now`를 하면 지점이 깨지고 그 뒤로는 담지도 못했다.
- **에이전트의 편집 도구만 기록하기**: 가볍지만 `bash`가 바꾼 것을 모른다.
- **지금 세션의 기록을 고치기**: 되돌리기를 되돌릴 수 없다.
- **pi의 `fork` 쓰기**: 같은 session directory에 새 기록이 생겨 우리가 보관하는 기록과 갈라진다. 기록을 줄 단위로 자르는 것으로 충분한 것을 확인했다.

## Consequences

- 에이전트가 도는 동안 사용자가 고친 파일은 에이전트의 것과 구별하지 못한다. 목록에 보이고, 되돌리기 전의 내용은 저장소에 남는다.
- 남는 틈이 하나 있다. 옮긴 파일을 **연 채로** 있던 프로그램이 마지막 비교 뒤에 쓴 것은 잃는다. 되돌린 뒤에 계속 쓰는 것도 그렇다. 편집기처럼 이름으로 저장하는 프로그램에는 이 틈이 없다.
- git이 무시하는 파일(사용자의 `core.excludesFile`로 무시하는 것도), 정책이나 샌드박스가 막은 파일(`.env`), link, 16 MiB가 넘는 파일은 되돌리지 않는다. 안에 든 다른 저장소의 `.git`도 담지 않는다. 그 파일은 여느 파일로 담는다.
- 그때 정책이 막던 파일도 되돌리지 않는다. 담아 둔 것이 그때의 내용이 아닐 수 있다. 그때 `.git/info/exclude`가 무시하던 파일은 새로 생긴 것으로 보인다. 처음부터 골라 두지는 않는다.
- 에이전트가 만든 bare 저장소를 함께 고르면 처음에는 "그 사이 파일이 바뀌어" 되돌리지 않는다. 앞 세션이 끝날 때 PieCrust가 그 저장소의 이름을 바꾸기 때문이다. 목록을 다시 보고 고른다.
- 워크스페이스가 저장소의 하위 폴더면 그 위의 `.gitignore`는 보지 못한다.
- 파일의 사본이 워크스페이스 밖에 하나 더 생긴다. 30일 뒤에, 그리고 그 세션을 지울 때 없어진다.
- 파일 5만 개나 2 GiB가 넘는 폴더는 담지 않는다. 파일이 많은 폴더의 첫 저장은 오래 걸린다(이만 개에 16초). 그동안 보낸 프롬프트에는 지점이 없고, 화면이 그렇게 말한다.
- Linux에서는 파일을 담는 git이 프로그램을 띄우는 것을 샌드박스가 막지 못한다. git이 읽는 설정은 모두 PieCrust의 것이라 띄울 이유가 없고, 알려진 길을 모두 심은 시험이 그것을 본다. 띄우더라도 이 저장소와 워크스페이스 밖에는 쓰지 못한다.
- 되돌리려면 앞 세션이 끝나야 한다. 배경으로 돌던 작업과 터미널도 끝난다. 같은 폴더에서 다른 세션이 돌면 파일을 되돌리지 않는다. 파일 없이 갈라내는 것은 된다.
- 이미 나간 push, 호스트 명령, MCP 호출은 되돌리지 못한다.

## 검사

- 갈라낸 세션은 앞 세션을 바꾸지 않고, 고른 메시지 앞에서 끝난다: `cp21_branch_changes_the_earlier_session`, `cp21_model_hears_what_was_cut_off`, `cp21_branch_is_made_twice_or_half`
- 사용자의 파일을 잃지 않는다. 그사이 바뀐 파일은 덮지 않고, 어디서 멈춰도 되돌아갈 길이 남는다: `cp21_undo_takes_a_change_of_the_user_along`, `cp21_undo_overwrites_what_changed_since_it_was_shown`, `cp21_undo_killed_before_a_file_loses_one_or_its_way_back`, `cp21_undo_killed_half_way_loses_a_file_or_its_way_back`, `cp21_undo_killed_after_the_files_loses_one_or_its_way_back`, `cp21_half_an_undo_is_told_as_a_whole_one`
- 되돌리기 전의 파일은 30일 동안 두고, 언제 사라지는지 말한다: `cp21_way_back_goes_early_or_unsaid`
- 파일을 담는 git은 워크스페이스가 적은 프로그램을 돌리지 않고, 되살린 저장소는 사용자의 것으로 여기지 않는다: `cp04_recording_of_files_runs_a_program`, `cp04_undo_brings_back_a_repository_that_runs_a_program`
- 무작위로 섞은 되돌리기, 갈라내기, 손으로 고치기, 강제 종료를 모든 사본을 둔 모형과 견준다: `cp21_first_undos_differ_from_a_model_that_keeps_every_copy`, `cp21_second_undos_differ_from_a_model_that_keeps_every_copy`, `cp21_third_undos_differ_from_a_model_that_keeps_every_copy`, `cp21_first_kills_leave_what_a_model_that_keeps_every_copy_does_not_have`, `cp21_second_kills_leave_what_a_model_that_keeps_every_copy_does_not_have`
- 검사 없음: 전원이 꺼질 때. 시험은 프로세스를 죽일 뿐이다.
