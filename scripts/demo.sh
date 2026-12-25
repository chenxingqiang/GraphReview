#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORKDIR="$(mktemp -d)"
trap 'rm -rf "$WORKDIR"' EXIT

cargo build --manifest-path "$ROOT/Cargo.toml" -q
BIN="$ROOT/target/debug/graphreview"

cp -R "$ROOT/examples/pricing/base/." "$WORKDIR/"
git -C "$WORKDIR" init -b main >/dev/null
git -C "$WORKDIR" add .
git -C "$WORKDIR" -c user.name=GraphReview -c user.email=graphreview@example.com commit -m "base pricing" >/dev/null
git -C "$WORKDIR" checkout -b rounding-change >/dev/null
cp -R "$ROOT/examples/pricing/head/." "$WORKDIR/"
git -C "$WORKDIR" add .
git -C "$WORKDIR" -c user.name=GraphReview -c user.email=graphreview@example.com commit -m "truncate cents" >/dev/null

echo "== diff =="
"$BIN" diff --base main --repo "$WORKDIR" | head -40
echo
echo "== impact tests =="
"$BIN" impact --base main --repo "$WORKDIR" | python3 -c 'import json,sys; data=json.load(sys.stdin); print("related tests:", [t["name"] for t in data["related_tests"]])'
echo
echo "== formal =="
"$BIN" formal --base main --repo "$WORKDIR"
echo
echo "== review =="
"$BIN" review --base main --repo "$WORKDIR"
echo
echo "Report: $WORKDIR/.graphreview/report.md"
cat "$WORKDIR/.graphreview/report.md"
