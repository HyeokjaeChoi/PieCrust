# What M3 push, fetch and domain approval really do

Run on 2026-12-23 and 24 on one macOS (arm64) machine. git 2.54.0, pi 1.10.0. **An ordinary `git fetch` and `git push` inside the sandbox pass through the proxy, and a push waits until a person approves it and then goes out once.** The token is not visible inside.

The server is a `git http-backend` running on this machine with a fake TLS in front of it. **No real GitHub, real token or real Keychain was used.** That GitHub accepts a push that was held was seen in [S4](m0-s4-approvals-push-llm.md).

The code is in `crates/proxy/src/git*`, `crates/proxy/src/tunnel.rs` and `crates/boundary/src/approvals.rs`. All judgements are pure functions of `policy::{git, push, approval}`.

## 1. What is exchanged with the UI

It is a type of `protocol::approval` (protocol 4), with not a single git or proxy type. All text can be drawn as it is. What the UI does for each event is written only once, at the head of that module.

The UI hears through `Update::Approval(event)` of `piecrust-client` and answers with `Command::Answer { id, unknown, answer }`. It attaches separately for each connection, so a UI that attaches again receives, right after the whole session, the list of "result unknown" and the current question anew. **The client sends only an answer to the question of the session now shown, and only over the connection that brought that question.** If the connection is lost the answer is not sent again, and when the question comes again it must be answered again. An answer given after asking to open a session and before it is fully open is thrown away, even if the same session was opened again.

The request ID holds the session's ID. The number is counted from 1 per session, so the first questions of two sessions have the same number. protocol 2 had no session, and the "yes" given to session A's question approved the first question of session B that had just opened. The security review found it and it was reproduced along the whole route (`cp01_yes_to_one_session_sends_the_push_of_another`). Now the client and the session process check separately, so it does not get through even if one side or the UI is wrong.

**The session process does not know screens.** It counts an answer from any attached connection if it matches the ID of the very question being waited on and `unknown`. Whether a person saw it, and whether it was shown for `hold`, depends on the UI and the client. `SessionEntry.approvals` in the session list is the number of requests waiting for an answer.

Inside the session process, `Handle::approvals().attach()` gives a `Ui` that means one connection. `Approvals::abort()` ends every waiting request and returns. `Handle::abort()` calls it first, before stopping pi.

| Event | What it holds |
|---|---|
| `Unknown` | The list of actions that were done or may have been done and whose result is unknown. If there are any on attaching, it comes first |
| `Asked` | One question. Only one is on screen at a time, and a new question replaces the earlier one |
| `Approved`, `Ended` | Request ID, the reason it ended |
| `TooLate` | Aborted, but it had already started. `Ended` comes after |
| `NotCounted` | The approval did not take effect, because it cannot be written to disk |
| `CannotRecord`, `Records` | Why it cannot be written to disk, and that it can be written again |
| `Over` | No more approvals are possible in this session. Remove the question from screen |

| Field of the question | Meaning |
|---|---|
| `id` | The session's ID and two numbers. Returned as it is in the answer. Not made from the number alone |
| `what` | For a push: repository, branch, previous SHA (none for a new branch), new SHA, size uploaded. For a domain: host |
| `warnings` | Fixed wording. The sentences of section 2.7 of the plan |
| `unknown` | The number of actions with unknown results. Written on screen and returned as it is in the answer. If it differs the approval does not take effect |
| `unanswered` | If the question right before ended without an answer, the reason |
| `hold` | Approval keys are discarded for this long |

The reasons of ending are `Refused`, `Expired`, `Aborted`, `Left` (the requester left), `NotRecorded`, `Done`, `Failed(reason)` and `Unknown`.

A UI that does not read is cut when 64 events back up. A stopped UI is cut too (section 2 of [M2a](m2a-attach.md)). When it attaches again it receives the current question anew. How requests ended while there was no UI is not announced again.

One turn of a `piecrust-session` running without a UI (`one_turn`) refuses every question until a UI attaches, and writes what it refused.

## 2. Order

Before asking about a push, the session's commits are brought out into the user's repository. So `git show <new SHA>` works while the question is on screen. The result of bringing out is shown once with the same notice as at the end of a turn. If that commit is still not in the user's repository after bringing out (bringing out failed, or a commit not on the branch was pushed), it still asks but adds that fact to `warnings`. Meanwhile domain questions do not wait, and if aborted it refuses without asking.

There is one approval record per session (`sessions/<ID>/approvals`). Only the next process of the same session reads it, so "result unknown" too is seen only in that session. A session whose record would be where the sandbox reaches refuses to start.

No push goes out before the intent is on disk, and nobody hears the result before the result is on disk. The tests look in between by holding the lock of the record file or by holding the fake GitHub.

For each point where the session process was `kill -9`ed, what the next process does:

| When it died | Branch on the server | Next process |
|---|---|---|
| While asking | unchanged | Says nothing. The same push can be asked again |
| Approved and writing the intent | unchanged | Same as above. If the intent is already written it is "result unknown" even though it was not sent |
| GitHub received it and did not answer | changed | Reports it as "result unknown". Does not send it again |
| GitHub answered and the result is being written | changed | Same as above |
| After it ended | changed | Says nothing |

When the disk is full (imitated with a file size limit):

| Where space is short | Result |
|---|---|
| Room to write the intent | Not sent. git sees "could not record the approval" |
| Room to write the result | It already went out, so it is "result unknown". The next process says so too |
| Both, and cannot repair | The reason is told to every UI, and approvals after that are `NotCounted` |

In GitHub's answer only one `ng` line and the statuses 401, 403 and 404 count as "refused". These three are what GitHub says after looking at the token and repository before it accepts a push. This was not checked on the real GitHub. Other 4xx such as 408 or 429 can come even after it started, and from other servers in between, so they are "result unknown".

If the client leaves or the user aborts, it does not go out even if the approval was on its way to disk. A push already out is not stopped either way and is written up to its result.

If the code executing a request dies from a bug (panic), all approvals of that session are ended, because it is unknown whether it was done, and the next process says so. A UI attaching after that ends with no events.

## 3. Credentials

The token is only in the proxy's `SecretString`, and is attached only to requests to repositories in the repository list. `Start::git_token` is not a value but a function that reads it. It is called once when the first fetch or push the policy accepts arrives, and a session that does not use git does not call it. The product reads it from the Keychain, service `PieCrust`, account `github-token`. If the item is missing or reading is refused, that session rejects all git requests and says why. It does not ask again because the code inside could keep raising the Keychain dialog until it is allowed. The rejection text says that a new session will ask again.

git inside reads the proxy address and session token from `.gitconfig` in the home. The repository's `origin` stays `https://github.com/...`. Inside, however, `git remote -v` shows the changed address.

Only descriptors 0, 1, 2 and the watcher's 3 go into the sandbox. What std opens has a mark saying not to inherit, but a library can open one without the mark. So right before starting a program, 4 up to the limit are marked (`cp04_descriptor_that_a_library_opened_is_inherited`). What the side that started the session process had left open can have a number above the limit, so as soon as it starts they are marked regardless of number (`cp04_descriptor_without_a_mark_is_inherited`). What another thread has just opened and not yet marked is blocked this way too. This is not done for git run outside rather than inside.

Places searched, with a marker token planted, while waiting and after the end: every file of the session, workspace and state directory, the arguments and environment of every process, the `env` and git output inside, and the text of questions and events. Not there. Not in encoded form either. The proxy and boundary write no log. The same search finds the session token, and the marker arrived at the server with each request.

## 4. The pack while waiting

It is a file without a name. It is deleted as soon as it is made, so it disappears when closed or when the process dies. There are 0 after success, refusal, expiry, abort, the client leaving, session end and `kill -9` alike. It is made in the state directory, so the sandbox cannot reach it.

| Limit | Value |
|---|---|
| One pack | 2 GiB |
| Stored packs | 2. The third is refused at once |
| Waiting requests | 16, of any kind. The next is refused |
| Time waiting for an answer | 30 minutes |
| Between questions about a push | 5 seconds. The inside cannot fill the screen by putting in and pulling out pushes |
| Time to receive all of a push | 10 minutes |
| Silence of GitHub | 300 seconds. Both while sending and while waiting for the answer |
| Concurrent git requests | 16. They do not share slots with the LLM |

LLM requests get through even with two pushes waiting and all git slots full. The test of the listener that has run out of descriptors passes unchanged too.

## 5. What a git user sees

A refused push is answered with `ng` on HTTP 200 and a refused fetch with an `ERR` packet, so that git shows the reason. A refusal of the first request shows as `remote: PieCrust: ...`.

| What was done | The reason git shows |
|---|---|
| Pushed | `this push waits for your approval` |
| Refusal, expiry, abort | `the user refused it`, `nobody answered in time`, `the work was stopped before the user approved it` |
| A repository outside the list | `the policy of this session does not list <name>` |
| Tag, deletion, several branches | `only branches are pushed`, `branches are not deleted from here`, `push one branch at a time` |
| Push from a shallow clone | `run git fetch --unshallow first` |
| A fetch giving only a commit ID | `GitHub listed no branch or tag at <ID>; fetch a branch or tag by name` |
| git LFS | `git LFS is not forwarded; the user can fetch and push its files outside this session` |
| Sent and heard no answer | `the result is unknown; look at the branch on GitHub before you push again` |

What does not work with fetch is as in section 2.7 of the plan: a fetch giving only a commit ID, some of the pinned submodules that are mostly shallow, partial clone.

git LFS shows the reason only when answered in JSON, and for any other answer says only that there is no access permission ([source](https://github.com/git-lfs/git-lfs/blob/main/lfshttp/errors.go)). So only the LFS paths are refused in JSON. This machine has no git LFS, so only the shape of the answer was tested. The session's git has none of the user's filters. So in an LFS repository it goes like this (tried with a fake filter in the same place instead of LFS). Large files already downloaded show as they are. Large files edited or added are committed as ordinary files. Files git inside checked out become pointers in the workspace. If a tracked `.gitattributes` has `filter=lfs`, you are told when the session starts.

## 6. Domains

For a host not in the policy the connection is held and you are asked. The name is resolved and connected only after approval. Connections waiting for the same host share one question, and the answer stays even if the connection that first asked leaves. A refusal lasts until the session ends. Expiry or abort is not a decision, so it can be asked again.

`github.com` and the hosts under it get the wording `샌드박스 안의 코드가 자기 token으로 여기에 push할 수 있다` ("code inside the sandbox can push here with its own token"). This wording, and `이 commit은 사용자의 저장소에 없어서…` ("this commit is not in the user's repository, so…") of section 2, are newly written and the owner has not seen them yet.

## 7. What it cannot stop

- **Objects unrelated to the commit are not refused (the v1 decision).** The remote may keep them even after refusing the push. The question has only the size and fixed wording.
- A matching pack checksum is not proof that there is only one pack. Another pack can be appended and the checksum made to match. It is included in the size.
- A forced push looks the same as an ordinary push.
- An approved push goes out even if the new commit is not in the pack. If the server shares that object with a neighbouring repository, the branch can point to that commit.
- The `have` lines of a fetch can be used to find out which IDs the server knows.
- Going elsewhere through an approved host (domain fronting), and pushing to that host with one's own token.
- A client that leaves extra bytes after the request and then leaves may not be seen to have left until expiry. If approved meanwhile, it goes out.
- A push whose client left right before it started goes out. At some moment it has to start.
- Ending the session also cuts a push that was going out. The next process says it does not know the result.
- It uses up to 4 GiB of disk. Dying after making the file and before removing its name leaves one empty file.
- A refused push occupies a git slot while the rest is read, and a fetch client that does not read occupies one until it leaves. The LLM and the tools' tunnels use other slots.
- Whether the screen drew the question and kept `hold` cannot be known here.

## 8. Differences from the plan

The plan said to refuse a request that has both `Content-Length` and `Transfer-Encoding`. hyper 1.13.1 drops the length first, so the proxy does not see it. A large push from git is `chunked`, so not all can be refused as with LLM requests. Instead only `chunked` alone is accepted, the body is decoded only once, and the request going to GitHub is made anew including the length. Nothing that can be read two ways goes out. The plan's sentence was fixed to match.

## 9. What was not looked at

- This code was not run against GitHub. It needs the owner's token and a test repository.
- Reading the token from the Keychain was only compiled.
- The whole route of reading the token from a real Secret Service. The tests use an imitated `secret-tool`. The answers a real `secret-tool` gives when the item exists, does not exist, is locked and when there is no service were looked at separately on Ubuntu 26.04 and match the imitation. The whole route of push also ran in CI on Ubuntu 26.04 and WSL2. git is the distribution's and 2.34.1. A native Windows build refuses to start.
- A 2 GiB pack was not actually sent. The judgement of the limit is covered by a test of a pure function.

## 10. Faults planted by hand

Mutation is not run on proxy and boundary, because the changed code really runs on this machine. Instead, chosen faults were planted one at a time to see whether a test fails.

| Where planted | Number | Result |
|---|---|---|
| proxy: storage, order, limits of time and size, headers, two readings of the body, a silent GitHub | 26 | All caught |
| The side that carries out approvals: sending before recording, announcing before recording, a client that left, abort, unknown, UI, host | 33 | 32 were caught. The one left (announcing the same failure repeatedly) was sometimes missed by the test. After fixing the test it was caught all 6 times |
| An answer given to another session: the session process does not look at the session, the client does not, an answer given while opening is counted | 3 | All caught |
| A stopped UI: not cut, not measured while writing, a finished session started again without a word, a dead session taken as a finished one | 4 | All caught |
| descriptors: marking only up to the lowered limit | 1 | Caught |
| UI and whole route: asking without bringing out, not announcing what was brought out, an approval record the sandbox reaches, reading the token before the policy | 4 | All caught |

The whole route runs with the real pi, real git, the real session process and the UI's client. When the agent commits and pushes, a question comes, and if another UI approves after the UI has left, it arrives at the server once. If the session process is `kill -9`ed while GitHub has received it and not answered, the reopened session starts with "result unknown" and does not repeat the push.

The mutants of the lines this branch changed in `policy` are 39, and 31 were caught. 8 do not compile.
