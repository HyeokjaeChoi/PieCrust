import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { hooks } from "../hooks/index.ts";
import { guard } from "../plan/index.ts";
import { search } from "../search/index.ts";

/**
 * What pi gets of ours when it runs one of the user's own agents (`roles.ts`): the plan mode, which
 * holds for all that the session runs, the web search, if the agent has it, and the hooks for its
 * tools. It has no tool that starts another agent, asks the user or runs something outside, so none
 * of that is loaded.
 */
export default function child(pi: ExtensionAPI): void {
  guard(pi, "Go on reading, and say in your answer what you would change.");
  search(pi);
  // The last, as in the main conversation.
  hooks(pi, undefined, true);
}
