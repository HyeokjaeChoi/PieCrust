//! One image that the sandbox asks for: what may leave, how often, what it costs and what comes
//! back (ADR 0026).
//!
//! The sandbox chooses a description and one of three shapes. The request to the image API of the
//! one company that the user has chosen is written here. Model, quality, size, number and storage
//! are constants. No picture leaves, and no address that an answer names is opened.
//!
//! Nobody is asked about the description. The user has allowed that by turning the images on for
//! this session, and finds every one in a list that no sandbox reaches. **A secret can still be in
//! the words**, as in those of a [`search`](crate::search).
//!
//! ```
//! use std::time::Duration;
//! use piecrust_policy::images::{Description, Images, Refusal, XAI};
//!
//! let now = Duration::from_secs(1_800_000_000);
//! let image = Description::parse(br#"{"prompt":" a red  fox ","shape":"square"}"#)?;
//! assert_eq!(image.words(), "a red fox");
//!
//! let mut images = Images::new(Some(Vec::new()));
//! assert!(images.begin(now).is_err());
//! images.switch(Some(&XAI));
//! assert_eq!(images.begin(now)?, &XAI);
//! // Before the request leaves, and the last look at the switch.
//! images.list(&image, now);
//! images.send()?;
//! // Whatever has come of it.
//! images.answered();
//! images.costs(Some(40_000));
//! images.end();
//! assert_eq!(images.listed()[0].words, "a red fox");
//! # Ok::<(), Refusal>(())
//! ```

use std::fmt;
use std::time::Duration;

use crate::cost::{End, Hold, Ledger, NotSent};
use crate::llm::{Json, parse, quote, shown};
use crate::makers::{self, Maker};
use crate::switched::{self, Listed, Stop, Switched};
use crate::usage::{part, text};

/// A maker whose API makes images and gives them back in the answer. The user chooses it by name
/// before the first description leaves.
#[derive(Debug, PartialEq, Eq)]
pub struct By {
    pub maker: &'static Maker,
    /// The one request target.
    pub target: &'static str,
    form: Form,
    /// Of one image, in millionths of a dollar.
    pub price: u64,
    /// The most that one request can cost, whatever its description, if the documents say it.
    /// Otherwise the price is an estimate, and no limit can hold.
    pub most: Option<u64>,
    /// Whether anybody has made an image there with a real key.
    pub tried: bool,
}

/// How the request and the answer are written.
#[derive(Debug, PartialEq, Eq)]
enum Form {
    Xai,
    OpenAi,
    Google,
}

/// `medium` has no price in its documents, and `low` is what it takes by itself for a new image. A
/// request that breaks its rules costs $0.05 before anything is made. Its documents say that of
/// another API, and do not say that this one is free of it.
pub static XAI: By = By {
    maker: &makers::XAI,
    target: "/v1/images/generations",
    form: Form::Xai,
    price: 40_000,
    most: makers::XAI.refusal_fee,
    tried: false,
};

/// A square one has 1,449 tokens by its documents and the others 1,132, and they call both numbers
/// estimated.
pub static OPENAI: By = By {
    maker: &makers::OPENAI,
    target: "/v1/images/generations",
    form: Form::OpenAi,
    price: 43_470,
    most: None,
    tried: false,
};

/// Without what the model thinks. That cannot be turned off, and nothing bounds it.
pub static GOOGLE: By = By {
    maker: &makers::GOOGLE,
    target: "/v1beta/models/gemini-nano-banana-3:generateContent",
    form: Form::Google,
    price: 33_600,
    most: None,
    tried: false,
};

pub static PAINTERS: [&By; 3] = [&XAI, &OPENAI, &GOOGLE];

/// The one whose maker has this name.
pub fn named(id: &str) -> Option<&'static By> {
    PAINTERS.into_iter().find(|by| by.maker.id == id)
}

/// Characters of a description, as it leaves.
pub const MAX_PROMPT: usize = 2_000;
/// Bytes of what the sandbox sends. It may write each character as an escape, and in parts.
pub const MAX_BODY: usize = 64 << 10;
/// Bytes of an image.
pub const MAX_IMAGE: usize = 10 << 20;
const EACH_SESSION: usize = 30;

/// Prices of OpenAI and Google, in billionths of a dollar for a token.
const OPENAI_TEXT: u64 = 5_000;
const OPENAI_IMAGE: u64 = 30_000;
const GOOGLE_INPUT: u64 = 1_500;
const GOOGLE_TEXT: u64 = 7_500;
const GOOGLE_IMAGE: u64 = 30_000;
/// What xAI counts in, for each millionth of a dollar.
const TICKS: u64 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Square,
    Wide,
    Tall,
}

/// What the sandbox asks for, with the words exactly as they leave and as the user sees them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    words: String,
    shape: Shape,
}

/// Why no description leaves. The words are for the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Not one JSON object with `prompt` and `shape` and nothing else.
    NotUnderstood,
    Stop(Stop),
}

impl From<Stop> for Refusal {
    fn from(stop: Stop) -> Self {
        Self::Stop(stop)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self::Stop(stop) = self else {
            return f.write_str(
                "it takes one JSON object with `prompt`, which is a string, and `shape`, which is \
                 `square`, `wide` or `tall`, and nothing else",
            );
        };
        match stop {
            Stop::Empty => f.write_str("there is no description"),
            Stop::TooLong => write!(f, "a description may have {MAX_PROMPT} characters at most"),
            Stop::Unshowable => f.write_str(
                "the description cannot be shown to the user exactly as it is. Write one line \
                 without tabs, control characters, invisible characters and emoji variants",
            ),
            Stop::Off => f.write_str(
                "making images is off. Only the user can turn it on, in the environment panel of \
                 PieCrust, for one session at a time",
            ),
            Stop::Lost => f.write_str(
                "the list of the images of this session cannot be read, so there are no more in \
                 it. The user can start a new session",
            ),
            Stop::Plans => f.write_str(
                "the user switched plan mode on, and an image changes the workspace and costs \
                 money. Propose a plan instead",
            ),
            Stop::Busy => f.write_str("another image is still being made. Do one after the other"),
            // Only the number of a session is bounded.
            Stop::TooFast | Stop::TooMany => write!(
                f,
                "this session has used all of its {EACH_SESSION} images. The user can start a new \
                 one"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

impl Description {
    /// Reads the body of a request: `{"prompt": …, "shape": …}`.
    pub fn parse(body: &[u8]) -> Result<Self, Refusal> {
        if body.len() > MAX_BODY {
            return Err(Stop::TooLong.into());
        }
        let body = std::str::from_utf8(body).map_err(|_| Refusal::NotUnderstood)?;
        let Ok(Json::Object(members)) = parse(body) else {
            return Err(Refusal::NotUnderstood);
        };
        let (words, shape) = match &*members {
            [(a, Json::Text(words)), (b, Json::Text(shape))]
            | [(b, Json::Text(shape)), (a, Json::Text(words))]
                if a == "prompt" && b == "shape" =>
            {
                (words, shape)
            }
            _ => return Err(Refusal::NotUnderstood),
        };
        let shape = match shape.as_str() {
            "square" => Shape::Square,
            "wide" => Shape::Wide,
            "tall" => Shape::Tall,
            _ => return Err(Refusal::NotUnderstood),
        };
        let words = switched::line(words, MAX_PROMPT)?;
        Ok(Self { words, shape })
    }

    pub fn words(&self) -> &str {
        &self.words
    }

    /// The whole request to the API. Of the sandbox it has the words and the shape only. What would
    /// make the maker store, upload or fetch something is never in it.
    pub fn request(&self, by: &By) -> Vec<u8> {
        let (ratio, size) = match self.shape {
            Shape::Square => ("1:1", "1024x1024"),
            Shape::Wide => ("3:2", "1536x1024"),
            Shape::Tall => ("2:3", "1024x1536"),
        };
        let (mut body, end) = match by.form {
            Form::Xai => {
                let start = format!(
                    r#"{{"model":"grok-imagine-image-2.0","n":1,"quality":"low","resolution":"1k","aspect_ratio":"{ratio}","response_format":"b64_json","prompt":"#
                );
                (start, "}")
            }
            Form::OpenAi => {
                let start = format!(
                    r#"{{"model":"gpt-image-2.6-flare","n":1,"quality":"medium","size":"{size}","output_format":"png","prompt":"#
                );
                (start, "}")
            }
            Form::Google => {
                let start = format!(
                    r#"{{"store":false,"generationConfig":{{"responseModalities":["IMAGE"],"imageConfig":{{"aspectRatio":"{ratio}","imageSize":"1K"}},"thinkingConfig":{{"thinkingLevel":"minimal"}}}},"contents":[{{"role":"user","parts":[{{"text":"#
                );
                (start, "}]}]}")
            }
        };
        quote(&self.words, &mut body);
        body.push_str(end);
        body.into_bytes()
    }
}

/// An image for the user to see in the list. It is written down before its description leaves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pictured {
    /// Since 1970.
    pub at: Duration,
    /// The description as it is sent.
    pub words: String,
    /// The name of the company for the user.
    pub by: String,
    /// Whether it has left, `None` if nobody knows.
    pub left: Option<bool>,
    /// In millionths of a dollar, as far as it is known. The most of one that has left until its
    /// answer is there, if the documents give it. It means nothing for one that has not left.
    pub cost: Option<u64>,
}

impl Listed for Pictured {
    type By = By;
    type Words = Description;
    type Refusal = Refusal;
    const EACH_MINUTE: usize = EACH_SESSION;
    const EACH_SESSION: usize = EACH_SESSION;

    fn new(description: &Description, by: &'static By, at: Duration) -> Self {
        Self {
            at,
            words: description.words.clone(),
            by: by.maker.name.to_owned(),
            left: None,
            cost: by.cost(&End::Unsaid),
        }
    }

    fn at(&self) -> Duration {
        self.at
    }

    fn left(&mut self) -> &mut Option<bool> {
        &mut self.left
    }

    fn hold(by: &By, ledger: &mut Ledger) -> Result<Hold, NotSent> {
        let amount = by.most.unwrap_or(by.price);
        ledger.admit_image(by.maker.name, amount, by.most.is_some())
    }

    fn request(description: &Description, by: &By) -> (&'static Maker, &'static str, Vec<u8>) {
        (by.maker, by.target, description.request(by))
    }
}

/// The images of one session.
pub type Images = Switched<Pictured>;

impl Images {
    /// Whether the session only plans from now on. Then no image is made.
    pub fn plan(&mut self, plans: bool) {
        self.plans = plans;
    }

    /// The one that was listed last has left: there is an answer to it.
    pub fn answered(&mut self) {
        if let Some(last) = self.last() {
            last.left = Some(true);
        }
    }

    /// What the one that was listed last has cost, `None` if nobody knows.
    pub fn costs(&mut self, cost: Option<u64>) {
        if let Some(last) = self.last() {
            last.cost = cost;
        }
    }
}

/// An image as it came. Nothing outside the sandbox decodes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// The ending of its file, by its first bytes.
    pub kind: &'static str,
    /// In base64, and nothing else is in it.
    pub data: String,
}

/// What came of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    /// Or why there is none, for the agent.
    pub image: Result<Image, String>,
    pub end: End,
}

impl By {
    /// What a request has cost that ended like this, as far as it is known.
    pub fn cost(&self, end: &End) -> Option<u64> {
        match end {
            End::Free => Some(0),
            End::Paid(cost) | End::Fee(cost) => Some(*cost),
            End::Unsaid | End::Counted(_) | End::Cut { .. } => self.most,
        }
    }
}

/// Reads the answer of the image API. Of it come back one image and its cost, and no other text.
pub fn read(by: &By, answer: &[u8]) -> Made {
    let answer = std::str::from_utf8(answer).ok();
    let Some(Ok(answer)) = answer.map(parse) else {
        return Made {
            image: Err("the answer of the image API could not be read".to_owned()),
            end: End::Unsaid,
        };
    };
    let (image, cost) = match by.form {
        Form::Xai => {
            let ticks = answer.member("usage");
            let ticks = ticks.and_then(|usage| usage.member("cost_in_usd_ticks")?.count());
            let cost = ticks.map(|ticks| ticks.div_ceil(TICKS).max(by.price));
            (in_data(&answer), cost)
        }
        Form::OpenAi => {
            let cost = answer.member("usage").and_then(of_openai);
            (in_data(&answer), cost)
        }
        Form::Google => {
            let cost = answer.member("usageMetadata").and_then(of_google);
            (in_parts(&answer), cost)
        }
    };
    let image = image.and_then(checked);
    // Without an image the fee for a blocked description may be due, whatever the answer says.
    let least = if image.is_err() { by.most } else { None };
    let cost = cost.map(|cost| cost.max(least.unwrap_or_default()));
    Made {
        image,
        end: cost.map_or(End::Unsaid, End::Paid),
    }
}

/// Of xAI and OpenAI.
fn in_data<'a>(answer: &'a Json<'_>) -> Result<&'a str, String> {
    let first = answer.member("data").map_or(&[][..], Json::items).first();
    let first = |name: &str| first.and_then(|image| text(image.member(name)));
    match (first("b64_json"), first("url")) {
        (Some(data), _) => Ok(data),
        (None, Some(_)) => {
            Err("the maker answers with an address, and PieCrust opens none".to_owned())
        }
        (None, None) => Err("the maker gives no image. It may have blocked it".to_owned()),
    }
}

/// Of Google. What it drew while it was thinking is not the image.
fn in_parts<'a>(answer: &'a Json<'_>) -> Result<&'a str, String> {
    let candidate = answer.member("candidates").map_or(&[][..], Json::items);
    let candidate = candidate.first();
    let parts = candidate.and_then(|candidate| candidate.member("content")?.member("parts"));
    let parts = parts.map_or(&[][..], Json::items).iter();
    let mut data = parts
        .filter(|part| !matches!(part.member("thought"), Some(Json::Bool(true))))
        .filter_map(|part| text(part.member("inlineData")?.member("data")));
    data.next().ok_or_else(|| {
        let blocked = || answer.member("promptFeedback")?.member("blockReason");
        let why = text(candidate.and_then(|candidate| candidate.member("finishReason")));
        let why = why.or_else(|| text(blocked())).unwrap_or("no reason");
        format!(
            "the maker gives no image (`{}`). It may have blocked it",
            shown(why)
        )
    })
}

/// In millionths of a dollar. An image without tokens, or from no words, is no count.
fn of_openai(usage: &Json<'_>) -> Option<u64> {
    let input = usage.member("input_tokens")?.count()?;
    let beside = usage.member("total_tokens")?.count()?.checked_sub(input)?;
    let output = usage.member("output_tokens")?.count()?.max(beside);
    let details = usage.member("input_tokens_details");
    let words = details.and_then(|details| details.member("text_tokens")?.count());
    let words = words.unwrap_or_default().min(input);
    // What the documents give no price for costs as much as the dearest.
    let rest = (input - words).saturating_add(output);
    let cost = priced(&[(words, OPENAI_TEXT), (rest, OPENAI_IMAGE)]);
    (input > 0 && output > 0).then_some(cost)
}

/// The same for Google, which counts what the model has thought beside the answer, and leaves out a
/// number that is zero. The total has it all.
fn of_google(usage: &Json<'_>) -> Option<u64> {
    let more = |name: &str| part(usage.member(name));
    let input = usage.member("promptTokenCount")?.count()?;
    let input = input.checked_add(more("toolUsePromptTokenCount")?)?;
    let thought = more("thoughtsTokenCount")?;
    let total = usage.member("totalTokenCount")?.count()?;
    let beside = total.checked_sub(input)?.checked_sub(thought)?;
    let output = more("candidatesTokenCount")?.max(beside);
    let details = usage.member("candidatesTokensDetails");
    let details = details.map_or(&[][..], Json::items).iter();
    let words = details.filter(|one| text(one.member("modality")) == Some("TEXT"));
    let words = words.filter_map(|one| one.member("tokenCount")?.count());
    let words = words.fold(0, u64::saturating_add).min(output);
    let cost = priced(&[
        (input, GOOGLE_INPUT),
        (thought.saturating_add(words), GOOGLE_TEXT),
        (output - words, GOOGLE_IMAGE),
    ]);
    (input > 0 && output > 0).then_some(cost)
}

fn priced(parts: &[(u64, u64)]) -> u64 {
    let billionths = parts.iter().fold(0_u64, |sum, (tokens, price)| {
        sum.saturating_add(tokens.saturating_mul(*price))
    });
    billionths.div_ceil(1_000)
}

fn checked(data: &str) -> Result<Image, String> {
    if data.len() / 4 * 3 > MAX_IMAGE + 2 {
        return Err(format!("the image has more than {} MiB", MAX_IMAGE >> 20));
    }
    let kind = kind(data).ok_or("what the maker gives is no PNG, JPEG or WebP")?;
    Ok(Image {
        kind,
        data: data.to_owned(),
    })
}

/// By the first twelve bytes, if all of it is base64.
fn kind(data: &str) -> Option<&'static str> {
    let bare = data.trim_end_matches('=');
    let whole = data.len().is_multiple_of(4) && data.len() - bare.len() <= 2;
    if !whole || !bare.bytes().all(|c| six(c).is_some()) {
        return None;
    }
    let mut bytes = Vec::new();
    for four in bare.as_bytes().get(..16)?.chunks(4) {
        let bits = four
            .iter()
            .try_fold(0_u32, |bits, c| Some(bits << 6 | six(*c)?))?;
        bytes.extend(bits.to_be_bytes().into_iter().skip(1));
    }
    match &*bytes {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("png"),
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => Some("webp"),
        _ => None,
    }
}

/// What a character of base64 stands for.
fn six(c: u8) -> Option<u32> {
    Some(u32::from(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    }))
}

/// What the agent hears if the API refuses the request with this HTTP status, and what that costs.
/// It may have blocked the description, and no document says that this is free.
pub fn refused(by: &By, status: u16) -> Made {
    let (why, end) = match status {
        401 => (
            "the image API does not take the user's key".to_owned(),
            End::Free,
        ),
        402 => (
            "the user's account has no money for it".to_owned(),
            End::Free,
        ),
        404 => (
            "the image API does not have this model for the user's key".to_owned(),
            End::Free,
        ),
        429 => (
            "the image API has too many requests now. Try again later".to_owned(),
            End::Free,
        ),
        400..=499 => (
            format!(
                "{} refuses it ({status}). The description may break its rules, and then more \
                 like it can cost the user the account. Ask the user before you try another one",
                by.maker.name
            ),
            End::Unsaid,
        ),
        500..=599 => (
            format!("the image API has an error now ({status}). Try again later"),
            End::Free,
        ),
        _ => (
            format!("the image API answers with {status}, which its documents do not name"),
            End::Unsaid,
        ),
    };
    Made {
        image: Err(why),
        end,
    }
}
