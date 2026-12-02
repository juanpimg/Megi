#!/bin/sh
# Capture the Rune shell goldens into target/rune-ui-captures/.
set -eu
out="${1:-target/rune-ui-captures}"
mkdir -p "$out"
capture() {
    scene="$1"
    name="$2"
    cargo run -q -p megi-rune -- --scene "$scene" --size 1000x700 --scale 1 \
        --snap "$out/$name.png"
}
capture hacker-news hn
capture rust-lang rust
capture wikipedia wikipedia
