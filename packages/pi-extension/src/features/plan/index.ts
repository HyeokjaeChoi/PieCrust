import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const KIND = "piecrust-plan";
const ON = `Plan mode is on: the user wants a plan and no change yet.
- Read, search and think. Do not change files, and start nothing that goes on in the background.
- Of the shell, only commands that read are let through. No push, new host or host command is.
- Ask the user if something about the task is open. When you know what to do, call propose_plan \
once with the whole plan, and stop there. The user accepts it, changes it or refuses it.`;
const OFF = "Plan mode is off now. You may change files again.";

const DESCRIPTION = `Only while plan mode is on: show the user your plan for the task, in the \
user's language, as short Markdown: what changes and where, in which order, how it is checked, \
and what is uncertain. It ends your turn.`;

const PARAMETERS = {
  type: "object",
  properties: { plan: { type: "string", minLength: 1, maxLength: 12000 } },
  required: ["plan"],
  additionalProperties: false,
} as const;

/** What a note holds, in bytes. */
const ROOM = 15 << 10;

/** Tools that change nothing, or only what this extension shows. */
const READING = new Set([
  ...["read", "grep", "find", "ls", "todo", "propose_plan", "propose_parts"],
  ...["job_output", "job_list", "ask_user", "remember", "explore", "web_search"],
  // Its own plan mode holds for an agent, and one that gives advice has no tools.
  ...["run_agent", "advice"],
]);

/** Programs that read, each with the arguments that make it write or run something. */
const NONE = /$^/;
const PROGRAMS = new Map<string, RegExp>([
  ...["cat", "cd", "cmp", "cut", "date", "diff", "du", "echo", "file", "grep", "head", "jq", "ls"].map(
    (name) => [name, NONE] as const,
  ),
  ...["nl", "pwd", "stat", "tail", "tr", "true", "uniq", "wc", "which"].map((name) => [name, NONE] as const),
  ["find", /^-(delete|exec|ok|f(print|ls))/],
  ["rg", /^--pre/],
  ["sort", /^(-\w*o|--output)/],
  ["tree", /^-o/],
]);
const GIT = new Set(["blame", "diff", "grep", "log", "ls-files", "ls-tree", "rev-parse", "show", "status"]);

/**
 * Whether a command of the shell looks as if it only reads. A program can do more than its name
 * says, so this keeps an honest model on the way and holds nothing back.
 */
export function onlyReads(command: string): boolean {
  const bare = command
    .replace(/'[^']*'|"[^"`$\\]*"/g, (quoted) => (/^.[\d,$;p]+.$/.test(quoted) ? quoted.slice(1, -1) : "Q"))
    .replace(/\d?>(&\d|\s*\/dev\/null)/g, " ");
  if (/[<>`(){}]/.test(bare)) return false;
  const parts = bare.split(/[|&;\n]+/).filter((part) => part.trim() !== "");
  return parts.every((part) => {
    const [program = "", ...rest] = part.trim().split(/\s+/);
    if (program === "git") return GIT.has(rest[0] ?? "") && !rest.some((word) => word.startsWith("--output"));
    if (program === "sed") return rest[0] === "-n" && /^[\d,$;p]+$/.test(rest[1] ?? "") && !rest.includes("-i");
    const writes = PROGRAMS.get(program);
    return writes !== undefined && !rest.some((word) => writes.test(word));
  });
}

/** A file that is there while the mode is on. The session process alone makes it. */
const MARK = fileURLToPath(new URL("../../../plan", import.meta.url));

/**
 * Keeps the model from changing anything while the user wants a plan, and tells it what to do
 * `instead`. The session process refuses what would leave the sandbox by itself. The rest is only
 * this: code inside can go around it.
 */
export function guard(pi: ExtensionAPI, instead: string, mark = MARK): void {
  pi.on("tool_call", ({ toolName, input }) => {
    if (!existsSync(mark) || READING.has(toolName)) return undefined;
    if (toolName === "bash" && onlyReads(String((input as { command?: unknown }).command))) return undefined;
    const what = toolName === "bash" ? "this command may change something" : `${toolName} is not for planning`;
    return { block: true, reason: `Plan mode is on, and ${what}. ${instead}` };
  });
}

export function plan(pi: ExtensionAPI, mark = MARK): void {
  const plans = (): boolean => existsSync(mark);
  guard(pi, "Go on reading, or call propose_plan.", mark);

  pi.on("before_agent_start", (_event, ctx) => {
    if (plans()) return { message: { customType: KIND, content: ON, display: false } };
    const last = ctx.sessionManager.getBranch().findLast((entry) => {
      return entry.type === "custom_message" && entry.customType === KIND;
    });
    const told = last?.type === "custom_message" && last.content === ON;
    return told ? { message: { customType: KIND, content: OFF, display: false } } : undefined;
  });

  pi.registerTool({
    name: "propose_plan",
    label: "Plan",
    description: DESCRIPTION,
    parameters: PARAMETERS,
    async execute(_id, { plan: text }, _signal, _update, ctx) {
      if (!plans()) throw new Error("Plan mode is off. Do the work, or answer the user in words.");
      if (Buffer.byteLength(text) > ROOM) throw new Error("The plan is too long. Make it shorter.");
      ctx.ui.setStatus("plan", text);
      return {
        content: [{ type: "text", text: "The user sees the plan and decides about it." }],
        details: {},
        terminate: true,
      };
    },
  });
}
