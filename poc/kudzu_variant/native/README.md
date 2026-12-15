# Fixed-leader native Kudzu controls

All eight healthy runs delivered the requested 16 heights to all 15 observers. A First certificate supported the earliest decision in all 1,920 local observations. Each R1 run stopped with 630 frames in flight and each R2 run with 504. No frame was overdue, so the transport check was still pending at the stop. Trailing slow-path evidence can be incomplete.

Run from the checkout root with Rust 1.95.0, the cached locked dependencies, Python 3.11+ and a new scratch directory. These commands use the shared heavy-job lock during the build and each simulation or independent check.

```sh
scratch=.build/kudzu-native-repeat
bash poc/kudzu_variant/native/build.sh "$scratch"
python3 -B poc/kudzu_variant/native/run.py "$scratch"
python3 -B poc/kudzu_variant/native/export.py "$scratch" "$scratch/results"
cmp poc/kudzu_variant/native/results/heights.csv "$scratch/results/heights.csv"
cmp poc/kudzu_variant/native/results/summary.csv "$scratch/results/summary.csv"
```

[The patch](fixed.patch) applies to a private Git archive of Regional BFT `f5eb72437edbec19c5702e3c440b22da58a681d3`. It allows two additional payload sizes, schedules replica 0 in every slot, binds that policy to the signed context and names the isolated executable. Only run its healthy Kudzu cases. The [coded](../../../regional_BFT_sim/src/backends/kudzu/state.rs) path uses 6-of-15 Reed–Solomon dispersal. The [full-block](../../../regional_BFT_sim/src/backends/kudzu/full/state.rs) control requires the body before a First vote. Both retain the native vote, completion and journal rules. A fixed leader offers no failover in this fixture.

One 15-member committee, `f=4, p=1`, seed 42, 16 always-ready inputs, zero added virtual execution time and 120 s virtual cutoff. The Commonware 2026.10.0 profiles use 1 Gbit/s per direction per replica, 2 ms local propagation and 7/8 ms across the 8+7 split in R2. R1 has one region. Host CPU, encoding and storage costs are outside the virtual delays.

The native `bench-check` process replays the sealed bytes and verifies the signature, transport, local data and ancestry evidence. Export requires successful commands, matching trace digests and complete identical delivery prefixes across all replicas. Only direct completions in consecutive slots are accepted by this healthy-case exporter. For a new workload with skipped slots or implicit ancestor decisions, the exporter would need a different join.

- [Per-height records](results/heights.csv) use absolute virtual ns. Proposal time is the first scheduled send recorded by the native adapter, checked against an attempted frame. Notar is replica 0's first verified 10-vote notarization. `complete_ns` is the leader's checked complete-tree witness, which requires a notarization, locally valid data and complete ancestry. Regional Final is the first direct completed decision with a complete local block and a 14-First or 10-Final proof. `leader_basis` identifies the proof for replica 0. `first_decisions` counts observers whose earliest completion used a First proof. Finality eligibility and application delivery are separate checked events.
- [Summary](results/summary.csv) reports the mean release gap as (last release − first release)/15. Other timing columns use proposal-to-event durations over 16 heights in virtual ms, with nearest-rank p95 equal to the maximum. `final` is leader 0, `remote` is replica 1 (remote only in R2), `first` and `all` are the earliest and latest local decisions, and `delivered` is the latest delivery. Submitted and leader bytes cover all submitted frame payloads with recipient multiplicity over the run. Transport bytes add envelopes.
- [Manifest](results/manifest.json) contains exact per-case commands relative to each scratch case directory, tool and input versions, wall diagnostics, checker outcome and evidence digests. Full signed objects, events and checker output stay under the scratch directory. Compare virtual observations and trace digests on replay. Host timings and seals that include build durations may vary.

These are healthy local consensus measurements. Differences in data requirements, quorum, wire representation and storage remain when comparing another protocol. No client receipt, recovery guarantee or production WAN timing follows from this matrix.
