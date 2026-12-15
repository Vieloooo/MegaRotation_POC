# Choosing a grace period for a smooth regional handoff


## TL;DR

$T_{\mathrm{Grace}}$ should be neither too long nor too short. Ideally, we should choose the **the shortest grace period that lets a chosen fraction of healthy handoffs keep the predecessor’s final block almost surely**. Measure the time from delivery of the complete result for that block to a Publisher until the global chain accepts it. Use the Espresso timestamp from each of those handoffs to determine how much grace the protocol actually needed. P90 is a reasonable target if a cutoff miss in roughly one in ten eligible handoffs is acceptable.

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
    - With probability $1-p$, $t_G(\bar h) - t_L(\bar h) \approx \text{delivery time} + \text{finalization time on } G$, parametered by $T_{grace}$. 
  - **A shorter grace period, with $T_{\mathrm{Grace}}=0$ as the extreme case.**
    - If the cross-region network delay, the Publisher, and Espresso are stable, $t_P(h) - t_L(h)$ has low variance for most heights $h$.
      - The outgoing leader produces a few blocks that never enter $G$. Let $h' < h_{\max}$ be the predicted height of the last block that will enter $G$.  we can predict a $ h'$ is choosen at prob. p. Higher p means less jitter.  So the gap is 
        - W.p. p, $t_P(h') - t_L(h') \approx \text{network delivery time}$.
        - W.p. 1 - p, $t_G(\bar h) - t_L(\bar h)$.


Across these two cases, the goal is to choose $T_{\mathrm{Grace}}$ to minimize the expected handoff gap in an ideal rotation.

## How to determine the grace period

Learn the distribution of $t_G - t_L$, and choose a grace period (T grace affect both ) to min  
$$
p (t_P(h_{\max}) - t_L(h_{\max})) + (1-p)(t_G(\bar h) - t_L(\bar h)) 
$$

Intuitively, a $\sim 10s$ $T_{grace}$ looks fine. 
Given 
- It takes the publisher 1-2 to Espresso 
- A P99 Espressso block finalized in a few seconds with avg of 0.6s. 
- A few second for the global drifts and the delivery  time from G to the next leader.  

With a longer $T_{grace}$
- $p \to 1$. 
- $t_G - t_L$ increases linear with $T_{grace}$, if the espresso timestamp has a bound drift. 

