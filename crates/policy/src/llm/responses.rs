//! What pi 1.10.0 sends to an API of the Responses kind.
//!
//! These APIs keep every answer unless they are told not to, and they run tools of their own: a
//! search, a computer, a connector. A tool can stand in the conversation too, so each place that can
//! hold one is looked at. An item that only names what the company has kept is not here at all.

use super::Shape::{
    self, Either, Flag, Free, List, Name, Null, Off, Picture, Record, Tagged, Text, Word,
};

/// Tools of the user's own. Every tool that a maker runs itself has another type.
const TOOL: Shape = Tagged(&[
    (
        "function",
        &[
            ("name", Name),
            ("description", Text),
            ("parameters", Free),
            ("strict", Flag),
            ("defer_loading", Flag),
        ],
    ),
    (
        "custom",
        &[
            ("name", Name),
            ("description", Text),
            (
                "format",
                Tagged(&[("grammar", &[("syntax", Text), ("definition", Text)])]),
            ),
            ("defer_loading", Flag),
        ],
    ),
]);

const PART: Shape = Tagged(&[
    ("input_text", &[("text", Text)]),
    (
        "input_image",
        &[("detail", Word(&["auto"])), ("image_url", Picture)],
    ),
]);

const SAID: Shape = Either(&Text, &List(&PART));

/// What pi writes itself has no type.
const MESSAGE: Shape = Record(&[
    ("role", Word(&["developer", "system", "user"])),
    ("content", SAID),
]);

/// pi sends what the model has thought back as it came.
const ITEM: Shape = Tagged(&[
    (
        "message",
        &[
            ("role", Word(&["assistant"])),
            (
                "content",
                List(&Tagged(&[(
                    "output_text",
                    &[("text", Text), ("annotations", List(&Null))],
                )])),
            ),
            ("status", Text),
            ("id", Text),
            ("phase", Text),
        ],
    ),
    (
        "reasoning",
        &[
            ("id", Text),
            (
                "summary",
                List(&Tagged(&[("summary_text", &[("text", Text)])])),
            ),
            (
                "content",
                Either(
                    &Null,
                    &List(&Tagged(&[("reasoning_text", &[("text", Text)])])),
                ),
            ),
            ("encrypted_content", Either(&Null, &Text)),
            ("status", Either(&Null, &Text)),
        ],
    ),
    (
        "function_call",
        &[
            ("id", Text),
            ("call_id", Text),
            ("name", Text),
            ("status", Text),
            ("arguments", Text),
        ],
    ),
    (
        "custom_tool_call",
        &[
            ("id", Text),
            ("call_id", Text),
            ("name", Text),
            ("status", Text),
            ("input", Text),
        ],
    ),
    (
        "function_call_output",
        &[("call_id", Text), ("output", SAID)],
    ),
    (
        "custom_tool_call_output",
        &[("call_id", Text), ("output", SAID)],
    ),
    (
        "additional_tools",
        &[("role", Word(&["developer"])), ("tools", List(&TOOL))],
    ),
    (
        "tool_search_call",
        &[
            ("call_id", Text),
            ("execution", Word(&["client"])),
            ("status", Text),
            ("arguments", Free),
        ],
    ),
    (
        "tool_search_output",
        &[
            ("call_id", Text),
            ("execution", Word(&["client"])),
            ("status", Text),
            ("tools", List(&TOOL)),
        ],
    ),
    (
        "configuration_update",
        &[("reasoning", Record(&[("effort", Text)]))],
    ),
]);

pub(super) const REQUEST: Shape = Record(&[
    ("model", Text),
    ("input", List(&Either(&MESSAGE, &ITEM))),
    ("stream", Flag),
    ("max_output_tokens", Shape::Number),
    ("tools", List(&TOOL)),
    ("reasoning", Record(&[("effort", Text), ("summary", Text)])),
    ("include", List(&Word(&["reasoning.encrypted_content"]))),
    ("store", Off),
    ("prompt_cache_key", Text),
    // With this and no place marked in the conversation, nothing of it is kept for the next one. pi
    // sends it when it asks for a summary.
    (
        "prompt_cache_options",
        Record(&[("mode", Word(&["explicit"]))]),
    ),
]);
