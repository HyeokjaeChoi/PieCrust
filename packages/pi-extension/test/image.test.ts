import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { image } from "../src/features/image/index.ts";

type Execute = (...args: unknown[]) => Promise<{ content: { text: string }[] }>;
type Call = (path: string) => Promise<string>;

/** One pixel. */
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64",
);

const made = (kind: string, bytes: Buffer, cost: number | null) => (response: ServerResponse) =>
  response.end(JSON.stringify({ failed: false, kind, cost, data: bytes.toString("base64") }));

/** The tool in a workspace of its own, before a proxy that answers like this. */
async function tool(
  answer: (response: ServerResponse, workspace: string) => void,
  run: (call: Call, workspace: string, asked: string[]) => Promise<void>,
): Promise<void> {
  const workspace = mkdtempSync(join(tmpdir(), "piecrust-image-"));
  const asked: string[] = [];
  const proxy = createServer(async (request, response) => {
    let body = "";
    for await (const part of request.setEncoding("utf8")) body += part;
    asked.push(`${request.method} ${request.url} ${request.headers["x-api-key"]} ${body}`);
    answer(response, workspace);
  });
  await new Promise<void>((listens) => proxy.listen(0, "127.0.0.1", listens));
  process.env.HTTPS_PROXY = `http://piecrust:TOKEN@127.0.0.1:${(proxy.address() as AddressInfo).port}`;
  let execute: Execute | undefined;
  image({
    registerTool: (definition: { execute: Execute }) => {
      execute = definition.execute;
    },
  } as unknown as ExtensionAPI);
  const call: Call = async (path) => {
    const input = { path, prompt: "a red fox", shape: "wide" };
    const result = await execute?.("1", input, undefined, undefined, { cwd: workspace });
    return result?.content[0]?.text ?? "";
  };
  try {
    await run(call, workspace, asked);
  } finally {
    proxy.closeAllConnections();
    proxy.close();
    rmSync(workspace, { recursive: true });
  }
}

test("an image comes back without its path, its size or its cost", async () => {
  // A part before the one that says the size, which is 3 wide and 2 high.
  const jpeg = Buffer.from("ffd8ffe00004aabbffc0000b080002000301011100ffd9", "hex");
  for (const [kind, bytes, cost, told] of [
    ["png", PNG, 40_000, "art/fox.png · 1 × 1 px · about $0.040"],
    ["jpg", jpeg, null, "art/fox.jpg · 3 × 2 px · cost unknown"],
    ["webp", Buffer.from("RIFF....WEBP"), 33_600, "art/fox.webp · about $0.034"],
  ] as const) {
    await tool(made(kind, bytes, cost), async (call, workspace, asked) => {
      mkdirSync(join(workspace, "art"));
      // What comes back says the ending, and not the agent.
      assert.equal(await call("art/fox.jpeg"), told);
      assert.deepEqual(readdirSync(join(workspace, "art")), [`fox.${kind}`]);
      assert.deepEqual(readFileSync(join(workspace, `art/fox.${kind}`)), bytes);
      assert.deepEqual(asked, [`POST /image TOKEN {"prompt":"a red fox","shape":"wide"}`]);
    });
  }
});

test("an image is paid for that has no place", async () => {
  await tool(made("png", PNG, 40_000), async (call, workspace, asked) => {
    writeFileSync(join(workspace, "fox.jpg"), "mine");
    writeFileSync(join(workspace, "owl.part"), "mine");
    for (const path of ["fox.png", "fox", "none/fox", "owl", ".", "..", "", ".png", "art/"]) {
      await assert.rejects(call(path), Error, path);
    }
    assert.deepEqual(asked, []);
    assert.deepEqual(readdirSync(workspace).sort(), ["fox.jpg", "owl.part"]);
  });
});

test("an image replaces a file that came while it was made", async () => {
  const late = (response: ServerResponse, workspace: string) => {
    writeFileSync(join(workspace, "fox.png"), "mine");
    made("png", PNG, 40_000)(response);
  };
  await tool(late, async (call, workspace) => {
    await assert.rejects(call("fox"), /EEXIST/);
    assert.equal(readFileSync(join(workspace, "fox.png"), "utf8"), "mine");
  });
});

test("why there is no image is not told, or a file is left", async () => {
  const fails = (response: ServerResponse) =>
    response.end(JSON.stringify({ failed: true, text: "it is off" }));
  await tool(fails, async (call, workspace) => {
    await assert.rejects(call("fox"), /^Error: it is off$/);
    assert(!existsSync(join(workspace, "fox.part")));
  });
});
