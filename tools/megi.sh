#!/usr/bin/env bash
# Launch the Rune shell (default Megi UI).
# For headless screenshots/PDF/WebDriver, use the `megi-native` CLI instead.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

# Forward every argument to the Rune shell. MEGI_RELEASE=1 builds/uses the
# release profile (slower first build, faster frames afterwards).
if [[ "${MEGI_RELEASE:-0}" == "1" ]]; then
    exec cargo run --locked --release -q -p megi-rune -- "$@"
else
    exec cargo run --locked -q -p megi-rune -- "$@"
fi
