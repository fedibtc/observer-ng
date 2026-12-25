#!/usr/bin/env python3
"""Merge-queue CI entrypoint for this repository.

Runs, on the checked-out commit (the exact tree the queue is about to
promote): the server (whose Nix build runs its tests) and the React frontend,
the checks of the git pre-commit hook, and Clippy.

Usage:
  python3 .config/mergeq/ci.py
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]

STEPS = (
    ("server", ["nix", "build", "-L", "--no-link", ".#fmo_server"]),
    ("frontend", ["nix", "build", "-L", "--no-link", ".#fmo_frontend_react_default"]),
    # The same check that the git pre-commit hook does.
    ("lint", ["nix", "develop", "--ignore-environment", ".#lint", "--command", "./misc/git-hooks/pre-commit"]),
    ("clippy", ["nix", "develop", "-c", "just", "clippy"]),
)


def main() -> int:
    if shutil.which("nix") is None:
        print("ERROR: nix not found in PATH", file=sys.stderr, flush=True)
        return 1
    env = {**os.environ, "CI": "1"}
    for name, cmd in STEPS:
        print(f"==> {name}", flush=True)
        start = time.monotonic()
        rc = subprocess.run(cmd, cwd=REPO_ROOT, env=env, check=False).returncode
        elapsed = time.monotonic() - start
        if rc != 0:
            print(f"[FAIL] {name} (exit={rc}, {elapsed:.2f}s)", file=sys.stderr, flush=True)
            return rc
        print(f"[PASS] {name} ({elapsed:.2f}s)", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
