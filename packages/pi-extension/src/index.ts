import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import { hostCommand } from "./features/host-command/index.ts";

/**
 * What PieCrust adds to pi. It runs in the sandbox beside code that nobody trusts, so it decides
 * nothing: whatever it can do, that code can do as well.
 *
 * The session process brings these files along and puts them where nothing in the sandbox writes
 * (`crates/boundary`), so a new file has to be named there.
 */
export default function piecrust(pi: ExtensionAPI): void {
  hostCommand(pi);
}
