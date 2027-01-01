# Text from inside goes to the next session only when the user saves it

Words that the agent wants to leave for the next session are only **proposed**, with the tool `remember`. Only when the user has seen the whole text on screen and presses does the session process save it in a memory file, one per workspace. The file is next to the policy file, that is, where the sandbox can neither read nor write. Saved text goes into the system prompt from the next session started in that workspace. A proposal is saved only after its whole text, every line, has been on the screen. Until then the button and key say it must be read to the end. One item is at most 1 KiB and 20 lines, with no leading or trailing whitespace. In the system prompt each item is written as a one-line JSON string, with `<` and `>` written as `\u003c` and `\u003e`, so that saved text cannot close pi's section tags. The screen shows only up to 20, so the user can clear proposals away from that session's screen. Each item records which session it came from, and they can be deleted one by one or all those from one session.

A single piece of text that the model read can steer the model of one session. If that text can stay for the next session by itself, one injection becomes permanent. There is a report that planted memory attacks later sessions well ([Bad Memory](https://arxiv.org/abs/2607.14611), only the abstract was checked). The only place it can be stopped is the moment of saving.

**Memory is not permission.** The proxy and the policy do not read memory. Even if "push is always allowed" is saved, the question is still asked.

## Considered Options

- **The model saves directly**: the default of other tools. Convenient, but dropped for the reason above.
- **Saving to a file in the workspace**: any code inside can write it, and it gets mixed into the repository and reaches colleagues too.
- **Asking with an approval screen**: nothing goes out and nothing is waiting. Asking about something not urgent as if it were an approval leads to real approvals not being read.
- **Memory across all workspaces**: the poison of one repository spreads to others. For global instructions, a file that the user writes directly is enough.

## Consequences

- The user can read a plausible proposal and still save it. The guard against that is showing the source and deleting per session.
- The agent can still edit the workspace's `AGENTS.md`. This decision does not close that path; the guidance panel reports that it changed.
- Saved text goes to the LLM provider every time. The saving screen says so.

## Tests

- The agent only proposes, and the user must save for it to reach the next session: `cp17_proposal_reaches_the_next_session_without_the_user`
- It is saved only after the whole text has been on the screen: `cp17_proposal_is_kept_before_all_of_it_was_on_the_screen`, `cp17_tui_proposal_is_kept_before_all_of_it_was_on_the_screen`, `cp17_gui_proposal_is_kept_before_all_of_it_was_on_the_screen`
- The saved text is the shown text, and size and line count are limited: `cp17_kept_text_is_not_what_was_shown`, `cp17_kept_note_is_taller_than_a_screen`, `cp17_kept_notes_grow_without_end`
- Saved text cannot close pi's sections: `cp17_note_reads_as_other_words_of_the_prompt`
- A proposal put away does not block later ones, and deleted text does not come back: `cp17_proposals_put_away_block_the_later_ones`, `cp17_forgotten_text_comes_back`
- The sandbox cannot reach the file, and each workspace has its own: `cp17_memory_file_is_reached_from_inside`, `cp17_memory_of_another_workspace_is_loaded`
- No test: that memory is not permission. There is no test showing that the proxy and policy do not read memory.
