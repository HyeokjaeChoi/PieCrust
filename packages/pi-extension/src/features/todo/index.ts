import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";

const DESCRIPTION = `Keep a short list of the steps of the current task, which the user sees. Each \
call replaces the whole list. Use it for a task of three steps or more: write the steps first, \
have one in progress at a time, and mark each done as soon as it is. Send an empty list when the \
task is over or another one begins.`;

const PARAMETERS = {
  type: "object",
  properties: {
    steps: {
      type: "array",
      maxItems: 50,
      items: {
        type: "object",
        properties: {
          text: { type: "string", minLength: 1, maxLength: 200 },
          state: { type: "string", enum: ["open", "in_progress", "done"] },
        },
        required: ["text", "state"],
        additionalProperties: false,
      },
    },
  },
  required: ["steps"],
  additionalProperties: false,
} as const;

type Step = { text: string; state: "open" | "in_progress" | "done" };

/** As `Status::todo` in `crates/core` reads it. */
const MARKS = { open: "-", in_progress: ">", done: "x" };

function show(ctx: ExtensionContext, steps: readonly Step[]): void {
  const lines = steps.map(({ text, state }) => `${MARKS[state]} ${text.replace(/\s+/g, " ")}`);
  ctx.ui.setStatus("todo", lines.length > 0 ? lines.join("\n") : undefined);
}

/** A list of what is to do, by the model and for the user. The record of the conversation holds it. */
export function todo(pi: ExtensionAPI): void {
  pi.on("session_start", (_event, ctx) => {
    const last = ctx.sessionManager.getBranch().findLast((entry) => {
      if (entry.type !== "message" || entry.message.role !== "toolResult") return false;
      return entry.message.toolName === "todo" && !entry.message.isError;
    });
    if (last?.type === "message" && last.message.role === "toolResult") {
      show(ctx, (last.message.details as { steps: Step[] }).steps);
    }
  });
  pi.registerTool({
    name: "todo",
    label: "Todo",
    description: DESCRIPTION,
    parameters: PARAMETERS,
    async execute(_id, { steps }, _signal, _update, ctx) {
      show(ctx, steps);
      const left = steps.filter(({ state }) => state !== "done").length;
      return { content: [{ type: "text", text: `${left} of ${steps.length} steps left.` }], details: { steps } };
    },
  });
}
