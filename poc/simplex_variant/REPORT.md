# Does OS-1 improve consensus time?

[中文](REPORT_zh.md) · [Reproduce](README.md) · [All configurations](results/measurements.csv) · [Native comparisons](results/comparison.csv)

**OS-1 brings notarization forward and often starts the next block earlier. Regional Finalization can still take longer after proposal.** The largest benefit in these runs was less time waiting to propose during overload. With a single 8+7 committee and a fixed leader, no tested window made a 10 ms arrival stream sustainable in the split layout.

These are virtual network measurements using Commonware 2026.10.0. One committee, 15 replicas, 11 votes, 1 Gbit/s per replica in each direction, leader and main observer 0 unless specified. R1 has 2 ms one-way propagation. R2 has 2 ms local and 7/8 ms between regions. No WAN deployment, EVM benchmark, client RPC or actual change of region is included.

The archived comparison contains 260 single-lease cases (12,204 decided input positions) and 20 native runs (320 positions). The 260 include matched controls. They use one committee throughout each run.

## 1. Which comparison answers which question?

- The **native** reference runs the pinned Regional BFT Simplex engine and both its data paths with a rotating leader. The **stable** reference runs that engine with a small [overlay](native_stable.patch) selecting leader 0 every view. It keeps one-view terms. Both run the existing offline checker. Their proposal origin is the first leader notarize send.
- The **matched** comparison uses our single-lease state machine on the same Commonware runtime, network, keys, votes and AWS profiles. Full and coded are mechanism controls. They keep the same header and proof format as OS-1 but use the conventional local verification gates and full fanout or shard echo. Their proposal origin is the leader's header release. They are distinct from the native engine.
- Change **only W** within an OS mode to estimate the effect of speculative extension. OS-1 also changes who needs data, what is verified and the ACK traffic. A full-to-OS difference cannot be attributed to W alone.

Gap means consecutive proposal releases. Fast means release of a proposal to verified NC at the observer, with the OS-1 position witness carried on the header. The NC is conditional. The benchmark does not time a user's receipt, full data delivery, transaction validity or execution success. Final means qualified local decision including possible coverage by a descendant. Native completion additionally requires native local data readiness. In the ordinary OS-1 runs all 15 observers decide while only nine need to record a full body. The semantics of delivery differ.

## 2. Existing Commonware engine versus OS-1

Mean virtual ms over 16 proposals, 15 gaps, seed 42. Each cell shows **gap / Fast / Final**. Work is always available. OS-1 uses W=2 with 1 ms diagnostic grid, zero pacing and zero added execution/codec delay. This isolates network capacity. The regular 10 ms grid is used in the next section.

| Layout and bytes | Native stable full | Native stable coded | OS-1 coded |
|---|---:|---:|---:|
| R1 · 4 KiB | 4.52 / 4.53 / 6.55 | 4.27 / 4.27 / 6.33 | 4.09 / 4.09 / 8.40 |
| R1 · 128 KiB | 18.75 / 18.75 / 20.77 | 9.80 / 9.81 / 12.39 | 6.86 / 5.01 / 14.86 |
| R1 · 1 MB | 130.47 / 129.57 / 131.59 | 66.13 / 64.82 / 76.66 | 33.63 / 24.47 / 70.85 |
| R2 · 4 KiB | 15.52 / 15.53 / 17.55 | 15.24 / 15.25 / 17.34 | 15.09 / 15.09 / 19.28 |
| R2 · 128 KiB | 29.75 / 29.75 / 31.77 | 19.22 / 19.14 / 23.03 | 15.09 / 15.09 / 23.75 |
| R2 · 1 MB | 140.00 / 139.19 / 141.22 | 66.87 / 66.91 / 80.75 | 28.42 / 28.87 / 71.21 |

At 128 KiB, OS-1 coded improves both gaps and NC times relative to stable native coded, but adds about 2.47 ms to Final in R1 and 0.72 ms in R2. With a 1,000,000-byte payload, OS-1 coded wins all three means against the fixed native leader. The original **rotating** native coded engine instead averages 50.94/61.50 ms to Final in R1/R2 at 1 MB, faster than the fixed OS-1 leader. Rotating spreads the upload and changes observer placement. Native and custom adapters also differ in forwarding, control wire format and storage. Use these results to choose experiments, not to infer a universal speedup.

## 3. What happens to an arriving stream?

![128 KiB timing comparison](results/latency.png)

Matched modes with 10 ms input spacing and slot grid, 0.25 ms per modeled serial execution, seed 42, no extra codec delay. At 128 KiB in R1, the two OS-1 modes sustain the offered interval in the 48-block check. Coded control averages 10.02 ms and finishes with about 1.1 ms of proposal backlog. OS-1 coded gets NC in 4.10 ms versus 10.02 ms for coded control. Final takes 13.81 ms versus 12.27 ms. The extra recovery and link witnesses matter. In the [500-block R1 check](results/lease-cross/summary.csv) at 128 KiB, OS-1 held zero proposal lag through block 499. The final W1 taper added 1.85 ms for coded and 2.56 ms for full at block 500, compared with 24.99 ms of total lag for the coded control.

In R2 the fixed proposer has only eight local members. It must hear back from at least three remote voters, costing at least 7 + 8 ms of propagation. The ledger cannot advance its parent NC every 10 ms in this configuration. Observer 1 can see NC earlier without helping the proposer. A larger DA window cannot remove that round trip.

![Queueing over 500 blocks](results/lease.png)

Matched R2, 128 KiB, 500 inputs in a single lease. All figures below are virtual ms. P95 uses nearest rank. The last column includes the queue accumulated since input 1.

| Mode | Mean gap | Mean Fast | Mean Final | P95 input to decision | Last input to decision |
|---|---:|---:|---:|---:|---:|
| Full | 30.07 | 30.07 | 32.08 | 9,546 | 10,048 |
| Coded | 21.05 | 21.05 | 23.30 | 5,260 | 5,537 |
| OS-1 full W2 | 15.14 | 15.14 | 25.55 | 2,460 | 2,589 |
| OS-1 coded W2 | 15.14 | 15.13 | 23.79 | 2,454 | 2,587 |

A ten-second wait can arise entirely from backlog. This experiment does not diagnose any production ten-second verification observation. In a separate 48-block R2 run, 16 ms input spacing eliminated measured proposal lag for both OS-1 modes at 128 KiB. Mean input to Final was 23.76 ms coded and 25.51 ms full. Coded control ended with 236 ms of proposal lag. The 16 ms result assumes the fixed links and no jitter. Budget additional margin outside that fixture.

## 4. What actually helped?

**Window.** At 4 KiB in R1, add 18 ms of delay after collecting storage evidence. OS-1 full W1/W2/W4 yields mean gaps of 22.37/11.11/10.00 ms and mean input-to-decision latency of 117.11/32.65/24.38 ms over 16 blocks. Post-proposal Final stays near 24.38 ms. This is direct evidence of hiding a delay, not making a transfer faster.

**Execution gate.** At 128 KiB in R1, raising the serial execution charge from 0.25 to 4 ms increases matched coded Final from 12.26 to 16.01 ms. OS-1 coded stays near 13.80 ms because followers do not gate finalization on execution and A's own work fits under its other waits. A still has to execute the parent. A real 10-second serial duty would overwhelm all these settings.

**Upload.** At 1 MB, OS-1 coded submits about 2.82 MB per proposal from the leader versus 8.01 MB for OS-1 full. That first number alone consumes roughly 22.5 ms of a 1 Gbit/s uplink. Coding improves capacity but increases witness traffic relative to selective replication. At 128 KiB in the split 500-block run, total traffic per block was about 3.57 MB coded versus 1.11 MB full. The full control sent about 1.89 MB and the coded control about 5.96 MB.

**Overload and tails.** At 1 MB in R1 at 10 ms input spacing, OS-1 coded W1/W2/W4 gives mean gaps of 49.34/33.63/24.35 ms. Yet Fast p95 grows from 4.13 ms at W1 to 44.85 ms at W2 and 38.90 ms at W4. Queued data can delay later headers and votes. In R2 the W2 and W4 means are almost identical. W4 only reached two outstanding positions in that case. Increasing W can hurt individual confirmation times.

**Adaptive policy.** The initial cost rule selected coded for R1 at 128 KiB but underestimated readiness time and limited itself to one outstanding position. Mean gap was 11.80 ms versus 10.00 ms for fixed W2. The auto profile switched on all ten large entries of the R1 burst and stayed full in R2. The current rule is an experimental baseline. Prefer the fixed settings below until the estimator is calibrated with observed AC and queue time.

## 5. Starting configurations for this fixture

| Layout and payload | Suggested policy | Reason |
|---|---|---|
| R1, 4–32 KiB | OS-1 full, W1, 10 ms | Low traffic and no observed need for another position under the healthy base delay |
| R1, 128 KiB | W2, full for traffic or coded for faster Final among OS modes | Both meet the 10 ms offer in the pacing check. At 10 Gbit/s use full for this workload |
| R2, 4–32 KiB | OS-1 full, W1, start at 16 ms or slower | The split quorum dominates. The 16 ms follow-up tested 4 KiB and 128 KiB |
| R2, 128 KiB | Coded W2 for leader-side Final, full W1–2 for bandwidth or remote observation | Similar mean gaps. Observer 1 actually gets its decision sooner with full in the base 16-block run |
| R1/R2, 1 MB | Coded W2, try 30–40 ms pacing | Both layouts showed zero proposal lag in the 32-block paced runs. At 40 ms mean Final was 51.75/59.39 ms. At 30 ms it was 52.49/74.72 ms |

If one committee must serve 100 inputs/s across both regions, these tests provide no working one-block-per-input configuration. Batching multiple inputs per proposal or changing placement is a separate design decision. Do not lower the 11-vote threshold. The 1 MB operating points also assume no extra encoding cost. The 128 KiB split OS-1 coded run with 1 ms each for encode/decode measured a 16.09 ms gap. It also changed the seed to 47.

## 6. Safety observations and limits

The withheld-first-body tests formed NCs for two views, acquired AC for the second only, finalized neither, and recovered the original positions after two dummy certificates. With a 60 ms timer the second DC appeared at about 124 ms in R1 and 135 ms in R2. Other cases exercise four silent members, W=0 pre-dispersal, tail drain, a one-block byte-budget overflow, and a size burst. See [edge records](results/edge/summary.csv) and [tests](src/protocol/tests.rs).

These results are bounded by the one-lease fixture. They neither test committee transfer, Force or RESUME nor prove liveness under arbitrary equivocation or partitions. They measure local decision, not a certified receipt or a production SLA. See [implementation limits and commands](README.md).
