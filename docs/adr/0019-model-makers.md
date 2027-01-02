# Models of other companies are taken over four protocols and sent only to the maker that the user chose

The owner decided on 2026-12-26: make it possible to connect all the major model makers that appear on Artificial Analysis. Of the 23 makers, **15 are connected directly and 8 through one OpenRouter key**. What was seen in the documents and the sources are in [M7 model makers](../evidence/m7-model-makers.md). Built are all steps of the `Order of work`: Anthropic and MiniMax, the nine makers of the Chat protocol, the three of the Responses protocol, Google, the screens of the TUI, the GUI and headless, the eight companies of OpenRouter, and the addresses that the user writes down.

The boundary is unchanged. pi calls the proxy from inside with a fake key, and the proxy parses the request, makes it anew and attaches the real key ([ADR 0007](0007-credentials.md)). What is added is **one table outside** (`policy::makers`) and one body check for each protocol.

## Makers and protocols

| Protocol | Makers connected directly |
|---|---|
| Anthropic Messages (exists) | Anthropic, MiniMax |
| OpenAI Responses | OpenAI, xAI, Meta |
| OpenAI Chat Completions | DeepSeek, Moonshot, Z.ai, Alibaba, Mistral, Xiaomi, StepFun, Upstage, Subquadratic, and OpenRouter and addresses written by the user |
| Google `generateContent` | Google |

**It is not reduced below four.** The models of OpenAI, xAI and Meta in pi 1.10.0 use Responses. If they were rewritten as Chat, the thinking would not carry over to the next request. Google has an OpenAI-compatible address, but pi's Chat side does not carry the thought signature, and without the signature the request after a tool call gets a 400. Mistral's different shape is taken with a few Chat fields.

**The eight that go over OpenRouter** are not worth connecting directly.

- Amazon: needs an AWS account, a host per region and a fifth protocol. InclusionAI: can be paid only with a personal Alipay account.
- Cohere and NVIDIA: their terms forbid personal use, or use other than testing.
- Reflection and Thinking Machines: they are in beta. Reflection also has no price.
- Tencent's documents could not be read, and Baidu was not confirmed enough to connect it directly.

Subscription products (the Coding Plans) are not included. Some terms allow them only in set tools. pi's Z.ai address is that of such a product, so it is replaced with the pay-as-you-go address.

## Where it goes

- **The content of a session goes only to the maker of the model that the user last chose in that session.** The model at the start and the model chosen in a UI open that maker. A request to a maker that was not chosen is refused even if its key exists. It is the same when code inside calls another maker's route directly or an explorer picks another model. A maker chosen earlier is refused too. The session process remembers keys that were read, so going back does not ask again.
- **There is one route per maker.** It comes in as `<proxy>/llm/<제공사>/…`. The name is only looked up in the table, and the path after it is one per protocol. The host, the outgoing path and the authentication header are constants of the table. Headers from inside are not carried over. So a key is attached only to its own host. Redirects are not followed.
- **No host of the table is opened as a tunnel.** As is the case now for Anthropic, a tunnel carries a key chosen inside and a body that is not read. Writing it into the policy file changes nothing.

## Rules for the body

The method of `policy::llm` is used as it is. Parse once, take only the written shapes, and write it anew to send. **An unknown field is not removed but refused.** If it were removed, nobody would know what pi newly sends. The lists are made, as in [S4](../evidence/m0-s4-approvals-push-llm.md), by recording with a fake server the requests that pi sent for each model of the table, and are made again when pi is updated.

The same in every protocol:

- **Only model names that are in the table.** A table name with a date added is taken as the same model. The name on the screen is also the table's. The name that pi calls it by can be changed inside, and the user looks at the name to choose whom to send to. Some models search or hand off to another place by their name alone (`gpt-5-search-api`, OpenRouter's `:online` and `@preset`). A cheap model that in exchange uses the input for training (`…-contributor`) is not put in the table.
- **Only tools that are executed inside.** Only `function` and the `custom` of Responses. Every place where a tool definition can come is looked at: not only the top-level `tools` but also Responses' `additional_tools` and `tool_search_output`, and Kimi's system messages.
- **Only images contained in the body.** Addresses, file IDs, documents and names of stored conversations are refused.

| Protocol | What is set separately |
|---|---|
| Responses | Whatever came from inside, the proxy itself writes `"store": false` into every request. A `store` that is not `false` is refused. For OpenAI it also writes `"service_tier": "default"`. Without it, the user's project settings can pick a more expensive speed. `include` only `reasoning.encrypted_content`. Cache only the 30-minute one or none at all. `background`, `previous_response_id`, `conversation`, `prompt`, `service_tier`, and server tool items in `input` are refused |
| Chat | The proxy writes `stream_options.include_usage`. The fields that makers additionally accept (`thinking`, `enable_thinking`, `reasoning_content` and the like) are one list that collects what pi sends to any maker. None of them makes a maker connect to the outside. The field that bounds the answer length is one per maker, and a request without it or with it under another name is refused. `web_search_options`, `enable_search`, `search_options`, `plugins`, `models` are refused |
| Google | In `tools` only `functionDeclarations`. `fileData` and `cachedContent` are refused. The model in the path is written anew with the name found in the table. Whatever came from inside, the proxy itself writes `"store": false` into every request. A `store` that is not `false` is refused |
| OpenRouter | The proxy refuses `provider`, `plugins` and `service_tier` from inside and writes them itself at the end of the request. `provider` names only the one company of the table (`only`), `allow_fallbacks: false`, `data_collection: "deny"` and a `max_price` with the price of the table written as text to three decimals. `service_tier: "default"`. An answer length above the longest of the table is lowered to it. `web`, `armor` and `context-compression` of `plugins` are `enabled: false`. Of the thinking (`reasoning_details`) only `reasoning.text`, `reasoning.summary` and `reasoning.encrypted` are taken. When the company that made a model does not run it, the name on the screen says who does |

## Keys

- The existing store holds one entry per maker: `<제공사>-api-key`. Anthropic's entry has the same name, so it stays as it is.
- **The window has a field for it** ([ADR 0028](0028-key-field.md)). The TUI, and the window as a second way, show a command that the user runs in their own terminal. On neither way does the key pass the channel of the session process. The built-in terminal is inside the sandbox, so the screen says not to enter it there.
- The session process first looks only at whether a key exists, and reads that one key when it opens the maker. macOS asks the user at that time. If it cannot be read, the model stays as it is and the reason is said. pi is told only of the makers whose key exists, and of one where that is not known. There need not be an Anthropic key. If there is no key for the model to start with, the session starts with no maker opened, says which key is missing and how to enter it, and tells the user to choose from a maker whose key exists. No request goes out until then. If there is no maker's key at all, a new session does not start and it says how to enter one. A store that does not answer, or a user who did not allow the read, is not a missing key. It says that it could not be read.
- The screen for entering a key writes the company, the host, in which country it is processed, how long it is kept, whether it is used for training, and what in the terms is a catch. **Only what the official documents say** is carried over, with source and date, and where there is nothing it writes "문서에서 찾지 못함" ("not found in the documents").

## When the maker is changed

pi drops the thinking and signatures from before the change and sends the new model only text, tool calls and tool answers (confirmed in the code). The proxy does not change this. **All** of the conversation goes to the new maker, and the cache also starts from the beginning. The line for choosing has the maker's name, so it does not ask again, and at the place of the change it leaves "여기부터 OpenAI의 모델입니다. 다음 요청부터 지금까지의 대화도 함께 그 회사로 갑니다" ("From here on it is an OpenAI model. From the next request, the conversation so far also goes to that company").

From the moment of choosing, no new request goes out to the earlier maker. pi handles `set_model` and the prompt together and `set_model` can fail, so the proxy refuses without waiting for pi's confirmation. For that reason the choice is written outside before pi is told, and a fork happens after an earlier choice has been settled. A running turn is not stopped. pi uses the new model from the next request of the same turn (confirmed in 1.10.0). Only a request that was just about to go out at the moment of the change can be refused, and then the screen says the reason and what to do in one line. pi gets that refusal and does not try again. An answer that is already coming arrives to the end. The same rules hold for the summarizing that pi does by itself.

The model of a resumed session is opened from what was written outside, not from pi's word. pi's record can end with another model in a forked conversation, so at the start pi is told the chosen model. If the key of that maker is gone, the session opens, the past conversation can be read, and nothing is sent until the key is entered and that model is chosen again, or another model is chosen. So that it can be chosen again, pi is told of that maker even without a key. It is the same when there is no maker's key at all. If the chosen model is no longer in the table, it is not changed to a model of another maker. The session opens, shows the old name, and sends nothing until a choice is made.

## Cost limit

The method of [ADR 0015](0015-cost-limit.md) as it is. A price is attached to a pair of maker and model, and the screen writes from which day the document is. pi's price table differs from the documents in places and is not used.

- **It is always counted on the expensive side.** The price of long input, the price of busy hours (DeepSeek), the price of a cache write that was agreed to, the largest token count of an image.
- If a maker does not state the largest token count of an image, a request with an image is not sent when there is a limit, and the reason is said. A number written as an estimate is not a stated one. With no limit it is sent, and meanwhile everything the model can read is held. An image that the API has counted once is counted with that number.
- **If the price is unknown, nothing is sent when there is a limit.** With no limit it is sent, and how many requests had an unknown price is written next to the cost. There is no way of silently counting 0.
- For **a maker whose documents do not say whether `max_tokens` also bounds the thinking**, lowering it does not bound the amount that will be charged. The price of the longest answer that the model can give is held, and if that does not fit, nothing is sent. At present this is so for the models of xAI, DeepSeek, Z.ai, Mistral, StepFun and OpenRouter. With a small limit they may not go out at all. So when such a model is chosen or the limit is changed in a session with a limit, it says on the spot how much is held per request and whether one can be sent now. One check with a key settles it with one line of the table. DeepSeek's documents read that way but do not say it in one sentence, so the documented maximum (384K) is held.
- If `usage` is missing or cannot be read, all that was held is counted as spent, and that is said. It is the same if, in the shape that a maker of the table uses, one number is missing or has another form, or if the input is 0. If an unreadable `usage` comes again after the end of an answer, the earlier numbers are discarded and it is counted the same way. Whether the numbers that came at the start of an answer are trusted is in the table (`begins`), and for the nine makers of Chat and Mistral it is all `false` until confirmed with a real key. The rule for a broken-off answer is the same.
- The same holds for Google: what stands in a chunk before the `finishReason` is not trusted until a real key has shown it.
- **A maker whose documents name a fee for a blocked request** (xAI: $0.05, `Maker::refusal_fee`) has a refusal counted as that fee, as a guess (what is held for a request there, the longest answer, is far more than the fee), except with 401, 402, 404, 429 and 5xx. Which status a blocked request gets is not documented. Every other refusal costs nothing. `specs/spending.qnt` has no makers and does not model this.
- The cut that OpenRouter takes when it sells credits is not counted. The screen for entering the key says so.

## Addresses written by the user

When the user writes an address, the names of models and their prices into `models.toml`, there is one more maker of the Chat protocol. A model that runs on this computer is one of these too. The file is in the folder where PieCrust keeps its sessions (macOS `~/Library/Application Support/PieCrust/models.toml`, Linux `~/.local/share/piecrust/models.toml`). The sandbox can neither read nor write it, and no screen adds to it.

```toml
[servers.local]
url = 'http://127.0.0.1:11434/v1'   # /chat/completions is put behind it
[servers.local.models.'qwen3:32b']
context = 131072                    # tokens of the longest conversation
answer = 32768                      # tokens of the longest answer
input = 0                           # dollars for a million tokens. Left out, the price is unknown
output = 0

[servers.team]
url = 'https://llm.example.com/v1'
key = true                          # says that a key is needed. The key is not written here
[servers.team.models.big]
context = 200000
answer = 64000
```

- An address is a public `https` name (443), or a numeric `http` loopback address with its port. A name is resolved at each call, and nothing goes there when it resolves to this computer or the same network. A host of a maker of the table is not taken, because that would get around the rules and prices of the table.
- A name that is the same as a model of the table or of another server is not taken. Who answers must be clear from the name. A name with a date also matches only as written.
- Prices are rounded up to a thousandth of a dollar. `input` and `output` are written together. Nobody can know whether `max_tokens` bounds the thinking, so the price of `answer` is always held. pi is told that it takes no pictures.
- A key belongs to the **address**, not to the name (`llm:https://llm.example.com/v1`). When the address in the file changes, the old key does not follow and has to be entered again. Without `key`, no key is looked for and none is put on a request.
- Up to 4 servers, and 16 models in all. With a mistake in the file no session opens, and it says where the mistake is. `doctor` says it too. A session and a screen read the file once at their start; after a change, close PieCrust and open it again.
- A tunnel to such a host is closed, as to a host of the table. Calling it from inside the sandbox with a key of one's own would get around the checks and the count.

The risk is written where the key is entered and where the model is chosen. PieCrust cannot know what that server does with what it receives, or whether it searches by itself. The request is checked the same way, but **the server itself is something the user trusts**. A loopback address is used by the proxy only and is not opened to the sandbox.

## Screens

The place for choosing a model is grouped by maker. pi is told only of makers whose key exists, so the list is those of the models pi names that are in the table, and a maker with no model at all is one without a key. Names and makers come from the table. If code inside changes the list, a maker can drop out or one without a key can slip in, but even if chosen it does not open without a key. Makers without a key are gathered dimmed at the bottom, and choosing one opens the screen for entering the key. After entering it, the session has to be reopened for it to appear in the list. A maker that has never been tried with a real key gets `진짜 key로 확인하기 전` ("not yet checked with a real key"). `doctor` writes the makers whose keys exist.

## Considered Options

- **Everything over OpenRouter**: one protocol and one key would do. But every conversation passes one more company, 5.5% is added to the credits, and Claude and Gemini lose their own features. It is used only where a direct connection is not possible.
- **All 23 directly**: it takes a fifth protocol (Bedrock), and two are blocked by their terms. Prices and terms would have to be followed for every line of the table.
- **A translating layer so that everything is Chat**: thinking and signatures are lost, and hard-to-read code appears next to the keys.
- **Remove unknown fields and send**: it breaks less. But what the check missed does not show.
- **Take the key in the UI**: it is convenient. But screen-drawing code handles a secret. Put off here, and decided in [ADR 0028](0028-key-field.md): the window takes it, and the channel still does not carry it.
- **Keep every maker with a key open**: code inside can send the content of the folder to a company that the user did not choose.

## Consequences

- People who allowed `api.openai.com` and the like to use them while building an app can no longer call them from inside the sandbox. Tests are done with approved host commands. This is so now for Anthropic's API.
- The table goes stale. A person matches prices and models to the documents for each version. A new model that is not in the table cannot be used. The models of the makers that pi does not know (Alibaba, StepFun, Upstage, Subquadratic) are written once more, in pi's format, in `policy/src/makers/pi.json`. A test keeps the two matching.
- To remove `진짜 key로 확인하기 전` ("not yet checked with a real key"), that maker has to be run once with its key. The tests look only as far as a fake server.
- Fast mode and the fallback model exist only for Anthropic.

## Proposed critical path

| ID | Invariant | If broken | First test | Hardening | Required |
|---|---|---|---|---|---|
| CP-30 **(newly added, not yet approved by the owner)** | The content of a session goes only to the maker of the model that the user chose in that session. A key is attached only to the host and path of its own maker as written in the table. In every protocol, a model not in the table, an unknown field, and a request that makes the maker search, open or store on our behalf do not go out. A model with an unknown price is not sent when there is a limit. **Gap:** what the server of an address written by the user does by itself, and a plugin that the OpenRouter account has forced on, cannot be blocked | Code goes out to a company that was not chosen. A key goes to another company. The outside is reached without approval. The limit is silently passed | Plant a marker key for each maker and compare the requests that arrive. Put the forbidden fields and tools of each protocol in every place. All models of the table with the real pi and a fake server | Body property per protocol, mutant 0 | M7 |

## Order of work

| PR | Files | Tests (all new) | Faults to plant | Can be done together |
|---|---|---|---|---|
| **1. Table and route** (L). Opens the second maker with MiniMax | `policy/src/{makers,tunnel,cost}.rs`, `policy/src/llm/{mod,anthropic}.rs`, `proxy/src/{llm,spending}.rs`, `boundary/src/{start,secret,doctor}.rs`, `testkit` | `cp30_key_goes_to_the_host_of_another_maker`, `cp30_code_inside_reaches_a_maker_that_the_user_did_not_choose`, `cp30_tunnel_to_a_maker_is_opened`, `cp30_model_from_outside_the_table_is_sent`, `cp30_session_opens_the_maker_that_pi_names` | Not looking at the opened maker. Not looking up the key by maker. Looking only at the first host in the tunnel | First |
| **2. Screens** (L). **Built** | `policy/src/makers.rs`, `core/src/{keys,status}.rs`, `boundary/src/start.rs`, `session/src/lib.rs`, TUI `pages/model`, headless, GUI `pages/chat/harness.rs` | `cp30_maker_without_a_key_looks_usable`, `cp30_change_of_maker_is_not_said`, `cp30_key_page_says_what_no_document_says` | Leaving out the text at the place of the change. Drawing words that do not exist as "does not train" | After 1, together with 3 to 5 |
| **3. Chat** (L). **Built.** Nine makers | `policy/src/llm/chat.rs`, `policy/src/usage.rs`, lines of `makers.rs`, `policy/src/makers/pi.json`, `testkit/src/anthropic.rs` | `cp30_chat_request_lets_the_maker_reach_out`, `cp30_chat_request_that_pi_sends_is_refused`, `cp26_usage_of_chat_is_read_wrong`, `cp26_thinking_outside_the_maximum_passes_the_limit` | Not looking at the `type` of `tools`. Accepting an `https:` image. Counting cache tokens twice. Leaving out `include_usage` | After 1, together with 4 and 5 |
| **4. Responses** (M). **Built.** OpenAI, xAI, Meta | `policy/src/llm/responses.rs`, `testkit/src/anthropic.rs` | `cp30_responses_request_lets_the_maker_reach_out`, `cp30_answer_is_stored_at_the_maker`, `cp30_tool_inside_the_conversation_is_not_read`, `cp26_usage_of_responses_is_read_wrong` | Sending without writing `store`. Not looking at `additional_tools`. Leaving out the price of long input | Together with 3 and 5 |
| **5. Google** (M). **Built** | `policy/src/llm/google.rs`, `testkit/src/anthropic.rs` | `cp30_google_request_lets_the_maker_reach_out`, `cp30_path_names_a_model_outside_the_table`, `cp26_thinking_of_google_is_left_out` | Sending the text of the path as it is. Leaving out thinking tokens | Together with 3 and 4 |
| **6. OpenRouter** (M). **Built.** Eight makers | `policy/src/{makers,llm,cost}.rs`, `policy/src/llm/chat.rs`, `testkit/src/anthropic.rs`. There is no `llm/router.rs` | `cp30_router_sends_the_conversation_to_another_company`, `cp30_router_searches_because_the_account_does`, `cp26_router_costs_more_than_the_table`, `cp30_conversation_over_a_router_goes_to_another_company` | Drop `only` or `max_price`. Keep the `provider` from inside | after 3 |
| **7. Own addresses** (M). **Built** | `policy/src/makers/own.rs`, `policy/src/{makers,cost}.rs`, `proxy/src/{llm,tunnel}.rs`, `boundary/src/{secret,start,doctor}.rs`, `core/src/{cost,keys}.rs` | `cp30_own_address_leads_into_the_local_network`, `cp30_own_server_is_added_from_inside_or_gets_the_conversation_unasked`, `cp26_own_model_without_a_price_counts_as_free` | Do not look at the resolved address. Read an empty value as 0 | after 2 and 3 |

3, 4 and 5 have different new files and only add lines to `makers.rs` and `usage.rs`. The three are built together and merged one at a time. The UI protocol does not change. There are no new dependencies. Each PR moves the tests of the rules that it added into `docs/critical-paths.md` and into `Tests` below.

## Tests

- It goes only to the chosen maker: `cp30_code_inside_reaches_a_maker_that_the_user_did_not_choose`, `cp30_conversation_reaches_a_maker_before_the_user_chooses_it_or_not_after`, `cp30_session_opens_the_maker_that_pi_names`.
- It goes only to the one chosen last: `cp30_conversation_goes_to_the_maker_before_the_choice_while_pi_has_not_taken_it`, `cp30_request_that_is_on_its_way_goes_to_the_maker_before_the_choice`, `cp30_conversation_goes_on_with_the_maker_before_while_the_key_is_read`, `cp30_branch_goes_on_with_another_model_than_the_chosen_one`. A running turn goes on, and a refusal is said in one line: `cp30_turn_that_runs_stops_when_the_user_changes_the_maker`, `cp30_refused_request_shows_a_raw_error_or_is_sent_again`.
- A key only for its own host and its own models: `cp30_key_of_a_maker_goes_to_a_host_that_is_not_its_own`, `cp30_key_goes_to_the_host_of_another_maker`, `cp27_search_goes_out_with_the_key_of_another_maker`.
- Only the one key is read, at the time of choosing, and if it cannot be read the model stays as it is: `cp30_choice_without_a_key_changes_the_model_or_says_nothing`, `cp30_key_that_is_none_opens_a_maker`.
- Models not in the table and others' features do not go out: `cp30_model_from_outside_the_table_is_sent`, `cp30_feature_of_another_maker_is_asked_for`. The name on the screen is the table's: `cp30_model_goes_by_the_name_of_another_one`.
- A maker without a key looks that way, and before entering one the user reads who receives what: `cp30_maker_without_a_key_looks_usable`, `cp30_key_page_says_what_no_document_says`. If there is no key for the first model, nothing is sent anywhere until a choice is made: `cp30_session_without_its_first_key_does_not_open_or_sends_unasked`. Even if the key of an ongoing conversation is gone or the store does not answer, the conversation can be read, and it goes on when the key comes back: `cp30_conversation_without_its_key_does_not_open_or_sends_unasked`. The place of the change says who receives: `cp30_change_of_maker_is_not_said`.
- The GUI's menu and key screen: `cp30_gui_maker_without_a_key_looks_usable`, `cp30_gui_choice_of_a_maker_without_a_key_changes_the_model`, `cp30_gui_key_page_leaves_a_part_out`.
- No tunnel is opened: `cp30_tunnel_to_a_maker_is_opened`.
- All models of the table pass: `cp16_model_in_the_menu_sends_what_the_proxy_refuses`. The prices are those of the documents: `cp26_price_is_not_the_documented_one`, `cp26_price_of_a_chat_maker_is_not_the_documented_one`.
- Chat protocol: `cp30_chat_request_lets_the_maker_reach_out`, `cp30_chat_request_that_pi_sends_is_refused`, `cp30_chat_request_leaves_as_one_for_claude`, `cp30_request_target_leads_to_another_maker`, `cp30_conversation_with_a_chat_maker_breaks_off_or_is_not_counted`. Cost: `cp26_chat_request_without_a_maximum_is_sent`, `cp26_thinking_outside_the_maximum_passes_the_limit`, `cp26_usage_of_chat_is_read_wrong`, `cp26_picture_costs_more_than_was_held_for_it`, `cp26_model_that_the_limit_may_block_is_chosen_without_a_word`, `cp26_count_of_chat_that_is_missing_or_in_another_form_is_taken_for_nothing`.
- Responses protocol: `cp30_responses_request_that_pi_sends_is_refused`, `cp30_answer_is_stored_at_the_maker`, `cp30_responses_request_lets_the_maker_reach_out`, `cp30_tool_inside_the_conversation_is_not_read`, `cp30_conversation_with_a_responses_maker_breaks_off_or_is_stored_there`. Cost: `cp26_responses_request_without_a_maximum_is_sent`, `cp26_price_of_a_responses_maker_is_not_the_documented_one`, `cp26_long_input_is_held_at_the_price_of_a_short_one`, `cp26_picture_costs_more_than_was_held_for_it_at_a_responses_maker`, `cp26_count_of_another_conversation_is_taken_for_this_one`, `cp26_usage_of_responses_is_read_wrong`, `cp26_count_of_responses_that_is_missing_or_in_another_form_is_taken_for_nothing`.
- Google protocol: `cp30_google_request_that_pi_sends_is_refused`, `cp30_google_request_lets_the_maker_reach_out`, `cp30_google_request_is_stored_at_the_maker`, `cp30_path_names_a_model_outside_the_table`, `cp30_google_request_leaves_as_one_for_claude`, `cp30_conversation_with_google_breaks_off_or_is_stored_there`. Cost: `cp26_google_request_without_a_maximum_is_sent`, `cp26_price_of_google_is_not_the_documented_one`, `cp26_picture_costs_more_than_was_held_for_it_at_google`, `cp26_count_of_another_google_conversation_is_taken_for_this_one`, `cp26_thinking_of_google_is_left_out`, `cp26_count_of_google_that_is_missing_or_in_another_form_is_taken_for_nothing`.
- OpenRouter: `cp30_router_sends_the_conversation_to_another_company`, `cp30_router_searches_because_the_account_does`, `cp30_router_finds_nobody_for_an_answer_of_that_length`, `cp30_conversation_over_a_router_goes_to_another_company`. Cost: `cp26_router_costs_more_than_the_table`.
- Own addresses: `cp30_own_server_is_read_otherwise_than_written`, `cp30_mistake_in_the_file_of_own_servers_is_not_said`, `cp30_file_of_own_servers_is_a_link_or_is_read_in_part`. Nothing goes into the local network or to another maker: `cp30_own_address_is_taken_that_leads_into_the_local_network`, `cp30_own_address_leads_into_the_local_network`, `cp30_own_model_is_named_like_another_one`, `cp30_own_server_answers_for_another_maker`, `cp30_own_server_gets_the_key_or_the_conversation_of_another`, `cp30_tunnel_to_an_own_server_is_opened`. It cannot be added from inside and stays closed before it is chosen: `cp30_own_server_is_added_from_inside_or_gets_the_conversation_unasked`. The user reads what is not known: `cp30_key_page_of_an_own_server_looks_like_that_of_a_company`. Cost: `cp26_own_price_is_less_than_what_is_written`, `cp26_own_model_without_a_price_counts_as_free`, `cp26_own_model_that_the_limit_blocks_is_chosen_without_a_word`.
- No test: whether the API of each maker does what its documents say and whether the prices are the same as in the documents. This is known only with a real key.
- Not checked, needs a real key: whether `"service_tier": "default"` is billed at the standard price. OpenAI's page does not say so in words; the last event of an answer names the tier that was used and could be compared.
- Not checked, needs a real key: whether Meta counts `reasoning_tokens` in `output_tokens` or `total_tokens`. If in neither, an answer would be counted too low.
