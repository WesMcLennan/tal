#!/bin/bash
# Downloads and builds the tools Tal's matches need, if they are missing:
#
#   * fastchess  - the referee program that makes two engines play each other
#   * 8moves_v3  - a public set of balanced chess openings (TEST USE ONLY)
#
# Stockfish and Rust are installed separately with Homebrew:
#   brew install stockfish rustup && rustup default stable
#
# Nothing here needs a password. Everything lands inside this project folder
# (tools/ and openings/), which git ignores.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

mkdir -p tools openings

if [ ! -x "$FASTCHESS" ]; then
    echo "Fetching fastchess $FASTCHESS_TAG ..."
    git clone --quiet --depth 1 --branch "$FASTCHESS_TAG" \
        https://github.com/Disservin/fastchess tools/fastchess-src
    make -C tools/fastchess-src -j4 >/dev/null
fi
echo "fastchess: $("$FASTCHESS" --version | head -1)"

if [ ! -f openings/8moves_v3.pgn ]; then
    echo "Fetching the 8moves_v3 opening set ..."
    curl -sL -o openings/8moves_v3.pgn.zip "$BOOK_URL"
    unzip -o -q openings/8moves_v3.pgn.zip -d openings
    rm openings/8moves_v3.pgn.zip
fi
echo "openings: $(grep -c '^\[Event ' openings/8moves_v3.pgn) positions, sha256 $(shasum -a 256 openings/8moves_v3.pgn | cut -d' ' -f1)"

if command -v stockfish >/dev/null 2>&1; then
    echo "stockfish: $(printf 'uci\nquit\n' | stockfish | grep '^id name')"
else
    echo "stockfish: NOT FOUND. Install it with: brew install stockfish"
fi
