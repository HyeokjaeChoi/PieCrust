import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const DESCRIPTION = `Propose the title and the body of a pull request on GitHub for a branch that \
you have pushed in this session. It is only a proposal: nothing is sent, the user may change it, opens \
the pull request themselves or does not, and you are not told. Use it when the user wants a pull \
request. There is no other way to open one from here. Never put a secret in it.`;

/** As `MAX_TITLE` and `MAX_BODY` in `crates/policy/src/pull.rs`. */
const PARAMETERS = {
  type: "object",
  properties: {
    title: { type: "string", minLength: 1, maxLength: 256, description: "One line." },
    body: { type: "string", maxLength: 65536, description: "Markdown." },
  },
  required: ["title", "body"],
  additionalProperties: false,
} as const;

/**
 * A pull request that the model would like to have. Nothing happens here: the UI reads the call from
 * the conversation into its form, and the user sends that, or does not.
 */
export function proposePullRequest(pi: ExtensionAPI): void {
  pi.registerTool({
    name: "propose_pull_request",
    label: "Propose a pull request",
    description: DESCRIPTION,
    parameters: PARAMETERS,
    async execute(_id, { title }) {
      if (/[\r\n]/.test(title)) throw new Error("The title has more than one line.");
      const said = "Proposed. Nothing was sent: the user decides whether to open the pull request.";
      return { content: [{ type: "text", text: said }], details: {} };
    },
  });
}
