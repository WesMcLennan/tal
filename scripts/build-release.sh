#!/bin/bash
# Builds a frozen copy of Tal for matches:  scripts/build-release.sh v0.1.0
#
# The copy goes to builds/tal-<label>, next to a note of exactly which git
# commit it was built from. Matches always use a frozen copy, never the
# working code, so a result can always be traced to the exact source.
#
# To freeze another program of this project, name it after the label. This one
# plays like a weakened level of the play page:
#   scripts/build-release.sh level-1 tal-level
#
# Refuses to run if the engine code has uncommitted changes, because then
# the binary would not match any commit.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

LABEL="${1:?usage: scripts/build-release.sh <label, for example v0.1.0> [<program, if not tal>]}"
PROGRAM="${2:-tal}"

if [ -n "$(git status --porcelain -- crates Cargo.toml Cargo.lock)" ]; then
    echo "The engine code has uncommitted changes. Commit them first."
    exit 1
fi

# A label names one exact program for ever. Results refer to it.
if [ -e "builds/tal-$LABEL" ]; then
    echo "builds/tal-$LABEL already exists. Pick a new label; frozen builds are never replaced."
    exit 1
fi

# The folder is named because the variable CARGO_TARGET_DIR could send the new
# program somewhere else. Then the line after this one would freeze an old one.
cargo build --release --quiet --target-dir target
if [ ! -x "target/release/$PROGRAM" ]; then
    echo "This project has no program called $PROGRAM."
    exit 1
fi
mkdir -p builds
cp "target/release/$PROGRAM" "builds/tal-$LABEL"
git rev-parse HEAD > "builds/tal-$LABEL.commit"
echo "built builds/tal-$LABEL"
echo "  from commit $(cat "builds/tal-$LABEL.commit")"
echo "  sha256      $(shasum -a 256 "builds/tal-$LABEL" | cut -d' ' -f1)"
