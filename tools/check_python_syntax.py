#!/usr/bin/env python3
"""Parse every tools/*.py with ast (no bytecode, no cargo, no Rust build).

Two checks, because the CI runs the *oldest* interpreter (3.11) while the
developer runs the newest: `ast.parse` proves the file parses, and
`fstring_escape_problems` rejects the PEP 701 constructs that 3.11 refuses even
though a 3.12+ parser accepts them — a backslash inside an f-string expression
part is the case that slipped through and turned the docs job red (#2455).
`feature_version` cannot cover it: CPython keeps accepting those files there.

Usage:
    python3 tools/check_python_syntax.py [--root /path/to/repo]
"""
from __future__ import annotations

import argparse
import ast
import io
import sys
import tokenize
from pathlib import Path

# Oldest interpreter the CI docs job runs (`.github/workflows/ci.yml`).
CI_PYTHON = (3, 11)


# PEP 701 split f-strings into ``FSTRING_START``/``FSTRING_MIDDLE``/``FSTRING_END``
# tokens in 3.12; 3.11 has none of them and hands over the whole literal as one
# ``STRING`` token. Both layouts are handled below so the gate runs on either
# interpreter — `tokenize.FSTRING_START` must be reached through `getattr`, because
# reading the attribute on 3.11 raises and turns the docs job red.
_FSTRING_START = getattr(tokenize, "FSTRING_START", None)
_FSTRING_END = getattr(tokenize, "FSTRING_END", None)
_FSTRING_MIDDLE = getattr(tokenize, "FSTRING_MIDDLE", None)


def is_fstring_literal(token: tokenize.TokenInfo) -> bool:
    """True for a ``STRING`` token that carries an f-string prefix (pre-3.12 layout)."""
    if token.type != tokenize.STRING:
        return False
    stripped = token.string.lstrip("fFrRbBuU")
    return "f" in token.string[: len(token.string) - len(stripped)].lower()


def backslash_in_replacement_field(literal: str) -> bool:
    """True when a quoted f-string literal has a backslash inside a replacement field.

    ``{{`` and ``}}`` are escaped braces and stay literal text (Python reference,
    "Formatted string literals"), so only a single brace opens an expression part.
    """
    depth = 0
    index = 0
    while index < len(literal):
        char = literal[index]
        if char == "{" or char == "}":
            if index + 1 < len(literal) and literal[index + 1] == char:
                index += 2
                continue
            depth = max(0, depth + (1 if char == "{" else -1))
        elif char == "\\" and depth:
            return True
        index += 1
    return False


def fstring_escape_problems(source: str, name: str) -> list[str]:
    """Reject f-strings that use a backslash inside an expression part (pre-PEP 701).

    Python 3.12 lifted the restriction; 3.11 raises ``SyntaxError: f-string
    expression part cannot include a backslash``. On 3.12+ the replacement fields are
    ordinary tokens between ``FSTRING_START`` and ``FSTRING_END``, so anything with a
    backslash in that window — and not part of the literal text (``FSTRING_MIDDLE``) —
    is a 3.11 syntax error. On 3.11 the literal arrives as one ``STRING`` token, so its
    replacement fields are scanned textually instead.
    """
    if "f" not in source and "F" not in source:
        return []
    problems: list[str] = []
    depth = 0
    line = 0
    found = False
    try:
        for token in tokenize.generate_tokens(io.StringIO(source).readline):
            if _FSTRING_START is not None:
                if token.type == _FSTRING_START:
                    depth += 1
                    line = token.start[0]
                    continue
                if token.type == _FSTRING_END:
                    depth = max(0, depth - 1)
                    continue
                if depth and token.type != _FSTRING_MIDDLE and "\\" in token.string:
                    found = True
                    break
                continue
            if is_fstring_literal(token) and backslash_in_replacement_field(token.string):
                line = token.start[0]
                found = True
                break
    except (tokenize.TokenError, SyntaxError):
        # A file that does not tokenise is already reported by `ast.parse`.
        return problems
    if found:
        problems.append(
            f"{name}:{line}: f-string expression part cannot include a backslash (Python 3.11)"
        )
    return problems


def validate(root: Path) -> list[str]:
    """Return syntax problems found in the Python tools."""
    tools = root / "tools"
    if not tools.is_dir():
        return [f"missing directory {tools}"]
    files = sorted(tools.glob("*.py"))
    if not files:
        return ["no tools/*.py files found"]
    problems: list[str] = []
    for path in files:
        try:
            source = path.read_text(encoding="utf-8")
            ast.parse(source, filename=path.name, feature_version=CI_PYTHON)
            problems.extend(fstring_escape_problems(source, path.name))
        except (OSError, SyntaxError, ValueError) as error:
            problems.append(f"{path.name}: {error}")
    return problems


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    args = parser.parse_args(argv)
    root = args.root.resolve()
    problems = validate(root)
    for problem in problems:
        print(f"SYNTAX: {problem}", file=sys.stderr)
    if problems:
        return 1
    print(f"python syntax OK ({len(list((root / 'tools').glob('*.py')))} files)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
