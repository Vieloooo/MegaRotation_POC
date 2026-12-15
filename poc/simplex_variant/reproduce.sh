#!/usr/bin/env bash
# Reproduce into a fresh destination so previous observations remain intact.
set -euo pipefail
cd "$(dirname "$0")"
out=${1:?usage: ./reproduce.sh NEW_OUTPUT_DIRECTORY}
jobs=${JOBS:-1}
test ! -e "$out" || { echo "Output exists: $out" >&2; exit 2; }
mkdir -p "$out"/{native,stable}
out=$(cd "$out" && pwd)
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$(cd ../.. && pwd)/.build/simplex_variant/target"}
unset REGIONAL_BFT_AWS_SOFT_WALL_NS
./run.sh test --release --locked --offline
./run.sh build --release --locked --offline
./stable_baseline.sh --test
./stable_baseline.sh --build
for layout in r1 r2; do
  for mode in full coded; do
    for size in 1024 1000000; do
      flock -w 600 /tmp/megaroation-poc-heavy.lock "$CARGO_TARGET_DIR/release/native" "$mode" "$layout" "$size" 16 42 > "$out/native/$layout-$mode-$size.jsonl"
    done
    for size in 4096 131072 1000000; do
      flock -w 600 /tmp/megaroation-poc-heavy.lock "$CARGO_TARGET_DIR/release/native_stable" "$mode" "$layout" "$size" 16 42 > "$out/stable/$layout-$mode-$size.jsonl"
    done
  done
done
binary="$CARGO_TARGET_DIR/release/simplex-variant"
python3 evaluate.py --binary "$binary" --suite core window sensitivity saturated tune --jobs "$jobs" --output "$out/matched"
for group in native-pair edge robustness lease pacing lease-cross; do
  python3 scenarios.py "$group" --binary "$binary" --jobs "$jobs" --output "$out/$group"
done
python3 report.py --results "$out" --charts --pack
