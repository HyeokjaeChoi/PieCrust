import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { jobs, note } from "../src/features/jobs/index.ts";

/** In the place of `piecrust-inside`, which the tests of `piecrust-session` run inside. */
const WATCHER = `#!${process.execPath}
const [mode, ...words] = process.argv.slice(2);
// On Linux the number of the descriptor of the line comes first.
if (process.platform === "linux" && words.shift() !== "3") process.exit(1);
const [shell, , ...rest] = words;
if (mode !== "host") process.exit(1);
const line = new (require("node:net").Socket)({ fd: 3, allowHalfOpen: true });
const child = require("node:child_process").spawn(shell, rest, { stdio: "inherit" });
require("node:fs").writeFileSync("begun", "");
line.write("started\\n");
let stopped = false;
line.on("end", () => { stopped = true; child.kill("SIGKILL"); }).resume();
child.on("exit", (code, signal) => {
  line.end(stopped ? "stopped\\n" : signal ? "killed 9\\n" : \`exited \${code}\\n\`);
});
`;
const place = mkdtempSync(join(tmpdir(), "jobs-"));
process.env.PIECRUST_INSIDE = join(place, "watcher.cjs");
writeFileSync(process.env.PIECRUST_INSIDE, WATCHER);
chmodSync(process.env.PIECRUST_INSIDE, 0o755);
after(() => rmSync(place, { recursive: true }));

/** Windows starts no script by its first line. There the extension runs in WSL2, as on Linux. */
const watched = { skip: process.platform === "win32" };

type Entry = { type: string; message?: unknown };

/** pi, as far as the jobs need it. */
class Pi {
  tools = new Map<string, (...all: unknown[]) => Promise<{ content: { text: string }[] }>>();
  handlers = new Map<string, (event: unknown, ctx: unknown) => unknown>();
  notes: string[] = [];
  entries: Entry[] = [];
  ctx = {
    cwd: place,
    ui: { setStatus: (key: string, text: string) => this.notes.push(`${key} ${text}`) },
    sessionManager: { getEntries: () => this.entries },
  };

  constructor() {
    jobs({
      registerTool: ({ name, execute }: { name: string; execute: never }) =>
        this.tools.set(name, execute),
      on: (name: string, handler: never) => this.handlers.set(name, handler),
    } as unknown as ExtensionAPI);
  }

  async call(tool: string, params: object, signal?: AbortSignal): Promise<string> {
    const execute = this.tools.get(tool);
    assert(execute);
    const { content } = await execute("1", params, signal, undefined, this.ctx);
    return content[0]?.text ?? "";
  }

  /** What the model hears beside the next prompt. */
  prompt(): string | undefined {
    const said = this.handlers.get("before_agent_start")?.({}, this.ctx) as
      | { message: { content: string } }
      | undefined;
    return said?.message.content;
  }
}

const text = (answer: string) => answer.slice(answer.indexOf("output.\n") + 8);

test("the output is read in parts, and nothing of it is lost or cut in a character", watched, async () => {
  const pi = new Pi();
  // More than one answer holds, of characters with three bytes.
  await pi.call("job_start", { command: "for i in {1..30000}; do echo 가나 $i; done" });
  await pi.call("job_output", { id: 1, wait: 30 });
  let [whole, next] = ["", 0];
  for (;;) {
    const answer = await pi.call("job_output", { id: 1, offset: next });
    next = Number(/Go on from byte (\d+)/.exec(answer)?.[1]);
    whole += text(answer);
    if (!answer.includes("more bytes follow")) break;
  }
  const expected = Array.from({ length: 30000 }, (_, at) => `가나 ${at + 1}\n`).join("");
  assert.equal(whole, expected);
  assert(text(await pi.call("job_output", { id: 1 })).endsWith("가나 30000\n"));
  assert.equal(text(await pi.call("job_output", { id: 1, offset: 1e9 })), "");
});

test("only the end of a long output is kept, and the answer says so", watched, async () => {
  const pi = new Pi();
  await pi.call("job_start", { command: "yes 0123456 | head -c 5000000; echo end" });
  const answer = await pi.call("job_output", { id: 1, offset: 0, wait: 30 });
  const from = Number(/Only the output from byte (\d+)/.exec(answer)?.[1]);
  assert.equal(from, 5_000_004 - (1 << 20));
  assert(text(await pi.call("job_output", { id: 1 })).endsWith("0123456\nend\n"));
});

test("cp08_job_that_has_no_session_of_its_own_yet_counts_as_started", watched, async () => {
  const pi = new Pi();
  rmSync(join(place, "begun"), { force: true });
  await pi.call("job_start", { command: "true" });
  // Else the run could rest before, and the abort of a later run would end the job.
  assert(existsSync(join(place, "begun")));
  assert.match(await pi.call("job_output", { id: 1, wait: 30 }), /^Job 1 ended with exit status 0/);
});

test("a stop ends the job, for the model and for the user", watched, async () => {
  const pi = new Pi();
  await pi.call("job_start", { command: "sleep 1000" });
  await pi.call("job_start", { command: "sleep 1000" });
  assert.match(await pi.call("job_stop", { id: 1 }), /^Job 1 was stopped/);
  const input = pi.handlers.get("input");
  assert.equal(input?.({ text: "stop job 2" }, pi.ctx), undefined);
  assert.deepEqual(input?.({ text: "/piecrust-job-stop 2" }, pi.ctx), { action: "handled" });
  assert.match(await pi.call("job_output", { id: 2, wait: 30 }), /^Job 2 was stopped/);
  await assert.rejects(pi.call("job_stop", { id: 3 }), /no job 3/);
});

test("there are never more jobs than the limits, and the running ones stay", watched, async () => {
  const pi = new Pi();
  await pi.call("job_start", { command: "sleep 1000" });
  for (let id = 2; id <= 20; id++) {
    await pi.call("job_start", { command: "true" });
    await pi.call("job_output", { id, wait: 30 });
  }
  const list = (await pi.call("job_list", {})).split("\n");
  assert.equal(list.length, 16);
  assert.match(list[0] ?? "", /^Job 1 runs/);
  for (let more = 0; more < 7; more++) await pi.call("job_start", { command: "sleep 1000" });
  await assert.rejects(pi.call("job_start", { command: "true" }), /8 jobs run already/);
  for (const id of [1, 21, 22, 23, 24, 25, 26, 27]) await pi.call("job_stop", { id });
});

test("the model hears of an end once, with the next prompt, and an abort ends its wait", watched, async () => {
  const pi = new Pi();
  assert.equal(pi.prompt(), undefined);
  await pi.call("job_start", { command: "exit 3" });
  await pi.call("job_start", { command: "sleep 1000" });
  const abort = new AbortController();
  const waits = pi.call("job_output", { id: 2, wait: 60 }, abort.signal);
  abort.abort();
  assert.match(await waits, /^Job 2 runs/);
  while (!pi.notes.at(-1)?.includes('"Exited": 3')) await new Promise((go) => setTimeout(go, 50));
  assert.match(pi.prompt() ?? "", /:\nJob 1 ended with exit status 3 after \d+ s: exit 3$/);
  assert.equal(pi.prompt(), undefined);
  await pi.call("job_stop", { id: 2 });
  assert.equal(pi.prompt(), undefined);
});

test("the model of a session that was opened again hears that its jobs are gone", () => {
  const pi = new Pi();
  const message = { role: "toolResult", toolName: "job_start", isError: false };
  pi.entries.push({ type: "message", message });
  assert.match(pi.prompt() ?? "", /All its jobs are gone/);
  assert.equal(pi.prompt(), undefined);
});

test("the user's side reads what this side writes", () => {
  const output = (text: string) => ({ from: 0, bytes: Buffer.from(text) });
  const jobs = [
    { id: 1, command: "npm test", state: { Exited: 1 }, until: 70, output: output("a\r\n\x1b[31mred\x1b[m\n1%\r99%\n") },
    { id: 2, command: "a\u2028b", state: { Killed: 9 }, until: 5, output: output("") },
    { id: 3, command: "x", state: "Stopped" as const, until: 5, output: output("") },
    { id: 4, command: "x", state: "NotStarted" as const, until: 5, output: output("") },
    { id: 5, command: "x", state: "Unknown" as const, until: 5, output: output("") },
    { id: 6, command: "npm run watch", state: "Running" as const, until: undefined, output: output("up") },
  ].map((job) => ({ since: 5, ...job }));
  const fixture = new URL("../../../crates/protocol/tests/fixtures/jobs_note.json", import.meta.url);
  assert.equal(note(jobs), readFileSync(fixture, "utf8").trimEnd());
});

test("the word to the user is never cut on its way", () => {
  // Six bytes for one character is the most that JSON takes.
  for (const bad of ["\x01", "가", '"', "\u2028", "😀"]) {
    for (const count of [0, 1, 16]) {
      const jobs = Array.from({ length: count }, (_, id) => ({
        id,
        command: bad.repeat(9999),
        state: "Running" as const,
        since: 1,
        until: undefined,
        output: { from: 0, bytes: Buffer.from(`${bad.repeat(999)}\n`.repeat(99)) },
      }));
      const text = note(jobs);
      assert(Buffer.byteLength(text) <= 16 << 10);
      assert(text.split(/[\n\u2028]/).every((line) => line.length <= 4096));
      assert.equal(JSON.parse(text).length, count);
    }
  }
});

test("job_start says of servers what holds on this system", () => {
  let said = "";
  jobs({
    registerTool: ({ name, description }: { name: string; description: string }) => {
      if (name === "job_start") said = description;
    },
    on: () => undefined,
  } as unknown as ExtensionAPI);
  assert.equal(said.includes("only those on Node can listen"), process.platform === "darwin", said);
  assert.doesNotMatch(said, /Nothing in this sandbox can listen/);
});
