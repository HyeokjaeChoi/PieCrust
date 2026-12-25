import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const DESCRIPTION = `Propose one short note for later sessions in this workspace, such as a decision or \
how something is done here. It is only a proposal: the user decides whether to keep it, and you are \
not told. Use it when the user asks you to remember something, or for what you would otherwise ask \
again. Never put a secret in it.`;

/** As `MAX_ENTRY` and `MAX_LINES` in `crates/policy`. */
const MAX_BYTES = 1024;
const MAX_LINES = 20;

const PARAMETERS = {
  type: "object",
  properties: { text: { type: "string", minLength: 1, maxLength: MAX_BYTES } },
  required: ["text"],
  additionalProperties: false,
} as const;

/**
 * A note that the model would like to leave. Nothing happens here: the UI reads the call from the
 * conversation and the user keeps it, or does not.
 */
export function remember(pi: ExtensionAPI): void {
  pi.registerTool({
    name: "remember",
    label: "Remember",
    description: DESCRIPTION,
    parameters: PARAMETERS,
    async execute(_id, { text }) {
      // The schema counts characters, and most Korean ones take three bytes.
      if (Buffer.byteLength(text) > MAX_BYTES) throw new Error(`The note is longer than ${MAX_BYTES} bytes of UTF-8.`);
      if (text.trim().split("\n").length > MAX_LINES) throw new Error(`The note is longer than ${MAX_LINES} lines.`);
      const said = "Proposed. The user decides whether to keep it. It takes effect in a later session.";
      return { content: [{ type: "text", text: said }], details: {} };
    },
  });
}
