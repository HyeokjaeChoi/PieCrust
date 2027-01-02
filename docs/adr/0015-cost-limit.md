# The cost limit, fast mode and fallback models are kept outside the sandbox

The user can set a cost limit per session. **Both counting and blocking are done by the proxy.** pi does not count. Fast mode (`speed`) and the models that answer instead on a refusal (`fallbacks`) are also written in by the proxy, as the user chose them. `fallbacks` that come from inside are thrown away, and a request with `speed` is refused.

Code inside can call the LLM path without going through pi, and can also fake pi's words. So a limit placed inside pi binds only an honest model. With the place of choosing outside, code inside has no way to change to the more expensive side.

**It is set aside before sending.** The cost of the request at its most expensive is calculated, and it is sent only when it fits in what is left of the limit after what was already spent and what other requests have set aside. If it does not fit, `max_tokens` is reduced to what the rest can pay for, and if that still does not work, it is not sent and the reason is said. If it would fit without what running requests have set aside, it waits. A fallback model also reads what the earlier model wrote before refusing, so that cost is set aside too. The API stops at `max_tokens`, so there is never a need to cut off a running answer. The set-aside amount is written to disk before sending. If the session process dies, it counts more, not less. Requests of unknown price are also already counted then. With a limit, it is sent after the file and folder are pushed down to the storage device (sync, `F_FULLFSYNC` on macOS), so even on power loss what was sent is not forgotten. On a busy Mac it was usually 6ms, and within 16ms 99 times out of a hundred. Without a limit it is not pushed down, so on power loss the last amount may be forgotten. When the answer ends, it is replaced with the `usage` the API reported.

**It is an estimate.** The prices are in the code, and the screen writes the date of the document they are from. Money spent is stored as money, so a new version's prices do not change past amounts. A model of unknown price is not sent when there is a limit, and without one the number of times is counted.

**Account settings that change the price are counted on the expensive side.** Anthropic charges 1.1 times for tokens from Claude 4.6 on in a workspace that binds processing to the United States ([docs](https://platform.claude.com/docs/en/manage-claude/data-residency)). The request does not show this; only `usage.inference_geo` of the answer says it. So it is always set aside at 1.1 times and changed to the usual price only when the answer says `global`.

**Both start off.** pi 1.10.0 puts `fallbacks` into Fable requests on its own, but now they do not go out unless the user chooses. When it ends with a refusal, the screen says where to choose. A fallback answers only when the model's safety check refuses, not when it is busy or errors. The API set it that way ([docs](https://platform.claude.com/docs/en/build-with-claude/refusals-and-fallback/server-side-fallback)).

**What was not sent is always said.** Code inside can call the names of nonexistent models as often as it likes, and that costs nothing. So notices are counted separately by kind. Up to eight per kind are reported, and beyond that it says once that there are more. The message that something was not sent because of the limit is not pushed out by other kinds. That state is not cleared because a small request went out; it is cleared when the user writes text or changes something in the cost panel. A request that went to a model that was not chosen is also reported. The chosen models are the model the session started with and the models the user picked; models that pi says by itself are not counted.

**A request waits for what others have set aside.** What a running request has set aside is mostly much more than it costs in the end, so near the limit a request often does not fit only for as long as another one runs. The proxy keeps such a request until there is room.

- While it waits it is not sent, sets nothing aside and costs nothing. It does not pass the limit: it is decided anew each time, with what the user has chosen by then.
- Requests go out in the order in which they came. A new one stands behind those that wait, also if it would fit at once. Otherwise small requests could keep a large one waiting for ever. A web search or an image does not stand in the line: while anybody waits it is refused, and the agent hears why.
- The first one looks again after every change of the account. It then goes out, waits on, or is refused because what ran was dear.
- The user can stop at any time. Then pi closes the connection, and the request leaves the line. The same holds when code inside leaves, or dies, also if it has sent something behind its request. A client that stays and sends more is refused.
- Both UIs say so in the line above the input for as long as it lasts: what it waits for, and that it goes on by itself. The stop is beside it, as during every run. It is also told once in the conversation, with what the user can do, so that `piecrust -p` and an editor over ACP say it too.
- At most 32 requests are in the proxy at once, those that wait among them.

A known limit: a request that waits keeps its place among those 32 and the memory of its body, 64 MiB for all together. If others fill one of the two, a further request is refused with 503 or 408 and does not stand in the line. pi tries again after that.

**A dead request does not keep others waiting.** The proxy ends a request whose API says nothing for 300 seconds, counted from when it goes out, and again from each piece of the answer. It also ends one whose client takes nothing of the answer for 300 seconds. The limit is for each silence and not for the whole: an answer that goes on may take as long as it likes, and those behind it wait for that long, until the user stops one of them. That holds for every way to a model: all forms of API, the user's own servers, side questions, summaries, searches and images. Searches and images end after 120 and 180 seconds in any case. What was set aside is then settled like that of any other answer that was cut off.

pi has such a limit of its own, also of 300 seconds (measured with pi 1.10.0 and all five forms of API). But it counts from when pi asks, and cannot tell a request that waits for money from an API that is dead. An informational answer (HTTP 1xx) does not change that. So it is turned off (`httpIdleTimeoutMs`) and the proxy counts instead. Nothing inside gets a new power by that: code inside could keep a connection open before too, and the money is counted outside.

The same setting holds for everything else that pi asks the proxy for over HTTP. None of it has lost an end by that. A browser tool, a host command and a call of an MCP server get a space every 60 seconds while they wait, so pi's limit never ended them. They end by their own: an approval after 30 minutes, a call of an MCP server after 10, the list of its tools after one, each order to the browser after 30 seconds at most. A program of the host runs until it ends or the user stops it. A tunnel ends after 10 minutes without a byte.

- If the proxy dies, its connections close with it. pi sees an error at once, tries again a few times and gives up. The proxy is a part of the session process, so the session has ended too.
- If the proxy hangs and keeps its connections, pi waits until the user stops (none of the five forms had given up after 16 minutes). The stop does not need the proxy: the session process tells pi, and ends it if it does not obey.

## What cannot be prevented

**The cost of a cut-off answer is unknown.** `usage` comes at the end of the answer. Whether the API charges only up to that point when the connection is cut first, or writes to the end and charges it all, is not in the documentation (not found on 2026-12-25). So it is estimated from the time taken. If the API writes to the end and charges, the estimate is low. The estimate is bounded so that code inside cannot exploit this.

- What the user stopped is always estimated. The word to stop comes from outside, and only requests sent before it and cut within 10 seconds are seen that way.
- Other cut-offs are estimated up to three per hour, and from the fourth on the whole set-aside amount is counted as spent. The screen says so then.
- Without a limit there is nothing to exceed, so all are estimated. A limit set later includes those estimates.

So in the worst case, where the API charges to the end, the amount by which the limit is exceeded is at most the difference of three requests per hour and the difference of the requests the user stopped. Cut-off times are written in the cost record, so reopening a session does not count three afresh.

**A limit belongs to one session.** It does not know about other sessions or other programs using the same key. The limit for the whole account is in the Claude Console. A session made by forking or undoing ([ADR 0013](0013-undo-opens-a-new-session.md)) inherits the earlier session's limit and chosen model, and counts money spent from 0. The values are read from the cost record outside the sandbox. If it cannot be read, or differs from what the earlier session keeps, no new session is made and this is said.

## Considered Options

- **pi counts**: the display until now did this. It can be faked inside, and requests that code inside sends directly are missed.
- **Looking only after the answer ends**: 32 can go out at once, exceeding the limit several times over.
- **Cutting off running answers when the limit is reached**: a cut-off answer still costs and cannot be used. Its cost becomes unknown too.
- **An API that counts tokens before sending**: one more request goes out. For the front part of the same conversation, remembering and using the values the API already counted is almost exact.
- **Refusing a request that does not fit beside others** (until the first release): pi tries again after 2, 4 and 8 seconds and gives up. If the other request ran for longer, the turn ended without an answer although the limit was not reached.
- **Keeping pi's own limit and sending it signs of life**: pi takes only an answer that has begun for one. The status would have to be 200 before it is known whether the request goes out at all.
- **Using only the Console's limit**: the most certain, but it belongs to the organization or workspace, not the session. The screen recommends it too.

## Consequences

- With a small limit, an answer may end short at `max_tokens`.
- Once the limit is reached, compaction does not happen either. Compaction is a request of the same size. Raise the limit or start a new session.
- If the record is damaged, how much was spent is unknown, so nothing is sent to the model until the user sets a new limit or chooses to continue without one. The rest works as it is.
- If there is a limit and the record cannot be written (full disk), nothing is sent.
- The fast mode price, model prices and the possible fallback pairs are a table copied from what was in the documentation. When models change, fix `policy::cost`.

## Tests

- The proxy counts and blocks. The same when code inside calls directly: `cp26_request_over_the_limit_reaches_the_llm`, `cp26_code_inside_goes_around_the_limit_or_the_count`
- Only the fast mode and fallback models that the user chose go out: `cp26_code_inside_turns_fast_mode_on`, `cp26_request_names_the_models_that_may_answer_instead`, `cp26_fast_mode_or_another_model_runs_without_the_choice_of_the_user`
- It is set aside and written to disk before sending, requests running together cannot exceed it, and `max_tokens` is reduced: `cp26_request_is_sent_before_its_cost_is_written_down`, `cp26_requests_beside_each_other_pass_the_limit_together`, `cp26_answer_may_get_longer_than_the_limit_pays`
- When the answer ends it is replaced with `usage`: `cp26_usage_of_an_answer_is_not_read`, `cp26_answer_that_the_session_ends_with_is_lost`
- It is set aside at the price for processing bound to one country, and counted at the usual price only when the answer says it is not: `cp26_work_that_is_bound_to_one_country_has_the_usual_price`, `cp26_answer_from_one_country_is_taken_for_one_from_anywhere`
- It is said to be an estimate, and money spent is stored as money: `cp26_estimate_looks_like_a_bill_or_leaves_something_out`, `cp26_new_version_changes_what_was_spent`
- A request that does not fit beside others waits, in the order of arrival, and costs nothing until it goes out: `cp26_request_runs_beside_another_one_that_holds_the_rest`, `cp26_request_that_waits_for_others_is_not_told`, `cp26_request_that_has_waited_is_sent_with_an_older_choice`, `cp26_request_that_has_waited_goes_to_a_maker_that_is_not_chosen`, `cp26_request_that_waits_for_code_inside_fails_without_a_reason`, `cp26_headless_run_that_waited_in_vain_does_not_name_the_limit`
- It is visible while it waits, and how to stop it: `cp26_request_that_waits_for_money_is_not_seen`, `cp26_wait_for_money_is_hidden_or_cannot_be_stopped`, `cp26_gui_wait_for_money_is_hidden_or_cannot_be_stopped`
- No dead request runs on, and an answer that goes on is not cut: `cp26_long_answer_or_a_long_wait_is_taken_for_silence`, `cp26_silent_api_keeps_the_turn_and_the_money_for_ever`, `cp26_client_that_reads_nothing_keeps_the_money_for_ever`, `cp27_search_without_an_answer_never_ends`, `cp26_image_that_nobody_waits_for_costs_nothing`
- The rules of the limit and of the wait are specified in `specs/spending.qnt`, and its runs are replayed on the proxy: `cp26_spending_differs_from_the_specification_on_a_recorded_run`
- No test: what pi does when the proxy hangs. It was measured once, as written above.
- A model of unknown price is not sent when there is a limit: `cp26_model_without_a_price_runs_under_a_limit`
- When it ends with a refusal, where to choose is said: `cp26_refusal_does_not_say_where_to_choose_another_model`
- A forked session inherits the limit, and says so if it cannot be read: `cp26_branched_session_runs_without_the_limit_of_the_user`
- A cut-off answer is estimated, within bounds: `cp26_answer_that_the_user_stopped_costs_nothing_or_all`, `cp26_answers_that_code_inside_cuts_off_run_on_unnoticed`
- If the record is damaged or cannot be written, nothing is sent: `cp26_damaged_record_is_taken_for_a_session_without_a_limit`, `cp26_session_with_a_damaged_record_goes_on_by_itself`, `cp26_cost_that_cannot_be_written_down_is_forgotten`
- No test: that prices and the API's behavior match the documentation. The tests look only at the table in the code and do not read the documentation.
- No test: how much the API charges after a cut-off. As written, it is unknown.
