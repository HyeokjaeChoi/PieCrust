//! What pi 1.10.0 sends to `generateContent` of Google, as Google's own client writes it.
//!
//! A part of a message has no type: it is what its fields are. So one that Google would fetch
//! (`fileData`) or run itself is a field that is not here, and so is each tool of Google's own.

use super::Shape::{self, Flag, Free, List, Name, Number, Off, Record, Text, Word};

const PICTURE: (&str, Shape) = (
    "inlineData",
    Record(&[
        (
            "mimeType",
            Word(&["image/png", "image/jpeg", "image/gif", "image/webp"]),
        ),
        ("data", Text),
    ]),
);

const PART: Shape = Record(&[
    ("text", Text),
    ("thought", Flag),
    ("thoughtSignature", Text),
    PICTURE,
    (
        "functionCall",
        Record(&[("name", Text), ("args", Free), ("id", Text)]),
    ),
    (
        "functionResponse",
        Record(&[
            ("name", Text),
            ("response", Record(&[("output", Text), ("error", Text)])),
            ("parts", List(&Record(&[PICTURE]))),
            ("id", Text),
        ]),
    ),
]);

const TOOL: Shape = Record(&[(
    "functionDeclarations",
    List(&Record(&[
        ("name", Name),
        ("description", Text),
        ("parametersJsonSchema", Free),
    ])),
)]);

pub(super) const REQUEST: Shape = Record(&[
    (
        "contents",
        List(&Record(&[
            ("role", Word(&["user", "model"])),
            ("parts", List(&PART)),
        ])),
    ),
    (
        "systemInstruction",
        Record(&[
            ("role", Word(&["user"])),
            ("parts", List(&Record(&[("text", Text)]))),
        ]),
    ),
    ("tools", List(&TOOL)),
    (
        "toolConfig",
        Record(&[(
            "functionCallingConfig",
            Record(&[("mode", Word(&["AUTO", "NONE", "ANY", "VALIDATED"]))]),
        )]),
    ),
    (
        "generationConfig",
        Record(&[
            ("maxOutputTokens", Number),
            (
                "thinkingConfig",
                Record(&[
                    ("includeThoughts", Flag),
                    ("thinkingLevel", Text),
                    ("thinkingBudget", Number),
                ]),
            ),
        ]),
    ),
    ("store", Off),
]);
