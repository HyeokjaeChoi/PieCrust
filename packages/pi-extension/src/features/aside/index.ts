import type { ExtensionAPI, ExtensionContext, convertToLlm as ConvertToLlm } from "@earendil-works/pi-coding-agent";

type RawMessages = Parameters<typeof ConvertToLlm>[0];
type LlmMessages = ReturnType<typeof ConvertToLlm>;
type Convert = (messages: RawMessages) => LlmMessages | Promise<LlmMessages>;

const loadConvert: Convert = async (messages) => {
  const { convertToLlm } = await import("@earendil-works/pi-coding-agent");
  return convertToLlm(messages);
};

const PUT = /^\/piecrust-aside (\{.*\})$/;
const STOP = /^\/piecrust-aside-stop (\d+)$/;

const ABOUT = `[PieCrust side question] The user asks this beside the work. Answer from the \
conversation above, in the user's language and in a few sentences. Call no tool: none runs here. If \
the conversation does not say it, say so. Your answer is shown beside the conversation and never \
becomes a part of it, so do not promise to do anything.

`;

/** Bytes of an answer that are shown. */
const ROOM = 16 << 10;
/** Tokens. The proxy holds the price of all of them back from the limit of the user. */
const MOST = 8192;
const EVERY = 250;

type State = "answers" | "done" | "cut" | "failed";

/** What fits, without half a character at its end. */
function short(text: string): string {
  const bytes = Buffer.from(text);
  if (bytes.length <= ROOM) return text;
  let end = ROOM;
  while (((bytes[end] ?? 0) & 0xc0) === 0x80) end -= 1;
  return bytes.subarray(0, end).toString();
}

/**
 * Answers a side question of the user with one request: the conversation as the model has it, and
 * the question. Nothing is added to the conversation or to pi's record, and nothing carries out a
 * tool call. The tools are named all the same, so that the request begins like those of the
 * conversation and the provider's cache of that holds.
 *
 * The session process alone sends the two commands, and shows only answers to questions that the
 * user has put.
 */
export function aside(pi: ExtensionAPI, convert: Convert = loadConvert): void {
  const open = new Map<string, AbortController>();

  async function answer(id: string, question: string, ctx: ExtensionContext, signal: AbortSignal): Promise<void> {
    let text = "";
    const say = (state: State, why = ""): void => {
      ctx.ui.setStatus("aside", JSON.stringify({ id, state, answer: short(text), why }));
    };
    say("answers");
    try {
      if (!ctx.model) throw new Error("No model is chosen.");
      const messages = await convert(ctx.sessionManager.buildSessionProjection().messages);
      if (signal.aborted) throw new Error("aborted");
      messages.push({ role: "user", content: ABOUT + question, timestamp: Date.now() });
      const level = ctx.thinkingLevel;
      const stream = ctx.modelRegistry.streamSimple(
        ctx.model,
        { messages },
        {
          signal,
          maxTokens: MOST,
          sessionId: ctx.sessionManager.getSessionId(),
          ...(level && level !== "off" ? { reasoning: level } : {}),
        },
      );
      let said = Date.now();
      for await (const event of stream) {
        if (event.type !== "text_delta") continue;
        text += event.delta;
        if (Date.now() - said < EVERY) continue;
        said = Date.now();
        say("answers");
      }
      const { content, stopReason, errorMessage } = await stream.result();
      if (stopReason === "error" || stopReason === "aborted") throw new Error(errorMessage ?? stopReason);
      text = content.flatMap((part) => (part.type === "text" ? [part.text] : [])).join("\n");
      if (text.trim() === "") return say("failed", "The model wrote no answer. It may have wanted to use a tool.");
      say(stopReason === "length" || short(text) !== text ? "cut" : "done");
    } catch (error) {
      say("failed", error instanceof Error ? error.message : String(error));
    }
  }

  pi.on("input", ({ text }, ctx) => {
    const [, stops] = STOP.exec(text) ?? [];
    if (stops !== undefined) {
      open.get(stops)?.abort();
      return { action: "handled" };
    }
    const [, put] = PUT.exec(text) ?? [];
    if (put === undefined) return undefined;
    let parsed: unknown;
    try {
      parsed = JSON.parse(put);
    } catch {
      return { action: "handled" };
    }
    if (typeof parsed !== "object" || parsed === null) return { action: "handled" };
    const { id, question } = parsed as { id?: unknown; question?: unknown };
    if (typeof id !== "string" || typeof question !== "string") return { action: "handled" };
    if (open.has(id)) return { action: "handled" };
    const stop = new AbortController();
    open.set(id, stop);
    // Beside the run that goes on: nobody waits for it.
    void answer(id, question, ctx, stop.signal).finally(() => open.delete(id));
    return { action: "handled" };
  });
}
