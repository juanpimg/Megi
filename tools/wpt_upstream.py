#!/usr/bin/env python3
"""Bridge upstream wptrunner (`wpt run`) and Megi's vendored WPT fixtures.

Megi serves WebDriver BiDi (`GET /status`, WebSocket `/session`) and a classic
W3C WebDriver HTTP subset (session, navigation, execute sync/async, elements,
windows) on the same loopback port (see `crates/browser/src/webdriver.rs`).
wptrunner still needs its Megi product module and a bridge to launch the
engine, so this tool ships the engine-independent half that can be validated
offline:

* `--check` validates a WPT checkout, the `megi` product module, the binary,
  the tests root and any wptreport logs.
* `--dry-run` prints the exact `wpt run` command (and the Megi BiDi command).
* `--report ... --metadata ...` converts `wptreport.json` logs into per-test
  `.ini` expectation metadata; `--update-expectations` merges into existing
  files instead of rewriting them.

Metadata follows the wptrunner format (sections per test URL, subsections per
subtest, `expected:` values with `if <condition>: <STATUS>` lines). Statuses
are the real wptreport statuses; nothing is synthesized.

Once `wpt` is installed:

    git clone https://github.com/web-platform-tests/wpt ~/wpt
    cd ~/wpt && git checkout <tests/wpt/WPT-REVISION.json revision>
    ./wpt make-hosts-file | sudo tee -a /etc/hosts
    cargo build -p megi-browser --features full
    python3 tools/wpt_upstream.py --check --wpt-root ~/wpt \
        --binary target/debug/megi-native
    python3 tools/wpt_upstream.py --dry-run --wpt-root ~/wpt \
        --binary target/debug/megi-native
    # after the run (the dry run prints the full command):
    python3 tools/wpt_upstream.py --update-expectations \
        --report wptreport.json --metadata target/wpt-meta --properties product,os
"""

from __future__ import annotations

import argparse
import json
import os
import shlex
import sys
from collections import Counter
from dataclasses import dataclass, field
from pathlib import Path
from urllib.parse import urlsplit

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_TESTS = REPO_ROOT / "tests/wpt"
DEFAULT_METADATA = REPO_ROOT / "target/wpt-meta"
DEFAULT_REPORT = REPO_ROOT / "target/wptreport.json"
DEFAULT_PRODUCT = "megi"
DEFAULT_TEST_PATH = "css/css-syntax/"
BIDI_PORT = 4444
STATUSES = (
    "OK", "PASS", "FAIL", "ERROR", "TIMEOUT", "CRASH", "NOTRUN", "SKIP",
    "PRECONDITION_FAILED",
)
DEFAULT_EXPECTED = {"test": "OK", "subtest": "PASS"}


@dataclass
class Subtest:
    name: str
    status: str


@dataclass
class TestResult:
    test: str
    status: str
    subtests: list[Subtest] = field(default_factory=list)


@dataclass
class Report:
    run_info: dict
    results: list[TestResult]


@dataclass
class Entry:
    """One `[section]` of a metadata file (test or subtest)."""

    values: dict[str, str] = field(default_factory=dict)
    expected: list[tuple[str | None, tuple[str, ...]]] = field(default_factory=list)
    subtests: dict[str, "Entry"] = field(default_factory=dict)

    def is_empty(self) -> bool:
        return not self.values and not self.expected and not self.subtests


@dataclass
class TestObservation:
    test: dict[str | None, Counter] = field(default_factory=dict)
    subtests: dict[str, dict[str | None, Counter]] = field(default_factory=dict)


def normalize_status(status: object) -> str:
    if not isinstance(status, str) or status.strip().upper() not in STATUSES:
        raise ValueError(f"unknown wptreport status {status!r}")
    return status.strip().upper()


def expectation_status(status: str, kind: str) -> str | None:
    """Expected value for a status, or None when it is the default (PASS/OK)."""
    normalized = normalize_status(status)
    return None if normalized == DEFAULT_EXPECTED[kind] else normalized


def load_report(path: Path) -> Report:
    try:
        payload = json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise ValueError(f"cannot read {path}: {error}") from error
    return parse_report(payload, str(path))


def parse_report(payload: object, source: str = "<report>") -> Report:
    path = source
    if not isinstance(payload, dict):
        raise ValueError(f"{path}: report must be an object")
    results = payload.get("results")
    if not isinstance(results, list):
        raise ValueError(f"{path}: results must be an array")
    if not results:
        raise ValueError(f"{path}: report has no results")
    run_info = payload.get("run_info") or {}
    if not isinstance(run_info, dict):
        raise ValueError(f"{path}: run_info must be an object")
    parsed: list[TestResult] = []
    for index, item in enumerate(results):
        if not isinstance(item, dict):
            raise ValueError(f"{path}: results[{index}] must be an object")
        test = item.get("test")
        if not isinstance(test, str) or not test.startswith("/"):
            raise ValueError(f"{path}: results[{index}].test must be an absolute WPT path")
        raw_subtests = item.get("subtests") or []
        if not isinstance(raw_subtests, list):
            raise ValueError(f"{path}: results[{index}].subtests must be an array")
        subtests: list[Subtest] = []
        for sub_index, subtest in enumerate(raw_subtests):
            if not isinstance(subtest, dict) or not isinstance(subtest.get("name"), str):
                raise ValueError(
                    f"{path}: results[{index}].subtests[{sub_index}] needs a string name")
            subtests.append(Subtest(subtest["name"], normalize_status(subtest.get("status"))))
        parsed.append(TestResult(test, normalize_status(item.get("status")), subtests))
    return Report(run_info, parsed)


def condition_for(run_info: dict, properties: list[str]) -> str | None:
    """Render a wptrunner condition such as `os == "linux" and product == "megi"`."""
    parts = []
    for name in properties:
        if name not in run_info or run_info[name] is None:
            continue
        value = run_info[name]
        if isinstance(value, bool):
            parts.append(name if value else f"not {name}")
        else:
            parts.append(f"{name} == {json.dumps(value)}")
    return " and ".join(parts) if parts else None


def split_test_id(test: str) -> tuple[str, str]:
    """Return (path without leading slash, section name with query/fragment)."""
    parts = urlsplit(test)
    path = parts.path.lstrip("/")
    if not path:
        raise ValueError(f"invalid test id {test!r}")
    name = path.rsplit("/", 1)[-1]
    if parts.query:
        name += f"?{parts.query}"
    if parts.fragment:
        name += f"#{parts.fragment}"
    return path, name


def metadata_path(root: Path, test: str) -> Path:
    path, _ = split_test_id(test)
    return Path(root) / f"{path}.ini"


def observe(reports: list[Report], properties: list[str]) -> dict[str, TestObservation]:
    observations: dict[str, TestObservation] = {}
    for report in reports:
        condition = condition_for(report.run_info, properties)
        for result in report.results:
            observation = observations.setdefault(result.test, TestObservation())
            observation.test.setdefault(condition, Counter())[result.status] += 1
            for subtest in result.subtests:
                per_condition = observation.subtests.setdefault(subtest.name, {})
                per_condition.setdefault(condition, Counter())[subtest.status] += 1
    return observations


def ordered_statuses(counts: Counter) -> tuple[str, ...]:
    return tuple(sorted(counts, key=lambda status: (-counts[status], STATUSES.index(status))))


def order_conditions(items: list[tuple[str | None, tuple[str, ...]]]) -> list[tuple[str | None, tuple[str, ...]]]:
    by_condition: dict[str | None, tuple[str, ...]] = {}
    for condition, statuses in items:
        by_condition[condition] = statuses
    ordered = sorted(condition for condition in by_condition if condition is not None)
    result = [(condition, by_condition[condition]) for condition in ordered]
    if None in by_condition:
        result.append((None, by_condition[None]))
    return result


def merge_expected(
    existing: list[tuple[str | None, tuple[str, ...]]],
    values: dict[str | None, Counter],
    kind: str,
    full: bool,
) -> list[tuple[str | None, tuple[str, ...]]]:
    """Merge one run's observations into an `expected:` list.

    Conditions observed by this run replace the matching existing condition;
    other conditions are kept unless `full` drops them. A value equal to the
    default (PASS for subtests, OK for tests) removes the entry instead of
    writing it, exactly like `wpt update-expectations`.
    """
    default = DEFAULT_EXPECTED[kind]
    rendered = []
    for condition, counts in values.items():
        statuses = ordered_statuses(counts)
        if statuses != (default,):
            rendered.append((condition, statuses))
    conditional = (not full and any(c is not None for c, _ in existing)) or len(values) > 1
    if not conditional:
        return [(None, rendered[0][1])] if rendered else []
    if full:
        merged = rendered
    else:
        matched = set(values)
        merged = [(c, s) for c, s in existing if c not in matched] + rendered
    return order_conditions(merged)


def generate_metadata(reports: list[Report], properties: list[str]) -> dict[str, dict[str, Entry]]:
    files: dict[str, dict[str, Entry]] = {}
    for test, observation in observe(reports, properties).items():
        relative = metadata_path(Path("."), test).as_posix()
        metadata = files.setdefault(relative, {})
        _, section = split_test_id(test)
        entry = metadata.setdefault(section, Entry())
        entry.expected = merge_expected([], observation.test, "test", True)
        for name, values in observation.subtests.items():
            expected = merge_expected([], values, "subtest", True)
            if expected:
                entry.subtests[name] = Entry(expected=expected)
    return files


def parse_value(value: str) -> tuple[str, ...]:
    if value.startswith("[") and value.endswith("]"):
        items = [item.strip() for item in value[1:-1].split(",") if item.strip()]
    else:
        items = [value]
    if not items:
        raise ValueError("expected needs at least one status")
    return tuple(normalize_status(item) for item in items)


def parse_metadata(text: str) -> dict[str, Entry]:
    metadata: dict[str, Entry] = {}
    test: Entry | None = None
    current: Entry | None = None
    pending: tuple[Entry, int] | None = None
    for number, raw in enumerate(text.splitlines(), 1):
        if not raw.strip() or raw.lstrip().startswith("#"):
            continue
        indent = len(raw) - len(raw.lstrip(" "))
        line = raw.strip()
        if pending is not None and indent > pending[1]:
            entry = pending[0]
            if line.startswith("if ") and ":" in line:
                condition, value = line[3:].split(":", 1)
                entry.expected.append((condition.strip(), parse_value(value.strip())))
            else:
                entry.expected.append((None, parse_value(line)))
                pending = None
            continue
        if line.startswith("[") and line.endswith("]"):
            name = line[1:-1]
            if indent == 0:
                test = Entry()
                metadata[name] = test
                current = test
            else:
                if test is None:
                    raise ValueError(f"line {number}: subtest section without a test section")
                current = Entry()
                test.subtests[name] = current
            pending = None
            continue
        if ":" in line:
            key, value = line.split(":", 1)
            key, value = key.strip(), value.strip()
            if current is None:
                raise ValueError(f"line {number}: key outside a section")
            if key == "expected":
                if value:
                    current.expected.append((None, parse_value(value)))
                    pending = None
                else:
                    pending = (current, indent)
            else:
                current.values[key] = value
                pending = None
            continue
        raise ValueError(f"line {number}: continuation without a key")
    return metadata


def format_statuses(statuses: tuple[str, ...]) -> str:
    return statuses[0] if len(statuses) == 1 else f"[{', '.join(statuses)}]"


def _serialize_entry(entry: Entry, indent: str) -> list[str]:
    lines = [f"{indent}{key}: {value}" for key, value in entry.values.items()]
    if entry.expected:
        if len(entry.expected) == 1 and entry.expected[0][0] is None:
            lines.append(f"{indent}expected: {format_statuses(entry.expected[0][1])}")
        else:
            lines.append(f"{indent}expected:")
            for condition, statuses in entry.expected:
                prefix = f"if {condition}: " if condition is not None else ""
                lines.append(f"{indent}  {prefix}{format_statuses(statuses)}")
    for name, subtest in entry.subtests.items():
        lines.append(f"{indent}[{name}]")
        lines.extend(_serialize_entry(subtest, indent + "  "))
    return lines


def serialize_metadata(metadata: dict[str, Entry]) -> str:
    blocks = []
    for name, entry in metadata.items():
        blocks.append("\n".join([f"[{name}]", *_serialize_entry(entry, "  ")]) + "\n")
    return "\n".join(blocks)


def update_metadata(
    metadata: dict[str, Entry], observations: dict[str, TestObservation], full: bool
) -> tuple[int, int]:
    """Update a parsed metadata file in place; return (changed, removed) entries."""
    changed = removed = 0
    for test, observation in observations.items():
        _, section = split_test_id(test)
        entry = metadata.setdefault(section, Entry())
        before = list(entry.expected)
        entry.expected = merge_expected(entry.expected, observation.test, "test", full)
        if entry.expected != before and not entry.is_empty():
            changed += 1
        for name, values in observation.subtests.items():
            subtest = entry.subtests.setdefault(name, Entry())
            before = list(subtest.expected)
            subtest.expected = merge_expected(subtest.expected, values, "subtest", full)
            if subtest.is_empty():
                del entry.subtests[name]
                removed += 1
            elif subtest.expected != before:
                changed += 1
        if entry.is_empty():
            del metadata[section]
            removed += 1
    return changed, removed


def write_metadata(root: Path, files: dict[str, dict[str, Entry]]) -> None:
    root = Path(root)
    for relative, metadata in files.items():
        path = root / relative
        if not metadata:
            if path.exists():
                path.unlink()
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(serialize_metadata(metadata), encoding="utf-8")


def build_server_command(binary: Path | None, port: int = BIDI_PORT) -> list[str]:
    return [str(binary) if binary is not None else "<megi-native>",
            "about:blank", "--webdriver-bidi-port", str(port)]


def build_run_command(
    wpt_root: Path,
    binary: Path | None,
    webdriver_binary: Path | None,
    product: str,
    tests: Path,
    metadata: Path,
    report: Path,
    test_path: str,
) -> list[str]:
    command = [
        str(Path(wpt_root) / "wpt"), "run",
        "--binary", str(binary) if binary is not None else "<megi-native>",
    ]
    if webdriver_binary is not None:
        command += ["--webdriver-binary", str(webdriver_binary)]
    command += [
        "--metadata", str(metadata),
        "--tests", str(tests),
        "--no-manifest-download", "--no-manifest-update",
        "--log-wptreport", str(report),
        "--test-types", "testharness",
        product, test_path,
    ]
    return command


def check_inputs(
    wpt_root: Path,
    binary: Path | None,
    webdriver_binary: Path | None,
    product: str,
    tests: Path,
    metadata: Path,
    report: Path | None,
    test_path: str,
) -> list[str]:
    problems = []
    wpt_root = Path(wpt_root)
    if not (wpt_root / "wpt").is_file():
        problems.append(f"missing wpt executable: {wpt_root / 'wpt'}")
    product_file = wpt_root / "tools/wptrunner/wptrunner/browsers" / f"{product}.py"
    if not product_file.is_file():
        problems.append(
            f"missing wptrunner product module: {product_file} "
            "(Megi is not an upstream wpt product yet)")
    if binary is not None and not Path(binary).is_file():
        problems.append(f"missing browser binary: {binary}")
    if webdriver_binary is not None and not Path(webdriver_binary).is_file():
        problems.append(f"missing webdriver binary: {webdriver_binary}")
    tests = Path(tests)
    if not tests.is_dir():
        problems.append(f"missing tests root: {tests}")
    elif not (tests / test_path).exists():
        problems.append(f"missing test path: {tests / test_path}")
    if report is not None and Path(report).exists():
        try:
            load_report(Path(report))
        except ValueError as error:
            problems.append(str(error))
    return problems


def render_dry_run(args: argparse.Namespace, problems: list[str]) -> str:
    report = args.report[0] if args.report else DEFAULT_REPORT
    lines = [
        "# Megi serves BiDi and a classic WebDriver HTTP subset on one port;",
        "# wptrunner still needs a Megi product module + bridge (not upstream yet).",
        "# 1) Megi WebDriver endpoint:",
        shlex.join(build_server_command(args.binary)),
        "# 2) wptrunner:",
        shlex.join(build_run_command(
            args.wpt_root, args.binary, args.webdriver_binary, args.product,
            args.tests, args.metadata or DEFAULT_METADATA, report, args.test_path)),
    ]
    lines.extend(f"# NOTE: {problem}" for problem in problems)
    return "\n".join(lines)


def _parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--wpt-root", type=Path, default=os.environ.get("WPT_ROOT"))
    parser.add_argument("--binary", type=Path, help="Megi browser binary")
    parser.add_argument("--webdriver-binary", type=Path,
                        help="classic WebDriver server that launches Megi")
    parser.add_argument("--product", default=DEFAULT_PRODUCT)
    parser.add_argument("--tests", type=Path, default=DEFAULT_TESTS)
    parser.add_argument("--metadata", type=Path, default=None)
    parser.add_argument("--report", type=Path, action="append", default=None,
                        help="wptreport.json (repeatable)")
    parser.add_argument("--test-path", default=DEFAULT_TEST_PATH)
    parser.add_argument("--properties", default="",
                        help="comma-separated run_info properties for conditions")
    parser.add_argument("--update-expectations", action="store_true")
    parser.add_argument("--full", action="store_true")
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--dry-run", "--print-command", dest="dry_run", action="store_true")
    parser.add_argument("--quiet", action="store_true")
    args = parser.parse_args(argv)
    if args.report and args.metadata is None:
        parser.error("--metadata is required with --report")
    if args.update_expectations and not args.report:
        parser.error("--update-expectations requires --report")
    if not (args.check or args.dry_run or args.report):
        parser.error("choose --check, --dry-run or --report")
    return args


def main(argv: list[str] | None = None) -> int:
    args = _parse_args(argv)
    properties = [item.strip() for item in args.properties.split(",") if item.strip()]

    if args.check or args.dry_run:
        if args.wpt_root is None:
            print("wpt_upstream: --wpt-root is required (or set WPT_ROOT)", file=sys.stderr)
            return 2
        report = args.report[0] if args.report else None
        problems = check_inputs(
            args.wpt_root, args.binary, args.webdriver_binary, args.product,
            args.tests, args.metadata or DEFAULT_METADATA, report, args.test_path)
        if args.check:
            for problem in problems:
                print(f"wpt_upstream: {problem}", file=sys.stderr)
            if problems:
                return 1
            print("wpt_upstream: inputs OK")
        if args.dry_run:
            print(render_dry_run(args, problems))
            return 0
        if not args.report:
            return 0

    reports = [load_report(path) for path in args.report]
    if args.update_expectations:
        by_file: dict[str, dict[str, TestObservation]] = {}
        for test, observation in observe(reports, properties).items():
            relative = metadata_path(Path("."), test).as_posix()
            by_file.setdefault(relative, {})[test] = observation
        changed = removed = 0
        written: dict[str, dict[str, Entry]] = {}
        for relative, observations in by_file.items():
            path = args.metadata / relative
            metadata = (parse_metadata(path.read_text(encoding="utf-8"))
                        if path.is_file() else {})
            file_changed, file_removed = update_metadata(metadata, observations, args.full)
            changed += file_changed
            removed += file_removed
            written[relative] = metadata
        write_metadata(args.metadata, written)
        if not args.quiet:
            print(f"wpt_upstream: {changed} changed, {removed} removed, "
                  f"{len(written)} file(s) under {args.metadata}")
    else:
        files = generate_metadata(reports, properties)
        write_metadata(args.metadata, files)
        if not args.quiet:
            counts = Counter(status for report in reports
                             for result in report.results
                             for status in [result.status, *(
                                 subtest.status for subtest in result.subtests)])
            summary = ", ".join(f"{status}={counts[status]}" for status in STATUSES
                                if counts[status])
            print(f"wpt_upstream: {len(files)} file(s) under {args.metadata} ({summary})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
