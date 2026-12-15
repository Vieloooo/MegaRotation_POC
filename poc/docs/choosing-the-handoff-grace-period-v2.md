# Choosing the grace period for a regional handoff

## TL;DR

$T_{\mathrm{Grace}}$ should be neither too long nor too short. Ideally, we should choose the **shortest grace period that lets a chosen fraction of healthy handoffs keep the predecessor’s final block**. Measure the time from delivery of the complete result for that block to a Publisher until the global chain accepts it. Use the Espresso timestamp from each of those handoffs to determine how much grace the protocol actually needed. P90 is a reasonable target if a cutoff miss in roughly one in ten eligible handoffs is acceptable.

## What goes wrong when grace is too short or too long?

The issue itself explains the problem with a grace period that is too long.

If the grace period is too short, it is hard for the next region to determine the anchor until the Espresso timestamp reaches $\tau_{\mathrm{STOP}} + T_{\mathrm{Grace}}$.

In an ideal rotation,

- The outgoing region keeps building blocks at heights $h_{\max}-3, h_{\max}-2, \ldots, h_{\max}$.
- Suppose the outgoing region finalizes a block at height $h$ at time $t_L(h)$.
  - The block is delivered to the Publisher.
  - The Publisher simultaneously sends it to Espresso and to the other regions.
  - We assume the next leader receives block $h$ directly from the Publisher before it can fetch it from Espresso, because direct delivery does not require consensus.
  - Let $t_P(h)$ and $t_G(h)$ be the times when the next leader receives block $h$ from the Publisher and from Espresso, respectively.
  - From the next leader’s local view, $t_P(h) < t_G(h)$.
- We consider two designs.
  - **A grace period long enough for $h_{\max}$ to enter $G$ with high probability $p$.** At $t_P(h_{\max})$, the next leader can start building the next block. The handoff gap has two cases.
    - With probability $p$, $t_P(h_{\max}) - t_L(h_{\max}) \approx \text{delivery time}$.
    - With probability $1-p$, $t_G(\bar h) - t_L(\bar h) \approx \text{delivery time} + \text{finalization time on } G$, an extra 600 ms in this example.
  - **A shorter grace period, with $T_{\mathrm{Grace}}=0$ as the extreme case.**
    - If the cross-region network delay, the Publisher, and Espresso are stable, $t_P(h) - t_L(h)$ has low variance for most heights $h$.
      - The outgoing leader produces a few blocks that never enter $G$. Let $h' < h_{\max}$ be the predicted height of the last block that will enter $G$. With a stable network, $h'$ is nearly deterministic, so the gap is $t_P(h_{\max}) - t_L(h_{\max}) \approx \text{network delivery time}$.
    - If the network has jitter, the outcome changes.
      - The next leader cannot predict which block will be the last to enter $G$ and has to wait for finality. The gap is then $t_G(\bar h) - t_L(\bar h)$, where $\bar h$ is the height of the last block actually finalized on $G$.

Across these two cases, the goal is to choose $T_{\mathrm{Grace}}$ to minimize the expected handoff gap in an ideal rotation.

## How to determine the grace period

1. **Measure each handoff from Publisher receipt to global acceptance.** For each regular handoff where an honest Publisher receives a complete, valid $h_{\max}$ result, record its receipt time $t_P$. At a designated, synchronized GFR reader, record the time $t_G$ when the block enters $G$. The end-to-end latency is $L=t_G-t_P$. Keep the Publisher submission budget at **2 seconds**. The actual submission delay is already included in $L$. Define healthy Publisher, network, and reader conditions before examining outcomes. Keep a record of misses as well as successful admissions.

2. **Translate the measurements into the public cutoff.** Let $S$ be the scheduled stop time and $\theta$ the timestamp of the first finalized Espresso block by which the proof and all required block bodies are public. A result passes the cutoff exactly when $\theta<S+g$, where $g$ is the grace period. The quantity to rank is therefore $X=\theta-S$. In the normal example, $S$ is 09:00:11 and $\theta$ is 09:00:12, so any $g>1$ second passes. This calculation accounts for when the result lands relative to the boundary. A reader that replays later increases $L$ without changing $X$. [Public availability and cutoff semantics](../../formalization_v10/09_finality_rules_zh_v0_1.md)

3. **Pick a coverage target and validate it.** For $n$ eligible healthy handoffs and a target fraction $p$, choose the smallest supported positive grace value for which at least $\lceil pn\rceil$ handoffs satisfy $X<g$. Equality misses the cutoff. Use the raw public log even for results the current rule rejected. A result still incomplete when the log covers a tested cutoff counts as a miss for that cutoff. Check the chosen value on a later set of handoffs and report both the miss rate and the amount of successor work discarded. With stable Publisher, network, and GFR performance, **mean latency plus a small margin** ($g=\bar L+\epsilon$) is a simple candidate if it achieves the target coverage on later data. A stable mean alone says little about rare delays.

4. **Use regional values when the data supports them.** Apply the same rule separately to each direction, such as A → B and B → A. Direct forwarding can differ by direction, so also check whether the successor had the anchor ready when its window opened. Publish the agreed values in the protocol configuration before the affected sessions, with a common default for pairs with little data. Every GFR reader must derive the same cutoff for the same handoff.

This percentile policy makes the acceptable miss rate explicit. The current v10 sufficient condition, $T_{\rm grace}>T_{\rm pub}+T_E+\Delta_{\rm ts}+\delta_G$, additionally protects **every** timely handoff to an honest Publisher under its stated service and clock bounds. If that commitment is retained, the selected grace must also satisfy the inequality. Choosing a shorter empirical grace changes the commitment and should be documented as a protocol decision. [Publisher timing guarantee](../../formalization_v10/04_publisher_zh_v0_1.md)
