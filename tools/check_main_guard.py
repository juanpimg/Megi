#!/usr/bin/env python3
"""Check that no tools script defines code after its ``__main__`` guard.

A module that ends with::

    if __name__ == "__main__":
        unittest.main()

    class StillNeeded(unittest.TestCase):
        ...

runs every test when imported with ``python3 -m unittest`` but silently
skips ``StillNeeded`` when executed directly: ``unittest.main()`` starts
before the class exists. The same defect hides ``main()`` helpers and
constants appended after a ``sys.exit(main(...))`` guard.

Python only. No bytecode, no cargo, no Rust build.

Usage:
    python3 tools/check_main_guard.py [--root /path/to/repo]
"""
from __future__ import annotations

import argparse
import ast
import sys
from pathlib import Path


def _is_name(node: ast.AST, value: str) -> bool:
    return isinstance(node, ast.Name) and node.id == value


def _is_main_string(node: ast.AST) -> bool:
    return isinstance(node, ast.Constant) and node.value == "__main__"


def is_main_guard(node: ast.stmt) -> bool:
    """Return True for ``if __name__ == "__main__":`` in either operand order."""
    if not isinstance(node, ast.If):
        return False
    test = node.test
    if not isinstance(test, ast.Compare) or len(test.ops) != 1:
        return False
    if not isinstance(test.ops[0], ast.Eq):
        return False
    left, right = test.left, test.comparators[0]
    return (_is_name(left, "__name__") and _is_main_string(right)) or (
        _is_main_string(left) and _is_name(right, "__name__")
    )


def validate(root: Path) -> list[str]:
    """Return one message per statement that follows a ``__main__`` guard."""
    tools = root / "tools"
    if not tools.is_dir():
        return [f"missing directory {tools}"]
    problems: list[str] = []
    for path in sorted(tools.glob("*.py")):
        try:
            tree = ast.parse(path.read_text(encoding="utf-8"), filename=path.name)
        except (OSError, SyntaxError, ValueError) as error:
            # Syntax errors belong to check_python_syntax.py; do not report
            # the same defect twice from this gate.
            if isinstance(error, SyntaxError):
                continue
            problems.append(f"{path.name}: {error}")
            continue
        for index, node in enumerate(tree.body):
            if not is_main_guard(node):
                continue
            for trailing in tree.body[index + 1 :]:
                label = type(trailing).__name__
                name = getattr(trailing, "name", None)
                if name is None:
                    targets = getattr(trailing, "targets", ())
                    if len(targets) == 1 and isinstance(targets[0], ast.Name):
                        name = targets[0].id
                    else:
                        target = getattr(trailing, "target", None)
                        if isinstance(target, ast.Name):
                            name = target.id
                if name:
                    label = f"{label} {name!r}"
                problems.append(
                    f"{path.name}:{trailing.lineno}: {label} follows the __main__ "
                    f"guard at line {node.lineno}; direct invocation never reaches it"
                )
            break
    return problems


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    args = parser.parse_args(argv)
    root = args.root.resolve()
    problems = validate(root)
    for problem in problems:
        print(f"MAIN GUARD: {problem}", file=sys.stderr)
    if problems:
        return 1
    count = len(list((root / "tools").glob("*.py")))
    print(f"main guards OK ({count} tools)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
