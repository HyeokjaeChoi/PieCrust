import { closeSync, lstatSync, openSync, rmSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, relative, resolve } from "node:path";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { ask } from "../../shared/ask-proxy.ts";

const DESCRIPTION = `Make one new image from a description, as a new file in the workspace.
- The description leaves this computer, costs money and the user sees it, so put no secret and no \
private text of the workspace in it.
- Each image costs about $0.04. There are 30 in a session, one after the other, so ask for one only \
if the task needs it, and describe all of it at once.
- You get the path and the size, not the image. Read the file if you have to see it.
- It is off until the user turns it on for this session. If it is off, go on without it, and tell \
the user once if it would help much.`;

/** The last two are those that `piecrust_policy::images::Description` reads. It refuses any other. */
const PARAMETERS = {
  type: "object",
  properties: {
    path: {
      type: "string",
      description:
        "Where the new file goes, in a folder that exists and under a name that is free. The ending \
is added: it depends on what comes back.",
    },
    prompt: { type: "string", description: "One line of at most 2,000 characters." },
    shape: { type: "string", enum: ["square", "wide", "tall"] },
  },
  required: ["path", "prompt", "shape"],
  additionalProperties: false,
} as const;

/** As `piecrust_policy::images::read` names them, each with what may stand for it. */
const ENDINGS = ["png", "jpg", "jpeg", "webp"];

/** What the session process gives back. The cost is in millionths of a dollar, if it is known. */
type Made = { kind: string; cost: number | null; data: string };

/** A tool that has an image made and puts it into the workspace, with the rights of the sandbox. */
export function image(pi: ExtensionAPI): void {
  pi.registerTool({
    name: "make_image",
    label: "Make an image",
    description: DESCRIPTION,
    parameters: PARAMETERS,
    execute: async (_id, { path, prompt, shape }, signal, _onUpdate, ctx) => {
      const bare = path.replace(/\.(png|jpe?g|webp)$/i, "");
      const place = resolve(ctx.cwd, bare);
      // Before anything is paid for.
      if (!/[^./][^/]*$/.test(bare)) throw new Error("the path names no file");
      hasRoom(place);
      const { kind, cost, data } = await ask<Made>("/image", { prompt, shape }, signal);
      const file = `${place}.${kind}`;
      const bytes = Buffer.from(data, "base64");
      // Only a new one, whatever came there meanwhile.
      writeFileSync(file, bytes, { flag: "wx" });
      const way = relative(ctx.cwd, file);
      const shown = way.startsWith("..") || isAbsolute(way) ? file : way;
      const price = cost === null ? "cost unknown" : `about $${(cost / 1e6).toFixed(3)}`;
      const text = [shown, size(bytes), price].filter(Boolean).join(" · ");
      return { content: [{ type: "text" as const, text }], details: {} };
    },
  });
}

/** Fails if no new file can be written there, by writing one. */
function hasRoom(place: string): void {
  const taken = ENDINGS.map((ending) => `${place}.${ending}`).find(
    // Also a link that leads nowhere is a name that is taken.
    (file) => lstatSync(file, { throwIfNoEntry: false }),
  );
  if (taken) throw new Error(`${taken} exists already. Nothing was asked for. Take another name`);
  const probe = `${place}.part`;
  try {
    closeSync(openSync(probe, "wx"));
    rmSync(probe);
  } catch (error) {
    const why = error instanceof Error ? error.message : String(error);
    throw new Error(`no file can be written into ${dirname(place)}. Nothing was asked for: ${why}`);
  }
}

/** Width and height, as the head of a PNG or a JPEG says them. */
function size(bytes: Buffer): string | undefined {
  const pixels = (width: number, height: number) => `${width} × ${height} px`;
  if (bytes.length >= 24 && bytes.toString("latin1", 1, 4) === "PNG") {
    return pixels(bytes.readUInt32BE(16), bytes.readUInt32BE(20));
  }
  // The parts of a JPEG, each with its length, up to the one that begins a frame.
  for (let at = 2; bytes[0] === 0xff && at + 9 <= bytes.length && bytes[at] === 0xff; ) {
    const mark = bytes.readUInt8(at + 1);
    if (mark >= 0xc0 && mark <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(mark)) {
      return pixels(bytes.readUInt16BE(at + 7), bytes.readUInt16BE(at + 5));
    }
    at += 2 + bytes.readUInt16BE(at + 2);
  }
  return undefined;
}
