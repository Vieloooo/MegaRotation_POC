#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
root=$(cd ../.. && pwd)
tools=${REGIONAL_BFT_TOOLING_DIR:-/mnt/reth/jy/regional_BFT_sim/.tooling}
if [[ -x "$tools/rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin/cargo" ]]; then
  export PATH="$tools/rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin:$PATH"
fi
if [[ -d "$root/.build/cargo/registry" ]]; then
  export CARGO_HOME=${CARGO_HOME_OVERRIDE:-$root/.build/cargo}
fi
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$root/.build/simplex_variant/target}
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}
export RUST_TEST_THREADS=1
exec flock -w 600 /tmp/megaroation-poc-heavy.lock cargo "$@"
