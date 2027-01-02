import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { parts } from "../src/features/parts/index.ts";
import { onlyReads, plan } from "../src/features/plan/index.ts";
import { proposePullRequest } from "../src/features/pull-request/index.ts";
import { remember } from "../src/features/remember/index.ts";
import { todo } from "../src/features/todo/index.ts";

type Handler = (event: unknown, ctx: unknown) => unknown;
type Tool = { name: string; execute: (...args: unknown[]) => Promise<unknown> };

/** An extension as pi loads it: its handlers, its one tool, and what it shows. */
function load(extension: (pi: ExtensionAPI) => void) {
  const handlers = new Map<string, Handler>();
  const tools: Tool[] = [];
  const shown = new Map<string, string | undefined>();
  const entries: unknown[] = [];
  extension({
    on: (name: string, handler: Handler) => handlers.set(name, handler),
    registerTool: (tool: Tool) => tools.push(tool),
  } as unknown as ExtensionAPI);
  const ctx = {
    ui: { setStatus: (key: string, text?: string) => shown.set(key, text) },
    sessionManager: { getBranch: () => entries },
  };
  return {
    shown,
    entries,
    on: (name: string, event: unknown) => handlers.get(name)?.(event, ctx),
    call: (input: unknown) => tools[0]?.execute("1", input, undefined, undefined, ctx),
  };
}

test("a command that writes is taken for one that reads", () => {
  for (const command of [
    "ls -la src && cat a.rs | head -20",
    `rg -i "foo|bar;baz" src 2>/dev/null | wc -l`,
    "git log --oneline -5; git diff HEAD~1 2>&1",
    "sed -n '1,40p' src/main.rs",
    "grep -on 'a > b' x",
    "find . -name '*.rs' -not -path './target/*'",
  ]) {
    assert(onlyReads(command), command);
  }
  for (const command of [
    "rm -rf x",
    "ls; rm x",
    "cat a > b",
    "cat a >> b",
    "echo $(touch x)",
    'echo "$(touch x)"',
    "echo `touch x`",
    "find . -delete",
    "find . -execdir rm {} +",
    "sort -uo a a",
    "git commit -m x",
    "git -C . commit",
    "git diff --output=x",
    "sed -i s/a/b/ x",
    "sed -n 'w x' a",
    "ls & touch x",
    "ls\ntouch x",
    "rg --pre ./x a",
    "X=1 make",
    "node -e 1",
  ]) {
    assert(!onlyReads(command), command);
  }
});

test("plan mode lets the model change something, or holds it back when it is off", async () => {
  const directory = mkdtempSync(join(tmpdir(), "plan-"));
  const mark = join(directory, "plan");
  const pi = load((api) => plan(api, mark));
  const blocks = (toolName: string, input = {}) => pi.on("tool_call", { toolName, input }) !== undefined;
  const says = () => (pi.on("before_agent_start", {}) as { message: { content: string } } | undefined)?.message;
  try {
    assert(!blocks("write") && !blocks("bash", { command: "rm x" }));
    assert.equal(says(), undefined);
    await assert.rejects(async () => pi.call({ plan: "x" }), /off/);

    writeFileSync(mark, "");
    for (const tool of ["write", "edit", "host_command", "job_start", "job_stop", "one_that_comes_later"]) {
      assert(blocks(tool), tool);
    }
    // The jobs that run go on, and the model may look at them.
    assert(!blocks("job_output") && !blocks("job_list"));
    // A proposal changes nothing.
    assert(!blocks("remember"));
    // And it may ask the user what the plan depends on.
    assert(!blocks("ask_user"));
    // An explorer has only tools that read.
    assert(!blocks("explore"));
    // The user has allowed it for this session, or it is refused outside.
    assert(!blocks("web_search"));
    assert(blocks("bash", { command: "rm x" }) && !blocks("bash", { command: "ls" }) && !blocks("read"));
    const on = says();
    assert.match(on?.content ?? "", /is on/);
    pi.entries.push({ type: "custom_message", ...on });
    await assert.rejects(async () => pi.call({ plan: "가".repeat(6000) }), /too long/);
    assert.equal(((await pi.call({ plan: "1. x" })) as { terminate: boolean }).terminate, true);
    assert.equal(pi.shown.get("plan"), "1. x");

    rmSync(mark);
    const off = says();
    assert.match(off?.content ?? "", /is off/);
    pi.entries.push({ type: "custom_message", ...off });
    assert.equal(says(), undefined);
  } finally {
    rmSync(directory, { recursive: true });
  }
});

test("the list of steps is lost with the process or is shown as another one", async () => {
  const pi = load(todo);
  const steps = [
    { text: "read", state: "done" },
    { text: "a\nx b", state: "in_progress" },
    { text: "test", state: "open" },
  ];
  const { details } = (await pi.call({ steps })) as { details: unknown };
  assert.equal(pi.shown.get("todo"), "x read\n> a x b\n- test");
  const result = (isError: boolean, details: unknown) => {
    const message = { role: "toolResult", toolName: "todo", isError, details };
    return { type: "message", message };
  };
  const next = load(todo);
  next.on("session_start", {});
  assert.equal(next.shown.size, 0);
  next.entries.push(result(false, details), result(true, undefined));
  next.on("session_start", {});
  assert.deepEqual(next.shown, pi.shown);
  await next.call({ steps: [] });
  assert.equal(next.shown.get("todo"), undefined);
});

test("a note that is too long to keep is proposed", async () => {
  const pi = load(remember);
  await pi.call({ text: "a".repeat(1024) });
  await assert.rejects(async () => pi.call({ text: "가".repeat(342) }), /longer/);
  // What is around the text is not kept, so it does not count.
  await pi.call({ text: `\n${"x\n".repeat(20)}` });
  await assert.rejects(async () => pi.call({ text: "x\n".repeat(21) }), /20 lines/);
});

test("a proposal of parts that the user could not start is taken", async () => {
  const proposal = load((pi) => parts(pi, "/nowhere"));
  const call = async (...texts: string[]) => proposal.call({ parts: texts.map((text) => ({ title: "one", text })) });
  assert.match(JSON.stringify(await call("a", "가".repeat(2730))), /Nothing runs yet/);
  for (const text of ["가".repeat(2731), "/skill:x", " \n/x", "  "]) {
    await assert.rejects(call("a", text), /^Error: Part 2: /);
  }
  await assert.rejects(async () => proposal.call({ parts: [{ title: "a\nb", text: "x" }] }), /one line/);
});

test("a session in a folder of its own is offered the tool for parts", () => {
  const folder = mkdtempSync(join(tmpdir(), "piecrust-parts-"));
  try {
    writeFileSync(join(folder, "apart"), "");
    assert.equal(load((pi) => parts(pi, join(folder, "apart"))).call({ parts: [] }), undefined);
  } finally {
    rmSync(folder, { recursive: true });
  }
});

test("a pull request that the form cannot hold is proposed, or one is opened", async () => {
  const pi = load(proposePullRequest);
  const { content } = (await pi.call({ title: "Fix it", body: "a\nb" })) as { content: { text: string }[] };
  assert.match(content[0]?.text ?? "", /Nothing was sent/);
  await assert.rejects(async () => pi.call({ title: "a\nb", body: "" }), /one line/);
});
