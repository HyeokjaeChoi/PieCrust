#!/usr/bin/env python3
"""pick_traces.py <outdir> <file>...: copy traces without what the replay does not read."""
import json, pathlib, sys

out = pathlib.Path(sys.argv[1])
P = "approval_replay::approval::"
KEEP = [P + name for name in ("input", "manager", "effects", "journal")]
for path in map(pathlib.Path, sys.argv[2:]):
    states = json.loads(path.read_text())["states"]
    lines = ",\n".join(json.dumps({k: s[k] for k in ["#meta", *KEEP]}, separators=(",", ":")) for s in states)
    (out / path.name).write_text('{"#meta":{},"vars":%s,"states":[\n%s\n]}\n' % (json.dumps(KEEP), lines))
