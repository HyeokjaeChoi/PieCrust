# 내 에이전트와 조언은 탐색자와 같은 자리에서 돌고, 함께 고치는 팀은 세션으로 나눈다

서브에이전트로는 읽기만 하는 탐색자가 있다. 여기에 셋을 정한다. **내 에이전트**는 사용자가 파일로 적어 둔 역할이고, **조언**은 어려운 질문 하나를 더 센 모델에게 한 번 묻는 것이다. **팀**, 곧 여럿이 동시에 고치는 것은 한 세션 안에 만들지 않는다.

셋 모두 새 권한을 만들지 않는다. 내 에이전트와 조언은 탐색자처럼 같은 샌드박스 안의 pi 하나이고, 같은 proxy와 같은 session token을 쓴다. 그래서 승인, 허용한 host, 고른 제공사([ADR 0019](0019-model-makers.md)), 비용 한도([ADR 0015](0015-cost-limit.md))가 밖에서 그대로 걸린다. 안의 코드는 지금도 이만큼 할 수 있다. 아래에서 "확장이 지킨다"고 적은 것은 정직한 모델만 묶는다.

## 내 에이전트

- **자리**: PieCrust 폴더의 `agents/<이름>.md`. 스킬처럼 세션을 시작할 때 밖에서 읽어 읽기 전용 복사본을 준다. 에이전트가 쓸 수 있는 곳을 가리키는 link는 주지 않는다. 고친 것은 다음 세션부터다.
- **저장소의 것은 이름만 말한다.** `.claude/agents`와 `.agents/agents`의 파일은 쓰지 않고, 있다고 지침과 기억 패널이 말한다. 쓰려면 사용자가 읽고 자기 폴더에 복사한다.
- **형식**은 Claude Code의 것을 읽는다: `name`, `description`, `model`, `tools`, `disallowedTools`와 그 아래의 지시. 밖에서 한 번 해석하고 패널이 그 결과를 보인다. 읽지 못한 값, 표에 없는 모델, 한도를 넘은 파일은 통째로 빼고 까닭을 말한다. 우리에게 없는 도구와 모르는 항목은 빼고 그렇다고 말한다. 빼는 것은 할 수 있는 일을 줄이기만 한다.
- **도구**: `read`, `ls`, `grep`, `find`, `bash`, `edit`, `write`, `web_search` 가운데 적은 것만이다. **적지 않으면 읽는 넷이다.** 호스트 명령, MCP, 사용자에게 묻기, 기억 제안, 작업, 다른 에이전트를 부르는 것은 없다. 그래서 가지를 치지 못한다.
- **고칠 수 있는 것은 혼자 돈다.** `bash`, `edit`, `write` 가운데 하나라도 있으면 그것이 끝날 때까지 부른 에이전트가 기다리고, 다른 탐색자나 에이전트가 함께 돌지 않는다(확장이 지킨다). 한 번에 하나만 고치므로 서로 덮지 않고, 되돌리기는 지금처럼 메시지 하나에서 바뀐 것을 모두 담는다. 부른 에이전트의 도구도 그동안 함께 돌지 않는다.
- **계획 모드**는 자식에게도 걸린다. 도는 중에 켜도 같다. 밖의 거부는 원래 세션 전체의 것이다.
- **모델**을 적지 않으면 부른 에이전트의 것이다. 적은 모델이 지금 고른 제공사의 것이 아니면 시작하지 않고 까닭을 말한다. 다른 모델로 조용히 바꾸지 않는다.
- **쓰기 전에 보인다.** 지침과 기억 패널이 에이전트마다 도구와 모델을 처음부터 보인다.
- 고친 것은 그 에이전트를 부른 메시지의 변경이다. 되돌리기가 함께 되돌린다.
- 사용자의 지침, 폴더의 지침, 기억은 함께 받는다. 대화는 받지 않는다. 100턴 또는 30분이면 끝낸다.

## 조언

- **꺼져 있다.** 빠른 모드처럼 사용자가 비용 패널에서 세션마다 켠다. 사용자가 고르지 않은 더 비싼 모델에 묻는 것이기 때문이다. 스위치 옆에 누구에게 묻고 질문 하나에 얼마쯤인지 쓴다. 꺼져 있는 동안 에이전트에게는 이 도구가 없다. 켠 것은 비용 기록에 남아 세션을 다시 열어도, 갈라내도 그대로다.
- 도구 `advice`. 부르는 에이전트가 질문과 배경을 적고, 필요한 파일을 고른다. 조언하는 모델은 도구가 없고 답을 한 번 한다. 대화는 가지 않는다.
- **지금 고른 제공사 안에서** 더 센 모델에게만 묻는다. 어느 모델인지는 밖의 표(`policy::makers`)가 정한다: Anthropic의 Haiku와 Sonnet은 Opus 5.5, Opus는 Fable 5.2, MiniMax M3.1 Flash는 M4다. 옛 모델이 더 비싸기도 해서 물을 모델은 이름으로 적고, 가격으로는 묻는 쪽보다 위인지만 본다. **Opus 5.6이 아니라 5.5인 까닭**: 우리 가격표에는 5.6이 있지만 pi 1.10.0의 목록에는 없다. 사용자도 고를 수 없고, pi는 모르는 이름을 다른 모델의 설정으로 부른다. 5.6을 아는 pi로 올릴 때 표의 이름을 바꾼다. 더 센 것이 없으면 그렇다고 답하고 묻지 않는다.
- **다른 제공사에는 묻지 않는다.** 사용자가 고르지 않은 회사로 코드가 가기 때문이다. 제공사를 바꾸면 조언도 그 제공사의 모델로 바뀐다.
- 사용자의 메시지 하나에 세 번까지다(확장이 지킨다). 고르지 않은 모델에 요청이 나갔다는 줄은 지금처럼 밖에서 나온다.

## 함께

- 비용은 답마다 세고, 실패하거나 멈춘 것도 센다. 밖의 셈은 어느 쪽이 보냈는지 가리지 않고 센다.
- 중단하면 모두 끝난다. 하나만 멈출 수도 있다. 세션이 끝나면 남는 것이 없다.
- 탐색자, 에이전트, 조언을 모두 합쳐 한꺼번에 넷까지다.
- 작업 패널에 종류, 이름, 모델, 한 일이 보인다. 모두 안에서 온 말이다. 승인 카드는 누가 물었는지 말하지 않는다. 안에서 온 이름은 꾸밀 수 있다.

## 팀 (소유자가 정하기 전, 코드 없음)

**제안: 한 폴더에서 여럿이 동시에 고치는 팀은 만들지 않는다. 대신 에이전트가 일을 나누자고 제안하고, 사용자가 누르면 전용 폴더의 세션 여럿이 열린다.**

한 폴더 안의 팀에는 지금도 답이 없는 것이 셋 있다. 서로의 파일과 index를 덮는다. 되돌리기가 누구의 변경인지 가리지 못한다. 승인 카드가 누가 물었는지 말하지 못한다. 전용 폴더의 세션([ADR 0021](0021-session-in-its-own-folder.md))은 이 셋을 이미 푼다. 폴더, branch, 되돌리기, 승인 기록, 중단이 세션마다 따로다.

- 에이전트는 둘에서 넷의 제목과 첫 메시지를 **제안만** 한다. 기억처럼 글 전체가 보인 다음에 사용자가 누른다. 세션을 여는 것은 UI다. 안에서 세션을 열 길은 없다.
- 한도가 있으면 남은 한도를 나눠 준다. 여러 세션이 저마다 전부를 갖지 않는다.
- 얻지 못하는 것: 서로 말하기, 함께 보는 할 일 목록, 저절로 합치기. 합치는 것은 사용자다. 폴더마다 의존성을 다시 깐다.
- 이것도 만들지 않으면, 사용자가 전용 폴더의 세션을 손으로 여럿 여는 것이 남는다. 잃는 것은 나누는 글을 에이전트가 써 주는 것뿐이다.

## Considered Options

- **저장소의 에이전트를 스킬처럼 확인받고 쓰기**: 파일 하나라 내용으로 묶을 수는 있다. 지시에 모델과 도구까지 남이 정하게 되고, 복사 한 번이면 되는 일이라 먼저 만들지 않는다.
- **내 에이전트에 읽는 도구만 주기**: 더 단순하다. 시험을 돌리거나 `git diff`를 보는 검토자를 만들 수 없다. 혼자 돌면 위의 세 문제가 없다.
- **도구를 적지 않으면 모두 주기**(Claude Code): 적기를 잊은 파일이 고칠 수 있게 된다.
- **대화 전체를 조언에 보내기**: 길고 비싸고, 무엇이 갔는지 부른 쪽도 모른다.
- **조언을 다른 제공사에 받기**: 가장 다른 눈이다. 고른 제공사에만 간다는 규칙을 깬다. 한다면 사용자가 제공사마다 켜는 결정이 따로 필요하다.
- **조언을 처음부터 켜 두기**: 사용자가 고르지 않은 더 비싼 모델에 돈이 나간다.
- **조언할 모델을 에이전트가 고르기**: 탐색자는 그렇게 한다. 새 모델의 이름을 모르는 모델이 약한 쪽을 고를 수 있다.

## Consequences

- 내 에이전트에 적은 글과 모델은 모든 폴더의 세션에 걸린다.
- 고치는 에이전트가 도는 동안 배경 작업은 함께 돌 수 있다. 지금 에이전트와 작업 사이도 그렇다.
- 조언하는 모델의 표는 낡는다. 모델이 바뀌면 `policy::makers`를 고친다.
- 안의 코드가 `advice`를 거치지 않고 센 모델을 부르는 것은 스위치를 꺼도 막지 못한다. 탐색자에게 센 모델을 주는 것도 지금 된다. 어느 쪽이든 고르지 않은 모델에 요청이 나갔다는 줄이 나오고, 막는 것은 비용 한도다.

## 검사

- 정책과 형식(`crates/policy`): `cp04_agent_gets_a_tool_that_its_file_does_not_name`, `cp04_agent_that_changes_files_is_taken_for_one_that_reads`, `cp05_agent_is_read_in_part_or_in_another_way_than_it_is_written`, `cp30_advice_comes_from_another_maker_or_from_a_weaker_model`
- 비용·상태(`crates/core`): `cp26_advice_is_offered_without_its_price_or_as_if_it_were_on`
- 프로토콜(`crates/protocol`): `cp10_agent_or_advice_is_shown_as_an_explorer_or_speaks_for_piecrust`, `cp11_message_changes_without_a_new_version` (`PROTOCOL = 5`, `v5-to-ui.jsonl` 갱신)
- 경계(`crates/boundary`, Unix): `cp04_agent_of_the_user_comes_from_where_the_agent_writes`, `cp05_agent_over_a_limit_or_unreadable_is_given_in_part_or_without_a_word`, `cp30_list_for_the_extension_names_a_model_of_another_maker`
- 전체 세션(실제 pi·샌드박스, `crates/session/tests/assembly/unix/`): `cp04_agent_of_the_user_gets_more_than_its_file_says_or_one_of_the_folder_is_used`, `cp08_agent_that_changes_files_outlives_a_stop_or_its_session`, `cp16_cost_of_an_agent_or_of_advice_is_left_out`, `cp19_agent_changes_a_file_while_the_session_only_plans_in_a_child`, `cp21_undo_leaves_out_what_an_agent_of_the_user_changed`, `cp30_advice_is_asked_unbidden_or_gets_the_conversation` (pi 1.10.0이 실행 중 켜고 끈 도구를 `system` 메시지의 `tool_addition`/`tool_removal`로 보내는 것을 확인)
- 확장(`packages/pi-extension/test/explore.test.ts`): 도구·모델·혼자 실행·계획 모드·조언 스위치 및 한도·`explore_note.json` 일치 검사 포함 70/70 통과
- UI(`apps/gui`, `apps/tui`): `cp08_gui_own_agent_or_advice_cannot_be_stopped`, `cp08_tui_own_agent_or_advice_cannot_be_stopped`, `cp10_tui_description_of_an_own_agent_speaks_for_piecrust`, `cp12_gui_own_agent_or_advice_is_shown_as_an_explorer`, `cp12_gui_section_of_own_agents_is_there_without_one`, `cp12_gui_tools_of_an_own_agent_are_not_shown`, `cp12_tui_own_agent_or_advice_is_shown_as_an_explorer`, `cp12_tui_section_of_own_agents_is_there_without_one`, `cp12_tui_tools_of_an_own_agent_are_not_shown`, `cp26_gui_switch_for_advice_says_no_price_or_sends_another_order`, `cp26_tui_switch_for_advice_says_no_price_or_sends_another_order`
- 팀(J4): 아직 코드 없음(소유자 결정 대기)
- 아직 하지 않은 것: Linux 실행 확인(CI에서 실행), Rust 쪽 결함 주입(fault injection) 재검토
