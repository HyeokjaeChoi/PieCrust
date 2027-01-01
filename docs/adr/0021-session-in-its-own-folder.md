# 세션은 원하면 전용 폴더에서 일한다

새 세션을 시작할 때 사용자가 고르면, PieCrust가 그 저장소의 git worktree를 하나 만들고 세션은 거기서 일한다. 이것을 **전용 폴더**라고 부른다. 고르지 않으면 지금처럼 워크스페이스에서 일하고, 고른 것을 기억하지 않는다. 같은 저장소에서 여러 세션이 서로의 파일을 건드리지 않고 돌고, 사용자가 고치던 파일도 그대로다.

- **branch**: 지금 HEAD에서 `piecrust/<짧은 ID>`를 새로 만든다. 에이전트의 commit은 [ADR 0009](0009-sandbox-per-os.md)의 꺼내는 단계를 그대로 거쳐 이 branch에 쌓인다. 합치는 것은 사용자가 한다. 화면은 branch 이름을 보이고 `git merge piecrust/…`를 복사하게 해 준다.
- **자리**: `~/.piecrust-work/<폴더 이름>-<짧은 ID>`, 이 사용자만 들어갈 수 있다. 저장소 안에 두면 원래 폴더의 세션이 거기에 쓸 수 있고, 검색과 빌드 도구가 두 번 읽는다. PieCrust의 다른 폴더 안에 두면 "샌드박스는 PieCrust의 폴더에 닿지 않는다"는 규칙이 깨진다.
- **만들기**: 밖의 git은 이름과 index만 만든다(`worktree add --no-checkout`). hook과 fsmonitor는 끈다. **파일은 샌드박스 안에서** 세션의 전용 git이 푼다. 밖에서 풀면 저장소 설정에 적힌 filter가 호스트에서 돈다. 규칙을 새로 만들지 않고, 세션이 쓸 바로 그 샌드박스를 pi보다 먼저 한 번 띄운다.
- **설정**: 정책, MCP 서버, 메모, 확인한 스킬은 원래 워크스페이스의 것을 쓴다. 정책의 `read_paths`와 `write_paths` 중 원래 폴더 안의 것은 뺀다. `denied_paths` 중 원래 폴더 안의 것은 **두 곳에서** 닫는다. 원래 자리와, 전용 폴더의 같은 자리다.
- **확인한 것은 내용으로 센다.** 스킬을 확인한 기록은 내용의 hash다. branch에 있는 스킬이 확인한 것과 다르면 다시 묻는다. MCP 서버의 목록은 워크스페이스 밖에 있어 branch가 바꾸지 못한다.
- **닫힌 파일**: git에 들어 있는 `.env*`와 막힌 경로는 풀지 않는다. index에 skip-worktree로 적어, `git add -A`가 지운 것으로 commit하지 않게 한다. Linux는 있는 것만 가릴 수 있으므로, 만들 때 막힌 자리에 빈 파일이나 빈 폴더를 두고 가린다. 나중에 정책에 더한 것은 세션을 다시 열 때부터 닫힌다. 이미 풀린 파일은 디스크에 남고 세션만 닿지 못한다. Linux에서 그것이 폴더에 없으면 그 세션은 시작하지 않고 만들라고 말한다.
- **따라오지 않는 것**: commit하지 않은 변경과 git이 무시하는 파일(`node_modules`, `.env`). 시작할 때 그렇다고 말한다.
- **되돌리기**: 저장소와 "다른 세션이 도는가"는 폴더마다 따로다. 갈라낸 세션은 같은 전용 폴더를 쓴다.
- **지우기**: 전용 폴더는 거기서 일한 세션들의 것이다. 마지막 세션을 지울 때 함께 지우고, 그 전에 무엇이 사라지는지 말한다. commit하지 않은 파일은 센다. index에만 올려 둔 것과, `.env*`와 막힌 경로에 손으로 둔 것도 센다. git이 무시하는 파일은 세지 않고 함께 사라진다고 말한다. 안에 있는 다른 git 저장소(한 번이라도 받아 온 submodule, 사용자가 만든 저장소)는 개수를 말한다. 그 설정이 프로그램을 부를 수 있어 안은 들여다보지 않고, 확인하지 않았다고 말한다. 끝나지 않은 rebase, merge, cherry-pick도 말한다. git이 그때 치워 둔 변경은 파일에도 branch에도 없다. branch는 남긴다. 만든 때의 commit 그대로이고 다른 폴더가 쓰지 않으면 branch도 지운다.
- **말하지 않은 것은 지우지 않는다**: 세고, 정하고, 지우는 일은 전용 폴더 전체의 잠금 하나를 쥐고 한다. 지우기 바로 앞에서 다시 본다. 말한 것보다 많거나, 다른 저장소가 새로 생기거나 바뀌었거나, 어느 branch에도 없는 commit이 있거나, `refs/worktree/`에 이 폴더만의 commit이 있거나, `git worktree lock`이 걸렸거나, 그 branch를 다른 폴더가 쓰고 있으면 **폴더를 남기고 그렇다고 말한다**. 그 뒤로 폴더는 사용자의 보통 worktree다.
- **보지 못한 것은 0으로 세지 않는다**: 열 수 없는 폴더가 있거나 시간 안에 다 보지 못하면 세지 못했다고 말한다. 원래 저장소가 없어졌거나 열 수 없으면 그것도 말한다. 그 말을 듣고 지우겠다고 하면 지운다.
- **묻지 않은 정리는 git을 이기지 않는다**: 프롬프트를 한 번도 받지 않은 세션은 다음 시작이 치운다. 아무에게도 묻지 않으므로, 우리가 보기에 만든 그대로일 때만 `--force` 없는 `git worktree remove`로 git에게 지우게 한다. git이 거부하거나 우리가 볼 수 없으면 폴더를 남기고 한 번 말한다. git은 지우기 전에 파일을 다시 읽으므로, 저장소가 적은 filter는 이때도 끈다. `--force`는 다 만들기 전에 죽은 폴더에만 쓴다. git이 그런 폴더를 스스로 잠가 두기 때문이다.
- **이름**: macOS의 Finder는 한글 이름을 낱자로 풀어 쓰고, git은 모아 쓴다. 전용 폴더의 이름은 모아 쓴다. 비교할 때 두 꼴을 같게 보는 것은 macOS뿐이다. Linux에서는 서로 다른 폴더다.
- **멈췄을 때**: 만들기 전에 기록부터 디스크에 쓴다. 지울 때는 폴더의 이름부터 바꾸므로, 반쯤 지운 폴더를 사용자가 바꾼 것으로 여기지 않는다. 다 만들기 전에 죽은 것은 다음 시작이 치운다. 그때까지는 아무도 거기서 일하지 않았다. 세션이 죽어도 git은 하던 일을 마칠 수 있으므로, git이 세션의 잠금을 나눠 쥔다. 그 git이 끝날 때까지 다음 시작은 그 세션을 건드리지 않고, 그다음 시작이 치운다.
- **거부**: git 저장소가 아니거나 뿌리가 아님, 첫 commit이 없음, sparse checkout, 이미 전용 폴더, 자리 부족. 까닭을 말하고, 말없이 원래 폴더에서 시작하지 않는다. 전용 폴더에서 보통 세션을 새로 시작하는 것도 거부한다. 원래 폴더의 정책이 거기에 걸리지 않기 때문이다. 화면의 "새 세션"은 원래 폴더에서 시작한다.

## 한 저장소를 나눠 쓰는 두 세션

전용 폴더의 세션과 원래 폴더의 세션은 한 저장소의 object와 ref를 나눠 쓴다. 나뉘는 것은 파일, index, HEAD다.

- **읽기**: 세션은 저장소의 object를 모두 읽을 수 있다. 다른 세션의 commit도 저장소로 나온 뒤에는 그렇다. [ADR 0009](0009-sandbox-per-os.md)의 전용 git 디렉터리와 다르지 않다.
- **옮기기**: 세션이 옮길 수 있는 branch는 **자기 폴더에 걸린 하나뿐**이다. 전용 폴더의 세션이면 제 `piecrust/<짧은 ID>`, 원래 폴더의 세션이면 사용자가 거기 checkout한 것이다. 안에서 `git update-ref`로 다른 branch를 바꾸면 세션의 전용 git 디렉터리만 바뀌고, 저장소에는 `refs/piecrust/<세션>/` 아래에 보관된다.

## 한 전용 폴더에서 동시에 도는 두 세션

갈라낸 세션은 앞 세션의 전용 폴더를 함께 쓴다. 둘이 동시에 돌면 한 워크스페이스에서 도는 두 세션과 똑같다. 새로 약속하는 것은 없다.

- 파일은 나뉘지 않는다. 서로의 변경을 보고, 덮을 수 있다. 화면은 같은 폴더에서 다른 세션이 돈다고 알린다.
- 전용 git 디렉터리는 세션마다 있고 branch는 하나다. 먼저 나온 commit이 branch를 옮긴다. 다른 세션의 commit이 거기서 이어지지 않으면 branch를 옮기지 않고 `refs/piecrust/<세션>/`에 보관한다. 어느 쪽도 사라지지 않는다.
- 폴더는 둘 다 지워야 사라진다. 두 창에서 동시에 지워도, 나중 것이 폴더에 남은 파일을 두고 다시 묻는다.
- 검사 없음: 이 경우만의 시험은 없다. 규칙은 한 워크스페이스의 두 세션과 같은 코드다.

## Considered Options

- **폴더를 통째로 복사(APFS clone)**: 무시하는 파일까지 따라와 편하다. `.env`도 따라오고, commit을 돌려줄 길을 새로 만들어야 하고, Linux에서는 느리다.
- **항상 전용 폴더**: 설치한 의존성이 없는 폴더에서 시작하게 되고, 결과를 합치는 일이 매번 생긴다. Claude의 데스크톱 앱도 처음에는 꺼져 있다.
- **branch 없이 detached HEAD**(Codex): branch 이름을 차지하지 않는다. 우리의 꺼내는 단계는 branch를 앞으로 옮기는 것이라, 이름이 있어야 사용자가 결과를 찾는다.
- **`.worktreeinclude`**(Claude Code와 Codex에 있다): 무시하는 파일을 골라 복사한다. 첫 판에는 넣지 않는다. 넣더라도 `.env`는 샌드박스가 닫으므로 복사하지 않는다.
- **합치기 단추**: 첫 판에는 넣지 않는다. 합치는 것은 사용자의 작업 파일을 바꾸는 일이라, 충돌과 고치던 파일을 다루는 설계가 따로 필요하다.

## Consequences

- 전용 폴더에서는 의존성을 다시 설치해야 한다. port, 데이터베이스, 다른 폴더의 cache는 나뉘지 않는다.
- 저장소의 filter를 돌리지 않으므로 Git LFS 파일은 pointer로 남는다. submodule은 비어 있고, 사용자가 직접 받아 올 수 있다.
- 사용자는 원래 폴더에서 `git merge piecrust/…`를 할 수 있지만, 전용 폴더가 있는 동안 그 branch를 거기서 checkout하지는 못한다. git이 한 branch를 한 worktree에만 걸기 때문이다.
- 디스크를 폴더만큼 더 쓰고, 되돌리기의 저장소도 따로 하나 생긴다.
- 정책이 원래 폴더를 **감싸는** 경로를 열어 두었으면 원래 폴더도 열린다. 사용자가 정한 것이라 따른다. 그때도 막힌 경로는 원래 자리에서 닫혀 있다.
- 스킬을 확인한 기록은 이름마다 하나다. 전용 폴더에서 다른 내용을 확인하면 원래 폴더에서도 다시 묻는다. 묻는 쪽으로만 틀린다.
- 사용자가 전용 폴더를 손으로 지우면 그 세션은 시작하지 않고 까닭을 말한다. 대화는 남는다.
- 남긴 폴더에는 세션이 없다. 거기서 보통 세션을 시작할 수도 없다. 사용자가 직접 지운다.
- 묻지 않은 정리는 git이 그 자리에서 지운다. 그 도중에 컴퓨터가 꺼지면 반쯤 남은 폴더는 바뀐 폴더로 보이고, 다음 시작은 그것을 남긴다. 사라진 것은 commit에 있는 파일뿐이다.
- commit하지 않은 일은 마지막 세션과 함께 사라진다. 지우기 전에 말하는 것이 유일한 보호다.

## 검사

- 만들고 지우고 세는 동안 저장소가 적은 hook, fsmonitor, filter가 돌지 않는다: `cp04_folder_of_its_own_runs_what_the_repository_names`
- 두 세션이 동시에 일해도 저마다 제 branch만 옮기고, 원래 폴더의 파일과 index와 branch는 그대로다. 안에서 `git update-ref`로 다른 branch를 옮기려 해도 그렇다: `cp04_session_in_a_folder_of_its_own_changes_the_users_or_another_branch`
- 막힌 경로와 `.env*`는 두 곳에서 닫히고, commit은 그것을 지운 것으로 여기지 않는다. 전용 폴더에서 보통 세션은 시작하지 않는다: `cp07_what_the_policy_denies_is_open_in_a_folder_of_its_own`, `cp04_what_the_policy_denies_is_open_in_a_folder_of_its_own`
- 만든 뒤에 정책에 더한 것도 다시 열면 닫히고, 폴더에 없던 것도 만들지 못한다: `cp07_what_the_policy_denies_later_is_open_in_a_folder_that_is_there`
- 스킬을 확인한 것은 같은 내용에만 통한다: `cp12_yes_to_a_skill_counts_for_another_content_in_a_folder_of_its_own`
- 만들다가 또는 지우다가 죽으면 다음 시작이 남김없이 치우고, 사용자가 파일을 둔 폴더는 두고 간다: `cp21_folder_of_its_own_is_left_half_made_or_goes_with_work_in_it`, `cp21_removal_of_a_folder_that_is_killed_leaves_half_of_it`
- 죽은 세션보다 오래 산 git이 만든 폴더도 치운다: `cp21_git_that_outlives_a_killed_start_leaves_a_folder_behind`
- 폴더는 마지막 세션과 함께 가고, 센 뒤에 파일이 늘었으면 다시 묻고, commit은 branch에 남는다: `cp21_folder_of_its_own_goes_with_more_than_the_user_was_told`, `cp21_more_than_was_told_goes_with_the_folder`
- 폴더를 함께 쓰는 두 세션을 두 프로세스가 동시에 지워도 폴더가 말없이 사라지지 않는다: `cp21_two_deletions_at_once_take_a_folder_along_unsaid`
- 어느 branch에도 없는 commit, `git worktree lock`, 다른 폴더가 쓰는 branch는 폴더를 남긴다: `cp21_commit_on_no_branch_goes_with_the_folder`, `cp21_folder_that_git_is_to_keep_goes`
- 샌드박스가 닫는 파일을 손으로 두었으면 센다: `cp21_file_that_the_sandbox_closes_goes_uncounted`
- 안에 있는 다른 git 저장소는 말없이 사라지지 않는다. 프롬프트가 없던 세션이면 폴더가 남고, 사용자가 지울 때는 다시 묻는다. 개수가 같아도 다른 저장소이거나 안이 바뀌었으면 다시 묻는다: `cp21_work_in_a_submodule_goes_with_the_folder_unsaid`, `cp21_one_repository_in_the_folder_goes_for_another`
- 끝나지 않은 rebase나 merge가 치워 둔 변경과 `refs/worktree/`에만 있는 commit은 말없이 사라지지 않는다: `cp21_change_that_git_has_put_aside_goes_with_the_folder_unsaid`
- index에만 있는 변경, 열 수 없는 폴더, 없어진 저장소를 말한다: `cp21_staged_change_goes_with_the_folder_uncounted`, `cp21_folder_that_cannot_be_opened_counts_as_empty`, `cp21_folder_whose_repository_is_gone_stays_unsaid`
- 남긴 폴더의 이야기는 삭제가 다시 묻거나 시작이 거부되어도 사라지지 않는다: `cp21_what_became_of_a_folder_is_not_said_when_the_answer_is_another`
- 풀어 쓴 이름의 폴더에서도 지워지고, Linux에서 두 꼴을 하나로 보지 않는다: `cp21_folder_with_a_name_in_parts_never_goes`, `cp21_two_folders_are_taken_for_one`
- 온전한 저장소가 아니면 만들지 않고 까닭을 말한다: `cp05_folder_of_its_own_is_made_of_what_is_no_whole_repository`
- 데스크톱 화면에서 전용 폴더를 고르면 원래 폴더 기준으로 시작하고(없으면 폴더를 묻는다), branch와 복사 단추가 대화 바에 보이며 좁은 창에서도 잘리지 않는다. 셸이 이름 이상으로 읽는 branch에는 복사 단추가 없고, 지우기 대화상자가 사라질 것을 말하며 Enter로 지우지 않는다: `cp12_gui_folder_of_its_own_is_not_offered_or_starts_in_another_folder`, `cp12_gui_folder_of_its_own_is_started_without_a_folder_of_the_user`, `cp12_gui_branch_of_the_session_is_not_seen_beside_its_folder`, `cp12_gui_merge_command_is_not_copied_or_only_by_the_pointer`, `cp21_gui_branch_that_a_shell_reads_as_more_than_a_name_can_be_copied`, `cp21_gui_folder_of_its_own_is_deleted_without_saying_what_goes_with_it`
- 검사 없음: 자리 부족으로 거부하는 것, Git LFS, 전원이 꺼질 때. 시험은 프로세스를 죽일 뿐이다.
