# The cost limit, fast mode and fallback models are kept outside the sandbox

The user can set a cost limit per session. **Both counting and blocking are done by the proxy.** pi does not count. Fast mode (`speed`) and the models that answer instead on a refusal (`fallbacks`) are also written in by the proxy, as the user chose them. `fallbacks` that come from inside are thrown away, and a request with `speed` is refused.

Code inside can call the LLM path without going through pi, and can also fake pi's words. So a limit placed inside pi binds only an honest model. With the place of choosing outside, code inside has no way to change to the more expensive side.

**It is set aside before sending.** The cost of the request at its most expensive is calculated, and it is sent only when it fits in what is left of the limit after what was already spent and what other requests have set aside. If it does not fit, `max_tokens` is reduced to what the rest can pay for, and if that still does not work, it is not sent and the reason is said. A fallback model also reads what the earlier model wrote before refusing, so that cost is set aside too. The API stops at `max_tokens`, so there is never a need to cut off a running answer. The set-aside amount is written to disk before sending. If the session process dies, it counts more, not less. Requests of unknown price are also already counted then. With a limit, it is sent after the file and folder are pushed down to the storage device (sync, `F_FULLFSYNC` on macOS), so even on power loss what was sent is not forgotten. On a busy Mac it was usually 6ms, and within 16ms 99 times out of a hundred. Without a limit it is not pushed down, so on power loss the last amount may be forgotten. When the answer ends, it is replaced with the `usage` the API reported.

**It is an estimate.** The prices are in the code, and the screen writes the date of the document they are from. Money spent is stored as money, so a new version's prices do not change past amounts. A model of unknown price is not sent when there is a limit, and without one the number of times is counted.

**Account settings that change the price are counted on the expensive side.** Anthropic charges 1.1 times for tokens from Claude 4.6 on in a workspace that binds processing to the United States ([docs](https://platform.claude.com/docs/en/manage-claude/data-residency)). The request does not show this; only `usage.inference_geo` of the answer says it. So it is always set aside at 1.1 times and changed to the usual price only when the answer says `global`.

**Both start off.** pi 1.10.0 puts `fallbacks` into Fable requests on its own, but now they do not go out unless the user chooses. When it ends with a refusal, the screen says where to choose. A fallback answers only when the model's safety check refuses, not when it is busy or errors. The API set it that way ([docs](https://platform.claude.com/docs/en/build-with-claude/refusals-and-fallback/server-side-fallback)).

**What was not sent is always said.** Code inside can call the names of nonexistent models as often as it likes, and that costs nothing. So notices are counted separately by kind. Up to eight per kind are reported, and beyond that it says once that there are more. The message that something was not sent because of the limit is not pushed out by other kinds. That state is not cleared because a small request went out; it is cleared when the user writes text or changes something in the cost panel. A request that went to a model that was not chosen is also reported. The chosen models are the model the session started with and the models the user picked; models that pi says by itself are not counted. Something not sent because running requests had set aside the rest is also reported once. pi retries a few times and stops, so without saying it there is no knowing why there is no answer.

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
- A model of unknown price is not sent when there is a limit: `cp26_model_without_a_price_runs_under_a_limit`
- When it ends with a refusal, where to choose is said: `cp26_refusal_does_not_say_where_to_choose_another_model`
- A forked session inherits the limit, and says so if it cannot be read: `cp26_branched_session_runs_without_the_limit_of_the_user`
- A cut-off answer is estimated, within bounds: `cp26_answer_that_the_user_stopped_costs_nothing_or_all`, `cp26_answers_that_code_inside_cuts_off_run_on_unnoticed`
- If the record is damaged or cannot be written, nothing is sent: `cp26_damaged_record_is_taken_for_a_session_without_a_limit`, `cp26_session_with_a_damaged_record_goes_on_by_itself`, `cp26_cost_that_cannot_be_written_down_is_forgotten`
- No test: that prices and the API's behavior match the documentation. The tests look only at the table in the code and do not read the documentation.
- No test: how much the API charges after a cut-off. As written, it is unknown.
