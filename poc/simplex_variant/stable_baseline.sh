#!/usr/bin/env bash
# Build or run the fixed-proposer Simplex control from a pinned source archive.
set -euo pipefail
cd "$(dirname "$0")"
root=$(cd ../.. && pwd)
rev=f5eb72437edbec19c5702e3c440b22da58a681d3
build="$root/.build/simplex_variant"
tools=${REGIONAL_BFT_TOOLING_DIR:-/mnt/reth/jy/regional_BFT_sim/.tooling}
if [[ -x "$tools/rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin/cargo" ]]; then
  export PATH="$tools/rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin:$PATH"
fi
if [[ -d "$root/.build/cargo/registry" ]]; then
  export CARGO_HOME=${CARGO_HOME_OVERRIDE:-$root/.build/cargo}
fi
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$build/target}
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}

exec 9>/tmp/megaroation-poc-heavy.lock
flock -w 600 9
key=$({ echo "$rev"; sha256sum native_stable.patch src/bin/native.rs stable_baseline.sh; } | sha256sum)
overlay="$build/stable/${key%% *}"
if [[ ! -d "$overlay" ]]; then
  mkdir -p "$build/stable"
  stage=$(mktemp -d "$build/stable/.prepare.XXXXXXXX")
  git -C "$root/regional_BFT_sim" archive "$rev" \
    Cargo.toml Cargo.lock rust-toolchain.toml src tests verification fixtures/aws-quick |
    tar -xf - -C "$stage"
  patch --batch --silent --fuzz=0 -d "$stage" -p1 < native_stable.patch
  mkdir -p "$stage/src/bin"
  cp src/bin/native.rs "$stage/src/bin/native_stable.rs"
  mv "$stage" "$overlay"
fi
args=(--locked --release --manifest-path "$overlay/Cargo.toml" --bin native_stable)
case "${1:---build}" in
  --prepare) printf '%s\n' "$overlay" ;;
  --build) exec cargo build "${args[@]}" ;;
  --test) exec cargo test "${args[@]}" ;;
  full|coded) exec cargo run "${args[@]}" -- "$@" ;;
  *) echo 'usage: stable_baseline.sh [--prepare|--build|--test|full|coded r1|r2 bytes blocks seed]' >&2; exit 2 ;;
esac
