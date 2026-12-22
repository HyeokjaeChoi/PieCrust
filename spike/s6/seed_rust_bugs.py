#!/usr/bin/env python3
"""Run the replay against one seeded bug at a time, in a copy. Each must fail.
Usage: seed_rust_bugs.py <crate dir> <work dir> [extra cargo test args]"""
import pathlib, shutil, subprocess, sys

crate, work, extra = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2]).resolve(), sys.argv[3:]
START = "vec![Effect::Start(Approved { id, action: request.action.clone() })]"
RECORD = "vec![Effect::Withdraw(id), Effect::RecordIntent { id, action }]"
BUGS = {
    "abort_race": ("                (Phase::RecordingIntent, Action::Push { .. } | Action::HostCommand { .. }) => {",
                   "                (Phase::RecordingIntent | Phase::Settled(Settlement::Aborted), Action::Push { .. } | Action::HostCommand { .. }) => {"),
    "ask_again_after_crash": ("            (id, Request { action, phase: Phase::Settled(settlement) })",
                              "            let phase = if entry == JournalEntry::IntentOnly { Phase::Pending } else { Phase::Settled(settlement) };\n            (id, Request { action, phase })"),
    "start_before_the_intent_is_durable": (RECORD, "vec![Effect::Withdraw(id), Effect::RecordIntent { id, action: action.clone() }, Effect::Start(Approved { id, action })]"),
    "start_twice_in_one_step": (START, START.replace("vec![", "vec![Effect::Start(Approved { id, action: request.action.clone() }), ")),
    "answer_by_position": ("            if !state.uis.contains(&ui) || state.front() != Some(id) {\n                return vec![];\n            }",
                           "            if !state.uis.contains(&ui) {\n                return vec![];\n            }\n            let id = state.front().unwrap_or(id);"),
}
shutil.rmtree(work, ignore_errors=True)
shutil.copytree(crate, work / "rust", ignore=shutil.ignore_patterns("target"))
shutil.copytree(crate.parent / "spec", work / "spec")
source = work / "rust/src/approval.rs"
good, missed = source.read_text(), []
for name, (old, new) in BUGS.items():
    assert good.count(old) == 1, f"{name}: pattern found {good.count(old)} times"
    source.write_text(good.replace(old, new))
    r = subprocess.run(["cargo", "test", *extra], cwd=work / "rust", capture_output=True, text=True)
    out = r.stdout + r.stderr
    assert "could not compile" not in out, out
    line = next((l for l in out.splitlines() if (" step " in l and "itf.json" in l) or "repeated effect" in l), "")
    print(f"{'caught' if r.returncode else 'MISSED'}  {name}: {line.strip()[:170]}")
    if r.returncode == 0:
        missed.append(name)
sys.exit(bool(missed))
