#!/bin/bash
# Runs every check that must pass before a change is committed:
#
#   1. all tests (including the perft position counts)
#   2. the engine core contains no file, network, thread or clock code
#   3. the engine core builds for WebAssembly (so it can run in a browser later)
#   4. the release build compiles without warnings, and in it, too, the fast
#      network code gives exactly the scores of the slow and simple one
#   5. without a neural network, Tal still searches exactly as v0.1.0 did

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
# Matches are played with the release build. The tests in step 1 were compiled with
# other settings, so for the code that plays with a network they are run again.
cargo test --release -p tal-core --test net_eval --quiet
echo "ok"

echo "== 5. fingerprint of the search"
# How many positions the search visits in total on the twelve bench positions.
# Any change to how Tal searches or scores changes this number. With no
# network loaded and every switch at its default, it must stay what it was in
# version 0.1.0. If you change the search on purpose, change it here too and say
# so in the commit message.
expected="total 236965677 nodes"
output="$(target/release/tal bench)" || {
    echo "$output"
    echo "FAIL: bench ended with an error."
    exit 1
}
if ! grep -qx "$expected" <<<"$output"; then
    echo "$output"
    echo "FAIL: bench should say '$expected'. The search has changed."
    exit 1
fi
echo "ok"

echo "All checks passed."
