#!/usr/bin/env bash
# Builds a release archive and its checksum: ./scripts/package.sh <target> -> dist/
set -euo pipefail

cd "$(dirname "$0")/.."
target="$1"

rustup toolchain install stable --profile minimal
rustup default stable
rustup target add "$target"
case "$target" in
    *-linux-musl)
        # ring compiles C
        command -v musl-gcc >/dev/null || { sudo apt-get update -q && sudo apt-get install -yq musl-tools; }
        ;;
    *-windows-msvc)
        # Not every Windows has the Visual C++ runtime
        export RUSTFLAGS="-C target-feature=+crt-static"
        ;;
esac
cargo build --release --locked --target "$target"

out="target/$target/release"
binary="modlist"
[[ "$target" == *-windows-* ]] && binary="modlist.exe"
# An Intel build cannot run on an Arm runner without Rosetta
if [[ "$target" == "$(rustc -vV | sed -n 's/^host: //p' | cut -d- -f1)"-* ]]; then
    "$out/$binary" --version
fi

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
cp "$out/$binary" README.md LICENSE.md "$stage/"
mkdir -p dist
if [[ "$target" == *-windows-* ]]; then
    archive="modlist-$target.zip"
    (cd "$stage" && 7z a -bso0 archive.zip modlist.exe README.md LICENSE.md)
    mv "$stage/archive.zip" "dist/$archive"
else
    archive="modlist-$target.tar.gz"
    tar -czf "dist/$archive" -C "$stage" modlist README.md LICENSE.md
fi
cd dist
if command -v sha256sum >/dev/null; then
    sha256sum "$archive" > "$archive.sha256"
else
    shasum -a 256 "$archive" > "$archive.sha256"
fi
# Git Bash marks binary mode with an asterisk
sed -i.bak 's/ \*/  /' "$archive.sha256" && rm "$archive.sha256.bak"
