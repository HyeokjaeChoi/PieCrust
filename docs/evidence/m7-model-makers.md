# M7 model makers and web search: what was seen in the documents

On 2026-12-26 each company's official documents and the code of pi 1.10.0 (`@earendil-works/pi-ai`, `pi-coding-agent`) were read. **Not a single request was sent, and no key or account was used.** So what is written here is what the documents say, not how the APIs behave. Prices are in US dollars per million tokens.

The decisions are in [ADR 0019](../adr/0019-model-makers.md) and [ADR 0020](../adr/0020-web-search.md). `[name]` in the tables is a source listed at the bottom. **†** is a value that could not be confirmed by opening the original again. Confirm it first when building.

## 1. Where and how to connect

| Maker | Own API | host and path | pi 1.10.0 |
|---|---|---|---|
| Anthropic | Yes | `api.anthropic.com` `/v1/messages` | Built in, Anthropic Messages |
| OpenAI | Yes | `api.openai.com` `/v1/responses` | Built in, Responses |
| Google | Yes | `generativelanguage.googleapis.com` `/v1beta/models/{id}:streamGenerateContent` | Built in, its own protocol |
| xAI | Yes | `api.grok.com` `/v1/responses`. The `api.x.ai` written in pi is the old name and still works [xai-quick] [xai-sdk] | Built in, Responses |
| Meta | Yes | `api.meta.ai` `/v1/responses` | Built in, Responses |
| DeepSeek | Yes | `api.deepseek.com` `/chat/completions` | Built in, Chat |
| Moonshot (Kimi) | Yes | `api.moonshot.ai` `/v1/chat/completions` | Built in, Chat |
| MiniMax | Yes | `api.minimax.io` `/anthropic/v1/messages` | Built in, Anthropic Messages |
| Z.ai (GLM) | Yes | `api.z.ai` `/api/paas/v4/chat/completions` | Built in, but the address is that of the Coding Plan (`/api/coding/paas/v4`) |
| Alibaba (Qwen) | Yes | `dashscope-intl.aliyuncs.com` `/compatible-mode/v1/chat/completions` (Singapore). Keys differ by region [qwen-base] | No pay-as-you-go one. We write it ourselves |
| Mistral | Yes | `api.mistral.ai` `/v1/chat/completions` | Built in, a variant of Chat |
| Xiaomi (MiMo) | Yes | `api.xiaomimimo.com` `/v1/chat/completions` | Built in, Chat |
| StepFun | Yes | `api.stepfun.ai` `/v1/chat/completions` | None. We write it ourselves |
| Upstage (Solar) | Yes | `api.upstage.ai` `/v1/chat/completions` | None. We write it ourselves |
| Subquadratic | Yes | `api.subq.ai` `/v1/chat/completions` | None. We write it ourselves |
| InclusionAI (Ling) | Yes, but payment is only with a personal Alipay account [ling-price] | OpenRouter | Built in, Chat |
| Cohere | Yes, but the terms forbid personal use [cohere-saas] | OpenRouter | None |
| NVIDIA | For trial only. The terms forbid real work and confidential information, and what is put in is used to improve models [nvidia-terms] | OpenRouter | Built in, Chat |
| Reflection | Public beta. Free, with a daily limit, and has no price [reflection-price] | OpenRouter | None |
| Thinking Machines | A beta of the training service (Tinker) [tml-serving] | OpenRouter | None |
| Amazon | Bedrock needs an AWS account and per-region hosts [aws-keys]. The documents of Nova's own API are behind a login and could not be read | OpenRouter | Built in, Bedrock protocol |
| Tencent | Said to have one, but the documents refused automated access and **could not be read**. No way around it was taken | OpenRouter | None |
| Baidu | International platform `api.baiduqianfan.ai` `/v1/chat/completions` [baidu-chat] | OpenRouter. The data center is said to be in China† | None |

Anthropic takes the key as `x-api-key`, Google as `x-goog-api-key`, the rest as `Authorization: Bearer`. MiniMax is `Authorization: Bearer` even though its protocol is Anthropic's [minimax-anthropic].

**Google works only with its own protocol.** If the thought signature attached to an answer that called a tool is not sent back, it is 400 [google-signatures]. The OpenAI-compatible address also gives the signature, in another field (`extra_content`), but the code of pi 1.10.0 does not have that field. It is written that `generateContent` has become old but stays supported [google-interactions], and it is also what pi uses.

The places that actually run the models of eight companies on OpenRouter (`openrouter.ai` `/api/v1/chat/completions`) are as follows. Seen in the public list (`/api/v1/models/<id>/endpoints`) on 2026-12-26, and they change.

| Model | Run by its maker | Endpoint chosen | Price (input / cache read / output) | window / longest answer |
|---|---|---|---|---|
| `amazon/ergo-1.0` | Yes | `amazon-bedrock/global` | 1.00 / 0.03 / 3.00 | 1,048,568 / 131,072 |
| `tencent/hy4` | Yes | `tencent/fp4` | 0.834 / 0.042 / 2.501 | 1,048,576 / 65,536 |
| `baidu/ernie-5.5-flash-preview` | Yes | `baidu` | 0.28 / 0.028 / 1.13 | 1,024,000 / 921,600 |
| `cohere/command-a-plus` | Yes | `cohere/fp8` | 0.30 / 0.15 / 1.50 | 192,000 / 64,000 |
| `reflection/beam-1.0-501b-a23b` | Yes | `reflection` | 0.125 / 0.015 / 0.40 | 1,048,576 / 131,072 |
| `inclusionai/ling-3.2-flash` | No. Another company runs the open weights | `deepinfra/fp4` | 0.30 / 0.06 / 0.90 | 262,144 / 235,929 |
| `nvidia/nemotron-3.5-super-vl` | No | `coreweave/nvfp4` | 0.15 / 0.02 / 0.47 | 1,048,576 / 943,718 |
| `thinkingmachines/inkling-2-small` | No | `fireworks` | 0.30 / 0.03 / 1.00 | 1,048,576 / 943,718 |

- The prices are those before discounts. On 2026-12-26 `tencent/fp4` had 50% off (0.417 / 0.021 / 1.2505); the table counts the full price.
- For Nemotron `coreweave/nvfp4` was chosen instead of `together`. Its price is the one of the list of pi.
- Window and longest answer are those of the chosen endpoint. The table of `policy::makers` gives Amazon and Baidu a window of 1,048,576, which counts more. Cohere's input is written as up to 128,000.
- The list of endpoints that keep nothing [or-zdr] has six of the above. `baidu` and `tencent/fp4` are not in it.
- All eight endpoints are marked as taking tool calls. The newest model of Ling (3.3) was not in the list.

### Seen about requests to OpenRouter

- `openapi.json` writes the value of `max_price` as text, the example of the guide as a number [or-openapi] [or-routing]. The proxy writes text.
- The documents say only "on most providers" that the number of a request bounds the thinking too [or-parameters]. Which ones do not is not said, so the price of the longest answer is held.
- The documents say that with `max_tokens` a request goes only to where an answer of that length is possible [or-routing], and that `max_completion_tokens` means the same [or-parameters]. The list of pi 1.10.0 gives Reflection a longest answer of 943,718 and pi sends that number (seen with a fake `fetch`). The chosen endpoint takes 131,072, so the request as it is could be refused. The proxy therefore lowers a number above the table's longest answer to it. Not tried with a key.
- `armor` has another model read the tool calls and the conversation; `enabled: false` on the request turns it off [or-armor]. `context-compression` leaves out the middle of a long conversation [or-plugins].

### The host a key goes to, confirmed in two places

A key sent to the wrong place once cannot be taken back. So for each host the same name was found in **two different places** published by that company. One is a document, the other is code in an SDK or its own repository. Without the second, it is not put in the table.

| host | Document | Second |
|---|---|---|
| `api.anthropic.com` | [ant-websearch] | `_client.py` of the SDK `anthropic-sdk-python` |
| `api.openai.com` | [openai-create] | `openapi.yaml` of the repository `openai/openai-openapi` |
| `generativelanguage.googleapis.com` | [google-generate] | `_api_client.py` of the SDK `googleapis/python-genai` |
| `api.grok.com` | [xai-quick]. The old document address `docs.x.ai` redirects here | `constants.ts` of the SDK `xai-org/xai-sdk-ts` 0.2.17 (2026-12-18). It changed the default address from `api.x.ai` and wrote that the old one also works. The default of `xai-sdk-python` 1.21.0 is still `api.x.ai` |
| `api.minimax.io` | [minimax-anthropic] | README of the repository `MiniMax-AI/Mini-Agent` |
| `api.mistral.ai` | [mistral-chat] | `sdkconfiguration.py` of the SDK `mistralai/client-python` |
| `api.z.ai` | [zai-chat] | The description of `zai-sdk` 0.2.3 that Z.ai published on PyPI |
| `api.stepfun.ai` | [step-chat] | README of the repository `stepfun-ai/Step-3.5-Flash` |
| `api.xiaomimimo.com` | [xiaomi-think] | `docs/compose/spec/xiaomi-auth-provider-split.md` of the repository `XiaomiMiMo/MiMo-Code` |
| `api.subq.ai` | [subq-chat] | The company's front page `subq.ai` |
| `openrouter.ai` | [or-routing] | `config.ts` of the SDK `OpenRouterTeam/typescript-sdk` |
| `api.meta.ai` | [meta-resp] | `code/methods/muse_backend.py` of the repository `facebookresearch/best-n-selection-video-reasoning` |
| `api.deepseek.com` | [deepseek-chat] | `packages/web/web-deepseek-api/README.md` of the repository `deepseek-ai/deepseek-harness` |
| `api.moonshot.ai` | [kimi-chat] | `src/kimi_cli/auth/platforms.py` of the repository `MoonshotAI/kimi-cli` |
| `api.upstage.ai` | [upstage-chat] | `recipes/how_to_count_token.ipynb` of the repository `UpstageAI/cookbook` |
| `dashscope-intl.aliyuncs.com` | [qwen-base] | `docs/users/configuration/model-providers.md` of the repository `QwenLM/qwen-code` |

## 2. Prices and how they are counted

"Does the longest output include thinking" matters. If it does not, lowering `max_tokens` does not bound the amount that will be billed.

| Maker | Models and prices (input / cache read / output) | When the price changes | Does the longest output include thinking |
|---|---|---|---|
| OpenAI | `gpt-6.3-astra` 8/0.40/40, `gpt-6.2-sol` 2/0.10/10, `gpt-6.1-terra` 1/0.05/5, `gpt-6-luna` 0.10/0.01/0.50 [openai-pricing] | If the input exceeds 272,000, the whole request is at the long-input price: astra 16/0.80/60, sol 4/0.20/15, terra 2/0.10/7.50, luna 0.20/0.02/0.75. A cache write is 1.25 times for 30 minutes, 2.5 times for 12 hours. A host with a set region costs 10% more (models released from 2026-03-05) [openai-residency]. Without `service_tier` on the request, the project's setting is followed, and if that is Fast it costs more [openai-create] [openai-fast] | Yes [openai-reasoning] |
| Google | `gemini-4-carbon` 4/0.20/20, `gemini-4-neon` 3/0.15/15, `gemini-4-hydrogen` 1.50/0.075/7.50 | From 2027-01-12 a cache write costs 1.25 times the input. The prices of the table already count it so [google-pricing] | Yes [google-thinking] |
| xAI | `grok-4.7` 2/0.50/6 [xai-pricing] | If the input reaches 200,000, the whole request is 4/1/12. A US host costs 10% more [xai-regions]. There is no separate price for a cache write, so it is counted the same as input | No. It bounds only the visible answer, not thinking and function calls [xai-resp] |
| Meta | `muse-spark-1.3` 1.25/0.15/4.25, `muse-ember-1.1` 0.07/0.002/0.35 [meta-pricing] | Both models have the same price even for long input. There is no separate price for a cache write, so it is counted the same as input | Yes [meta-resp] |
| DeepSeek | `deepseek-flash` 0.30/0.006/1.20, `deepseek-v4-pro` 1.32/0.044/3.96 [deepseek-pricing] | These are the peak-hour prices. Outside them it is half | It reads that way, but no place states it in one sentence. The default of `max_tokens` is 8K when not thinking, 64K when thinking (up to 128K with `reasoning_effort: "max"`), and the documented upper limit is 384K(`393_216`) [deepseek-chat]. The upper limit is held until confirmed with a real key |
| Moonshot | `kimi-k3.1-pro` 2/0.20/10, `kimi-k3` 3/0.30/15 [kimi-pricing] | A 5-minute cache write costs the same as input, and a 1-hour one must be set separately by the request | Yes [kimi-think] |
| MiniMax | `MiniMax-M4` 0.80/0.05/3.10, `MiniMax-M3.1-Flash` 0.15/0.015/0.60 [minimax-price] | A US host is 1.5 times. The `MiniMax-M3` and `M2.7` in pi are written as old models in the documents, so they are not put in | Yes [minimax-anthropic] |
| Z.ai | `glm-5.4` 1.40/0.26/4.40, `glm-5.3-flash` 0.15/0.03/0.50 [zai-price] | | Not found |
| Alibaba | `qwen4-max` 1.50/?/4.50, `qwen3.8-flash` 0.15/?/0.47 [qwen-price] | For old models, by the length of the input. The cache price could not be read, so it is counted the same as input | `max_completion_tokens` yes. `max_tokens` differs by model [qwen-chat] |
| Mistral | `mistral-large-4` 0.70/0.07/2.10 [mistral-price] | A host with a set region costs 10% more†. That host is not in the table | Not found |
| Xiaomi | `mimo-v2.6-pro` 0.435/0.0036/0.87, `mimo-v2.6-flash` 0.14/0.0028/0.28 [xiaomi-price] | | `max_completion_tokens` yes [xiaomi-think] |
| StepFun | `step-5` 1.00/0.10/2.70, `step-3.7-flash` 0.20/0.04/1.15 [step-price] | | Not found |
| Upstage | `solar-pro-4` 0.30/0.06/1.20. Half during a discount [upstage-model] | Counted at the list price | Yes [upstage-reason] |
| Subquadratic | `subq-savant-1.5` and `1.4` 0.10/0.01/0.50 [subq-models] | Half until 2026-12-27, and counted at the list price. Image input is double, so images are not taken | Yes [subq-chat] |
| OpenRouter | The table above. No margin is added to the price; 5.5% by card (at least $0.80) is charged when buying credits [or-faq] | Differs by where it is run | Differs by where it is run |

- MiniMax writes all four numbers of `usage` (`input_tokens`, `output_tokens`, `cache_creation_input_tokens`, `cache_read_input_tokens`) at the end of the answer. The `input_tokens` of the first event is 0 in the documents' example, so it is not used in counting. Anthropic writes the input in the first event and may write only what changed at the end [minimax-messages].
- `usage` comes at the end of a streamed answer. Chat needs `stream_options.include_usage`. For cache, `prompt_tokens_details.cached_tokens` is usual, DeepSeek has `prompt_cache_hit_tokens`, and StepFun `usage.cached_tokens`.
- StepFun puts `usage` in every chunk of a streamed answer, and the `finish_reason` of an unfinished chunk is an empty string [step-chat]. Mistral puts it at the end even without being told [mistral-chat]. Upstage's answer names the model with a six-digit date, as in `solar-pro-4-260806` [upstage-chat].
- Those that write the largest number of tokens for one image are Anthropic (4,784), DeepSeek (1,024) [deepseek-vision] and Alibaba's `qwen3.8-flash` (16,384) [qwen-vision]. Google states one too (below). MiniMax's roughly 5,000 is written as "rough" [minimax-anthropic], and Xiaomi's 8,192 is "for reference" [xiaomi-image], so they are not used as the largest number. None was found for the rest. `deepseek-v4-pro` and `solar-pro-4` do not take images.
- OpenAI counts tokens as the number of 32×32-pixel patches times the model's multiplier, and refuses if one image exceeds 30,000 patches [openai-images]. With `detail` at `high`, `gpt-6-astra` and `gpt-5.6` scale down to 2,500 patches, so with the multiplier 1.2, 3,000 tokens is the largest. But neither the table of multipliers and sizes nor that company's calculator [openai-calc] **names the four models above**, and the documents write that other models' limits may differ. The pages of the four models [openai-models] only say that they take images. So how many tokens one image is at most is taken as unknown. Read again on 2026-12-26. When the names appear in the table, `detail` is pinned to `high` and that number is used.
- xAI writes only the size of one image (25 MiB), and neither a token count nor a formula for counting [xai-images]. The pricing page only says that there are image tokens [xai-pricing]. Read again on 2026-12-26.
- Google says that `mediaResolution` sets the "maximum number of tokens" that an image gets [google-media]. In Gemini 4 and 3 one image is LOW 280, MEDIUM 560, HIGH 1,120 and ULTRA_HIGH 2,240, which can be set only on a single part; unset it is 1,120. The table of recommendations calls 1,120 "Max Tokens", and the table of numbers calls them approximate. So **2,500** is held, more than the highest level. The proxy takes that field neither on the request nor on a part, so the inside cannot raise the level. The token document of the same company says that a large image counts 258 tokens per 768x768 tile, without naming a model [google-tokens]. The page that names the models was followed. Read again on 2026-12-26.
- The `usage` of Google leaves out numbers that are zero. The total (`totalTokenCount`) is taken to be always there, and when another number is missing the count is never less than the total.
- **pi's price table cannot be used.** `gpt-5.6-sol` is 4/0.40/20 in pi and 5/0.50/30 in the documents. NVIDIA is all 0.

## 3. What the maker connects to outside or stores on one's behalf

| Protocol | Place in the request |
|---|---|
| Anthropic Messages | What is blocked now, as it is. MiniMax writes that it ignores `mcp_servers` |
| Responses | `web_search`, `web_search_preview`, `file_search`, `mcp`, `code_interpreter`, `computer`, `image_generation`, `shell` in `tools`. The address in `input_image.image_url`, `input_file.file_url`, `file_id`. `store` (the default is to store), `background`, `previous_response_id`, `conversation`, `prompt` [openai-create]. Tool definitions also come as `additional_tools` and `tool_search_output` inside `input` |
| Google | `googleSearch`, `urlContext`, `codeExecution`, `fileSearch`, `googleMaps`, `computerUse`, `mcpServers` in `tools`. `fileData`, `cachedContent` [google-generate] |
| Chat: another `type` in `tools` | Z.ai `web_search`, `retrieval` [zai-chat]. Mistral `web_search`, `code_interpreter`, `document_library` and connector [mistral-chat]. Moonshot `$web_search` of `builtin_function` [kimi-chat]. DeepSeek `deepseek_web_search`, `deepseek_read_url` [deepseek-tools]. OpenRouter `openrouter:*` [or-servertools] |
| Chat: top-level field | Alibaba and Ling `enable_search`, `search_options`. Alibaba `enable_code_interpreter`. OpenAI-style `web_search_options`. OpenRouter `plugins`, `models`, `preset`† |
| Model name | OpenAI `gpt-5-search-api` always searches. OpenRouter's `:online`, `@preset/…`, `openrouter/fusion`, `perplexity/…` |
| Account setting | OpenRouter can turn a plugin on as an account-wide default. Putting `{"id": "web", "enabled": false}` on the request turns it off, but not if "Prevent overrides" is turned on in the account [or-plugins] |

Nothing that pi 1.10.0 sends by itself falls under the above. `store: false` is always put on Responses and Google.

OpenAI, xAI and Meta all three store the answer unless `store` is `false` [openai-create] [xai-compare] [meta-resp]. So the proxy writes `"store": false` itself on every request. The `explicit` of `prompt_cache_options`, which pi sends when asking for a summary, means to write only the marked places to the cache, and with no marks nothing is written [openai-cache]. The fields that mark are not accepted.

Since 2026-10-26, a new Google project logs `generateContent` requests for 55 days by default. `store` on a request comes before the setting of the project [google-logs] [google-datasets]. So the proxy writes `"store": false` itself here too. The logging that watches for abuse is separate.

## 4. What the documents say about data

This is to be carried to the screen where a key is entered. What the documents do not say is written as "not found in the documents".

| Maker | What the documents say |
|---|---|
| OpenAI | Not used for training unless you agree. Abuse monitoring logs are kept up to 30 days [openai-yourdata] |
| Google | Paid use: what is put in and the answers are not used to improve products. They are kept 55 days to watch for abuse [google-usage]. Logs may be stored for a short time in any country where Google has facilities. In the free tier and the Contributor Tier, what is put in is used to improve products and people may read it. Only for work or business, age 18 or older, and only in supported countries; Korea is one [google-terms] [google-logs] [google-regions] |
| xAI | Does not train without permission. Requests and answers are kept 30 days. The region that processes them is not fixed [xai-security] |
| Meta | Says it is a service for business. Models whose name ends in `-contributor` use what is put in for training. The countries where it works differ by model. Muse Wonder does not work in Korea [meta-tos, meta-geo] |
| DeepSeek | Processed and kept in China. Used to improve models, and there is a setting to refuse. This is what a privacy policy covering both the app and the API says, and no rule for the API alone was found [deepseek-privacy] |
| Z.ai | Usually processed in Singapore, and may go to affiliates or contracted companies in other countries [zai-privacy]. What a business puts into the API is not used for training beyond what safety needs. Answers cannot be used to train other models [zai-terms] |
| Alibaba | Not used for training. Call records are stored [qwen-privacy]. What is sent to the Singapore address is kept in Singapore, and processing is within the scope chosen in the workspace. International is several countries excluding mainland China, Global is several countries including the mainland [qwen-region]. The International price is higher, so it is counted with that [qwen-price] |
| Mistral | A product that starts with training off uses data for training only if you agree; a product that starts with it on stops using it for training only when you turn it off. Which kind the API is, these terms do not say. Labs and Preview models are exceptions. Individuals follow the consumer terms [mistral-terms] |
| StepFun | The servers are in the US, and data may go to affiliates or contracted companies in other countries [step-privacy]. What is put in and the answers may be used to make and improve the service, and in some programs also for training. Answers cannot be used to train models without permission [step-service] |
| Xiaomi | Outside China it is provided by a Singapore company and kept on servers in Europe and Singapore. Where it is processed and whether it is used for training are not written [xiaomi-terms] |
| Upstage | What is put into `solar-pro-4` is not used for training, and is not stored unless the service needs it or it is separately stated. `solar-pro-4-contributor` keeps it 1 year and uses it for training [upstage-model]. Does not train unless you agree. Answers cannot be used to train competing models [upstage-terms] |
| Subquadratic | What is put into Chat and the answers are deleted within 60 days. Kept longer if caught breaking the terms or if the law requires. `store` belongs to Responses and Decisions [subq-data]. Does not train. Answers cannot be used to train other models [subq-terms] |
| OpenRouter | Does not record content unless you turn it on. The rules of the companies that run the models are separate, and `data_collection: "deny"` can leave out the places that collect [or-faq, or-routing] |
| Anthropic | Storage is in the US (the only place that can be chosen); processing is by default in several countries and can be pinned to the US on the request or in the Console [ant-geo]. Pinned to the US, models from 4.6 on cost 1.1 times for all tokens. Deleted within 30 days; what is flagged under the usage policy is kept up to 2 years, and its scores up to 7 years. Kept longer if the law requires [ant-keep]. Covered Models (Fable, Mythos, Opus 5.6) are kept at least 30 days, and longer for a safety investigation or because of the law [ant-covered]. Does not train on customer content. Cannot be used for competing products and models [ant-terms] |
| MiniMax | The company is in Singapore and the data center in the US. It says processing is done by this company or contracted companies, and in which country is not written. The retention period is not written (as long as needed) [minimax-privacy]. What is put in and the answers may be used to make and improve the service. Answers cannot be used to improve other AI models [minimax-terms] |
| Moonshot | What is put in and the answers are also used to train models, and you can refuse by contacting them. May be kept on servers outside the country you live in. The retention period is not written (as long as needed) [kimi-privacy]. Cannot be used for competing products and models without permission [kimi-terms] |

About how it may be used: Z.ai's Coding Plan is allowed only in set tools, and breaking this can get the account blocked [zai-devpack]. So only the pay-as-you-go address is used. The subscription products of Kimi, Qwen and MiniMax are left out for the same reason.

## 5. Web search

| | Does it only search | Price | What is needed | Where the search query goes |
|---|---|---|---|---|
| Anthropic `web_search_20250305` | It is written that it only searches. Whether it opens pages at that time is not written [ant-websearch] | $10 per 1,000, result tokens separate | Anthropic key | Anthropic. In the subprocessor list the companies for "Web Search" are Brave Search, TurboPuffer and Parallel Web Systems, all in the US [ant-subproc] |
| OpenAI `web_search`, `external_web_access: false` | Yes. Uses only the index and cache. The default opens pages at that time [openai-websearch] | $10 per 1,000, result tokens separate | OpenAI key | OpenAI |
| The search of xAI, Mistral, DeepSeek, Qwen, MiMo | No. It opens pages, or no way to turn that off was found† | From $5 per 1,000 | That company's key | That company |
| Google `google_search` | Yes† | $14 per 1,000, 5,000 free each month (paid tier) [google-pricing] | Google key | Google. The search suggestions must be drawn on screen with the answer† |
| Brave Search API | Yes. Its own index | $5 per 1,000, $5 worth free each month [brave-price] | Account and card | Brave. Keeps search queries up to 90 days [brave-privacy] |
| Exa | Yes. The body text can also be received with it | From $4 per 1,000, $10 worth free each month [exa-price] | Account | Exa |
| Tavily (without a key) | Yes | Free. The limit is not written [tavily-keyless] | None | Tavily. When the limit is reached it sends, as the answer, instructions addressed to the agent |

More seen about OpenAI's search: the context that search results take is up to 128,000 tokens [openai-websearch]. `max_output_tokens` bounds the whole answer including reasoning tokens [openai-create]. If `user_location` is left out, the US is assumed; if `{"type": "approximate"}` is sent with no fields, it is not [openai-create]. The subprocessor list has no name in charge of search [openai-subproc].

pi 1.10.0 does not read the `server_tool_use` and `web_search_tool_result` in an answer and drops them. So no maker's search can be put into a request of the main conversation.

## What could not be confirmed

- **All of the APIs' behavior.** Streamed answers mixed with tools, whether it runs without the refused fields, and the shape of `usage` can be known only by calling each once with a key.
- Whether thinking tokens are included in the longest output: Z.ai, Mistral, StepFun. DeepSeek reads that way, but no place states it in one sentence.
- How many tokens one image is at most: xAI, Meta, Moonshot, Z.ai, Mistral, StepFun, `qwen4-max`. For the four OpenAI models the multiplier is unknown. MiniMax and Xiaomi have only numbers written as rough or for reference.
- A cut-off answer is estimated on the assumption that it uses 250 tokens per second. That is Claude's number, and there may be faster models.
- How much is charged for a cut-off answer. It was not looked for with any maker.
- Tencent's own API, Amazon Nova's own API, Alibaba's cache price.
- What becomes of the terms of Ling, Baidu, Cohere and Reflection when going through OpenRouter.
- Whether `data_collection: "deny"` still reaches `baidu` and `tencent/fp4`. Nothing about OpenRouter was tried with a real key.
- Not checked: whether `tool_choice` can be used with the basic search of Anthropic, the longest query, and whether `gpt-6-luna` searches with `external_web_access: false` and reasoning effort `none`.

## Sources

All were opened on 2026-12-26 ([ant-covered], [deepseek-tools], [qwen-region], [openai-fast] on 2026-12-27) and returned 200.

- Anthropic: [ant-geo](https://platform.claude.com/docs/en/manage-claude/data-residency), [ant-keep](https://privacy.claude.com/en/articles/7996866-how-long-do-you-store-my-organization-s-data), [ant-covered](https://support.claude.com/en/articles/15425695-covered-models), [ant-terms](https://www.anthropic.com/legal/commercial-terms), [ant-websearch](https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool), [ant-pricing](https://platform.claude.com/docs/en/about-claude/pricing), [ant-subproc](https://trust.anthropic.com/subprocessors)
- OpenAI: [openai-pricing](https://developers.openai.com/api/docs/pricing.md), [openai-create](https://developers.openai.com/api/reference/resources/responses/methods/create.md), [openai-reasoning](https://developers.openai.com/api/docs/guides/reasoning.md), [openai-websearch](https://developers.openai.com/api/docs/guides/tools-web-search.md), [openai-yourdata](https://developers.openai.com/api/docs/guides/your-data.md), [openai-residency](https://developers.openai.com/api/docs/guides/data-residency.md), [openai-fast](https://developers.openai.com/api/docs/guides/fast-mode.md), [openai-images](https://developers.openai.com/api/docs/guides/images-vision.md), [openai-calc](https://developers.openai.com/api/docs/guides/image-cost-calculator), [openai-models](https://developers.openai.com/api/docs/models/gpt-6.3-astra.md), [openai-cache](https://developers.openai.com/api/docs/guides/prompt-caching.md), [openai-subproc](https://openai.com/policies/sub-processor-list)
- Google: [google-generate](https://aistudio.google.com/api-reference/generate-content/generate-content.md), [google-signatures](https://aistudio.google.com/docs/thought-signatures.md?generate-content=true), [google-openai](https://aistudio.google.com/docs/openai.md), [google-thinking](https://ai.google.dev/gemini-api/docs/thinking.md.txt), [google-interactions](https://ai.google.dev/gemini-api/docs/interactions.md.txt), [google-pricing](https://aistudio.google.com/docs/pricing.md), [google-terms](https://aistudio.google.com/docs/terms.md), [google-usage](https://aistudio.google.com/docs/usage-policies.md), [google-logs](https://aistudio.google.com/docs/logs-policy.md), [google-datasets](https://aistudio.google.com/docs/logs-datasets.md), [google-regions](https://aistudio.google.com/docs/available-regions.md), [google-media](https://aistudio.google.com/docs/media-resolution.md?generate-content=true), [google-tokens](https://aistudio.google.com/docs/tokens.md)
- xAI: [xai-quick](https://docs.grok.com/developers/quickstart.md), [xai-regions](https://docs.grok.com/developers/advanced-api-usage/regions.md), [xai-pricing](https://docs.grok.com/developers/pricing.md), [xai-security](https://docs.grok.com/developers/faq/security.md), [xai-sdk](https://github.com/xai-org/xai-sdk-ts/blob/main/CHANGELOG.md), [xai-images](https://docs.grok.com/developers/model-capabilities/images/understanding.md), [xai-resp](https://docs.grok.com/developers/rest-api-reference/inference/responses.md), [xai-compare](https://docs.grok.com/developers/model-capabilities/text/comparison.md)
- Meta: [meta-resp](https://dev.meta.ai/docs/protocols/responses.md), [meta-models](https://dev.meta.ai/docs/models.md), [meta-pricing](https://dev.meta.ai/docs/pricing-rate-limits.md), [meta-tos](https://dev.meta.ai/legal/terms-of-service), [meta-geo](https://dev.meta.ai/legal/geographic-use-policy)
- DeepSeek: [deepseek-tools](https://api-docs.deepseek.com/guides/web_tools), [deepseek-pricing](https://api-docs.deepseek.com/quick_start/pricing/), [deepseek-thinking](https://api-docs.deepseek.com/guides/thinking_mode/), [deepseek-chat](https://api-docs.deepseek.com/api/create-chat-completion), [deepseek-privacy](https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html), [deepseek-vision](https://api-docs.deepseek.com/guides/vision/)
- Moonshot: [kimi-overview](https://platform.kimi.ai/docs/api/overview.md), [kimi-chat](https://platform.kimi.ai/docs/api/chat.md), [kimi-pricing](https://platform.kimi.ai/docs/pricing/chat.md), [kimi-think](https://platform.kimi.ai/docs/guide/use-thinking-models.md), [kimi-terms](https://platform.kimi.ai/docs/agreement/modeluse.md), [kimi-privacy](https://platform.kimi.ai/docs/agreement/userprivacy.md)
- MiniMax: [minimax-privacy](https://platform.minimax.io/protocol/privacy-policy) (from 2026-12-02), [minimax-terms](https://platform.minimax.io/protocol/terms-of-service) (from 2026-12-20), [minimax-anthropic](https://platform.minimax.io/docs/api-reference/text-anthropic-api.md), [minimax-price](https://platform.minimax.io/docs/pricing/overview.md), [minimax-messages](https://platform.minimax.io/docs/api-reference/text-chat-anthropic.md), the readable length of 1M is in [minimax-models](https://platform.minimax.io/docs/guides/models-intro.md)
- Z.ai: [zai-chat](https://docs.z.ai/api-reference/llm/chat-completion.md), [zai-price](https://docs.z.ai/guides/overview/pricing.md), [zai-privacy](https://docs.z.ai/legal-agreement/privacy-policy.md), [zai-terms](https://docs.z.ai/legal-agreement/terms-of-use.md), [zai-devpack](https://docs.z.ai/devpack/usage-policy.md)
- Alibaba: [qwen-base](https://www.alibabacloud.com/help/en/model-studio/base-url), [qwen-region](https://www.alibabacloud.com/help/en/model-studio/singapore-regional-access-information), [qwen-chat](https://www.alibabacloud.com/help/en/model-studio/qwen-api-via-openai-chat-completions), [qwen-price](https://www.alibabacloud.com/help/en/model-studio/model-pricing), [qwen-vision](https://www.alibabacloud.com/help/en/model-studio/vision), [qwen-privacy](https://www.alibabacloud.com/help/en/model-studio/privacy-notice)
- Mistral: [mistral-chat](https://docs.mistral.ai/api/endpoint/chat), [mistral-price](https://docs.mistral.ai/inference/pricing), [mistral-terms](https://legal.mistral.ai/terms/commercial-terms-of-service)
- Xiaomi: [xiaomi-think](https://mimo.mi.com/docs/en-US/quick-start/usage-guide/text-generation/deep-thinking.md), [xiaomi-price](https://mimo.mi.com/docs/en-US/price/pay-as-you-go.md), [xiaomi-image](https://mimo.mi.com/docs/en-US/quick-start/usage-guide/multimodal-understanding/image-understanding.md), [xiaomi-terms](https://mimo.mi.com/docs/en-US/quick-start/terms/user-agreement.md)
- StepFun: [step-chat](https://platform.stepfun.ai/docs/en/api-reference/chat/chat-completion-create.md), [step-price](https://platform.stepfun.ai/docs/en/guides/pricing/details.md), [step-privacy](https://platform.stepfun.ai/docs/en/agreement/userprivacy.md), [step-service](https://platform.stepfun.ai/docs/en/agreement/userservice.md)
- Upstage: [upstage-chat](https://console.upstage.ai/api/chat.md), [upstage-model](https://console.upstage.ai/docs/models/solar-pro-4.md), [upstage-reason](https://console.upstage.ai/docs/capabilities/generate/reasoning.md), [upstage-terms](https://www.upstage.ai/terms-of-service)
- Subquadratic: [subq-chat](https://docs.subq.ai/markdown/endpoints/chat-completions-api.md), [subq-models](https://docs.subq.ai/markdown/using-the-api/models.md), [subq-data](https://docs.subq.ai/markdown/using-the-api/data-retention.md), [subq-terms](https://subq.ai/terms)
- InclusionAI: [ling-chat](https://developer.ant-ling.com/en/docs/api-reference/chat/openai/), [ling-price](https://developer.ant-ling.com/en/docs/models/price/)
- Cohere: [cohere-saas](https://cohere.com/saas-agreement), [cohere-compat](https://docs.cohere.com/v2/docs/compatibility-api.md). NVIDIA: [nvidia-terms](https://assets.ngc.nvidia.com/products/api-catalog/legal/NVIDIA%20API%20Trial%20Terms%20of%20Service.pdf)
- Reflection: [reflection-compat](https://developers.reflection.ai/openai-compatibility.md), [reflection-price](https://reflection.ai/legal/beta-pricing-information). Thinking Machines: [tml-serving](https://tinker-docs.thinkingmachines.ai/tinker/serving/overview/index.md)
- Amazon: [aws-keys](https://docs.aws.amazon.com/bedrock/latest/userguide/api-keys.md). Baidu: [baidu-chat](https://intl.cloud.baidu.com/en/doc/qianfan/s/3m7of64lb-intl-en), [baidu-models](https://api.baiduqianfan.ai/v1/models)
- OpenRouter: [or-models](https://openrouter.ai/api/v1/models), [or-routing](https://openrouter.ai/docs/guides/routing/provider-selection.md), [or-plugins](https://openrouter.ai/docs/guides/features/plugins.md), [or-servertools](https://openrouter.ai/docs/guides/features/server-tools.md), [or-faq](https://openrouter.ai/docs/faq.md), [or-parameters](https://openrouter.ai/docs/api_reference/parameters.md), [or-armor](https://openrouter.ai/docs/guides/features/plugins/armor.md), [or-openapi](https://openrouter.ai/openapi.json), [or-zdr](https://openrouter.ai/api/v1/endpoints/zdr)
- Search: [brave-price](https://api-dashboard.search.brave.com/documentation/pricing), [brave-privacy](https://api-dashboard.search.brave.com/documentation/resources/privacy-notice), [exa-price](https://exa.ai/pricing), [tavily-keyless](https://docs.tavily.com/documentation/keyless.md)
- Rankings: [Artificial Analysis](https://artificialanalysis.ai/leaderboards/providers)
