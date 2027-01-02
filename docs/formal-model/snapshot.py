#!/usr/bin/env python3
"""Pinned read-only snapshot of /root/ck2 for reproducible verification.

Default target: commit ff0c00a (latest audit-fix commit after 8c5a33f/10716d9).  The repository itself is never modified; `git archive` writes the
tree to a private temp dir.  Set CK2_DIR / CK2_COMMIT / CK2_SNAPSHOT to
override.
"""
from __future__ import annotations

import atexit
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

REPO = os.environ.get("CK2_DIR", "/root/ck2")
COMMIT = os.environ.get("CK2_COMMIT", "ff0c00a")
_CACHE: Path | None = None


def snapshot_root() -> Path:
    global _CACHE
    if _CACHE is not None and _CACHE.is_dir():
        return _CACHE
    env = os.environ.get("CK2_SNAPSHOT")
    if env and Path(env).is_dir():
        _CACHE = Path(env)
        return _CACHE
    commit = os.environ.get("CK2_COMMIT", COMMIT)
    tmp = Path(tempfile.mkdtemp(prefix="ck2-snapshot-"))
    archive = subprocess.run(
        ["git", "-C", os.environ.get("CK2_DIR", REPO), "archive", commit],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False,
    )
    if archive.returncode != 0:
        raise SystemExit(
            f"cannot archive commit {commit} from {REPO}: "
            f"{archive.stderr.decode(errors='replace').strip()}"
        )
    subprocess.run(["tar", "-x", "-C", str(tmp)], input=archive.stdout, check=True)
    atexit.register(lambda: shutil.rmtree(tmp, ignore_errors=True))
    os.environ["CK2_SNAPSHOT"] = str(tmp)
    _CACHE = tmp
    return _CACHE
