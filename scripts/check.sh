#!/bin/bash
# Runs every check that must pass before a change is committed:
#
#   1. all tests (including the perft position counts)
#   2. the engine core contains no file, network, thread or clock code
#   3. the engine core builds for WebAssembly (so it can run in a browser later)
#   4. the release build compiles without warnings

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

echo "== 1. tests"
cargo test --workspace --quiet

echo "== 2. core purity"
if grep -rnE 'std::(fs|net|thread|time|process|env|io)|Instant|SystemTime|unsafe ' crates/tal-core/src; then
    echo "FAIL: tal-core must not use files, network, threads, the clock or unsafe code."
    exit 1
fi
if grep -nE '^\s*[a-zA-Z0-9_-]+\s*=' crates/tal-core/Cargo.toml | grep -vE '^[0-9]+:\s*(name|version|edition|license|description)(\.workspace)?\s*='; then
    echo "FAIL: tal-core must not depend on outside libraries."
    exit 1
fi
echo "ok"

echo "== 3. WebAssembly build of the core"
if rustup target list --installed 2>/dev/null | grep -q wasm32-unknown-unknown; then
    cargo build -p tal-core --target wasm32-unknown-unknown --release --quiet
    echo "ok"
else
    echo "skipped (run: rustup target add wasm32-unknown-unknown)"
fi

echo "== 4. release build"
output="$(cargo build --release 2>&1)"
if echo "$output" | grep -q '^warning'; then
    echo "$output"
    echo "FAIL: the release build has warnings."
    exit 1
fi
echo "ok"

echo "All checks passed."
