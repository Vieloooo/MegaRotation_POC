#!/usr/bin/env bash
# Prepare a new source archive and private executable on every invocation.
set -euo pipefail
out=${1:?usage: build.sh NEW_DIRECTORY}
mkdir -p "$(dirname "$out")"
mkdir "$out"
out=$(cd "$out" && pwd)
cd "$(dirname "$0")"
root=$(cd ../../.. && pwd)
pin=f5eb72437edbec19c5702e3c440b22da58a681d3
tools=${REGIONAL_BFT_TOOLING_DIR:-/mnt/reth/jy/regional_BFT_sim/.tooling}
if [[ -x "$tools/rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin/cargo" ]]; then
  export PATH="$tools/rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin:$PATH"
fi
if [[ -d "$root/.build/cargo/registry" ]]; then
  export CARGO_HOME=${CARGO_HOME_OVERRIDE:-$root/.build/cargo}
fi
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$root/.build/simplex_variant/target}
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}
exec 9>/tmp/megaroation-poc-heavy.lock
flock -w 600 9
mkdir "$out/source"
git -C "$root/regional_BFT_sim" archive "$pin" Cargo.toml Cargo.lock rust-toolchain.toml src fixtures/aws-quick tests verification |
  tar -xf - -C "$out/source"
patch --batch --fuzz=0 -d "$out/source" -p1 < fixed.patch
{
  echo "$pin"
  rustc --version
  cargo --version
  sha256sum fixed.patch build.sh
  (cd "$out/source" && sha256sum Cargo.lock Cargo.toml src/artifact.rs src/experiment.rs)
} | tee "$out/build-info.txt"
cargo build --release --offline --locked --manifest-path "$out/source/Cargo.toml" --bin kudzu-fixed-bench 2>&1 | tee "$out/build.log"
cp "$CARGO_TARGET_DIR/release/kudzu-fixed-bench" "$out/"
(cd "$out" && sha256sum kudzu-fixed-bench) | tee -a "$out/build-info.txt"
