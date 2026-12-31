#!/bin/sh
# Publish the Windows build as the version in Cargo.toml. Running copies then offer it.
set -eu
cd "$(dirname "$0")"
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
exe=target/win/x86_64-pc-windows-gnu/release/lowglow.exe
grep -aq "Lowglow $v" "$exe" || { echo "$exe is not version $v: build it first" >&2; exit 1; }
out=dist/v$v
rm -rf "$out"
mkdir -p "$out/zip/licenses"
cp "$exe" "$out/Lowglow.exe"
echo "$v $(sha256sum "$exe" | cut -d' ' -f1) $(stat -c %s "$exe")" > "$out/latest.txt"
cp "$exe" "$out/zip/Lowglow.exe"
cp README.md "$out/zip/"
for f in Inter Lucide Twemoji; do cp "assets/$f-LICENSE.txt" "$out/zip/licenses/$f.txt"; done
(cd "$out/zip" && zip -qr ../Lowglow-windows.zip .)
gh release create "v$v" --repo 2020Suckedalot/lowglow --target main --title "Lowglow $v" --notes "${1:-}" \
    "$out/Lowglow.exe" "$out/Lowglow-windows.zip" "$out/latest.txt"
