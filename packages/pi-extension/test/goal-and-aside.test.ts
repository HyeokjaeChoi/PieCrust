import assert from "node:assert/strict";
import { test } from "node:test";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { aside } from "../src/features/aside/index.ts";
import { goal } from "../src/features/goal/index.ts";

type Handler = (event: { text: string }, ctx: unknown) => { action: string } | undefined;
type Shown = { id: string; state: string; answer: string; why: string };
type Request = { messages: { role: string; content: string }[]; signal: AbortSignal };
type Part = { type: string; text?: string };

/** pi with a model that answers with these parts, once it is let go. */
function load(parts: Part[], stopReason = "stop") {
  const handlers = new Map<string, Handler>();
  const shown: Shown[] = [];
  const requests: Request[] = [];
  const conversation = [{ role: "user", content: "before", timestamp: 1 }];
  let answers = (): void => {};
  const waits = new Promise<void>((resolve) => (answers = resolve));
  const streamSimple = (_model: unknown, { messages }: Request, { signal }: Request) => {
    requests.push({ messages, signal });
    const stopped = new Promise<void>((resolve) => {
      if (signal.aborted) resolve();
      else signal.addEventListener("abort", () => resolve());
    });
    const until = Promise.race([waits, stopped]);
    return {
      async *[Symbol.asyncIterator]() {
        await until;
        for (const { type, text } of parts) if (type === "text") yield { type: "text_delta", delta: text };
      },
      result: async () => ({ content: parts, stopReason: signal.aborted ? "aborted" : stopReason }),
    };
  };
  // Nothing else of pi is there: whatever would add to the conversation throws.
  aside(
    { on: (name: string, handler: Handler) => handlers.set(name, handler) } as unknown as ExtensionAPI,
    (messages) => [...messages] as unknown as ReturnType<typeof import("@earendil-works/pi-coding-agent").convertToLlm>,
  );
  const ctx = {
    model: {},
    thinkingLevel: "off",
    modelRegistry: { streamSimple },
    sessionManager: {
      buildSessionProjection: () => ({ messages: conversation }),
      getSessionId: () => "s",
    },
    ui: { setStatus: (_key: string, text: string) => shown.push(JSON.parse(text) as Shown) },
  };
  return {
    shown,
    requests,
    conversation,
    answers,
    input: (text: string) => handlers.get("input")?.({ text }, ctx),
    over: async (id: string): Promise<Shown> => {
      for (;;) {
        const last = shown.findLast((one) => one.id === id && one.state !== "answers");
        if (last) return last;
        await new Promise(setImmediate);
      }
    },
  };
}

const put = (id: string, question: string): string => `/piecrust-aside ${JSON.stringify({ id, question })}`;

test("a side question gets into the conversation, or a message of the user is taken for one", async () => {
  const pi = load([{ type: "text", text: "ten" }]);
  for (const text of ["why?", "/piecrust-asides", `see ${put("1", "x")}`, `${put("1", "x")}\nand more`]) {
    assert.equal(pi.input(text), undefined, text);
  }
  // Malformed payloads and non-string ids are ignored without throwing.
  assert.deepEqual(pi.input("/piecrust-aside {not-json}"), { action: "handled" });
  assert.deepEqual(pi.input('/piecrust-aside {"id":1,"question":"x"}'), { action: "handled" });
  assert.equal(pi.requests.length, 0);

  const maxId = "18446744073709551615";
  assert.deepEqual(pi.input(put(maxId, "how\nmany?")), { action: "handled" });
  // A duplicate open id does not replace the running one.
  assert.deepEqual(pi.input(put(maxId, "other")), { action: "handled" });
  pi.answers();
  assert.deepEqual(await pi.over(maxId), { id: maxId, state: "done", answer: "ten", why: "" });
  assert.equal(pi.requests.length, 1);
  const [before, asked] = pi.requests[0]?.messages ?? [];
  assert.equal(before?.content, "before");
  assert(asked?.content.endsWith("how\nmany?"));
  assert.equal(pi.conversation.length, 1);
});

test("an answer that is cut, too long, empty or refused looks like a whole one", async () => {
  const over = async (parts: Part[], stopReason?: string): Promise<Shown> => {
    const pi = load(parts, stopReason);
    pi.input(put("1", "x"));
    pi.answers();
    return pi.over("1");
  };
  assert.equal((await over([{ type: "text", text: "half" }], "length")).state, "cut");
  const long = await over([{ type: "text", text: "가".repeat(6000) }]);
  assert.equal(long.state, "cut");
  // 16 KiB hold 5461 of three bytes each, and one byte more.
  assert.equal(long.answer, "가".repeat(5461));
  const calls = await over([{ type: "toolCall" }], "toolUse");
  assert.deepEqual([calls.state, calls.answer], ["failed", ""]);
  assert.match(calls.why, /tool/);
  assert.equal((await over([], "error")).state, "failed");
});

test("the stop of one side question stops another", async () => {
  const pi = load([{ type: "text", text: "ten" }]);
  const first = "18446744073709551614";
  const second = "18446744073709551615";
  pi.input(put(first, "x"));
  pi.input(put(second, "y"));
  // Wait until both requests have started before stopping the first one.
  while (pi.requests.length < 2) await new Promise(setImmediate);
  assert.deepEqual(pi.input(`/piecrust-aside-stop ${first}`), { action: "handled" });
  assert.equal((await pi.over(first)).state, "failed");
  assert.deepEqual(
    pi.requests.map(({ signal }) => signal.aborted),
    [true, false],
  );
  pi.answers();
  assert.equal((await pi.over(second)).state, "done");
});

test("the run goes on after the agent has said that the goal is reached", async () => {
  type Tool = { execute: (...args: unknown[]) => Promise<{ terminate?: boolean }> };
  const tools: Tool[] = [];
  const shown: string[] = [];
  goal({ registerTool: (tool: Tool) => tools.push(tool) } as unknown as ExtensionAPI);
  const ctx = { ui: { setStatus: (key: string, text: string) => shown.push(`${key}: ${text}`) } };
  const input = { state: "stuck", why: "a key\nis missing" };
  const result = await tools[0]?.execute("1", input, undefined, undefined, ctx);
  assert.equal(result?.terminate, true);
  assert.deepEqual(shown, ["goal: stuck\na key\nis missing"]);
});
