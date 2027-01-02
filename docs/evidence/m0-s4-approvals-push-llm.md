# M0 S4: approvals, git push, host commands, the LLM path

**Result: pass.** A request from pi's extension reaches a trusted process and returns, a push goes through the proxy to a real GitHub branch after a seven-minute wait, and an approved host command runs outside. The trusted side is `s4/boundary.py`, one loopback port per session.

Main conclusions:

1. **Channel: use a request to the proxy port, not pi's dialog.** Only that one tells the trusted side about an abort.
2. **Refuse a push with git's own `ng` answer over HTTP 200.** A 403 shows the user nothing useful.
3. **Open the connection to GitHub only after the person says yes.** GitHub drops an upload that has started but sends nothing after 10 s.
4. **Build every upstream request from parsed data**, for git and for the LLM.

Same machine as S3. git 2.54.0, gh 2.105.0.

## Code and rerun

In `spike/s3-s4/s4` on the branch `spike/s3-s4-macos`. `sh run_s4.sh` runs everything local, about 2 minutes, results in `../out/s4_*.txt`.

| Script | What |
|---|---|
| `s4_channel.py` | extension channel, host commands, abort, forgery |
| `s4_git_local.py` | 109 checks against a local git server |
| `s4_github.py 420` | real GitHub, `spike/s4-push-target` only |
| `s4_abortpush.py`, `s4_hold.py 1800 0` or `1`, `s4_longwait.py`, `s4_ghidle.py` | long waits |
| `s4_llm.py`, `llm_filter.py` | what pi sends to Anthropic, and the allowlist |
| `s4_hostcmd.py` | working directory and `gh` |
| `../h/s3_wait.py 1200` | how long common tools wait for a domain approval (reaches public registries) |

## 1. Extension to trusted process

| | pi dialog over RPC (`ctx.ui.input`) | Request to the proxy port |
|---|---|---|
| Round trip | works, 11 ms with the command | works, 11 ms |
| Size | 50 MB each way passed, no limit seen | whatever the proxy sets (1 MB here) |
| Waiting 400 s | works, pi still answers other commands | works **with a heartbeat byte each minute**. Without one, Node's fetch gives up after 302 s (`UND_ERR_BODY_TIMEOUT`) |
| **Abort** | the dialog dies inside pi and **nobody is told: the approved command still ran** | the connection drops, the trusted side cancels, the command did not run |
| Late answer | ignored | not possible |
| Asked while an extension loads | a dialog in `session_start` is never answered and pi exits 0 | not tried |
| Another extension forges the answer | yes | yes |
| Another extension sends the request | yes, claiming any tool call | yes, and so can any command inside |

The last two rows cannot be fixed inside one process. They do not matter if the rules hold: the decision and the action happen outside, the screen shows what will run and not what the extension says about it, and the answer to the extension is only information. Nothing ran outside in any forgery test.

**An extension can also write any RPC record to stdout**, fake dialogs and a fake `agent_settled` included. Treat all of pi's output as untrusted display, and never take an approval from a pi dialog.

Needed with the recommended channel: session token, check of `Host`, refusal of any `Origin`, a size limit, a limit on waiting requests, a heartbeat.

## 2. git push

### Real GitHub

All pushes went from inside the sandbox through the proxy. The credential came from `gh auth token`, outside.

| Step | Result |
|---|---|
| Create the branch | PASS. GitHub's "Create a pull request" hint reaches the client; no PR was opened |
| **Held 420 s, then allowed** | PASS, 422.0 s, GitHub has the client's SHA |
| Declined | PASS, `! [remote rejected] HEAD -> ... (PieCrust: you declined this push.)`, exit 1 |
| Another ref | refused by the proxy, GitHub not asked |
| Branch moved by someone else during the wait | PASS, GitHub refuses: `cannot lock ref ... is at 69fffe6 but expected 7142571`. The approved old SHA really is enforced |
| Force push, delete the branch | PASS |
| Afterwards | spike branch gone, credential in 0 of about 3,300 files |

`main` moved once during the run (`cbf36a0` to `ce6b252`). That was a normal commit made in the repository at 02:10:17, not this spike; the proxy was only asked for `spike/` refs.

In an earlier run two checks failed because I changed the sandbox profile while it was running. The table is from the clean repeat.

### How long can it wait?

| | Measured |
|---|---|
| git client, silent server | 1800 s, then the push completes, exit 0 |
| git client, "Waiting for approval" notice | 1800 s, then the push completes, exit 0 |
| Started upload to GitHub with no body | `408 Request Timeout` after 10 s |

No upper limit was found for a push. git sets none by default, so the limit is whoever started it, for example a command timeout in the agent. Hold as long as the session lives, up to the 30 minutes tested, and contact GitHub only after the yes.

**Abort or kill during the wait** (`s4_abortpush.py`, with an allowed twin): after pi's abort, and after `git-remote-http` is killed, a later "yes" forwards nothing.

### What the user sees when refused

| Proxy answers | git shows |
|---|---|
| **200 with `unpack ok` and `ng <ref> <reason>`** | `! [remote rejected] HEAD -> x (<reason>)`, also with `--porcelain` |
| 403 with a text body on the POST | `RPC failed; HTTP 403 ... the remote end hung up unexpectedly`, then `Everything up-to-date`. The reason is lost |
| 403 on the first GET (another repository) | `remote: <reason>`, readable |

A line on sideband 2 (`remote: Waiting for approval in PieCrust...`) shows at once and tells the user where to look.

### What the request alone tells

| Can tell | Cannot tell |
|---|---|
| repository, ref, branch or tag or other namespace (`refs/pull/...`), create, update or delete, old and new SHA, pack size | **whether it is a force push.** No flag exists. If the pack's commits lead back to the old SHA it is provably a fast-forward; otherwise unknown, harmless cases included |
| commit subjects, when the commit is stored whole in the pack | commits stored as deltas (seen once on GitHub), and what the files contain |

receive-pack never uses protocol v2; fetch does, and passes. If the pack does not contain the approved SHA, the server refuses (`missing necessary objects`), so approval by SHA holds.

### Built fresh, not relayed

The proxy decodes chunked and gzip once, parses commands and pack, and sends new commands plus exactly the pack bytes it checked, with its own `Content-Length`. No client header is copied; `Git-Protocol` is passed for fetch only, if it is exactly `version=1` or `version=2`.

- Paths: `GET info/refs` for the two services, `POST git-upload-pack`, `POST git-receive-pack`. Everything else, extra query parameters, LFS, `git-upload-archive`, doubled slashes and dot segments included, gets 400 or 404.
- Capabilities accepted: `report-status(-v2) side-band-64k quiet atomic ofs-delta delete-refs object-format=sha1 agent session-id`. Sent on: the first five that apply. The rest are also removed from the server's offer, so git itself says "the receiving end does not support push options".
- All 109 checks pass: identity, gzip, chunked, both together, 300 MB (24 s chunked, 8 s with a large `http.postBuffer`), and the ambiguous inputs below, each refused with **nothing forwarded**.

| Kind | Refused |
|---|---|
| Length | both headers, two of either, `+n`, `n, n`, none, chunked on HTTP/1.0, `identity`, `gzip, chunked` |
| Chunks | sign, `0x`, spaces, `_`, extension, more than 8 digits, empty, too small, bare LF, trailers |
| Headers | space before the colon, folded, two `Content-Encoding` |
| gzip | second member, bytes after the end, cut short, double, brotli, a 50 MB expansion of padding |
| Commands | second list after the flush or the pack, duplicate ref, bad characters or `..`, `push-cert`, shallow, unknown or repeated capability |
| Pack | missing, not a pack, wrong count, wrong checksum, one extra byte, a pack with a delete-only push |

The spike describes tags, deletions and several refs so that it could test them. The plan refuses those, which is stricter and simple: one command, `refs/heads/`, new SHA not zero.

### Token permissions

From GitHub's documentation, since no token was created or changed. The refusal of a workflow file was seen later, see below; the rest is **not tested**:

- Push over HTTPS: "Contents" read and write on that repository ([GitHub Apps, same permission set](https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/choosing-permissions-for-a-github-app)). "Metadata" read comes with it.
- Files under `.github/workflows` also need "Workflows". Without it GitHub refuses the push; users report the message `refusing to allow a Personal Access Token to create or update workflow ... without workflow scope` ([example](https://discourse.nixos.org/t/cant-add-changes-to-nixpkgs/76058)). It is a normal `remote rejected` line, so it should reach the user unchanged.
- For classic and OAuth tokens there is an [exception](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/scopes-for-oauth-apps): a workflow file is accepted without the scope if the same path and content already exist on another branch.
- A `gh` login usually has the wide `repo` scope, which covers every repository. A fine-grained token without "Workflows" is the better default.

**Seen on 2027-01-02: a workflow file without the permission.** The token was the `GITHUB_TOKEN` of an [Actions run](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/53260475532) with `contents: write`, which can never have "Workflows". **It was not a personal token.** With one of those GitHub is expected to say "Personal Access Token" in place of "GitHub App" and may name the permission differently. The run used two temporary branches, which are deleted.

| Push, in the form of request that PieCrust writes | GitHub | Branch after it |
|---|---|---|
| New branch with a workflow file | refused | not there |
| New branch with an ordinary file, same token | accepted | at the new commit |
| Workflow file added to that branch | refused | where it was |
| Two workflow files in two commits | refused, names one of them | where it was |
| Workflow file with a name of 184 characters | refused, names it in full | where it was |

Every refusal is status 200 with `unpack ok`, and this on band 1 (the reason is one line):

```
ng refs/heads/check/workflow-push-target refusing to allow a GitHub App to create or update workflow `.github/workflows/piecrust-check.yml` without `workflows` permission
```

What PieCrust makes of it, in the same run: git in the real sandbox, the real proxy and a real approval. A stand-in for github.com in the test passed each request on to GitHub and added the token, so the session did not have it, and PieCrust's own TLS connection to GitHub was not part of this.

- The user: `승인했지만 실패함 · git push · <branch> · <repository>: refusing to allow a GitHub App to create or update workflow ...`, with the whole reason.
- The agent, from git: `! [remote rejected] main -> check/workflow-push-target (refusing to allow ...)`, exit code 1.
- The git panel: `거부됨`, and the commit does not count as pushed. An ordinary push just before it was `완료`.
- It was sent once.

`cp03_refusal_of_a_workflow_by_github_is_called_done_or_loses_its_reason` repeats this with the recorded bytes.

One limit: PieCrust shows 200 characters of a reason. With a path of more than 107 characters the end, "without `workflows` permission", is cut without a mark. "refusing to allow a GitHub App to create or update workflow" and the start of the path stay.

## 3. Domain approvals: how long tools wait

Real tools inside the sandbox, with a CONNECT proxy that holds the connection. Read-only lookups of public packages.

| Tool | Gives up after | Retry after the yes | Yes after 45 s, tool still waiting |
|---|---|---|---|
| pip 21.2 | 15 s per try, 6 tries, 107 s in all | works | works |
| cargo 1.100 | 30 s per try, 4 tries, 132 s | works | works, on its second try |
| pnpm 12.21 | 60 s per try, 250 s | works | works |
| curl | 300 s, one try | tunnel opens; `example.com` then fails on its certificate (below), GitHub, npm and PyPI work | tunnel opens, same certificate failure; other hosts not tried |
| git (fetch through CONNECT) | 300 s, one try | works | works |
| Node 24 `fetch` | 302 s | works | works |
| npm 11.19 | still waiting at 1200 s | works | works |

- **Binding the approval to the host works.** Every tool got through on a plain retry, and those that retry by themselves passed without the user doing anything.
- The person has about 100 s before the first tools fail, and 5 minutes for most. After that the command must be run again, so tell the model "approved, retry" when the yes comes late.
- git waits 300 s here but without limit for a push, because the push goes to the proxy as an ordinary server and not through CONNECT.
- pip exits 0 on this failure with `index versions`, so do not judge by exit code.
- `curl https://example.com` failed for another reason: keychain roots, see S3.

## 4. What pi sends to Anthropic

Recorded by the fake server from six models, 24 requests each: text, all thinking levels, replay of thinking and redacted thinking, tools, a failing tool, an image from a tool, an image prompt, a tool list change, abort, compaction, resume. Machine-readable: `fixtures/llm_requests_pi_1.10.0.json` (every field by path, headers, betas per model).

| | Sent |
|---|---|
| Request | `POST /v1/messages?beta=true`, nothing else. No `count_tokens`, no model list |
| Top-level fields | `model messages max_tokens stream system tools thinking output_config fallbacks` |
| Message | `role` (`user`, `assistant`, `system`), `content`, `output_config` (`effort`) |
| Content blocks | `text image thinking redacted_thinking tool_use tool_result tool_addition tool_removal` |
| Inside `tool_result` | `text image` |
| Image source | `base64` only. **No document block, no URL or file source** |
| Tool definition | `name description input_schema strict eager_input_streaming cache_control defer_loading`. **Never `type`** |
| Tool inside a message | `tool_addition` with `tool_definition` and the same definition fields; `tool_removal` with `tool_reference` |
| `thinking` | `adaptive` (with `display`, sometimes `block_binding`), `enabled` with `budget_tokens`, `disabled` |
| `fallbacks` | list of `{model}`, Fable models only |

| `anthropic-beta` | Models |
|---|---|
| none | `claude-sonnet-4-6`, and 4.5 models with thinking off |
| `interleaved-thinking-2025-05-14` | `claude-haiku-4-5` |
| `inline-tools-2026-09-15` | `claude-opus-4-8`, `claude-opus-5-5`, Fable |
| `mid-conversation-output-config-2026-07-01`, `thinking-binding-controls-2026-08-01` | `claude-opus-5-5`, `claude-fable-5-2` |
| `server-side-fallback-2026-07-01` | `claude-fable-5`, `claude-fable-5-2` |

The compaction request has no tools and drops the inline-tools beta.

**Update of 2026-12-24.** The other ten models in pi's catalogue combine the same features. The test `cp16_model_in_the_menu_sends_what_the_proxy_refuses` now has all 16 hold the conversation above (17 to 19 requests each, and at its end a change to another model) and gives every request to `policy::llm`. **Nothing is refused**, so the menu offers all of them, and a new session begins with `claude-sonnet-5-5`. Betas of the ten:

| `anthropic-beta` | Models |
|---|---|
| none | `claude-opus-4-6`, `claude-opus-4-7`, `claude-sonnet-5` |
| `interleaved-thinking-2025-05-14` | `claude-haiku-4-5-20251001`, `claude-opus-4-5`, `claude-opus-4-5-20251101` |
| `inline-tools-2026-09-15`, `mid-conversation-output-config-2026-07-01`, `thinking-binding-controls-2026-08-01` | `claude-fable-5-1`, `claude-haiku-5-5`, `claude-opus-5`, `claude-sonnet-5-5` |

Headers: `x-api-key`, `anthropic-version: 2023-06-01`, `anthropic-beta`, `anthropic-dangerous-direct-browser-access`, `content-type`, `accept`, `user-agent: pi/1.10.0 (...)`, eight `x-stainless-*`, and Node's own (`accept-encoding`, `accept-language`, `sec-fetch-mode`, `connection`, `host`, `content-length`). Upstream needs only version, beta, content type, accept and the real key; the proxy writes those itself.

`llm_filter.py` allows exactly this set, and a check fails if the two ever differ. **All six conversations run through it with nothing refused.** Refused: `mcp_servers`, `container`, unknown fields, any tool with a `type` (web search, web fetch, code execution, MCP toolset, in `tools` **and inside `tool_addition`**), images and PDFs by URL or file id, all documents, `mcp_tool_use`, unlisted betas, other paths, duplicate JSON keys, trailing data, `NaN`, UTF-16.

- It checks structure, not text. A conversation about `mcp_servers` passes.
- It sends the JSON it parsed, re-encoded, so Anthropic cannot read a duplicate key differently.
- pi uses message threads only when the address contains `api.anthropic.com`. Behind the proxy they are off, and full history is sent every turn.
- In pi's source but never sent here: `temperature`, `metadata`, `tool_choice`, `fine-grained-tool-streaming-2025-05-14`, `message-threads-2026-08-12`, and the two OAuth betas. An extension that sets them would be refused. **Regenerate the fixture at each pi update; a new field breaks the conversation, visibly.**

## 5. Host commands

| Check | Result |
|---|---|
| Approved program with an argument list, output back to the extension | PASS (`sw_vers`), exit code and output |
| Arguments are literal (`$(id)`, `;`, `*`) | PASS |
| Environment | only `PATH`, `HOME`, `LANG` |
| Program inside the workspace, or a relative path | refused |
| Large output | cut at the limit and marked |
| Declined, or requester gone | not run |
| Working directory `empty` | new folder outside the sandbox, empty, removed afterwards |
| Working directory `workspace` | the root; any other path is refused, because the request carries a word and not a path |
| `gh --version`; `gh repo view`, `issue list`, `pr list`, `run list` with `--repo` in the empty directory | PASS |
| `gh` there without `--repo` | fails: `not a git repository` |
| `gh` inside the sandbox | no login, as intended |

`make` in the workspace root ran agent-written code outside, as expected. Approving a command in the workspace means trusting the files it reads. `gh` arguments can also name files (`--body-file`, `gh api --input`) and send them out, so the screen must show every argument in full.

## Not tested

- A push of a workflow file with a personal token that lacks "Workflows". It was seen with the token of Actions only ([above](#token-permissions)).
- The real Anthropic API: that it accepts the re-encoded body with prompt caching and bound thinking blocks.
- The other providers pi supports. The list above is for `anthropic` with an API key only.
- Waits longer than 420 s against GitHub, and longer than 1800 s locally; sleep of the Mac during a wait.
- LFS, shallow push, SHA-256 repositories, GitHub Enterprise.
- Reading commits stored as deltas, and spotting workflow files in a pack.
- One push to `main` through the refusing proxy was planned as a test. The permission check of this session blocked that command and it was not run.
