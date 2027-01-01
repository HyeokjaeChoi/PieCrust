# 다른 회사의 모델은 프로토콜 넷으로 받고, 사용자가 고른 제공사에만 보낸다

소유자가 2026-12-26에 정했다: Artificial Analysis에 나오는 주요 모델 제공사를 모두 연결할 수 있게 한다. 제공사 23곳 가운데 **15곳은 직접, 8곳은 OpenRouter의 키 하나로** 연결한다. 문서에서 본 것과 출처는 [M7 모델 제공사](../evidence/m7-model-makers.md)에 있다. Built are all steps of `만드는 순서` (order of work): Anthropic and MiniMax, the nine makers of the Chat protocol, the three of the Responses protocol, Google, the screens of the TUI, the GUI and headless, the eight companies of OpenRouter, and the addresses that the user writes down.

경계는 그대로다. pi는 안에서 가짜 키로 proxy를 부르고, proxy가 요청을 해석해 새로 만들고 진짜 키를 붙인다([ADR 0007](0007-credentials.md)). 늘어나는 것은 **밖에 있는 표 하나**(`policy::makers`)와 프로토콜마다 하나씩인 본문 검사다.

## 제공사와 프로토콜

| 프로토콜 | 직접 연결하는 제공사 |
|---|---|
| Anthropic Messages (있음) | Anthropic, MiniMax |
| OpenAI Responses | OpenAI, xAI, Meta |
| OpenAI Chat Completions | DeepSeek, Moonshot, Z.ai, Alibaba, Mistral, Xiaomi, StepFun, Upstage, Subquadratic, 그리고 OpenRouter와 직접 적은 주소 |
| Google `generateContent` | Google |

**넷보다 줄지 않는다.** pi 1.10.0에 든 OpenAI, xAI, Meta의 모델은 Responses를 쓴다. Chat으로 바꿔 적으면 생각이 다음 요청으로 이어지지 않는다. Google에는 OpenAI 호환 주소가 있지만 pi의 Chat 쪽이 생각 서명을 나르지 않고, 서명이 빠지면 도구를 부른 뒤의 요청이 400이 된다. Mistral의 다른 모양은 Chat의 필드 몇 개로 받는다.

**OpenRouter로 가는 여덟 곳**은 직접 연결할 값이 없다.

- Amazon: AWS 계정과 지역별 host, 다섯째 프로토콜이 필요하다. InclusionAI: 개인 Alipay 계정으로만 낸다.
- Cohere와 NVIDIA: 약관이 개인적인 사용, 또는 시험 아닌 사용을 금한다.
- Reflection과 Thinking Machines: 베타다. Reflection은 값도 없다.
- Tencent는 문서를 읽지 못했고, Baidu는 직접 붙일 만큼 확인하지 못했다.

구독 상품(Coding Plan 들)은 넣지 않는다. 정해진 도구에서만 허용하는 약관이 있다. pi의 Z.ai 주소는 그 상품의 것이라 쓴 만큼 내는 주소로 바꾼다.

## 어디로 나가나

- **한 세션의 내용은 사용자가 그 세션에서 마지막으로 고른 모델의 제공사에만 간다.** 시작할 때의 모델과 UI에서 고른 모델이 그 제공사를 연다. 키가 있어도 고르지 않은 제공사로 가는 요청은 거부한다. 안의 코드가 다른 제공사의 길을 직접 부르거나 탐색자가 다른 모델을 골라도 같다. 전에 고른 제공사도 거부한다. 읽은 키는 세션 프로세스가 기억하므로 돌아갈 때 다시 묻지 않는다.
- **길은 제공사마다 하나다.** `<proxy>/llm/<제공사>/…`로 들어온다. 이름은 표에서 찾을 뿐이고 그 뒤의 경로는 프로토콜마다 하나다. host, 나가는 경로, 인증 header는 표의 상수다. 안의 header는 옮기지 않는다. 그래서 키는 자기 host에만 붙는다. redirect는 따르지 않는다.
- **표의 모든 host는 터널로 열리지 않는다.** Anthropic에서 지금 그런 것처럼, 터널은 안에서 고른 키와 읽지 않은 본문을 나른다. 정책 파일에 적어도 같다.

## 본문의 규칙

`policy::llm`의 방식을 그대로 쓴다. 한 번 해석하고, 적힌 모양만 받고, 다시 써서 보낸다. **모르는 필드는 지우지 않고 거부한다.** 지우면 pi가 새로 보내는 것을 아무도 모른다. 목록은 [S4](../evidence/m0-s4-approvals-push-llm.md)처럼 pi가 표의 모델마다 보낸 요청을 가짜 서버로 기록해 만들고, pi를 올릴 때 다시 만든다.

모든 프로토콜에서 같은 것:

- **모델은 표에 있는 이름만.** 표의 이름에 날짜가 붙은 것은 같은 모델로 본다. 화면의 이름도 표의 것이다. pi가 부르는 이름은 안에서 바꿀 수 있고, 사용자는 그 이름을 보고 누구에게 보낼지 고른다. 이름만으로 검색하거나 다른 곳에 맡기는 모델이 있다(`gpt-5-search-api`, OpenRouter의 `:online`과 `@preset`). 넣은 것을 학습에 쓰는 대신 싼 모델(`…-contributor`)은 표에 넣지 않는다.
- **도구는 안에서 실행하는 것만.** `function`과 Responses의 `custom`뿐이다. 도구 정의가 올 수 있는 모든 자리를 본다. 최상위의 `tools`만이 아니라 Responses의 `additional_tools`와 `tool_search_output`, Kimi의 system 메시지도 본다.
- **이미지는 본문에 든 것만.** 주소, 파일 ID, 문서, 저장된 대화의 이름은 거부한다.

| 프로토콜 | 따로 정하는 것 |
|---|---|
| Responses | 안에서 무엇이 왔든 `"store": false`는 proxy가 요청마다 직접 쓴다. `false`가 아닌 `store`는 거부한다. OpenAI에는 `"service_tier": "default"`도 쓴다. 없으면 사용자의 project 설정이 더 비싼 속도를 고를 수 있다. `include`는 `reasoning.encrypted_content`만. cache는 30분짜리나 아예 쓰지 않는 것만. `background`, `previous_response_id`, `conversation`, `prompt`, `service_tier`, 그리고 `input`의 서버 도구 항목은 거부한다 |
| Chat | `stream_options.include_usage`는 proxy가 쓴다. 제공사마다 더 받는 필드(`thinking`, `enable_thinking`, `reasoning_content` 들)는 pi가 어느 제공사에든 보내는 것을 모은 목록 하나다. 어느 것도 제공사가 밖에 접속하게 하지 않는다. 답의 길이를 묶는 필드는 제공사마다 하나이고, 없거나 다른 이름으로 오면 거부한다. `web_search_options`, `enable_search`, `search_options`, `plugins`, `models`는 거부한다 |
| Google | `tools`에는 `functionDeclarations`만. `fileData`와 `cachedContent`는 거부한다. 경로의 모델은 표에서 찾은 이름으로 새로 쓴다. Whatever came from inside, the proxy itself writes `"store": false` into every request. A `store` that is not `false` is refused |
| OpenRouter | The proxy refuses `provider`, `plugins` and `service_tier` from inside and writes them itself at the end of the request. `provider` names only the one company of the table (`only`), `allow_fallbacks: false`, `data_collection: "deny"` and a `max_price` with the price of the table written as text to three decimals. `service_tier: "default"`. An answer length above the longest of the table is lowered to it. `web`, `armor` and `context-compression` of `plugins` are `enabled: false`. Of the thinking (`reasoning_details`) only `reasoning.text`, `reasoning.summary` and `reasoning.encrypted` are taken. When the company that made a model does not run it, the name on the screen says who does |

## 키

- 있는 저장소에 제공사마다 항목 하나를 둔다: `<제공사>-api-key`. Anthropic의 항목은 이름이 같으니 그대로다.
- **넣는 방법도 지금 것이다.** 화면이 명령을 보여 주고 사용자가 자기 터미널에서 실행한다. 키는 UI도 세션 프로세스의 통로도 지나지 않으므로 거기서 샐 일이 없다. 내장 터미널은 샌드박스 안이니 거기에 넣지 말라고 적는다.
- 세션 프로세스는 있는지만 먼저 보고, 제공사를 열 때 그 키 하나를 읽는다. macOS는 그때 사용자에게 묻는다. 읽지 못하면 모델은 그대로이고 까닭을 말한다. pi에는 키가 있는 제공사만 알리고, 모르면 알린다. Anthropic의 키가 없어도 된다. 시작할 모델의 키가 없으면 아무 제공사도 열지 않은 채 시작하고, 어느 키가 없는지와 넣는 방법을 말하고, 키가 있는 제공사에서 고르라고 한다. 그때까지 나가는 요청은 없다. 어느 제공사의 키도 없으면 새 세션은 시작하지 않고 넣는 방법을 말한다. 저장소가 답하지 않거나 사용자가 읽기를 허락하지 않은 것은 키가 없는 것이 아니다. 읽지 못했다고 말한다.
- 키를 넣는 화면에는 회사, host, 어느 나라에서 처리하는지, 얼마나 두는지, 학습에 쓰는지, 약관에서 걸리는 것을 적는다. **공식 문서가 말한 것만** 출처와 날짜를 붙여 옮기고, 없으면 "문서에서 찾지 못함"이라고 쓴다.

## 제공사를 바꾸면

pi는 바꾸기 전의 생각과 서명을 버리고 글, 도구 호출, 도구의 답만 새 모델에 보낸다(코드에서 확인했다). proxy는 고치지 않는다. 대화 **전체**가 새 제공사로 가고 cache도 처음부터다. 고르는 줄에 제공사의 이름이 있으므로 다시 묻지 않고, 바꾼 자리에 "여기부터 OpenAI의 모델입니다. 다음 요청부터 지금까지의 대화도 함께 그 회사로 갑니다"를 남긴다.

고른 때부터 앞의 제공사로는 새 요청이 나가지 않는다. pi는 `set_model`과 prompt를 함께 처리하고 `set_model`이 실패할 수도 있으므로, pi의 확인을 기다리지 않고 proxy가 거부한다. 그래서 고른 것은 pi에게 말하기 전에 밖에 적고, 갈라내기는 앞서 고른 것이 정해진 뒤에 한다. 도는 turn은 멈추지 않는다. pi는 같은 turn의 다음 요청부터 새 모델을 쓴다(1.10.0에서 확인했다). 바꾸는 순간에 막 나가려던 요청만 거부될 수 있고, 그러면 화면이 까닭과 할 일을 한 줄로 말한다. pi는 그 거부를 받고 다시 시도하지 않는다. 이미 오고 있는 답은 끝까지 온다. pi가 스스로 하는 요약에도 같은 규칙이 든다.

이어서 여는 세션의 모델은 pi의 말이 아니라 밖에 적어 둔 것으로 연다. pi의 기록은 갈라낸 대화에서 다른 모델로 끝날 수 있어서, 시작할 때 pi에게 고른 모델을 말한다. 그 제공사의 키가 없어졌으면 세션은 열리고, 지난 대화를 읽을 수 있고, 키를 넣고 그 모델을 다시 고르거나 다른 모델을 고를 때까지 아무것도 보내지 않는다. 다시 고를 수 있게 그 제공사는 키가 없어도 pi에 알린다. 어느 제공사의 키도 없을 때도 같다. 고른 모델이 표에 없어졌으면 다른 제공사의 모델로 바꾸지 않는다. 세션은 열리고, 옛 이름을 보이고, 고를 때까지 아무것도 보내지 않는다.

## 비용 한도

[ADR 0015](0015-cost-limit.md)의 방식 그대로다. 가격은 제공사와 모델의 짝에 붙고, 화면은 어느 날의 문서인지 적는다. pi의 가격표는 문서와 다른 것이 있어 쓰지 않는다.

- **언제나 비싼 쪽으로 셈한다.** 긴 입력의 값, 붐비는 시간의 값(DeepSeek), 받기로 한 cache 쓰기의 값, 이미지의 가장 큰 token 수.
- 이미지의 가장 큰 token 수를 제공사가 밝히지 않으면 한도가 있을 때 이미지가 든 요청을 보내지 않고 까닭을 말한다. 어림이라고 적은 수는 밝힌 것이 아니다. 한도가 없으면 보내고, 그동안은 모델이 읽을 수 있는 전부를 잡아 둔다. API가 한 번 센 이미지는 그 수로 셈한다.
- **값을 모르면 한도가 있을 때 보내지 않는다.** 한도가 없으면 보내고, 값을 모르는 요청이 몇 번이었는지 비용 옆에 적는다. 조용히 0으로 세는 길은 없다.
- **`max_tokens`가 생각까지 묶는지 문서에 없는 제공사**는 낮춰도 청구될 양이 묶이지 않는다. 그 모델이 낼 수 있는 가장 긴 답의 값을 잡아 두고, 그것이 들어가지 않으면 보내지 않는다. 지금 xAI, DeepSeek, Z.ai, Mistral, StepFun과 OpenRouter의 모델이 그렇다. 한도가 작으면 아예 나가지 않을 수 있다. 그래서 한도가 있는 세션에서 그런 모델을 고르거나 한도를 바꾸면, 요청마다 얼마를 잡고 지금 보낼 수 있는지 그 자리에서 말한다. 키로 한 번 확인하면 표의 한 줄로 풀린다. DeepSeek은 문서가 그렇게 읽히지만 한 문장으로 적혀 있지 않아 문서상 상한(384K)을 잡아 둔다.
- `usage`가 없거나 읽지 못하면 잡아 둔 값을 모두 쓴 것으로 세고, 그렇게 말한다. 표의 제공사가 쓰는 모양에서 수 하나가 빠지거나 다른 꼴이어도, 입력이 0이어도 같다. 답의 끝 뒤에 읽을 수 없는 `usage`가 다시 와도 앞의 수를 버리고 같은 쪽으로 센다. 답의 첫머리에 온 수를 믿는지는 표(`begins`)에 있고, Chat과 Mistral의 아홉 제공사는 진짜 키로 확인하기 전까지 모두 `false`다. 끊긴 답의 규칙도 같다.
- The same holds for Google: what stands in a chunk before the `finishReason` is not trusted until a real key has shown it.
- **A maker whose documents name a fee for a blocked request** (xAI: $0.05, `Maker::refusal_fee`) has a refusal counted as that fee, as a guess (what is held for a request there, the longest answer, is far more than the fee), except with 401, 402, 404, 429 and 5xx. Which status a blocked request gets is not documented. Every other refusal costs nothing. `specs/spending.qnt` has no makers and does not model this.
- OpenRouter가 크레딧을 팔 때 받는 몫은 세지 않는다. 키를 넣는 화면이 말한다.

## 직접 적은 주소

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

## 화면

모델을 고르는 자리는 제공사로 묶는다. pi에는 키가 있는 제공사만 알리므로, pi가 말한 모델 가운데 표에 있는 것이 목록이고 모델이 하나도 없는 제공사는 키가 없는 곳이다. 이름과 제공사는 표에서 온다. 안의 코드가 목록을 바꾸면 제공사가 빠지거나 키 없는 곳이 끼어들 수 있지만, 골라도 키가 없으면 열리지 않는다. 키가 없는 제공사는 맨 아래에 흐리게 모으고, 고르면 키를 넣는 화면이 열린다. 넣은 뒤에는 세션을 다시 열어야 목록에 나온다. 진짜 키로 한 번도 해 보지 않은 제공사에는 `진짜 key로 확인하기 전`이 붙는다. `doctor`는 있는 키의 제공사를 적는다.

## Considered Options

- **모두 OpenRouter로**: 프로토콜 하나와 키 하나면 된다. 대신 모든 대화가 한 회사를 더 지나고, 크레딧에 5.5%가 붙고, Claude와 Gemini의 자기 기능을 잃는다. 직접 연결할 수 없는 곳에만 쓴다.
- **23곳을 모두 직접**: 다섯째 프로토콜(Bedrock)이 들고, 두 곳은 약관이 막는다. 표의 줄 하나마다 가격과 약관을 계속 따라가야 한다.
- **번역하는 층을 두어 모두 Chat으로**: 생각과 서명을 잃고, 읽기 어려운 코드가 키 옆에 생긴다.
- **모르는 필드를 지우고 보내기**: 덜 깨진다. 대신 검사가 놓친 것이 드러나지 않는다.
- **키를 UI에서 받기**: 편하다. 대신 키가 UI와 통로를 지나고, 화면을 그리는 코드가 비밀을 다룬다. 명령으로 충분한지 본 뒤 다시 정한다.
- **키가 있는 제공사를 모두 열어 두기**: 안의 코드가 사용자가 고르지 않은 회사로 폴더의 내용을 보낼 수 있다.

## Consequences

- 앱을 만들면서 `api.openai.com` 들을 허용해 쓰던 사람은 샌드박스 안에서 더는 부를 수 없다. 시험은 승인받은 호스트 명령으로 한다. 지금 Anthropic의 API가 그렇다.
- 표는 낡는다. 가격과 모델은 버전마다 사람이 문서와 맞춘다. 표에 없는 새 모델은 쓸 수 없다. pi가 모르는 제공사(Alibaba, StepFun, Upstage, Subquadratic)의 모델은 `policy/src/makers/pi.json`에 pi의 형식으로 한 번 더 적는다. 시험이 둘을 맞춘다.
- `진짜 key로 확인하기 전`을 떼려면 그 제공사의 키로 한 번 돌려 봐야 한다. 시험은 가짜 서버까지만 본다.
- 빠른 모드와 대신 답할 모델은 Anthropic에만 있다.

## Critical path 제안

| ID | 불변식 | 깨지면 | 첫 시험 | 강화 | 필수 |
|---|---|---|---|---|---|
| CP-30 **(새로 더함, 소유자 승인 전)** | 세션의 내용은 사용자가 그 세션에서 고른 모델의 제공사에만 간다. 키는 표에 적힌 자기 제공사의 host와 경로에만 붙는다. 어느 프로토콜에서든 표에 없는 모델과 모르는 필드, 제공사가 대신 찾거나 열거나 저장하게 하는 요청은 나가지 않는다. 값을 모르는 모델은 한도가 있으면 보내지 않는다. **빈틈:** 직접 적은 주소의 서버가 스스로 하는 일, OpenRouter 계정이 강제로 켠 plugin은 막지 못한다 | 고르지 않은 회사로 코드가 나간다. 키가 다른 회사로 간다. 승인 없이 밖에 접속한다. 한도를 조용히 넘는다 | 제공사마다 표식 키를 심고 도착한 요청을 비교. 프로토콜마다 금지된 필드와 도구를 모든 자리에 넣기. 진짜 pi와 가짜 서버로 표의 모델 전부 | 프로토콜마다 본문 property, mutant 0 | M7 |

## 만드는 순서

| PR | 파일 | 시험 (모두 새것) | 심을 오류 | 함께 할 수 있나 |
|---|---|---|---|---|
| **1. 표와 길** (L). MiniMax로 둘째 제공사를 연다 | `policy/src/{makers,tunnel,cost}.rs`, `policy/src/llm/{mod,anthropic}.rs`, `proxy/src/{llm,spending}.rs`, `boundary/src/{start,secret,doctor}.rs`, `testkit` | `cp30_key_goes_to_the_host_of_another_maker`, `cp30_code_inside_reaches_a_maker_that_the_user_did_not_choose`, `cp30_tunnel_to_a_maker_is_opened`, `cp30_model_from_outside_the_table_is_sent`, `cp30_session_opens_the_maker_that_pi_names` | 연 제공사를 보지 않기. 키를 제공사로 찾지 않기. 터널에서 첫 host만 보기 | 먼저 |
| **2. 화면** (L). **만들었다** | `policy/src/makers.rs`, `core/src/{keys,status}.rs`, `boundary/src/start.rs`, `session/src/lib.rs`, TUI `pages/model`, headless, GUI `pages/chat/harness.rs` | `cp30_maker_without_a_key_looks_usable`, `cp30_change_of_maker_is_not_said`, `cp30_key_page_says_what_no_document_says` | 바꾼 자리의 글을 빼기. 없는 말을 "학습하지 않음"으로 그리기 | 1 뒤, 3~5와 함께 |
| **3. Chat** (L). **만들었다.** 아홉 제공사 | `policy/src/llm/chat.rs`, `policy/src/usage.rs`, `makers.rs`의 줄, `policy/src/makers/pi.json`, `testkit/src/anthropic.rs` | `cp30_chat_request_lets_the_maker_reach_out`, `cp30_chat_request_that_pi_sends_is_refused`, `cp26_usage_of_chat_is_read_wrong`, `cp26_thinking_outside_the_maximum_passes_the_limit` | `tools`의 `type`을 보지 않기. 이미지의 `https:`를 받기. cache token을 두 번 세기. `include_usage`를 빼기 | 1 뒤, 4, 5와 함께 |
| **4. Responses** (M). **Built.** OpenAI, xAI, Meta | `policy/src/llm/responses.rs`, `testkit/src/anthropic.rs` | `cp30_responses_request_lets_the_maker_reach_out`, `cp30_answer_is_stored_at_the_maker`, `cp30_tool_inside_the_conversation_is_not_read`, `cp26_usage_of_responses_is_read_wrong` | `store`를 쓰지 않고 보내기. `additional_tools`를 보지 않기. 긴 입력의 값을 빼기 | 3, 5와 함께 |
| **5. Google** (M). **Built** | `policy/src/llm/google.rs`, `testkit/src/anthropic.rs` | `cp30_google_request_lets_the_maker_reach_out`, `cp30_path_names_a_model_outside_the_table`, `cp26_thinking_of_google_is_left_out` | 경로의 글을 그대로 보내기. 생각 token을 빼기 | 3, 4와 함께 |
| **6. OpenRouter** (M). **Built.** Eight makers | `policy/src/{makers,llm,cost}.rs`, `policy/src/llm/chat.rs`, `testkit/src/anthropic.rs`. There is no `llm/router.rs` | `cp30_router_sends_the_conversation_to_another_company`, `cp30_router_searches_because_the_account_does`, `cp26_router_costs_more_than_the_table`, `cp30_conversation_over_a_router_goes_to_another_company` | Drop `only` or `max_price`. Keep the `provider` from inside | after 3 |
| **7. Own addresses** (M). **Built** | `policy/src/makers/own.rs`, `policy/src/{makers,cost}.rs`, `proxy/src/{llm,tunnel}.rs`, `boundary/src/{secret,start,doctor}.rs`, `core/src/{cost,keys}.rs` | `cp30_own_address_leads_into_the_local_network`, `cp30_own_server_is_added_from_inside_or_gets_the_conversation_unasked`, `cp26_own_model_without_a_price_counts_as_free` | Do not look at the resolved address. Read an empty value as 0 | after 2 and 3 |

3, 4, 5는 새 파일이 다르고 `makers.rs`와 `usage.rs`에 줄을 더할 뿐이다. 세 개를 함께 만들고 하나씩 합친다. UI 프로토콜은 바뀌지 않는다. 새 의존성은 없다. 각 PR은 자기가 더한 규칙의 시험을 `docs/critical-paths.md`와 아래 `검사`에 옮긴다.

## 검사

- 고른 제공사에만 간다: `cp30_code_inside_reaches_a_maker_that_the_user_did_not_choose`, `cp30_conversation_reaches_a_maker_before_the_user_chooses_it_or_not_after`, `cp30_session_opens_the_maker_that_pi_names`.
- 마지막으로 고른 곳에만 간다: `cp30_conversation_goes_to_the_maker_before_the_choice_while_pi_has_not_taken_it`, `cp30_request_that_is_on_its_way_goes_to_the_maker_before_the_choice`, `cp30_conversation_goes_on_with_the_maker_before_while_the_key_is_read`, `cp30_branch_goes_on_with_another_model_than_the_chosen_one`. 도는 turn은 이어지고 거부는 한 줄로 말한다: `cp30_turn_that_runs_stops_when_the_user_changes_the_maker`, `cp30_refused_request_shows_a_raw_error_or_is_sent_again`.
- 키는 자기 host와 자기 모델에만: `cp30_key_of_a_maker_goes_to_a_host_that_is_not_its_own`, `cp30_key_goes_to_the_host_of_another_maker`, `cp27_search_goes_out_with_the_key_of_another_maker`.
- 키는 고를 때 하나만 읽고, 읽지 못하면 모델이 그대로다: `cp30_choice_without_a_key_changes_the_model_or_says_nothing`, `cp30_key_that_is_none_opens_a_maker`.
- 표에 없는 모델과 남의 기능은 나가지 않는다: `cp30_model_from_outside_the_table_is_sent`, `cp30_feature_of_another_maker_is_asked_for`. 화면의 이름은 표의 것이다: `cp30_model_goes_by_the_name_of_another_one`.
- 키가 없는 제공사는 그렇게 보이고, 넣기 전에 누가 무엇을 받는지 읽는다: `cp30_maker_without_a_key_looks_usable`, `cp30_key_page_says_what_no_document_says`. 첫 모델의 키가 없으면 고를 때까지 아무 데도 보내지 않는다: `cp30_session_without_its_first_key_does_not_open_or_sends_unasked`. 하던 대화의 키가 없어지거나 저장소가 답하지 않아도 대화를 읽고, 키가 돌아오면 이어 간다: `cp30_conversation_without_its_key_does_not_open_or_sends_unasked`. 바꾼 자리에 누가 받는지 적는다: `cp30_change_of_maker_is_not_said`.
- GUI의 메뉴와 키 화면: `cp30_gui_maker_without_a_key_looks_usable`, `cp30_gui_choice_of_a_maker_without_a_key_changes_the_model`, `cp30_gui_key_page_leaves_a_part_out_or_takes_a_key`.
- 터널은 열리지 않는다: `cp30_tunnel_to_a_maker_is_opened`.
- 표의 모델이 모두 통과한다: `cp16_model_in_the_menu_sends_what_the_proxy_refuses`. 가격은 문서의 것이다: `cp26_price_is_not_the_documented_one`, `cp26_price_of_a_chat_maker_is_not_the_documented_one`.
- Chat 프로토콜: `cp30_chat_request_lets_the_maker_reach_out`, `cp30_chat_request_that_pi_sends_is_refused`, `cp30_chat_request_leaves_as_one_for_claude`, `cp30_request_target_leads_to_another_maker`, `cp30_conversation_with_a_chat_maker_breaks_off_or_is_not_counted`. 값: `cp26_chat_request_without_a_maximum_is_sent`, `cp26_thinking_outside_the_maximum_passes_the_limit`, `cp26_usage_of_chat_is_read_wrong`, `cp26_picture_costs_more_than_was_held_for_it`, `cp26_model_that_the_limit_may_block_is_chosen_without_a_word`, `cp26_count_of_chat_that_is_missing_or_in_another_form_is_taken_for_nothing`.
- Responses 프로토콜: `cp30_responses_request_that_pi_sends_is_refused`, `cp30_answer_is_stored_at_the_maker`, `cp30_responses_request_lets_the_maker_reach_out`, `cp30_tool_inside_the_conversation_is_not_read`, `cp30_conversation_with_a_responses_maker_breaks_off_or_is_stored_there`. 값: `cp26_responses_request_without_a_maximum_is_sent`, `cp26_price_of_a_responses_maker_is_not_the_documented_one`, `cp26_long_input_is_held_at_the_price_of_a_short_one`, `cp26_picture_costs_more_than_was_held_for_it_at_a_responses_maker`, `cp26_count_of_another_conversation_is_taken_for_this_one`, `cp26_usage_of_responses_is_read_wrong`, `cp26_count_of_responses_that_is_missing_or_in_another_form_is_taken_for_nothing`.
- Google protocol: `cp30_google_request_that_pi_sends_is_refused`, `cp30_google_request_lets_the_maker_reach_out`, `cp30_google_request_is_stored_at_the_maker`, `cp30_path_names_a_model_outside_the_table`, `cp30_google_request_leaves_as_one_for_claude`, `cp30_conversation_with_google_breaks_off_or_is_stored_there`. Cost: `cp26_google_request_without_a_maximum_is_sent`, `cp26_price_of_google_is_not_the_documented_one`, `cp26_picture_costs_more_than_was_held_for_it_at_google`, `cp26_count_of_another_google_conversation_is_taken_for_this_one`, `cp26_thinking_of_google_is_left_out`, `cp26_count_of_google_that_is_missing_or_in_another_form_is_taken_for_nothing`.
- OpenRouter: `cp30_router_sends_the_conversation_to_another_company`, `cp30_router_searches_because_the_account_does`, `cp30_router_finds_nobody_for_an_answer_of_that_length`, `cp30_conversation_over_a_router_goes_to_another_company`. Cost: `cp26_router_costs_more_than_the_table`.
- Own addresses: `cp30_own_server_is_read_otherwise_than_written`, `cp30_mistake_in_the_file_of_own_servers_is_not_said`, `cp30_file_of_own_servers_is_a_link_or_is_read_in_part`. Nothing goes into the local network or to another maker: `cp30_own_address_is_taken_that_leads_into_the_local_network`, `cp30_own_address_leads_into_the_local_network`, `cp30_own_model_is_named_like_another_one`, `cp30_own_server_answers_for_another_maker`, `cp30_own_server_gets_the_key_or_the_conversation_of_another`, `cp30_tunnel_to_an_own_server_is_opened`. It cannot be added from inside and stays closed before it is chosen: `cp30_own_server_is_added_from_inside_or_gets_the_conversation_unasked`. The user reads what is not known: `cp30_key_page_of_an_own_server_looks_like_that_of_a_company`. Cost: `cp26_own_price_is_less_than_what_is_written`, `cp26_own_model_without_a_price_counts_as_free`, `cp26_own_model_that_the_limit_blocks_is_chosen_without_a_word`.
- 검사 없음: 각 제공사의 API가 문서대로 하는지와 가격이 문서와 같은지. 진짜 키로만 안다.
- Not checked, needs a real key: whether `"service_tier": "default"` is billed at the standard price. OpenAI's page does not say so in words; the last event of an answer names the tier that was used and could be compared.
- Not checked, needs a real key: whether Meta counts `reasoning_tokens` in `output_tokens` or `total_tokens`. If in neither, an answer would be counted too low.
