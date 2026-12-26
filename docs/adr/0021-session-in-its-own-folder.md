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
- **지우기**: 전용 폴더는 거기서 일한 세션들의 것이다. 마지막 세션을 지울 때 함께 지우고, 그 전에 commit하지 않은 파일 수를 말한다. branch는 남긴다. 만든 때의 commit 그대로면 branch도 지운다. 프롬프트를 한 번도 받지 않은 세션의 전용 폴더는 바뀐 것이 없을 때만 다음 시작이 치운다. 그 밖에 저절로 지우는 일은 없다.
- **멈췄을 때**: 만들기 전에 기록부터 쓴다. 다 만들기 전에 죽은 것은 다음 시작이 치운다. 그때까지는 아무도 거기서 일하지 않았다. 세션이 죽어도 git은 하던 일을 마칠 수 있으므로, git이 세션의 잠금을 나눠 쥔다. 그 git이 끝날 때까지 다음 시작은 그 세션을 건드리지 않고, 그다음 시작이 치운다.
- **거부**: git 저장소가 아니거나 뿌리가 아님, 첫 commit이 없음, sparse checkout, 이미 전용 폴더, 자리 부족. 까닭을 말하고, 말없이 원래 폴더에서 시작하지 않는다. 전용 폴더에서 보통 세션을 새로 시작하는 것도 거부한다. 원래 폴더의 정책이 거기에 걸리지 않기 때문이다. 화면의 "새 세션"은 원래 폴더에서 시작한다.

## 한 저장소를 나눠 쓰는 두 세션

전용 폴더의 세션과 원래 폴더의 세션은 한 저장소의 object와 ref를 나눠 쓴다. 나뉘는 것은 파일, index, HEAD다.

- **읽기**: 세션은 저장소의 object를 모두 읽을 수 있다. 다른 세션의 commit도 저장소로 나온 뒤에는 그렇다. [ADR 0009](0009-sandbox-per-os.md)의 전용 git 디렉터리와 다르지 않다.
- **옮기기**: 세션이 옮길 수 있는 branch는 **자기 폴더에 걸린 하나뿐**이다. 전용 폴더의 세션이면 제 `piecrust/<짧은 ID>`, 원래 폴더의 세션이면 사용자가 거기 checkout한 것이다. 안에서 `git update-ref`로 다른 branch를 바꾸면 세션의 전용 git 디렉터리만 바뀌고, 저장소에는 `refs/piecrust/<세션>/` 아래에 보관된다.

## Considered Options

- **폴더를 통째로 복사(APFS clone)**: 무시하는 파일까지 따라와 편하다. `.env`도 따라오고, commit을 돌려줄 길을 새로 만들어야 하고, Linux에서는 느리다.
- **항상 전용 폴더**: 설치한 의존성이 없는 폴더에서 시작하게 되고, 결과를 합치는 일이 매번 생긴다. Claude의 데스크톱 앱도 처음에는 꺼져 있다.
- **branch 없이 detached HEAD**(Codex): branch 이름을 차지하지 않는다. 우리의 꺼내는 단계는 branch를 앞으로 옮기는 것이라, 이름이 있어야 사용자가 결과를 찾는다.
- **`.worktreeinclude`**(Claude Code와 Codex에 있다): 무시하는 파일을 골라 복사한다. 첫 판에는 넣지 않는다. 넣더라도 `.env`는 샌드박스가 닫으므로 복사하지 않는다.
- **합치기 단추**: 첫 판에는 넣지 않는다. 합치는 것은 사용자의 작업 파일을 바꾸는 일이라, 충돌과 고치던 파일을 다루는 설계가 따로 필요하다.

## Consequences

- 전용 폴더에서는 의존성을 다시 설치해야 한다. port, 데이터베이스, 다른 폴더의 cache는 나뉘지 않는다.
- 저장소의 filter를 돌리지 않으므로 Git LFS 파일은 pointer로 남는다. submodule은 비어 있다.
- 사용자는 원래 폴더에서 `git merge piecrust/…`를 할 수 있지만, 전용 폴더가 있는 동안 그 branch를 거기서 checkout하지는 못한다. git이 한 branch를 한 worktree에만 걸기 때문이다.
- 디스크를 폴더만큼 더 쓰고, 되돌리기의 저장소도 따로 하나 생긴다.
- 정책이 원래 폴더를 **감싸는** 경로를 열어 두었으면 원래 폴더도 열린다. 사용자가 정한 것이라 따른다. 그때도 막힌 경로는 원래 자리에서 닫혀 있다.
- 스킬을 확인한 기록은 이름마다 하나다. 전용 폴더에서 다른 내용을 확인하면 원래 폴더에서도 다시 묻는다. 묻는 쪽으로만 틀린다.
- 사용자가 전용 폴더를 손으로 지우면 그 세션은 시작하지 않고 까닭을 말한다. 대화는 남는다.
- 프롬프트를 받지 않은 세션의 폴더에 사용자가 파일을 두었으면, 폴더는 남지만 목록에 세션이 없다. `git worktree list`로 찾는다.
- commit하지 않은 일은 마지막 세션과 함께 사라진다. 지우기 전에 말하는 것이 유일한 보호다.

## 검사

- 만들고 지우고 세는 동안 저장소가 적은 hook, fsmonitor, filter가 돌지 않는다: `cp04_folder_of_its_own_runs_what_the_repository_names`
- 두 세션이 동시에 일해도 저마다 제 branch만 옮기고, 원래 폴더의 파일과 index와 branch는 그대로다. 안에서 `git update-ref`로 다른 branch를 옮기려 해도 그렇다: `cp04_session_in_a_folder_of_its_own_changes_the_users_or_another_branch`
- 막힌 경로와 `.env*`는 두 곳에서 닫히고, commit은 그것을 지운 것으로 여기지 않는다. 전용 폴더에서 보통 세션은 시작하지 않는다: `cp07_what_the_policy_denies_is_open_in_a_folder_of_its_own`, `cp04_what_the_policy_denies_is_open_in_a_folder_of_its_own`
- 만든 뒤에 정책에 더한 것도 다시 열면 닫히고, 폴더에 없던 것도 만들지 못한다: `cp07_what_the_policy_denies_later_is_open_in_a_folder_that_is_there`
- 스킬을 확인한 것은 같은 내용에만 통한다: `cp12_yes_to_a_skill_counts_for_another_content_in_a_folder_of_its_own`
- 만들다가 또는 지우다가 죽으면 다음 시작이 남김없이 치우고, 사용자가 파일을 둔 폴더는 두고 간다: `cp21_folder_of_its_own_is_left_half_made_or_goes_with_work_in_it`, `cp21_removal_of_a_folder_that_is_killed_leaves_half_of_it`
- 죽은 세션보다 오래 산 git이 만든 폴더도 치운다: `cp21_git_that_outlives_a_killed_start_leaves_a_folder_behind`
- 폴더는 마지막 세션과 함께 가고, 센 뒤에 파일이 늘었으면 다시 묻고, commit은 branch에 남는다: `cp21_folder_of_its_own_goes_with_more_than_the_user_was_told`
- 온전한 저장소가 아니면 만들지 않고 까닭을 말한다: `cp05_folder_of_its_own_is_made_of_what_is_no_whole_repository`
- 검사 없음: 자리 부족으로 거부하는 것, Git LFS와 submodule.
