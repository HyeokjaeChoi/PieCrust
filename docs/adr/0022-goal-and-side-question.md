# The goal goes on from outside the sandbox, and a side question does not touch the conversation

Two things are added. A **goal** (`/목표`, `/goal`) is something that the user sets and that the agent goes on toward, run after run, by itself. A **side question** (`/곁질문`, `/btw`) is a question that is answered from the conversation and does not stay in it. Both start only with an Enter or a button that the user presses in a UI. Pasted text, dictated text and words written after the command only fill the input. Files of the folder, skills, plugins, hooks and what the model says cannot start either. The sandbox does not reach the socket of the UIs, and no event from inside makes a goal or a side question.

## Goal

**The session process sends the next run.** Each time the agent rests, the state outside decides whether to go on or to end, and if it goes on, it sends pi one message that states the goal again. If it went on inside pi (the extension or a `Stop` hook), counting and stopping would depend on the code inside.

- **"Reached" is the agent's word.** With the tool `goal_report` the agent says that it has reached the goal, or that it cannot go on without the user. The goal then ends. PieCrust does not check it, and the screen says so: "에이전트가 이루었다고 말했습니다. 확인한 것은 아닙니다" ("The agent said that it has reached it. Nobody has checked it"). If code inside forges this word, the goal only ends early; it cannot make it run longer. If the user sends a message after it, the word no longer counts.
- **It always has an end.** The user sets the number of runs: 1 to 100, 20 at first. It is separate from the cost limit and holds also without one. The outside counts. The length of one run is not limited: that is what the cost limit and the stop are for.
- **A stop ends the run and the goal together.** This is also so when it is pressed between two runs. The user can also end the goal only and let the run go on.
- **Nothing is widened.** A push, a new domain, a host command and a remote MCP call are asked for each time, as before, and the goal waits for the answer. The number of MCP calls that go out without asking is set per message of the user, so setting a goal counts as one message, and the runs that go on do not fill it again.
- **The user's `UserPromptSubmit` hooks are asked about the first run only**, which carries what the user has just set. The messages of the later runs are PieCrust's own, and the count of times that a `Stop` hook may let the model go on does not start anew with them.

| What happens | The goal |
|---|---|
| The agent asks the user | That run waits. It goes on when the user answers or passes |
| The user sends a message meanwhile | A waiting message always goes before the next run. Then the goal goes on. The message is not counted as a run |
| The conversation is compacted | Goes on. Each message states the goal again, so it does not depend on the summary |
| Model error, refusal by a hook, a message that could not be sent | Ends and shows why. pi has already tried again by itself |
| The cost limit is reached | Ends. Raising the limit does not make it go on by itself |
| A request that went out beside it, such as a side question, holds what is left of the limit | The request of the run waits in the proxy and the screen says so (ADR 0015). Once the price of the other one is known, it goes out. It is the same run |
| Plan mode | Cannot be set in plan mode, and ends when plan mode is turned on |
| No UI is attached | A run that goes on is finished and no new run starts. When the session ends, the goal ends too |
| The session is opened again | Shown as ended. It does not go on by itself |
| Undo and fork | The new session does not get the goal. The old one keeps it. The places to choose are messages of the user, so a single later run cannot be undone by itself |

**It is always visible.** The line beside the input of both UIs shows the goal, the number of the run, and why it ended. An ended goal stays until the user removes it or sets a new one. The messages that let it go on are not drawn as words of the user; one line of PieCrust stands for each. An ended goal can be continued with one press, and then the runs are counted from the start again.

**Words that look like a message of PieCrust are still the user's.** The extension knows a later run by its first words alone and asks no hook about it. So a prompt that begins with `[PieCrust ` goes to pi with a line break before it, whoever wrote, pasted or proposed it. It is shown whole, and the hooks are asked.

## Side question

- **Path**: the extension appends the question to the conversation that pi has and sends one request to the same model through the same proxy. So the rules for keys, makers and the cost limit are unchanged. The beginning of the request is the same as pi's, so the cache is used.
- **No tool is run.** The definitions of the tools go along so that the cache fits, but nothing runs what the model calls. If it only calls and says nothing, it is shown that way.
- **It does not touch the conversation.** Question and answer are not in pi's record, not in the conversation on screen, not in the saved conversation (`view.json`), and not in the next request. They are only in the memory of the session process and are gone with the session. Outside, they go over a channel of their own, not the state of the conversation.
- **It does not disturb a run.** It can be asked while the agent rests or works. While it works, the answer comes from the conversation so far. Stopping the work leaves the side question running; it is stopped separately. While a compaction that was asked for runs, pi takes no question.
- **Several**: three at once, the last eight are shown. They do not know of each other.
- The answer is text from inside. It is marked so and cleaned before it is drawn. At most 16 KiB.

## Considered Options

- **Another model judges whether it is reached**: it also judges by text from inside, so it can be fooled, and each run costs more. Looking like a check is worse. The user can write a test command into the goal and the agent runs it.
- **Go on when the session is opened again**: a session that died and came back while the user was away would spend money without asking. One press is enough.
- **Go on without a UI**: nobody can answer, and it breaks "no UI, no new run".
- **A side question as a forked session**: one more sandbox and pi would start and stay in the list.
- **Give the side question tools that read**: useful, but then two things work in the same folder as the run. What has to be searched for is for the explorer or the next message.
- **Answer with a cheaper model**: another model cannot use the cache, so it can cost more in a long conversation, and it could go to a maker that the user did not choose.

## Consequences

- One run can be endlessly long. The screen that sets a goal says to set a cost limit too before leaving.
- Near the limit, the price that a side question holds can keep the request of a run from going out, and the other way round. It waits in the proxy until the price is known (ADR 0015), and the user can stop either of them meanwhile. The state outside still knows a run that came to nothing because of that and would do it once more (`crowded` and `again` in `Goal`). The proxy gives no cause for it any more. Both stay in the messages until `PROTOCOL` changes.
- Code inside can pretend to rest and so use up the runs fast. It cannot exceed the number.
- Code inside can forge the answer of a side question or write it down somewhere. Keeping it out of the conversation is the job of the extension. Keeping it from staying outside is the job of the session process.

## Tests

- State transitions, unit and property (`crates/core/tests/goal.rs`, 18): `cp31_goal_goes_on_past_the_runs_of_the_user`, `cp31_message_of_a_run_lacks_the_goal`, `cp31_written_prompt_passes_for_a_run_of_a_goal`, `cp31_stop_leaves_the_goal_going`, `cp31_word_of_the_agent_passes_for_a_fact_or_makes_the_goal_longer`, `cp31_claim_from_before_the_users_message_ends_the_goal`, `cp31_run_goes_before_a_waiting_message_of_the_user`, `cp31_side_question_holds_the_money_and_ends_the_goal`, `cp31_run_that_failed_after_its_wait_waits_or_goes_again`, `cp31_reopened_or_branched_session_goes_on_by_itself`, `cp31_run_begins_without_leave`.
- Session and client units (`crates/session/src/asides.rs`, `crates/client/src/beside.rs`): `cp32_code_inside_begins_or_changes_a_side_question`, `cp32_side_question_is_asked_twice_or_without_end`, `cp32_stopped_side_question_goes_on`, `cp32_question_that_pi_did_not_take_waits_for_ever`, `cp32_side_question_is_lost_without_a_word`, `cp32_answer_is_never_shown_or_asked_for_without_end`, `cp32_why_a_question_was_refused_is_lost_or_stays`.
- Assembly tests (`crates/session/tests/assembly/unix/cp31.rs` and `cp32.rs`, macOS and Linux): `cp31_goal_runs_past_its_number_or_shows_our_words_as_the_users`, `cp31_word_of_the_agent_does_not_end_the_goal_or_passes_for_a_fact`, `cp31_goal_goes_on_after_a_stop`, `cp31_goal_goes_on_without_a_ui_or_in_the_next_process`, `cp31_files_of_a_later_run_stay_or_count_as_the_users`, `cp31_end_while_the_next_run_waits_for_the_files_never_comes`, `cp31_side_question_near_the_limit_ends_the_goal`, `cp31_stop_between_two_runs_is_lost`, `cp31_written_prompt_goes_past_the_hooks_as_a_run_of_a_goal` (`hooks.rs`), `cp32_side_question_enters_the_conversation_or_disturbs_the_run`, `cp32_tool_call_of_a_side_question_is_carried_out`, `cp32_side_question_passes_the_limit_of_the_costs`, `cp32_stop_of_a_run_or_of_a_side_question_hits_the_other`.
- Both UIs (`apps/tui/src/tests/{goal,aside}.rs` 16, `apps/gui/src/tests/{goal,aside}.rs` 21, `voice.rs` 1): `cp31_goal_begins_without_the_enter_of_the_user_on_the_number`, `cp32_question_is_asked_without_the_enter_of_the_user`, `cp31_gui_goal_begins_without_a_press_of_the_user`, `cp32_gui_side_question_is_asked_without_a_press_of_the_user`, `cp32_gui_words_that_were_heard_ask_a_side_question_or_begin_a_goal`.
- Extension (`packages/pi-extension/test/goal-and-aside.test.ts`, 4, and `hooks.test.ts`): what `goal_report` and `/piecrust-aside` do, and that no hook of the user is asked about a later run.
- The list of required tests is in the rows CP-31 and CP-32 of [critical paths](../critical-paths.md).
- `PROTOCOL` stays 5 until the first release (the message fixtures are generated anew in `messages/v5-*.jsonl`).
- A side question that the user stopped is told apart by the proxy through a mark in its body (`[PieCrust side question]`), and `by_user` is granted to only one cut request per stop (no free cut without a real stop).
