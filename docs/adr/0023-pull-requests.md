# The user opens pull requests on the screen, and the session process sends GitHub eight fixed requests only

The user can open a pull request (PR) for a branch that this session has pushed, see the CI of its commit, and hand a failure to the agent. Both UIs do the same. PieCrust does not merge, turn on auto-merge, fix anything by itself or comment.

- **The session process makes the requests, outside the sandbox.** They begin only when the user presses something in the git panel. The listener of the proxy has no route for this, so code inside cannot even ask. Nothing is passed on: each request is made anew in the shape of the table below. The host is the constant `api.github.com`.
- **The agent can only propose.** The tool `propose_pull_request` takes a title and a body and does nothing. As with `remember` ([ADR 0010](0010-memory-only-by-the-user.md)), the UI reads the call from the conversation, and says in the panel that the agent has written a text. No window opens by itself.
- **What the user sends is the approval.** The user sees the repository, branch, base, title, body and draft switch, edits them, and presses the button on a confirmation screen. The body is shown character by character and not as Markdown. The button works only after all of the text has been on the screen. What is sent is byte for byte what was shown, and a text with a character that a screen would change is not sent.

## Why neither the approval queue nor the card of a push

- **It is not a part of the card of a push.** A push is asked for from inside and shows up at any time. A text that can be edited there would break the promise that an approval is bound to an `Action` that does not change (CP-01), and one press would do two things. We would also have to explain a push that worked with a PR that did not.
- **It is not a fifth `Action`.** An `Action` is a question about a wish from inside. Here the user wishes and the user writes. Letting code inside ask would only add to the fatigue of approving. It belongs with offering a server to the user's browser ([ADR 0012](0012-built-in-browser.md)) and with signing in at an MCP server ([ADR 0014](0014-mcp-sign-in.md)).

## The requests

`{r}` is a repository that the policy lists and to which this session has finished a push. `X-GitHub-Api-Version` is `2026-03-10`.

| When | Request | Right of the token |
|---|---|---|
| The form opens | `GET /repos/{r}` (default branch, whether it is public) | Metadata: read (always there) |
| The form opens, just before a PR is opened, and for CI | `GET /repos/{r}/git/ref/heads/{branch}` | Contents: read (a push has write already) |
| The same | `GET /repos/{r}/pulls?state=open&head={owner}:{branch}` | Pull requests: read |
| The user opens the PR | `POST /repos/{r}/pulls` | **Pull requests: write** |
| For CI | `GET /repos/{r}/actions/runs?head_sha={sha}&per_page=30` | **Actions: read** |
| For each failed workflow | `GET /repos/{r}/actions/runs/{id}/jobs?per_page=100` | Actions: read |
| For CI | `GET /repos/{r}/commits/{sha}/status?per_page=100` | **Commit statuses: read** |
| The user picks a failed job | `GET /repos/{r}/actions/jobs/{id}/steps/{n}/logs` | Actions: read |

The rights are those of [GitHub's table](https://docs.github.com/en/rest/authentication/permissions-required-for-fine-grained-personal-access-tokens) on 2026-12-27. They have not been tried with a real token.

## The credential

**It is the token that pushes. No second secret is stored.** The user adds the three rights in bold to the token that we recommend today (Contents: write). Workflows still stays out. The token is read once per session, as now ([ADR 0007](0007-credentials.md)). Besides the first fetch or push, that moment can now be the one when the user opens the PR screen. The login of `gh` is not read.

- Without these rights a push works as before. PR and CI are separate: without Actions alone, a PR can still be opened.
- If GitHub answers 403 and says that the token cannot reach something, the screen names the missing right, such as `Pull requests: Read and write`. It uses only names that we know among those in `X-Accepted-GitHub-Permissions`. For any other refusal it shows GitHub's own words, cleaned. It also gives the address of GitHub's page for a token with all rights (a constant), and the way to open this PR in the user's own browser, which needs no right at all.
- For 404 the screen says that the repository does not exist or that this token does not see it. GitHub does not tell these apart. Where only the branch can be missing, it says so.

**What a fine-grained token cannot do**, from [GitHub's list of limits](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens#fine-grained-personal-access-tokens-limitations):

- **It cannot call the Checks API.** So only GitHub Actions and commit statuses are visible, and not what another app reports only through the Checks API. The screen never says that everything has passed. It says how many GitHub Actions have passed and that checks of other apps are not shown there, and links to the PR.
- **It cannot contribute to a public repository that the user is no member of.** The same goes for one where the user is an outside collaborator.

## Base and head

- **Head** is the repository and branch of a finished push in the approval record of this session. No value from inside is used. A push of unknown result cannot be picked.
- **Base** is the default branch of the same repository, and the user can change it. It follows the same rules for names as a push and has to differ from the head.
- **A PR from a fork to its origin is not opened**, because of the limits above. The user opens one inside the fork, or opens GitHub's PR page in their own browser. The form always shows the name of the repository, so nobody takes one for the other.
- **A PR names a branch and not a commit.** The form shows the SHA that GitHub has now, and says so if this session has pushed another one. Just before sending, PieCrust looks again. If the branch is not where the form had it, nothing is sent and the new state is shown. The gap after that look cannot be closed. If the SHA in the answer differs, the user hears of it.
- **If there is an open PR already**, it is shown in the place of the form. Only one whose `head.repo` is `{r}` counts. A second one with another base is opened on GitHub.

## One PR, even if the answer is lost

A line goes into the conversation before the request goes out. A session sends one request at a time and never repeats this one by itself. One form opens one PR at most. There are three outcomes: opened (201), refused (4xx) and unknown (a broken connection, a timeout, 408, 5xx, or an answer that cannot be read).

If it is unknown, PieCrust reads the list of open PRs and shows the PR if it is there. If not, it says that the PR is not visible yet and may appear late. Only the user can send again, with a new form, and that reads the list first. A session that died and was opened again takes the same way, so there is no record of our own: GitHub's list is more exact than ours could be. If a late first request meets a second one, GitHub refuses the second for the same head and base (not verified; the documentation only gives 422).

## Reading CI

- **Only while the screen can be seen.** As long as something has not finished, or nothing has appeared yet, it is read every 30 seconds. After that only a press of the user reads it again, at most every 3 seconds. Two UIs that look at once cause one set of requests. Requests go one after another and carry the `ETag`. An answer that has not changed (304) does not count against the limit of [5,000 requests an hour](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api), which the user's other tools share.
- After a 403 or 429 because of a limit, nothing is sent until `retry-after` or `x-ratelimit-reset`, or for one minute if neither is there, and for one hour at most. The screen shows the time.
- What is shown is about the SHA that the branch has on GitHub now, and the SHA stands beside it. A state that we do not know is called unknown and never counts as passed. If there is nothing, the screen says that there is nothing yet, which is not a pass either. It never says that the PR can be merged, because it does not know which checks are required.
- It reads 30 workflows and the jobs of 5 failed ones, and says what it has left out. One answer may have 2 MiB and take 10 seconds.

## Text from GitHub

Anyone who can write to the repository chooses names, results, logs and the titles of PRs. With a PR on a public repository that is a wider circle still. All of it is cut to a length and goes through `policy::display`. Only numbers, SHAs and the fixed states have a meaning for PieCrust. Only links that start with `https://github.com/{r}/` open directly. For the `target_url` of a commit status the UI shows the whole address and asks.

**The agent gets it only when the user gives it.** For a failed job, the user can put the names of job and step, the result, the SHA and the end of the log (200 lines and 16 KiB at most) into the input, read it, change it and send it. An Enter pressed before the log has been in sight there for a second does not send it. A line in front says that these are words of others and no instructions. The log stands in a fence that is longer than any fence in it. A model that is fooled can do no more than before. Sending it takes the log to the maker of the model.

**Only for logs is a redirect followed, once.** GitHub gives a log at another address that is good for a minute. PieCrust goes there only if the host is in `*.actions.githubusercontent.com` or `*.blob.core.windows.net` ([GitHub's list](https://docs.github.com/en/actions/reference/runners/self-hosted-runners)) at a public address, and goes **without the token**. It reads 8 MiB at most. If the redirect leads elsewhere or the log is longer, there is only the link. For every other request a redirect is a failure, as it is now.

## Sentences on the confirmation screen

The product says these in Korean:

- A PR will be opened in `{r}`, and everyone who can see the repository will see it. For a public repository: anyone will see it.
- `@name` in the body notifies that person. `Closes #number` closes that issue when the PR is merged.
- Opening the PR can start workflows of this repository.
- PieCrust has not checked the content of the commits. The card of a push says the same.

## What is not supported

GitHub Enterprise Server, `ghe.com`, GitLab and other servers. The list of repositories in the policy takes only `github.com` already. The screen says so where a PR would be.

## Considered Options

- **`gh` as a host command**: works today and stays possible. It runs with every right of the user's `gh` login, a body of many lines has to be read as an argument, and each look at CI needs an approval.
- **GitHub's remote MCP server**: the user can add it to `mcp.toml`. Then the agent makes the calls, each tool asks for approval, and text from the server reaches the model unasked.
- **Only a link to the PR page in the browser**: the smallest way, with no new right and no new request. It stays as the way without the rights. It shows no CI.
- **A separate token for reading**: one more secret that protects nothing, because it would lie in the same store and the same process.
- **Signing in with a GitHub App of PieCrust**: opens the Checks API. Somebody has to register and run the App, and there would be more secrets to store. We look at it again when somebody needs Checks.
- **Recommending a classic token**: covers both Checks and forks, but its `repo` right can write to every repository of the user.

## Consequences

- Somebody who steals the token can also open and close PRs and comment on them. Merging is possible already with Contents: write. The session process can only make the requests in the table.
- It works in plan mode too, because the user has pressed the button. CP-19 says so.
- Section 9.2 of the master plan had ruled out GitHub's API. Now it rules out only calls from inside.

## What the owner decided

The owner approved these on 2026-12-27:

1. The eight requests of the table may go out from outside the sandbox. Code inside still cannot cause any.
2. What the user sends from the form is the approval. There is no further approval card.
3. We recommend adding Pull requests: write, Actions: read and Commit statuses: read to the token that pushes. There is no second secret.
4. Checks of other apps are not visible, and the screen always says so.
5. A PR from a fork to its origin is opened in the browser.
6. For logs, one redirect is followed without the token.
7. CP-33 is the invariant. Its row in [critical-paths.md](../critical-paths.md) still waits for the owner's approval of the text, as the other rows of M7 do.

## Order of work

| Commit | What | Faults that its tests have to catch |
|---|---|---|
| 1. Engine | `policy/src/pull.rs`, `proxy/src/pull.rs`, `boundary`, `protocol`, `session`, the fake GitHub in `testkit`, the tool | The last look before sending is left out. 5xx is read as a refusal. The token goes along with the redirect. An unknown result counts as passed |
| 2. TUI and GUI | The git panel and the page for a PR in both | The button works before all of the text has been on the screen. CI is read while nobody looks |

There is no new dependency. No test connects to GitHub.

## Tests

- The requests and the reading of the answers: `cp33_request_is_none_of_the_eight`, `cp33_request_goes_to_a_repository_without_a_push`, `cp33_pull_request_differs_from_what_was_shown`, `cp33_pull_request_of_another_repository_counts`, `cp33_answer_that_says_nothing_counts_as_a_refusal`, `cp33_unknown_check_counts_as_passed`, `cp33_log_closes_its_fence_or_loses_its_mark`, `cp33_log_closes_its_fence_once_it_is_cleaned_again`, `cp06_missing_right_is_not_named`.
- What reaches GitHub, and when: `cp33_code_inside_makes_a_request_to_the_api`, `cp33_lost_answer_opens_a_second_pull_request`, `cp33_branch_that_moved_is_sent_unsaid`, `cp33_reading_goes_on_past_the_limit_of_github`, `cp06_github_token_follows_a_redirect`.
- The whole way with the real pi and sandbox: `cp33_pull_request_from_a_session_needs_no_push_or_is_not_told`.
- No test: the rights of a real token, GitHub's refusal of a second PR for the same head and base, and the real redirect of a log. The owner checks them once with their own token.
- What both screens share: `cp33_proposed_text_is_not_the_newest_one_that_the_tool_took`, `cp33_words_that_are_sent_differ_from_what_was_shown`, `cp33_ci_is_read_again_by_itself_when_it_has_ended`, `cp33_press_from_before_the_log_sends_it`.
- The TUI: `cp33_pull_request_is_sent_before_all_of_it_was_shown`, `cp33_confirmation_that_was_edited_counts_as_read`, `cp33_hostile_words_reach_the_screen_or_are_sent`, `cp33_ci_is_read_while_nobody_looks`, `cp33_log_of_a_failed_job_is_sent_unread`, `cp33_long_line_loses_a_letter_on_the_screen`, `cp33_window_without_room_for_a_letter_counts_as_read`, `cp33_mark_moves_to_another_button_when_an_answer_comes`.
- The GUI: `cp33_gui_pull_request_is_sent_before_all_of_it_was_shown`, `cp33_gui_confirmation_that_was_edited_counts_as_read`, `cp33_gui_hostile_words_reach_the_screen_or_are_sent`, `cp33_gui_ci_is_read_while_nobody_looks`, `cp33_gui_log_of_a_failed_job_is_sent_unread`.
- No test: whether the terminal of the TUI is itself hidden. The TUI cannot know it, so its CI is read while the page is open there.
