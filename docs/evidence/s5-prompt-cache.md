# S5: the prompt cache behind the proxy

Run on 2027-01-02 on one machine with macOS 27.2.1 (arm64), with pi 1.10.0, `claude-haiku-5-5` and the owner's key. Nothing was run on Linux or Windows.

**The prompt cache works through PieCrust as it does on a direct connection. Nothing has to be repaired.**

## 1. What was compared

The same conversation ran five times: four prompts and five requests, the second of which ends in a `read` of a small file. The harness is `crates/session/examples/prompt_cache`.

- **pi alone** talks to `api.anthropic.com` itself, with no sandbox and no proxy. It loads PieCrust's extension and gets the same text for the system prompt, because the tools and that text are the beginning of what the API caches.
- **PieCrust** is a real session in one process: sandbox, proxy and the extension.
- **pi alone, no thread** has `supportsMessageThreads: false` in its `models.json`.

pi alone has the key in its environment and nothing holds it back. So a second extension, the guard, refused every tool call but a `read` of that one file. In the real runs it had nothing to refuse.

Each run has another marker of the same length in the system prompt. The tools come before it, so the next run started 6 minutes later, when the API had forgotten them (5 minutes). The first request of every run read nothing from the cache, so no run profited from the one before.

## 2. What the API counted

Tokens per request, in the order of the runs. Input is what was neither written to the cache nor read from it.

| Run | Request | Input | Cache write | Cache read | Output |
|---|---|---|---|---|---|
| 1. pi alone | 1 | 4 | 7,881 | 0 | 4 |
| | 2 (calls `read`) | 4 | 30 | 7,881 | 92 |
| | 3 | 2 | 103 | 7,911 | 5 |
| | 4 | 4 | 21 | 8,014 | 7 |
| | 5 | 4 | 21 | 8,035 | 3 |
| 2. PieCrust | 1 | 4 | 7,880 | 0 | 4 |
| | 2 (calls `read`) | 4 | 30 | 7,880 | 92 |
| | 3 | 2 | 103 | 7,910 | 5 |
| | 4 | 4 | 21 | 8,013 | 7 |
| | 5 | 4 | 21 | 8,034 | 3 |
| 3. PieCrust | 1 to 5 | as run 2 | as run 2 | as run 2 | as run 2 |
| 4. pi alone | 1 to 5 | as run 1 | as run 1 | as run 1 | as run 1 |
| 5. pi alone, no thread | 1 | 4 | 7,882 | 0 | 4 |
| | 2 (calls `read`) | 4 | 30 | 7,882 | 92 |
| | 3 | 2 | 103 | 7,912 | 5 |
| | 4 | 4 | 21 | 8,015 | 7 |
| | 5 | 4 | 21 | 8,036 | 3 |

- In every run each request reads exactly what the ones before it have written.
- The runs differ by one or two tokens in the first write and in nothing else. The marker is the likely reason: it is 16 random hexadecimal digits, which need not be equally many tokens. This was not checked on its own.
- The texts of the answers were the same in all runs.

| | US dollars |
|---|---|
| each run of five requests | 0.00138 |
| the long answer (section 4) | 0.00190 |
| **all 26 requests** | **0.0088** |

This is worked out from the tokens and the list price, not read from a bill.

## 3. What differs in the requests

Seen with the fake server, which keeps the bytes of each request. The real runs were not recorded on the wire.

- pi alone without a thread sends the same bytes as through PieCrust in all five requests, apart from the marker, the number of the run in the path, and `max_tokens`. PieCrust lowers that to what the cost limit pays.
- pi alone as it comes uses a message thread of the API: the first request has one more field, `thread`, and the later ones carry only the new message, about 500 bytes. pi does this only if the base URL contains `api.anthropic.com`. Through PieCrust it sends the whole conversation each time, about 22 KB here.
- The thread changes neither the tokens nor the cost. What it saves is upload. That is no reason to let it through now. It would need `supportsMessageThreads` in the `models.json` of the session, and the beta and the field in the proxy's lists.

## 4. What else the real API showed

Section 5 of [m1b-proxy.md](m1b-proxy.md) left these open.

| What | Seen |
|---|---|
| headers | The API answers without pi's `user-agent` and `x-stainless-*`, and counts the same |
| compression | Every answer came with `identity`. The proxy turns anything else into 502 |
| certificates | The proxy trusts only webpki-roots, and the connection was made |
| name resolution | macOS resolves the name with the dot at its end |
| key | Read from the Keychain with the function that the product uses, and accepted |
| stream | One more request from the sandbox, 3,799 tokens of output in 11 seconds: 428 pieces spread over the seconds 2 to 11, and one `ping` in second 2 |

The key was in none of the 180 files that the runs left, and none of them has the beginning of a key, `sk-ant-`.

## 5. What was not seen

- A long conversation, a compaction, and a pause of more than 5 minutes inside a conversation.
- An answer with thinking blocks in the conversation. The effort was low, and the model did not think in any of the 25 requests.
- Another model or another maker.
- A silence in the stream that only pings fill.
- The product binary. The harness calls the same functions in one process.
