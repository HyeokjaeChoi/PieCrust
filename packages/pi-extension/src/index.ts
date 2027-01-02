import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { aside } from "./features/aside/index.ts";
import { askUser } from "./features/ask-user/index.ts";
import { browser } from "./features/browser/index.ts";
import { explore } from "./features/explore/index.ts";
import { goal } from "./features/goal/index.ts";
import { hooks } from "./features/hooks/index.ts";
import { hostCommand } from "./features/host-command/index.ts";
import { image } from "./features/image/index.ts";
import { jobs } from "./features/jobs/index.ts";
import { mcpTools } from "./features/mcp-tools/index.ts";
import { parts } from "./features/parts/index.ts";
import { plan } from "./features/plan/index.ts";
import { proposePullRequest } from "./features/pull-request/index.ts";
import { remember } from "./features/remember/index.ts";
import { search } from "./features/search/index.ts";
import { todo } from "./features/todo/index.ts";

/**
 * What PieCrust adds to pi. It runs in the sandbox beside code that nobody trusts, so it decides
 * nothing: whatever it can do, that code can do as well.
 *
 * The session process brings these files along and puts them where nothing in the sandbox writes
 * (`crates/boundary`), so a new file has to be named there.
 *
 * What a feature wants to show, it says with `ctx.ui.setStatus(key, text)`, one value per line.
 * It arrives as `Status::note(key)` in `crates/core`, short, cleaned and marked as from inside.
 */
export default async function piecrust(pi: ExtensionAPI): Promise<void> {
  hostCommand(pi);
  search(pi);
  image(pi);
  plan(pi);
  goal(pi);
  todo(pi);
  jobs(pi);
  remember(pi);
  parts(pi);
  proposePullRequest(pi);
  askUser(pi);
  aside(pi);
  explore(pi);
  browser(pi);
  await mcpTools(pi);
  // The last: what the others have refused or taken is no matter of a hook.
  hooks(pi);
}
