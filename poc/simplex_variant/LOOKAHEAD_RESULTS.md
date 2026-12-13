# K=2 in the Commonware OS-1 experiment

2026-12-14 · [中文](LOOKAHEAD_RESULTS_zh.md) · [Contract](LOOKAHEAD.md) · [Matrix](lookahead_results/summary.csv) · [Raw records](lookahead_results/records.jsonl.gz)

**In the 8+7 committee, one extra signed header in flight cleared most of the proposal queue. The leader still waited about 15 ms for an NC.** Each replica, including the leader, locally verified its matching parent NC before voting on a child. The change is confined to the OS-1 adapter. The pinned native Simplex engine and its 11-vote quorum are unchanged.

## 1. What happens to the 500th input?

One leader, R2, 500 inputs at 10 ms intervals, 128 KiB each, OS-coded, W=2, seed 42. Times are virtual ms. The [K=1 reference](results/lease/manifest.json) is the previous archived run with identical workload and link settings. The K=2 row comes from the [new matrix](lookahead_results/manifest.json). Five short K=1 controls were rerun. Every pre-existing result field in those runs, including protocol digests, wire counts and timestamps, matched the archived records.

| K | Mean proposal gap | Mean proposal to NC | Mean proposal to decision | Input to NC p95 | Input to decision p95 | Last input to decision |
|---|---:|---:|---:|---:|---:|---:|
| 1, archived | 15.137 | 15.128 | 23.787 | 2,444.918 | 2,453.578 | 2,587.073 |
| 2 | 10.020 | 15.127 | 23.795 | 15.163 | 23.831 | 33.630 |

The leader signed 498 children before seeing their parent NC. Inputs 1–499 had zero proposal lag. The lease-end rule reduced W to 1 at view 500, so its header waited until AC499 at 4,999.796 ms, 9.796 ms after release of that input. This accounts for the entire residual queue. The mean leader decision interval was also 10.020 ms. The largest header-to-AC delay among the first 499 blocks was 19.825 ms, leaving little headroom under two 10 ms intervals.

The p95 improvement is a queueing result under this offered load. The per-header leader NC and decision times barely changed. At the other site, average header-to-NC rose from 9.128 to 13.768 ms at replica 1 and from 9.128 to 12.135 ms at replica 3. The client-side choice of observer matters even within a single region. Percentiles use nearest rank.

To verify this comparison, select case `7c255be35c26f353` in the [archived CSV](results/lease/summary.csv) and `36d8a3512e93d249` in the [new CSV](lookahead_results/summary.csv). The old names `release_nc` and `release_final` correspond to input-to-NC and input-to-decision at leader 0. The short-run reference suites are [matched](results/matched/manifest.json) and [robustness](results/robustness/manifest.json).

## 2. Is the gain visible at both sites?

Fresh 16-block pairs. W=2, 128 KiB, 1 Gbit/s per node, 0.25 ms serial execution per block, zero added codec cost, seed 42, leader 0. Each row gives means in ms. NC and decision start at proposal release. Input-to-NC also includes the time from offered input to proposal. The peer here is always replica 1.

| Layout and mode | K | Proposal gap | Leader NC | Peer NC | Leader decision | Peer decision | Leader input-to-NC |
|---|---:|---:|---:|---:|---:|---:|---:|
| R1 full | 1 | 10.00 | 4.09 | 4.09 | 14.51 | 14.51 | 4.09 |
| R1 full | 2 | 10.00 | 4.09 | 4.09 | 14.51 | 14.51 | 4.09 |
| R1 coded | 1 | 10.00 | 4.09 | 4.09 | 13.80 | 13.80 | 4.09 |
| R1 coded | 2 | 10.00 | 4.09 | 4.09 | 13.80 | 13.80 | 4.09 |
| R2 full | 1 | 15.10 | 15.10 | 9.10 | 25.51 | 22.11 | 53.28 |
| R2 full | 2 | 10.00 | 15.09 | 11.92 | 25.50 | 22.10 | 15.09 |
| R2 coded | 1 | 15.09 | 15.09 | 9.09 | 23.75 | 26.75 | 53.20 |
| R2 coded | 2 | 10.00 | 15.09 | 13.46 | 23.76 | 26.75 | 15.09 |

R1 had no early proposals. All 15 possible overlaps occurred in each healthy R2 K=2 pair. In the coded case H2 went out at 10 ms. The leader received NC1 at 15.054 ms and only then signed N2. From H2, replica 1 waited 13.730 ms for NC2. Across all 16 proposals, the same replica's input-to-NC fell from 47.20 to 13.46 ms despite the longer wait after proposal. With the leader moved to node 1 in the reverse coded check (seed 73), the proposal gap also went from 15.09 to 10.00 ms.

**Observer placement matters.** Replica 1 was the only remote member of the designated reconstruction group for leader 0. The other six remote replicas averaged 11.92 ms to NC in the R2 K=2 coded run. This 1.54 ms difference motivates separating client proof service from reconstruction traffic. The comparison does not isolate causality or include client RPC. Full delivery had the lower peer decision latency. Coded delivery had the lower leader decision latency.

## 3. Which parameter limits the rate?

* With K=2, R2 coded produced mean gaps of 19.74 / 10.00 / 10.00 ms for W=1/2/3. A 128 KiB byte limit also gave 19.74 ms. Allowing two outstanding blocks needs enough bytes for both.
* Adding 8 ms to AC readiness raised the W=2 gap to 13.62 ms. W=3 restored 10.00 ms and removed 54.25 ms of last-input proposal lag. Both took about 31.76 ms from proposal to leader decision.
* With 12 ms of serial execution and W=3 the gap was 13.44 ms. This implementation starts execution after local admission. For instance, H2 went out at 12 ms, waited until 15.053 ms for NC1 and finished execution at 27.053 ms. A larger data window cannot hide this dependency.
* Both 4 KiB runs with four silent nonleaders completed. When the leader withheld data for view 1, views 1 and 2 each got NC, only view 2 got AC and neither decided. Both modes recorded two DCs and retried the same positions starting at view 3. The second DC appeared at about 135 ms with a 60 ms timeout. The small gap between successful retries includes catch-up and excludes the preceding stall. Use input-to-decision for these cases.

Start with K=1 for R1 and K=2, W=2 for the tested 128 KiB R2 workload. Try W=3 when the AC delay is the limiting factor and byte and recovery budgets permit it. Maintain voting, qualification and oldest-view timeouts at every setting. Keep K=1 available for workloads prioritizing an isolated peer confirmation over sustained rate.

## 4. Reproduction and limits

All 27 cases and 836 inputs are in the [manifest and records](lookahead_results/). Candidate `c63878a`, Regional BFT `f5eb724`, Commonware 2026.10.0. Run from this crate with the pinned dependencies. Use a fresh destination for a new run.

```bash
./run.sh test --locked --release --offline
./run.sh build --bin simplex-variant --locked --release --offline
python3 -B -m unittest test_lookahead
python3 -B lookahead.py lookahead_results
python3 -B lookahead.py --run ../../.build/lookahead-fresh
```

The checker uses each N signer's original header receipt, local DCs and parent NC, directed propagation floors, execution and qualification metadata. It includes displaced proposals. The live fixture verifies individual BLS signatures. Offline timestamps alone cannot prove cryptographic validity or reproduce NIC scheduling.

These are deterministic Commonware simulated-network observations. One committee, reliable links, memory-only state, one lease, synthetic execution. The injected omissions do not prove general liveness. No successful EVM receipt, real client delay, next-leader readiness, Force or RESUME was measured. The 9-of-13 client receipt from [the theory note](../../formalization_v11/confirmation/07_rtt_en.md) remains a separate proposal.
