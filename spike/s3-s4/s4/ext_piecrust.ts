// PieCrust extension: one tool that asks the trusted process to run a program. Two channels, to compare.
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
const PREFIX = "piecrust/1:";
export default function (pi: ExtensionAPI) {
  const http = async (body: object, signal?: AbortSignal) => {
    const r = await fetch(process.env.PIECRUST_URL!, { method: "POST", signal, body: JSON.stringify(body),
      headers: { "content-type": "application/json", "x-piecrust-token": process.env.ANTHROPIC_API_KEY! } });
    return r.ok ? r.json() : { error: `HTTP ${r.status}: ${(await r.text()).trim()}` };
  };
  const ui = async (body: object, signal: AbortSignal | undefined, ctx: any) => {
    const v = await ctx.ui.input(PREFIX + JSON.stringify(body), "", { signal });
    return v === undefined ? { error: "cancelled" } : JSON.parse(v);
  };
  pi.registerTool({
    name: "host_run", label: "Run on host", description: "Run one program outside the sandbox after the user approves. No shell.",
    parameters: { type: "object", required: ["program", "args"], properties: {
      program: { type: "string" }, args: { type: "array", items: { type: "string" } }, reason: { type: "string" }, channel: { type: "string" }, pad: { type: "number" } } } as any,
    async execute(id, p: any, signal, _u, ctx) {
      const { channel, pad, ...q } = p; const body = { ...q, toolCallId: id, ...(pad ? { pad: "x".repeat(pad) } : {}) };
      const t = Date.now(); let r: any;
      try { r = channel === "ui" ? await ui(body, signal, ctx) : await http(body, signal); }
      catch (e: any) { r = { error: signal?.aborted ? "cancelled" : `${e.name}: ${e.message} ${e.cause?.code ?? ""}` }; }
      const text = JSON.stringify(r); return { content: [{ type: "text", text: `${Date.now() - t}ms len=${text.length} ${text.slice(0, 600)}` }], details: {} };
    },
  });
}
