/** What PieCrust says to a request of the sandbox. If it refuses or fails, its words are the error. */
export async function ask<Answer>(
  path: string,
  request: unknown,
  signal: AbortSignal | undefined,
): Promise<Answer> {
  // The one way out of the sandbox, with the token of this session in it.
  const proxy = new URL(process.env.HTTPS_PROXY ?? "");
  const response = await fetch(`http://${proxy.host}${path}`, {
    method: "POST",
    headers: { "x-api-key": proxy.password },
    body: JSON.stringify(request),
    // An abort closes the connection, which ends what it has started.
    signal: signal ?? null,
  });
  if (!response.ok) {
    throw new Error(await response.text());
  }
  // Spaces may come first while the user thinks and a program runs.
  const answer = (await response.json()) as { failed: boolean; text: string };
  if (answer.failed) {
    throw new Error(answer.text);
  }
  return answer as Answer;
}

/** The same where the answer is text, in the form that a tool gives to the model. */
export async function askProxy(path: string, request: unknown, signal: AbortSignal | undefined) {
  const { text } = await ask<{ text: string }>(path, request, signal);
  return { content: [{ type: "text" as const, text }], details: {} };
}
