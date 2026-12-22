#!/usr/bin/env python3
"""Write one broken copy of the spec folder per seeded bug into <outdir>.
Fails if a pattern no longer matches."""
import pathlib, shutil, sys

spec, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
BUGS = {
    # The request ended, but the intent that comes back from disk still starts the action.
    "abort_race": ("            | Settled(s) => { manager: m, effects: Set(RecordResult({ id: id, settlement: s })) }",
                   "            | Settled(_) => m.move(id, Running, Set(Start({ id: id, act: m.requests.get(id).act })))"),
    # After a restart an unfinished request is shown again, so it can run a second time.
    "ask_again_after_crash": ("| IntentOnly => Settled(Unknown)", "| IntentOnly => Pending"),
    # IDs are a plain counter, so an old answer matches a new request.
    "counter_only_ids": ("    process: process,\n    next: 1,", "    process: 0,\n    next: 1,"),
    # An answer goes to whatever is on screen now, not to the request it names.
    "answer_by_position": ("      | Answered(a) =>\n          if (not(m.uis.contains(a.ui)) or not(front(m).contains(a.id))) ignore(m)\n          else {",
                           "      | Answered(b) =>\n          if (not(m.uis.contains(b.ui)) or front(m) == Set()) ignore(m)\n          else {\n            val a = { ...b, id: front(m).fold(b.id, (_, id) => id) }"),
    # Nobody starts the timer, so a request can wait for ever.
    "no_timer": ("Set(Respond(Waiting(id)), StartTimer(id))", "Set(Respond(Waiting(id)))"),
    # The requester left after the approval, and the push goes out anyway.
    "ghost_push": ("if (Set(Pending, RecordingIntent).contains(m.requests.get(id).phase)) m.settle(id, Abandoned)",
                   "if (m.requests.get(id).phase == Pending) m.settle(id, Abandoned)"),
    # An allowed host survives the crash of the session process.
    "host_survives_crash": ("      manager' = recover(watch.life + 1, POLICY, disk),",
                            "      manager' = recover(watch.life + 1, manager.hosts, disk),"),
}
text = (spec / "approval.qnt").read_text()
for name, (old, new) in BUGS.items():
    assert text.count(old) == 1, f"{name}: pattern found {text.count(old)} times"
    d = out / name
    shutil.rmtree(d, ignore_errors=True)
    shutil.copytree(spec, d, ignore=shutil.ignore_patterns("node_modules"))
    (d / "approval.qnt").write_text(text.replace(old, new))
    print(name)
