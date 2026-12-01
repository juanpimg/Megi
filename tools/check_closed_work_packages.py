#!/usr/bin/env python3
"""Check docs/work-packages/closed.toml schema and commit stamps (Python only).

Usage:
    python3 tools/check_closed_work_packages.py [--root /path/to/repo]
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

CLOSED = Path("docs/work-packages/closed.toml")
REQUIRED = ("id", "metric", "commit")
HEX = re.compile(r"^[0-9a-f]{7,40}$")


def validate(data: dict, ancestor_check=None, queued_ids=None) -> list[str]:
    problems: list[str] = []
    tables = {key: value for key, value in data.items() if isinstance(value, dict)}
    if not tables:
        return ["closed.toml has no closed work packages"]
    seen: set[str] = set()
    for table_id, entry in tables.items():
        if not re.fullmatch(r"WP-[A-Za-z0-9._-]+", table_id):
            problems.append(f"{table_id}: invalid table key")
        for key in REQUIRED:
            value = entry.get(key)
            if not isinstance(value, str) or not value.strip():
                problems.append(f"{table_id}: missing or empty {key}")
        identifier = str(entry.get("id", ""))
        if identifier != table_id:
            problems.append(f"{table_id}: id {identifier!r} does not match table key")
        if identifier in seen:
            problems.append(f"{table_id}: duplicate id")
        seen.add(identifier)
        commit = str(entry.get("commit", ""))
        # #2453: validate the stamp *before* using it. A malformed value must
        # fail the gate instead of silently skipping `git merge-base`.
        if commit and not HEX.fullmatch(commit):
            problems.append(
                f"{table_id}: invalid commit {commit!r}: expected 7-40 lowercase hex characters"
            )
        elif commit and ancestor_check is not None:
            if not ancestor_check(commit):
                problems.append(f"{table_id}: commit {commit} is not an ancestor of HEAD")
        if queued_ids is not None and table_id in queued_ids:
            problems.append(
                f"{table_id}: closed but also queued; the artifact regressed and the "
                f"WP must be reopened (drop this closed.toml entry)"
            )
    return problems


def validate_state(state: dict, closed_ids: set[str], queued_ids: set[str]) -> list[str]:
    """Keep state.json, closed.toml and the queue describing the same packages."""
    problems: list[str] = []
    done = {str(item) for item in state.get("done", [])}
    active = {str(item) for item in state.get("in_progress", [])}
    active |= {str(item) for item in state.get("review", [])}
    for wid in sorted(done - closed_ids):
        problems.append(f"state.json: done WP {wid} has no closed.toml entry")
    for wid in sorted(closed_ids - done):
        problems.append(f"closed.toml: {wid} is not in state.json done")
    for wid in sorted(active - queued_ids):
        problems.append(f"state.json: {wid} is in_progress/review but not in the queue")
    for wid in sorted(active & done):
        problems.append(f"state.json: {wid} is both active and done")
    return problems


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    args = parser.parse_args(argv)
    root = args.root.resolve()
    path = root / CLOSED
    if not path.is_file():
        print(f"CLOSED WP: missing {CLOSED}", file=sys.stderr)
        return 1
    with path.open("rb") as handle:
        data = tomllib.load(handle)

    def is_ancestor(commit: str) -> bool:
        result = subprocess.run(
            ["git", "-C", str(root), "merge-base", "--is-ancestor", commit, "HEAD"],
            capture_output=True,
        )
        return result.returncode == 0

    queue = root / "docs/work-packages/queue"
    queued = {path.stem for path in queue.glob("*.toml")} if queue.is_dir() else set()
    problems = validate(data, is_ancestor, queued)
    state_path = root / "docs/work-packages/state.json"
    if state_path.is_file():
        try:
            state = json.loads(state_path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as error:
            problems.append(f"state.json: cannot read ({error})")
        else:
            problems.extend(validate_state(state, set(data), queued))
    for problem in problems:
        print(f"CLOSED WP: {problem}", file=sys.stderr)
    if problems:
        return 1
    print(f"closed work packages OK ({len(data)} entries)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
