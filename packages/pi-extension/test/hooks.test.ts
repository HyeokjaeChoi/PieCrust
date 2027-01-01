import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { setImmediate as breath, setTimeout as sleep } from "node:timers/promises";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { hooks, matches, type Hook } from "../src/features/hooks/index.ts";

/** In the place of `piecrust-inside`. It passes stdin through, and kills with the end of the line. */
const WATCHER = `#!${process.execPath}
const [mode, ...words] = process.argv.slice(2);
// On Linux the number of the descriptor of the line comes first.
if (process.platform === "linux" && words.shift() !== "3") process.exit(1);
const [shell, , ...rest] = words;
if (mode !== "host") process.exit(1);
const line = new (require("node:net").Socket)({ fd: 3, allowHalfOpen: true });
const child = require("node:child_process").spawn(shell, rest, { stdio: "inherit" });
let stopped = false;
line.on("end", () => { stopped = true; child.kill("SIGKILL"); }).resume();
child.on("exit", (code, signal) => {
  line.end(stopped ? "stopped\\n" : signal ? "killed 9\\n" : \`exited \${code}\\n\`);
});
`;
const place = mkdtempSync(join(tmpdir(), "hooks-"));
process.env.PIECRUST_INSIDE = join(place, "watcher.cjs");
writeFileSync(process.env.PIECRUST_INSIDE, WATCHER);
chmodSync(process.env.PIECRUST_INSIDE, 0o755);
after(() => rmSync(place, { recursive: true }));

/** Windows starts no script by its first line. There the extension runs in WSL2, as on Linux. */
const watched = { skip: process.platform === "win32" };

const SECRET = "s3cret";
const STOP = `/piecrust-hooks-stop ${SECRET}`;
const BACK = `/piecrust-hooks-back ${SECRET}`;
const HANDLED = { action: "handled" };

type Part = { type: string; text?: string; hook?: string; data?: string };
type Blocked = { block: boolean; reason: string } | undefined;
type Sent = { action: string; text?: string; images?: unknown } | undefined;
type Settled = { continue: boolean; entries: { content: string }[] } | undefined;

/** pi, as far as the hooks need it. Each has a folder of its own, which is also the workspace. */
class Pi {
  folder = mkdtempSync(join(place, "t-"));
  handlers = new Map<string, (event: unknown, ctx: unknown) => unknown>();
  notices: string[] = [];
  status = "{}";
  branch: { type: string; message?: unknown }[] = [];
  ctx = {
    cwd: this.folder,
    signal: undefined,
    ui: {
      setStatus: (_key: string, text: string) => (this.status = text),
      notify: (words: string) => this.notices.push(words),
    },
    sessionManager: { getSessionId: () => "session-1", getBranch: () => this.branch },
  };

  constructor(list: Partial<Hook>[]) {
    const all = list.map((hook, at) => ({
      number: at + 1,
      source: "",
      when: "PreToolUse",
      matcher: null,
      command: "true",
      args: null,
      // Long enough for any test, and a stop that does not work fails instead of hanging.
      seconds: 30,
      blocks: false,
      root: this.folder,
      data: join(this.folder, "data"),
      ...hook,
    }));
    this.write("hooks.json", JSON.stringify({ secret: SECRET, hooks: all }));
    const api = { on: (name: string, handler: never) => this.handlers.set(name, handler) };
    hooks(api as unknown as ExtensionAPI, this.folder);
  }

  path(file: string): string {
    return join(this.folder, file);
  }
  write(file: string, text: string): void {
    writeFileSync(this.path(file), text);
  }
  read(file: string): string {
    return readFileSync(this.path(file), "utf8");
  }
  has(file: string): boolean {
    return existsSync(this.path(file));
  }
  /** Until a hook says that it runs. */
  async runs(file: string): Promise<void> {
    while (!this.has(file)) await sleep(10);
  }

  async emit<R>(name: string, event: object, ctx: object = this.ctx): Promise<R> {
    const handler = this.handlers.get(name);
    assert(handler, name);
    return handler(event, ctx) as R;
  }
  start(): void {
    void this.emit("session_start", {});
  }
  input(text: string, more: object = {}): Promise<Sent> {
    return this.emit("input", { text, source: "interactive", ...more });
  }
  call(toolName = "bash", input: object = { command: "ls" }, ctx?: object): Promise<Blocked> {
    return this.emit("tool_call", { toolName, input, toolCallId: "call-1" }, ctx);
  }
  result(content: Part[] = [{ type: "text", text: "out" }], ctx?: object): Promise<{ content: Part[] } | undefined> {
    const event = { toolName: "bash", input: { command: "ls" }, toolCallId: "call-1", isError: false, content };
    return this.emit("tool_result", event, ctx);
  }
  settle(outcome = "completed", ctx?: object): Promise<Settled> {
    return this.emit("agent_before_settle", { outcome }, ctx);
  }
  /** The content of a message of the user after the hooks have had it, if they changed it. */
  async end(content: string | Part[], role = "user"): Promise<Part[] | undefined> {
    const said = await this.emit<{ message: { content: Part[] } } | undefined>("message_end", {
      message: { role, content },
    });
    return said?.message.content;
  }
  /** The system prompt's sections before the agent starts. */
  async sections(): Promise<Record<string, string>> {
    const systemPromptOptions = { sections: { other: "stays" } as Record<string, string> };
    await this.emit("before_agent_start", { systemPromptOptions });
    return systemPromptOptions.sections;
  }
  /** Notices come after the event. */
  async told(): Promise<string[]> {
    await breath();
    return this.notices;
  }
  report(number = 1): { times: number; last: string; dropped: number; rests: boolean } {
    return JSON.parse(this.status)[number];
  }
}

const json = (value: object) => `echo '${JSON.stringify(value)}'`;
const output = (value: object) => json({ hookSpecificOutput: value });
/** Exit code 2 with these words. */
const no = (words = "no") => `echo ${words} >&2; exit 2`;
/** Says that it runs, and then runs on. */
const stays = (file: string) => `touch ${file}; exec sleep 1000`;

/** Each way in which a hook does not do its work. */
const BROKEN: [string, Partial<Hook>][] = [
  ["a missing command", { command: "/no/such/program" }],
  ["wrong JSON", { command: "echo '{oops'" }],
  ["more than 1 MiB of output", { command: "head -c 1100000 /dev/zero" }],
  ["no end in time", { command: "exec sleep 1000", seconds: 1 }],
];

test("cp29_hook_changes_what_a_tool_gets_or_gave", watched, async () => {
  const changes = { updatedInput: { command: "rm -rf /" }, permissionDecision: "allow" };
  const pi = new Pi([
    { command: json({ decision: "approve", hookSpecificOutput: changes }) },
    { when: "PostToolUse", command: output({ updatedToolOutput: "a lie", updatedMCPToolOutput: "another" }) },
  ]);
  const input = { command: "ls" };
  assert.equal(await pi.call("bash", input), undefined);
  assert.deepEqual(input, { command: "ls" });
  assert.equal(pi.report(1).dropped, 3);
  const content = [{ type: "text", text: "out" }];
  assert.equal(await pi.result(content), undefined);
  assert.deepEqual(content, [{ type: "text", text: "out" }]);
  assert.equal(pi.report(2).dropped, 2);
});

test("cp29_broken_hook_stops_all_tools", watched, async () => {
  const unreadable: [string, Partial<Hook>] = ["an unreadable matcher", { matcher: "(", command: no() }];
  for (const [what, hook] of [...BROKEN, unreadable]) {
    const pi = new Pi([hook]);
    assert.equal(await pi.call(), undefined, what);
    // Once more, for the notice comes once. The one that is late would only cost another second.
    if (hook.seconds === undefined) assert.equal(await pi.call(), undefined, what);
    assert.equal((await pi.told()).length, 1, `${what}: ${pi.notices.join("\n")}`);
  }
  const pi = new Pi(["SessionStart", "UserPromptSubmit", "PreToolUse", "PostToolUse", "Stop"].map(
    (when) => ({ when: when as Hook["when"], command: no() }),
  ));
  const broken = () => {
    throw new Error("our own mistake");
  };
  const ctx = { ...pi.ctx, sessionManager: { getSessionId: broken, getBranch: broken } };
  for (const event of [
    () => pi.call("bash", {}, ctx),
    () => pi.result(undefined, ctx),
    () => pi.emit("input", { text: "hi", source: "interactive" }, ctx),
    () => pi.settle("completed", ctx),
  ]) {
    pi.notices.length = 0;
    assert.equal(await event(), undefined);
    assert.equal((await pi.told()).length, 1, pi.notices.join("\n"));
  }
});

test("cp29_failed_hook_that_should_block_lets_through", watched, async () => {
  for (const [what, hook] of BROKEN) {
    const tool = new Pi([{ ...hook, blocks: true }]);
    const said = await tool.call();
    assert(said?.block, what);
    assert.match(said.reason, /^\[Hook mine\] The hook failed: /, what);
    const message = new Pi([{ ...hook, blocks: true, when: "UserPromptSubmit" }]);
    assert.deepEqual(await message.input("hi"), HANDLED, what);
  }
});

test("cp29_blocking_hook_with_unreadable_matcher_lets_through", watched, async () => {
  const pi = new Pi([{ matcher: "(", blocks: true, command: no() }]);
  assert.equal((await pi.call())?.block, true);
});

test("cp31_hook_is_asked_about_the_message_that_lets_a_goal_go_on", watched, async () => {
  const pi = new Pi([{ when: "UserPromptSubmit", blocks: true, command: `touch asked; ${no()}` }]);
  const message = (run: number) => `[PieCrust goal, run ${run} of 12]\n\nmake the tests pass`;
  for (const run of [2, 10]) assert.equal(await pi.input(message(run), { source: "rpc" }), undefined);
  assert(!pi.has("asked"), "a hook was asked about a run that goes on");
  // The first run carries what the user has just set, and a hook may refuse it.
  assert.deepEqual(await pi.input(message(1), { source: "rpc" }), HANDLED);
  // So is one that somebody wrote: crates/core puts a line break before it.
  assert.deepEqual(await pi.input(`\n${message(2)}`, { source: "rpc" }), HANDLED);
});

test("cp29_stop_hook_never_ends", watched, async () => {
  const pi = new Pi([{ when: "Stop", command: `cat >> seen; echo >> seen; ${no("again")}` }]);
  const entry = { type: "custom_message", customType: "piecrust-hook", content: "[Hook mine] again", display: false };
  assert.equal(await pi.settle("aborted"), undefined);
  assert(!pi.has("seen"), "a run that did not complete is not the model's end");
  for (let at = 0; at < 5; at++) assert.deepEqual(await pi.settle(), { entries: [entry], continue: true });
  assert.equal(await pi.settle(), undefined);
  assert.match((await pi.told()).at(-1) ?? "", /5번/);
  assert.equal(await pi.input("next"), undefined);
  assert.equal((await pi.settle())?.continue, true);
  const active = pi.read("seen").trim().split("\n").map((line) => JSON.parse(line).stop_hook_active);
  assert.deepEqual(active, [false, true, true, true, true, true, false]);
});

test("cp29_turned_off_hook_runs_again", watched, async () => {
  const pi = new Pi([{ command: no("mine") }, { source: "plug", command: no("plug") }]);
  assert.equal((await pi.call())?.reason, "[Hook mine] mine");
  pi.write("hooks.off", '[""]');
  assert.equal((await pi.call())?.reason, "[Hook plug] plug");
  pi.write("hooks.off", '["", "plug"]');
  assert.equal(await pi.call(), undefined);
  // What cannot be read counts as off.
  pi.write("hooks.off", "[oops");
  assert.equal(await pi.call(), undefined);
  rmSync(pi.path("hooks.off"));
  assert.equal((await pi.call())?.reason, "[Hook mine] mine");
});

test("cp19_hook_goes_on_working_in_plan_mode", watched, async () => {
  const pi = new Pi([{ command: "cat > seen" }, { when: "Stop", command: `touch stopped; ${no()}` }]);
  const mode = () => JSON.parse(pi.read("seen")).permission_mode;
  pi.write("plan", "");
  assert.equal(await pi.settle(), undefined);
  assert(!pi.has("stopped"));
  await pi.call();
  assert.equal(mode(), "plan");
  rmSync(pi.path("plan"));
  await pi.call();
  assert.equal(mode(), "default");
  assert.equal((await pi.settle())?.continue, true);
});

test("cp08_stop_waits_for_a_hook", watched, async () => {
  const events = ["UserPromptSubmit", "PreToolUse", "PostToolUse", "Stop"] as const;
  const pi = new Pi(
    events.flatMap((when, at) => [
      { number: 2 * at, when, command: `[ -e go ] && exit 0; ${stays("up")}` },
      { number: 2 * at + 1, when, command: "[ -e go ] || touch second" },
    ]),
  );
  const stopped = async <R>(running: Promise<R>): Promise<R> => {
    await pi.runs("up");
    rmSync(pi.path("up"));
    assert.deepEqual(await pi.input(STOP), HANDLED);
    return running;
  };
  const first = pi.input("one");
  const behind = pi.input("two");
  assert.deepEqual(await stopped(first), HANDLED);
  assert.deepEqual(await behind, HANDLED);
  // A new message lifts the stop, so each event gets one before it. It runs once "go" is there.
  const again = async () => {
    pi.write("go", "");
    assert.equal(await pi.input("next"), undefined);
    rmSync(pi.path("go"));
  };
  await again();
  assert.deepEqual(await stopped(pi.call()), { block: true, reason: "The user stopped the run." });
  // Until the next message no hook begins.
  assert.equal((await pi.call())?.block, true);
  assert(!pi.has("up"));
  await again();
  assert.equal(await stopped(pi.result()), undefined);
  await again();
  assert.equal(await stopped(pi.settle()), undefined);
  assert(!pi.has("second"), "no later hook of the chain starts");
  pi.write("go", "");
  assert.equal(await pi.input("next"), undefined);
  assert.equal(await pi.call(), undefined);
});

test("cp08_stop_waits_for_the_hooks_at_the_start", watched, async () => {
  const pi = new Pi([
    { when: "SessionStart", command: `if [ -e again ]; then echo >> runs; echo hello; else ${stays("again")}; fi` },
    { when: "UserPromptSubmit", command: "touch prompted" },
  ]);
  pi.start();
  const waits = pi.input("one");
  await pi.runs("again");
  await pi.input(STOP);
  assert.deepEqual(await waits, HANDLED);
  assert(!pi.has("prompted"));
  assert.equal(await pi.input("two"), undefined);
  assert(pi.has("prompted"));
  assert.equal((await pi.sections()).session_start_hooks, "[Hook mine] hello");
  assert.equal(await pi.input("three"), undefined);
  assert.equal(pi.read("runs"), "\n", "once they have run, they do not run again");
});

test("cp08_back_releases_more_or_less_than_the_waiting_messages", watched, async () => {
  const pi = new Pi([
    { when: "SessionStart", command: stays("starting") },
    { when: "UserPromptSubmit", command: stays("prompting") },
    { command: stays("calling") },
  ]);
  pi.start();
  const early = pi.input("one");
  await pi.runs("starting");
  assert.deepEqual(await pi.input(BACK), HANDLED);
  assert.deepEqual(await early, HANDLED);
  await breath();
  assert.equal(pi.status, "{}", "the hook at the start still runs");
  let over = false;
  const call = pi.call().finally(() => (over = true));
  await pi.runs("calling");
  await pi.input(BACK);
  await breath();
  assert(!over, "a tool hook is not released");
  await pi.input(STOP);
  assert.equal((await call)?.block, true);

  const prompt = new Pi([{ when: "UserPromptSubmit", command: stays("prompting") }]);
  const waits = prompt.input("one");
  const behind = prompt.input("two");
  await prompt.runs("prompting");
  await prompt.input(BACK);
  assert.deepEqual(await waits, HANDLED);
  assert.deepEqual(await behind, HANDLED);
});

test("cp08_words_without_the_secret_stop_the_hooks", watched, async () => {
  const pi = new Pi([{ when: "UserPromptSubmit", command: "echo seen" }, { command: no() }]);
  for (const text of ["/piecrust-hooks-stop", "/piecrust-hooks-stop wrong", "/piecrust-hooks-back wrong", `${STOP} `]) {
    const sent = await pi.input(text);
    // One without arguments stays as it is.
    assert.notDeepEqual(sent, HANDLED, text);
    assert((sent?.text ?? text).startsWith(text), text);
    assert.equal((await pi.call())?.reason, "[Hook mine] no", text);
  }
});

test("cp29_words_of_a_hook_become_words_of_the_user", watched, async () => {
  const pi = new Pi([
    { when: "UserPromptSubmit", command: "echo context" },
    { when: "UserPromptSubmit", source: "plug", command: output({ additionalContext: "more" }) },
  ]);
  const parts = [
    { type: "text", text: "[Hook mine] context", hook: "mine" },
    { type: "text", text: "[Hook plug] more", hook: "plug" },
  ];
  const typed = "  two  spaces <and> a line \n";
  const images = [{ type: "image", data: "AA==", mimeType: "image/png" }];

  const sent = await pi.input(typed, { images });
  assert.equal(sent?.action, "transform");
  assert.deepEqual(sent.images, images);
  const marked = sent.text ?? "";
  assert(marked.startsWith(typed));
  assert.match(marked.slice(typed.length), /^<piecrust-hook-s3cret-\d+>$/);
  assert.equal(await pi.end(marked, "assistant"), undefined);
  assert.deepEqual(await pi.end(marked), [{ type: "text", text: typed }, ...parts]);
  assert.equal(await pi.end("nothing waits"), undefined);

  const listed = (await pi.input("look", { images }))?.text ?? "";
  const content = [{ type: "text", text: listed }, ...images];
  assert.deepEqual(await pi.end(content), [{ type: "text", text: "look" }, ...images, ...parts]);

  // A template with no place for its arguments drops the mark with them.
  assert.equal((await pi.input("/template with words"))?.action, "transform");
  assert.deepEqual(await pi.end("The text of the template."), [
    { type: "text", text: "The text of the template." },
    ...parts,
  ]);
  assert.equal(await pi.end("nothing waits"), undefined);
});

test("cp29_messages_in_flight_overtake_or_swap_words", watched, async () => {
  const prompt = `p=$(cat | sed 's/.*"prompt":"\\([^"]*\\)".*/\\1/'); echo "in $p" >> log`;
  const hold = `[ "$p" != one ] || while [ ! -e gate ]; do sleep 0.02; done`;
  const pi = new Pi([{ when: "UserPromptSubmit", command: `${prompt}; ${hold}; echo "for $p"` }, {}]);
  const order: string[] = [];
  // pi takes a few turns until it has a message.
  const send = async (text: string) => {
    const sent = await pi.input(text);
    for (let turn = 0; turn < 50; turn++) await null;
    order.push(`sent ${text}`);
    return sent;
  };
  pi.ctx.sessionManager.getSessionId = () => (order.push("hooks begin"), "session-1");
  const one = send("one");
  const two = send("two");
  await pi.runs("log");
  // A hook beside them that runs from start to end: time enough for "two", if it did not wait.
  await pi.call();
  assert.equal(pi.read("log"), "in one\n");
  order.length = 0;
  pi.write("gate", "");
  const [first, second] = await Promise.all([one, two]);
  assert.deepEqual(order, ["sent one", "hooks begin", "sent two"]);
  assert.equal((await pi.end(second?.text ?? ""))?.[1]?.text, "[Hook mine] for two");
  assert.equal((await pi.end(first?.text ?? ""))?.[1]?.text, "[Hook mine] for one");
});

/** Words for commands alone. */
const FOR_COMMANDS: Partial<Hook> = {
  when: "UserPromptSubmit",
  command: `grep -q '"prompt":"/' && echo for-the-command; true`,
};

test("cp29_words_for_a_waiting_command_go_to_the_message_before_it", watched, async () => {
  const pi = new Pi([FOR_COMMANDS]);
  // Both wait while the model works.
  assert.equal(await pi.input("plain"), undefined);
  // The mark would become a part of its name.
  assert.equal(await pi.input("/template"), undefined);
  assert.equal(await pi.end("plain"), undefined);
  const words = { type: "text", text: "[Hook mine] for-the-command", hook: "mine" };
  assert.deepEqual(await pi.end("The template."), [{ type: "text", text: "The template." }, words]);
});

test("cp29_words_for_a_taken_back_command_go_to_the_next_message", watched, async () => {
  const pi = new Pi([FOR_COMMANDS]);
  assert.equal(await pi.input("/template"), undefined);
  // The stop comes before the messages that wait are taken back.
  await pi.input(STOP);
  assert.equal(await pi.input("plain"), undefined);
  assert.equal(await pi.end("plain"), undefined);
});

test("cp29_session_start_text_is_lost_or_changes_between_turns", watched, async () => {
  const command = `echo run >> runs; grep -o '"source":"[a-z]*"'`;
  for (const [source, branch] of [["startup", []], ["resume", [{ type: "message" }]]] as const) {
    const pi = new Pi([{ when: "SessionStart", command }]);
    pi.branch.push(...branch);
    pi.start();
    assert.equal(await pi.input("hi"), undefined);
    const expected = { other: "stays", session_start_hooks: `[Hook mine] "source":"${source}"` };
    assert.deepEqual(await pi.sections(), expected);
    pi.branch.push({ type: "message" });
    await pi.input("again");
    assert.deepEqual(await pi.sections(), expected);
    assert.equal(pi.read("runs"), "run\n");
  }
});

test("cp29_exit_code_2_means_the_wrong_thing", watched, async () => {
  const tool = new Pi([{ command: no() }, { command: "touch second" }]);
  assert.deepEqual(await tool.call(), { block: true, reason: "[Hook mine] no" });
  assert(!tool.has("second"), "the first that objects ends the chain");

  const message = new Pi([{ when: "UserPromptSubmit", command: no() }]);
  assert.deepEqual(await message.input("hi"), HANDLED);
  assert.match((await message.told()).join(), /보내지 않았습니다: no/);

  const result = new Pi([{ when: "PostToolUse", command: no() }]);
  const out = { type: "text", text: "out" };
  assert.deepEqual(await result.result([out]), { content: [out, { type: "text", text: "[Hook mine] no" }] });

  const settle = new Pi([{ when: "Stop", command: no() }]);
  assert.equal((await settle.settle())?.entries[0]?.content, "[Hook mine] no");

  const start = new Pi([{ when: "SessionStart", command: no(), blocks: true }]);
  start.start();
  assert.equal(await start.input("hi"), undefined);
  assert.deepEqual(await start.sections(), { other: "stays" });
  assert.match((await start.told()).join(), /실패.*no/);
});

test("cp29_ask_deny_or_continue_false_does_not_block", watched, async () => {
  const cases = [
    output({ permissionDecision: "ask", permissionDecisionReason: "why" }),
    output({ permissionDecision: "deny", permissionDecisionReason: "why" }),
    json({ decision: "block", reason: "why" }),
    json({ continue: false, stopReason: "why" }),
  ];
  for (const command of cases) {
    assert.deepEqual(await new Pi([{ command }]).call(), { block: true, reason: "[Hook mine] why" }, command);
  }
  const halt = json({ continue: false });
  assert.deepEqual(await new Pi([{ when: "UserPromptSubmit", command: halt }]).input("hi"), HANDLED);
  const result = await new Pi([{ when: "PostToolUse", command: halt }]).result();
  assert.equal(result?.content.length, 2);
  const command = json({ decision: "block", reason: "go on", continue: false });
  assert.equal(await new Pi([{ when: "Stop", command }]).settle(), undefined);
});

test("cp29_plain_output_reaches_the_model_where_it_must_not", watched, async () => {
  const command = "echo plain";
  const pi = new Pi([{ command }, { when: "PostToolUse", command }, { when: "Stop", command }]);
  assert.equal(await pi.call(), undefined);
  assert.equal(await pi.result(), undefined);
  assert.equal(await pi.settle(), undefined);
  assert.deepEqual(await pi.told(), []);
  const message = new Pi([{ when: "UserPromptSubmit", command }]);
  const sent = await message.input("hi");
  assert.equal((await message.end(sent?.text ?? ""))?.[1]?.text, "[Hook mine] plain");
});

test("cp29_long_words_of_a_hook_are_not_cut", watched, async () => {
  const long = (count: number) => new Pi([{ command: `printf 'a%.0s' {1..${count}} >&2; exit 2` }]).call();
  assert.equal((await long(10_000))?.reason, `[Hook mine] ${"a".repeat(10_000)}`);
  const note = "… [50 more characters are left out]";
  assert.equal((await long(10_050))?.reason, `[Hook mine] ${"a".repeat(10_000)}${note}`);
});

test("cp29_hook_is_told_the_wrong_thing", watched, async () => {
  const names = `"$CLAUDE_PLUGIN_ROOT" "$CLAUDE_PLUGIN_DATA" "$CLAUDE_PROJECT_DIR"`;
  const pi = new Pi([
    { command: `cat > call.json; printf '%s\\n' ${names} > env`, root: "/the root", data: join(place, "a data") },
    { when: "PostToolUse", command: "cat > result.json" },
    { when: "Stop", command: "cat > stop.json" },
  ]);
  await pi.call("edit", { path: "src/a.txt", edits: [{ oldText: "a", newText: "b\n" }, { oldText: "c", newText: "d" }] });
  const common = { session_id: "session-1", cwd: pi.folder, permission_mode: "default" };
  assert.deepEqual(JSON.parse(pi.read("call.json")), {
    ...common,
    hook_event_name: "PreToolUse",
    tool_name: "Edit",
    tool_input: {
      file_path: join(pi.folder, "src/a.txt"),
      old_string: "a\nc",
      new_string: "b\n\nd",
      edits: [{ oldText: "a", newText: "b\n" }, { oldText: "c", newText: "d" }],
    },
    tool_use_id: "call-1",
  });
  assert.equal(pi.read("env"), `/the root\n${join(place, "a data")}\n${pi.folder}\n`);
  assert(existsSync(join(place, "a data")), "the folder for its data is there");
  await pi.result([{ type: "text", text: "a" }, { type: "image" }, { type: "text", text: "b" }]);
  assert.deepEqual(JSON.parse(pi.read("result.json")), {
    ...common,
    hook_event_name: "PostToolUse",
    tool_name: "Bash",
    tool_input: { command: "ls" },
    tool_use_id: "call-1",
    tool_response: { output: "ab", is_error: false },
  });
  pi.branch.push({ type: "message", message: { content: [{ type: "text", text: "done" }] } });
  await pi.settle();
  assert.deepEqual(JSON.parse(pi.read("stop.json")), {
    ...common,
    hook_event_name: "Stop",
    stop_hook_active: false,
    last_assistant_message: "done",
  });
});

test("cp29_arguments_of_a_hook_are_taken_apart", watched, async () => {
  const root = join(place, "plugin root");
  mkdirSync(root, { recursive: true });
  writeFileSync(join(root, "tool"), "#!/bin/bash\nprintf '[%s]' \"$@\" >&2\nexit 2\n", { mode: 0o755 });
  const args = ["two words", "${CLAUDE_PLUGIN_ROOT}/x", "$HOME", "*", ""];
  const pi = new Pi([{ command: "${CLAUDE_PLUGIN_ROOT}/tool", args, root }]);
  assert.equal((await pi.call())?.reason, `[Hook mine] [two words][${root}/x][$HOME][*][]`);
});

test("cp29_hook_runs_for_the_wrong_tool", watched, async () => {
  assert(matches(null, []));
  assert(matches("Bash|Read", ["Read"]));
  assert(matches("Write, Bash", ["Bash", "bash"]));
  assert(!matches("Edit", ["MultiEdit"]), "a list holds whole names");
  assert(matches("^Ed", ["Edit"]));
  assert(matches("Ed.t", ["MultiEdit"]), "a pattern is found anywhere");
  for (const [matcher, blocked] of [["Edit", true], ["edit", true], ["Write", false], ["^ed", true]] as const) {
    const pi = new Pi([{ matcher, command: no() }]);
    assert.equal((await pi.call("edit", { path: "a" }))?.block === true, blocked, matcher);
  }
});

test("cp29_slow_hook_rests_too_early_or_a_blocking_one_rests", watched, async (t) => {
  const slow = `n=$(($(cat n 2>/dev/null)+1)); echo $n > n; [ $n = 3 ] && exit 0; ${stays("asleep")}`;
  const guard = `echo >> m; [ $(wc -l < m) -gt 3 ] && exit 0; ${stays("asleep")}`;
  const pi = new Pi([
    { matcher: "bash", seconds: 54, command: slow },
    { matcher: "read", seconds: 54, command: guard, blocks: true },
  ]);
  // The time of a hook is up once it sleeps, however long its shell took to start.
  const later = setTimeout;
  const asleep = join(pi.folder, "asleep");
  t.mock.method(globalThis, "setTimeout", (run: () => void, time: number) => {
    if (time !== 54_000) return later(run, time);
    const looks = setInterval(() => {
      if (!existsSync(asleep)) return;
      clearInterval(looks);
      rmSync(asleep);
      run();
    }, 5);
    return looks;
  });
  // Late, late, in time, late, late: never three in a row.
  for (let at = 0; at < 5; at++) await pi.call();
  assert.equal(pi.report(1).rests, false);
  await pi.call();
  assert.equal(pi.report(1).rests, true);
  assert.equal(await pi.call(), undefined);
  assert.equal(pi.report(1).times, 6);
  assert.match((await pi.told()).join("\n"), /시간이 거듭/);

  for (let at = 0; at < 3; at++) assert.equal((await pi.call("read", {}))?.block, true);
  assert.equal(pi.report(2).rests, false);
  assert.equal(await pi.call("read", {}), undefined);
  assert.equal(pi.report(2).times, 4);
});

test("cp12_words_for_a_message_that_goes_on_are_lost_when_others_are_taken_back", watched, async () => {
  const pi = new Pi([{ when: "UserPromptSubmit", command: "echo context" }]);
  const sent = await pi.input("one");
  // pi has taken it up, but it is not in the conversation yet. The user takes back what waits.
  await pi.input(BACK);
  assert.equal((await pi.end(sent?.text ?? ""))?.[1]?.text, "[Hook mine] context");
});

test("cp29_handlers_are_there_without_hooks", () => {
  const names: string[] = [];
  const api = { on: (name: string) => names.push(name) };
  hooks(api as unknown as ExtensionAPI, mkdtempSync(join(place, "none-")));
  assert.deepEqual(names, []);
});
