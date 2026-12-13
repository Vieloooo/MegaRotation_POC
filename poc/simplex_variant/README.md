# OS-1 consensus PoC on Commonware

[Measured results](REPORT.md) · [中文实验报告](REPORT_zh.md) · [Protocol](../../formalization_v11/confirmation/06_optimized_simplex_en.md) · [Frozen experiment scope](CONTRACT.md)

[K=2 measurements](LOOKAHEAD_RESULTS.md) · [K=2 中文实验结果](LOOKAHEAD_RESULTS_zh.md) · [RTT analysis](../../formalization_v11/confirmation/07_rtt_en.md) · [中文分析](../../formalization_v11/confirmation/07_rtt_zh.md). The original report and archived suites use K=1. This checkout adds opt-in K=2 to the OS-1 adapter. Smaller client receipts remain theoretical.

This folder is a standalone Rust 1.95.0 crate. It runs a single lease of the proposed header-first protocol and matched full and coded controls. It also runs the released Commonware Simplex engine through the existing Regional BFT benchmark. OS-1 changes the view transition and therefore has its own voter state machine. The pinned submodule is a read-only dependency.

## Run one case

Start in `poc/simplex_variant/` with the pinned `regional_BFT_sim` submodule present. The wrapper detects the local 1.95.0 toolchain and dependency cache, uses an isolated target directory and takes the project's heavy-job lock. On other hosts use the pinned Rust toolchain and a populated Cargo cache. If dependencies need downloading, omit `--offline` for an initial locked build. No other service, EVM client or key material is required.

```bash
./run.sh test --locked --release --offline
./run.sh build --locked --release --offline
./run.sh run --locked --release --offline -- \
  --mode os-coded --topology r2 --bytes 131072 --blocks 16 \
  --lookahead 2 --window 2 --pace-us 10000 --exec-us 250 |
  python3 check_results.py -
```

Commands for a withheld body and a size burst follow. Standard output is one JSON object, so redirect it to retain the full trace. The runner reports a virtual cutoff with `complete=false`. Use the checker as the exit-status gate.

```bash
./run.sh run --locked --release --offline -- \
  --mode os-full --blocks 6 --window 2 --withhold-view 1 --timeout-us 60000
./run.sh run --locked --release --offline -- \
  --mode auto --adaptive --topology r1 --window 4 \
  --bytes 4096 --burst-bytes 131072 --blocks 30
```

## What runs

- [network.rs](src/network.rs) installs verified AWS-QUICK profiles and shared per-node NIC limits on Commonware's simulated P2P network and deterministic virtual clock. All transfers between voters use actual serialized frames. A peer handles its own events locally. The observer gathers measurements and stops after every active node has decided the target. It does not supply votes, bytes, or state to a peer.
- [crypto.rs](src/crypto.rs) uses the Regional BFT test registry, checks PoPs and verifies native Commonware Simplex Notarize, Nullify and Finalize BLS12-381 MinSig votes. Proposal, STORE and LINK signatures have separate domains. The single-lease run digest binds the configuration. STORE and LINK bind the custodian and data statement independently of the attempt's view and slot. A per-run cache shares only successful verification of identical signed bytes and subjects. Each node counts its own set of distinct verified votes. The variant uses vectors of signatures rather than an aggregate on the wire.
- [protocol.rs](src/protocol.rs) handles speculative voting, availability, serial parent execution, cursor timers, direct and indirect finality, one DC per gap, and retry. Each replica has its own histories, state and vote locks. Each real block appends one opaque, bounded byte-string occurrence. The leader generates reproducible bytes by seed and logical index. No follower regenerates the fixture to satisfy a data check. The per-index deterministic bytes reproduce the original sequence after rollback.
- [payload.rs](src/payload.rs) implements the Merkle append and inclusion proofs and uses Commonware Reed–Solomon. [wire.rs](src/wire.rs) binds the root, item, data, parent, time and profile. In a single lease the real parent and view interval determine the dummy gaps. Every peer can reconstruct prefix comparisons from cached authenticated leaf hashes, including the longest private prefix after a shorter retry. This costs linear local history. A general multi-item retry that moves batch cuts and the exchange of tailored consistency proofs are outside the one-item fixture.
- [native.rs](src/bin/native.rs) calls the existing native adapters and checker. [Native measurement notes](native_notes.md) describe the stock rotating leader and the fixed proposer control. The fixed control is produced by a patch applied only to a separate Git archive under `.build`. It does not implement an OS-1 lease in the upstream voter.

| Mode | Notarization | Data prerequisite to advance and finalize |
|---|---|---|
| `full` | All peers receive full copies, voter checks and executes locally | Full local verified prefix |
| `coded` | Assigned verified shard and qualified parent, with all-to-all echo | Locally reconstructed, re-encoded and executed prefix |
| `os-full` | Header, history, order, timing, retry and window guards | 5 full STORE signatures from 9 designated holders including A |
| `os-coded` | Same header guards | 9 distinct STORE signatures on checked assignments and 5 LINK signatures from complete-data witnesses |
| `auto` | Same header guards, profile selected before signing | Corresponding full or coded evidence |

In coded OS-1, A disperses a 5-of-15 codeword. Followers echo their own shard to the designated witness group. LINK signers reconstruct five distinct checked shards, re-encode and check the stream binding. A performs that check on its generated data too. Nine nearby witnesses permit four silent identities. The extra link quorum is a concrete, more bandwidth-intensive way of implementing the structural evidence requirement without a new polynomial proof system. This cost is included. Peers outside the group can finalize without a full body. An AC does not guarantee that a specific reader received the data before a deadline.

## Reproduce the lookahead experiment

After the release build, run the checker regression tests and verify the saved matrix. To collect fresh results, supply a new directory. The runner serializes the 27 cases and stores a manifest, compressed raw traces and a CSV summary. The [analysis](LOOKAHEAD_RESULTS.md) defines the metrics and archival comparison.

```bash
python3 -B -m unittest test_lookahead
python3 -B lookahead.py lookahead_results
python3 -B lookahead.py --run ../../.build/lookahead-fresh
```

## Operating knobs

- `--topology r1|r2`, `--leader 0..14`, `--mbps`. R1 is 15 in one area. R2 splits even and odd identities 8+7. One fixed leader per run. The committee uses f=4, q=11, matching Commonware N3f1. The OS-1 paper-style q=10 is not exercised.
- `--blocks`, `--lease`, `--seed`, `--bytes`, `--burst-bytes`. The middle third can change size. A lease defaults to 500 views and accepts 1000. A retry consumes another view. No second leader takes over after the lease. The byte limit per input is 2,000,000.
- `--pace-us` controls open-loop input releases, `--grid-us` the time grid, both normally 10000. Actual time is in nanoseconds. All clocks have zero offset, using the specification's slack bands. Saturated diagnostics use 0 pacing and 1000 µs grid. `--exec-us` is serial virtual work per block using a hash-chain state placeholder. `--encode-us` and `--decode-us` inject additional modeled codec work. Real crypto, encoding, disk and execution wall times do not advance the virtual clock.
- `--lookahead 1|2` controls the maximum count of signed headers beyond the leader's contiguous notarized prefix. K=1 is the default. In OS modes K=2 permits one executed parent whose NC is still pending. Every N vote still needs the local matching parent NC. K=2 has a distinct signing domain. [Contract](LOOKAHEAD.md).
- `--window 0..8` includes the proposed position. W=0 performs pre-dispersal with a distinct offer and samples the real proposal after AC. W=1 requires available ancestors. `--tail` tapers the hard cap in remaining views. `--byte-limit` bounds the suffix after the first gap. The independent cursor lookahead is 8 views.
- `--adaptive` enables a local allowance based on profile work, service time, feedback and a byte cap. It can reduce the actual W below the configured upper limit. `auto` uses predicted full-versus-coded serialization and propagation. These are test heuristics. They do not use a successor or external controller. Gaps already in flight survive a decrease. See [config.rs](src/config.rs) and [the window policy](src/protocol.rs).
- `--ac-delay-us` injects a delay after the AC threshold is first reached. `--silent 0..4` disables the highest numbered members. `--withhold-view` omits the producer's dispersal in one selected view. `--timeout-us` defaults to 500000, `--cutoff-ms` to 120000.

## Evidence and reproduction

```bash
# Small fresh suite
python3 evaluate.py --suite quick --output ../../.build/simplex_variant/my-smoke
python3 check_results.py ../../.build/simplex_variant/my-smoke

# Check supplied evidence. report.py also supports the compressed records alone.
(cd results && sha256sum -c SHA256SUMS)
python3 report.py

# Full reproduction into a new directory. Requires matplotlib for the two figures.
JOBS=6 ./reproduce.sh ../../.build/simplex_variant/reproduction
```

The full run uses separate processes with private deterministic clocks. Set JOBS to 1 to run serially. The observed matrix used at most eight independent cases in a suite after the serial smoke tests. Host timing varies. The reproducible comparison is the virtual trace for an identical build, workload and seed. [evaluate.py](evaluate.py) refuses to mix binaries when resuming a suite. [scenarios.py](scenarios.py) defines the extra workload groups. Each suite has a manifest, summary, paired deltas and a gzip JSON Lines archive. The archive contains the individual commands, process outcomes, complete per-proposal observations and host diagnostics. Individual `runs/` JSON files are redundant and ignored by Git. [check_results.py](check_results.py) independently checks the emitted metadata. Its mask checks do not replace cryptographic verification by the live engine.

[measurements.csv](results/measurements.csv) covers the 260 single-lease cases. [comparison.csv](results/comparison.csv) also includes the 20 native reference cases. The pairs in the latter table use an always-ready workload and a zero execution charge. See [results](REPORT.md) for measurement origins. Representative commands are also available in [reproduce.sh](reproduce.sh).

The row arrays in [metrics.rs](src/metrics.rs) record local observations by replica, origin 0 after network setup. `obs0_nc_store_link_fc_masks` contains the four evidence masks visible when observer 0 records that stage. With injected delay, the released AC mask may include additional late ACKs. The FC mask refers to `obs0_fc_view`, possibly a descendant. `displaced` keeps abandoned attempts. `wire_by_kind` is submitted application bytes multiplied by actual destinations, in tag order from [wire.rs](src/wire.rs). Native submitted bytes additionally include their transport wrapper. P95 is nearest rank, which equals the maximum with 16 observations.

### Scope

This is a bounded single-leader consensus PoC. It uses reliable simulated links, in-memory signed history and retained data through run termination. It does not implement disk crash recovery, a lossy resolver, adversarial multi-proposal reconciliation, a production custody service, client RPC, transaction execution, slashing or sequencer handoffs. The injected failures do not establish general network liveness or Byzantine security. A 500-block run ends at the decision boundary with no next-region readiness metric. The test clock and synthetic workloads cannot establish production deadlines.
