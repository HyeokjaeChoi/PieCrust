import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

/** As `MAX_TITLE`, `MAX_TEXT`, `MIN_PARTS` and `MAX_PARTS` in `crates/protocol/src/parts.rs`. */
const MAX_TITLE = 80;
const MAX_TEXT = 8 * 1024;
const MIN_PARTS = 2;
const MAX_PARTS = 4;

const DESCRIPTION = `Propose to split the work into ${MIN_PARTS} to ${MAX_PARTS} parts that separate \
sessions do at the same time. This starts nothing: the user reads every part and decides, and you \
are not told. Use it only when the user wants the work split, or when it falls into large parts that \
do not need each other. \
Each part works in a new copy of the last commit, on a branch of its own. So no two parts may change \
the same files, and uncommitted changes are in none of them. \
A part knows nothing of this conversation. Its text has to stand alone: the goal, the files that it \
may change and those that it must leave alone, how to check the result, and that it commits its work \
at the end. The user merges the branches. \
A text must not begin with a slash. A new proposal takes the place of the one before it.`;

const PARAMETERS = {
  type: "object",
  properties: {
    parts: {
      type: "array",
      minItems: MIN_PARTS,
      maxItems: MAX_PARTS,
      items: {
        type: "object",
        properties: {
          title: { type: "string", minLength: 1, maxLength: MAX_TITLE, description: "One line that names the part" },
          text: { type: "string", minLength: 1, maxLength: MAX_TEXT, description: "All that the part is told" },
        },
        required: ["title", "text"],
        additionalProperties: false,
      },
    },
  },
  required: ["parts"],
  additionalProperties: false,
} as const;

/** A file that is there in a session that has a folder of its own, and so starts no parts. */
const MARK = fileURLToPath(new URL("../../../apart", import.meta.url));

/**
 * The proposal of a team. Nothing happens here: the UI reads the call from the conversation, and
 * the session process checks again what the user starts.
 */
export function parts(pi: ExtensionAPI, mark = MARK): void {
  if (existsSync(mark)) return;
  pi.registerTool({
    name: "propose_parts",
    label: "Parts",
    description: DESCRIPTION,
    parameters: PARAMETERS,
    async execute(_id, { parts }) {
      for (const [at, { title, text }] of parts.entries()) {
        const refuse = (why: string): never => {
          throw new Error(`Part ${at + 1}: ${why}`);
        };
        // The schema counts characters, and most Korean ones take three bytes.
        if (Buffer.byteLength(text.trim()) > MAX_TEXT) refuse(`the text is longer than ${MAX_TEXT} bytes of UTF-8.`);
        if (text.trim() === "" || title.trim() === "") refuse("the title and the text must not be empty.");
        if (title.trim().includes("\n")) refuse("the title must be one line.");
        if (text.trim().startsWith("/")) refuse("the text must not begin with a slash.");
      }
      const said = "Proposed. Nothing runs yet: the user decides whether to start the parts. Do not do their work meanwhile.";
      return { content: [{ type: "text", text: said }], details: {} };
    },
  });
}
