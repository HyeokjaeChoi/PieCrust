import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const DESCRIPTION = `Only while you work for a goal, that is after a message that begins with \
"[PieCrust goal": say that it is reached, or that you cannot go on without the user. It ends the \
goal and your turn, and the user sees your words as they are.`;

const PARAMETERS = {
  type: "object",
  properties: {
    state: { type: "string", enum: ["reached", "stuck"] },
    why: {
      type: "string",
      minLength: 1,
      maxLength: 600,
      description: "In the user's language: what shows that it is reached, or what you need from the user.",
    },
  },
  required: ["state", "why"],
  additionalProperties: false,
} as const;

/**
 * Lets the model end the goal of the user. The session process counts the runs and begins them.
 * Whatever is said here can only end them earlier, and the screen says that nobody has checked it.
 */
export function goal(pi: ExtensionAPI): void {
  pi.registerTool({
    name: "goal_report",
    label: "Goal",
    description: DESCRIPTION,
    parameters: PARAMETERS,
    async execute(_id, { state, why }, _signal, _update, ctx) {
      ctx.ui.setStatus("goal", `${state}\n${why}`);
      return {
        content: [{ type: "text", text: "The user sees it. The goal ends with this turn." }],
        details: {},
        terminate: true,
      };
    },
  });
}
