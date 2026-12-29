# 목표는 샌드박스 밖에서 이어 가고, 곁질문은 대화에 닿지 않는다

두 가지를 더한다. **목표**(`/목표`, `/goal`)는 사용자가 정한 것을 향해 에이전트가 실행을 스스로 이어 가는 것이고, **곁질문**(`/곁질문`, `/btw`)은 대화를 읽고 답하지만 대화에 남지 않는 질문이다. 둘 다 사용자가 UI에서 직접 누른 Enter나 단추로만 시작한다. 붙여 넣은 글, 받아쓴 글, 명령 뒤에 적은 글은 입력란을 채울 뿐이다. 폴더의 파일, 스킬, 플러그인, 훅, 모델의 말은 시작하지 못한다. 샌드박스는 UI의 socket에 닿지 못하고, 안에서 오는 어떤 사건도 목표나 곁질문을 만들지 않는다.

## 목표

**다음 실행을 보내는 것은 세션 프로세스다.** 에이전트가 쉴 때마다 밖의 상태가 이어 갈지 끝낼지 정하고, 이어 가면 목표를 다시 적은 메시지 하나를 pi에 보낸다. pi 안에서 이어 가면(확장이나 `Stop` 훅) 세는 것과 멈추는 것이 안의 코드에 달린다.

- **"이루었다"는 에이전트의 말이다.** 에이전트는 도구 `goal_report`로 이루었다고, 또는 사용자 없이는 더 못 한다고 말한다. 그러면 목표가 끝난다. PieCrust는 확인하지 않고, 화면이 그렇게 적는다: "에이전트가 이루었다고 말했습니다. 확인한 것은 아닙니다". 안의 코드가 이 말을 꾸미면 목표가 일찍 끝날 뿐, 더 돌게 하지는 못한다. 말한 뒤에 사용자가 글을 보내면 그 말은 없던 것이 된다.
- **언제나 끝이 있다.** 실행의 수를 사용자가 정한다. 1에서 100까지이고 처음 값은 20이다. 비용 한도와 따로이고, 한도가 없어도 있다. 세는 것은 밖이다. 실행 하나의 길이는 묶지 않는다. 그것은 비용 한도와 중단이 맡는다.
- **중단은 실행과 목표를 함께 끝낸다.** 실행과 실행 사이에 눌러도 같다. 도는 실행은 두고 목표만 끝낼 수도 있다.
- **아무것도 넓히지 않는다.** push, 새 도메인, 호스트 명령, 원격 MCP 호출은 지금처럼 그때마다 묻고, 목표는 답을 기다린다. 묻지 않고 나가는 MCP 호출의 수는 사용자의 메시지 하나에 정한 것이므로, 목표를 정한 것을 메시지 하나로 세고 이어 가는 실행이 다시 채우지 않는다.

| 일 | 목표는 |
|---|---|
| 에이전트가 사용자에게 묻는다 | 그 실행이 기다린다. 답하거나 넘기면 이어진다 |
| 사용자가 도중에 글을 보낸다 | 대기 중인 글이 언제나 다음 실행보다 먼저다. 그 뒤에 이어 간다. 실행으로 세지 않는다 |
| 대화를 압축한다 | 이어진다. 메시지마다 목표를 다시 적으므로 요약에 기대지 않는다 |
| 모델의 오류, 훅의 거부, 보내지 못한 메시지 | 끝나고 까닭을 보인다. 다시 해 보는 것은 pi가 이미 했다 |
| 비용 한도에 닿았다 | 끝난다. 한도를 올려도 저절로 이어지지 않는다 |
| 곁질문처럼 함께 나간 요청이 남은 금액을 잡고 있어 실행의 요청이 나가지 못했다 | 기다린다고 말하고 기다린다. 그 요청의 값이 정해지면 실행을 한 번 더 한다. 그것도 실행 하나로 세고, 잇달아 두 번은 하지 않는다 |
| 계획 모드 | 계획 모드에서는 정할 수 없고, 켜면 끝난다 |
| 붙은 UI가 없다 | 도는 실행은 마치고 새 실행은 시작하지 않는다. 세션이 끝나면 목표도 끝난다 |
| 세션을 다시 연다 | 끝난 채로 보인다. 저절로 이어지지 않는다 |
| 되돌리기와 갈라내기 | 새 세션은 목표를 물려받지 않는다. 앞 세션의 것은 그대로다. 고를 수 있는 자리는 사용자의 메시지이므로, 이어 간 실행 하나만 되돌릴 수는 없다 |

**늘 보인다.** 두 UI의 입력란 옆 줄에 목표, 몇 번째 실행인지, 왜 끝났는지가 있다. 끝난 것은 사용자가 치우거나 새로 정할 때까지 남는다. 이어 가는 메시지는 사용자의 말로 그리지 않고 PieCrust의 한 줄로 남긴다. 끝난 목표는 한 번 눌러 이어 갈 수 있고, 그때 수를 처음부터 센다.

## 곁질문

- **길**: 확장이 pi가 가진 대화에 질문을 붙여, 같은 모델에 같은 proxy로 요청 하나를 보낸다. 그래서 키, 제공사, 비용 한도의 규칙이 그대로다. 앞부분이 pi의 요청과 같아 cache를 쓴다.
- **도구를 실행하지 않는다.** 도구의 정의는 cache가 맞도록 함께 가지만, 모델이 불러도 실행하는 것이 없다. 부르기만 하고 말이 없으면 그렇게 보인다.
- **대화에 닿지 않는다.** 질문과 답은 pi의 기록, 화면의 대화, 저장하는 대화(`view.json`)에 없고 다음 요청에도 들어가지 않는다. 세션 프로세스의 메모리에만 있고 세션과 함께 사라진다. 밖에서는 대화의 상태가 아닌 다른 통로로 다룬다.
- **도는 실행을 건드리지 않는다.** 쉴 때도 일할 때도 물을 수 있다. 일하는 중이면 그때까지의 대화로 답한다. 일을 중단해도 곁질문은 이어지고, 따로 멈춘다. 압축을 시킨 동안에는 pi가 받지 않으므로 물을 수 없다.
- **여럿**: 동시에 셋까지, 최근 여덟을 보인다. 서로를 모른다.
- 답은 안에서 온 글이다. 그렇게 표시하고 정리해 그린다. 길이는 16 KiB까지다.

## Considered Options

- **다른 모델이 이루었는지 판정하기**: 판정도 안에서 온 글을 읽고 하므로 속을 수 있고, 실행마다 돈이 더 든다. 확인한 것처럼 보이는 것이 더 나쁘다. 사용자가 시험 명령을 목표에 적으면 에이전트가 돌린다.
- **다시 열면 이어 가기**: 자리를 비운 사이 세션이 죽었다 살아나면 묻지 않고 돈을 쓴다. 한 번 누르면 된다.
- **UI가 없어도 이어 가기**: 답할 사람이 없고, "UI가 없으면 새 실행은 없다"를 깬다.
- **곁질문을 갈라낸 세션으로**: 샌드박스와 pi가 하나 더 뜨고 목록에 남는다.
- **곁질문에 읽는 도구 주기**: 유용하지만 도는 실행과 같은 폴더에서 일이 둘이 된다. 찾아야 하는 것은 탐색자나 다음 메시지의 몫이다.
- **값싼 모델로 답하기**: 다른 모델은 cache를 못 써서 긴 대화에서는 더 비쌀 수 있고, 고르지 않은 제공사로 갈 수도 있다.

## Consequences

- 실행 하나가 끝없이 길 수 있다. 자리를 비울 때는 비용 한도를 함께 정하라고 목표를 정하는 화면이 말한다.
- 한도에 거의 닿았으면 곁질문이 잡아 둔 값 때문에 도는 실행의 요청이 나가지 못할 수 있다. 그 반대도 있다. 요청 하나를 proxy가 붙잡아 두지는 않는다(ADR 0015). 그래서 나가지 못한 요청의 실행은 거기서 끝나고, 목표가 있으면 위의 표처럼 한 번 더 한다. 목표가 없는 실행은 전처럼 ADR 0015의 줄이 까닭을 말하고 사용자가 다시 보낸다.
- 안의 코드는 쉰다고 꾸며 실행의 수를 빨리 쓰게 할 수 있다. 정한 수를 넘기지는 못한다.
- 안의 코드는 곁질문의 답을 꾸미거나 어딘가에 적을 수 있다. 대화에 남기지 않는 것은 확장이 지키는 것이다. 밖에 남기지 않는 것은 세션 프로세스가 지킨다.

## 검사

- 상태 전이 단위와 property(`crates/core/tests/goal.rs`, 15개): `cp31_goal_goes_on_past_the_runs_of_the_user`, `cp31_message_of_a_run_lacks_the_goal`, `cp31_stop_leaves_the_goal_going`, `cp31_word_of_the_agent_passes_for_a_fact_or_makes_the_goal_longer`, `cp31_claim_from_before_the_users_message_ends_the_goal`, `cp31_run_goes_before_a_waiting_message_of_the_user`, `cp31_side_question_holds_the_money_and_ends_the_goal`, `cp31_reopened_or_branched_session_goes_on_by_itself`, `cp31_run_begins_without_leave`.
- 세션과 client 단위(`crates/session/src/asides.rs`, `crates/client/src/beside.rs`): `cp32_code_inside_begins_or_changes_a_side_question`, `cp32_side_question_is_asked_twice_or_without_end`, `cp32_stopped_side_question_goes_on`, `cp32_question_that_pi_did_not_take_waits_for_ever`, `cp32_side_question_is_lost_without_a_word`, `cp32_answer_is_never_shown_or_asked_for_without_end`, `cp32_why_a_question_was_refused_is_lost_or_stays`.
- 조립 시험(`crates/session/tests/assembly/unix/cp31.rs` 7개, `cp32.rs` 4개, macOS·Linux): `cp31_goal_runs_past_its_number_or_shows_our_words_as_the_users`, `cp31_word_of_the_agent_does_not_end_the_goal_or_passes_for_a_fact`, `cp31_goal_goes_on_after_a_stop`, `cp31_goal_goes_on_without_a_ui_or_in_the_next_process`, `cp31_files_of_a_later_run_stay_or_count_as_the_users`, `cp31_side_question_near_the_limit_ends_the_goal`, `cp31_stop_between_two_runs_is_lost`, `cp32_side_question_enters_the_conversation_or_disturbs_the_run`, `cp32_tool_call_of_a_side_question_is_carried_out`, `cp32_side_question_passes_the_limit_of_the_costs`, `cp32_stop_of_a_run_or_of_a_side_question_hits_the_other`.
- 두 UI(`apps/tui/src/tests/{goal,aside}.rs` 16개, `apps/gui/src/tests/{goal,aside}.rs` 21개, `voice.rs` 1개): `cp31_goal_begins_without_the_enter_of_the_user_on_the_number`, `cp32_question_is_asked_without_the_enter_of_the_user`, `cp31_gui_goal_begins_without_a_press_of_the_user`, `cp32_gui_side_question_is_asked_without_a_press_of_the_user`, `cp32_gui_words_that_were_heard_ask_a_side_question_or_begin_a_goal`.
- 확장(`packages/pi-extension/test/goal-and-aside.test.ts`, 4개): `goal_report`와 `/piecrust-aside` 동작.
- 필수 테스트 목록은 [critical path](../critical-paths.md)의 CP-31과 CP-32 줄에 있다.
- 첫 출시 전까지 `PROTOCOL`은 5를 유지한다(메시지 fixture는 `messages/v5-*.jsonl`에서 재생성).
- 사용자가 멈춘 곁질문은 proxy가 본문의 표식(`[PieCrust side question]`)으로 가려 한 번의 멈춤마다 끊긴 요청 하나에만 `by_user`를 인정한다(실제 멈춤 없이 공짜 절단을 만들 수 없으며, 같은 접두어로 시작하는 일반 프롬프트는 곁질문으로 오분류될 수 있다).
