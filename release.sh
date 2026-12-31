#!/bin/sh
# Put the Windows build in download/ as the version in Cargo.toml. Once pushed, running copies offer it.
set -eu
cd "$(dirname "$0")"
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
exe=target/win/x86_64-pc-windows-gnu/release/lowglow.exe
grep -aq "Lowglow $v" "$exe" || { echo "$exe is not version $v: build it first" >&2; exit 1; }
mkdir -p download
# The previous version stays for copies that still see the old latest.txt, which GitHub caches briefly.
old=$(cut -d' ' -f1 download/latest.txt 2>/dev/null || true)
for f in download/Lowglow-*.exe; do
    case $f in "download/Lowglow-$old.exe" | "download/Lowglow-$v.exe") ;; *) rm -f "$f" ;; esac
done
cp "$exe" "download/Lowglow-$v.exe"
echo "$v $(sha256sum "$exe" | cut -d' ' -f1) $(stat -c %s "$exe")" > download/latest.txt
sed -i "s/Lowglow-[0-9.]*\.exe/Lowglow-$v.exe/g" README.md
