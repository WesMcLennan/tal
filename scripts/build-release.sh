#!/bin/bash
# Builds a frozen copy of Tal for matches:  scripts/build-release.sh v0.1.0
#
# The copy goes to builds/tal-<label>, next to a note of exactly which git
# commit it was built from. Matches always use a frozen copy, never the
# working code, so a result can always be traced to the exact source.
#
# Refuses to run if the engine code has uncommitted changes, because then
# the binary would not match any commit.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

LABEL="${1:?usage: scripts/build-release.sh <label, for example v0.1.0>}"

if [ -n "$(git status --porcelain -- crates Cargo.toml Cargo.lock)" ]; then
    echo "The engine code has uncommitted changes. Commit them first."
    exit 1
fi

cargo build --release --quiet
mkdir -p builds
cp target/release/tal "builds/tal-$LABEL"
git rev-parse HEAD > "builds/tal-$LABEL.commit"
echo "built builds/tal-$LABEL"
echo "  from commit $(cat "builds/tal-$LABEL.commit")"
echo "  sha256      $(shasum -a 256 "builds/tal-$LABEL" | cut -d' ' -f1)"
