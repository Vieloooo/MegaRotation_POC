#!/usr/bin/env bash
# A fresh Anvil per independent arm, serial behind the host's single heavy lock.
set -euo pipefail
[[ $# == 1 ]] || { printf 'usage: %s NEW_OUTPUT_DIR\n' "$0" >&2; exit 2; }
repo=$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)
mkdir -- "$1"
out=$(realpath "$1")
rs03_rust=${RS03_RUST_DIR:-/mnt/reth/jy/regional_BFT_sim/.tooling/rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin}
rs03_foundry=${RS03_FOUNDRY_DIR:-/mnt/reth/jy/megaroation_poc/.build/tools/foundry-1.0.0}
rs03_cache=${RS03_CACHE_DIR:-/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs03}
export PATH="$rs03_rust:$PATH"
export CARGO_HOME="${CARGO_HOME:-$rs03_cache/cargo}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$rs03_cache/target}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
export M1_CANDIDATE=$(git -C "$repo" rev-parse HEAD)
export RS03_T11_OUT="$out/run"
export RS03_T11_MATERIALS="$repo/poc/scenarios/resume-suite/materials"
export RESUME_SUITE_PYTHON=${RS03_PYTHON:-/home/jy/miniconda3/bin/python3}
export RESUME_SUITE_L1_PORT="$repo/poc/scenarios/resume-suite/l1.py"
export RESUME_SUITE_ANVIL="$rs03_foundry/anvil"
export RESUME_SUITE_AUTHORITY_ARTIFACT="$out/forge-out/CommitteeControlAuthority.sol/CommitteeControlAuthority.json"
printf '%s\n' "$M1_CANDIDATE" > "$out/revision.txt"
git -C "$repo" status --porcelain > "$out/worktree-status.txt"
sha256sum "$RS03_T11_MATERIALS"/{config,registry,genesis,dep,l1}.bin \
  "$RESUME_SUITE_L1_PORT" "$repo/poc/scenarios/resume-suite/ports/governance.py" > "$out/inputs.sha256"
(
  flock 9
  set -x
  "$rs03_foundry/forge" build --root "$repo/poc/contracts" --use "$rs03_foundry/solc" --offline \
    --threads 2 --out "$out/forge-out" --cache-path "$out/forge-cache"
  cargo test --locked --offline --manifest-path "$repo/poc/prototypes/i1b-runtime/Cargo.toml" \
    --lib rs03_t11 -- --ignored --nocapture --test-threads=1 2>&1 | tee "$out/test.log"
  test_bin=$(sed -n 's/.*Running unittests src\/lib.rs (\(.*\))/\1/p' "$out/test.log" | tail -1)
  cp "$test_bin" "$out/test-bin"
  sha256sum "$out/test-bin" > "$out/test-binary.sha256"
) 9>/tmp/megaroation-poc-heavy.lock 2>&1 | tee "$out/run.log"
sha256sum "$RESUME_SUITE_AUTHORITY_ARTIFACT" >> "$out/inputs.sha256"
