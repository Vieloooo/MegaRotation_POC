# Choosing the grace period for a regional handoff

## TL;DR
The $T_{Grace}$ can be neither too long or too short. Ideally, we should choose the **shortest grace period that lets a chosen fraction of healthy handoffs keep the predecessor’s final block**. Measure the time from delivery of the complete result for that block to a Publisher until the global chain accepts it. Use the Espresso timestamp from each of those handoffs to determine how much grace the protocol actually needed. P90 is a reasonable target if a cutoff miss in roughly one in ten eligible handoffs is acceptable.

## What goes wrong when grace is too short or too long?

The issue itself explain the problem with too long grace period. 


For a too short grace period, the problem is it is hard for the next region to determine the anchor unless the Timestamp of Espresso goes above the $\tau_{STOP} + T_{Grace}$. 

In an idea rotation, 
- the last region keep builds (h_{max - 3}, h_{max - 2} ... h_{max}) block
- for a regioal finalized block with height h from the last region at time $t_L(h)$. 
  - delivery to the publisher
  - the publisher simoutnaously delivery to Espresso and to other regions.
  - here, we make a assumption, that next leader got block h from the publisher earlier than it fetched from Espresso, as no consensus required.
  - Let $t_P(h) , t_G(h)$ be the receving time of block with height h from publisher and espresso accroding.
  -  $t_P(h) < t_G(h)$ from next leader's local view.
-  Here we face two designs:
  -  a propoer T grace that ensures h_{max} will get in G with a high prob p. This means that at t_P(h_{max} the next leader can start on next block. The ideal missing gap is:
    -  w.p. p,  $t_P(h_{max}) - t_L(h_{max}) \approx$ delivery time. 
     - w.p. 1-p, $t_G(\bar h) - t_L(\bar ) \approx$ delivery + G finalizeation time. extra 600ms. 
  -  A shorter T grace , e.g., in exterme T grace = 0:
    -  if the cross-region network time, and the publisher and espresso is stable, i.e., $t_P(h) - t_L(h)$ has a small varianace for most hs. This results:
       - the last leader make a few never on chain blocks, let h' < h_max be the predicted last block can be on G. a stable network means h' is almost determinstic, so the gap looks be  $t_P(h_{max}) - t_L(h_{max}) \approx$ the network delivery time.
     - however if the network has some jitter, this make:
       - the next leader can not predict which will be the last block, it has to weight for the finality, then the gap time is, $t_G(\bar h) - t_L(\bar h$, where bar h is the actual finalized last block height. 

Merge two cases, the core is to choose Tgrace to ensure we have a shorted epcted gap time in the ideal case. 

## How to determine the grace period

1. **Measure each handoff from Publisher receipt to global acceptance.** For each regular handoff where an honest Publisher receives a complete, valid $h_{\max}$ result, record its receipt time $t_P$. At a designated, synchronized GFR reader, record the time $t_G$ when the block enters $G$. The end-to-end latency is $L=t_G-t_P$. Keep the Publisher submission budget at **2 seconds**. The actual submission delay is already included in $L$. Define healthy Publisher, network, and reader conditions before examining outcomes. Keep a record of misses as well as successful admissions.

2. **Translate the measurements into the public cutoff.** Let $S$ be the scheduled stop time and $\theta$ the timestamp of the first finalized Espresso block by which the proof and all required block bodies are public. A result passes the cutoff exactly when $\theta<S+g$, where $g$ is the grace period. The quantity to rank is therefore $X=\theta-S$. In the normal example, $S$ is 09:00:11 and $\theta$ is 09:00:12, so any $g>1$ second passes. This calculation accounts for when the result lands relative to the boundary. A reader that replays later increases $L$ without changing $X$. [Public availability and cutoff semantics](../../formalization_v10/09_finality_rules_zh_v0_1.md)

3. **Pick a coverage target and validate it.** For $n$ eligible healthy handoffs and a target fraction $p$, choose the smallest supported positive grace value for which at least $\lceil pn\rceil$ handoffs satisfy $X<g$. Equality misses the cutoff. Use the raw public log even for results the current rule rejected. A result still incomplete when the log covers a tested cutoff counts as a miss for that cutoff. Check the chosen value on a later set of handoffs and report both the miss rate and the amount of successor work discarded. With stable Publisher, network, and GFR performance, **mean latency plus a small margin** ($g=\bar L+\epsilon$) is a simple candidate if it achieves the target coverage on later data. A stable mean alone says little about rare delays.

4. **Use regional values when the data supports them.** Apply the same rule separately to each direction, such as A → B and B → A. Direct forwarding can differ by direction, so also check whether the successor had the anchor ready when its window opened. Publish the agreed values in the protocol configuration before the affected sessions, with a common default for pairs with little data. Every GFR reader must derive the same cutoff for the same handoff.

This percentile policy makes the acceptable miss rate explicit. The current v10 sufficient condition, $T_{\rm grace}>T_{\rm pub}+T_E+\Delta_{\rm ts}+\delta_G$, additionally protects **every** timely handoff to an honest Publisher under its stated service and clock bounds. If that commitment is retained, the selected grace must also satisfy the inequality. Choosing a shorter empirical grace changes the commitment and should be documented as a protocol decision. [Publisher timing guarantee](../../formalization_v10/04_publisher_zh_v0_1.md)
