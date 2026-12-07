#!/usr/bin/env python3
"""Pin or verify the vendored Test262 tree in tests/test262/MANIFEST.json.

The digest is SHA-256 over the sorted lines `relative/path\\0sha256(file)\\n` for
every file below `tests/test262/tree`, so editing, adding or deleting a fixture
changes the epoch and requires an explicit `--write`.

Usage:
    python3 tools/test262_pin.py --check
    python3 tools/test262_pin.py --write [--revision <commit>]
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

SCHEMA = "megi-test262-manifest/2"
MANIFEST = Path("tests/test262/MANIFEST.json")
TREE = Path("tests/test262/tree")
DEFAULT_REVISION = "b0f0d0972a66d8d35665c16edba725889faef15b"
DEFAULT_PATHS = [
    "language/expressions/addition",
    "language/expressions/array",
    "language/expressions/conditional",
    "language/expressions/logical-and",
    "language/expressions/optional-chaining",
    "language/expressions/strict-equals",
    "language/expressions/typeof",
]
SCOPE = (
    "upstream tc39/test262 at the pinned revision; the default run is a bounded "
    "subset, --test262-full runs the whole checkout"
)
REPOSITORY = "https://github.com/tc39/test262"


def tree_digest(root: Path) -> tuple[str, int]:
    """Return (digest, file count) for every file below `root`."""
    lines: list[str] = []
    for path in sorted(p for p in root.rglob("*") if p.is_file()):
        relative = path.relative_to(root).as_posix()
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        lines.append(f"{relative}\0{digest}\n")
    combined = hashlib.sha256("".join(lines).encode("utf-8")).hexdigest()
    return combined, len(lines)


def check(manifest_path: Path, tree: Path) -> dict:
    """Validate the manifest against the tree; raise ValueError on any drift."""
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise ValueError(f"cannot read {manifest_path}: {error}") from error
    if not isinstance(manifest, dict) or manifest.get("schema") != SCHEMA:
        raise ValueError(f"{manifest_path}: unsupported Test262 manifest schema")
    digest, files = tree_digest(tree)
    if manifest.get("tree_sha256") != digest:
        raise ValueError(
            f"{manifest_path}: tree_sha256 mismatch (manifest "
            f"{manifest.get('tree_sha256')}, tree {digest}); run --write after reviewing"
        )
    if manifest.get("files") != files:
        raise ValueError(
            f"{manifest_path}: files mismatch (manifest {manifest.get('files')}, tree {files})"
        )
    return manifest


def write(manifest_path: Path, tree: Path, revision: str | None) -> dict:
    """Refresh the digest fields, keeping the declared revision and paths."""
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        manifest = {}
    if not isinstance(manifest, dict) or manifest.get("schema") != SCHEMA:
        manifest = {
            "schema": SCHEMA,
            "repository": REPOSITORY,
            "revision": DEFAULT_REVISION,
            "scope": SCOPE,
            "default_paths": DEFAULT_PATHS,
        }
    if revision:
        manifest["revision"] = revision
    digest, files = tree_digest(tree)
    manifest["tree_sha256"] = digest
    manifest["files"] = files
    manifest_path.parent.mkdir(parents=True, exist_ok=True)
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    return manifest


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--check", action="store_true", help="verify the pinned digest")
    group.add_argument("--write", action="store_true", help="refresh the pinned digest")
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--revision", default=None, help="upstream commit for --write")
    args = parser.parse_args(argv)
    root = args.root.resolve()
    manifest_path, tree = root / MANIFEST, root / TREE
    try:
        if args.write:
            manifest = write(manifest_path, tree, args.revision)
            print(f"test262_pin: wrote {manifest['files']} files at {manifest['tree_sha256'][:12]}")
        else:
            manifest = check(manifest_path, tree)
            print(f"test262_pin: ok {manifest['files']} files at {manifest['tree_sha256'][:12]}")
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
