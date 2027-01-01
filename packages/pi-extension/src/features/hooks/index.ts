import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import type { Duplex } from "node:stream";
import { setImmediate as breath } from "node:timers/promises";
import { fileURLToPath } from "node:url";

import type { ExtensionAPI, ExtensionContext, InputEvent, InputEventResult } from "@earendil-works/pi-coding-agent";

import { cut, ended } from "../jobs/index.ts";

/** Bytes of the output of a hook, and characters of it that the model gets. */
const OUTPUT = 1 << 20;
const TEXT = 10_000;
/** Characters of one word to the user. */
const NOTICE = 2000;
/** How often hooks let the model go on after one message of the user. */
const GOES_ON = 5;
/** As `crates/core` begins the message of a run of a goal after the first. */
const GOES_ON_FOR_GOAL = /^\[PieCrust goal, run (?!1 of )\d+ of /;
/** So often in a row a hook runs out of time before it is left alone. */
const LATE = 3;
/** How long the output may still come when the hook is over. */
const LAST_WORDS = 1000;

/** `piecrust_protocol::plugins` reads this name, and the fields of a `Report`. */
const KEY = "hooks";
const KIND = "piecrust-hook";

type When = "SessionStart" | "UserPromptSubmit" | "PreToolUse" | "PostToolUse" | "Stop";

/** As `crates/boundary` writes it. */
export interface Hook {
  number: number;
  /** The name of the plugin, empty for the user's own. */
  source: string;
  when: When;
  matcher: string | null;
  command: string;
  args: string[] | null;
  seconds: number;
  /** If it fails, what it was asked about does not happen. */
  blocks: boolean;
  /** The folder of its plugin, and one that it may write. */
  root: string;
  data: string;
}

interface Given {
  /** The session process puts it into its own lines, so that no words that the user types are one. */
  secret: string;
  hooks: Hook[];
}

interface Report {
  times: number;
  millis: number;
  last: "done" | "blocked" | "failed" | "late" | "stopped";
  dropped: number;
  rests: boolean;
}

/** What came of one hook, or of all of one moment. */
interface Said {
  /** Why what it was asked about must not happen, or for `Stop` what is left to do. */
  block?: string;
  /** For the model. */
  add: string[];
  /** For the user. */
  tell: string[];
  /** Things that are not taken from a hook. */
  dropped: number;
  /** The one that wants to end here comes before those that want to go on. */
  ends?: true;
  /** What went wrong, for the user. */
  failed?: string;
}

interface Ran {
  end: "over" | "late" | "stopped";
  code: number | undefined;
  stdout: string;
  stderr: string;
}

/** What Claude Code calls the tools that hooks look for. */
const NAMES: Record<string, string> = { bash: "Bash", read: "Read", edit: "Edit", write: "Write" };

/** A list of names is held against each whole name. Anything else is a pattern that is found somewhere. */
export function matches(matcher: string | null, names: string[]): boolean {
  if (matcher === null) return true;
  if (/^[\w\- ,|]+$/.test(matcher)) {
    return matcher.split(/[|,]/).some((name) => names.includes(name.trim()));
  }
  const pattern = new RegExp(matcher);
  return names.some((name) => pattern.test(name));
}

const text = (value: unknown): string => (typeof value === "string" ? value.trim() : "");

/** What the hook wants, from its exit code and its output. It only ever makes things stricter. */
export function understood(when: When, { code, stdout, stderr }: Pick<Ran, "code" | "stdout" | "stderr">): Said {
  const said: Said = { add: [], tell: [], dropped: 0 };
  const objects = (why: string) => {
    if (when === "PostToolUse") said.add.push(why);
    else if (when !== "SessionStart") said.block = why;
    else said.failed = why;
  };
  if (code === 2) {
    objects(text(stderr) || "The hook gave no reason.");
    return said;
  }
  if (code !== 0) {
    const why = text(stderr).split("\n")[0];
    said.failed = [code === undefined ? "끝까지 돌지 못했습니다" : `종료 코드 ${code}`, why].filter(Boolean).join(": ");
    return said;
  }
  const output = stdout.trim();
  if (!output.startsWith("{")) {
    if (output && (when === "SessionStart" || when === "UserPromptSubmit")) said.add.push(output);
    return said;
  }
  let json: Record<string, unknown>;
  try {
    json = JSON.parse(output) as Record<string, unknown>;
  } catch {
    said.failed = "출력이 틀린 JSON입니다";
    return said;
  }
  const own = (json.hookSpecificOutput ?? {}) as Record<string, unknown>;
  const message = text(json.systemMessage);
  if (message) said.tell.push(message);
  if (text(own.additionalContext)) said.add.push(text(own.additionalContext));

  if (json.decision === "block") objects(text(json.reason) || message || "The hook gave no reason.");
  else if (json.decision !== undefined && json.decision !== null) said.dropped++;
  if (when === "PreToolUse" && own.permissionDecision !== undefined) {
    // Whoever wanted to ask a person does not get a yes out of nobody.
    if (own.permissionDecision === "allow") said.dropped++;
    else objects(text(own.permissionDecisionReason) || message || "The hook gave no reason.");
  }
  for (const change of ["updatedInput", "updatedToolOutput", "updatedMCPToolOutput"]) {
    if (own[change] !== undefined) said.dropped++;
  }
  if (json.continue === false) {
    const why = text(json.stopReason) || message || "The hook wants to stop here.";
    if (when === "Stop") {
      delete said.block;
      said.ends = true;
    } else if (when !== "SessionStart") objects(why);
  }
  return said;
}

/** Words of a hook. */
interface Added {
  by: Hook;
  text: string;
}
type TextPart = { type: "text"; text: string };

const name = ({ source }: Hook): string => source || "mine";

/** For the model, marked and no longer than it may be. */
function fromHook(by: Hook, said: string): string {
  const left = said.length - TEXT;
  return `[Hook ${name(by)}] ${cut(said, TEXT)}${left > 0 ? ` [${left} more characters are left out]` : ""}`;
}

/**
 * Runs one hook under our watcher, like a job: it gets a session of its own, and when it ends all
 * that it left behind ends too. Resolves as soon as nobody has to wait, and never throws.
 */
export function run(hook: Hook, input: object, directory: string, stop: AbortSignal): Promise<Ran> {
  const variables: Record<string, string> = {
    CLAUDE_PLUGIN_ROOT: hook.root,
    CLAUDE_PLUGIN_DATA: hook.data,
    CLAUDE_PROJECT_DIR: directory,
  };
  const filled = (word: string) => word.replace(/\$\{(CLAUDE_\w+)\}/g, (all, name: string) => variables[name] ?? all);
  // No shell takes the arguments apart. This one only looks the program up.
  const words = hook.args
    ? ["-c", 'exec "$0" "$@"', filled(hook.command), ...hook.args.map(filled)]
    : ["-c", hook.command];
  const line = process.platform === "linux" ? ["3"] : [];
  return new Promise((over) => {
    const out = { stdout: [] as Buffer[], stderr: [] as Buffer[] };
    let report = "";
    let size = 0;
    const settle = (end: Ran["end"], code?: number) => {
      clearTimeout(timer);
      stop.removeEventListener("abort", stopped);
      const read = (name: "stdout" | "stderr") => Buffer.concat(out[name]).toString();
      over({ end, code, stdout: read("stdout"), stderr: read("stderr") });
    };
    let leave = () => {};
    const stopped = () => {
      leave();
      settle("stopped");
    };
    const late = () => {
      leave();
      settle("late");
    };
    const timer = setTimeout(late, hook.seconds * 1000);
    if (stop.aborted) return stopped();
    stop.addEventListener("abort", stopped);
    try {
      mkdirSync(hook.data, { recursive: true });
      const watcher = spawn(process.env.PIECRUST_INSIDE ?? "", ["host", ...line, "/bin/bash", "bash", ...words], {
        cwd: directory,
        env: { ...process.env, ...variables },
        stdio: ["pipe", "pipe", "pipe", "pipe"],
      });
      const orders = watcher.stdio[3] as Duplex;
      // The watcher takes the end of the line for the order to end all of it.
      leave = () => orders.end();
      for (const stream of watcher.stdio) stream?.on("error", () => {});
      orders.on("data", (bytes: Buffer) => (report = (report + bytes.toString("latin1")).slice(0, 64)));
      for (const name of ["stdout", "stderr"] as const) {
        watcher[name]?.on("data", (bytes: Buffer) => {
          size += bytes.length;
          if (size <= OUTPUT) return void out[name].push(bytes);
          leave();
          out.stderr = [Buffer.from("출력이 1 MiB를 넘었습니다")];
          settle("over");
        });
      }
      const done = () => {
        const state = ended(report);
        settle("over", typeof state === "object" && "Exited" in state ? state.Exited : undefined);
        for (const stream of watcher.stdio) stream?.destroy();
      };
      watcher.on("error", (error) => {
        out.stderr = [Buffer.from(String(error))];
        done();
      });
      watcher.on("close", done);
      watcher.on("exit", () => setTimeout(done, LAST_WORDS).unref());
      // One that does not read it is not wrong.
      watcher.stdin?.end(JSON.stringify(input));
    } catch (error) {
      out.stderr = [Buffer.from(String(error))];
      settle("over");
    }
  });
}

/** What the tool gets, as Claude Code names it. */
function toolInput(toolName: string, input: Record<string, unknown>, directory: string): Record<string, unknown> {
  if (!["read", "edit", "write"].includes(toolName) || typeof input.path !== "string") return input;
  const { path, ...rest } = input;
  const real = path.replace(/^@/, "").replace(/^~(?=\/|$)/, homedir());
  // All that is replaced, for a hook that looks into it.
  const edits = Array.isArray(rest.edits) ? (rest.edits as Record<string, unknown>[]) : [];
  const all = (side: string) => edits.map((edit) => String(edit?.[side] ?? "")).join("\n");
  const strings = toolName === "edit" ? { old_string: all("oldText"), new_string: all("newText") } : {};
  return { file_path: resolve(directory, real), ...strings, ...rest };
}

/**
 * The hooks of the user and of plugins (ADR 0018). They are for convenience: code beside this can
 * go around them, so nothing that has to hold may rest on one. They can object, add words and let
 * the model go on. They never answer for the user, and never change what a tool gets or gave.
 *
 * `folder` is the one that only the session process writes. Register this last: what plan mode has
 * refused and what other features take for themselves is no matter of a hook.
 *
 * `toolsOnly` is for the child that runs an own agent (`explore/child.ts`): the hooks before and
 * after a tool hold there as well, and those of a session, a message or an end do not.
 */
export function hooks(
  pi: ExtensionAPI,
  folder = fileURLToPath(new URL("../../../", import.meta.url)),
  toolsOnly = false,
): void {
  const list = join(folder, "hooks.json");
  if (!existsSync(list)) return;
  const { secret, hooks: all } = JSON.parse(readFileSync(list, "utf8")) as Given;
  /** Before an abort, and before the messages that wait are taken back. */
  const stopLine = `/piecrust-hooks-stop ${secret}`;
  const backLine = `/piecrust-hooks-back ${secret}`;
  const reports = new Map<number, Report>();
  const row = new Map<number, number>();
  /** Hooks of which the user has heard that they fail. */
  const told = new Set<number>();
  /** The user has stopped the run. Until the next message no hook begins. */
  let halted = false;
  let stop = new AbortController();
  let back = new AbortController();
  let goesOn = 0;

  const turnedOff = (hook: Hook): boolean => {
    try {
      return (JSON.parse(readFileSync(join(folder, "hooks.off"), "utf8")) as string[]).includes(hook.source);
    } catch (error) {
      // Without the file all are on. One that cannot be read says nothing of what the user wants.
      return (error as NodeJS.ErrnoException).code !== "ENOENT";
    }
  };
  /** After the event, so that it stands below what it is about. */
  const notify = (ctx: ExtensionContext, hook: Hook, words: string, kind: "info" | "warning") => {
    setImmediate(() => ctx.ui.notify(`[훅 ${hook.source || "내 훅"}] ${cut(words, NOTICE)}`, kind));
  };

  async function one(hook: Hook, input: object, ctx: ExtensionContext, signal: AbortSignal): Promise<Said | "stopped"> {
    const began = performance.now();
    const ran = await run(hook, input, ctx.cwd, signal);
    const report = reports.get(hook.number) ?? { times: 0, millis: 0, last: "done", dropped: 0, rests: false };
    reports.set(hook.number, report);
    report.times++;
    report.millis = Math.round(performance.now() - began);
    const said: Said = ran.end === "over" ? understood(hook.when, ran) : { add: [], tell: [], dropped: 0 };
    if (ran.end === "late") {
      said.failed = `${hook.seconds}초가 지나도 끝나지 않았습니다`;
      row.set(hook.number, (row.get(hook.number) ?? 0) + 1);
      report.rests = !hook.blocks && (row.get(hook.number) ?? 0) >= LATE;
    } else if (ran.end === "over") row.delete(hook.number);
    if (said.failed !== undefined) {
      if (!told.has(hook.number)) notify(ctx, hook, `훅이 실패했습니다: ${said.failed}`, "warning");
      told.add(hook.number);
      if (hook.blocks && hook.when === "PostToolUse") said.add.push(`The hook failed: ${said.failed}`);
      else if (hook.blocks && hook.when !== "SessionStart") said.block = `The hook failed: ${said.failed}`;
    } else if (ran.end === "over") told.delete(hook.number);
    report.dropped += said.dropped;
    const last = said.block === undefined ? "done" : "blocked";
    report.last = ran.end !== "over" ? ran.end : said.failed === undefined ? last : "failed";
    if (report.rests) notify(ctx, hook, "시간이 거듭 넘어 이 세션에서는 돌리지 않습니다", "warning");
    ctx.ui.setStatus(KEY, JSON.stringify(Object.fromEntries(reports), null, 1));
    for (const words of said.tell) notify(ctx, hook, words, "info");
    return ran.end === "stopped" ? "stopped" : said;
  }

  /** Runs the hooks of this moment one after the other, up to the first that objects. */
  async function each(
    when: When,
    names: string[],
    fields: object,
    ctx: ExtensionContext,
    signals: (AbortSignal | undefined)[],
  ): Promise<{ block?: Added; add: Added[] } | "stopped"> {
    const add: Added[] = [];
    const signal = AbortSignal.any(signals.filter((signal) => signal !== undefined));
    const input = {
      session_id: ctx.sessionManager.getSessionId(),
      cwd: ctx.cwd,
      hook_event_name: when,
      permission_mode: existsSync(join(folder, "plan")) ? "plan" : "default",
      ...fields,
    };
    for (const hook of all) {
      if (hook.when !== when || reports.get(hook.number)?.rests || turnedOff(hook)) continue;
      try {
        if (!matches(hook.matcher, names)) continue;
      } catch {
        const why = `matcher를 읽을 수 없습니다: ${hook.matcher}`;
        if (!told.has(hook.number)) notify(ctx, hook, why, "warning");
        told.add(hook.number);
        if (hook.blocks && when === "PreToolUse") return { block: { by: hook, text: why }, add };
        continue;
      }
      if (halted || signal.aborted) return "stopped";
      const said = await one(hook, input, ctx, signal);
      if (said === "stopped") return "stopped";
      add.push(...said.add.map((text) => ({ by: hook, text })));
      if (said.ends) break;
      if (said.block !== undefined) return { block: { by: hook, text: said.block }, add };
    }
    return { add };
  }

  /** Our own mistake must not stop every tool, which is what pi makes of an error in some of these. */
  const safely =
    <E, R, More extends unknown[] = []>(handler: (event: E, ctx: ExtensionContext, ...more: More) => Promise<R | undefined>) =>
    async (event: E, ctx: ExtensionContext, ...more: More): Promise<R | undefined> => {
      try {
        return await handler(event, ctx, ...more);
      } catch (error) {
        ctx.ui.notify(`[훅] PieCrust의 오류로 훅을 돌리지 못했습니다: ${cut(String(error), NOTICE)}`, "warning");
        return undefined;
      }
    };

  pi.on("tool_call", safely(async (event, ctx) => {
    const { toolName } = event;
    const fields = {
      tool_name: NAMES[toolName] ?? toolName,
      tool_input: toolInput(toolName, event.input as Record<string, unknown>, ctx.cwd),
      tool_use_id: event.toolCallId,
    };
    const said = await each("PreToolUse", [fields.tool_name, toolName], fields, ctx, [stop.signal, ctx.signal]);
    if (said === "stopped") return { block: true, reason: "The user stopped the run." };
    if (said.block) return { block: true, reason: fromHook(said.block.by, said.block.text) };
    for (const { by, text } of said.add) notify(ctx, by, text, "info");
    return undefined;
  }));

  pi.on("tool_result", safely(async (event, ctx) => {
    const { toolName } = event;
    const output = event.content.map((part) => (part.type === "text" ? part.text : "")).join("");
    const fields = {
      tool_name: NAMES[toolName] ?? toolName,
      tool_input: toolInput(toolName, event.input, ctx.cwd),
      tool_use_id: event.toolCallId,
      tool_response: { output, is_error: event.isError },
    };
    const said = await each("PostToolUse", [fields.tool_name, toolName], fields, ctx, [stop.signal, ctx.signal]);
    if (said === "stopped" || said.add.length === 0) return undefined;
    const add = said.add.map(({ by, text }) => ({ type: "text" as const, text: fromHook(by, text) }));
    return { content: [...event.content, ...add] };
  }));

  if (toolsOnly) return;

  /** What the hooks at the start gave: the same text for the whole session. */
  let start: string | undefined;
  async function begin(ctx: ExtensionContext, signals: AbortSignal[]): Promise<boolean> {
    if (start !== undefined) return true;
    const again = ctx.sessionManager.getBranch().some((entry) => entry.type === "message");
    const source = again ? "resume" : "startup";
    const said = await each("SessionStart", [source], { source }, ctx, signals);
    if (said === "stopped") return false;
    start = said.add.map(({ by, text }) => fromHook(by, text)).join("\n\n");
    for (const { by, text } of said.add) notify(ctx, by, `세션 동안 모델에게 주는 글: ${text}`, "info");
    return true;
  }
  // They begin with the session, and the first message waits for them.
  let beginning: Promise<boolean> | undefined;
  pi.on("session_start", (_event, ctx) => {
    beginning = begin(ctx, [stop.signal]).catch(() => false);
  });

  pi.on("before_agent_start", (event) => {
    if (!start) return;
    const options = event.systemPromptOptions;
    options.sections = { ...options.sections, session_start_hooks: start };
  });

  /** The messages that pi has and has not taken up, with the words of hooks for each. */
  let passed: { text: string; mark: string | undefined; add: Added[] }[] = [];
  const marks = new RegExp(`<piecrust-hook-${secret}-\\d+>`, "g");
  let marked = 0;
  let before: Promise<unknown> = Promise.resolve();

  /** One message of the user. `handled` sends it back to them: PieCrust still has it. */
  const take = safely<InputEvent, InputEventResult, [AbortSignal[]]>(async (event, ctx, signals) => {
    const handled = { action: "handled" } as const;
    if (signals.some((signal) => signal.aborted)) return handled;
    const gone = new Promise<false>((over) => {
      AbortSignal.any(signals).addEventListener("abort", () => over(false), { once: true });
    });
    // Those that were stopped together with an earlier message begin again.
    const began = await Promise.race([beginning ?? false, gone]);
    if (!began && !(await begin(ctx, signals))) return handled;
    const said = await each("UserPromptSubmit", [], { prompt: event.text }, ctx, signals);
    if (said === "stopped") return handled;
    if (said.block) {
      notify(ctx, said.block.by, `메시지를 보내지 않았습니다: ${said.block.text}`, "warning");
      return handled;
    }
    goesOn = 0;
    // Glued to its end, because pi takes the arguments of a command apart. A command without any
    // must stay as it is: the mark would become a part of its name.
    const plain = said.add.length === 0 || isCommand(event.text.trim(), false);
    const mark = plain ? undefined : `<piecrust-hook-${secret}-${++marked}>`;
    passed.push({ text: event.text, mark, add: said.add });
    if (mark === undefined) return undefined;
    return { action: "transform", text: event.text + mark, ...(event.images && { images: event.images }) };
  });

  pi.on("input", (event, ctx) => {
    if (event.text === stopLine || event.text === backLine) {
      if (event.text === stopLine) {
        halted = true;
        stop.abort();
        stop = new AbortController();
      }
      back.abort();
      back = new AbortController();
      // pi lets go of all that waits. One that it has taken up already comes yet, and its mark
      // tells it from any other. A command has only its place in the row.
      passed = passed.filter(({ mark, text }) => mark !== undefined && !isCommand(text, true));
      return { action: "handled" };
    }
    if (event.source === "extension") return undefined;
    halted = false;
    // PieCrust's own message, which lets a goal go on: no hook of the user is asked about it, and
    // the count of times that a Stop hook lets the model go on is not begun anew.
    if (GOES_ON_FOR_GOAL.test(event.text)) return undefined;
    const signals = [stop.signal, back.signal];
    // In the order in which they were sent. The pause lets pi take up the one before.
    const mine = before.then(() => breath()).then(() => take(event, ctx, signals));
    before = mine;
    return mine;
  });

  // The words of hooks stand beside those of the user in a part of their own, which says so.
  pi.on("message_end", ({ message }, ctx) => {
    if (message.role !== "user") return undefined;
    const found: string[] = [];
    const parts = typeof message.content === "string" ? [{ type: "text" as const, text: message.content }] : message.content;
    const content: typeof parts = parts.map((part) => {
      if (part.type !== "text") return part;
      return { ...part, text: part.text.replace(marks, (mark) => (found.push(mark), "")) };
    });
    // Without a mark it is a message as it was typed, or a command, of which pi made another text.
    let at = passed.findIndex(({ mark }) => mark !== undefined && found.includes(mark));
    if (at < 0) at = passed.findIndex(({ mark, text }) => mark === undefined && text === textOf(content));
    if (at < 0) at = passed.findIndex(({ text }) => isCommand(text, true));
    const [one] = at < 0 ? [] : passed.splice(at, 1);
    for (const { by, text } of one?.add ?? []) {
      content.push({ type: "text", text: fromHook(by, text), hook: name(by) } as TextPart);
      notify(ctx, by, text, "info");
    }
    if (found.length === 0 && !one?.add.length) return undefined;
    return { message: { ...message, content } };
  });

  pi.on("agent_before_settle", safely(async (event, ctx) => {
    if (event.outcome !== "completed" || existsSync(join(folder, "plan"))) return undefined;
    const last = ctx.sessionManager.getBranch().findLast((entry) => entry.type === "message");
    const answer = last?.type === "message" && "content" in last.message ? last.message.content : [];
    const said = await each("Stop", [], { stop_hook_active: goesOn > 0, last_assistant_message: textOf(answer) }, ctx, [stop.signal]);
    if (said === "stopped") return undefined;
    for (const { by, text } of said.add) notify(ctx, by, text, "info");
    if (!said.block) return undefined;
    const { by, text } = said.block;
    if (goesOn === GOES_ON) {
      notify(ctx, by, `${GOES_ON}번 이어서 일하게 했습니다. 더 이어 가지 않습니다: ${text}`, "warning");
      return undefined;
    }
    goesOn++;
    notify(ctx, by, `이어서 일하게 합니다: ${text}`, "info");
    const entry = { type: "custom_message", customType: KIND, content: fromHook(by, text), display: false } as const;
    return { entries: [entry], continue: true };
  }));
}

/** All text of a message. */
function textOf(content: unknown): string {
  const parts = Array.isArray(content) ? (content as { type: string; text?: string }[]) : [];
  return parts.map((part) => (part.type === "text" ? (part.text ?? "") : "")).join("");
}

/** Whether pi may put a template or a skill in the place of this message. */
function isCommand(text: string, withArguments: boolean): boolean {
  return withArguments ? text.startsWith("/") : /^\/\S+$/.test(text);
}
