# M7 모델 제공사와 웹 검색: 문서에서 본 것

2026-12-26에 각 회사의 공식 문서와 pi 1.10.0의 코드(`@earendil-works/pi-ai`, `pi-coding-agent`)를 읽었다. **요청은 하나도 보내지 않았고 키도 계정도 쓰지 않았다.** 그래서 여기 적은 것은 문서의 말이지 API의 행동이 아니다. 값은 100만 token에 미국 달러다.

결정은 [ADR 0019](../adr/0019-model-makers.md)와 [ADR 0020](../adr/0020-web-search.md)에 있다. 표의 `[이름]`은 맨 아래 출처다. **†**는 원문을 다시 열어 확인하지 못한 값이다. 만들 때 먼저 확인한다.

## 1. 어디로 어떻게 연결하나

| 제공사 | 자기 API | host와 경로 | pi 1.10.0 |
|---|---|---|---|
| Anthropic | 있음 | `api.anthropic.com` `/v1/messages` | 내장, Anthropic Messages |
| OpenAI | 있음 | `api.openai.com` `/v1/responses` | 내장, Responses |
| Google | 있음 | `generativelanguage.googleapis.com` `/v1beta/models/{id}:streamGenerateContent` | 내장, 자기 프로토콜 |
| xAI | 있음 | `api.grok.com` `/v1/responses`. pi에 적힌 `api.x.ai`는 예전 이름이고 아직 된다 [xai-quick] [xai-sdk] | 내장, Responses |
| Meta | 있음 | `api.meta.ai` `/v1/responses` | 내장, Responses |
| DeepSeek | 있음 | `api.deepseek.com` `/chat/completions` | 내장, Chat |
| Moonshot (Kimi) | 있음 | `api.moonshot.ai` `/v1/chat/completions` | 내장, Chat |
| MiniMax | 있음 | `api.minimax.io` `/anthropic/v1/messages` | 내장, Anthropic Messages |
| Z.ai (GLM) | 있음 | `api.z.ai` `/api/paas/v4/chat/completions` | 내장이지만 주소가 Coding Plan의 것(`/api/coding/paas/v4`)이다 |
| Alibaba (Qwen) | 있음 | `dashscope-intl.aliyuncs.com` `/compatible-mode/v1/chat/completions` (싱가포르). 키는 지역마다 다르다 [qwen-base] | 쓴 만큼 내는 쪽은 없음. 직접 적는다 |
| Mistral | 있음 | `api.mistral.ai` `/v1/chat/completions` | 내장, Chat의 변형 |
| Xiaomi (MiMo) | 있음 | `api.xiaomimimo.com` `/v1/chat/completions` | 내장, Chat |
| StepFun | 있음 | `api.stepfun.ai` `/v1/chat/completions` | 없음. 직접 적는다 |
| Upstage (Solar) | 있음 | `api.upstage.ai` `/v1/chat/completions` | 없음. 직접 적는다 |
| Subquadratic | 있음 | `api.subq.ai` `/v1/chat/completions` | 없음. 직접 적는다 |
| InclusionAI (Ling) | 있지만 돈은 개인 Alipay 계정으로만 낸다 [ling-price] | OpenRouter | 내장, Chat |
| Cohere | 있지만 약관이 개인적인 사용을 금한다 [cohere-saas] | OpenRouter | 없음 |
| NVIDIA | 시험용만. 약관이 실제 업무와 비밀 정보를 금하고 넣은 내용을 모델 개선에 쓴다 [nvidia-terms] | OpenRouter | 내장, Chat |
| Reflection | 공개 베타. 무료이고 하루 한도가 있으며 값이 없다 [reflection-price] | OpenRouter | 없음 |
| Thinking Machines | 학습 서비스(Tinker)의 베타 [tml-serving] | OpenRouter | 없음 |
| Amazon | Bedrock은 AWS 계정과 지역별 host가 필요하다 [aws-keys]. Nova 자체 API의 문서는 로그인 뒤에 있어 읽지 못했다 | OpenRouter | 내장, Bedrock 프로토콜 |
| Tencent | 있다고 하나 문서가 자동 접근을 거부해 **읽지 못했다**. 우회하지 않았다 | OpenRouter | 없음 |
| Baidu | 국제 플랫폼 `api.baiduqianfan.ai` `/v1/chat/completions` [baidu-chat] | OpenRouter. 데이터 센터는 중국이라고 한다† | 없음 |

키는 Anthropic이 `x-api-key`, Google이 `x-goog-api-key`, 나머지가 `Authorization: Bearer`로 받는다. MiniMax는 프로토콜이 Anthropic의 것이어도 `Authorization: Bearer`다 [minimax-anthropic].

**Google은 자기 프로토콜로만 된다.** 도구를 부른 답에 붙은 생각 서명을 돌려보내지 않으면 400이다 [google-signatures]. OpenAI 호환 주소도 서명을 다른 필드(`extra_content`)로 주는데, pi 1.10.0의 코드에는 그 필드가 없다. `generateContent`는 옛것이 됐지만 계속 지원한다고 적혀 있고 [google-interactions] pi가 쓰는 것도 이것이다.

OpenRouter(`openrouter.ai` `/api/v1/chat/completions`)에서 여덟 회사의 모델을 실제로 돌리는 곳은 다음과 같다. 2026-12-26에 공개 목록(`/api/v1/models/<id>/endpoints`)에서 봤고, 바뀐다.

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

### 키가 가는 host를 두 곳에서 확인

키는 한 번 잘못 보내면 돌려받지 못한다. 그래서 host마다 그 회사가 낸 **서로 다른 두 곳**에서 같은 이름을 찾았다. 하나는 문서, 하나는 SDK나 자기 저장소의 코드다. 둘째가 없으면 표에 넣지 않는다.

| host | 문서 | 둘째 |
|---|---|---|
| `api.anthropic.com` | [ant-websearch] | SDK `anthropic-sdk-python`의 `_client.py` |
| `api.openai.com` | [openai-create] | 저장소 `openai/openai-openapi`의 `openapi.yaml` |
| `generativelanguage.googleapis.com` | [google-generate] | SDK `googleapis/python-genai`의 `_api_client.py` |
| `api.grok.com` | [xai-quick]. 예전 문서 주소 `docs.x.ai`가 여기로 넘긴다 | SDK `xai-org/xai-sdk-ts` 0.2.17(2026-12-18)의 `constants.ts`. 기본 주소를 `api.x.ai`에서 바꿨고 예전 것도 된다고 적었다. `xai-sdk-python` 1.21.0의 기본은 아직 `api.x.ai`다 |
| `api.minimax.io` | [minimax-anthropic] | 저장소 `MiniMax-AI/Mini-Agent`의 README |
| `api.mistral.ai` | [mistral-chat] | SDK `mistralai/client-python`의 `sdkconfiguration.py` |
| `api.z.ai` | [zai-chat] | Z.ai가 PyPI에 낸 `zai-sdk` 0.2.3의 설명 |
| `api.stepfun.ai` | [step-chat] | 저장소 `stepfun-ai/Step-3.5-Flash`의 README |
| `api.xiaomimimo.com` | [xiaomi-think] | 저장소 `XiaomiMiMo/MiMo-Code`의 `docs/compose/spec/xiaomi-auth-provider-split.md` |
| `api.subq.ai` | [subq-chat] | 회사의 첫 화면 `subq.ai` |
| `openrouter.ai` | [or-routing] | SDK `OpenRouterTeam/typescript-sdk`의 `config.ts` |
| `api.meta.ai` | [meta-resp] | 저장소 `facebookresearch/best-n-selection-video-reasoning`의 `code/methods/muse_backend.py` |
| `api.deepseek.com` | [deepseek-chat] | 저장소 `deepseek-ai/deepseek-harness`의 `packages/web/web-deepseek-api/README.md` |
| `api.moonshot.ai` | [kimi-chat] | 저장소 `MoonshotAI/kimi-cli`의 `src/kimi_cli/auth/platforms.py` |
| `api.upstage.ai` | [upstage-chat] | 저장소 `UpstageAI/cookbook`의 `recipes/how_to_count_token.ipynb` |
| `dashscope-intl.aliyuncs.com` | [qwen-base] | 저장소 `QwenLM/qwen-code`의 `docs/users/configuration/model-providers.md` |

## 2. 값과 세는 법

"최대 출력에 생각이 드나"가 중요하다. 들지 않으면 `max_tokens`를 낮춰도 청구될 양이 묶이지 않는다.

| 제공사 | 모델과 값 (입력 / cache 읽기 / 출력) | 값이 달라지는 때 | 최대 출력에 생각이 드나 |
|---|---|---|---|
| OpenAI | `gpt-6.3-astra` 8/0.40/40, `gpt-6.2-sol` 2/0.10/10, `gpt-6.1-terra` 1/0.05/5, `gpt-6-luna` 0.10/0.01/0.50 [openai-pricing] | 입력이 272,000을 넘으면 요청 전체가 긴 입력의 값: astra 16/0.80/60, sol 4/0.20/15, terra 2/0.10/7.50, luna 0.20/0.02/0.75. cache 쓰기는 30분 1.25배, 12시간 2.5배. 지역을 정한 host는 10% 더(2026-03-05부터 나온 모델) [openai-residency]. 요청에 `service_tier`가 없으면 project의 설정을 따르고, 그것이 Fast면 더 비싸다 [openai-create] [openai-fast] | 예 [openai-reasoning] |
| Google | `gemini-4-carbon` 4/0.20/20, `gemini-4-neon` 3/0.15/15, `gemini-4-hydrogen` 1.50/0.075/7.50 | From 2027-01-12 a cache write costs 1.25 times the input. The prices of the table already count it so [google-pricing] | Yes [google-thinking] |
| xAI | `grok-4.7` 2/0.50/6 [xai-pricing] | 입력이 200,000에 닿으면 요청 전체가 4/1/12. 미국 host는 10% 더 [xai-regions]. cache 쓰기의 값은 따로 없어 입력과 같게 센다 | 아니오. 보이는 답만 묶고 생각과 함수 호출은 묶지 않는다 [xai-resp] |
| Meta | `muse-spark-1.3` 1.25/0.15/4.25, `muse-ember-1.1` 0.07/0.002/0.35 [meta-pricing] | 두 모델은 입력이 길어도 같은 값이다. cache 쓰기의 값은 따로 없어 입력과 같게 센다 | 예 [meta-resp] |
| DeepSeek | `deepseek-flash` 0.30/0.006/1.20, `deepseek-v4-pro` 1.32/0.044/3.96 [deepseek-pricing] | 붐비는 시간의 값이다. 그 밖에는 절반 | 그렇게 읽히나 한 문장으로 적힌 곳이 없다. `max_tokens`의 기본값이 생각하지 않을 때 8K, 생각할 때 64K(`reasoning_effort: "max"`일 때 128K까지), 문서상 상한은 384K(`393_216`)다 [deepseek-chat]. 진짜 키로 확인하기 전까지 상한을 잡아 둔다 |
| Moonshot | `kimi-k3.1-pro` 2/0.20/10, `kimi-k3` 3/0.30/15 [kimi-pricing] | cache 쓰기는 5분짜리가 입력과 같은 값이고, 1시간짜리는 요청이 따로 정해야 한다 | 예 [kimi-think] |
| MiniMax | `MiniMax-M4` 0.80/0.05/3.10, `MiniMax-M3.1-Flash` 0.15/0.015/0.60 [minimax-price] | 미국 host는 1.5배. pi에 든 `MiniMax-M3`와 `M2.7`은 문서가 옛 모델로 적어 넣지 않는다 | 예 [minimax-anthropic] |
| Z.ai | `glm-5.4` 1.40/0.26/4.40, `glm-5.3-flash` 0.15/0.03/0.50 [zai-price] | | 찾지 못함 |
| Alibaba | `qwen4-max` 1.50/?/4.50, `qwen3.8-flash` 0.15/?/0.47 [qwen-price] | 옛 모델은 입력의 길이. cache 값은 읽지 못해 입력과 같게 센다 | `max_completion_tokens`는 예. `max_tokens`는 모델마다 다르다 [qwen-chat] |
| Mistral | `mistral-large-4` 0.70/0.07/2.10 [mistral-price] | 지역을 정한 host는 10% 더†. 표에는 없는 host다 | 찾지 못함 |
| Xiaomi | `mimo-v2.6-pro` 0.435/0.0036/0.87, `mimo-v2.6-flash` 0.14/0.0028/0.28 [xiaomi-price] | | `max_completion_tokens`는 예 [xiaomi-think] |
| StepFun | `step-5` 1.00/0.10/2.70, `step-3.7-flash` 0.20/0.04/1.15 [step-price] | | 찾지 못함 |
| Upstage | `solar-pro-4` 0.30/0.06/1.20. 할인 중에는 절반 [upstage-model] | 정가로 센다 | 예 [upstage-reason] |
| Subquadratic | `subq-savant-1.5`와 `1.4` 0.10/0.01/0.50 [subq-models] | 2026-12-27까지 절반이고, 정가로 센다. 이미지 입력은 두 배라서 이미지를 받지 않는다 | 예 [subq-chat] |
| OpenRouter | 위 표. 값에 이윤을 붙이지 않고 크레딧을 살 때 카드 5.5%(최소 $0.80)를 받는다 [or-faq] | 돌리는 곳마다 다르다 | 돌리는 곳마다 다르다 |

- MiniMax는 `usage`의 네 수(`input_tokens`, `output_tokens`, `cache_creation_input_tokens`, `cache_read_input_tokens`)를 답의 끝에 모두 적는다. 첫 event의 `input_tokens`는 문서의 예에서 0이라 셈에 쓰지 않는다. Anthropic은 첫 event에 입력을 적고, 끝에는 바뀐 것만 적을 수 있다 [minimax-messages].
- `usage`는 흐르는 답의 끝에 온다. Chat은 `stream_options.include_usage`를 넣어야 한다. cache는 `prompt_tokens_details.cached_tokens`가 보통이고 DeepSeek은 `prompt_cache_hit_tokens`, StepFun은 `usage.cached_tokens`다.
- StepFun은 흐르는 답의 조각마다 `usage`를 넣고, 끝나지 않은 조각의 `finish_reason`은 빈 글이다 [step-chat]. Mistral은 말하지 않아도 끝에 넣는다 [mistral-chat]. Upstage의 답은 모델을 `solar-pro-4-260806`처럼 여섯 자리 날짜를 붙여 부른다 [upstage-chat].
- 이미지 한 장의 가장 큰 token 수를 적은 곳은 Anthropic(4,784), DeepSeek(1,024) [deepseek-vision], Alibaba의 `qwen3.8-flash`(16,384) [qwen-vision]다. Google states one too (below). MiniMax의 약 5,000은 "rough"라고 적혀 있고 [minimax-anthropic], Xiaomi의 8,192는 "참고용"이라 [xiaomi-image] 가장 큰 수로 쓰지 않는다. 나머지는 찾지 못했다. `deepseek-v4-pro`와 `solar-pro-4`는 이미지를 받지 않는다.
- OpenAI는 32×32 화소의 patch 수에 모델의 배수를 곱해 token으로 세고, 한 장이 30,000 patch를 넘으면 거부한다 [openai-images]. `detail`이 `high`이면 `gpt-6-astra`와 `gpt-5.6`에서 2,500 patch까지 줄이므로, 배수 1.2로 3,000 token이 가장 크다. 그런데 배수와 크기의 표에도, 그 회사의 계산기 [openai-calc]에도 **위의 네 모델은 이름이 없고**, 문서는 다른 모델의 한계가 다를 수 있다고 적는다. 네 모델의 쪽 [openai-models]에는 이미지를 받는다는 말만 있다. 그래서 한 장이 많아야 몇 token인지 모르는 것으로 본다. 2026-12-26에 다시 읽었다. 이름이 표에 오르면 `detail`을 `high`로 묶고 그 수를 쓴다.
- xAI는 이미지 한 장의 크기(25 MiB)만 적고 token 수도, 세는 식도 적지 않는다 [xai-images]. 값의 쪽은 이미지 token이 있다고만 한다 [xai-pricing]. 2026-12-26에 다시 읽었다.
- Google says that `mediaResolution` sets the "maximum number of tokens" that an image gets [google-media]. In Gemini 4 and 3 one image is LOW 280, MEDIUM 560, HIGH 1,120 and ULTRA_HIGH 2,240, which can be set only on a single part; unset it is 1,120. The table of recommendations calls 1,120 "Max Tokens", and the table of numbers calls them approximate. So **2,500** is held, more than the highest level. The proxy takes that field neither on the request nor on a part, so the inside cannot raise the level. The token document of the same company says that a large image counts 258 tokens per 768x768 tile, without naming a model [google-tokens]. The page that names the models was followed. Read again on 2026-12-26.
- The `usage` of Google leaves out numbers that are zero. The total (`totalTokenCount`) is taken to be always there, and when another number is missing the count is never less than the total.
- **pi의 가격표는 쓸 수 없다.** `gpt-5.6-sol`이 pi에는 4/0.40/20이고 문서에는 5/0.50/30이다. NVIDIA는 모두 0이다.

## 3. 제공사가 대신 밖에 접속하거나 저장하는 것

| 프로토콜 | 요청의 자리 |
|---|---|
| Anthropic Messages | 지금 막는 것 그대로. MiniMax는 `mcp_servers`를 무시한다고 적는다 |
| Responses | `tools`의 `web_search`, `web_search_preview`, `file_search`, `mcp`, `code_interpreter`, `computer`, `image_generation`, `shell`. `input_image.image_url`의 주소, `input_file.file_url`, `file_id`. `store`(기본값이 저장이다), `background`, `previous_response_id`, `conversation`, `prompt` [openai-create]. 도구의 정의는 `input` 안의 `additional_tools`와 `tool_search_output`으로도 온다 |
| Google | `tools`의 `googleSearch`, `urlContext`, `codeExecution`, `fileSearch`, `googleMaps`, `computerUse`, `mcpServers`. `fileData`, `cachedContent` [google-generate] |
| Chat: `tools`에 다른 `type` | Z.ai `web_search`, `retrieval` [zai-chat]. Mistral `web_search`, `code_interpreter`, `document_library`와 connector [mistral-chat]. Moonshot `builtin_function`의 `$web_search` [kimi-chat]. DeepSeek `deepseek_web_search`, `deepseek_read_url` [deepseek-tools]. OpenRouter `openrouter:*` [or-servertools] |
| Chat: 최상위 필드 | Alibaba와 Ling `enable_search`, `search_options`. Alibaba `enable_code_interpreter`. OpenAI식 `web_search_options`. OpenRouter `plugins`, `models`, `preset`† |
| 모델의 이름 | OpenAI `gpt-5-search-api`는 언제나 검색한다. OpenRouter의 `:online`, `@preset/…`, `openrouter/fusion`, `perplexity/…` |
| 계정의 설정 | OpenRouter는 plugin을 계정 전체의 기본값으로 켤 수 있다. 요청에 `{"id": "web", "enabled": false}`를 넣으면 꺼지지만, 계정에서 "Prevent overrides"를 켰으면 꺼지지 않는다 [or-plugins] |

pi 1.10.0이 스스로 보내는 것 가운데 위에 드는 것은 없다. `store: false`는 Responses와 Google에 언제나 넣는다.

OpenAI, xAI, Meta는 셋 다 `store`가 `false`가 아니면 답을 저장한다 [openai-create] [xai-compare] [meta-resp]. 그래서 proxy가 요청마다 `"store": false`를 직접 쓴다. pi가 요약을 부탁할 때 보내는 `prompt_cache_options`의 `explicit`은 표시한 자리만 cache에 쓰라는 말이고, 표시가 없으면 아무것도 쓰지 않는다 [openai-cache]. 표시하는 필드는 받지 않는다.

Since 2026-10-26, a new Google project logs `generateContent` requests for 55 days by default. `store` on a request comes before the setting of the project [google-logs] [google-datasets]. So the proxy writes `"store": false` itself here too. The logging that watches for abuse is separate.

## 4. 데이터에 대해 문서가 하는 말

키를 넣는 화면에 옮길 것이다. 문서가 말하지 않은 것은 "문서에서 찾지 못함"이라고 적는다.

| 제공사 | 문서의 말 |
|---|---|
| OpenAI | 동의하지 않으면 학습에 쓰지 않는다. 남용 감시 기록은 30일까지 [openai-yourdata] |
| Google | Paid use: what is put in and the answers are not used to improve products. They are kept 55 days to watch for abuse [google-usage]. Logs may be stored for a short time in any country where Google has facilities. In the free tier and the Contributor Tier, what is put in is used to improve products and people may read it. Only for work or business, age 18 or older, and only in supported countries; Korea is one [google-terms] [google-logs] [google-regions] |
| xAI | 허락 없이 학습하지 않는다. 요청과 답을 30일 둔다. 처리하는 지역은 정해져 있지 않다 [xai-security] |
| Meta | 사업용 서비스라고 한다. 이름이 `-contributor`로 끝나는 모델은 넣은 것을 학습에 쓴다. 모델마다 되는 나라가 다르다. Muse Wonder는 한국에서 되지 않는다 [meta-tos, meta-geo] |
| DeepSeek | 중국에서 처리하고 둔다. 모델 개선에 쓰며 거부하는 설정이 있다. 앱과 API를 함께 다루는 처리방침의 말이고, API만의 규칙은 찾지 못했다 [deepseek-privacy] |
| Z.ai | 보통 싱가포르에서 처리하고, 다른 나라의 계열사나 맡긴 회사로 갈 수 있다 [zai-privacy]. 사업자가 API에 넣은 것은 안전에 필요한 것 말고는 학습하지 않는다. 답을 다른 모델을 학습시키는 데 쓸 수 없다 [zai-terms] |
| Alibaba | 학습에 쓰지 않는다. 부른 기록을 저장한다 [qwen-privacy]. 싱가포르의 주소로 보낸 것은 싱가포르에 두고, 처리는 작업 공간에서 고른 범위에서 한다. International은 중국 본토를 뺀 여러 나라, Global은 본토도 넣은 여러 나라다 [qwen-region]. 값은 International이 더 비싸 그것으로 센다 [qwen-price] |
| Mistral | 학습이 꺼진 채 시작하는 상품은 동의해야, 켜진 채 시작하는 상품은 꺼야 학습에 쓰지 않는다. API가 어느 쪽인지는 이 약관에 없다. Labs와 Preview 모델은 예외다. 개인은 소비자 약관을 따른다 [mistral-terms] |
| StepFun | 서버가 미국에 있고, 다른 나라의 계열사나 맡긴 회사로 갈 수 있다 [step-privacy]. 넣은 것과 답을 서비스를 만들고 고치는 데 쓸 수 있고, 어떤 프로그램에서는 학습에도 쓴다. 답을 허락 없이 모델을 학습시키는 데 쓸 수 없다 [step-service] |
| Xiaomi | 중국 밖에서는 싱가포르 회사가 제공하고 유럽과 싱가포르의 서버에 둔다. 어디에서 처리하는지와 학습에 쓰는지는 적혀 있지 않다 [xiaomi-terms] |
| Upstage | `solar-pro-4`에 넣은 것은 학습에 쓰지 않고, 서비스에 필요하고 따로 밝힌 때가 아니면 저장하지 않는다. `solar-pro-4-contributor`는 1년 두고 학습에 쓴다 [upstage-model]. 동의하지 않으면 학습하지 않는다. 답을 경쟁하는 모델을 학습시키는 데 쓸 수 없다 [upstage-terms] |
| Subquadratic | Chat에 넣은 것과 답은 60일 안에 지운다. 약관을 어긴 것으로 걸리거나 법이 요구하면 더 둔다. `store`는 Responses와 Decisions의 것이다 [subq-data]. 학습하지 않는다. 답을 다른 모델을 학습시키는 데 쓸 수 없다 [subq-terms] |
| OpenRouter | 켜지 않으면 내용을 기록하지 않는다. 돌리는 회사의 규칙은 따로이고 `data_collection: "deny"`로 모으는 곳을 뺄 수 있다 [or-faq, or-routing] |
| Anthropic | 보관은 미국(고를 수 있는 곳이 그것뿐이다), 처리는 기본값이 여러 나라이고 요청이나 Console에서 미국으로 묶을 수 있다 [ant-geo]. 미국으로 묶으면 4.6부터의 모델은 token의 값이 모두 1.1배다. 30일 안에 지우고, 사용 정책에 걸린 것은 2년까지, 그 점수는 7년까지 둔다. 법이 요구하면 더 둔다 [ant-keep]. Covered Model(Fable, Mythos, Opus 5.6)은 적어도 30일 두고, 안전 조사나 법 때문이면 더 둔다 [ant-covered]. 고객의 내용으로 학습하지 않는다. 경쟁하는 제품과 모델에 쓸 수 없다 [ant-terms] |
| MiniMax | 회사는 싱가포르이고 데이터 센터는 미국이다. 처리는 이 회사나 맡긴 회사가 한다고 하고, 어느 나라에서 하는지는 적혀 있지 않다. 두는 기간은 적혀 있지 않다(필요한 동안) [minimax-privacy]. 넣은 것과 답을 서비스를 만들고 고치는 데 쓸 수 있다. 답을 다른 AI 모델을 고치는 데 쓸 수 없다 [minimax-terms] |
| Moonshot | 넣은 것과 답을 모델을 학습시키는 데도 쓰고, 연락해서 거부할 수 있다. 사는 나라 밖의 서버에 둘 수 있다. 두는 기간은 적혀 있지 않다(필요한 동안) [kimi-privacy]. 허락 없이 경쟁하는 제품과 모델에 쓸 수 없다 [kimi-terms] |

쓰는 법에 대한 것: Z.ai의 Coding Plan은 정해진 도구에서만 허용되고 어기면 계정이 막힐 수 있다 [zai-devpack]. 그래서 쓴 만큼 내는 주소만 쓴다. Kimi, Qwen, MiniMax의 구독 상품도 같은 까닭으로 넣지 않는다.

## 5. 웹 검색

| | 찾기만 하나 | 값 | 필요한 것 | 검색어가 가는 곳 |
|---|---|---|---|---|
| Anthropic `web_search_20250305` | 검색만 한다고 적혀 있다. 페이지를 그때 여는지는 적혀 있지 않다 [ant-websearch] | 1,000번 $10, 결과의 token은 따로 | Anthropic 키 | Anthropic. 하위 처리자 목록에서 "Web Search"의 회사는 Brave Search, TurboPuffer, Parallel Web Systems이고 모두 미국이다 [ant-subproc] |
| OpenAI `web_search`, `external_web_access: false` | 예. 색인과 cache만 쓴다. 기본값은 그때 연다 [openai-websearch] | 1,000번 $10, 결과의 token은 따로 | OpenAI 키 | OpenAI |
| xAI, Mistral, DeepSeek, Qwen, MiMo의 검색 | 아니오. 페이지를 열거나, 끄는 법을 찾지 못했다† | 1,000번 $5부터 | 그 회사의 키 | 그 회사 |
| Google `google_search` | 예† | 1,000번 $14, 달마다 5,000번 무료(돈을 내는 쪽) [google-pricing] | Google 키 | Google. 답과 함께 검색 제안을 화면에 그려야 한다† |
| Brave Search API | 예. 자기 색인 | 1,000번 $5, 달마다 $5만큼 무료 [brave-price] | 계정과 카드 | Brave. 검색어를 90일까지 둔다 [brave-privacy] |
| Exa | 예. 본문을 함께 받을 수도 있다 | 1,000번 $4부터, 달마다 $10만큼 무료 [exa-price] | 계정 | Exa |
| Tavily (키 없이) | 예 | 무료. 한도는 적혀 있지 않다 [tavily-keyless] | 없음 | Tavily. 한도에 닿으면 에이전트에게 하는 지시문을 답으로 보낸다 |

OpenAI의 검색에 대해 더 본 것: 검색 결과가 차지하는 context는 128,000 token까지다 [openai-websearch]. `max_output_tokens`는 추론 token까지 답 전체를 묶는다 [openai-create]. `user_location`을 빼면 미국으로 잡고, 필드 없이 `{"type": "approximate"}`를 보내면 그러지 않는다 [openai-create]. 하위 처리자 목록에는 검색을 맡는 이름이 없다 [openai-subproc].

pi 1.10.0은 답에 든 `server_tool_use`와 `web_search_tool_result`를 읽지 않고 버린다. 그래서 어느 제공사의 검색도 본 대화의 요청에 넣을 수 없다.

## 확인하지 못한 것

- **API의 행동 전부.** 도구를 섞은 흐르는 답, 거부한 필드 없이도 도는지, `usage`의 모양은 키로 한 번씩 불러 봐야 안다.
- 생각 token이 최대 출력에 드는지: Z.ai, Mistral, StepFun. DeepSeek은 그렇게 읽히지만 한 문장으로 적힌 곳이 없다.
- 이미지 한 장이 가장 많을 때 몇 token인지: xAI, Meta, Moonshot, Z.ai, Mistral, StepFun, `qwen4-max`. OpenAI의 네 모델은 배수를 모른다. MiniMax, Xiaomi는 어림이나 참고라고 적은 수만 있다.
- 끊긴 답은 1초에 250 token을 쓴다고 보고 어림한다. Claude의 수이고, 더 빠른 모델이 있을 수 있다.
- 끊긴 답을 얼마로 받는지. 어느 제공사에서도 찾지 않았다.
- Tencent의 자기 API, Amazon Nova의 자기 API, Alibaba의 cache 값.
- Ling, Baidu, Cohere, Reflection의 약관이 OpenRouter를 거칠 때 어떻게 되는지.
- Whether `data_collection: "deny"` still reaches `baidu` and `tencent/fp4`. Nothing about OpenRouter was tried with a real key.
- Not checked: whether `tool_choice` can be used with the basic search of Anthropic, the longest query, and whether `gpt-6-luna` searches with `external_web_access: false` and reasoning effort `none`.

## 출처

모두 2026-12-26에 열었고([ant-covered], [deepseek-tools], [qwen-region], [openai-fast]는 2026-12-27) 200을 받았다.

- Anthropic: [ant-geo](https://platform.claude.com/docs/en/manage-claude/data-residency), [ant-keep](https://privacy.claude.com/en/articles/7996866-how-long-do-you-store-my-organization-s-data), [ant-covered](https://support.claude.com/en/articles/15425695-covered-models), [ant-terms](https://www.anthropic.com/legal/commercial-terms), [ant-websearch](https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool), [ant-pricing](https://platform.claude.com/docs/en/about-claude/pricing), [ant-subproc](https://trust.anthropic.com/subprocessors)
- OpenAI: [openai-pricing](https://developers.openai.com/api/docs/pricing.md), [openai-create](https://developers.openai.com/api/reference/resources/responses/methods/create.md), [openai-reasoning](https://developers.openai.com/api/docs/guides/reasoning.md), [openai-websearch](https://developers.openai.com/api/docs/guides/tools-web-search.md), [openai-yourdata](https://developers.openai.com/api/docs/guides/your-data.md), [openai-residency](https://developers.openai.com/api/docs/guides/data-residency.md), [openai-fast](https://developers.openai.com/api/docs/guides/fast-mode.md), [openai-images](https://developers.openai.com/api/docs/guides/images-vision.md), [openai-calc](https://developers.openai.com/api/docs/guides/image-cost-calculator), [openai-models](https://developers.openai.com/api/docs/models/gpt-6.3-astra.md), [openai-cache](https://developers.openai.com/api/docs/guides/prompt-caching.md), [openai-subproc](https://openai.com/policies/sub-processor-list)
- Google: [google-generate](https://aistudio.google.com/api-reference/generate-content/generate-content.md), [google-signatures](https://aistudio.google.com/docs/thought-signatures.md?generate-content=true), [google-openai](https://aistudio.google.com/docs/openai.md), [google-thinking](https://ai.google.dev/gemini-api/docs/thinking.md.txt), [google-interactions](https://ai.google.dev/gemini-api/docs/interactions.md.txt), [google-pricing](https://aistudio.google.com/docs/pricing.md), [google-terms](https://aistudio.google.com/docs/terms.md), [google-usage](https://aistudio.google.com/docs/usage-policies.md), [google-logs](https://aistudio.google.com/docs/logs-policy.md), [google-datasets](https://aistudio.google.com/docs/logs-datasets.md), [google-regions](https://aistudio.google.com/docs/available-regions.md), [google-media](https://aistudio.google.com/docs/media-resolution.md?generate-content=true), [google-tokens](https://aistudio.google.com/docs/tokens.md)
- xAI: [xai-quick](https://docs.grok.com/developers/quickstart.md), [xai-regions](https://docs.grok.com/developers/advanced-api-usage/regions.md), [xai-pricing](https://docs.grok.com/developers/pricing.md), [xai-security](https://docs.grok.com/developers/faq/security.md), [xai-sdk](https://github.com/xai-org/xai-sdk-ts/blob/main/CHANGELOG.md), [xai-images](https://docs.grok.com/developers/model-capabilities/images/understanding.md), [xai-resp](https://docs.grok.com/developers/rest-api-reference/inference/responses.md), [xai-compare](https://docs.grok.com/developers/model-capabilities/text/comparison.md)
- Meta: [meta-resp](https://dev.meta.ai/docs/protocols/responses.md), [meta-models](https://dev.meta.ai/docs/models.md), [meta-pricing](https://dev.meta.ai/docs/pricing-rate-limits.md), [meta-tos](https://dev.meta.ai/legal/terms-of-service), [meta-geo](https://dev.meta.ai/legal/geographic-use-policy)
- DeepSeek: [deepseek-tools](https://api-docs.deepseek.com/guides/web_tools), [deepseek-pricing](https://api-docs.deepseek.com/quick_start/pricing/), [deepseek-thinking](https://api-docs.deepseek.com/guides/thinking_mode/), [deepseek-chat](https://api-docs.deepseek.com/api/create-chat-completion), [deepseek-privacy](https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html), [deepseek-vision](https://api-docs.deepseek.com/guides/vision/)
- Moonshot: [kimi-overview](https://platform.kimi.ai/docs/api/overview.md), [kimi-chat](https://platform.kimi.ai/docs/api/chat.md), [kimi-pricing](https://platform.kimi.ai/docs/pricing/chat.md), [kimi-think](https://platform.kimi.ai/docs/guide/use-thinking-models.md), [kimi-terms](https://platform.kimi.ai/docs/agreement/modeluse.md), [kimi-privacy](https://platform.kimi.ai/docs/agreement/userprivacy.md)
- MiniMax: [minimax-privacy](https://platform.minimax.io/protocol/privacy-policy) (2026-12-02부터), [minimax-terms](https://platform.minimax.io/protocol/terms-of-service) (2026-12-20부터), [minimax-anthropic](https://platform.minimax.io/docs/api-reference/text-anthropic-api.md), [minimax-price](https://platform.minimax.io/docs/pricing/overview.md), [minimax-messages](https://platform.minimax.io/docs/api-reference/text-chat-anthropic.md), 읽을 수 있는 길이 1M은 [minimax-models](https://platform.minimax.io/docs/guides/models-intro.md)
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
- 검색: [brave-price](https://api-dashboard.search.brave.com/documentation/pricing), [brave-privacy](https://api-dashboard.search.brave.com/documentation/resources/privacy-notice), [exa-price](https://exa.ai/pricing), [tavily-keyless](https://docs.tavily.com/documentation/keyless.md)
- 순위: [Artificial Analysis](https://artificialanalysis.ai/leaderboards/providers)
