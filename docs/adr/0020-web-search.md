# 웹 검색은 사용자가 켠 세션에서만, 검색어 하나를 실은 따로 만든 요청으로 한다

소유자가 2026-12-26에 웹 검색을 넣기로 했다. [M7 설계 8절](../design-m7.md)이 적어 둔 방법을 따르고, 여기서는 정한 것과 [ADR 0019](0019-model-makers.md)로 달라진 것을 적는다. 둘이 다르면 이 문서가 맞다. Built so far are steps 1 to 3 of [만드는 순서](#만드는-순서) (order of work). It is turned on in the environment panel of the TUI and the GUI, and in headless.

**검색만 하고 가져오기는 하지 않는다.** 안의 도구 `web_search`는 검색어 하나만 proxy에 준다. 세션 프로세스가 검사하고, 목록에 남기고, 검색만 하는 작은 LLM 요청을 새로 만들어 보낸다. 돌려주는 것은 제목, 주소, 인용한 글이다. 페이지는 지금처럼 도메인 승인을 받아 연다. 본 대화의 요청에 서버 도구를 넣는 것은 어느 제공사에서도 계속 거부한다.

## 왜 따로 만드나

- **보내기 전에 본다.** 대화 안에서 검색하면 검색어를 모델이 제공사 안에서 정하고 우리는 답에서야 안다. 따로 만들면 검사, 횟수, 한도, 목록이 모두 앞에 온다.
- **검색 결과가 더 빼낼 것이 없다.** 결과를 읽는 모델은 검색어밖에 모른다. 대화 안이었다면 결과에 심은 글이 폴더의 내용을 다음 검색어에 싣게 할 수 있고, 그 사이에 아무도 보지 않는다.
- **어느 모델과도 된다.** 대화가 DeepSeek의 것이어도 도구의 모양이 같다. pi 1.10.0은 서버 도구의 답을 버리므로 대화 안에서는 어느 모델과도 되지 않는다.

## 누가 검색하나

| 차례 | 검색하는 곳 | 쓰는 것 |
|---|---|---|
| 1 | Anthropic | `web_search_20250305`, `allowed_callers: ["direct"]`, `max_uses: 1`, 표에서 가장 싼 모델 |
| 2 | OpenAI | `web_search`, `external_web_access: false`, `max_tool_calls: 1`, `store: false`, `service_tier: default`, 표에서 가장 싼 모델 |

**새 계정은 필요 없다.** 대화의 제공사가 둘 가운데 하나면 그곳이 하고, 아니면 키가 있는 곳이 위의 차례로 한다. 스위치에 누가 하는지 적혀 있고, 켜져 있는 동안 바뀌지 않는다. When the user changes the maker of the conversation and another company would search, the search is turned off and that is said. Whoever turns it on again sees the name of that company. 그곳의 키는 켤 때 읽는다. 이것으로 그 제공사가 대화에 열리지는 않는다. 검색어만 간다.

둘 다 1,000번에 $10이고 결과가 되는 token은 따로다. OpenAI는 이 설정에서 색인과 cache만 쓴다고 적는다. Anthropic은 페이지를 그때 여는지 적지 않았다. 우리 요청에 주소를 열라는 말은 없지만, 검색어가 주소일 수는 있다([막지 못하는 것](#지키는-것)). 다른 제공사의 검색은 페이지를 열거나 끄는 법을 찾지 못해 쓰지 않는다([본 것](../evidence/m7-model-makers.md)).

Someone with neither key is told, in place of the switch, "웹 검색에는 Anthropic이나 OpenAI의 API key가 있어야 합니다." (web search needs an API key of Anthropic or OpenAI). 이것이 모자라면 Brave Search를 셋째로 더한다. 자기 색인만 쓰고 모델을 거치지 않는다. 대신 계정과 카드가 있어야 하고 검색어를 90일까지 둔다.

## 사용자가 하는 것

- **세션마다 꺼진 채로 시작한다.** 사용자가 실행 환경 패널에서 켤 때 한 번 묻고, 검색마다 묻지 않는다. 켜는 것이 승인이다.
- 켤 때 하는 말: "에이전트가 정한 검색어가 묻지 않고 <회사>로 나갑니다. 검색어에는 이 폴더에서 읽은 내용이 들어갈 수 있습니다. 1,000번에 $10이 듭니다." Anthropic이면 `Anthropic과 미국의 검색 회사(Brave Search 등)`라고 쓴다. 하위 처리자 목록에 있는 이름이다.
- 켜져 있는 동안 표시가 남고, 나간 검색어는 모두 밖에서 적은 목록에 남는다.
- 계획 모드에서도 된다. 에이전트가 켜 달라고 말할 수는 있지만 켤 수는 없다.
- headless에서는 `--web-search`가 켜는 말이고, 그 실행에서만 켜진다. 예약(`--every`, `--at`)을 만들 때 적으면 예약한 실행마다 켜진다. 그렇게 적은 것도 사용자다.

## 지키는 것

`policy::search`가 정한다: 본문은 `{"query"}` 하나, 1~300자 한 줄, 화면에서 달라지는 문자는 거부, 한 번에 하나, 1분에 10번, 세션에 100번. 글자는 NFC로 바꾸고 이어진 빈칸을 하나로 줄인 뒤에 세고, 센 것과 적은 것과 보낸 것이 같은 글이다. 답은 정한 자리의 글만 꺼내고, 글과 주소를 신뢰하지 않는 글로 그린다.

보내는 차례는 이렇다. 켜져 있나, 수가 남았나, 값을 잡았나([ADR 0015](0015-cost-limit.md)), API에 닿았나, 목록을 디스크에 적었나, 아직 켜져 있나, 그리고 보낸다. 목록은 세션의 폴더에 있어 다시 연 세션도 이어 세고, 읽지 못하면 그 세션에서는 검색하지 않는다.

보내기 전에 적으므로 목록에 있다고 나간 것은 아니다. 그래서 검색마다 셋 가운데 하나로 적는다: 나갔다(답이 왔다), 나갔는지 모른다(답이 없거나, 적기 전에 프로세스가 끝났다), 나가지 않았다(적는 동안 에이전트가 그만두었다). 화면은 이것보다 많이 말하지 않는다. 나가지 않은 것도 센다. 그만두기를 되풀이해 디스크에 끝없이 쓰게 하지 못한다. 에이전트에게도 "보내지 않았다"와 "보냈지만 결과가 없다"를 갈라 말하고, 다른 말로 다시 해 보라고 하지 않는다. 그때마다 값이 든다.

At Anthropic $0.033 is held. 검색 $0.01에, 모델이 읽는 100,000 token과 쓰는 20,480 token을 더한 것이다. 서버 도구가 든 요청은 모델을 여러 번 부를 수 있어 `max_tokens`보다 많이 쓰고, 몇 번까지인지와 결과가 얼마나 긴지는 문서에 없다. 문서의 예는 모두 6,039 token이다. 실제 값은 `usage`로 센다. 보낸 뒤에 답을 읽지 못하면 잡은 값을 모두 쓴 것으로 센다. **빈틈:** 결과가 그보다 길면 그 검색 하나는 잡은 값보다 비쌀 수 있다. Haiku 5.5는 100,000 token을 넘는 요청의 값이 다섯 배다. 넘은 값도 세므로 그다음 요청부터는 한도가 막는다.

At OpenAI $0.027 is held: $0.01 for the search, plus 130,000 tokens that the model reads (at the price of a cache write) and 2,048 that it writes. Their documents put the context that search results take at up to 128,000 tokens, and `max_output_tokens` bounds the whole answer. The real cost is counted by `usage`, and the number of searches by the `web_search_call` items of the answer. Opening a page or finding in a page does not count as a search. Reasoning is off (`reasoning.effort: "none"`). `user_location` is sent without fields; leaving it out means the United States. The list of subprocessors of that company names none for search (read on 2026-12-26).

**막지 못하는 것.** 검색어에 담긴 비밀. 도메인 승인이 지키던 것 가운데 이것 하나를 연다. 받는 쪽이 공격자의 서버가 아니라 정해진 회사라는 것, 길이와 횟수, 남는 목록이 양을 줄이고 드러낼 뿐이다. 비밀처럼 생긴 글을 찾아 막는 검사는 넣지 않는다. 바꿔 적으면 지나가고, 막아 준다고 믿게 한다.

**검색어가 주소일 때도 막지 못한다.** `https://a.example/?d=…`도 검색어가 된다. 열라고 시키는 요청은 없지만, Anthropic은 검색할 때 페이지를 그때 여는지 적지 않았다. 그래서 그 주소가 절대 열리지 않는다고는 말하지 못한다. 열린다면 그 서버가 주소에 담긴 글을 받는다. 주소처럼 생긴 검색어를 막는 검사도 같은 까닭으로 넣지 않는다.

## Considered Options

- **대화의 요청에 서버 도구 넣기**: 가장 흔한 방법이고 모델이 여러 번 이어 찾는다. 위의 세 까닭으로 버린다.
- **가져오기(`web_fetch`)도 열기**: 안에서 고른 주소를 제공사가 연다. 주소에 비밀을 담아 아무 서버로나 보낼 수 있어 도메인 승인이 뜻을 잃는다.
- **검색 회사의 API를 기본으로**: 모델을 거치지 않아 싸고 빠르다. 대신 모두가 계정과 카드를 하나 더 만든다.
- **키 없이 되는 Tavily**: 아무것도 만들지 않아도 된다. 한도가 적혀 있지 않고, 한도에 닿으면 에이전트에게 하는 지시문이 답으로 온다. 사용자가 고르지 않은 회사가 하나 는다.
- **검색마다 묻기**: 습관으로 누르게 된다. 목록이 같은 것을 보여 준다.
- **한 번 켜면 다음 세션에도 켜 두기**: 폴더마다 읽는 내용이 다르다. 켠 것을 잊은 세션에서 검색어가 나간다.

## Consequences

- 본 모델은 페이지가 아니라 인용한 글만 본다. 더 읽으려면 도메인 승인이 필요하다.
- 검색 한 번이 모델 한 번을 거치므로 몇 초 걸린다. 그 모델이 검색어를 고칠 수 있다. 목록에는 보낸 것과 답에 적힌 것이 다르면 둘 다 남긴다.
- 조직의 관리자가 Claude Console에서 검색을 꺼 두었으면 되지 않는다. 화면이 그렇게 말한다.
- 만드는 PR이 `docs/master-plan.md` 2.6과 9.2, CP-06과 CP-19의 글을 고친다.

## Critical path 제안

| ID | 불변식 | 깨지면 | 첫 시험 | 강화 | 필수 |
|---|---|---|---|---|---|
| CP-27 **(새로 더함, 소유자 승인 전)** | 웹 검색은 사용자가 그 세션에서 켰을 때만, 켤 때 화면에 적힌 회사로만 나간다. 안에서 정하는 것은 검색어뿐이고, 나간 검색어는 모두 밖에 남아 화면에 보인다. 안에서 고른 주소를 열라는 요청은 없다. 횟수와 비용 한도에 든다. **빈틈:** 검색어에 담긴 비밀은 막지 못하고, 켤 때 그렇게 말한다. 검색어가 주소일 수 있고, 검색하는 회사가 그것을 열지 않는다고 적은 문서는 없다 | 모르는 사이에 폴더의 내용이 나간다. 검색을 핑계로 아무 서버에나 닿는다 | 켜기 전, 끈 뒤, 다른 필드, 긴 글. 가짜 API에 도착한 것과 목록을 비교 | 검색어 property, mutant 0 | M7 |

## 만드는 순서

| PR | 파일 | 시험 (모두 새것) | 심을 오류 | 함께 할 수 있나 |
|---|---|---|---|---|
| **1. 규칙과 길** (M). Anthropic. **만들었다** | `policy/src/{search,cost}.rs`, `proxy/src/{search,llm,spending}.rs`, `boundary/src/searches.rs` | `cp27_search_is_sent_before_the_user_turns_it_on`, `cp27_more_than_the_words_of_a_search_leaves`, `cp27_searches_go_on_past_their_number`, `cp27_answer_brings_more_than_text_and_addresses`, `cp26_cost_of_a_search_is_left_out`, 아래의 나머지 | 스위치를 보지 않기. 거부한 검색을 횟수에서 빼지 않고 보내기. 검색 값을 빼고 token만 세기 | ADR 0019의 1과 `spending.rs`에서 만난다. 이것을 먼저 합친다 |
| **2. 스위치, 목록, 도구** (M). **만들었다** | `testkit/src/anthropic.rs`, `pi-extension/src/features/search/`, `core`, `protocol`(번호 올림), `boundary/src/environment.rs`, 두 UI의 실행 환경 패널, headless | `cp27_search_is_missing_in_the_list_of_the_user`, `cp27_code_inside_turns_the_search_on`, `cp27_next_session_searches_by_itself`, `cp27_switch_names_another_company_than_the_one_that_gets_the_words` | 목록에 적기 전에 보내기. 회사의 이름을 상수로 쓰기. 스위치를 설정에 저장하기 | 1 뒤. `PROTOCOL`은 ADR 0019의 2와 차례를 맞춘다 |
| **3. OpenAI** (S). **Built** | `policy/src/search.rs`, `proxy/src/search.rs`, `core/src/search.rs`, `session/src/lib.rs` | `cp27_search_opens_pages_live`, `cp27_change_of_maker_moves_the_search_unasked`, `cp27_search_goes_on_over_a_company_that_the_user_did_not_read`, and the rest below | Drop `external_web_access` | after 2 and step 4 of ADR 0019 |
| **4. Brave** (S) | `policy/src/search.rs`, `proxy/src/search.rs`, 키 화면 | `cp27_key_of_the_search_goes_to_another_host` | host를 바꾸기 | 필요하다고 할 때 |

1과 2만으로 Anthropic의 키가 있는 사람은 쓸 수 있다. 새 의존성은 없다.

## 검사

- Only the user turns it on: `cp27_code_inside_turns_the_search_on`, `cp27_state_searches_without_the_user_or_in_the_next_process`, `cp27_next_session_searches_by_itself`. Only after all the words about turning it on were seen: `cp27_search_is_on_without_the_users_word_or_all_that_it_means`, `cp27_question_about_the_search_stays_when_it_means_nothing`, `cp27_headless_run_searches_unasked_or_does_not_say_who_gets_the_words`, `cp27_headless_run_goes_on_without_the_search_that_was_asked_for`, `cp27_search_without_its_key_is_offered_or_not_said_why`.
- Words go only to the company written on the screen: `cp27_switch_names_another_company_than_the_one_that_gets_the_words`, `cp27_search_goes_on_over_a_company_that_the_user_did_not_read`, `cp27_order_for_another_company_than_the_one_that_would_search_is_taken`, `cp27_question_names_another_company_than_the_one_that_would_search`, `cp27_change_of_maker_moves_the_search_unasked`, `cp27_search_leaves_after_the_user_has_changed_who_searches`, `cp27_search_over_openai_carries_claudes_headers_or_goes_to_another_host`.
- GUI의 스위치: `cp27_gui_search_is_on_without_the_users_word_or_all_that_it_means`, `cp27_gui_question_about_the_search_stays_when_it_means_nothing`, `cp27_gui_switch_says_on_while_the_key_is_only_being_read`, `cp27_gui_search_cannot_be_turned_off_while_the_environment_is_unread`.
- 켠 동안에만 나간다: `cp27_search_is_sent_before_the_user_turns_it_on`, `cp27_search_leaves_after_the_user_has_turned_it_off`, `cp27_search_is_on_in_a_session_that_goes_on_or_after_it_was_turned_off`.
- The inside decides nothing but the query: `cp27_more_than_the_words_of_a_search_leaves`, `cp27_search_opens_pages_live`, `cp27_any_words_change_the_request_or_leave_unseen`, `cp27_request_of_a_search_holds_something_of_the_sandbox`, `cp27_longer_text_leaves_in_another_form`, `cp27_words_that_do_not_show_leave`.
- Listed before it is sent, seen by the user, and still there after reopening: `cp27_search_is_missing_in_the_list_of_the_user`, `cp15_ui_hides_something_that_is_open`, `cp27_search_leaves_before_it_is_in_the_list`, `cp27_other_words_than_the_sent_ones_are_not_listed`, `cp27_other_words_than_openai_searched_for_are_not_listed`, `cp27_list_says_of_a_search_that_it_left_or_not_without_knowing`, `cp27_search_that_the_agent_gave_up_leaves_or_is_said_to_have_left`, `cp27_next_process_of_a_session_forgets_what_was_searched_or_searches_by_itself`, `cp27_damaged_list_is_taken_for_an_empty_one`.
- Number and cost: `cp27_searches_go_on_past_their_number`, `cp27_two_searches_run_at_the_same_time`, `cp26_cost_of_a_search_is_left_out`, `cp26_cost_of_a_search_over_openai_is_left_out`, `cp26_search_that_may_pass_the_limit_is_sent`, `cp26_failed_search_costs_too_little_or_too_much`.
- The answer: `cp27_answer_brings_more_than_text_and_addresses`, `cp27_page_draws_on_the_screen_or_fills_the_conversation`, `cp27_failed_search_is_told_as_an_answer`, `cp27_answer_of_openai_brings_more_than_text_and_addresses`, `cp27_page_over_openai_draws_on_the_screen_or_fills_the_conversation`, `cp27_failed_search_over_openai_is_told_as_an_answer`.
- 본 대화의 요청에 든 서버 도구는 그대로 거부한다: `cp06_type_that_pi_never_sent_is_forwarded`.
- 계획 모드에서도 된다: `packages/pi-extension/test/plan-and-todo.test.ts`.
- No check: whether the searching company does as its documents say. Whether `tool_choice` can force a search, whether the cheapest model uses the query as it is, and whether `gpt-6-luna` searches with `external_web_access: false` and no reasoning can be learned only by paid requests.
