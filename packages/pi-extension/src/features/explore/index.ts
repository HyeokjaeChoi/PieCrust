import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";
import type { Duplex } from "node:stream";

import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";

import { cut, ended, note } from "../jobs/index.ts";
import { RO, advisor, agent, explorer, given, stronger, type Agent, type Role } from "./roles.ts";
import { GOES_ON_FOR_GOAL } from "../../shared/goal.ts";

/**
 * Models beside the one that the user talks to, each as a second pi inside the same sandbox:
 * explorers, the user's own agents and advice (`roles.ts`). They have the same rights as their
 * parent. What keeps an explorer to reading is only which tools it is given, so nothing may say
 * more than that it is set up only to read.
 */

/** When an explorer is stopped although it has more to say. */
export const LIMITS = { turns: 40, milliseconds: 10 * 60_000 };
/** How many run at once, of all kinds together, and how many are remembered. */
const MOST_AT_ONCE = 4;
const MOST_KEPT = 16;
/** Characters of a task, and bytes of an answer. */
const TASK = 8000;
const ANSWER = 16 << 10;
/** Characters of one line that an explorer writes. */
const LINE = 1 << 20;
/** Lines of what it did that are kept. */
const STEPS = 40;
/** Between two words to the user about all of them. */
const PAUSE = 1000;
/** Questions for advice in one message of the user. */
const MOST_ADVICE = 3;
/** Characters. With every one of them as long as can be, both still go into one argument. */
const QUESTION = 4000;
const CONTEXT = 24_000;

/** `piecrust_protocol::jobs` reads this name, the names of the programs and of a state. */
const KEY = "explore";
/** What a UI sends to stop one. It begins as the stop of a job, which is no word of the user. */
const STOP = /^\/piecrust-job-stop explorer (\d+)$/;

const DESCRIPTION = `Send up to ${MOST_AT_ONCE} explorers to look things up at the same time, and get \
back what they found. Use it to search and read across many files, so that they do not fill your \
context. Each explorer is a model of its own that is set up only to read: it has no tool that runs \
commands, changes files or asks the user. It knows nothing of this conversation, so say in each task \
all that it needs. For looking things up, give the cheapest model that can do it. An explorer is \
stopped after ${LIMITS.milliseconds / 60_000} minutes or ${LIMITS.turns} answers.`;

const ADVICE = `Ask a stronger model for advice on one hard question, and get back its answer. It \
costs more than you do, so keep it for what you cannot settle yourself: a decision that is hard to \
undo, or an error that you do not understand after trying. It has no tools and sees nothing of this \
conversation: give it the question, what you know and have tried, and the files that matter. At most \
${MOST_ADVICE} questions for each message of the user. You decide what to do with the answer.`;

function agents(all: Agent[]): string {
  const each = all.map(({ name, about, tools }) => `- ${name} (${tools.join(", ") || "no tools"}): ${about}`);
  return `Give tasks to agents that the user has written, and get back what they answer. An agent \
knows nothing of this conversation, so say in each task all that it needs. Up to ${MOST_AT_ONCE} run at \
the same time. One that has bash, edit or write runs alone: give it only one task, and look at what it \
changed afterwards. The agents:\n${each.join("\n")}`;
}

type Program = "rg" | "fd";
type State = "Running" | "Done" | "Failed" | "Limit" | "Stopped" | "NotStarted";
type Usage = Parameters<ExtensionAPI["appendUsage"]>[0]["usage"];
type Used = (record: Parameters<ExtensionAPI["appendUsage"]>[0]) => void;

/** pi's grep is `rg` and its find is `fd`. It fetches neither, as it runs offline. */
export function missing(): Program[] {
  const there = (name: string) => !spawnSync(name, ["--version"], { stdio: "ignore" }).error;
  const rg: Program[] = there("rg") ? [] : ["rg"];
  const fd: Program[] = there("fd") || there("fdfind") ? [] : ["fd"];
  return [...rg, ...fd];
}

/** Of these tools those that work here. */
function working(tools: string[], absent: Program[]): string[] {
  return tools.filter((tool) => !(tool === "grep" && absent.includes("rg")) && !(tool === "find" && absent.includes("fd")));
}

function searching(absent: Program[]): string {
  if (absent.length === 2) return "Without rg and fd the explorers read files and list folders, without searching.\n";
  if (absent[0] === "rg") return "Without rg the explorers cannot search what is in files.\n";
  if (absent[0] === "fd") return "Without fd the explorers cannot search for names of files.\n";
  return "";
}

/** What the user sees of all explorers, the newest first. */
export function told(absent: Program[], explorers: Parameters<typeof note>[0]): string {
  return `{"missing":${JSON.stringify(absent)},"explorers":${note(explorers)}}`;
}

function seconds(): number {
  return Math.floor(Date.now() / 1000);
}

class Explorer {
  readonly id: number;
  readonly of: Role;
  /** Its task, which the panel shows as it shows the command of a job. */
  readonly command: string;
  /** The one asked for, then the one that answered. */
  model: string;
  readonly since = seconds();
  until: number | undefined;
  state: State = "Running";
  answer = "";
  /** Resolves when nothing of it is left. */
  readonly over: Promise<void>;
  #steps: string[] = [];
  #turns = 0;
  #tokens = 0;
  #dollars = 0;
  #error = "";
  #why: "Stopped" | "Limit" | undefined;
  #line: Duplex | undefined;
  #used: Used;
  #changed: (ended?: boolean) => void;

  constructor(
    id: number,
    of: Role,
    task: string,
    /** What it is told, never taken for a flag or for a file. */
    says: string,
    directory: string,
    used: Used,
    changed: (ended?: boolean) => void,
  ) {
    this.id = id;
    this.of = of;
    this.command = task;
    this.model = of.model;
    this.#used = used;
    this.#changed = changed;
    // Our own watcher, as for a job: it gives pi a session of its own and ends all of that session.
    // The stdin of pi is closed: with an open one it waits for words and does nothing.
    const line = process.platform === "linux" ? ["3"] : [];
    const watcher = spawn(
      process.env.PIECRUST_INSIDE ?? "",
      [
        ...["host", ...line, process.execPath, process.execPath, process.argv[1] ?? ""],
        ...["--mode", "json", "-p", "--no-session", "--offline"],
        // Nothing of the workspace or of the user is loaded, and of ours nothing either: so it has
        // no explorers, no jobs and no question to the user.
        ...["--no-approve", "--no-context-files", "--no-extensions", "--no-skills", "--no-prompt-templates"],
        ...["--model", of.model, ...of.args, says],
      ],
      { cwd: directory, stdio: ["ignore", "pipe", "pipe", "pipe"] },
    );
    this.over = this.#follow(watcher);
  }

  get role(): Role["role"] {
    return this.of.role;
  }

  /** As the note has it: what it did, what it answered, and what that used. */
  get output(): { from: number; bytes: Buffer } {
    const used = this.#turns ? `${this.#turns} turns · ${this.#tokens} tokens · $${this.#dollars.toFixed(4)}` : "";
    const said = [...this.#steps, this.answer, this.#error, used].filter(Boolean).join("\n");
    return { from: 0, bytes: Buffer.from(said) };
  }

  get step(): string {
    return this.#steps.at(-1) ?? "";
  }

  get error(): string {
    return this.#error;
  }

  stop(why: "Stopped" | "Limit"): void {
    if (this.state !== "Running") return;
    this.#why ??= why;
    this.#line?.end();
  }

  /** One line of `--mode json`. */
  #take(line: string): void {
    type Message = {
      role?: string;
      provider?: string;
      model?: string;
      usage?: Usage;
      stopReason?: string;
      errorMessage?: string;
      content?: { type?: string; text?: string }[];
    };
    type Event = { type?: string; toolName?: string; args?: { path?: unknown; pattern?: unknown }; message?: Message };
    let event: Event | null;
    try {
      event = JSON.parse(line) as Event | null;
    } catch {
      return;
    }
    // Nothing comes after a stop: what is on its way then is not paid for again.
    if (this.#why) return;
    if (event?.type === "tool_execution_start") {
      const on = event.args?.pattern ?? event.args?.path;
      const step = `${event.toolName} ${typeof on === "string" ? on : ""}`;
      this.#steps = [...this.#steps, cut(step, 300)].slice(-STEPS);
      this.#changed();
      return;
    }
    const message = event?.message;
    if (event?.type !== "message_end" || message?.role !== "assistant") return;
    this.#turns++;
    const { provider = "", model = "", usage, content = [] } = message;
    this.model = provider && model ? `${provider}/${model}` : this.model;
    if (usage) {
      this.#tokens += usage.totalTokens;
      this.#dollars += usage.cost.total;
      // One for each answer, so that nothing is lost of one that is stopped.
      this.#used({ kind: this.of.kind, provider, model, usage });
    }
    const words = content.flatMap((part) => (part.type === "text" ? [part.text ?? ""] : [])).join("\n");
    if (words) {
      const bytes = Buffer.from(words);
      this.answer = bytes.length > ANSWER ? `${bytes.toString("utf8", 0, ANSWER)}\n(cut here)` : words;
    }
    this.#error = message.stopReason === "error" ? cut(message.errorMessage ?? "error", 500) : "";
    if (this.#turns >= this.of.limits.turns && content.some((part) => part.type === "toolCall")) {
      this.stop("Limit");
    }
    this.#changed();
  }

  async #follow(watcher: ChildProcess): Promise<void> {
    let report = "";
    let said = "";
    let failed = false;
    this.#line = watcher.stdio[3] as Duplex;
    this.#line.on("error", () => {});
    this.#line.on("data", (bytes: Buffer) => {
      report = (report + bytes.toString("latin1")).slice(0, 64);
    });
    let rest = "";
    let skips = false;
    watcher.stdout?.setEncoding("utf8").on("data", (text: string) => {
      const lines = (rest + text).split("\n");
      rest = lines.pop() ?? "";
      for (const line of lines) {
        if (skips) skips = false;
        else if (line.length <= LINE) this.#take(line);
      }
      // A line without an end is not kept.
      if (rest.length > LINE) [rest, skips] = ["", true];
    });
    watcher.stderr?.on("data", (bytes: Buffer) => {
      said = (said + bytes.toString("utf8")).slice(-500);
    });
    const limit = setTimeout(() => this.stop("Limit"), this.of.limits.milliseconds);
    await new Promise<void>((over) => {
      watcher.on("error", () => {
        failed = true;
        over();
      });
      watcher.on("close", () => over());
    });
    clearTimeout(limit);
    for (const stream of watcher.stdio) stream?.destroy();
    const how = ended(report);
    const done = typeof how === "object" && "Exited" in how && how.Exited === 0 && !this.#error;
    this.state = failed ? "NotStarted" : (this.#why ?? (done ? "Done" : "Failed"));
    if (this.state === "Failed") this.#error ||= said.trim() || "it ended without an answer";
    this.until = seconds();
    this.#changed(true);
  }
}

/** How one went, for the model. */
function words(explorer: Explorer): string {
  const { title, limits } = explorer.of;
  const went = {
    // Only a stopped run answers before all are over.
    Running: "stopped with the run. This is what it had",
    Done: "done",
    Failed: `failed: ${explorer.error}`,
    NotStarted: "could not be started",
    Stopped: "stopped by the user or with the run. This is what it had",
    Limit: `stopped at its limit of ${limits.milliseconds / 60_000} minutes or ${limits.turns} answers. This is what it had`,
  }[explorer.state];
  const head = `${title} ${explorer.id} (${explorer.model}), ${went}.\n${title === "Advice" ? "Question" : "Task"}: ${cut(explorer.command, 200)}`;
  return `${head}\n\n${explorer.answer || "It said nothing."}`;
}

type Update = (result: { content: { type: "text"; text: string }[]; details: object }) => void;

/** `ro` is the folder that only the session process writes. */
export function explore(pi: ExtensionAPI, limits = LIMITS, ro = RO): void {
  const { agents: own, advisors } = given(ro);
  const all: Explorer[] = [];
  let asked = 0;
  let last = 0;
  let ui: ExtensionContext["ui"] | undefined;
  let absent: Program[] = [];
  let pause: NodeJS.Timeout | undefined;
  let stale = false;

  /** `now`: one has ended, and the user reads at once how. */
  const show = (now = false): void => {
    if (now) clearTimeout(pause);
    stale = !now && pause !== undefined;
    if (stale) return;
    ui?.setStatus(KEY, told(absent, all));
    pause = setTimeout(() => {
      pause = undefined;
      if (stale) show();
    }, PAUSE).unref();
  };

  // Before any explorer: the user sees from the start whether searching is limited.
  pi.on("session_start", (_event, ctx) => {
    ui = ctx.ui;
    absent = missing();
    show();
  });

  // The tool is there only while the user lets the agent ask. The session process makes the mark.
  const offer = (): void => {
    const on = existsSync(join(ro, "advice"));
    const active = pi.getActiveTools();
    if (on === active.includes("advice")) return;
    pi.setActiveTools(on ? [...active, "advice"] : active.filter((name) => name !== "advice"));
  };
  pi.on("session_start", offer);
  pi.on("before_agent_start", offer);

  pi.on("input", ({ text, source }) => {
    const [, id] = STOP.exec(text) ?? [];
    if (id === undefined) {
      const ofUser = source !== "extension" && !text.startsWith("/piecrust-") && !GOES_ON_FOR_GOAL.test(text);
      if (ofUser) asked = 0;
      return;
    }
    all.find((one) => one.id === Number(id))?.stop("Stopped");
    return { action: "handled" };
  });

  /** The name of the model if it can be asked. What goes to another maker would be refused outside. */
  const known = (wanted: string | null | undefined, ctx: ExtensionContext): string => {
    const maker = ctx.model?.provider;
    const model = wanted ?? (ctx.model ? `${maker}/${ctx.model.id}` : "");
    const available = ctx.modelRegistry
      .getAvailable()
      .filter(({ provider }) => provider === maker)
      .map(({ provider, id }) => `${provider}/${id}`);
    if (available.includes(model)) return model;
    const why = model.startsWith(`${maker}/`) ? "There is no model" : `The user has chosen a model of ${maker}, and not of the maker of`;
    throw new Error(`${why} ${model}. These are there: ${available.join(", ")}`);
  };

  /** Starts them together and returns what all of them answered. */
  const run = async (
    tasks: { of: Role; task: string; says: string }[],
    signal: AbortSignal | undefined,
    update: Update | undefined,
    ctx: ExtensionContext,
  ): Promise<string> => {
    ui = ctx.ui;
    const running = all.filter((one) => one.state === "Running");
    if (running.length + tasks.length > MOST_AT_ONCE) {
      throw new Error(`At most ${MOST_AT_ONCE} explorers and agents run at once. Wait for the others.`);
    }
    const together = running.length > 0 || tasks.length > 1;
    if (running.some((one) => one.of.changes) || (together && tasks.some(({ of }) => of.changes))) {
      throw new Error("An agent that has bash, edit or write runs alone. Start one, and nothing beside it.");
    }
    let answered = false;
    const mine: Explorer[] = [];
    const tell = (ended?: boolean) => {
      show(ended);
      if (answered) return;
      const lines = mine.map((one) => `${one.id} · ${one.model} · ${one.state} · ${one.step}`);
      update?.({ content: [{ type: "text", text: lines.join("\n") }], details: {} });
    };
    for (const { of, task, says } of tasks) {
      const one = new Explorer(++last, of, task, says, ctx.cwd, (used) => pi.appendUsage(used), tell);
      mine.push(one);
      all.push(one);
    }
    // Those that run are the newest, so none of them is dropped.
    all.splice(0, Math.max(0, all.length - MOST_KEPT));
    tell();
    // A stopped run does not wait for them: pi has to be idle within seconds, or the session
    // ends, and one that does not leave when asked is killed only after a grace. What is left of
    // them goes with the run.
    const stopped = new Promise<void>((over) => {
      signal?.addEventListener("abort", () => {
        mine.forEach((one) => one.stop("Stopped"));
        over();
      });
    });
    await Promise.race([Promise.all(mine.map((one) => one.over)), stopped]);
    answered = true;
    return mine.map(words).join("\n\n");
  };

  pi.registerTool({
    name: "explore",
    label: "Explore",
    description: DESCRIPTION,
    parameters: {
      type: "object",
      properties: {
        tasks: {
          type: "array",
          minItems: 1,
          maxItems: MOST_AT_ONCE,
          items: {
            type: "object",
            properties: {
              task: { type: "string", minLength: 1, maxLength: TASK, description: "What to find out." },
              model: {
                type: "string",
                description: 'As "provider/id". Without it, your own. An unknown one gets you the list.',
              },
            },
            required: ["task"],
            additionalProperties: false,
          },
        },
      },
      required: ["tasks"],
      additionalProperties: false,
    } as const,
    async execute(_id, { tasks }, signal, update, ctx) {
      signal?.throwIfAborted();
      const tools = working(["read", "ls", "grep", "find"], absent);
      const each = tasks.map(({ task, model }) => {
        return { of: explorer(known(model, ctx), tools, limits), task, says: `Task: ${task}` };
      });
      const found = await run(each, signal, update, ctx);
      return { content: [{ type: "text", text: searching(absent) + found }], details: {} };
    },
  });

  if (own.length) {
    pi.registerTool({
      name: "run_agent",
      label: "Agent",
      description: agents(own),
      // Nothing that the same answer calls runs beside it: it may change files.
      executionMode: "sequential",
      parameters: {
        type: "object",
        properties: {
          tasks: {
            type: "array",
            minItems: 1,
            maxItems: MOST_AT_ONCE,
            items: {
              type: "object",
              properties: {
                agent: { type: "string", enum: own.map(({ name }) => name) },
                task: { type: "string", minLength: 1, maxLength: TASK, description: "What it has to do." },
              },
              required: ["agent", "task"],
              additionalProperties: false,
            },
          },
        },
        required: ["tasks"],
        additionalProperties: false,
      } as const,
      async execute(_id, { tasks }, signal, update, ctx) {
        signal?.throwIfAborted();
        const each = tasks.map(({ agent: name, task }) => {
          const at = own.findIndex((one) => one.name === name);
          const one = own[at];
          if (!one) throw new Error(`There is no agent ${name}.`);
          const model = known(one.model, ctx);
          const of = agent(one, at, ro, model, working(one.tools, absent), pi.getThinkingLevel());
          return { of, task, says: `Task: ${task}` };
        });
        return { content: [{ type: "text", text: await run(each, signal, update, ctx) }], details: {} };
      },
    });
  }

  pi.registerTool({
    name: "advice",
    label: "Advice",
    description: ADVICE,
    parameters: {
      type: "object",
      properties: {
        question: { type: "string", minLength: 1, maxLength: QUESTION },
        context: { type: "string", maxLength: CONTEXT, description: "What it has to know, and what you have tried." },
        files: { type: "array", items: { type: "string" }, description: "Paths of files that it gets whole." },
      },
      required: ["question"],
      additionalProperties: false,
    } as const,
    async execute(_id, { question, context, files = [] }, signal, update, ctx) {
      signal?.throwIfAborted();
      // The user may have turned it off since the run began.
      if (!existsSync(join(ro, "advice"))) throw new Error("The user has turned advice off. Go on without it.");
      const model = stronger(advisors, `${ctx.model?.provider}/${ctx.model?.id}`);
      if (!model) throw new Error("There is no stronger model than you to ask. Decide yourself, or ask the user.");
      const of = advisor(known(model, ctx), files, ctx.cwd);
      if (asked >= MOST_ADVICE) {
        throw new Error(`You have asked ${MOST_ADVICE} times since the user has written. Decide yourself, or ask the user.`);
      }
      asked++;
      const says = `Question: ${question}${context ? `\n\nContext:\n${context}` : ""}`;
      const answer = await run([{ of, task: question, says }], signal, update, ctx);
      return { content: [{ type: "text", text: answer }], details: {} };
    },
  });
}
