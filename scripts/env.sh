# Shared settings for Tal's scripts. Use with:  source scripts/env.sh
#
# Rust is installed through Homebrew's "rustup", which does not put itself on
# the PATH (the list of folders the shell searches for programs). Add it here
# so every script can find `cargo`, Rust's build tool.

if ! command -v cargo >/dev/null 2>&1; then
    for dir in /opt/homebrew/opt/rustup/bin /usr/local/opt/rustup/bin "$HOME/.cargo/bin"; do
        if [ -x "$dir/cargo" ]; then
            PATH="$dir:$PATH"
            break
        fi
    done
    export PATH
fi

# Where the match tools live. Override by setting these before running a script.
TAL_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")/.." && pwd)"
FASTCHESS="${FASTCHESS:-$TAL_ROOT/tools/fastchess-src/fastchess}"
FASTCHESS_TAG="v1.8.3-alpha"
BOOK_URL="https://github.com/official-stockfish/books/raw/master/8moves_v3.pgn.zip"
