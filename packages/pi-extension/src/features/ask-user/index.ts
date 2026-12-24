import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const DESCRIPTION = `Ask the user one question when you cannot go on well without their decision. \
Give up to four short choices, or none; the user may also answer in their own words. It is not \
for permission: pushes, new hosts and host commands are approved elsewhere, and an answer here \
allows nothing.`;

const PARAMETERS = {
  type: "object",
  properties: {
    question: { type: "string", maxLength: 1000 },
    choices: { type: "array", items: { type: "string", maxLength: 100 }, maxItems: 4 },
  },
  required: ["question", "choices"],
  additionalProperties: false,
} as const;

/** A question that both UIs show, marked as coming from inside the sandbox. */
export function askUser(pi: ExtensionAPI): void {
  pi.registerTool({
    name: "ask_user",
    label: "Ask the user",
    description: DESCRIPTION,
    parameters: PARAMETERS,
    async execute(_id, { question, choices }, signal, _onUpdate, ctx) {
      const answer = await ctx.ui.select(question, [...choices], signal ? { signal } : {});
      const text = answer === undefined ? "The user did not answer." : `The user answered: ${answer}`;
      return { content: [{ type: "text", text }], details: {} };
    },
  });
}
