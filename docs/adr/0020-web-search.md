# Web search happens only in a session where the user turned it on, as a separately made request that carries one query

The owner decided on 2026-12-26 to add web search. It follows the method written in [M7 design section 8](../design-m7.md); written here is what was decided and what changed with [ADR 0019](0019-model-makers.md). Where the two differ, this document is right. Built so far are steps 1 to 3 of the [order of work](#order-of-work). It is turned on in the environment panel of the TUI and the GUI, and in headless.

**It only searches and does not fetch.** The tool inside, `web_search`, gives the proxy only one query. The session process checks it, records it in a list, and makes and sends a new small LLM request that only searches. What comes back is titles, addresses and quoted text. A page is opened with a domain approval, as now. Putting a server tool into the request of the main conversation is still refused with every maker.

## Why it is made separately

- **We see it before it is sent.** With a search inside the conversation, the model decides the query at the maker and we learn it only from the answer. When it is made separately, the check, the count, the limit and the list all come first.
- **Search results have nothing more to leak.** The model that reads the results knows nothing but the query. Inside the conversation, text planted in a result could make the next query carry the content of the folder, with nobody looking in between.
- **It works with any model.** The tool has the same shape even when the conversation is DeepSeek's. pi 1.10.0 throws away the answer of a server tool, so inside the conversation it works with no model.

## Who searches

| Order | Where the search is done | What is used |
|---|---|---|
| 1 | Anthropic | `web_search_20250305`, `allowed_callers: ["direct"]`, `max_uses: 1`, the cheapest model of the table |
| 2 | OpenAI | `web_search`, `external_web_access: false`, `max_tool_calls: 1`, `store: false`, `service_tier: default`, the cheapest model of the table |

**No new account is needed.** If the maker of the conversation is one of the two, it does the search; otherwise the one whose key exists does it, in the order above. The switch says who does it, and that does not change while it is on. When the user changes the maker of the conversation and another company would search, the search is turned off and that is said. Whoever turns it on again sees the name of that company. Its key is read at the time of turning on. This does not open that maker to the conversation. Only the query goes there.

Both cost $10 per 1,000 searches, and the tokens that become the results are separate. OpenAI writes that in this setting it uses only its index and cache. Anthropic does not write whether it opens pages at that time. Our request holds no instruction to open an address, but a query can be an address ([what it cannot block](#what-is-guarded)). The search of other makers is not used, because it opens pages or no way to turn that off was found ([what was seen](../evidence/m7-model-makers.md)).

Someone with neither key is told, in place of the switch, "웹 검색에는 Anthropic이나 OpenAI의 API key가 있어야 합니다." (web search needs an API key of Anthropic or OpenAI). If this is not enough, Brave Search is added as a third. It uses only its own index and does not go through a model. It does need an account and a card, and it keeps queries for up to 90 days.

## What the user does

- **Every session starts with it off.** The user is asked once when turning it on in the environment panel, and is not asked at each search. Turning it on is the approval.
- What is said when turning it on: "에이전트가 정한 검색어가 묻지 않고 <회사>로 나갑니다. 검색어에는 이 폴더에서 읽은 내용이 들어갈 수 있습니다. 1,000번에 $10이 듭니다." ("The queries that the agent decides go to <company> without asking. A query can contain content read from this folder. 1,000 searches cost $10.") For Anthropic it writes `Anthropic과 미국의 검색 회사(Brave Search 등)` ("Anthropic and US search companies (Brave Search and others)"). That is the name in the list of subprocessors.
- While it is on, a mark stays on the screen, and every query that went out stays in a list written outside.
- It also works in plan mode. The agent can ask for it to be turned on, but cannot turn it on.
- In headless, `--web-search` is what turns it on, and it is on only for that run. If written when making a schedule (`--every`, `--at`), it is turned on for each scheduled run. The one who wrote it that way is also the user.

## What is guarded

`policy::search` decides: the body is only `{"query"}`, one line of 1 to 300 characters, characters that change how it looks on screen are refused, one at a time, 10 per minute, 100 per session. The text is converted to NFC and runs of spaces are reduced to one before counting, and what is counted, what is written down and what is sent are the same text. From the answer only the text in the set places is taken, and text and addresses are drawn as untrusted text.

The order of sending is this. Is it on, is there count left, was the cost held ([ADR 0015](0015-cost-limit.md)), was the API reached, was the list written to disk, is it still on, and then it is sent. The list is in the session's folder, so a reopened session goes on counting, and if it cannot be read, that session does not search.

Because it is written before sending, being in the list does not mean it went out. So each search is written as one of three: it went out (an answer came), it is unknown whether it went out (no answer, or the process ended before writing it down), it did not go out (the agent gave up while it was being written). The screen says no more than this. What did not go out is also counted. Giving up over and over cannot be used to write to disk without end. The agent is also told "보내지 않았다" ("it was not sent") and "보냈지만 결과가 없다" ("it was sent, but there is no result") as different things, and is not told to try again with other words. Each time costs money.

At Anthropic $0.033 is held. It is $0.01 for the search plus 100,000 tokens that the model reads and 20,480 that it writes. A request with a server tool can call the model several times and so uses more than `max_tokens`, and the documents do not say up to how many times or how long the results are. The example in the documents is 6,039 tokens in all. The real cost is counted by `usage`. If the answer cannot be read after sending, all that was held is counted as spent. **Gap:** if the results are longer than that, that one search can cost more than was held. Haiku 5.5 costs five times as much for a request over 100,000 tokens. The amount over is also counted, so from the next request on the limit blocks.

At OpenAI $0.027 is held: $0.01 for the search, plus 130,000 tokens that the model reads (at the price of a cache write) and 2,048 that it writes. Their documents put the context that search results take at up to 128,000 tokens, and `max_output_tokens` bounds the whole answer. The real cost is counted by `usage`, and the number of searches by the `web_search_call` items of the answer. Opening a page or finding in a page does not count as a search. Reasoning is off (`reasoning.effort: "none"`). `user_location` is sent without fields; leaving it out means the United States. The list of subprocessors of that company names none for search (read on 2026-12-26).

**What it cannot block.** A secret carried in a query. Of what domain approval guarded, this one thing is opened. That the receiver is a set company and not an attacker's server, the length and the count, and the list that stays only reduce the amount and expose it. No check that looks for text shaped like a secret and blocks it is added. It passes when written differently, and it makes people believe that it protects.

**It also cannot block a query that is an address.** `https://a.example/?d=…` can be a query too. No request tells them to open it, but Anthropic does not write whether it opens pages at the time of a search. So we cannot say that the address is never opened. If it is opened, that server receives the text carried in the address. A check that blocks queries shaped like addresses is not added either, for the same reason.

## Considered Options

- **Put a server tool into the request of the conversation**: this is the most common way, and the model searches several times in a row. It is dropped for the three reasons above.
- **Also open fetching (`web_fetch`)**: the maker opens an address chosen inside. A secret can be carried in the address and sent to any server, so domain approval loses its meaning.
- **Use a search company's API as the default**: it does not go through a model, so it is cheap and fast. But everyone has to make one more account and card.
- **Tavily, which works without a key**: nothing has to be made. No limit is written down, and when a limit is reached, an instruction to the agent comes as the answer. It adds one company that the user did not choose.
- **Ask at each search**: people end up pressing out of habit. The list shows the same thing.
- **Once turned on, keep it on in the next session too**: what is read differs from folder to folder. Queries would go out in a session where the user forgot that it was on.

## Consequences

- The main model sees only the quoted text, not the page. To read more, a domain approval is needed.
- One search goes through one model call, so it takes a few seconds. That model can change the query. When what was sent differs from what is written in the answer, the list keeps both.
- It does not work when the organization's admin has turned search off in Claude Console. The screen says so.
- The PR that builds it changes the text of `docs/master-plan.md` 2.6 and 9.2, CP-06 and CP-19.

## Proposed critical path

| ID | Invariant | If broken | First test | Hardening | Required |
|---|---|---|---|---|---|
| CP-27 **(newly added, not yet approved by the owner)** | Web search goes out only when the user turned it on in that session, and only to the company written on the screen at the time of turning it on. The inside decides only the query, and every query that went out stays outside and is shown on the screen. No request asks to open an address chosen inside. It counts toward the count and cost limits. **Gap:** a secret carried in a query cannot be blocked, and this is said when turning it on. A query can be an address, and no document says that the searching company does not open it | The content of the folder goes out without anyone knowing. Any server is reached under the pretext of searching | Before turning on, after turning off, other fields, long text. Compare what arrived at a fake API with the list | Query property, mutant 0 | M7 |

## Order of work

| PR | Files | Tests (all new) | Faults to plant | Can be done together |
|---|---|---|---|---|
| **1. Rules and route** (M). Anthropic. **Built** | `policy/src/{search,cost}.rs`, `proxy/src/{search,llm,spending}.rs`, `boundary/src/searches.rs` | `cp27_search_is_sent_before_the_user_turns_it_on`, `cp27_more_than_the_words_of_a_search_leaves`, `cp27_searches_go_on_past_their_number`, `cp27_answer_brings_more_than_text_and_addresses`, `cp26_cost_of_a_search_is_left_out`, and the rest below | Not looking at the switch. Sending without taking refused searches out of the count. Leaving out the search price and counting only tokens | Meets step 1 of ADR 0019 in `spending.rs`. This one is merged first |
| **2. Switch, list, tool** (M). **Built** | `testkit/src/anthropic.rs`, `pi-extension/src/features/search/`, `core`, `protocol` (number raised), `boundary/src/environment.rs`, the environment panels of the two UIs, headless | `cp27_search_is_missing_in_the_list_of_the_user`, `cp27_code_inside_turns_the_search_on`, `cp27_next_session_searches_by_itself`, `cp27_switch_names_another_company_than_the_one_that_gets_the_words` | Sending before writing to the list. Writing the company name as a constant. Saving the switch in the settings | After 1. `PROTOCOL` takes turns with step 2 of ADR 0019 |
| **3. OpenAI** (S). **Built** | `policy/src/search.rs`, `proxy/src/search.rs`, `core/src/search.rs`, `session/src/lib.rs` | `cp27_search_opens_pages_live`, `cp27_change_of_maker_moves_the_search_unasked`, `cp27_search_goes_on_over_a_company_that_the_user_did_not_read`, and the rest below | Drop `external_web_access` | after 2 and step 4 of ADR 0019 |
| **4. Brave** (S) | `policy/src/search.rs`, `proxy/src/search.rs`, the key screen | `cp27_key_of_the_search_goes_to_another_host` | Changing the host | When it is said to be needed |

With 1 and 2 alone, someone who has an Anthropic key can use it. There are no new dependencies.

## Tests

- Only the user turns it on: `cp27_code_inside_turns_the_search_on`, `cp27_state_searches_without_the_user_or_in_the_next_process`, `cp27_next_session_searches_by_itself`. Only after all the words about turning it on were seen: `cp27_search_is_on_without_the_users_word_or_all_that_it_means`, `cp27_question_about_the_search_stays_when_it_means_nothing`, `cp27_headless_run_searches_unasked_or_does_not_say_who_gets_the_words`, `cp27_headless_run_goes_on_without_the_search_that_was_asked_for`, `cp27_search_without_its_key_is_offered_or_not_said_why`.
- Words go only to the company written on the screen: `cp27_switch_names_another_company_than_the_one_that_gets_the_words`, `cp27_search_goes_on_over_a_company_that_the_user_did_not_read`, `cp27_order_for_another_company_than_the_one_that_would_search_is_taken`, `cp27_question_names_another_company_than_the_one_that_would_search`, `cp27_change_of_maker_moves_the_search_unasked`, `cp27_search_leaves_after_the_user_has_changed_who_searches`, `cp27_search_over_openai_carries_claudes_headers_or_goes_to_another_host`.
- The GUI switch: `cp27_gui_search_is_on_without_the_users_word_or_all_that_it_means`, `cp27_gui_question_about_the_search_stays_when_it_means_nothing`, `cp27_gui_switch_says_on_while_the_key_is_only_being_read`, `cp27_gui_search_cannot_be_turned_off_while_the_environment_is_unread`.
- It goes out only while on: `cp27_search_is_sent_before_the_user_turns_it_on`, `cp27_search_leaves_after_the_user_has_turned_it_off`, `cp27_search_is_on_in_a_session_that_goes_on_or_after_it_was_turned_off`.
- The inside decides nothing but the query: `cp27_more_than_the_words_of_a_search_leaves`, `cp27_search_opens_pages_live`, `cp27_any_words_change_the_request_or_leave_unseen`, `cp27_request_of_a_search_holds_something_of_the_sandbox`, `cp27_longer_text_leaves_in_another_form`, `cp27_words_that_do_not_show_leave`.
- Listed before it is sent, seen by the user, and still there after reopening: `cp27_search_is_missing_in_the_list_of_the_user`, `cp15_ui_hides_something_that_is_open`, `cp27_search_leaves_before_it_is_in_the_list`, `cp27_other_words_than_the_sent_ones_are_not_listed`, `cp27_other_words_than_openai_searched_for_are_not_listed`, `cp27_list_says_of_a_search_that_it_left_or_not_without_knowing`, `cp27_search_that_the_agent_gave_up_leaves_or_is_said_to_have_left`, `cp27_next_process_of_a_session_forgets_what_was_searched_or_searches_by_itself`, `cp27_damaged_list_is_taken_for_an_empty_one`.
- Number and cost: `cp27_searches_go_on_past_their_number`, `cp27_two_searches_run_at_the_same_time`, `cp26_cost_of_a_search_is_left_out`, `cp26_cost_of_a_search_over_openai_is_left_out`, `cp26_search_that_may_pass_the_limit_is_sent`, `cp26_failed_search_costs_too_little_or_too_much`.
- The answer: `cp27_answer_brings_more_than_text_and_addresses`, `cp27_page_draws_on_the_screen_or_fills_the_conversation`, `cp27_failed_search_is_told_as_an_answer`, `cp27_answer_of_openai_brings_more_than_text_and_addresses`, `cp27_page_over_openai_draws_on_the_screen_or_fills_the_conversation`, `cp27_failed_search_over_openai_is_told_as_an_answer`.
- A server tool in the request of the main conversation is still refused: `cp06_type_that_pi_never_sent_is_forwarded`.
- It also works in plan mode: `packages/pi-extension/test/plan-and-todo.test.ts`.
- No check: whether the searching company does as its documents say. Whether `tool_choice` can force a search, whether the cheapest model uses the query as it is, and whether `gpt-6-luna` searches with `external_web_access: false` and no reasoning can be learned only by paid requests.
