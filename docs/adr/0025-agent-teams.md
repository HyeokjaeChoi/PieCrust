# A team is two to four sessions, each in its own folder, that the user starts from a proposal

> Design only, no code yet. The owner decided on 2026-12-27 that teams are included: the agent proposes 2 to 4 parts, the user approves, each part runs as a session in its own folder. The rest is proposed here. It takes the place of the section on teams in ADR 0024 (own agents).

When a task falls into parts that do not need each other, the agent can propose to split it. The user reads every part and presses once. Each **part** is then an ordinary session in its own folder ([ADR 0021](0021-session-in-its-own-folder.md)) with the text of the part as its first message. The session that proposed is the **lead**. It only has a list of its parts; it does not steer them.

Several agents that change one folder at once overwrite each other, undo cannot tell whose change is whose, and an approval card cannot say who asked. Separate sessions have none of these problems, so a team adds no new kind of process, sandbox or right.

## What is there already

| Needed | Reused |
|---|---|
| Folder, branch, undo, deletion, a start that was killed | own folder (ADR 0021), unchanged |
| A new kept session made by a running one, which opening continues | fork ([ADR 0013](0013-undo-opens-a-new-session.md)): `session/src/serve/branch.rs` |
| A proposal from inside that does nothing | the tool `remember` ([ADR 0010](0010-memory-only-by-the-user.md)), as also for pull requests (ADR 0023) |
| "All of it was on the screen, and nothing moved for a second" | `Steady` in `client/src/memory.rs` |
| Limit, count and record of each session | cost record ([ADR 0015](0015-cost-limit.md)) |
| Who runs, who waits for an approval | list of sessions (`SessionEntry`) |

New are one tool, two questions to the session process (look, start), one number in the cost record, one field in what is kept of a session, and one page in each UI.

## From the proposal to the start

1. **The agent proposes.** The tool `propose_parts` takes 2 to 4 parts, each with a title (80 characters) and a text (8 KiB). It starts nothing and says so to the model. Its description asks for parts that do not touch the same files, a text that stands alone because a part does not know the conversation, and a commit at the end.
2. **The UI reads the call from the conversation**, as with `remember`. A quiet line says that there is a proposal; no window opens by itself. Only the newest proposal counts. One that breaks a limit is not shown as a proposal at all.
3. **The UI asks the session process** what a start would mean now: commit, number of uncommitted files, model, share of the limit. All of this comes from outside the sandbox.
4. **The user presses `세션 N개 시작`** ("start N sessions"). The request carries the titles and texts as shown and the answer of step 3. The session process checks everything again. If the commit, the model, what goes along with it or the share is another one by now, it makes nothing and the page shows the new state.
5. **The session process of the lead makes the parts as kept sessions**, none of them running, all from the same commit. Then the UI opens them one after another and leaves each. A UI starts session processes today, and that stays so ([ADR 0003](0003-session-process.md)).
6. **The process of a part sends the text itself**, as the first message. It takes the text out of what is kept, on disk, before it sends it, so it goes out at most once. Until then a part without a UI does not count as idle, or it would end before it began.

Nothing inside can take step 4. The proxy has no path for it.

If the UI dies after step 4, the parts that did not start stand in the list as `시작하지 않음` ("not started"), and opening one starts it. If the lead dies during step 5, pressing again makes only the parts that are missing. Each part keeps which lead and which proposal it comes from and its place in that proposal, so two UIs that press at once make one team.

If the process of a part is killed between taking the text out and sending it, the part has not begun its task. It is not sent again by itself. The text is still in the conversation of the lead.

## What the user reads

Both UIs show the same, in this order. The button counts only when all of it was on the screen.

- For each part: the title, and **the exact text** as plain characters, without Markdown. Control and direction characters are made visible first, and what is shown after that is what is sent, byte for byte.
- The folder: a new own folder under `~/.piecrust-work/`, made from this folder at this commit. The exact name and the branch appear when the part is there.
- The model and effort, which are those of the lead, and by name what goes along with them: fast mode, the model that answers after a refusal, advice.
- The money: `파트마다 $1.25, 이 세션에 $1.25` ("$1.25 for each part, $1.25 for this session"). Without a limit: that each part costs without a limit, with the way to the cost panel.
- Uncommitted files: how many there are, and that the parts do not have them. The user can commit first or start anyway. Nothing is committed or copied for them.
- That each part asks for its own approvals.

The user cannot edit a part here. They ask the agent for another proposal, or put this one away.

**Refused, with the reason:** the lead works right now; it is in plan mode; it has commits that did not come out yet; its cost record is damaged or cannot be written; there is no room on the disk for all parts; whatever ADR 0021 refuses; a text that begins with `/`, which pi could expand into something that the user did not see, or that holds the mark of attached files, behind which our lists hide the rest.

**No parts of parts.** A session in an own folder cannot start a team. This is checked outside, from what is kept of the session, and holds for a part, for a fork of it, and for any other session in an own folder. Such a session does not get the tool either, but only an honest model depends on that.

## The cost limit

**Nobody shares a limit across processes. It is divided once, at the start.** Of what is left of the limit, the lead and each part get the same share, rounded down to a cent. If that is nothing, no team starts.

- The cost record of the lead gets a number `given`. What is left is the limit minus spent, held and given. The same lock as for a request guards it, so a request that leaves at that moment cannot use the same money.
- For each part: first `given` grows **on disk**, then the part is made with its share as its own limit. A crash in between counts one share too much, never too little.
- If making a part fails, those of this press are taken away and their shares go back. No part had started.
- From then on each process guards its own record as today. If one dies, its record stays, with what it held counted as spent. The others notice nothing and do not need it.
- What a part does not use does not come back by itself, also not when it is deleted. The user can raise the limit of any session in its cost panel; that is a new decision and adds to the total.
- A part takes over the times of answers that were cut off, as a fork does.

So the lead and its parts together cannot pass the limit that the user set, with the gaps that CP-26 names. The gap of three guessed answers in an hour exists once for each session.

## While they run, and the results

The page then shows one line for each part: title, branch, and one of `시작하지 않음` ("not started"), `실행 중` ("running"), `승인 대기 N` ("N approvals wait"), `끝남` ("ended"). The list is read every ten seconds while a UI shows the lead and a part runs. A new waiting approval raises the notification that exists today. `끝남` never says that the work succeeded. If a part could not start, its line has the reason.

- **Results are branches.** PieCrust merges nothing and says nothing to the agent of the lead. For each part the user can open the session, with its changes and its conversation, and copy `git merge piecrust/…`. They merge in whatever order they like, and conflicts are theirs, as in ADR 0021. What a part did not commit is only in its folder.
- **Stop.** Stopping the lead stops only the lead. To stop one part, open it and stop it. `모두 끝내기` ("end all") ends every running part of this lead as ending a session does. Conversation, folder and branch stay.
- **One part fails or runs into its limit.** The others go on. The user opens it and writes on.
- **The lead is closed, deleted or forked.** The parts go on and stand in the list of sessions. Opened again, the lead finds its parts there. A fork of the lead has no parts.
- **Nobody is there.** The rules of today hold for each part: a run without a UI is stopped after two hours, a request without an answer is refused after its time.
- **A part is deleted** as any session with an own folder: what would be lost is said first.

## What hostile text from inside can do at most

Code inside can make up a proposal, its titles and its texts. A title is cleaned and cut and is only a name. What this can reach:

- It can show the user a persuasive text. Only if they read and start it does the text steer up to four more sessions. Each has the sandbox, policy, closed files, maker and approvals that a new session of this folder has anyway. Approved hosts, a web search that was turned on and open approvals do not go along.
- It can cost up to the rest of the limit, which it could spend in the lead as well. **Without a limit it can cost several times as fast.**
- It cannot choose the folder, commit, model, share or a number above four, and cannot press, stop or merge.
- It can claim anything in its text about what the other parts do. The lines of the page come from outside; what a part says of its work is only in its own conversation.

## Left out

- Parts that talk to each other, a shared list of tasks, a part that waits for another.
- Merging, a merge button, or handing results to the lead.
- A model, folder, limit or plan mode for each part, and editing a part before the start.
- Taking unused money back.
- Teams from the program without a UI and from editors over ACP. There the proposal is an ordinary tool call.

## Considered Options

- **One limit that all processes draw from**: unused money would flow back. It needs a lock and a file shared across processes, or a lead that must live, and a process that dies holds money that nobody can release safely.
- **The lead runs the parts as children**: then they end with it, and one process holds several sandboxes and approval records. ADR 0003 decided against that.
- **The UI sends the first messages**: no text to keep. If the UI dies half way, a part sits there without its task and nobody knows.
- **Lower the limit of the lead instead of `given`**: the limit that the user set would change without them.
- **Commit or copy uncommitted changes for the parts**: it changes the user's repository unasked, or needs a second way for files.
- **An approval card**: nothing leaves the sandbox, and a question that is not urgent teaches people not to read the real ones (ADR 0010).

## Consequences

- Each part installs its dependencies again and takes the room of the files once more. Parts that serve on the same port of the policy get in each other's way.
- Each part reads the code anew, so a team can cost more than one session for the same work.
- A division that is bad may show only when merging.
- Equal shares can be wrong. A part that needs more stops and says so.

## To decide

The recommended answer is used above. None of them widens what the sandbox, the network or the credentials allow.

| # | Question | Recommended |
|---|---|---|
| 1 | How is the limit divided? | Equal shares, one for the lead |
| 2 | May a team start without a limit? | Yes, and the page says what that means |
| 3 | Does unused money go back? | No |
| 4 | May a session in an own folder start a team, if it is not a part? | No. Its commits are not in the original folder, and one rule outside stops parts of parts |
| 5 | Uncommitted changes? | Say how many, and let the user start |
| 6 | Does plan mode allow a start? | No. Proposing is allowed |
| 7 | Does stopping the lead stop the parts? | No. `모두 끝내기` does |
| 8 | CP-34 | Approve as below |

## Proposed critical path

| ID | Invariant | If it breaks | First test | Hardening | Required |
|---|---|---|---|---|---|
| CP-34 **(new, not yet approved by the owner)** | Parts exist only after the user pressed with the whole text of every part on the screen. Each part gets exactly the text that was shown, at most once, and the folder, commit, model and share that were shown. There are 2 to 4, and a session in an own folder starts none. Lead and parts together cannot pass the limit of the lead, also if any process is killed at any point; only the user raises it. No part changes the files, index or branch of the user, the lead or another part, and nothing merges by itself. The page never calls a part successful. **Gap:** the gaps of CP-26, and its three guessed answers in an hour count for each session | Agents that nobody started spend money. A text that nobody read steers four sessions. The limit holds five times | Unit tests of limits and shares. Real pi with the fake model: propose, start, end, kill after each step | Property on the order of requests, divisions and crashes; no missed mutant in the division | M7 |

## Order of work

| PR | Files | Tests (all new) | Faults to plant |
|---|---|---|---|
| **1. Division of the limit** | `policy/src/cost.rs`, `proxy/src/spending.rs`, `boundary/src/costs/record.rs`, `boundary/src/index.rs`, `core/src/cost.rs`, the cost panel of both UIs (the line for `given`) | `cp34_lead_and_parts_together_pass_the_limit`, `cp34_request_uses_money_that_was_given_away`, `cp34_killed_division_leaves_more_to_spend`, `cp34_damaged_record_is_divided`, `cp34_cost_panel_hides_what_was_given` | Leave `given` out of what is left. Make the part before the write. Divide by the number of parts alone. Round up. Divide a damaged record |
| **2. Making and starting** | `protocol/src/parts.rs`, `ask.rs`, `lib.rs`, messages; `session/src/serve/parts.rs`, `serve.rs`, `asks.rs`, `uis.rs`; `boundary/src/index.rs`, `start.rs`; `client/src/parts.rs`, `reach.rs`, `link.rs`; `pi-extension/src/features/parts/`, `features/plan/index.ts`; `GLOSSARY.md`, `docs/critical-paths.md` | `cp34_proposal_starts_something_without_the_user`, `cp34_part_gets_another_text_than_the_shown_one`, `cp34_five_parts_or_one_are_started`, `cp34_part_starts_parts`, `cp34_parts_begin_at_different_commits`, `cp34_two_presses_make_two_teams`, `cp34_killed_lead_makes_a_part_twice_or_never`, `cp34_task_is_sent_twice`, `cp34_part_ends_before_its_task_is_sent`, `cp34_part_runs_with_another_model_than_the_shown_one`, `cp34_part_has_an_approved_host_of_the_lead`, `cp34_part_changes_the_folder_or_branch_of_another`, `cp34_uncommitted_files_are_unsaid`, `cp34_team_starts_in_plan_mode`, `cp34_part_that_fails_takes_another_along`, `cp34_end_of_all_ends_another_session` | Skip the check of the own folder. Take the text out after sending. Let `/` through. Read HEAD for each part. Do not compare the shown state. Leave out the lock between two presses. Treat a part with its task as idle. End every session of the list |
| **3. TUI** | `pages/parts`, `app/menu.rs` (`/나누기`, `/parts`), pictures | `cp34_tui_parts_start_before_all_of_them_were_on_the_screen`, `cp34_tui_ended_part_looks_successful`, `cp34_tui_waiting_approval_of_a_part_is_not_seen`, `cp10_tui_text_of_a_part_speaks_for_piecrust` | Count only the last part as read. Say "succeeded" for `끝남`. Do not read the list again. Draw the text as Markdown |
| **4. GUI** | `pages/parts`, `app/panels.rs`, pictures in light, dark and narrow | `cp34_gui_parts_start_before_all_of_them_were_on_the_screen`, `cp34_gui_ended_part_looks_successful`, `cp34_gui_waiting_approval_of_a_part_is_not_seen`, `cp10_gui_text_of_a_part_speaks_for_piecrust` | The same |

No new dependency. PR 1 waits for the own agents (ADR 0024), which change the same cost record. PR 2 also goes after the plugins, which change `start.rs`, `ask.rs` and the recorded messages; it needs nothing of what they do.

## 검사

- 검사 없음: there is no code yet. The tests to write are in the table above.
- 검사 없음: whether a proposed division is a good one. That is the model's work and the user's judgement.
