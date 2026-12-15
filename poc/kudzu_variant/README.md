# OK-1 consensus experiment

The [English protocol](../../formalization_v11/confirmation/07_overlapping_kudzu_en.md) and [中文协议](../../formalization_v11/confirmation/07_overlapping_kudzu_zh.md) specify the variant. Open the [interactive timeline](timeline.html) to compare W=1 against W=2 or 4. See the [results](REPORT.md), [中文结果](REPORT_zh.md) and [comparison tables](COMPARISON.md). This crate is a single-lease experiment. It imports [OS-1](../simplex_variant/README.md)'s Commonware network, BLS primitive, commitment and coding implementation. It does not change the pinned Regional BFT submodule.

## Run

From `poc/kudzu_variant` with the same cached Rust 1.95.0 toolchain and dependencies as OS-1, and Python 3.11 or newer, run

```sh
./run.sh test --locked --offline --release
./run.sh build --locked --offline --release
python3 check_cuts.py
python3 evaluate.py check
python3 evaluate.py check --long
python3 probes.py check
python3 compare.py --check
python3 timeline.py
```

Run a reproducibility check or a new campaign into a fresh output directory. The campaign uses the shared heavy-job lock. Each process runs its own deterministic network. Use `--jobs 1` for serial execution. The 500-attempt runs take longer than the short cases.

```sh
python3 evaluate.py list
python3 evaluate.py run --case 'paced-r2-*-4096-w4' --output /tmp/ok1-repeat --against results
python3 evaluate.py run --output /tmp/ok1-matrix --against results
python3 evaluate.py run --long --output /tmp/ok1-lease --against results/long
python3 probes.py run --output /tmp/ok1-probes
```

To run one custom case directly, pass a single JSON argument. The binary writes an unaggregated trace to stdout.

```sh
./run.sh run --release --locked --offline -- \
  '{"topology":"r2","mode":"coded","bytes":4096,"blocks":16,"window":4,"seed":42,"pace_us":10000,"grid_us":10000,"exec_us":250,"mbps":1000,"timeout_us":3000000,"silent":0,"withhold":0}'
```

See [native controls](native/README.md) for the separate fixed-issuer archive, patch and checked replay. The OS-1 reference comes from [measurements.csv](../simplex_variant/results/measurements.csv), restricted to matched W=2 cases by [compare.py](compare.py). All test keys and configuration domains are for this fixture only. Never deploy them.

## What runs

* [protocol.rs](src/protocol.rs) drives one state machine per identity. Leader 0 creates deterministic opaque bodies using OS-1's per-index seed. Each header binds the previous digest, grid position, issue time, body length, one ordered occurrence, profile and data commitment. Other replicas receive actual messages. No passive replica regenerates bodies from the seed. A strict chain of locally retained signed headers implements exact prefix retry within this one fixed base. Signing Preview depends on the original authenticated receipt time. It never waits for a parent PC, AC or NC.
* Full copies go to the nearest nine including the source. Five STOREs suffice. In coded mode A generates 15 assigned 5-of-15 Reed–Solomon shards. Each non-source holder relays its checked assigned shard to the nearby group of nine excluding itself. A checks a local reconstruction. LINK witnesses reconstruct, match the single occurrence and re-encode. Nine STOREs and five LINKs suffice. STORE, LINK and Preview are multicasts. Recipients assemble PC and AC independently. The experiment has no lossy links or adaptive expansion of the helper set.
* [wire.rs](src/wire.rs) binds roles, assignment identity, index and exact digest using the Commonware MinSig BLS helper. First and its Notar consume two signatures. Positive signature verification is memoized under the exact signed subject and signature by the shared crypto library. Every node tallies locally received identities only. Verified signatures stay in memory. [slot.rs](src/slot.rs) implements First, supplementary Notar, split, TC, successful exit, fast and slow paths. Qualified cumulative prefixes activate each independent slot. With no evidence for one ancestor a child cannot qualify.
* All attempts open at start. Attempt i has its own absolute virtual deadline at `(i−1) × pace_us + timeout_us`. Every timer runs even if W prevented issuance. Offer spacing has a floor of the maximum of pacing and predecessor execution. Issuance requires all indices through i−W to have Complete at A. Fixed sizes bound outstanding source bytes by W times the configured size before encoding. Each actual block advances a private deterministic hash and incurs an execution delay before the next release. There is no EVM execution. A 1 ms diagnostic grid is used only for saturated runs. Pacing experiments use 10 ms. Offset is zero and first-receipt slack checks run on the simulated clock.
* The [simulation driver](src/main.rs) collects observations without feeding them into voting. Nonzero `silent` mutes that many highest-numbered replicas throughout. `withhold` suppresses the data of that one-based index while the issuer can still send its signed header. These are controlled omission schedules. `0` disables either injection.

## Trace contract

[Short traces](results/records.jsonl.gz), [sensitivity probes](results/probes/records.jsonl.gz) and [long traces](results/long/records.jsonl.gz) are gzip JSON Lines with a case name and result. The respective manifests record the binary, source hashes, pins and commands. Time is in virtual ns. `rows` are one-based attempts with issue time and arrays for observers 0 through 14. Null denotes an unobserved event. PC records q Preview with a checked header chain. AC is per body. Ready includes all ancestors. Complete needs Ready and q Notar. Fast and slow each require Complete, plus 14 First or 10 Final respectively. Cover takes the earliest direct decision on this or any later prefix. A TC can coexist with indirect coverage. The measured PC excludes client delivery and opening transfer.

`resolved_ns` tracks when every active observer has Complete or TC on every attempt. A usable cut may exist earlier. `finished` and `elapsed_ns` track when every active observer has direct decision or TC on every attempt, or the observation cutoff if incomplete. A fully timed-out lease can finish with zero covered blocks. Every run continues through a fixed exclusive horizon five virtual seconds beyond the final deadline. A missing event beyond that horizon stays censored. The summary separates issues, skips, TC, direct, first coverage and missing results. Wire counters charge submitted application frames once per destination, excluding loopback and lower-layer overhead.

[evaluate.py](evaluate.py) checks signature-independent trace invariants and reproduces summaries from the recorded arrays. It cannot replace native signed transcript replay. [check_cuts.py](check_cuts.py) enumerates certificate combinations for two leases of three indices, including conflicting tentative cuts, complete-plus-TC and unresolved indices. It assumes per-index decision/TC exclusion and PC uniqueness. It is a finite check of the cut rule in the specification, separate from the simulated network.

## Scope

The signed simulation targets the controlled single-issuer path with omission faults. For efficiency one original signed header per index is retained. An equivocal first header can therefore suppress repair of another certified candidate. General Byzantine gossip, nested proof repair and arbitrary conflicting header pools need separate implementation. There is no durable crash recovery, custody service after the process ends, live handoff, adaptive W or mode, public derivation, client RPC or slashing engine. Recovery and the rotation adapter are analyzed in the protocol document. Virtual latency models link propagation and serialization. Cryptography, encoding, verification, journal persistence and CPU scheduling have no added virtual cost. The measurements isolate dependencies and queueing. They cannot predict production latency by themselves.
