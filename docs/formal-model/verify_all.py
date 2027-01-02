#!/usr/bin/env python3
"""Run all formal/exhaustive checks against the pinned ChargeKit snapshot.

Usage:
    python3 /root/formal-model/verify_all.py
    CK2_COMMIT=ff0c00a python3 /root/formal-model/verify_all.py
"""
from __future__ import annotations

import os
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from snapshot import snapshot_root  # noqa: E402
import model_pdqc_hook  # noqa: E402
import model_watcher  # noqa: E402
import model_engine_gate  # noqa: E402


def main() -> int:
    t0 = time.time()
    snap = snapshot_root()
    commit = subprocess.run(
        ["git", "-C", "/root/ck2", "rev-parse", "--short", os.environ.get("CK2_COMMIT", "HEAD")],
        capture_output=True, text=True).stdout.strip()
    head = subprocess.run(
        ["git", "-C", "/root/ck2", "rev-parse", "--short", "HEAD"],
        capture_output=True, text=True).stdout.strip()
    print(f"ChargeKit formal verification")
    print(f"target commit: HEAD (resolved: {commit}); repo HEAD now: {head}")
    print(f"snapshot: {snap}")
    print("=" * 78)

    all_checks = []
    for title, mod in (
        ("PD/QC kernel hook (cvchg.c)", model_pdqc_hook),
        ("PD/QC watcher + launcher (pdqc-watch.sh / service.sh)", model_watcher),
        ("Engine selection gates (env.sh / customize / service / unthrottle / lite)", model_engine_gate),
    ):
        print(f"\n### {title} ###")
        checks = mod.run(snap)
        all_checks.extend((title, cid, desc) for cid, desc in checks)

    print("\n" + "=" * 78)
    print(f"TOTAL: {len(all_checks)} checks, {time.time() - t0:.1f}s")
    print("Counterexamples / gaps verified by this run:")
    for title, cid, desc in all_checks:
        if "counterexample" in desc.lower() or "未覆盖" in desc:
            print(f"  - {cid}: {desc}")
    print("\nUNPROVEN / ASSUMPTION items are listed in /root/formal-invariants-pdqc.md "
          "(sections 5-7).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
