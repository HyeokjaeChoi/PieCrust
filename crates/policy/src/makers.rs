//! The companies whose models a session can use, and where the key of each one goes (ADR 0019).
//!
//! What decides where a request and a key go is a constant here. The sandbox names a maker in the
//! path of its request, and that name is only looked up. Whether the user has chosen a model of it
//! in this session is for the proxy to know.
//!
//! ```
//! use piecrust_policy::makers;
//!
//! let maker = makers::of("MiniMax-M4").ok_or("not in the table")?;
//! assert_eq!((maker.id, maker.host), ("minimax", "api.minimax.io"));
//! assert_eq!(maker.account(), "minimax-api-key");
//! // Its key never goes with a model of another maker.
//! assert!(maker.model("claude-opus-5-5").is_none());
//! # Ok::<(), &str>(())
//! ```

pub mod own;

use crate::cost::{MODELS, Model, Price, model, price};
use crate::domain::Host;

pub use own::Own;

/// What the documents call a million tokens may be a little more.
const MILLION: u64 = 1 << 20;

/// What the proxy answers to a request for another maker than the chosen one, before the name of
/// that. It is for the agent: the user reads a line of its own.
pub const NOT_CHOSEN: &str =
    "PieCrust refused this request: the user's present choice is no model of";

/// A company that makes models, and its API.
#[derive(Debug, PartialEq, Eq)]
pub struct Maker {
    /// As pi names it, also in the path of a request.
    pub id: &'static str,
    /// For the user.
    pub name: &'static str,
    /// What the user reads before the name of each of its models.
    pub family: &'static str,
    /// The only host that gets the key. `docs/evidence/m7-model-makers.md` has two sources of the
    /// maker's own for each.
    pub host: &'static str,
    /// Where the same API answers too. No tunnel leads there either.
    pub others: &'static [&'static str],
    /// The one request target. Where it has [`MODEL`], the policy writes the id of a model.
    pub target: &'static str,
    /// The header of the key, and what comes before the key in it.
    pub key: (&'static str, &'static str),
    pub way: Way,
    pub models: &'static [Model],
    /// Whether anybody has used it with a real key. Every list says so until then.
    pub tried: bool,
    /// Set for a server that the user has written down, which is no company of this table.
    pub own: Option<Own>,
    pub terms: Terms,
    /// In millionths of a dollar, what it takes for a request that its rules block, where its
    /// documents name such a fee.
    pub refusal_fee: Option<u64>,
}

/// What kind of API a maker has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// The Messages API of Anthropic.
    Messages {
        /// `anthropic-beta` values that pi sends to it.
        betas: &'static [&'static str],
        /// The first event of an answer already says what was read. Otherwise only the last one
        /// counts.
        begins: bool,
    },
    /// Chat Completions of OpenAI, with the field that bounds the answer.
    Chat {
        maximum: &'static str,
        /// Whether an early usage chunk before `finish_reason` already says what was read.
        begins: bool,
    },
    /// Mistral's own form of it. pi asks for it at another place.
    Mistral {
        /// Whether an early usage chunk before `finish_reason` already says what was read.
        begins: bool,
    },
    /// The Responses API of OpenAI.
    Responses,
    /// `generateContent` of Google, where the model stands in the path.
    Google,
}

/// The place of the model in a request target.
pub(crate) const MODEL: &str = "{model}";

impl Way {
    /// What pi asks for behind the name of the maker.
    pub fn target(&self) -> &'static str {
        match self {
            Self::Messages { .. } => crate::llm::TARGET,
            Self::Chat { .. } => "/chat/completions",
            Self::Mistral { .. } => "/v1/chat/completions",
            Self::Responses => "/responses",
            Self::Google => "/models/{model}:streamGenerateContent?alt=sse",
        }
    }

    /// The model that this target names, and nothing if pi does not ask such an API for that. Most
    /// have it in the body, and then it is empty here.
    pub(crate) fn asked<'a>(&self, target: &'a str) -> Option<&'a str> {
        let known = self.target();
        match known.split_once(MODEL) {
            Some((start, end)) => target.strip_prefix(start)?.strip_suffix(end),
            None => (target == known).then_some(""),
        }
    }

    /// The header in which pi sends its key, which is the token of the session, and what stands
    /// before it.
    pub fn key_from_pi(&self) -> (&'static str, &'static str) {
        match self {
            Self::Messages { .. } => ANTHROPIC.key,
            Self::Chat { .. } | Self::Mistral { .. } | Self::Responses => BEARER,
            Self::Google => GOOGLE.key,
        }
    }

    /// The field that bounds the answer.
    pub fn maximum(&self) -> &'static str {
        match self {
            Self::Chat { maximum, .. } => maximum,
            Self::Messages { .. } | Self::Mistral { .. } => "max_tokens",
            Self::Responses => "max_output_tokens",
            Self::Google => "maxOutputTokens",
        }
    }

    /// Whether an early usage event or chunk already says what was read.
    pub fn begins(&self) -> bool {
        match *self {
            Self::Messages { begins, .. }
            | Self::Chat { begins, .. }
            | Self::Mistral { begins } => begins,
            Self::Responses | Self::Google => false,
        }
    }

    /// The field that has the conversation.
    pub(crate) fn conversation(&self) -> &'static str {
        match self {
            Self::Messages { .. } | Self::Chat { .. } | Self::Mistral { .. } => "messages",
            Self::Responses => "input",
            Self::Google => "contents",
        }
    }

    /// Whether such an API keeps the conversation unless a request says that it must not.
    pub(crate) fn keeps(&self) -> bool {
        match self {
            Self::Responses | Self::Google => true,
            Self::Messages { .. } | Self::Chat { .. } | Self::Mistral { .. } => false,
        }
    }
}

const CHAT: Way = Way::Chat {
    maximum: "max_tokens",
    begins: false,
};
const NEWER_CHAT: Way = Way::Chat {
    maximum: "max_completion_tokens",
    begins: false,
};
const BEARER: (&str, &str) = ("authorization", "Bearer ");

/// What the documents of a maker say about what it gets from a user, in the words for the user.
/// `None` is what was not found there, and a user must not read it as a promise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    /// In which country it is worked on and kept.
    pub place: Option<&'static str>,
    pub kept: Option<&'static str>,
    /// Whether models learn from it.
    pub training: Option<&'static str>,
    /// What somebody who writes programs could do without knowing that it is not allowed.
    pub limits: Option<&'static str>,
    /// The documents, and the day they were read.
    pub sources: &'static [&'static str],
    pub read: &'static str,
}

impl Terms {
    /// Those of a server that nobody has any documents of.
    const NONE: Self = Self {
        place: None,
        kept: None,
        training: None,
        limits: None,
        sources: &[],
        read: "",
    };
}

pub static ANTHROPIC: Maker = Maker {
    id: "anthropic",
    name: "Anthropic",
    family: "Claude ",
    host: "api.anthropic.com",
    others: &[],
    target: "/v1/messages?beta=true",
    key: ("x-api-key", ""),
    way: Way::Messages {
        betas: &crate::llm::BETAS,
        begins: true,
    },
    models: &MODELS,
    tried: true,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: Some("보관은 미국, 처리는 여러 나라"),
        kept: Some(
            "30일 안에 지움. Fable과 Mythos, Opus 5.6은 적어도 30일 둠. 사용 정책에 걸린 것은 2년까지, \
             그 점수는 7년까지 둠. 법이 요구하면 더 둘 수 있음",
        ),
        training: Some("쓰지 않음"),
        limits: Some("경쟁하는 제품을 만들거나 경쟁하는 모델을 학습시키는 데 쓸 수 없음"),
        sources: &[
            "platform.claude.com/docs/en/manage-claude/data-residency",
            "privacy.claude.com/en/articles/7996866",
            "support.claude.com/en/articles/15425695",
            "www.anthropic.com/legal/commercial-terms",
        ],
        read: "2026-12-27",
    },
};

/// Writing into its cache costs as much as other input. It counts what the model thinks as output,
/// within `max_tokens`. Its first event counts no input. How many tokens an image has it only says
/// roughly.
pub static MINIMAX: Maker = Maker {
    id: "minimax",
    name: "MiniMax",
    family: "",
    host: "api.minimax.io",
    others: &["api-us.minimax.io"],
    target: "/anthropic/v1/messages?beta=true",
    key: BEARER,
    way: Way::Messages {
        betas: &[],
        begins: false,
    },
    models: &[
        Model {
            image: None,
            window: MILLION,
            ..model("MiniMax-M4", "MiniMax M4", price(800, 800, 50, 3_100))
        },
        Model {
            image: None,
            window: MILLION,
            ..model(
                "MiniMax-M3.1-Flash",
                "MiniMax M3.1 Flash",
                price(150, 150, 15, 600),
            )
        },
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: Some(
            "보관은 미국. 처리를 다른 회사에 맡길 수 있고, 어느 나라에서 하는지는 문서에서 찾지 못함. \
             회사는 싱가포르",
        ),
        kept: Some("기간이 적혀 있지 않음. 필요한 동안 둔다고 함"),
        training: Some("넣은 것과 답을 서비스를 만들고 고치는 데 쓸 수 있다고 함"),
        limits: Some("답을 다른 AI 모델을 고치는 데 쓸 수 없음"),
        sources: &[
            "platform.minimax.io/protocol/privacy-policy",
            "platform.minimax.io/protocol/terms-of-service",
        ],
        read: "2026-12-26",
    },
};

/// The prices are those of its worldwide host at the usual speed, for which every request asks.
/// Without `ttl` a write into its cache is for half an hour. An image has at most 30,000
/// parts there, and for each of them it counts 1.2 tokens.
pub static OPENAI: Maker = Maker {
    id: "openai",
    name: "OpenAI",
    family: "",
    host: "api.openai.com",
    others: &[],
    target: "/v1/responses",
    key: BEARER,
    way: Way::Responses,
    models: &[
        Model {
            long: Some((272_000, price(16_000, 20_000, 800, 60_000))),
            ..openai(
                "gpt-6.3-astra",
                "GPT-6.3 Astra",
                price(8_000, 10_000, 400, 40_000),
            )
        },
        Model {
            long: Some((272_000, price(4_000, 5_000, 200, 15_000))),
            ..openai(
                "gpt-6.2-sol",
                "GPT-6.2 Sol",
                price(2_000, 2_500, 100, 10_000),
            )
        },
        Model {
            long: Some((272_000, price(2_000, 2_500, 100, 7_500))),
            ..openai(
                "gpt-6.1-terra",
                "GPT-6.1 Terra",
                price(1_000, 1_250, 50, 5_000),
            )
        },
        Model {
            long: Some((272_000, price(200, 250, 20, 750))),
            ..openai("gpt-6-luna", "GPT-6 Luna", price(100, 125, 10, 500))
        },
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: None,
        kept: Some("남용을 살피려고 30일까지. 법이나 안전 때문에 더 둘 수 있음"),
        training: Some("동의하지 않으면 쓰지 않음"),
        limits: Some("답을 경쟁하는 AI 모델을 만드는 데 쓸 수 없음"),
        sources: &[
            "developers.openai.com/api/docs/guides/your-data",
            "openai.com/policies/services-agreement",
        ],
        read: "2026-12-26",
    },
};

const fn openai(id: &'static str, name: &'static str, price: Price) -> Model {
    Model {
        // The documentation says how many parts one can have, and not what a part is for these models.
        image: None,
        window: 1_050_000,
        ..model(id, name, price)
    }
}

/// It calls itself SpaceXSI in its documents. `max_output_tokens` bounds what one sees of the answer,
/// and not what the model thinks, and there is no longest answer but the window. The host is the
/// worldwide one: that of the US costs a tenth more.
pub static XAI: Maker = Maker {
    id: "xai",
    name: "xAI",
    family: "",
    host: "api.grok.com",
    others: &["api.x.ai"],
    target: "/v1/responses",
    key: BEARER,
    way: Way::Responses,
    models: &[Model {
        image: None,
        window: 1 << 19,
        longest: 1 << 19,
        long: Some((199_999, price(4_000, 4_000, 1_000, 12_000))),
        ..model("grok-4.7", "Grok 4.7", price(2_000, 2_000, 500, 6_000))
    }],
    tried: false,
    own: None,
    // $0.05, of docs.grok.com/developers/pricing, read on 2027-01-02.
    refusal_fee: Some(50_000),
    terms: Terms {
        place: Some("처리하는 곳을 정하지 않음. 요청마다 다를 수 있음"),
        kept: Some("30일"),
        training: Some("허락하지 않으면 쓰지 않음"),
        limits: Some(
            "답을 AI 모델을 학습시키는 데 쓸 수 없음. 경쟁하는 제품을 만드는 데도 쓸 수 없음",
        ),
        sources: &[
            "docs.grok.com/developers/faq/security",
            "x.ai/legal/terms-of-service-enterprise",
            "x.ai/legal/acceptable-use-policy",
        ],
        read: "2026-12-26",
    },
};

/// The models whose name ends with `-contributor` learned from what they got. They are gone from this
/// API, and were never here.
pub static META: Maker = Maker {
    id: "meta",
    name: "Meta",
    family: "",
    host: "api.meta.ai",
    others: &[],
    target: "/v1/responses",
    key: BEARER,
    way: Way::Responses,
    models: &[
        Model {
            image: None,
            window: MILLION,
            ..model(
                "muse-spark-1.3",
                "Muse Spark 1.3",
                price(1_250, 1_250, 150, 4_250),
            )
        },
        Model {
            image: None,
            window: MILLION,
            ..model("muse-ember-1.1", "Muse Ember 1.1", price(70, 70, 2, 350))
        },
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: None,
        kept: Some("기간이 적혀 있지 않음. 서비스와 안전에 필요한 동안 둔다고 함"),
        training: Some("쓰지 않음"),
        limits: Some(
            "답을 경쟁하는 모델이나 제품을 만드는 데 쓸 수 없음. 모델마다 쓸 수 있는 나라가 다름",
        ),
        sources: &[
            "dev.meta.ai/legal/terms-of-service",
            "dev.meta.ai/legal/geographic-use-policy",
        ],
        read: "2026-12-26",
    },
};

/// Writing to the cache costs a quarter more from 2027-01-12 on, and is counted so already.
pub static GOOGLE: Maker = Maker {
    id: "google",
    name: "Google",
    family: "",
    host: "generativelanguage.googleapis.com",
    others: &[],
    target: "/v1beta/models/{model}:streamGenerateContent?alt=sse",
    key: ("x-goog-api-key", ""),
    way: Way::Google,
    models: &[
        google(
            "gemini-4-carbon",
            "Gemini Carbon",
            price(4_000, 5_000, 200, 20_000),
        ),
        google(
            "gemini-4-neon",
            "Gemini Neon",
            price(3_000, 3_750, 150, 15_000),
        ),
        google(
            "gemini-4-hydrogen",
            "Gemini Hydrogen",
            price(1_500, 1_875, 75, 7_500),
        ),
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: Some(
            "처리하는 곳은 적혀 있지 않음. 기록은 Google의 시설이 있는 어느 나라에든 잠시 둘 수 있다고 함",
        ),
        kept: Some("남용을 살피려고 55일. 법이 요구하면 내놓을 수 있음"),
        training: Some(
            "돈을 내는 요청은 쓰지 않음. 무료 몫과 Contributor Tier의 것은 쓰고 사람이 읽을 수 있음",
        ),
        limits: Some(
            "경쟁하는 모델을 만드는 데 쓸 수 없음. 일이나 사업에만, 18세 이상, 되는 나라에서만",
        ),
        sources: &[
            "aistudio.google.com/docs/terms",
            "aistudio.google.com/docs/usage-policies",
            "aistudio.google.com/docs/logs-policy",
            "aistudio.google.com/docs/available-regions",
        ],
        read: "2026-12-26",
    },
};

const fn google(id: &'static str, name: &'static str, price: Price) -> Model {
    Model {
        // More than the 2,240 of the highest resolution. None can be asked for here, and then the
        // documentation has 1,120 (aistudio.google.com/docs/media-resolution).
        image: Some(2_500),
        window: MILLION,
        ..model(id, name, price)
    }
}

/// These are the prices of the busy hours. At other times it takes half of them. That `max_tokens`
/// bounds the thinking too is how its documents read, but no sentence says so alone and no real key
/// has checked it yet. So the documented 384K ceiling (defaults: 8K non-thinking, 64K thinking, up
/// to 128K at `reasoning_effort: "max"`) is held for each request until then.
pub static DEEPSEEK: Maker = Maker {
    id: "deepseek",
    name: "DeepSeek",
    family: "",
    host: "api.deepseek.com",
    others: &[],
    target: "/chat/completions",
    key: BEARER,
    way: CHAT,
    models: &[
        Model {
            image: Some(1_200),
            window: MILLION,
            longest: 393_216,
            ..model(
                "deepseek-flash",
                "DeepSeek Flash",
                price(300, 300, 6, 1_200),
            )
        },
        Model {
            image: Some(0),
            window: MILLION,
            longest: 393_216,
            ..model(
                "deepseek-v4-pro",
                "DeepSeek V4 Pro",
                price(1_320, 1_320, 44, 3_960),
            )
        },
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: Some("처리와 보관은 중국"),
        kept: None,
        training: Some(
            "넣은 것과 답을 모델을 고치는 데 쓸 수 있음. 앱에는 끄는 설정이 있으나 API에 대한 말은 찾지 못함",
        ),
        limits: None,
        sources: &[
            "cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html",
            "cdn.deepseek.com/policies/en-US/deepseek-open-platform-terms-of-service.html",
        ],
        read: "2026-12-26",
    },
};

/// Its documents do not say how many tokens an image has at the most, so one counts as a whole
/// window here and wherever that is so.
pub static MOONSHOT: Maker = Maker {
    id: "moonshotai",
    name: "Moonshot AI",
    family: "",
    host: "api.moonshot.ai",
    others: &["api.moonshot.cn"],
    target: "/v1/chat/completions",
    key: BEARER,
    way: CHAT,
    models: &[
        Model {
            image: None,
            window: MILLION,
            ..model(
                "kimi-k3.1-pro",
                "Kimi K3.1 Pro",
                price(2_000, 2_000, 200, 10_000),
            )
        },
        Model {
            image: None,
            window: MILLION,
            ..model("kimi-k3", "Kimi K3", price(3_000, 3_000, 300, 15_000))
        },
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: Some("사는 나라 밖의 서버일 수 있다고만 함"),
        kept: Some("기간이 적혀 있지 않음. 필요한 동안 둔다고 함"),
        training: Some(
            "넣은 것과 답을 모델을 학습시키는 데도 쓴다고 함. 싫으면 연락해서 거부해야 함",
        ),
        limits: Some("허락 없이 경쟁하는 제품이나 모델을 만드는 데 쓸 수 없음"),
        sources: &[
            "platform.kimi.ai/docs/agreement/modeluse",
            "platform.kimi.ai/docs/agreement/userprivacy",
        ],
        read: "2026-12-26",
    },
};

/// Not the address of its Coding Plan, which pi has: that is for the tools that it names.
pub static ZAI: Maker = Maker {
    id: "zai",
    name: "Z.ai",
    family: "",
    host: "api.z.ai",
    others: &[],
    target: "/api/paas/v4/chat/completions",
    key: BEARER,
    way: CHAT,
    models: &[
        Model {
            image: None,
            window: MILLION,
            longest: 131_072,
            ..model("glm-5.4", "GLM-5.4", price(1_400, 1_400, 260, 4_400))
        },
        Model {
            image: None,
            window: MILLION,
            longest: 131_072,
            ..model("glm-5.3-flash", "GLM-5.3 Flash", price(150, 150, 30, 500))
        },
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: Some("처리는 보통 싱가포르. 다른 나라의 계열사나 맡긴 회사로 갈 수 있음"),
        kept: Some("기간이 적혀 있지 않음. API를 제공하고 남용을 살피는 데 필요한 동안 둔다고 함"),
        training: Some(
            "사업자가 API에 넣은 것은 쓰지 않음. 남용을 막고 안전을 지키는 데 필요한 것은 예외",
        ),
        limits: Some(
            "답을 다른 모델을 만들거나 학습시키는 데 쓸 수 없음. 경쟁하는 기술을 만드는 데도 쓸 수 없음",
        ),
        sources: &[
            "docs.z.ai/legal-agreement/privacy-policy",
            "docs.z.ai/legal-agreement/terms-of-use",
        ],
        read: "2026-12-26",
    },
};

/// Its price for reading from the cache could not be read, so that costs as much as other input.
pub static ALIBABA: Maker = Maker {
    id: "alibaba",
    name: "Alibaba Cloud",
    family: "",
    host: "dashscope-intl.aliyuncs.com",
    others: &[
        "dashscope.aliyuncs.com",
        "dashscope-us.aliyuncs.com",
        "cn-hongkong.dashscope.aliyuncs.com",
    ],
    target: "/compatible-mode/v1/chat/completions",
    key: BEARER,
    way: NEWER_CHAT,
    models: &[
        Model {
            image: None,
            window: MILLION,
            ..model("qwen4-max", "Qwen4 Max", price(1_500, 1_500, 1_500, 4_500))
        },
        Model {
            image: Some(17_000),
            window: MILLION,
            ..model("qwen3.8-flash", "Qwen3.8 Flash", price(150, 150, 150, 470))
        },
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: Some(
            "보관은 싱가포르, 처리는 여러 나라. 작업 공간의 범위가 Global이면 중국 본토도 들어감",
        ),
        kept: Some("부른 기록을 둔다고 함. 기간은 찾지 못함"),
        training: Some("쓰지 않음"),
        limits: None,
        sources: &[
            "www.alibabacloud.com/help/en/model-studio/privacy-notice",
            "www.alibabacloud.com/help/en/model-studio/singapore-regional-access-information",
        ],
        read: "2026-12-26",
    },
};

pub static MISTRAL: Maker = Maker {
    id: "mistral",
    name: "Mistral AI",
    family: "",
    host: "api.mistral.ai",
    others: &["api.eu.mistral.ai", "api.us.mistral.ai"],
    target: "/v1/chat/completions",
    key: BEARER,
    way: Way::Mistral { begins: false },
    models: &[Model {
        image: None,
        window: MILLION,
        longest: 262_144,
        ..model(
            "mistral-large-4",
            "Mistral Large 4",
            price(700, 700, 70, 2_100),
        )
    }],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: None,
        kept: None,
        training: Some(
            "학습이 꺼진 채 시작하는 상품은 동의해야 쓰고, 켜진 채 시작하는 상품은 꺼야 쓰지 않음. API가 어느 쪽인지는 찾지 못함. Labs와 Preview 모델과 보낸 의견은 예외",
        ),
        limits: None,
        sources: &["legal.mistral.ai/terms/commercial-terms-of-service"],
        read: "2026-12-26",
    },
};

/// An image has at most 8,192 tokens by its documents, "for reference".
pub static XIAOMI: Maker = Maker {
    id: "xiaomi",
    name: "Xiaomi",
    family: "",
    host: "api.xiaomimimo.com",
    others: &[],
    target: "/v1/chat/completions",
    key: BEARER,
    way: NEWER_CHAT,
    models: &[
        Model {
            image: None,
            window: MILLION,
            ..model("mimo-v2.6-pro", "MiMo V2.6 Pro", price(435, 435, 4, 870))
        },
        Model {
            image: None,
            window: MILLION,
            ..model(
                "mimo-v2.6-flash",
                "MiMo V2.6 Flash",
                price(140, 140, 3, 280),
            )
        },
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: Some("보관은 유럽과 싱가포르. 처리하는 곳은 찾지 못함. 회사는 싱가포르"),
        kept: Some("서비스가 끝나거나 요청하면 지운다고 함. 기간은 적혀 있지 않음"),
        training: None,
        limits: None,
        sources: &["mimo.mi.com/docs/en-US/quick-start/terms/user-agreement"],
        read: "2026-12-26",
    },
};

pub static STEPFUN: Maker = Maker {
    id: "stepfun",
    name: "StepFun",
    family: "",
    host: "api.stepfun.ai",
    others: &["api.stepfun.com"],
    target: "/v1/chat/completions",
    key: BEARER,
    way: CHAT,
    models: &[
        Model {
            image: None,
            window: MILLION,
            longest: 65_536,
            ..model("step-5", "Step 5", price(1_000, 1_000, 100, 2_700))
        },
        Model {
            image: None,
            window: 262_144,
            longest: 262_144,
            ..model(
                "step-3.7-flash",
                "Step 3.7 Flash",
                price(200, 200, 40, 1_150),
            )
        },
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: Some("서버는 미국. 다른 나라의 계열사나 맡긴 회사로 갈 수 있음. 회사는 홍콩"),
        kept: Some("기간이 적혀 있지 않음. 필요한 동안 둔다고 함"),
        training: Some(
            "넣은 것과 답을 서비스를 만들고 고치는 데 쓸 수 있고, 어떤 프로그램에서는 모델을 학습시키는 데도 쓴다고 함",
        ),
        limits: Some("답을 허락 없이 AI 모델을 학습시키는 데 쓸 수 없음"),
        sources: &[
            "platform.stepfun.ai/docs/en/agreement/userprivacy",
            "platform.stepfun.ai/docs/en/agreement/userservice",
        ],
        read: "2026-12-26",
    },
};

/// The list price. `solar-pro-4-contributor` is cheaper because the maker learns from what it gets,
/// so it is not here.
pub static UPSTAGE: Maker = Maker {
    id: "upstage",
    name: "Upstage",
    family: "",
    host: "api.upstage.ai",
    others: &[],
    target: "/v1/chat/completions",
    key: BEARER,
    way: CHAT,
    models: &[Model {
        image: Some(0),
        window: 1 << 19,
        ..model("solar-pro-4", "Solar Pro 4", price(300, 300, 60, 1_200))
    }],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: Some("한국의 회사. 처리하는 곳은 찾지 못함"),
        kept: Some("넣은 것은 저장하지 않는다고 함. 서비스에 필요하고 따로 밝힌 때는 예외"),
        training: Some("동의하지 않으면 쓰지 않음"),
        limits: Some("답을 경쟁하는 모델을 학습시키는 데 쓸 수 없음"),
        sources: &[
            "console.upstage.ai/docs/models/solar-pro-4",
            "www.upstage.ai/terms-of-service",
            "www.upstage.ai/privacy-policy",
        ],
        read: "2026-12-26",
    },
};

/// The list price: it takes half until the end of 2026-12-27. An image costs twice as much as text,
/// which the count of the answer does not tell apart, so these models get none.
pub static SUBQUADRATIC: Maker = Maker {
    id: "subquadratic",
    name: "Subquadratic",
    family: "",
    host: "api.subq.ai",
    others: &[],
    target: "/v1/chat/completions",
    key: BEARER,
    way: CHAT,
    models: &[
        Model {
            image: Some(0),
            window: 1 << 22,
            ..model(
                "subq-savant-1.5",
                "SubQ Savant 1.5",
                price(100, 100, 10, 500),
            )
        },
        Model {
            image: Some(0),
            window: 1 << 22,
            ..model(
                "subq-savant-1.4",
                "SubQ Savant 1.4",
                price(100, 100, 10, 500),
            )
        },
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: None,
        kept: Some("60일 안에 지움. 약관을 어긴 것으로 걸리거나 법이 요구하면 더 둘 수 있음"),
        training: Some("쓰지 않음"),
        limits: Some("답을 다른 모델을 학습시키는 데 쓸 수 없음"),
        sources: &[
            "docs.subq.ai/markdown/using-the-api/data-retention",
            "subq.ai/terms",
        ],
        read: "2026-12-26",
    },
};

/// It serves no model itself. Each has the one company that may, and its name says which where that
/// is not its maker. Its documents say of most models that the number bounds the thinking too, and
/// not of which, so the longest answer counts. The prices are those without a discount.
pub static OPENROUTER: Maker = Maker {
    id: "openrouter",
    name: "OpenRouter",
    family: "",
    host: "openrouter.ai",
    others: &[],
    target: "/api/v1/chat/completions",
    key: BEARER,
    way: NEWER_CHAT,
    models: &[
        Model {
            image: Some(0),
            window: MILLION,
            longest: 131_072,
            server: Some("amazon-bedrock/global"),
            ..model(
                "amazon/ergo-1.0",
                "Amazon Ergo 1.0",
                price(1_000, 1_000, 30, 3_000),
            )
        },
        Model {
            image: Some(0),
            window: MILLION,
            longest: 921_600,
            server: Some("baidu"),
            ..model(
                "baidu/ernie-5.5-flash-preview",
                "Baidu ERNIE 5.5 Flash Preview",
                price(280, 280, 28, 1_130),
            )
        },
        Model {
            image: None,
            window: 192_000,
            longest: 64_000,
            server: Some("cohere/fp8"),
            ..model(
                "cohere/command-a-plus",
                "Cohere Command A+",
                price(300, 300, 150, 1_500),
            )
        },
        Model {
            image: None,
            window: 262_144,
            longest: 235_929,
            server: Some("deepinfra/fp4"),
            ..model(
                "inclusionai/ling-3.2-flash",
                "InclusionAI Ling 3.2 Flash (DeepInfra)",
                price(300, 300, 60, 900),
            )
        },
        Model {
            image: None,
            window: MILLION,
            longest: 943_718,
            server: Some("coreweave/nvfp4"),
            ..model(
                "nvidia/nemotron-3.5-super-vl",
                "NVIDIA Nemotron 3.5 Super VL (CoreWeave)",
                price(150, 150, 20, 470),
            )
        },
        Model {
            image: Some(0),
            window: MILLION,
            longest: 131_072,
            server: Some("reflection"),
            ..model(
                "reflection/beam-1.0-501b-a23b",
                "Reflection Beam 1.0",
                price(125, 125, 15, 400),
            )
        },
        Model {
            image: None,
            window: MILLION,
            longest: 65_536,
            server: Some("tencent/fp4"),
            ..model("tencent/hy4", "Tencent Hy4", price(834, 834, 42, 2_501))
        },
        Model {
            image: None,
            window: MILLION,
            longest: 943_718,
            server: Some("fireworks"),
            ..model(
                "thinkingmachines/inkling-2-small",
                "Thinking Machines Inkling 2 Small (Fireworks)",
                price(300, 300, 30, 1_000),
            )
        },
    ],
    tried: false,
    own: None,
    refusal_fee: None,
    terms: Terms {
        place: Some(
            "OpenRouter를 지나 모델마다 정해진 회사 하나로 감. 이름의 괄호가 그 회사이고, 괄호가 없으면 모델을 만든 회사. Baidu는 중국, Tencent는 싱가포르, Cohere는 캐나다, 나머지는 미국 회사",
        ),
        kept: Some(
            "OpenRouter는 계정에서 켜지 않으면 내용을 적지 않음. 모델을 돌리는 회사도 저장하지 않는다고 표시돼 있음. Baidu와 Tencent에는 그 표시가 없음",
        ),
        training: Some(
            "내용을 모으거나 학습에 쓰는 곳에는 보내지 말라고 요청마다 적음. 그런 곳인지는 OpenRouter가 아는 만큼임",
        ),
        limits: Some(
            "크레딧을 살 때 수수료(카드 5.5%, 최소 $0.80)가 더 붙고, 여기서 세는 비용에는 들지 않음. 계정에서 바꾸지 못하게 켠 plugin은 PieCrust가 끌 수 없음",
        ),
        sources: &[
            "openrouter.ai/docs/faq",
            "openrouter.ai/docs/guides/routing/provider-selection",
            "openrouter.ai/docs/guides/features/plugins",
            "openrouter.ai/api/v1/endpoints/zdr",
            "openrouter.ai/api/v1/providers",
        ],
        read: "2026-12-26",
    },
};

/// No two of them have a model of the same name.
pub static MAKERS: [&Maker; 16] = [
    &ANTHROPIC,
    &OPENAI,
    &GOOGLE,
    &XAI,
    &META,
    &DEEPSEEK,
    &MOONSHOT,
    &MINIMAX,
    &ZAI,
    &ALIBABA,
    &MISTRAL,
    &XIAOMI,
    &STEPFUN,
    &UPSTAGE,
    &SUBQUADRATIC,
    &OPENROUTER,
];

/// The models of the makers that pi does not know, in the form of its `models.json`. pi hears how to
/// ask for them, and nothing here goes by it.
pub const FOR_PI: &str = include_str!("makers/pi.json");

impl Maker {
    /// What a refusal with this status may cost. Which status a blocked request gets is not
    /// documented, so only those count as free that say nothing of the request's content.
    pub fn fee_for_refusal(&self, status: u16) -> Option<u64> {
        self.refusal_fee
            .filter(|_| !matches!(status, 401 | 402 | 404 | 429 | 500..=599))
    }

    /// The name under which the user keeps its key. That of a server of the user's own has the whole
    /// address, so the key goes nowhere else after the user has changed the address in the file.
    pub fn account(&self) -> String {
        match self.own {
            Some(own) => format!("llm:{}", own.address),
            None => format!("{}-api-key", self.id),
        }
    }

    /// Whether it gets no key at all.
    pub fn is_keyless(&self) -> bool {
        self.own.is_some_and(|own| !own.key)
    }

    /// How a list calls its model with this id. pi has names too, but they come from inside, and by
    /// this one the user chooses where the conversation goes.
    pub fn name_of(&self, id: &str) -> Option<String> {
        let model = self.model(id)?;
        let date = id.strip_prefix(model.id)?.trim_start_matches('-');
        let name = format!("{}{}", self.family, model.name);
        Some(match date {
            "" => name,
            date => format!("{name} ({date})"),
        })
    }

    /// Its model with this id, or with this id and the date of a snapshot. A server of the user's own
    /// has only what the user has written down.
    pub fn model(&self, id: &str) -> Option<&'static Model> {
        let find = |id: &str| self.models.iter().find(|model| model.id == id);
        let undated = || {
            let (id, date) = id.rsplit_once('-')?;
            let is_date = [6, 8].contains(&date.len());
            let is_date = is_date && date.bytes().all(|digit| digit.is_ascii_digit());
            find(id).filter(|_| is_date)
        };
        let own = self.own.is_some();
        find(id).or_else(|| if own { None } else { undated() })
    }
}

/// Those of the table, and the servers that the user has written down.
pub fn all() -> impl Iterator<Item = &'static Maker> {
    MAKERS.into_iter().chain(own::servers())
}

/// The maker that a request target names, and then nothing but what pi asks such an API for.
pub fn at(target: &str) -> Option<&'static Maker> {
    let asked = |maker: &&Maker| {
        let behind = target.strip_prefix(maker.id);
        behind.is_some_and(|target| maker.way.asked(target).is_some())
    };
    all().find(asked)
}

/// The maker with this name.
pub fn named(id: &str) -> Option<&'static Maker> {
    all().find(|maker| maker.id == id)
}

/// The maker of the model with this id.
pub fn of(model: &str) -> Option<&'static Maker> {
    all().find(|maker| maker.model(model).is_some())
}

/// Whom a weaker model of the same maker can ask for advice, the weaker ones first (ADR 0024). An
/// older model can cost more than a newer one that is stronger, so they are named here, and the
/// price only tells which of them are above the one that asks. Opus 5.6 is newer than Opus 5.5 and
/// costs the same, but it is not in the list of pi 1.10.0: the user cannot choose it, and pi would
/// ask it with the settings of another model. It takes the place of Opus 5.5 with a pi that has it.
const ADVISORS: [&str; 3] = ["claude-opus-5-5", "claude-fable-5-2", "MiniMax-M4"];

/// The model that gives advice to this one. It is of the same maker, so what goes there goes to
/// nobody whom the user has not chosen. `None` if there is no stronger one.
pub fn advisor(of: &str) -> Option<&'static Model> {
    let maker = self::of(of)?;
    // Of a model without a price nobody knows that another one is stronger.
    let own = maker.model(of)?.price?;
    ADVISORS
        .iter()
        .filter_map(|id| maker.model(id))
        .find(|advisor| advisor.price.is_some_and(|price| price.output > own.output))
}

/// Whether this is the API of a maker, in any spelling that `Host` reads as its name, or that of a
/// region of it.
pub(crate) fn has_api_at(host: &Host) -> bool {
    let host = host.to_string();
    let host = host.trim_end_matches('.');
    let at = |api: &str| {
        let before = host.strip_suffix(api);
        before.is_some_and(|before| before.is_empty() || before.ends_with('.'))
    };
    all().any(|maker| at(maker.host) || maker.others.iter().any(|other| at(other)))
}
