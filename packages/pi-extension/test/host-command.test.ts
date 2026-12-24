import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { test } from "node:test";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import piecrust from "../src/index.ts";

type Execute = (id: string, params: unknown, signal?: AbortSignal) => Promise<unknown>;
type Seen = { line: string; key: unknown; body: string };

const examples: {
  requests: string[];
  answers: { failed: boolean; text: string; body: string }[];
} = JSON.parse(
  readFileSync(
    new URL("../../../crates/policy/tests/fixtures/host_command_messages.json", import.meta.url),
    "utf8",
  ),
);

/** The tool as pi gets it, before a proxy that answers like this. */
async function tool(
  answer: (response: ServerResponse) => void,
  run: (execute: Execute, seen: Seen[]) => Promise<void>,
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
  let execute: Execute | undefined;
  piecrust({
    on: () => {},
    registerTool: (definition: { name: string; execute: Execute }) => {
      if (definition.name === "host_command") execute = definition.execute;
    },
    on: () => {},
  } as unknown as ExtensionAPI);
  assert(execute);
  try {
    await run(execute, seen);
  } finally {
    proxy.closeAllConnections();
    proxy.close();
  }
}

test("the request reaches the proxy as the policy reads it", async () => {
  await tool(
    (response) => response.end(examples.answers[0]?.body),
    async (execute, seen) => {
      for (const body of examples.requests) await execute("1", JSON.parse(body));
      const expected = { line: "POST /host-command", key: "TOKEN" };
      assert.deepEqual(seen, examples.requests.map((body) => ({ ...expected, body })));
    },
  );
});

test("a failure is an error for the model, and what came before the answer is not", async () => {
  for (const { failed, text, body } of examples.answers) {
    await tool(
      (response) => {
        response.write("  ");
        response.end(` ${body}`);
      },
      async (execute) => {
        const told = execute("1", {});
        if (failed) await assert.rejects(told, { message: text });
        else assert.deepEqual(await told, { content: [{ type: "text", text }], details: {} });
      },
    );
  }
});

test("a proxy that refuses the request is not taken for a command that ran", async () => {
  await tool(
    (response) => response.writeHead(503).end("busy"),
    async (execute) => assert.rejects(execute("1", {}), { message: "busy" }),
  );
});

test("an abort closes the connection", async () => {
  const abort = new AbortController();
  let closed: Promise<void> | undefined;
  await tool(
    (response) => {
      closed = new Promise((close) => response.on("close", close));
      response.write(" ");
      abort.abort();
    },
    async (execute) => {
      await assert.rejects(execute("1", {}, abort.signal), { name: "AbortError" });
      await closed;
    },
  );
});
