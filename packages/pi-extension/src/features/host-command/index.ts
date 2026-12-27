import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { askProxy } from "../../shared/ask-proxy.ts";

const DESCRIPTION = `Run one program on the host, outside the sandbox, for work that the sandbox \
cannot do, like docker or xcrun simctl. The user is asked every time and sees exactly this \
command, so an answer can take long, and a refusal is final: do not ask for the same command again.
- There is no shell: no pipes, redirections, globs or variables. Give each argument by itself.
- There is no terminal and no input.
- When the program ends, everything that it left in the background is ended too.
- You get its exit status and the last 50 KB of its output.
- git does not run on the host. gh runs only with the directory "empty", so name the repository \
with --repo, and the branch with --head.`;

/** The names are those of `piecrust_policy::host_command::Request`, which refuses any other. */
const PARAMETERS = {
  type: "object",
  properties: {
    program: {
      type: "string",
      description: "A plain name like docker. It is looked up on the host's PATH, not in the workspace.",
    },
    arguments: { type: "array", items: { type: "string" } },
    directory: {
      type: "string",
      enum: ["workspace", "empty"],
      description:
        "Where it runs: in the root of the workspace, or in a new empty directory for a program that needs no files of it.",
    },
  },
  required: ["program", "arguments", "directory"],
  additionalProperties: false,
} as const;

/** A tool that asks the session process for a command, and passes on what it says. */
export function hostCommand(pi: ExtensionAPI): void {
  pi.registerTool({
    name: "host_command",
    label: "Host command",
    description: DESCRIPTION,
    parameters: PARAMETERS,
    execute: (_id, { program, arguments: list, directory }, signal) =>
      askProxy("/host-command", { program, arguments: list, directory }, signal),
  });
}
