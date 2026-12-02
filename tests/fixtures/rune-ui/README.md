# Rune UI goldens

Full-window captures of `megi-rune` at 1000×700, scale 1, rendered with the real engine and
network stack. They are the regression baseline for the shell itself; the Chromium references in
`tests/fixtures/chrome/ui/` belong to the retired `megi-browser` chrome and are not comparable.

| Scene | File | md5 |
|---|---|---|
| Hacker News | `hn.png` | `e7b55ffda1650951fed9311eb2bf0534` |
| Rust | `rust.png` | `8c3ccd04b9d575ff775c4db76fbe21af` |
| Wikipedia | `wikipedia.png` | `c0ca3250912c11f6c91ff8dfffd98784` |

Capture and compare:

```sh
tools/capture_rune_ui.sh                 # writes target/rune-ui-captures/
python3 tools/check_rune_ui.py           # MAE must be 0
```

The scenes (`hacker-news`, `rust-lang`, `wikipedia`) live in `crates/megi-rune/src/main.rs`.
When a visual change is intentional, replace the golden, run the checker, and commit the old and
new md5 in the commit message (AGENTS.md §5).
