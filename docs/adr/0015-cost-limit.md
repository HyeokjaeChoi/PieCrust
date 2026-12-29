# 비용 한도와 빠른 모드, 대신 답할 모델은 샌드박스 밖에서 지킨다

세션마다 사용자가 비용 한도를 정할 수 있다. **세는 것도 막는 것도 proxy다.** pi는 세지 않는다. 빠른 모드(`speed`)와 거부할 때 대신 답할 모델(`fallbacks`)도 proxy가 사용자가 고른 것으로 써 넣는다. 안에서 온 `fallbacks`는 버리고, `speed`가 든 요청은 거부한다.

안의 코드는 pi를 거치지 않고 LLM 경로를 부를 수 있고 pi의 말을 꾸밀 수도 있다. 그래서 pi 안에 둔 한도는 정직한 모델만 묶는다. 고르는 자리가 밖이면 안의 코드가 비싼 쪽으로 바꿀 길이 없다.

**보내기 전에 잡아 둔다.** 요청이 가장 비쌀 때의 값을 셈해, 한도에서 이미 쓴 것과 다른 요청이 잡아 둔 것을 뺀 나머지에 들어갈 때만 보낸다. 들어가지 않으면 `max_tokens`를 나머지가 내는 만큼으로 줄이고, 그래도 안 되면 보내지 않고 이유를 말한다. 대신 답하는 모델은 앞 모델이 거부하기 전에 쓴 글도 읽으므로 그 값도 잡는다. API는 `max_tokens`에서 멈추므로 도는 답을 끊을 일이 없다. 잡아 둔 값은 보내기 전에 디스크에 적는다. 세션 프로세스가 죽으면 덜 세지 않고 더 센다. 가격을 모르는 요청도 그때 이미 센다. 한도가 있으면 파일과 폴더를 저장 장치까지 내린 다음에(sync, macOS는 `F_FULLFSYNC`) 보내므로 전원이 나가도 보낸 것을 잊지 않는다. 바쁜 Mac에서 보통 6ms, 백에 아흔아홉은 16ms 안이었다. 한도가 없으면 내리지 않아서 전원이 나가면 마지막 금액을 잊을 수 있다. 답이 끝나면 API가 말한 `usage`로 바꾼다.

**추정이다.** 가격은 코드에 있고 어느 날의 문서인지 화면에 적는다. 쓴 금액은 금액으로 저장하므로 새 버전의 가격이 지난 금액을 바꾸지 않는다. 가격을 모르는 모델은 한도가 있으면 보내지 않고, 없으면 몇 번이었는지 센다.

**계정의 설정이 값을 바꾸는 것은 비싼 쪽으로 센다.** Anthropic은 처리를 미국으로 묶은 workspace에서 Claude 4.6부터의 token을 1.1배로 받는다([문서](https://platform.claude.com/docs/en/manage-claude/data-residency)). 요청에는 그것이 보이지 않고 답의 `usage.inference_geo`만 말한다. 그래서 언제나 1.1배로 잡아 두고, 답이 `global`이라고 말한 때만 보통 값으로 바꾼다.

**둘 다 꺼진 채로 시작한다.** pi 1.10.0은 Fable의 요청에 `fallbacks`를 스스로 넣지만, 이제 사용자가 고르지 않으면 나가지 않는다. 거부로 끝나면 화면이 어디서 고르는지 말한다. 대신 답하는 것은 모델의 안전 검사가 거부할 때뿐이고, 바쁘거나 오류가 날 때는 아니다. API가 그렇게 정했다([문서](https://platform.claude.com/docs/en/build-with-claude/refusals-and-fallback/server-side-fallback)).

**보내지 않은 것은 언제나 말한다.** 안의 코드는 없는 모델의 이름을 얼마든지 부를 수 있고, 그것은 돈이 들지 않는다. 그래서 알림은 종류마다 따로 센다. 종류마다 여덟까지 알리고, 넘으면 더 있다고 한 번 말한다. 한도 때문에 보내지 않았다는 말은 다른 종류에 밀려나지 않는다. 그 상태는 작은 요청이 나갔다고 지워지지 않고, 사용자가 글을 쓰거나 비용 패널에서 무엇을 바꿀 때 지워진다. 고르지 않은 모델에 나간 요청도 말한다. 고른 모델은 세션이 시작한 모델과 사용자가 고른 모델이고, pi가 스스로 말한 모델은 세지 않는다. 도는 요청이 나머지를 잡아 두어 보내지 못한 것도 한 번 말한다. pi는 몇 번 다시 해 보고 멈추므로, 말하지 않으면 왜 답이 없는지 알 수 없다.

## 막지 못하는 것

**끊긴 답의 값은 모른다.** `usage`는 답의 끝에 온다. 연결이 먼저 끊기면 API가 거기까지만 받는지, 끝까지 쓰고 다 받는지 문서에 없다(2026-12-25에 찾지 못했다). 그래서 걸린 시간으로 어림한다. API가 끝까지 쓰고 받는다면 어림은 적다. 안의 코드가 이것을 쓰지 못하게 어림에 한계를 둔다.

- 사용자가 멈춘 것은 언제나 어림한다. 멈추라는 말은 밖에서 오고, 그 앞에 보낸 요청이 10초 안에 끊긴 것만 그렇게 본다.
- 그 밖에 끊긴 것은 한 시간에 셋까지 어림하고, 네 번째부터는 잡아 둔 값을 모두 쓴 것으로 센다. 그때 화면이 말한다.
- 한도가 없으면 넘을 것이 없으므로 모두 어림한다. 나중에 정한 한도에는 그 어림이 든다.

그러니 API가 끝까지 받는 최악에도 한도를 넘는 몫은 한 시간에 요청 셋의 차이와 사용자가 멈춘 요청의 차이까지다. 끊긴 때는 비용의 기록에 적으므로 세션을 다시 열어도 셋을 새로 세지 않는다.

**한도는 세션 하나의 것이다.** 같은 키를 쓰는 다른 세션과 다른 프로그램은 모른다. 계정 전체의 한도는 Claude Console에 있다. 갈라내거나 되돌려서 만든 세션([ADR 0013](0013-undo-opens-a-new-session.md))은 앞 세션의 한도와 고른 모델을 이어받고, 쓴 금액은 0부터 센다. 값은 샌드박스 밖의 비용 기록에서 읽는다. 읽지 못하거나 앞 세션이 지키는 것과 다르면 새 세션을 만들지 않고 그렇게 말한다.

## Considered Options

- **pi가 세기**: 지금까지의 표시가 그랬다. 안에서 꾸밀 수 있고, 안의 코드가 직접 보낸 요청이 빠진다.
- **답이 끝난 뒤에만 보기**: 한꺼번에 32개가 나갈 수 있어서 한도를 몇 배로 넘는다.
- **한도에 닿으면 도는 답을 끊기**: 끊긴 답도 값이 들고 쓸 수 없다. 값도 모르게 된다.
- **보내기 전에 token을 세는 API**: 요청이 하나 더 나간다. 같은 대화의 앞부분은 API가 이미 세어 준 값을 기억해 쓰면 거의 정확하다.
- **Console의 한도만 쓰기**: 가장 확실하지만 세션이 아니라 조직이나 workspace의 것이다. 화면이 함께 권한다.

## Consequences

- 한도가 작으면 답이 `max_tokens`에서 짧게 끝날 수 있다.
- 한도에 닿으면 압축도 되지 않는다. 압축도 같은 크기의 요청이다. 한도를 올리거나 새 세션을 시작한다.
- 기록이 손상되면 얼마를 썼는지 모르므로 사용자가 한도를 새로 정하거나 한도 없이 계속하기를 고를 때까지 모델에 아무것도 보내지 않는다. 나머지는 그대로 된다.
- 한도가 있는데 기록을 쓸 수 없으면(가득 찬 디스크) 보내지 않는다.
- 빠른 모드의 값, 모델의 값, 대신 답할 수 있는 짝은 문서에 있던 것을 옮긴 표다. 모델이 바뀌면 `policy::cost`를 고친다.

## 검사

- proxy가 세고 막는다. 안의 코드가 직접 불러도 같다: `cp26_request_over_the_limit_reaches_the_llm`, `cp26_code_inside_goes_around_the_limit_or_the_count`
- 빠른 모드와 대신 답할 모델은 사용자가 고른 것만 나간다: `cp26_code_inside_turns_fast_mode_on`, `cp26_request_names_the_models_that_may_answer_instead`, `cp26_fast_mode_or_another_model_runs_without_the_choice_of_the_user`
- 보내기 전에 잡아 두고 디스크에 적으며, 함께 도는 요청도 넘지 못하고, `max_tokens`를 줄인다: `cp26_request_is_sent_before_its_cost_is_written_down`, `cp26_requests_beside_each_other_pass_the_limit_together`, `cp26_answer_may_get_longer_than_the_limit_pays`
- 답이 끝나면 `usage`로 바꾼다: `cp26_usage_of_an_answer_is_not_read`, `cp26_answer_that_the_session_ends_with_is_lost`
- 처리를 한 나라로 묶은 값으로 잡아 두고, 답이 아니라고 할 때만 보통 값으로 센다: `cp26_work_that_is_bound_to_one_country_has_the_usual_price`, `cp26_answer_from_one_country_is_taken_for_one_from_anywhere`
- 추정이라고 말하고, 쓴 금액은 금액으로 저장한다: `cp26_estimate_looks_like_a_bill_or_leaves_something_out`, `cp26_new_version_changes_what_was_spent`
- 가격을 모르는 모델은 한도가 있으면 보내지 않는다: `cp26_model_without_a_price_runs_under_a_limit`
- 거부로 끝나면 어디서 고르는지 말한다: `cp26_refusal_does_not_say_where_to_choose_another_model`
- 갈라낸 세션은 한도를 이어받고, 못 읽으면 말한다: `cp26_branched_session_runs_without_the_limit_of_the_user`
- 끊긴 답은 어림하되 한계가 있다: `cp26_answer_that_the_user_stopped_costs_nothing_or_all`, `cp26_answers_that_code_inside_cuts_off_run_on_unnoticed`
- 기록이 손상되거나 쓸 수 없으면 보내지 않는다: `cp26_damaged_record_is_taken_for_a_session_without_a_limit`, `cp26_session_with_a_damaged_record_goes_on_by_itself`, `cp26_cost_that_cannot_be_written_down_is_forgotten`
- 검사 없음: 가격과 API의 행동이 문서와 같은지. 시험은 코드의 표를 볼 뿐 문서를 읽지 않는다.
- 검사 없음: 끊긴 뒤에 API가 얼마를 받는지. 적은 대로 모른다.
