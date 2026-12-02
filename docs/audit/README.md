# Audit ledger

This directory keeps the durable, mechanically checkable audit state. The issue-by-issue
reports and the 140 findings of the 2026-11 audit were closed and removed after M0–M12
closed; git history preserves them. What remains is the evidence the gates consume:

| File | Content |
| --- | --- |
| `coverage.tsv` | One row per tracked text file: path, line count, category, phase, auditor, date, status, findings and notes. |
| `negative-matrix.toml` | Per-OS sandbox negative-test evidence (`linux`, `macos`, `windows`). |
| `external/report.md` | Reproducible external-audit dossier used by the M9 production bar. |

`coverage.tsv` columns: `path`, `lines`, `category`, `phase`, `auditor`, `date`, `status`,
`findings`, `notes`.

- `category` — `src`, `test`, `fuzz`, `fixture`, `tool`, `ci`, `manifest`, `docs`, `example`,
  `binary`, `vendored`, `generated` or `exempt`.
- `status` — `covered` (read, with `auditor` and `date`) or `pending`.
- Binary, vendored, generated and exempt rows carry a note explaining why they are not read
  line by line, so the inventory still accounts for them.

## Usage

```sh
python3 tools/audit_coverage.py --generate   # add new tracked files as pending
python3 tools/audit_coverage.py --mark --path crates/html/src --auditor me --date 2026-12-02 \
    --findings '#1120-#1125'                 # records a review
python3 tools/audit_coverage.py --report     # coverage summary per category
python3 tools/audit_coverage.py --check      # CI gate
python3 tools/audit_coverage.py --check --strict  # also fails on drift/unknown rows
```

`--check` fails when a `covered` row lacks `auditor`/`date`, a `pending` row carries them, a
binary/vendored/generated/exempt row is left pending, a category or phase drifted, or the
ledger contains duplicate paths. `--strict` additionally fails when a file changed since it
was read or a tracked file has no row.
