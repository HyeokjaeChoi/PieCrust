# The agent makes an image through a request that PieCrust writes, at the company that the user chose

The agent gets a tool that turns a description into one new image file in the workspace. It works like web search ([ADR 0020](0020-web-search.md)): off at the start of each session, turned on by the user, with the keys that are already there ([ADR 0019](0019-model-makers.md)). The owner approved on 2027-01-01 that descriptions go to the chosen maker without a question for each.

**The inside decides two things: the description and one of three shapes.** The session process checks them, writes a new request to the image API of the one chosen maker, and gives the image back inside. The tool there writes the file, with the rights of the sandbox. The session process never opens a path in the workspace for this.

**Only text goes out, no picture.** Changing an existing image would send a file that the inside picks, with millions of bytes that nobody sees. It can come later with a question for each picture.

## Who makes them

Read on 2027-01-01 in the official documents. No request was sent and no key was used.

| Maker | Request that the proxy writes | Price of one image | Under a cost limit |
|---|---|---|---|
| xAI | `POST api.grok.com/v1/images/generations`: `grok-imagine-image-2.0`, `n: 1`, `quality: "low"`, `resolution: "1k"`, `response_format: "b64_json"` | $0.04, whatever the length of the prompt [x1] [x2] [x3] | Sent. $0.05 is held, the fee for a blocked description |
| OpenAI | `POST api.openai.com/v1/images/generations`: `gpt-image-2.6-flare`, `n: 1`, `quality: "medium"`, 1024 × 1024 or 1536 × 1024 either way, `output_format: "png"` | About $0.043 (square) or $0.034: $30 for a million image tokens, $5 for a million of text [o1]. The documents call the number of tokens **estimated** [o2] | **Not sent** |
| Google | `POST generativelanguage.googleapis.com/v1beta/models/gemini-nano-banana-3:generateContent`: `responseModalities: ["IMAGE"]`, `imageSize: "1K"`, `thinkingLevel: "minimal"`, `store: false`, no tools | $0.0336, and $7.50 for a million tokens of thinking [g1]. Thinking cannot be turned off [g2] and no field caps what is billed [g3] | **Not sent** |

- All three return the image **in the answer**. That is a condition: PieCrust does not open an address that an answer names.
- All three say how long they keep requests and answers: xAI 30 days [x4], OpenAI up to 30 days to watch for abuse and nothing else for this API [o3], Google 55 days to watch for abuse [g4]. Each has exceptions for law and abuse.
- The hosts and keys are those of the table of ADR 0019. No new host and no new account.

**Left out**, because the documents leave the price or the storage of the images open, or because the answer is only an address:

| Maker | Why |
|---|---|
| Meta (`muse-image-2.0`) | The price is clear ($0.01) and the image comes in the answer, but the terms say only that content is kept "as needed". It would be the first to add when they name a time |
| MiniMax (`MiniMax-H3-Image`) | No time for how long it keeps things. The prompt is rewritten by default, and that costs text tokens without a written maximum |
| Z.ai (`glm-image`), Alibaba (`qwen-image`) | The answer is only an address, kept for 30 days and 24 hours |
| Mistral | Only as a tool of agents stored at Mistral, and the image is a file there |
| OpenRouter | Price and storage are those of whichever company runs the model |
| StepFun | Its image models ended on 2026-10-10 |
| Anthropic | Its documents say that Claude makes no images |
| DeepSeek, Moonshot, Xiaomi, Upstage, Subquadratic | No image making found in the list of their documents |
| An address that the user wrote | Nothing says which images API it has |

## What the user does

- **The switch `이미지 만들기` ("make images") is beside web search** in the environment panel of both UIs. It lists the makers of the table. One without a key is dim and leads to the page that says how to enter it. The maker of the conversation is preselected if it is in the table, otherwise the first one with a key.
- It asks once when it is turned on: "에이전트가 쓴 설명이 묻지 않고 <회사>로 나가고, 그림이 이 폴더에 새 파일로 들어옵니다. 설명에는 이 폴더에서 읽은 내용이 들어갈 수 있습니다. 한 장에 약 $0.04가 듭니다." (Descriptions by the agent go to <company> without asking, and the images come into this folder as new files. A description can hold what was read in this folder. One costs about $0.04.) For OpenAI and Google it adds: "비용 한도가 있으면 만들지 않습니다." (With a cost limit, none is made.)
- The choice holds for the session, also when the maker of the conversation changes, because the user chose this company by name. The key is read at that moment and opens that maker for images only, not for the conversation.
- Headless has `--images <maker>`, for that run or for each scheduled run that was made with it.
- **In plan mode none is made.** It would change the workspace and cost money. The session process refuses it.

## What is shown

- **The list outside** is in the environment panel of both UIs, like the list of searches: time, description, company, cost, and one of `sent`, `not known whether sent`, `not sent`.
- **In the conversation** the tool is one line: path, size in pixels, and cost. It comes from inside. In the GUI the path opens the file in the files panel, where one button shows it ([ADR 0027](0027-view-of-pages-and-pictures.md)). The TUI shows the path and draws nothing.
- The model gets the path and the size, not the image. It can read the file with the tool that it has, and then the image goes to the maker of the conversation like any other image in the workspace.

## What holds

- **Rules** (`policy::images`): the body is `{"prompt", "shape"}` and nothing else. The prompt is 1 to 2,000 characters on one line, cleaned and counted like the words of a search; characters that do not show are refused. The shape is square, wide or tall. Model, quality, size, number and storage are constants. Fields that make the maker store, upload or fetch (`storage_options`, `output`, `deferred`, `tools`) are never written; for Google, `store: false` always is.
- **Numbers**: one at a time and 30 in a session. The list is in the folder of the session, so a reopened session goes on counting. If it cannot be read, no image is made.
- **Order**, as for a search: on, number left, not planning, price held, API reached, list written to disk, still on, sent.
- **Cost** ([ADR 0015](0015-cost-limit.md)): an estimate is no upper bound. So a maker whose documents give none gets no request while there is a limit, and the agent and the user are told why and who could do it. Without a limit the number of the table is held and replaced by `usage`. Tokens of a kind that has no written price count at the highest price of the model. Without a readable `usage` the request is added to those of unknown price that the cost panel counts. At xAI the price of the table counts, or `cost_in_usd_ticks` if that is more.
- An answer that was cut off, came too late or was blocked by the maker counts as paid. It is never sent again by itself.
- **The answer**: at most 3 minutes and 16 MiB, and one image of at most 10 MiB. Its first bytes must be those of a PNG, JPEG or WebP. Nothing outside decodes it. Any text beside it, and images of the thinking, are dropped.
- **The file**: the tool checks before it asks that the folder exists and the name is free, so that nobody pays for an image that has no place. It only makes a new file and never replaces one. The ending comes from the kind of the image.

## The most that a hostile prompt or repository can cause

While the switch is on, in one session:

- 30 descriptions of 2,000 characters go to the chosen company, with any secret of the workspace in them. They go nowhere else. The list shows each one. Nothing looks for secrets, for the reason in ADR 0020.
- 30 images are paid for: $1.20 at xAI, or $1.50 if all are blocked, about $1.30 at OpenAI, and at Google about $1 and thinking without a written maximum.
- Descriptions that break the rules of the maker go out under the user's key. **The maker may act against the account.** The page that turns it on says so.
- Up to 300 MiB of new files come into the workspace. Code inside can do that anyway.

It cannot turn the switch on, choose the company, send a file, reach another host, get the key, or write where the sandbox cannot.

## Considered Options

- **The image tool inside the request of the conversation** (OpenAI, xAI): the maker's model would decide how many, at what price and with which words, and we would see it only in the answer. It would work with two makers only. Server tools stay refused.
- **An MCP server**: works today without any of this, and stays possible. It needs another account or a key inside, and no cost limit sees it.
- **Ask for each image**: becomes a habit, as with searches. Number, price and list bound it.
- **Hold many times the estimate, so that OpenAI works under a limit**: a guess that looks like a promise. If the documents name a maximum, one line of the table changes.
- **The cheapest maker by itself**: the user would not have chosen who gets the words.
- **Let the inside choose quality and size**: more prices to get wrong. 1K is enough for icons, pictures in a page and drafts.

## Questions, with the answer taken

| Question | Answer |
|---|---|
| Does this open a new way out for text, with an existing key? | Yes, as web search does, with the limits above. The owner approved it on 2027-01-01 |
| Which quality at xAI, when `medium` has no price in the documents? | `low`. It is also what xAI itself takes for a new image |
| Transparent background, several variants, SVG, editing? | Not in the first version |
| Show the image to the model at once? | No. It costs tokens each time, and reading the file does the same when it is needed |
| Google in the first step? | No. It has a form of its own. Step 3 |

## Proposed critical path

| ID | Invariant | If it breaks | First test | Hardening | Required |
|---|---|---|---|---|---|
| CP-35 **(new, not yet approved by the owner)** | An image is made only while the user has turned it on in that session, only at the company named there, and not in plan mode. The inside decides only the description and one of three shapes. Every description that left is listed outside. No picture leaves. The number and the cost limit hold, and a maker without a written upper bound gets nothing under a limit. The file is written with the rights of the sandbox. **Gap:** a secret in a description is not stopped, and the switch says so | Content of the folder leaves unnoticed. Money is spent past the limit | Before turning on, after turning off, another field, a long text. Compare what arrived at a fake API with the list | Property on the description, no missed mutant | M7 |

## As built

Built in one piece of work, in this order: the rules and the way for xAI and OpenAI, the switch, the list and the tool, then Google. No new dependency. What the documents did not decide, or what the code made different:

- What a switch and its list need is the same for a search and for an image. It is in `policy/src/switched.rs` and `proxy/src/switched.rs`, and both use it.
- **A refusal counts as paid** when the status is from 400 to 499 and not 401, 402, 404 or 429, because it may be a blocked description and no document says that one is free. xAI says that it charges for them. A redirect, a status that no document names, and an answer that is late or cut count as paid too. 401, 402, 404, 429 and all errors of the server cost nothing.
- **A blocked description can cost more than an image.** xAI names a fee of $0.05 for a request that breaks its rules before anything is made. Its documents say so of another API, and do not say that this one is free of it. So $0.05 is held for each request there, and counted when no answer says what it cost, or when an answer without an image says less.
- The number of tokens of OpenAI stands in its table in the row of `GPT-Image-2.6`. There is no row for `flare`.
- The price of all three makers is from their documents only. Nobody has tried one with a real key, so all three have `tried: false` as in ADR 0019, and the question of the switch says so.
- When the user changes from one company to another, nobody gets a description until the key of the new one is read.
- The tool looks for room before it asks by writing an empty file beside the place and removing it. A name counts as taken if a file of any kind of image, or a link, has it. If a file with the name comes while the image is made, the image is lost and the file stays.
- `--max-cost` with OpenAI or Google makes no image. Headless says so before the run begins.

## Tests

- Only the user turns it on, for one process of a session: `cp35_code_inside_turns_the_images_on`, `cp35_image_is_asked_for_before_the_user_turns_it_on`, `cp35_image_is_made_without_the_switch_or_while_the_session_plans`, `cp35_next_session_makes_images_by_itself`, `cp35_next_session_makes_images_by_itself_or_forgets_their_number`. Only after all the words about it were seen: `cp35_images_are_on_without_the_users_word_or_all_that_it_means`, `cp35_gui_images_are_on_without_the_users_word_or_all_that_it_means`, `cp35_gui_question_about_the_images_stays_when_it_means_nothing`, `cp35_gui_images_cannot_be_turned_off_or_say_on_too_early`, `cp35_headless_run_makes_images_unasked_or_does_not_say_who_gets_the_description`, `cp35_headless_run_goes_on_without_the_images_or_with_another_company`.
- Only the company that the user has read gets the words: `cp35_switch_names_another_company_than_the_one_that_gets_the_words`, `cp35_switch_offers_a_company_that_is_not_the_one_of_its_name`, `cp35_choice_turns_on_another_company_than_the_marked_one`, `cp35_yes_goes_to_a_company_whose_words_were_not_on_the_screen`, `cp35_gui_choice_turns_on_another_company_than_the_marked_one`, `cp35_gui_yes_goes_to_a_company_whose_words_were_not_on_the_screen`, `cp35_key_of_the_images_goes_to_another_host_or_opens_the_conversation`, `cp35_image_is_asked_for_after_the_user_has_changed_something`.
- Not in plan mode: `cp35_image_is_made_in_plan_mode`.
- The inside decides only the description and the shape: `cp35_more_than_the_description_leaves`, `cp35_any_description_changes_the_request_or_leaves_unseen`, `cp35_google_request_lets_the_maker_reach_out_or_store`, `cp35_request_without_the_token_makes_an_image`.
- Listed before it is sent, and counted: `cp35_description_leaves_before_it_is_in_the_list`, `cp35_images_go_on_past_their_number`, `cp35_list_says_that_an_image_did_not_leave_or_what_it_did_not_cost`, `cp15_ui_hides_something_that_is_open`.
- Cost: `cp26_image_without_an_upper_bound_is_sent_under_a_limit`, `cp26_cost_of_an_image_is_left_out_or_too_low`, `cp26_answer_without_an_image_counts_less_than_the_fee`, `cp26_thinking_of_an_image_is_left_out`, `cp26_image_is_not_counted_where_it_is_made`, `cp26_image_that_was_cut_off_costs_nothing`, `cp26_image_that_nobody_waits_for_costs_nothing`.
- The answer: `cp35_answer_names_an_address_that_is_opened`, `cp35_answer_that_is_no_image_comes_inside`, `cp35_drawing_of_a_thought_is_taken_for_the_image`, `cp35_blocked_description_is_not_told_as_what_it_is`. Why nothing left: `cp35_agent_does_not_hear_why_no_description_leaves`.
- The file: `cp35_image_replaces_a_file_or_is_paid_without_a_place`, `cp35_image_is_written_outside_the_workspace`, `cp35_gui_made_image_does_not_open_its_file`, and `packages/pi-extension/test/image.test.ts`.
- No test: whether the makers do what their documents say: the price of a blocked image, the real number of tokens, and whether `responseModalities: ["IMAGE"]` works with thinking. Only paid requests can show it.

## Sources

All opened on 2027-01-01.

- xAI: [x1](https://docs.grok.com/developers/pricing.md), [x2](https://docs.grok.com/developers/migration/imagine-image-quality-nov-2.md) ($0.04 for 1K at `low`), [x3](https://docs.grok.com/developers/model-capabilities/imagine.md), [x4](https://docs.grok.com/developers/faq/security.md), [fields](https://docs.grok.com/developers/rest-api-reference/inference/images.md), [quality](https://docs.grok.com/developers/model-capabilities/images/generation.md)
- OpenAI: [o1](https://developers.openai.com/api/docs/pricing.md), [o2](https://developers.openai.com/api/docs/guides/image-generation.md), [o3](https://developers.openai.com/api/docs/guides/your-data.md), [fields](https://developers.openai.com/api/reference/resources/images/methods/generate.md)
- Google: [g1](https://aistudio.google.com/docs/pricing.md), [g2](https://aistudio.google.com/docs/image-generation.md?generate-content=true), [g3](https://aistudio.google.com/docs/thinking.md), [g4](https://aistudio.google.com/docs/usage-policies.md), [fields](https://aistudio.google.com/api-reference/generate-content/generate-content.md)
- Left out: Meta [price](https://dev.meta.ai/docs/pricing-rate-limits.md), [guide](https://dev.meta.ai/docs/muse-image.md), [terms](https://dev.meta.ai/legal/terms-of-service) (4.4); MiniMax [request](https://platform.minimax.io/docs/api-reference/image-generation-h3-generations.md), [price](https://platform.minimax.io/docs/pricing/overview.md), [privacy](https://platform.minimax.io/protocol/privacy-policy); [Z.ai](https://docs.z.ai/api-reference/image/generate-image.md); [Alibaba](https://www.alibabacloud.com/help/en/model-studio/qwen-image-api); [Mistral](https://docs.mistral.ai/studio/agents/agent-tools/image-generation.md); [OpenRouter](https://openrouter.ai/docs/guides/overview/multimodal/image-generation.md); [StepFun](https://platform.stepfun.ai/docs/en/announcements/image-model-retirement.md); [Anthropic](https://platform.claude.com/docs/en/build-with-claude/vision.md)
- Lists of documents without image making: [Moonshot](https://platform.kimi.ai/docs/llms.txt), [Xiaomi](https://mimo.mi.com/llms.txt), [Upstage](https://console.upstage.ai/llms.txt), [Subquadratic](https://docs.subq.ai/llms.txt), [DeepSeek](https://api-docs.deepseek.com/sitemap.xml)
