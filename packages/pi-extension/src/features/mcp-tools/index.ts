import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";

import type { ExtensionAPI, ExtensionUIContext, McpExtensionOptions } from "@earendil-works/pi-coding-agent";

/** One note for each server, `piecrust.mcp.<name>`, which `piecrust_client::mcp` reads. */
const NOTE = "piecrust.mcp.";
/** Bytes of a note. `crates/core` keeps 16 KiB and cuts the rest, which would break the JSON. */
const MOST = 14_000;

type Message = {
  id?: unknown;
  method?: string;
  params?: { cursor?: unknown };
  result?: { tools?: { name?: unknown; description?: unknown }[] };
  error?: { message?: unknown };
};

/** What is used of pi's stdio transport. */
type Transport = {
  readonly stderr: string;
  start(): Promise<void>;
  send(message: Message): Promise<void>;
  onMessage(listener: (message: Message) => void): void;
  onClose(listener: () => void): void;
};

type Server = {
  /** `running` once it has listed its tools, `failed` if it ends before that. */
  state: "starting" | "running" | "stopped" | "failed";
  error: string;
  tools: [string, string][];
};

/**
 * The MCP servers that the session process has written into `agent/mcp.json`, run by pi's own MCP,
 * and what becomes of each for the panel. pi tells no extension of that, so this one hands pi its
 * transports and listens on them.
 */
export async function mcpTools(pi: ExtensionAPI): Promise<void> {
  const agent = process.env.PI_CODING_AGENT_DIR;
  // A session without servers is as before.
  if (!agent || !existsSync(join(agent, "mcp.json"))) return;
  const { createMcpExtension } = await import("@earendil-works/pi-coding-agent");
  // The one that pi makes by itself. pi's `cli.js` lies in `pi-coding-agent/dist/bundle`, and
  // nothing gives this package by its name to an extension.
  const transports = join(dirname(process.argv[1] ?? ""), "../../../pi-mcp/dist/transports");
  const of = (name: string) => import(pathToFileURL(join(transports, name)).href);
  const { StdioTransport } = await of("stdio.js");
  const { StreamableHttpTransport } = await of("streamable-http.js");

  let ui: ExtensionUIContext | undefined;
  // Before pi's own, so that it is there when the first server starts.
  pi.on("session_start", (_event, context) => {
    ui = context.ui;
  });
  const createTransport: NonNullable<McpExtensionOptions["createTransport"]> = ({ name, config }, cwd) => {
    // As pi does with a configuration that has only what the session process writes into it. What
    // a remote server does is known outside, and the proxy is the only one there is.
    if ("url" in config) return new StreamableHttpTransport({ url: config.url, headers: config.headers });
    const { command, args } = config as { command: string; args: string[] };
    const transport = new StdioTransport({ command, args, cwd, env: {}, stderr: "pipe" });
    watch(transport, (note) => ui?.setStatus(NOTE + name, note));
    return transport;
  };
  createMcpExtension({ createTransport })(pi);
}

function watch(transport: Transport, tell: (note: string) => void): void {
  const server: Server = { state: "starting", error: "", tools: [] };
  /** The method of each request that waits, by its id. */
  const asked = new Map<unknown, Message>();
  const report = () => tell(note(server, transport.stderr));
  const start = transport.start.bind(transport);
  const send = transport.send.bind(transport);
  transport.start = async () => {
    report();
    try {
      await start();
    } catch (error) {
      server.state = "failed";
      server.error = error instanceof Error ? error.message : String(error);
      report();
      throw error;
    }
  };
  transport.send = (message) => {
    if (message.id !== undefined && message.method) asked.set(message.id, message);
    return send(message);
  };
  transport.onMessage((message) => {
    // A request of the server has an id as well, and a method.
    const request = message.method ? undefined : asked.get(message.id);
    if (!request) return;
    asked.delete(message.id);
    if (request.method !== "initialize" && request.method !== "tools/list") return;
    if (message.error) {
      server.error = String(message.error.message);
      // Without a first list the session has no tool of this server.
      if (server.state !== "running") server.state = "failed";
    } else if (request.method === "tools/list") {
      // The first page begins the list anew.
      if (request.params?.cursor === undefined) server.tools = [];
      for (const tool of message.result?.tools ?? []) {
        server.tools.push([String(tool.name), String(tool.description ?? "")]);
      }
      server.state = "running";
      server.error = "";
    } else {
      return;
    }
    report();
  });
  transport.onClose(() => {
    server.state = server.state === "running" ? "stopped" : "failed";
    report();
  });
}

/** JSON on many lines, each short enough to arrive whole, and all of it within [`MOST`]. */
function note({ state, error, tools }: Server, stderr: string): string {
  const over = state === "stopped" || state === "failed";
  const report = {
    state,
    error: cut(error, 500),
    output: over ? stderr.trimEnd().split("\n").slice(-20).map((line) => cut(line, 200)) : [],
    tools: [] as [string, string][],
    more: 0,
  };
  const size = (value: unknown) => Buffer.byteLength(JSON.stringify(value, null, 1));
  let used = size(report);
  for (const [name, about] of tools) {
    const tool: [string, string] = [cut(name, 128), cut(about, 300)];
    // Without its description it may still fit. A nested value takes a few bytes more.
    if (used + size(tool) + 16 > MOST) tool[1] = "";
    if (used + size(tool) + 16 > MOST) {
      report.more += 1;
      continue;
    }
    used += size(tool) + 16;
    report.tools.push(tool);
  }
  return JSON.stringify(report, null, 1);
}

/** At most this many characters, and no half of one. */
function cut(text: string, most: number): string {
  const characters = Array.from(text);
  const short = characters.length > most ? `${characters.slice(0, most).join("")}…` : text;
  return short.toWellFormed();
}
