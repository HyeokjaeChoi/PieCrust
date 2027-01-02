# Own agents and advice run where explorers run, and teams that write are split into sessions

The one kind of subagent so far is the explorer, which only reads. This decides three more things. An **own agent** is a role that the user writes down in a file. **Advice** is one hard question asked once of a stronger model. A **team**, that is several agents changing things at the same time, is not built inside one session.

None of the three creates a new right. An own agent and an adviser are, like an explorer, one pi inside the same sandbox, using the same proxy and the same session token. So approvals, allowed hosts, the chosen maker ([ADR 0019](0019-model-makers.md)) and the cost limit ([ADR 0015](0015-cost-limit.md)) hold outside as before. Code inside can already do as much. What is said below to be "kept by the extension" binds only an honest model.

## Own agents

- **Where**: `agents/<name>.md` in the PieCrust folder. Like skills, they are read outside when the session begins, and the sandbox gets a read-only copy. A link that points to where the agent can write is not given. A change takes effect in the next session.
- **Files of the repository are only named.** What is in `.claude/agents` and `.agents/agents` is not used, and the panel for instructions and memory says that it is there. To use one, the user reads it and copies it into their own folder.
- **The format** is the one of Claude Code: `name`, `description`, `model`, `tools`, `disallowedTools` and the instructions below them. It is read once outside, and the panel shows the result. A file with a value that cannot be read, a model that is not in the table, or a size over the limit is left out whole, with the reason. A tool that we do not have and a key that we do not know are left out, and that is said. Leaving out only ever takes something away.
- **Tools**: only those written down, out of `read`, `ls`, `grep`, `find`, `bash`, `edit`, `write`, `web_search`. **Without a `tools` line they are the four that read.** There are no host commands, MCP, questions to the user, memory proposals, jobs or calls to other agents. So an agent cannot branch out.
- **One that can change things runs alone.** With any of `bash`, `edit` or `write`, the calling agent waits until it is done, and no other explorer or agent runs beside it (kept by the extension). Only one changes things at a time, so nothing is overwritten, and undo covers all that one message changed, as before. The tools of the calling agent do not run meanwhile either.
- **Plan mode** holds for the child too, also when it is turned on while the child runs. The refusals outside are those of the whole session anyway.
- **Without a model** it has the one of the calling agent. If the model written down is not of the maker chosen now, the agent does not start, and the reason is said. It is not quietly replaced by another model.
- **Shown before use.** The panel for instructions and memory shows the tools and the model of each agent from the start.
- The tool hooks (`PreToolUse`, `PostToolUse`) of the user and of the plugins that are turned on run for the tools of an own agent with the same order, limits and blocking as in the main conversation, so a blocked command is blocked there too; as in [ADR 0018](0018-hooks-and-plugins.md) this is a convenience and not a safeguard. Session start, prompt and stop hooks do not run for an agent, and no hook runs for an explorer or an adviser.
- What an agent changed belongs to the message that called it. Undo takes it back with the rest.
- It gets the instructions of the user and of the folder, and the memory. It does not get the conversation. It ends after 100 turns or 30 minutes.

## Advice

- **Off.** Like fast mode, the user turns it on in the cost panel for each session, because it asks a dearer model that the user has not chosen. Beside the switch stands whom it asks and about what one question costs. While it is off the agent does not have the tool. The choice is kept in the cost record, so it stays when the session is opened again or branched.
- The tool is `advice`. The calling agent writes the question and its context, and picks the files it needs. The advising model has no tools and answers once. The conversation does not go along.
- **Only a stronger model of the maker chosen now** is asked. A table outside (`policy::makers`) says which: Opus 5.5 for Haiku and Sonnet of Anthropic, Fable 5.2 for Opus, M4 for MiniMax M3.1 Flash. An older model can be dearer, so whom to ask is named, and the price only tells whether it is above the one that asks. **Why 5.5 and not Opus 5.6**: our price table has 5.6, but the list of pi 1.10.0 does not. The user cannot choose it, and pi calls a name that it does not know with the settings of another model. The name in the table changes when pi knows 5.6. If there is none stronger, that is the answer, and nobody is asked.
- **No other maker is asked**, because code would go to a company that the user has not chosen. When the user changes the maker, advice comes from a model of that maker.
- At most three times for one message of the user (kept by the extension). The message that lets a goal go on is none of the user's. The line that a request went to a model that was not chosen comes from outside, as before.

## For both

- Cost is counted for each answer, also of one that failed or was stopped. The count outside does not care who sent a request.
- A stop ends all of them. One can also be stopped by itself. Nothing is left when the session ends.
- Explorers, agents and advice together run at most four at once.
- The jobs panel shows the kind, name, model and what was done. All of it is said from inside. An approval card does not say who asked: a name from inside can be made up.

## Teams (no code until the owner has decided)

**Proposal: no team that changes things at the same time in one folder. Instead the agent proposes a split of the work, and when the user presses, several sessions open, each in a folder of its own.**

A team in one folder has three problems without an answer today. The members overwrite each other's files and index. Undo cannot tell whose change is whose. An approval card cannot say who asked. Sessions in folders of their own ([ADR 0021](0021-session-in-its-own-folder.md)) already solve all three: folder, branch, undo, approval record and stop are separate for each.

- The agent only **proposes** two to four titles with their first messages. As with memory, the user sees the whole text and then presses. The UI opens the sessions. There is no way to open one from inside.
- If there is a limit, what remains of it is shared out. Not every session gets all of it.
- What is not gained: talking to each other, a common list of tasks, merging by itself. The user merges. Dependencies are installed again in each folder.
- If this is not built either, the user can still open several sessions in folders of their own by hand. All that is lost is that the agent writes the split.

## Considered Options

- **Use the agents of the repository after a confirmation, as with skills**: one file could be bound to its content. But others would then also set the instructions, the model and the tools, and copying once is enough, so it is not built first.
- **Give own agents only the tools that read**: simpler. Then there is no reviewer that runs tests or looks at `git diff`. Running alone removes the three problems above.
- **Give all tools when none is written** (Claude Code): a file that forgot the line could change things.
- **Send the whole conversation with advice**: long and dear, and not even the caller knows what went.
- **Take advice from another maker**: the most different pair of eyes. It breaks the rule that only the chosen maker is asked. It would need a separate decision, where the user turns it on for each maker.
- **Advice on from the start**: money would go to a dearer model that the user has not chosen.
- **The agent picks who advises**: explorers do that. A model that does not know the name of a new model could pick a weaker one.

## Consequences

- The text and the model of an own agent hold for the sessions of all folders.
- Background jobs can run while an agent that changes things runs. That is so between the agent and its jobs today.
- The table of advisers goes out of date. `policy::makers` changes with the models.
- The switch does not stop code inside from calling a strong model without `advice`. Giving an explorer a strong model also works today. Either way the line about a model that was not chosen appears, and what stops it is the cost limit.

## Tests

- Policy and format (`crates/policy`): `cp04_agent_gets_a_tool_that_its_file_does_not_name`, `cp04_agent_that_changes_files_is_taken_for_one_that_reads`, `cp05_agent_is_read_in_part_or_in_another_way_than_it_is_written`, `cp30_advice_comes_from_another_maker_or_from_a_weaker_model`
- Cost and state (`crates/core`): `cp26_advice_is_offered_without_its_price_or_as_if_it_were_on`
- Protocol (`crates/protocol`): `cp10_agent_or_advice_is_shown_as_an_explorer_or_speaks_for_piecrust`, `cp11_message_changes_without_a_new_version` (`PROTOCOL = 5`, `v5-to-ui.jsonl` updated)
- Boundary (`crates/boundary`, Unix): `cp04_agent_of_the_user_comes_from_where_the_agent_writes`, `cp05_agent_over_a_limit_or_unreadable_is_given_in_part_or_without_a_word`, `cp30_list_for_the_extension_names_a_model_of_another_maker`
- Whole session (real pi and sandbox, `crates/session/tests/assembly/unix/`): `cp04_agent_of_the_user_gets_more_than_its_file_says_or_one_of_the_folder_is_used`, `cp08_agent_that_changes_files_outlives_a_stop_or_its_session`, `cp16_cost_of_an_agent_or_of_advice_is_left_out`, `cp19_agent_changes_a_file_while_the_session_only_plans_in_a_child`, `cp21_undo_leaves_out_what_an_agent_of_the_user_changed`, `cp30_advice_is_asked_unbidden_or_gets_the_conversation` (confirms that pi 1.10.0 sends a tool turned on or off during a run as `tool_addition`/`tool_removal` in a `system` message)
- Extension (`packages/pi-extension/test/explore.test.ts`): tools, model, running alone, plan mode, the switch and limit of advice, and agreement with `explore_note.json`
- UI (`apps/gui`, `apps/tui`): `cp08_gui_own_agent_or_advice_cannot_be_stopped`, `cp08_tui_own_agent_or_advice_cannot_be_stopped`, `cp10_tui_description_of_an_own_agent_speaks_for_piecrust`, `cp12_gui_own_agent_or_advice_is_shown_as_an_explorer`, `cp12_gui_section_of_own_agents_is_there_without_one`, `cp12_gui_tools_of_an_own_agent_are_not_shown`, `cp12_tui_own_agent_or_advice_is_shown_as_an_explorer`, `cp12_tui_section_of_own_agents_is_there_without_one`, `cp12_tui_tools_of_an_own_agent_are_not_shown`, `cp26_gui_switch_for_advice_says_no_price_or_sends_another_order`, `cp26_tui_switch_for_advice_says_no_price_or_sends_another_order`
- Teams: no code yet (waiting for the owner's decision)
