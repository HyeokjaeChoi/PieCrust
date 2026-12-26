//! What pi 1.10.0 sends to an API of the Chat kind, to Mistral's too.
//!
//! These APIs act for their caller as well, and each in other ways: with a tool of another `type`,
//! with a field that turns a search on, with an image given by its address. One list is enough for
//! all of them, because it has only what pi sends to any.

use super::Shape::{
    self, Either, Flag, Free, List, Name, Null, Number, Off, Picture, Record, Tagged, Text, Word,
};

/// A tool of the user's own. Every tool that a maker runs itself has another type.
const TOOL: Shape = Tagged(&[(
    "function",
    &[(
        "function",
        Record(&[
            ("name", Name),
            ("description", Text),
            ("parameters", Free),
            ("strict", Flag),
        ]),
    )],
)]);

const CALL: Shape = Tagged(&[(
    "function",
    &[
        ("id", Text),
        ("index", Number),
        ("function", Record(&[("name", Text), ("arguments", Text)])),
    ],
)]);

/// Mistral takes an image without the object around it, and thinking as a list of texts.
const PART: Shape = Tagged(&[
    ("text", &[("text", Text)]),
    (
        "image_url",
        &[("image_url", Either(&Picture, &Record(&[("url", Picture)])))],
    ),
    (
        "thinking",
        &[("thinking", List(&Tagged(&[("text", &[("text", Text)])])))],
    ),
]);

/// What a model behind a router has thought. What a tool of the router's own has done is one too
/// there, and is not here.
const THOUGHT: Shape = Tagged(&[
    (
        "reasoning.text",
        &[("text", Text), SIGNATURE, ID, FORMAT, INDEX],
    ),
    ("reasoning.summary", &[("summary", Text), ID, FORMAT, INDEX]),
    ("reasoning.encrypted", &[("data", Text), ID, FORMAT, INDEX]),
]);
const SIGNATURE: (&str, Shape) = ("signature", Either(&Null, &Text));
const ID: (&str, Shape) = ("id", Either(&Null, &Text));
const FORMAT: (&str, Shape) = ("format", Either(&Null, &Text));
const INDEX: (&str, Shape) = ("index", Number);

const MESSAGE: Shape = Record(&[
    ("role", Word(&["system", "user", "assistant", "tool"])),
    ("content", Either(&Null, &Either(&Text, &List(&PART)))),
    ("reasoning_content", Text),
    ("reasoning", Text),
    ("reasoning_details", List(&THOUGHT)),
    ("tool_calls", List(&CALL)),
    ("tool_call_id", Text),
    ("name", Text),
    ("prefix", Flag),
    // Moonshot takes new tools in the middle of a conversation.
    ("tools", List(&TOOL)),
]);

pub(super) const REQUEST: Shape = Record(&[
    ("model", Text),
    ("messages", List(&MESSAGE)),
    ("stream", Flag),
    ("stream_options", Record(&[("include_usage", Flag)])),
    ("max_tokens", Number),
    ("max_completion_tokens", Number),
    ("tools", List(&TOOL)),
    ("tool_stream", Flag),
    (
        "thinking",
        Tagged(&[("enabled", &[("clear_thinking", Flag)]), ("disabled", &[])]),
    ),
    ("reasoning_effort", Text),
    ("reasoning", Record(&[("effort", Text)])),
    ("enable_thinking", Flag),
    ("store", Off),
    ("prompt_cache_key", Text),
]);
