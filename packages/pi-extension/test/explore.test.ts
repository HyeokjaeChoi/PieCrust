import assert from "node:assert/strict";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { after, test } from "node:test";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import child from "../src/features/explore/child.ts";
import { explore, missing, told } from "../src/features/explore/index.ts";
import { guard } from "../src/features/plan/index.ts";

/** In the place of `piecrust-inside`, as in the tests of the jobs. */
const WATCHER = `#!${process.execPath}
const [mode, ...words] = process.argv.slice(2);
if (process.platform === "linux" && words.shift() !== "3") process.exit(1);
const [program, , ...rest] = words;
if (mode !== "host") process.exit(1);
const line = new (require("node:net").Socket)({ fd: 3, allowHalfOpen: true });
const child = require("node:child_process").spawn(program, rest, { stdio: "inherit" });
let stopped = false;
// One that does not leave when asked is killed only after the grace of the watcher.
const grace = rest.at(-1).startsWith("Task: hang slow") ? 1000 : 0;
line.on("end", () => { stopped = true; setTimeout(() => child.kill("SIGKILL"), grace); }).resume();
child.on("exit", (code, signal) => {
  line.end(stopped ? "stopped\\n" : signal ? "killed 9\\n" : \`exited \${code}\\n\`);
});
`;

/** In the place of pi. The task says what it does. */
const PI = `
const args = process.argv.slice(2);
const task = args.at(-1).replace(/^Task: /, "");
require("node:fs").appendFileSync(__filename + ".args", JSON.stringify(args) + "\\n");
const say = (event) => process.stdout.write(JSON.stringify(event) + "\\n");
const usage = { input: 10, output: 20, cacheRead: 0, cacheWrite: 0, totalTokens: 30,
  cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0.0125 } };
const answer = (content, more = {}) => say({ type: "message_end", message: {
  role: "assistant", provider: "anthropic", model: "small", usage, content, stopReason: "stop", ...more } });
const call = { type: "toolCall", id: "1", name: "read", arguments: {} };
const reads = (path) => say({ type: "tool_execution_start", toolName: "read", args: { path } });
if (task.startsWith("hang")) {
  answer([{ type: "text", text: "so far" }, call]);
  reads("a/b.rs");
  setInterval(() => {}, 1000);
} else if (task.startsWith("loop")) {
  let turns = 0;
  const turn = () => { answer([call, { type: "text", text: "turn " + ++turns }]); setTimeout(turn, 5); };
  turn();
} else if (task.startsWith("fail")) {
  answer([], { stopReason: "error", errorMessage: "overloaded" });
  process.exitCode = 1;
} else if (task.startsWith("long")) {
  answer([{ type: "text", text: "é".repeat(20000) }]);
} else if (task.startsWith("noise")) {
  process.stdout.write("x".repeat(2 << 20) + "\\nnot json\\n[1]\\nnull\\n");
  answer([{ type: "text", text: "after the noise" }]);
} else {
  reads("src/lib.rs");
  say({ type: "message_end", message: { role: "toolResult", content: [{ type: "text", text: "secret of a file" }] } });
  answer([{ type: "text", text: "found in src/lib.rs:3" }]);
}
`;

const place = mkdtempSync(join(tmpdir(), "explore-"));
process.env.PIECRUST_INSIDE = join(place, "watcher.cjs");
writeFileSync(process.env.PIECRUST_INSIDE, WATCHER);
chmodSync(process.env.PIECRUST_INSIDE, 0o755);
const pi = join(place, "pi.cjs");
writeFileSync(pi, PI);
process.argv[1] = pi;

/** A `PATH` that holds these programs and nothing else. */
function path(...programs: string[]): string {
  const folder = mkdtempSync(join(place, "path-"));
  mkdirSync(folder, { recursive: true });
  for (const program of programs) {
    writeFileSync(join(folder, program), "#!/bin/sh\nexit 0\n");
    chmodSync(join(folder, program), 0o755);
  }
  return folder;
}
const real = process.env.PATH ?? "";
process.env.PATH = `${path("rg", "fd")}${delimiter}${real}`;
after(() => rmSync(place, { recursive: true }));

const watched = { skip: process.platform === "win32", timeout: 30_000 };

type Result = { content: { text: string }[] };
type Execute = (
  id: string,
  params: unknown,
  signal: AbortSignal | undefined,
  update: ((result: Result) => void) | undefined,
  ctx: unknown,
) => Promise<Result>;

/** pi, as far as the explorers need it. */
class Pi {
  tools = new Map<string, { execute: Execute; description: string; executionMode?: string }>();
  active: string[] = [];
  handlers = new Map<string, (event: unknown, ctx: unknown) => unknown>();
  notes: string[] = [];
  updates: string[] = [];
  used: { kind: string; provider: string; model: string; usage: { totalTokens: number } }[] = [];
  ctx = {
    cwd: place,
    model: { provider: "anthropic", id: "big" },
    modelRegistry: {
      getAvailable: () => [
        { provider: "anthropic", id: "big" },
        { provider: "anthropic", id: "small" },
        { provider: "anthropic", id: "strong" },
        { provider: "minimax", id: "other" },
      ],
    },
    ui: { setStatus: (key: string, text: string) => this.notes.push(`${key} ${text}`) },
  };

  constructor(limits?: { turns: number; milliseconds: number }, ro = place) {
    explore(
      {
        registerTool: (tool: { name: string; execute: Execute; description: string }) => {
          this.tools.set(tool.name, tool);
          this.active.push(tool.name);
        },
        on: (name: string, handler: (event: unknown, ctx: unknown) => unknown) => {
          const before = this.handlers.get(name);
          this.handlers.set(name, (event, ctx) => before?.(event, ctx) ?? handler(event, ctx));
        },
        getActiveTools: () => [...this.active],
        setActiveTools: (names: string[]) => (this.active = names),
        getThinkingLevel: () => "medium",
        appendUsage: (record: never) => this.used.push(record),
      } as unknown as ExtensionAPI,
      limits,
      ro,
    );
    this.handlers.get("session_start")?.({}, this.ctx);
  }

  call(tasks: object[], signal?: AbortSignal): Promise<string> {
    return this.use("explore", { tasks }, signal);
  }

  async use(tool: string, params: object, signal?: AbortSignal): Promise<string> {
    const update = (result: Result) => this.updates.push(result.content[0]?.text ?? "");
    const found = this.tools.get(tool);
    assert(found, tool);
    const { content } = await found.execute("1", params, signal, update, this.ctx);
    return content[0]?.text ?? "";
  }

  /** The user writes something, and a run begins. */
  says(text: string): void {
    this.handlers.get("input")?.({ text, source: "rpc" }, this.ctx);
    this.handlers.get("before_agent_start")?.({}, this.ctx);
  }

  stop(id: number): unknown {
    return this.handlers.get("input")?.({ text: `/piecrust-job-stop explorer ${id}` }, this.ctx);
  }

  note(): {
    missing: string[];
    explorers: { id: number; model: string; role?: unknown; command: string; state: unknown; output: string[] }[];
  } {
    const last = this.notes.at(-1);
    assert(last && last.startsWith("explore "));
    return JSON.parse(last.slice("explore ".length));
  }

  /** Until all of these have read their file. */
  reading(count: number): Promise<void> {
    return this.until(
      ({ explorers }) =>
        explorers.length === count && explorers.every((one) => one.output.includes("read a/b.rs")),
    );
  }

  /** Until the note says this. */
  async until(holds: (note: ReturnType<Pi["note"]>) => boolean): Promise<void> {
    while (!holds(this.note())) await new Promise((resolve) => setTimeout(resolve, 20));
  }
}

function argsOfLast(count: number): string[][] {
  const lines = readFileSync(`${pi}.args`, "utf8").trim().split("\n");
  return lines.slice(-count).map((line) => JSON.parse(line) as string[]);
}

function after_(args: string[], flag: string): string | undefined {
  const at = args.indexOf(flag);
  return at < 0 ? undefined : args[at + 1];
}

test("an explorer gets only tools that read, and no extension, session or approval", watched, async () => {
  const at = new Pi();
  const answer = await at.call([{ task: "-x find it" }, { task: "@file", model: "anthropic/small" }]);
  const [one, two] = argsOfLast(2).toSorted((a) => (a.at(-1) === "Task: -x find it" ? -1 : 1));
  assert(one && two);
  for (const args of [one, two]) {
    for (const flag of ["--no-session", "--no-approve", "--no-context-files", "--offline"]) {
      assert(args.includes(flag), flag);
    }
    for (const flag of ["--no-extensions", "--no-skills", "--no-prompt-templates", "-p"]) {
      assert(args.includes(flag), flag);
    }
    assert(!args.includes("--extension") && !args.includes("--session-dir"));
    assert.equal(after_(args, "--mode"), "json");
    assert.equal(after_(args, "--tools"), "read,ls,grep,find");
  }
  // Never taken for a flag or for a file to attach.
  assert.equal(one.at(-1), "Task: -x find it");
  assert.equal(two.at(-1), "Task: @file");
  assert.equal(after_(one, "--model"), "anthropic/big");
  assert.equal(after_(two, "--model"), "anthropic/small");
  assert.match(answer, /found in src\/lib\.rs:3/);
  // S1: no word of this promises what only the tools hold.
  assert.doesNotMatch(at.tools.get("explore")?.description ?? "", /read.only/i);
  assert.match(at.tools.get("explore")?.description ?? "", /set up only to read/);
});

test("a model that is not there starts nothing", watched, async () => {
  const at = new Pi();
  await assert.rejects(at.call([{ task: "a" }, { task: "b", model: "anthropic/huge" }]), /anthropic\/small/);
  // Nor one of a maker that the user has not chosen.
  await assert.rejects(at.call([{ task: "a", model: "minimax/other" }]), /has chosen a model of anthropic/);
  assert.deepEqual(at.note().explorers, []);
});

test("searching says which program is missing, and only what is there is given", watched, async () => {
  const before = process.env.PATH;
  try {
    for (const [programs, absent, tools] of [
      [["rg"], ["fd"], "read,ls,grep"],
      [["fd"], ["rg"], "read,ls,find"],
      [["fdfind"], ["rg"], "read,ls,find"],
      [[], ["rg", "fd"], "read,ls"],
      [["rg", "fd"], [], "read,ls,grep,find"],
    ] as const) {
      process.env.PATH = path(...programs);
      assert.deepEqual(missing(), absent);
      const at = new Pi();
      // Before any explorer: the user sees it from the start.
      assert.deepEqual(at.note(), { missing: absent, explorers: [] });
      const answer = await at.call([{ task: "find it" }]);
      assert.equal(after_(argsOfLast(1)[0] ?? [], "--tools"), tools);
      assert.equal(/without searching|cannot search/.test(answer), absent.length > 0, answer);
    }
  } finally {
    process.env.PATH = before;
  }
});

test("each explorer is shown with its model, its task and how it goes", watched, async () => {
  const at = new Pi();
  await at.call([{ task: "find it" }]);
  const [one] = at.note().explorers;
  assert(one);
  assert.equal(one.id, 1);
  assert.equal(one.command, "find it");
  assert.equal(one.state, "Done");
  // What it said it used, not what was asked for.
  assert.equal(one.model, "anthropic/small");
  assert.deepEqual(one.output, ["read src/lib.rs", "found in src/lib.rs:3", "1 turns · 30 tokens · $0.0125"]);
  assert(!at.notes.join().includes("secret of a file"));
  assert(at.updates.some((update) => update.includes("read src/lib.rs")), at.updates.join("|"));
});

test("what each explorer used counts to the session, also of one that failed or was stopped", watched, async () => {
  const at = new Pi();
  const all = at.call([{ task: "find" }, { task: "fail" }, { task: "hang" }]);
  await at.until(({ explorers }) => explorers.some((one) => one.output.includes("read a/b.rs")));
  at.stop(3);
  const answer = await all;
  assert.equal(at.used.length, 3);
  for (const record of at.used) {
    assert.deepEqual(
      [record.kind, record.provider, record.model, record.usage.totalTokens],
      ["explore", "anthropic", "small", 30],
    );
  }
  assert.match(answer, /failed: overloaded/);
});

test("the stop of the user ends one explorer while its tool runs, and no other", watched, async () => {
  const at = new Pi();
  const all = at.call([{ task: "hang one" }, { task: "hang two" }]);
  await at.reading(2);
  assert.deepEqual(at.stop(1), { action: "handled" });
  await at.until(({ explorers }) => explorers.some((one) => one.state === "Stopped"));
  const states = new Map(at.note().explorers.map((one) => [one.id, one.state]));
  assert.deepEqual([states.get(1), states.get(2)], ["Stopped", "Running"]);
  // No word of the user, also when there is nothing to stop.
  assert.deepEqual(at.stop(99), { action: "handled" });
  assert.equal(at.handlers.get("input")?.({ text: "/piecrust-job-stop 2" }, at.ctx), undefined);
  at.stop(2);
  assert.match(await all, /stopped by the user[\s\S]*so far/);
});

test("the stop of the run ends all of its explorers", watched, async () => {
  const at = new Pi();
  const run = new AbortController();
  const all = at.call([{ task: "hang one" }, { task: "hang two" }], run.signal);
  await at.reading(2);
  run.abort();
  await all;
  await at.until(({ explorers }) => explorers.every((one) => one.state === "Stopped"));
  assert.equal(at.note().explorers.length, 2);
  const over = new AbortController();
  over.abort();
  await assert.rejects(at.call([{ task: "a" }], over.signal));
});

// Pi has to be idle soon after the stop of a run, or the session ends.
test("a stopped run does not wait for an explorer that does not leave", watched, async () => {
  const at = new Pi();
  const run = new AbortController();
  const all = at.call([{ task: "hang slow" }], run.signal);
  await at.reading(1);
  run.abort();
  assert.match(await all, /stopped with the run[\s\S]*so far/);
  const updates = at.updates.length;
  assert.equal(at.note().explorers[0]?.state, "Running");
  await at.until(({ explorers }) => explorers[0]?.state === "Stopped");
  // Nothing more for a call that is over.
  assert.equal(at.updates.length, updates);
});

test("an explorer ends when its time or its turns are up", watched, async (t) => {
  // While a tool of it runs. Its time is up once it has said something, however long it took to start.
  const late = new Pi({ turns: 40, milliseconds: 54_321 });
  const timers = t.mock.method(globalThis, "setTimeout");
  const answers = late.call([{ task: "hang" }]);
  await late.reading(1);
  const limits = timers.mock.calls.filter(({ arguments: [, time] }) => time === 54_321);
  timers.mock.restore();
  assert.equal(limits.length, 1);
  limits[0]?.arguments[0]();
  assert.match(await answers, /limit[\s\S]*so far/);
  assert.equal(late.note().explorers[0]?.state, "Limit");

  const long = new Pi({ turns: 3, milliseconds: 60_000 });
  const answer = await long.call([{ task: "loop" }]);
  assert.match(answer, /limit/);
  assert.equal(long.note().explorers[0]?.state, "Limit");
  // Nothing after the third turn is paid for or believed.
  assert.equal(long.used.length, 3);
});

test("no more than four explorers run at once, and no more than sixteen are kept", watched, async () => {
  const at = new Pi();
  const run = new AbortController();
  const four = at.call([1, 2, 3, 4].map((n) => ({ task: `hang ${n}` })), run.signal);
  await assert.rejects(at.call([{ task: "find" }]), /4 explorers/);
  run.abort();
  await four;
  await at.until(
    ({ explorers }) => explorers.length === 4 && explorers.every((one) => one.state === "Stopped"),
  );
  for (let at_ = 0; at_ < 4; at_++) await at.call([1, 2, 3, 4].map(() => ({ task: "find" })));
  const ids = at.note().explorers.map((one) => one.id);
  assert.equal(ids.length, 16);
  assert.equal(ids[0], 20);
});

test("what an explorer says is cut, and a line without an end is not kept", watched, async () => {
  const at = new Pi();
  const long = await at.call([{ task: "long" }]);
  assert(Buffer.byteLength(long) < 18 << 10, `${Buffer.byteLength(long)}`);
  assert.match(long, /cut here/);
  assert.match(await at.call([{ task: "noise" }]), /after the noise/);
});

test("the note is what the session process reads", () => {
  const output = (text: string) => ({ from: 0, bytes: Buffer.from(text) });
  const explorers = [
    { id: 1, model: "anthropic/small", command: "a", state: "NotStarted" as const, until: 5, output: output("") },
    { id: 2, model: "x\ny", command: "a\nb", state: "Stopped" as const, until: 5, output: output("") },
    { id: 3, model: "anthropic/small", command: "b", state: "Failed" as const, until: 5, output: output("overloaded") },
    { id: 4, model: "anthropic/small", command: "c", state: "Limit" as const, until: 605, output: output("so far") },
    { id: 5, model: "anthropic/small", role: "Advice" as const, command: "d", state: "Done" as const, until: 70, output: output("read a\nfound") },
    { id: 6, model: "anthropic/big", role: { Agent: "looks" }, command: "find it", state: "Running" as const, until: undefined, output: output("read src") },
  ].map((one) => ({ since: 5, ...one }));
  const fixture = new URL("../../../crates/protocol/tests/fixtures/explore_note.json", import.meta.url);
  assert.equal(told(["rg"], explorers), readFileSync(fixture, "utf8").trimEnd());
});

/** What the session process writes beside the extension: agents, and who is stronger than whom. */
function ro(advice = false): string {
  const folder = mkdtempSync(join(place, "ro-"));
  const own = (name: string, tools: string[], changes = false, model: string | null = null) => {
    return { name, about: `about ${name}`, model, tools, changes };
  };
  const agents = [
    own("looks", ["read", "grep", "web_search"], false, "anthropic/small"),
    own("fixes", ["read", "edit"], true),
    own("thinks", []),
    own("other", ["read"], false, "minimax/other"),
    own("gone", ["read"], false, "anthropic/gone"),
  ];
  const advisors = { "anthropic/big": "anthropic/strong" };
  writeFileSync(join(folder, "agents.json"), JSON.stringify({ agents, advisors }));
  if (advice) writeFileSync(join(folder, "advice"), "");
  return folder;
}

test("an agent of the user gets another tool, prompt or model than its file says", watched, async () => {
  const folder = ro();
  const at = new Pi(undefined, folder);
  const tool = at.tools.get("run_agent");
  // Beside a call that is made with it, nothing else of the same answer runs.
  assert.equal(tool?.executionMode, "sequential");
  assert.match(tool?.description ?? "", /- looks \(read, grep, web_search\): about looks\n- fixes \(read, edit\)/);

  await at.use("run_agent", { tasks: [{ agent: "looks", task: "-x look" }] });
  await at.use("run_agent", { tasks: [{ agent: "fixes", task: "fix" }] });
  await at.use("run_agent", { tasks: [{ agent: "thinks", task: "think" }] });
  const [looks = [], fixes = [], thinks = []] = argsOfLast(3);
  assert.equal(after_(looks, "--tools"), "read,grep,web_search");
  assert.equal(after_(fixes, "--tools"), "read,edit");
  // An empty list would be all tools of pi.
  assert(thinks.includes("--no-tools") && !thinks.includes("--tools"));
  assert.deepEqual([looks, fixes].map((args) => after_(args, "--model")), ["anthropic/small", "anthropic/big"]);
  for (const [at_, args] of [looks, fixes, thinks].entries()) {
    for (const flag of ["--no-session", "--no-approve", "--no-context-files", "--no-extensions", "--no-skills"]) {
      assert(args.includes(flag), flag);
    }
    // Of ours only this one, which has no agents and no question to the user.
    const extensions = args.filter((_, place_) => args[place_ - 1] === "--extension");
    assert.equal(extensions.length, 1);
    assert.match(extensions[0] ?? "", /features\/explore\/child\.ts$/);
    const prompts = args.filter((_, place_) => args[place_ - 1] === "--append-system-prompt");
    assert.deepEqual(prompts.slice(0, 2), [join(folder, "instructions.md"), join(folder, "agents", `${at_}.md`)]);
    assert.equal(after_(args, "--thinking"), "medium");
  }
  assert.equal(looks.at(-1), "Task: -x look");
  assert.deepEqual(at.note().explorers.map((one) => one.role), [
    { Agent: "thinks" },
    { Agent: "fixes" },
    { Agent: "looks" },
  ]);
  assert(at.used.length === 3 && at.used.every(({ kind }) => kind === "agent"));
});

test("an agent asks a model that is not there, or a maker that the user has not chosen", watched, async () => {
  const at = new Pi(undefined, ro());
  const call = (agent: string) => at.use("run_agent", { tasks: [{ agent, task: "x" }] });
  await assert.rejects(call("other"), /has chosen a model of anthropic.*minimax\/other/);
  await assert.rejects(call("gone"), /no model anthropic\/gone/);
  await assert.rejects(call("nobody"), /no agent nobody/);
  assert.deepEqual(at.note().explorers, []);
});

test("an agent that changes files runs beside another one", watched, async () => {
  const at = new Pi(undefined, ro());
  const call = (...agents: string[]) => {
    const run = new AbortController();
    const over = at.use("run_agent", { tasks: agents.map((agent) => ({ agent, task: "hang" })) }, run.signal);
    return { over, stop: () => run.abort() };
  };
  await assert.rejects(call("fixes", "looks").over, /runs alone/);
  await assert.rejects(call("fixes", "fixes").over, /runs alone/);
  const fixes = call("fixes");
  await at.reading(1);
  await assert.rejects(call("looks").over, /runs alone/);
  await assert.rejects(at.call([{ task: "find" }]), /runs alone/);
  fixes.stop();
  await fixes.over;
  await at.until(({ explorers }) => explorers[0]?.state === "Stopped");
  const looks = call("looks");
  await at.until(({ explorers }) => explorers[0]?.output.includes("read a/b.rs") === true);
  await assert.rejects(call("fixes").over, /runs alone/);
  // The one that waits for its tool still counts with the explorers.
  await assert.rejects(at.call([1, 2, 3, 4].map(() => ({ task: "find" }))), /At most 4/);
  looks.stop();
  await looks.over;
  await at.until(({ explorers }) => explorers[0]?.state === "Stopped");
});

test("advice is offered or asked for while the user has not turned it on", watched, async () => {
  const folder = ro();
  const at = new Pi(undefined, folder);
  assert(!at.active.includes("advice"), at.active.join());
  await assert.rejects(at.use("advice", { question: "q" }), /turned advice off/);
  writeFileSync(join(folder, "advice"), "");
  at.says("go on");
  assert.deepEqual(at.active, ["explore", "run_agent", "advice"]);
  await at.use("advice", { question: "q" });
  rmSync(join(folder, "advice"));
  // At once, also in a run that goes on.
  await assert.rejects(at.use("advice", { question: "q" }), /turned advice off/);
  at.says("go on");
  assert.deepEqual(at.active, ["explore", "run_agent"]);
  assert.equal(at.note().explorers.length, 1);
});

test("advice comes from a weaker model, with tools, or with words that nobody chose", watched, async () => {
  const at = new Pi(undefined, ro(true));
  writeFileSync(join(place, "a file.rs"), "fn main() {}");
  const answer = await at.use("advice", { question: "-x why", context: "tried b", files: ["a file.rs"] });
  assert.match(answer, /^Advice 1 .*done\.\nQuestion: -x why/);
  const [args = []] = argsOfLast(1);
  assert.equal(after_(args, "--model"), "anthropic/strong");
  assert(args.includes("--no-tools") && !args.includes("--tools") && !args.includes("--extension"));
  // In the place of pi's own, which speaks of tools. Nothing else is said to it.
  assert.match(after_(args, "--system-prompt") ?? "", /asks you for advice/);
  assert(!args.includes("--append-system-prompt"));
  assert.deepEqual(args.slice(-2), [`@${join(place, "a file.rs")}`, "Question: -x why\n\nContext:\ntried b"]);
  const [one] = at.note().explorers;
  assert.deepEqual([one?.role, one?.command], ["Advice", "-x why"]);
  assert.deepEqual(at.used.map(({ kind }) => kind), ["advice"]);

  // A snapshot of a model is that model, and the strongest one has nobody to ask.
  at.ctx.model.id = "big-20260101";
  await at.use("advice", { question: "q" });
  at.ctx.model.id = "strong";
  await assert.rejects(at.use("advice", { question: "q" }), /no stronger model/);
});

test("more goes with a question for advice than the limits say, or more of them are asked", watched, async () => {
  const at = new Pi(undefined, ro(true));
  const ask = (files: string[] = []) => at.use("advice", { question: "q", files });
  writeFileSync(join(place, "large"), "x".repeat((256 << 10) + 1));
  await assert.rejects(ask(["large"]), /at most 256/);
  await assert.rejects(ask(["nothing"]), /not a file/);
  await assert.rejects(ask(["."]), /not a file/);
  await assert.rejects(ask(Array(11).fill("large")), /At most 10/);
  // What was not asked does not count.
  for (let count = 0; count < 3; count++) await ask();
  await assert.rejects(ask(), /3 times/);
  // The stop of a job is no message of the user, and neither is what the extension itself says.
  at.says("/piecrust-job-stop 1");
  at.handlers.get("input")?.({ text: "a job ended", source: "extension" }, at.ctx);
  await assert.rejects(ask(), /3 times/);
  // Nor is the message that lets a goal go on, unlike the one that begins it.
  at.says("[PieCrust goal, run 2 of 5] ...");
  await assert.rejects(ask(), /3 times/);
  at.says("[PieCrust goal, run 1 of 5] ...");
  await ask();
  for (let count = 0; count < 2; count++) await ask();
  await assert.rejects(ask(), /3 times/);
  at.says("and now?");
  await ask();
  for (let count = 0; count < 2; count++) await ask();
  await assert.rejects(ask(), /3 times/);
  // One that only looks like it is the user's. crates/core puts the line break before it.
  at.says("\n[PieCrust goal, run 2 of 5] ...");
  await ask();
});

test("the plan mode does not hold in an agent, also when it is turned on while that runs", () => {
  type Call = (event: { toolName: string; input: unknown }) => { block?: boolean; reason?: string } | undefined;
  const calls: Call[] = [];
  const names: string[] = [];
  const at = {
    on: (name: string, handler: Call) => (assert.equal(name, "tool_call"), calls.push(handler)),
    registerTool: ({ name }: { name: string }) => names.push(name),
  } as unknown as ExtensionAPI;
  child(at);
  // It has the guard, and no tool that starts, asks or runs something outside.
  assert.deepEqual([calls.length, names], [1, ["web_search"]]);

  const mark = join(mkdtempSync(join(place, "plan-")), "plan");
  guard(at, "Say it.", mark);
  const call = (toolName: string, input: object = {}) => calls[1]?.({ toolName, input });
  assert.equal(call("write"), undefined);
  writeFileSync(mark, "");
  assert.equal(call("write")?.block, true);
  assert.match(call("edit")?.reason ?? "", /Plan mode is on.*Say it\.$/);
  assert.equal(call("bash", { command: "rm a" })?.block, true);
  assert.equal(call("bash", { command: "ls" }), undefined);
  assert.equal(call("read"), undefined);
});
