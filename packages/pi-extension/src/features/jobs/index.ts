import { spawn, type ChildProcess } from "node:child_process";
import type { Duplex } from "node:stream";
import { stripVTControlCharacters } from "node:util";

import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";

/** Jobs that run at once, and jobs that are remembered, with those that have ended. */
const MOST_RUNNING = 8;
const MOST_KEPT = 16;
/** Bytes of the end of an output that are kept, and bytes that one call gives back. */
const KEPT = 1 << 20;
const READ = 50 << 10;
/** Seconds that one call may wait for a job. */
const WAIT = 60;
/** How long the output may still come when the job is over: whoever left it can hold it open. */
const LAST_WORDS = 1000;
/** Between two words to the user about all jobs. */
const PAUSE = 1000;
/** Bytes of such a word. `crates/core` cuts a longer one. */
const NOTE = 16_000;

/** `piecrust_protocol::jobs` reads this name, and the names of a `State`. */
const KEY = "jobs";
/** What a UI sends to stop one job. No person writes it, and it never reaches the model. */
const STOP = /^\/piecrust-job-stop (\d+)$/;

type State =
  | "Running"
  | "Stopped"
  | "NotStarted"
  | "Unknown"
  | { Exited: number }
  | { Killed: number };

const START = `Start a shell command in the background, inside the sandbox, and go on without \
waiting for it: a long build or test, or a watcher. Use this and not "&" in bash.
- At most ${MOST_RUNNING} jobs run at once. The last 1 MB of each output is kept.
- Nobody wakes you when a job ends. Look with job_output. With the next message of the user you \
are told which jobs have ended.
- A job ends with the session, and when the user stops the run that started it. When its shell \
ends, everything that it left in the background is ended too.`;
const NODE_SERVERS_ONLY = `
- Of servers only those on Node can listen here, on localhost, such as vite or next dev. Those in \
Python or Go, esbuild --serve and workerd cannot on this system.`;

const ID = { type: "integer", description: "The number that job_start gave." } as const;

class Job {
  readonly id: number;
  readonly command: string;
  readonly since = seconds();
  until: number | undefined;
  state: State = "Running";
  /** The model has heard how it ended. */
  told = false;
  /**
   * Resolves when the command has its own session, or is over. What ends the jobs of a stopped run
   * spares the sessions that were there when pi came to rest, so the run must not end before.
   */
  readonly begun: Promise<unknown>;
  /** Resolves when it is over. */
  readonly over: Promise<void>;
  /** Up to twice what is kept, so that the end is seldom moved to the front. */
  #output: Buffer = Buffer.allocUnsafe(2 * KEPT);
  #used = 0;
  /** Bytes that were dropped before those. */
  #dropped = 0;
  #line: Duplex | undefined;

  constructor(id: number, command: string, directory: string, changed: () => void) {
    this.id = id;
    this.command = command;
    // Our own watcher, which PieCrust also puts before a command on the host. It gives the command
    // a session of its own and ends all of that session, asks first and kills after 15 seconds.
    // pi's way ends one process group only, and leaves a child that opened another. The watcher
    // stays in the session of pi, so what ends the jobs of a stopped run leaves it to tell.
    // On Linux it is told the number of the descriptor that is the line.
    const line = process.platform === "linux" ? ["3"] : [];
    const watcher = spawn(
      process.env.PIECRUST_INSIDE ?? "",
      ["host", ...line, "/bin/bash", "bash", "-c", command],
      { cwd: directory, stdio: ["ignore", "pipe", "pipe", "pipe"] },
    );
    this.over = this.#follow(watcher, changed);
    this.begun = Promise.race([this.over, new Promise((begun) => this.#line?.once("data", begun))]);
  }

  /** The last bytes of the output, and at which byte of the whole they begin. */
  get output(): { from: number; bytes: Buffer } {
    return { from: this.#dropped, bytes: this.#output.subarray(0, this.#used) };
  }

  /** Ends all of it. The watcher takes the end of the line for the order. */
  stop(): void {
    this.#line?.end();
  }

  #take(bytes: Buffer): void {
    if (this.#used + bytes.length > this.#output.length) {
      const over = this.#used - KEPT;
      this.#output.copyWithin(0, over, this.#used);
      this.#dropped += over;
      this.#used = KEPT;
    }
    // A pipe gives 64 KB at once, so there is room.
    this.#used += bytes.copy(this.#output, this.#used);
  }

  async #follow(watcher: ChildProcess, changed: () => void): Promise<void> {
    let report = "";
    let failed = false;
    this.#line = watcher.stdio[3] as Duplex;
    // A watcher that is gone is told nothing. Its exit says so.
    this.#line.on("error", () => {});
    this.#line.on("data", (bytes: Buffer) => {
      report = (report + bytes.toString("latin1")).slice(0, 64);
    });
    for (const output of [watcher.stdout, watcher.stderr]) {
      output?.on("data", (bytes: Buffer) => {
        this.#take(bytes);
        changed();
      });
    }
    await new Promise<void>((over) => {
      watcher.on("error", () => {
        failed = true;
        over();
      });
      watcher.on("close", () => over());
      watcher.on("exit", () => setTimeout(over, LAST_WORDS).unref());
    });
    for (const stream of watcher.stdio) stream?.destroy();
    this.#output = Buffer.from(this.#output.subarray(Math.max(0, this.#used - KEPT), this.#used));
    this.#dropped += this.#used - this.#output.length;
    this.#used = this.#output.length;
    this.state = failed ? "NotStarted" : ended(report);
    this.until = seconds();
    changed();
  }
}

type Told = Pick<Job, "id" | "command" | "since" | "until" | "output"> & {
  state: State | "Done" | "Failed" | "Limit";
  /** An explorer says its model. */
  model?: string;
  /** What it is, if it is no explorer. */
  role?: unknown;
};

function seconds(): number {
  return Math.floor(Date.now() / 1000);
}

/** What the watcher writes: that the command runs, and one line when nothing of it is left. */
export function ended(report: string): State {
  const [, word, number] = /^(?:started\n)?(exited|killed|stopped|failed)(?: (-?\d+))?\n$/.exec(report) ?? [];
  switch (word) {
    case "exited":
      return { Exited: Number(number) };
    case "killed":
      return { Killed: Number(number) };
    case "stopped":
      return "Stopped";
    case "failed":
      return "NotStarted";
    default:
      return "Unknown";
  }
}

/** How a job goes, for the model. */
function words({ id, command, state, since, until }: Job): string {
  const name = `Job ${id}`;
  const went = (() => {
    if (state === "Running") return `runs for ${seconds() - since} s`;
    const after = `after ${(until ?? since) - since} s`;
    if (state === "Stopped") return `was stopped ${after}`;
    if (state === "NotStarted") return "could not be started";
    if (state === "Unknown") return `is gone ${after}, and nobody knows how it ended`;
    if ("Exited" in state) return `ended with exit status ${state.Exited} ${after}`;
    // The user stops a run: that kills its jobs.
    return `was ended by signal ${state.Killed} ${after}`;
  })();
  return `${name} ${went}: ${cut(command, 200)}`;
}

export function cut(text: string, most: number): string {
  return text.length > most ? `${text.slice(0, most).toWellFormed()}…` : text;
}

/** Whole characters from this byte on, and where they end. */
function part({ from, bytes }: Job["output"], offset: number): { text: string; next: number } {
  // The later bytes of a character are 10xxxxxx.
  const within = (at: number) => at < bytes.length && ((bytes[at] ?? 0) & 0xc0) === 0x80;
  let start = Math.min(Math.max(offset - from, 0), bytes.length);
  while (within(start)) start++;
  let end = Math.min(start + READ, bytes.length);
  while (end > start && within(end)) end--;
  return { text: plain(bytes.toString("utf8", start, end)), next: from + end };
}

/** Without colours, and without what a progress bar has written over. */
function plain(text: string): string {
  const lines = stripVTControlCharacters(text).split(/\r*\n/);
  return lines.map((line) => line.slice(line.lastIndexOf("\r") + 1)).join("\n");
}

/** What the user sees of all jobs, the newest first, as JSON on many lines. */
export function note(jobs: Told[]): string {
  let text = "";
  // The less there is room for, the less of each output.
  for (const [lines, width] of [
    [40, 300],
    [20, 300],
    [8, 200],
    [3, 200],
    [0, 60],
  ] as const) {
    const each = jobs.toReversed().map(({ id, model, role, command, state, since, until, output }) => {
      const end = plain(output.bytes.subarray(-lines * width * 4 || output.bytes.length).toString());
      const last = lines ? end.trimEnd().split("\n").slice(-lines) : [];
      return {
        id,
        // Left out of the note of the jobs, which has none.
        model,
        role,
        command: cut(command, width),
        state,
        since,
        until: until ?? null,
        output: last.map((line) => cut(line, width)),
      };
    });
    // These two are line breaks on the way, and JSON has none in a string.
    text = JSON.stringify(each, null, 1).replace(
      /[\u2028\u2029]/g,
      (c) => `\\u${c.charCodeAt(0).toString(16)}`,
    );
    if (Buffer.byteLength(text) <= NOTE) break;
  }
  return text;
}

/** Whether an earlier process of this session has started a job. Ask before this one does. */
function startedBefore({ sessionManager }: ExtensionContext): boolean {
  return sessionManager.getEntries().some((entry) => {
    const said = entry.type === "message" ? entry.message : undefined;
    return said?.role === "toolResult" && said.toolName === "job_start" && !said.isError;
  });
}

/** Commands in the background: tools for the model, and a word to the user about each of them. */
export function jobs(pi: ExtensionAPI): void {
  const all: Job[] = [];
  let last = 0;
  let ui: ExtensionContext["ui"] | undefined;
  let pause: NodeJS.Timeout | undefined;
  let stale = false;
  let asked = false;

  const show = (): void => {
    stale = pause !== undefined;
    if (stale) return;
    ui?.setStatus(KEY, note(all));
    pause = setTimeout(() => {
      pause = undefined;
      if (stale) show();
    }, PAUSE).unref();
  };

  const find = (id: number): Job => {
    const job = all.find((job) => job.id === id);
    if (!job) {
      throw new Error(`There is no job ${id}. The jobs of an earlier session are gone.`);
    }
    return job;
  };

  /** Waits for its end, but not longer than this. */
  const wait = async (job: Job, limit: number, signal: AbortSignal | undefined): Promise<void> => {
    let done = (): void => {};
    const enough = new Promise<void>((resolve) => (done = resolve));
    const timer = setTimeout(done, limit * 1000);
    signal?.addEventListener("abort", done);
    if (!signal?.aborted) await Promise.race([job.over, enough]);
    signal?.removeEventListener("abort", done);
    clearTimeout(timer);
  };

  const say = (job: Job): string => {
    job.told ||= job.state !== "Running";
    return words(job);
  };
  const answer = (text: string) => ({ content: [{ type: "text" as const, text }], details: {} });

  pi.registerTool({
    name: "job_start",
    label: "Start job",
    description: START + (process.platform === "darwin" ? NODE_SERVERS_ONLY : ""),
    parameters: {
      type: "object",
      properties: { command: { type: "string", minLength: 1 } },
      required: ["command"],
      additionalProperties: false,
    } as const,
    async execute(_id, { command }, _signal, _update, ctx) {
      if (all.filter((job) => job.state === "Running").length >= MOST_RUNNING) {
        throw new Error(`${MOST_RUNNING} jobs run already. Stop one with job_stop first.`);
      }
      const oldest = all.findIndex((job) => job.state !== "Running");
      if (all.length >= MOST_KEPT) all.splice(oldest, 1);
      ui = ctx.ui;
      const job = new Job(++last, command, ctx.cwd, show);
      all.push(job);
      show();
      await job.begun;
      return answer(`Job ${job.id} is started.`);
    },
  });

  pi.registerTool({
    name: "job_output",
    label: "Job output",
    description: `How a job goes, and up to ${READ >> 10} KB of its output, stdout and stderr together.`,
    parameters: {
      type: "object",
      properties: {
        id: ID,
        offset: {
          type: "integer",
          minimum: 0,
          description: "From this byte on. The last answer says where to go on. Without it you get the end.",
        },
        wait: {
          type: "integer",
          minimum: 0,
          maximum: WAIT,
          description: `Wait up to this many seconds for the job to end, at most ${WAIT}.`,
        },
      },
      required: ["id"],
      additionalProperties: false,
    } as const,
    async execute(_id, { id, offset, wait: limit }, signal) {
      const job = find(id);
      if (limit) await wait(job, Math.min(limit, WAIT), signal);
      const { output } = job;
      const size = output.from + output.bytes.length;
      const { text, next } = part(output, offset ?? size - READ);
      const lost = offset !== undefined && offset < output.from;
      const more = next < size ? ` ${size - next} more bytes follow.` : "";
      return answer(
        `${say(job)}\n${lost ? `Only the output from byte ${output.from} on is kept. ` : ""}` +
          `Go on from byte ${next}.${more} Everything below this line is its output.\n${text}`,
      );
    },
  });

  pi.registerTool({
    name: "job_stop",
    label: "Stop job",
    description: "End a job and everything that it started. This can take 15 seconds.",
    parameters: {
      type: "object",
      properties: { id: ID },
      required: ["id"],
      additionalProperties: false,
    } as const,
    async execute(_id, { id }, signal) {
      const job = find(id);
      job.stop();
      // The watcher kills after 15 seconds.
      await wait(job, 20, signal);
      return answer(say(job));
    },
  });

  pi.registerTool({
    name: "job_list",
    label: "List jobs",
    description: "All jobs of this session, and how they go.",
    parameters: { type: "object", properties: {}, additionalProperties: false } as const,
    async execute() {
      return answer(all.map(say).join("\n") || "There are no jobs.");
    },
  });

  pi.on("input", ({ text }) => {
    const [, id] = STOP.exec(text) ?? [];
    if (id === undefined) return;
    all.find((job) => job.id === Number(id))?.stop();
    return { action: "handled" };
  });

  // Nothing wakes the model when a job ends. It hears of it when the user speaks next.
  pi.on("before_agent_start", (_event, ctx) => {
    const news = all.filter((job) => job.state !== "Running" && !job.told).map(say);
    // The conversation goes on after a session was closed, and no job does.
    if (!asked && startedBefore(ctx)) {
      news.push("The session was closed meanwhile. All its jobs are gone, and the numbers begin again.");
    }
    asked = true;
    if (!news.length) return;
    const content = `[PieCrust] Since the last message:\n${news.join("\n")}`;
    return { message: { customType: "piecrust-jobs", content, display: false } };
  });
}
