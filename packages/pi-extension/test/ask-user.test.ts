import assert from "node:assert/strict";
import { test } from "node:test";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import piecrust from "../src/index.ts";

type Execute = (
  id: string,
  params: unknown,
  signal: AbortSignal | undefined,
  update: undefined,
  ctx: unknown,
) => Promise<{ content: { text: string }[] }>;

test("the question goes to the UI, and its answer back to the model", async () => {
  let execute: Execute | undefined;
  piecrust({
    on: () => {},
    registerTool: (definition: { name: string; execute: Execute }) => {
      if (definition.name === "ask_user") execute = definition.execute;
    },
  } as unknown as ExtensionAPI);
  assert(execute);

  const seen: unknown[][] = [];
  const ask = async (answer: string | undefined) => {
    const ctx = {
      ui: {
        select: async (title: string, options: string[]) => {
          seen.push([title, options]);
          return answer;
        },
      },
    };
    const params = { question: "Which?", choices: ["a", "b"] };
    const result = await execute!("1", params, undefined, undefined, ctx);
    return result.content[0]?.text;
  };

  assert.equal(await ask("b"), "The user answered: b");
  assert.equal(await ask(undefined), "The user did not answer.");
  assert.deepEqual(seen[0], ["Which?", ["a", "b"]]);
});
