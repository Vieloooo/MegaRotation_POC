# What overlapping Kudzu changes

2026-12-14 · [中文](REPORT_zh.md) · [Interactive timeline](timeline.html) · [All comparisons](COMPARISON.md) · [Protocol and proofs](../../formalization_v11/confirmation/07_overlapping_kudzu_en.md) · [Reproduction](README.md)

**Use overlapping instances to remove the previous quorum from A's production path.** The strongest result is lower queueing at offered load. In one 8+7 committee across two regions, an input every 10 ms overloaded a serial proposer. At 4 KiB with full delivery, W=2 let A send every 10 ms while position evidence at A still needed 15.03 ms and a regional decision needed 17.32 ms after issue. For sparse traffic, native Kudzu's direct fast path remains attractive.

## 1. What changes on the critical path

A executes the preceding speculative block, then issues another signed header without waiting for the previous NC. The header commits to **all previous block identities**. PC is ten Preview signatures. Before First for index i, a voter verifies every preceding PC and AC and the evidence for i. A later decision covers the whole prefix. A missing AC therefore stops decisions across that hole even if later data is available. The window W limits offers beyond the contiguous Complete prefix.

At A, for the first 4 KiB full block in R2 with W=2, AC arrived at 4.31 ms. A issued block 2 at 10 ms, got PC for block 1 at 15.03 ms and a fast decision on it at 17.32 ms. At replica 1 across the link the same block had PC at 9.03 ms, AC at 9.31 ms and decision at 22.05 ms. The first group of eight alone cannot produce ten Previews. Even when A has data early, some votes must cross regions. The two cohorts also become ready to send First at different times. Counting identical full RTTs for every stage overestimates some paths.

The client needs an authenticated opening and PC to get conditional position evidence. Finality requires a valid regional decision. Neither timestamp includes RPC, transaction verification, receipt, execution of the new block, public admission or B's state readiness. No timing is assigned to an unobserved event.

## 2. Separate waiting for issuance from voting

Means in virtual ms at leader 0, 16 blocks per cell, 10 ms grid and input spacing, 0.25 ms execution proxy. The [OS-1 controls](../simplex_variant/results/measurements.csv) use W=2. The [OK-1 controls](results/summary.csv) hold the protocol and workload constant when changing W. Each row is one committee in two regions.

| R2 case | Mean offer gap | Issue to conditional PC or NC | Issue to regional decision | Scheduled input to regional decision |
|---|---:|---:|---:|---:|
| 4 KiB full, OS-1 | 15.10 | 15.10 | 17.38 | 55.56 |
| 4 KiB full, OK-1 W1 | 17.33 | 15.04 | 17.33 | 72.31 |
| 4 KiB full, OK-1 W2 | 10.00 | 15.03 | 17.32 | 17.32 |
| 128 KiB coded, OS-1 | 15.09 | 15.09 | 23.75 | 61.86 |
| 128 KiB coded, OK-1 W1 | 23.71 | 15.04 | 23.71 | 126.51 |
| 128 KiB coded, OK-1 W2 | 11.73 | 15.04 | 23.71 | 36.70 |
| 128 KiB coded, OK-1 W4 | 10.00 | 15.03 | 23.70 | 23.70 |

An input ten places back in a queue can wait about 50 extra ms when service slips by five ms per offer. That is why W can matter greatly even if the PC time hardly changes. The precise averages depend on the finite run length. OS-1 uses an absolute input schedule. OK-1 also enforces a minimum inter-issue interval. The control protocols use different thresholds and retry semantics, so the causal comparison for W is within OK-1.

## 3. Native baseline and overload

We ran the pinned [Kudzu full and coded engines](native/README.md) with a fixed-proposer overlay on a private archive. Every run goes through the native offline checker. Only compare the always-ready cases to each other. OK-1 uses W4, no execution charge and a 1 ms diagnostic grid in these runs. They show how fast a finite backlog drains under this model. They do not model an endless 10 ms input stream.

* For R2 4 KiB full delivery, the native mean offer gap and decision latency were both 15.62 ms. With OK-1 they were 3.53 and 17.47 ms. The OK-1 p95 **decision gap** was 16.48 ms. The burst average hides a wait between groups.
* For R2 128 KiB coded delivery, native measured 20.04 ms for both, while OK-1 measured a 5.43 ms mean gap and 25.16 ms to decision. Its p95 decision gap was 13.99 ms. A larger window can hide propagation and also create queues.
* R1 saturated 128 KiB full delivery shows the distinction between issuing and draining. OK-1 issued at 7.17 ms intervals but decisions came at 8.45 ms intervals and averaged 32.16 ms from issue. Do not extrapolate a 16-block release rate as sustained throughput.

Native complete requires locally checked data. OK-1 relies on recoverability. Both have a qualified regional decision metric, with different local work and exposure. Native runs stop at common delivery and can censor trailing slow evidence. OK-1 drains through a fixed horizon. Compare first decisions. Do not compare slow certificate counts or interpret raw byte totals across these adapters as identical accounting.

## 4. Choosing W and delivery

For 10 ms pacing, begin with the smallest window satisfying $W\ge\lceil R_{\rm Complete,p95}/10\text{ ms}\rceil$ using the leader's **actual** Complete delay, and remeasure after changing W. Check the p95 issue and decision gaps, arrival-to-decision lag, byte rate, execution and B's remaining state debt. The profile below is conditional on the tested fixed delays, helper placement, 1 Gbit/s and a healthy committee.

| Setting | Starting point | Why |
|---|---|---|
| R1, 4 KiB | Full, W1 | 6.32 ms to decision. Coded takes 8.27 ms and additional W has no spacing benefit |
| R1, 128 KiB | W2. Coded for uplink headroom, full for lower aggregate traffic | Both keep up. Mean leader decisions are 13.75 ms coded and 14.46 ms full |
| R2, 4 KiB | Full, W2 | Covers the 17.32 ms Complete wait. Coded has less than 1 ms spare at W2 |
| R2, 128 KiB | W3 under the measured delays. Test W4 for additional margin | W2 produces 12.55 ms full or 11.73 ms coded gaps. Choose delivery by the bottleneck and intended observer |

For R2 128 KiB at W4 the fastest choice depends on who observes the result. Coded gives A a decision at 23.70 ms versus 25.46 ms full. Replica 1 gets 26.69 ms coded versus 22.05 ms full. The last observer gets 26.69 ms coded versus 25.46 ms full. At 100 offers/s, A's application upload of 1,032.7 KiB per full offer is about 846 Mbit/s. Coded drops A to 370.4 KiB, about 303 Mbit/s, but increases all senders from 1,102.7 to 3,498.9 KiB per offer. A direct mirror for the next sequencer would consume additional capacity. For 4 KiB full, control messages alone consume 78.4 KiB across senders. Control aggregation is worth investigating after measuring its latency cost.

Three [extra probes](results/probes/summary.csv) constrain this advice.

1. **W3 worked at 1 Gbit/s.** For R2 128 KiB both modes gave 10.00 ms mean issue gaps and approximately 10.00 ms decision gaps. The extra fourth position gave no measurable spacing gain under these constant delays.
2. **Bandwidth can reverse the benefit of W.** At 500 Mbit/s with the same input, full delivery W2→W4 changed the mean decision gap only from 16.96 to 16.91 ms. Mean issue-to-decision latency rose from 34.37 to 61.44 ms. W4 let A enqueue more work than its link could drain. Coded W4 reached 10.00 ms decision gaps with 28.42 ms latency. Switch the profile or reduce offered bytes before further increasing exposure.
3. **Execution remains serial.** Making parent execution take 12 ms forced both modes to 12 ms spacing even with 4 KiB, W4 and a 10 ms target.

The [500-block R2 runs](results/long/summary.csv) used 4 KiB, W4 and one leader throughout. Both modes had 500 fast-first decisions, zero missing and 10.00 ms mean and p95 offer and decision gaps. Full and coded averaged 17.32 and 19.23 ms to A's decision and 22.05 and 22.22 ms to the last observer. No A→B state transfer is part of these runs.

## 5. Failures and boundaries

One silent voter left 14 possible First senders. All 16 small R2 full blocks used the fast path at A. With two silent, all 16 used slow Final. Gap remained 10 ms, while leader decision latency increased from 17.32 to 30.06 ms. The favorable latency depends on timely voters, even when the producer stays unchanged.

In the [withholding trace](results/records.jsonl.gz), A sent index 2 at 10 ms and saw PC at 25.03 ms absolute. Its data never qualified. Indices 3–5 had PC and AC for their own bodies but never qualified either. The issue window blocked 6. All five unresolved attempts obtained TC, including the unopened offer at 6. Only index 1 was covered. This is the cost of exact prefixes. A client must never treat PC as a non-revocable trade or as evidence that the next producer has the bytes.

The [bounded check](check_cuts.py) examined 15,750 proof/base combinations and 16,374 admissible cuts over two three-attempt leases. It assumes the per-key safety lemmas. The [protocol](../../formalization_v11/confirmation/07_overlapping_kudzu_en.md) gives the general argument and the Regular, Force, Expire and RESUME conditions. Across a live handoff, B still needs a valid cut, all selected bodies and inputs, execution and authority. Since a healthy cadence says nothing about that final drain, this experiment makes **no numerical claim about the A→B rotation gap**.

## 6. Scope of the evidence

All numbers are simulated at seed 42. Timing uses deterministic Commonware links, 2 ms one way locally and 7/8 ms between regions, with no jitter. The saturating cases and small-sample p95s are diagnostics. With 15 gaps, nearest-rank p95 is the maximum. The 500-block runs check persistence of cadence under exactly this topology. No distribution of production tail latency follows. CPU, codec, signature verification and persistence are outside the virtual delay model. No live rotation, reconfiguration, durable storage service, adaptive controller, slashing or real state execution was run. The implementation's single-header cache and reliable multicast narrow the tested fault model. See [scope and trace contract](README.md) before reusing the averages.
