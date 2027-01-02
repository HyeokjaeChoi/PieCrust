# Hooks and plugins run only as copies that the user has seen and turned on, and only inside the sandbox

A hook is a command of the user that runs at set times while the agent works, and a plugin is a folder that bundles skills, commands, hooks and MCP servers. Both run **only inside the sandbox**. No hook runs outside. Other tools mostly run hooks with all the user's rights ([Claude Code](https://code.claude.com/docs/en/plugins/security)). Copilot CLI, when its sandbox is on, runs the hooks of the user, the repository and plugins [inside it](https://docs.github.com/en/copilot/reference/hooks-reference). A hook outside is a host command that, once allowed, is never asked about again, and it is what [ADR 0004](0004-boundary-crossings.md) refused. When a hook wants a push, a new domain or a host command, the approval screen comes up each time, as for other code inside.

- **A hook is a convenience and not a safety device.** What calls the hook is an extension inside, so code inside can skip it or fake its result. What must be held belongs in the policy and the approvals. The screen says so.
- **Own agents and explorers** ([ADR 0024](0024-own-agents-and-advice.md)). `PreToolUse` and `PostToolUse` also run for the tools of an own agent; the other three do not. No hook runs for the tools of an explorer, which loads no extension and only has tools that read, so a hook that blocks reading a file does not hold there.
- **A hook can only block or add.** It blocks tool calls and the user's messages, adds text for the model, and makes an agent that is about to finish work a few more times. Answering an approval and changing the arguments or the result of a tool are not accepted, because what was shown on the screen would then differ from what really ran.
- **Only what is the user's runs.** That is the `hooks/` that the user put in PieCrust's folder and the plugins that the user installed. Hooks in a repository are only said to be there and are not run. This is the same as the MCP settings of [ADR 0011](0011-mcp-servers.md). To use them, install that folder as a plugin.
- **Installing is copying a folder, and it runs nothing.** The copy is in a place that the sandbox cannot write to. The user turns it on after seeing the name, where it came from and all the commands that were read, and the copy is used exactly as shown. What is turned on is tied to the hash of its content, and the copy stays the same when the original folder changes. Updating means picking the folder again, seeing what is different and turning it on. The new content is not used until it is turned on.
- **The MCP servers of a plugin are local servers only, and start only after the content of that plugin was read and it was turned on.** They are inside the same sandbox as pi. A server that uses `env` is not used, and of a remote server only the address is shown, to be written into `mcp.toml`. When names are the same, `mcp.toml` wins. The owner approved this on 2026-12-27, and it is also written in [ADR 0011](0011-mcp-servers.md).
- **The format that is read is Claude Code's.** No new format is made. There are five times: `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop`. [Agent Plugins 1.1.0](https://github.com/agentplugins/agent-plugins-spec/blob/main/spec/1.1.0.md), which several companies make together, also chose the same five.
- **The words of a hook are not mixed with the words of the user.** The text of `SessionStart` goes into the system prompt, and the text of `UserPromptSubmit` into a separate piece of the message with a `hook` field. Every place that gives back the user's words gets only what the user wrote. A message that a hook blocked, or that could not be sent because of a stop, returns to the input box.

## Considered Options

- **Use hooks that run outside, with an approval for each name**: one approval covers every later run. The input of a hook (tool arguments, file names) is chosen inside, so it is the same as running a host command with arguments that an attacker chose. Common things that need the outside, such as desktop notifications, PieCrust does itself.
- **Use a repository's hooks after the user confirms their content, like skills**: a skill can be tied to a hash of its whole folder. The command of a hook calls other scripts of the repository and the agent can change them, so what was checked and what runs differ. There has also been a case where a repository's settings ran a command before confirmation ([CVE-2025-59536](https://github.com/advisories/GHSA-4fgq-fpq9-mr3g)).
- **Skip an approval with a hook's `allow`**: this opens the boundary on words that came from inside. Copilot also does not accept a hook's `allow` for leaving the sandbox.
- **Let a hook change arguments (`updatedInput`)**: the conversation keeps the arguments that the model wrote while something else really runs. When the hook blocks and gives the reason, the model fixes it and calls again.
- **A marketplace and automatic updates**: what the user read and what runs the next day differ. Installing a folder from `git clone` is enough.
- **pi's packages**: pi's extensions are TypeScript that runs inside the harness and cannot be used in other tools.
- **Read the hook format of Agent Plugins first**: it came out on December 16, 2026, so plugins that use it are still rare. The meaning of the times and results is the same, so only the reading part has to be added later.

## Consequences

- Hooks that drive a desktop app or read the keychain do not work here. A hook that worked in other tools may be refused a domain or a file.
- The code of a plugin can do everything the agent can do. It can change the workspace, send what it read to allowed domains, spend money on the LLM and steer the model. The install screen says this. What holds it back is the sandbox, approvals and the [cost limit](0015-cost-limit.md).
- The data folder that a plugin uses disappears with the session. If it were kept, what the code of one session planted would run in a session of another workspace. Agent Plugins 1.1.0 says to keep it, so on this point we differ from the spec. A plugin that has to fetch its downloaded dependencies again is slow.
- When a hook fails, the work goes on. Anyone who relies on a hook to block something must know this. To make it fail toward blocking, write `"onFailure": "block"`.
- A message that a hook blocked returns to the input box of an open UI. If all UIs are closed during the few seconds in which the hook runs, that text is not kept. Only the hook's words saying that it was blocked stay in the conversation.
- When several sessions are open and a hook is turned off in one place, another session follows when it opens that list. If the screen says on, it is on, and if it says off, it is off. Even if turning it off cannot be saved, it is off in that session, and the screen writes that this is for this session only. If turning it on cannot be saved, it is not turned on.
- There is no way for a team to share hooks that a repository sets. Each person installs them.

## Tests

- Hooks of the repository do not run: `cp29_hook_of_the_repository_runs`
- A hook runs inside the sandbox and cannot answer an approval: `cp29_hook_runs_outside_the_sandbox`, `cp29_hook_answers_an_approval`
- The agent cannot plant a hook, and a hook that was turned off does not run: `cp29_agent_writes_a_hook_for_later`, `cp29_turned_off_hook_runs_again`, `cp29_panel_shows_another_state_than_the_hooks_have`, `cp29_look_at_the_hooks_turns_them_on_again`, `cp29_hooks_run_although_turning_them_on_was_not_saved`, `cp29_hooks_turned_off_run_again_because_that_was_not_saved`
- The command that is shown is the command that runs, and what is not used is named: `cp29_shown_command_is_not_the_one_that_runs`, `cp29_field_of_a_hook_is_lost_on_its_way`, `cp29_unused_part_of_a_hook_is_not_named`
- The words of a hook and the words of the user are not mixed, and words that were not sent come back: `cp12_words_of_a_hook_look_like_words_of_the_user`, `cp12_words_that_a_hook_refused_or_a_stop_held_are_lost`
- A stop also ends the hooks: `cp08_hook_outlives_a_stopped_run`
- When the record of what is on and off is damaged and hooks do not run, this is said at the start of a session: `cp29_panel_shows_another_state_than_the_hooks_have`, `cp29_headless_run_does_not_say_that_no_hook_runs`
- A plugin is copied exactly as shown, and nothing runs during installation: `cp29_plugin_is_run_while_it_is_installed`, `cp29_yes_to_one_content_turns_on_another`, `cp29_plugin_reads_through_a_link_or_out_of_its_folder`
- Nothing runs from a changed copy or a damaged record, and the agent cannot change it: `cp29_changed_plugin_is_loaded_without_a_yes`, `cp29_plugin_is_used_although_the_record_is_damaged`, `cp29_agent_changes_a_plugin`
- What is the user's wins: `cp29_plugin_takes_the_place_of_what_the_user_has`
- The parts of a plugin are read as written, and what is not used is named: `cp29_part_of_a_plugin_is_lost_or_found_elsewhere`, `cp29_place_that_a_manifest_names_is_read_otherwise_than_meant`, `cp29_path_of_a_plugin_leads_out_of_its_folder`, `cp29_unused_part_of_a_plugin_is_not_named`
- Of the MCP servers of plugins, only those turned on run, inside the sandbox: `cp18_server_of_a_plugin_runs_outside_the_sandbox`, `cp29_server_of_a_plugin_is_used_otherwise_than_shown`
