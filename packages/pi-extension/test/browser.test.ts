import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { test } from "node:test";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { browser } from "../src/features/browser/index.ts";

type Execute = (id: string, params: unknown, signal?: AbortSignal) => Promise<unknown>;
type Call = (name: string, params: unknown, signal?: AbortSignal) => Promise<unknown>;
type Seen = { line: string; key: unknown; body: string };

const examples: {
  requests: string[];
  answers: { failed: boolean; text: string; picture?: string; body: string }[];
} = JSON.parse(
  readFileSync(
    new URL("../../../crates/policy/tests/fixtures/browser_messages.json", import.meta.url),
    "utf8",
  ),
);

/** The tools as pi gets them, before a proxy that answers like this. */
async function tools(
  answer: (response: ServerResponse) => void,
  run: (call: Call, seen: Seen[]) => Promise<void>,
): Promise<void> {
  const seen: Seen[] = [];
  const proxy = createServer(async (request: IncomingMessage, response) => {
    let body = "";
    for await (const part of request.setEncoding("utf8")) body += part;
    seen.push({ line: `${request.method} ${request.url}`, key: request.headers["x-api-key"], body });
    answer(response);
  });
  await new Promise<void>((listens) => proxy.listen(0, "127.0.0.1", listens));
  process.env.HTTPS_PROXY = `http://piecrust:TOKEN@127.0.0.1:${(proxy.address() as AddressInfo).port}`;
  const registered = new Map<string, Execute>();
  browser({
    registerTool: (definition: { name: string; execute: Execute }) => {
      registered.set(definition.name, definition.execute);
    },
  } as unknown as ExtensionAPI);
  const call: Call = (name, params, signal) => {
    const execute = registered.get(name);
    assert(execute, name);
    return execute("1", params, signal);
  };
  try {
    await run(call, seen);
  } finally {
    proxy.closeAllConnections();
    proxy.close();
  }
}

test("cp24_browser_request_is_not_what_the_policy_reads", async () => {
  await tools(
    (response) => response.end(examples.answers[0]?.body),
    async (call, seen) => {
      for (const body of examples.requests) {
        const { action, ...params } = JSON.parse(body) as { action: string };
        const own = action === "open" || action === "look";
        await (own ? call(`browser_${action}`, params) : call("browser_act", { action, ...params }));
      }
      const expected = { line: "POST /browser", key: "TOKEN" };
      assert.deepEqual(seen, examples.requests.map((body) => ({ ...expected, body })));
    },
  );
});

test("cp24_browser_answer_reaches_the_model_wrong", async () => {
  for (const { failed, text, picture, body } of examples.answers) {
    await tools(
      (response) => {
        response.write("  ");
        response.end(` ${body}`);
      },
      async (call) => {
        const told = call("browser_look", { picture: true });
        if (failed) return assert.rejects(told, { message: text });
        const image = { type: "image", data: picture, mimeType: "image/jpeg" };
        const content = [{ type: "text", text }, ...(picture === undefined ? [] : [image])];
        assert.deepEqual(await told, { content, details: {} });
      },
    );
  }
});

test("cp24_refusal_of_the_proxy_is_taken_for_a_page", async () => {
  await tools(
    (response) => response.writeHead(503).end("busy"),
    async (call) => assert.rejects(call("browser_open", { url: "a" }), { message: "busy" }),
  );
});

test("cp24_abort_leaves_the_browser_request_open", async () => {
  const abort = new AbortController();
  let endedByProxy: Promise<boolean> | undefined;
  await tools(
    (response) => {
      endedByProxy = new Promise((tell) => response.on("close", () => tell(response.writableEnded)));
      response.write(" ");
      abort.abort();
      // Ends what the abort did not, so that the test fails and does not hang.
      setTimeout(() => response.end(examples.answers[0]?.body), 1000).unref();
    },
    async (call) => {
      await assert.rejects(call("browser_open", { url: "a" }, abort.signal), { name: "AbortError" });
      assert.equal(await endedByProxy, false);
    },
  );
});
