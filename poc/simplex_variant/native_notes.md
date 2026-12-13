# Native Simplex cross-check

The [runner](src/bin/native.rs) calls the unchanged [Regional BFT adapters](../../regional_BFT_sim/src/backends/simplex.rs) at `f5eb72437edbec19c5702e3c440b22da58a681d3` with Commonware 2026.10.0. It uses the healthy, saturated AWS benchmark and its rotating leader `view % 15`. The native full-body and 5-of-15 Reed–Solomon adapters keep their own application, storage, relay, repair and certification paths. Compare the matched controls separately to isolate the effect of changing when the next proposal may start.

From `poc/simplex_variant/` run, for example,

```sh
cargo run --locked --release --bin native -- full r1 1024 10 42
cargo run --locked --release --bin native -- coded r2 1000000 10 42
```

The positional arguments are delivery mode, layout, payload bytes, heights and seed. The native benchmark accepts 1,024, 1,000,000, 5,000,000 or 10,000,000 bytes and 1–100 heights. Its virtual cutoff is 120 s. Leave `REGIONAL_BFT_AWS_SOFT_WALL_NS` unset for replay. Both [AWS profiles](../../regional_BFT_sim/src/services/aws.rs) use 125,000,000 B/s per node in each direction. R1 places everyone in us-east-1. R2 places even replicas in us-east-1 and odd replicas in us-east-2. With zero jitter the pinned network truncates one-way delays to whole milliseconds, giving 2 ms within each region, 7 ms east-1 to east-2, and 8 ms in reverse.

The runner checks the installed profile and registry, normalizes the trace, and runs the [native checker](../../regional_BFT_sim/src/experiment/simplex.rs) including transport, certificates and local data ancestry. An incomplete common prefix, unresolved decision or failed check exits with an error before printing rows. Retain the exit status and stderr alongside the command for failed runs.

Each JSON line represents a delivered height. Times are **absolute virtual nanoseconds** except `interval_ns`. Observer arrays have indices 0–14.

| Fields | Meaning |
| --- | --- |
| `proposal_ns`, `next_ns`, `interval_ns` | First leader notarize send for this block, next delivered block's send, and their difference. The send must match an attempted frame by sender, time, hash and length. The last row has no next send or interval. This origin measures release, excluding client wait and any earlier build or data work. |
| `nc_ns`, `first_nc_ns`, `all_nc_ns` | First verified notarization at observer 0, earliest across observers, and time all observed it. Absent observations are null. In coded mode a later checked commitment binding can identify an earlier observation without moving its timestamp. |
| `final_ns`, `first_ns`, `all_ns` | Local decision at observer 0, first and last across all 15. Each requires a completed decision for this block or a descendant on the same checked chain, plus local prefix eligibility. |
| `nc_by_observer_ns`, `direct_fc_by_observer_ns` | First verified direct notarization and finalization proofs. A local decision can cover an ancestor without a direct proof for that ancestor. |
| `eligible_by_observer_ns`, `final_by_observer_ns`, `delivered_by_observer_ns` | Local prefix eligibility, completed final decision and application delivery for each observer. |
| `submitted_bytes_total`, `trace_digest` | Run-wide transport bytes across all submitted frames including envelopes, and the normalized trace digest. Both repeat on each row. Count bytes once per run. |

## Fixed-proposer native control

The [wrapper](stable_baseline.sh) extracts the pinned Git archive into `.build/simplex_variant/stable/`, applies a [three-file patch](native_stable.patch) and copies this same runner as `native_stable`. It leaves the submodule untouched. From `poc/simplex_variant/` the following commands prepare and inspect the source, build the binary, and run examples.

```sh
./stable_baseline.sh --prepare
./stable_baseline.sh --build
./stable_baseline.sh full r1 4096 10 42
./stable_baseline.sh coded r2 131072 10 42
```

The wrapper takes the shared heavy-job lock. Its default Cargo target is `.build/simplex_variant/target` for dependency reuse, with a separate `release/native_stable` executable. Set `CARGO_TARGET_DIR` to an absolute path for a separate build. The archive directory depends on the revision, patch, wrapper and runner hashes.

The patched Regional BFT adapter uses Commonware's `Scheduled` mode and `Terms::rotating()` with one view per term. Its elector selects participant 0 every view. The application, leader send tap and checker use that same schedule. The signed context identifies `fixed_zero_per_view`. This control preserves the native timers, voting, certification, network and data paths. It enables 4,096 and 131,072 bytes in the benchmark allowlist in addition to the original sizes.

Keep these rows separate from the unchanged rotating baseline. In the fixed schedule observer 0 is always the proposer, so the other 14 observer timings matter when assessing followers. The run still has saturated inputs. A fixed proposer gives no progress guarantee if that proposer fails.
