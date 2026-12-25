#!/bin/bash
# Builds the page for playing against Tal in a web browser:
#
#   scripts/build-web.sh
#
# The result is one file, web/dist/tal-play.html, with everything inside: the
# page (web/play.html), the engine (crates/tal-web, compiled to WebAssembly) and
# the neural network. It works straight from the disk or from any web server,
# and never asks the internet for anything.
#
# To use another network:  scripts/build-web.sh nets/<name>.talnet

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

NETWORK="${1:-nets/tal-r1-a1.talnet}"
TARGET=wasm32-unknown-unknown

if [ ! -f "$NETWORK" ]; then
    echo "There is no network file $NETWORK."
    exit 1
fi
if ! rustup target list --installed 2>/dev/null | grep -qx "$TARGET"; then
    echo "Rust cannot build for web browsers yet. Run once: rustup target add $TARGET"
    exit 1
fi

# simd128: lets the compiler use instructions that treat many numbers at once.
#   The network is mostly long rows of numbers, so this makes Tal about 3 times
#   as fast (measured on 24 December 2026). Browsers know them since 2023.
#
# --target-dir: the variable CARGO_TARGET_DIR could send the new file somewhere
#   else. Then the page would be made with an old one.
# --offline: Tal needs nothing from the internet, so cargo must not ask for it.
# --lib: only the functions that the page calls. The same crate has a program for test
#   matches too (tal-level), which is of no use in a browser.
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C target-feature=+simd128" \
    cargo build -p tal-web --lib --release --target "$TARGET" --target-dir target --offline --quiet

# The page gets the small form of the network file: the same network, so the same
# moves, in about half the bytes (docs/phase2-design.md, 3.5). tal-train makes it. It
# compares the two files number by number and stops everything here with an error if
# they do not hold the same network. The new file goes into a folder of its own, which
# is deleted at the end. It keeps the old name, because the page shows it.
WORK="$(mktemp -d target/build-web.XXXXXX)"
trap 'rm -r "$WORK"' EXIT
SMALL_NETWORK="$WORK/$(basename "$NETWORK")"
cargo run -p tal-train --release --target-dir target --offline --quiet -- \
    shrink --net "$NETWORK" --out "$SMALL_NETWORK" > /dev/null

mkdir -p web/dist
python3 -I - "target/$TARGET/release/tal_web.wasm" "$SMALL_NETWORK" web/play.html web/dist/tal-play.html <<'PYTHON'
import base64, os, re, sys

engine_path, network_path, template_path, page_path = sys.argv[1:]
engine = open(engine_path, "rb").read()
network = open(network_path, "rb").read()
page = open(template_path, encoding="utf-8").read()

# The page must not ask the internet for anything. Look before the two files go in.
# A link that the reader may press (<a href=...>) fetches nothing by itself. So the
# address of such a link is taken out before looking, and nothing else: whatever
# else is written in the tag of a link is looked at like the rest of the page.
without_links = re.sub(r"""(<a\s(?:[^>"']|"[^"]*"|'[^']*')*?)\bhref\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)""", r"\1", page)
for found in re.findall(r"""(?:src|href|action|poster)\s*=\s*["']?(?:https?:)?//[^"'\s>]*|url\(\s*["']?(?:https?:)?//[^)]*|@import""", without_links):
    sys.exit(f"{template_path} loads something from the internet: {found}")

name = os.path.basename(network_path).removesuffix(".talnet")
if not re.fullmatch(r"[A-Za-z0-9._-]+", name):
    sys.exit(f"Please use only plain letters, digits, dots and dashes in the name of the network: {name}")
for place, contents in [
    ("{{NETWORK_NAME}}", name),
    ("{{ENGINE_BASE64}}", base64.b64encode(engine).decode("ascii")),
    ("{{NETWORK_BASE64}}", base64.b64encode(network).decode("ascii")),
]:
    if page.count(place) != 1:
        sys.exit(f"{template_path} must contain {place} exactly once")
    page = page.replace(place, contents)

# Write a new file and put it in place in one step, so that a page that is being
# served right now is never seen half finished.
with open(page_path + ".new", "w", encoding="utf-8") as out:
    out.write(page)
os.replace(page_path + ".new", page_path)

print(f"built {page_path}")
print(f"  program (WebAssembly)  {len(engine):>9,} bytes")
print(f"  network                {len(network):>9,} bytes  {name}, small form")
print(f"  the whole page         {os.path.getsize(page_path):>9,} bytes")
PYTHON
