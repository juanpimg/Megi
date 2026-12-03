# Engine probe (`megi_probe`)

`megi_probe` is a line-oriented, scriptable harness for talking to the real
engine instead of guessing from screenshots. It drives a real `WebView`, prints
the navigation timeline, `RenderStats` (per-phase timings, scripts, console,
warnings, network events), body text, a DOM tree, hit-test regions and PNG
output. Links clicked through it navigate exactly as the shell would.

```bash
cargo build -p megi-webview --features full --bin megi_probe
./target/debug/megi_probe <<'EOF'
viewport https://www.youtube.com/watch?v=dQw4w9WgXcQ
links
hit 400 300
click 400 300
dom 4
eval document.title
full
shot /tmp/page.png
quit
EOF
```

Commands: `load|viewport URL`, `full`, `dump`, `dom [depth]`, `links`,
`hit X Y`, `click X Y`, `type TEXT`, `key KEY`, `wheel DX DY`, `eval EXPR`,
`shot PATH`, `wait SECS`, `help`, `quit`.

`eval` binds a fresh JS realm to the live document: DOM, styles and URLs are
real, but script-local variables from the page are intentionally not retained
(`WebFrame` owns no JS realm). Use `full` to let the whole page run before
inspecting the final DOM.

Every `load`/`full` prints `timeline.*` and `timing.*` in milliseconds. This is
how the 20 s watchdog was localized: `scripting_ms` dominated the total while
`fetch_ms` stayed near 1 s. Set `MEGI_TRACE_SCRIPTS=1` with the `render` binary
for a per-script byte/time breakdown.

## First-paint script budget

`VIEWPORT_MAX_SCRIPT_BYTES` (800,000) caps each script during `load_viewport`.
Oversized scripts are skipped with an explicit `warning=` line and run later in
`render_full_page`, so the first frame reaches the shell before the 20 s
watchdog. `crates/webview/tests/progressive_scripts_tests.rs` locks this in:
with the cap removed, the big bundle pre-empts the first frame and the test
fails.
