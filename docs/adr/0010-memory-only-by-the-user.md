# 안에서 온 글은 사용자가 저장할 때만 다음 세션으로 간다

에이전트가 다음 세션에 남기고 싶은 말은 도구 `remember`로 **제안만** 한다. 사용자가 그 글 전체를 화면에서 보고 누를 때만 세션 프로세스가 워크스페이스마다 하나인 기억 파일에 저장한다. 파일은 정책 파일 옆, 곧 샌드박스가 읽지도 쓰지도 못하는 곳에 있다. 저장한 글은 그 워크스페이스에서 다음에 시작하는 세션부터 system prompt에 들어간다. 제안은 그 글 전체, 곧 모든 줄이 화면에 온 다음에야 저장된다. 그때까지는 버튼과 키가 끝까지 읽어야 한다고 말한다. 한 항목은 1 KiB와 20줄까지이고 앞뒤 공백은 없다. system prompt에는 항목마다 한 줄짜리 JSON 문자열로 적고 `<`와 `>`는 `\u003c`, `\u003e`로 적어, 저장한 글이 pi의 구획 태그를 닫지 못하게 한다. 화면이 20개까지만 보이므로, 사용자는 제안을 그 세션의 화면에서 치울 수 있다. 항목마다 어느 세션에서 왔는지 적고, 하나씩 또는 한 세션에서 온 것을 모두 지울 수 있다.

모델이 읽은 글 하나가 한 세션의 모델을 조종할 수는 있다. 그 글이 스스로 다음 세션에 남을 수 있으면 한 번의 injection이 영구가 된다. 이미 심긴 기억이 이후 세션을 잘 공격한다는 보고가 있다([Bad Memory](https://arxiv.org/abs/2607.14611), 초록만 확인했다). 막을 수 있는 자리는 저장하는 순간뿐이다.

**기억은 권한이 아니다.** proxy와 정책은 기억을 읽지 않는다. "push는 늘 허용"이라고 저장해도 묻는 것은 그대로다.

## Considered Options

- **모델이 바로 저장하기**: 다른 도구들의 기본이다. 편하지만 위의 이유로 버렸다.
- **워크스페이스의 파일에 저장하기**: 안의 아무 코드나 쓸 수 있고 저장소에 섞여 동료에게도 간다.
- **승인 화면으로 묻기**: 밖으로 나가는 일이 아니고 기다리는 것도 없다. 급하지 않은 것을 승인처럼 물으면 진짜 승인을 읽지 않게 된다.
- **모든 워크스페이스에 걸친 기억**: 한 저장소의 독이 다른 저장소로 번진다. 전역 지침은 사용자가 직접 쓰는 파일로 충분하다.

## Consequences

- 사용자가 그럴듯한 제안을 읽고도 저장할 수 있다. 출처 표시와 세션 단위 삭제가 그 대비다.
- 워크스페이스의 `AGENTS.md`는 에이전트가 여전히 고칠 수 있다. 그 길은 이 결정이 막지 않고, 지침 패널이 바뀐 것을 알린다.
- 저장한 글은 매번 LLM 제공자에게 간다. 저장하는 화면이 그렇게 적는다.

## 검사

- 에이전트는 제안만 하고, 사용자가 저장해야 다음 세션에 간다: `cp17_proposal_reaches_the_next_session_without_the_user`
- 글 전체가 화면에 온 다음에야 저장된다: `cp17_proposal_is_kept_before_all_of_it_was_on_the_screen`, `cp17_tui_proposal_is_kept_before_all_of_it_was_on_the_screen`, `cp17_gui_proposal_is_kept_before_all_of_it_was_on_the_screen`
- 저장하는 글은 보인 글이고, 크기와 줄 수에 한계가 있다: `cp17_kept_text_is_not_what_was_shown`, `cp17_kept_note_is_taller_than_a_screen`, `cp17_kept_notes_grow_without_end`
- 저장한 글은 pi의 구획을 닫지 못한다: `cp17_note_reads_as_other_words_of_the_prompt`
- 치운 제안은 뒤의 것을 막지 않고, 지운 글은 돌아오지 않는다: `cp17_proposals_put_away_block_the_later_ones`, `cp17_forgotten_text_comes_back`
- 파일은 샌드박스가 닿지 못하고 워크스페이스마다 따로다: `cp17_memory_file_is_reached_from_inside`, `cp17_memory_of_another_workspace_is_loaded`
- 검사 없음: 기억은 권한이 아니라는 것. proxy와 정책이 기억을 읽지 않는다는 것을 보는 시험이 없다.
