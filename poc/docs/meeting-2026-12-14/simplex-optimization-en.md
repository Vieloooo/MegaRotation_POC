# Optimizing Full and Coded Simplex for 10 ms blocks

MegaETH sequencer rotation · Meetup record · 14 December 2026

## 1. What metrics do we care about?

Suppose A produces 500 blocks and B takes over for the next 500. While A is producing block h, a trader submits a swap. We want to know when A can send block h+1, when the trader can rely on the order of the swap, and how long the market has to wait when A hands over to B.

### 1.1 Same-leader pipeline gap

Let P(h) be the time the leader first sends the signed proposal for block h. For two consecutive blocks from A, measure

> Pipeline gap = P(h+1) − P(h)

A new block’s worth of work arrives every 10 ms. If A takes 15 ms between proposals, each new input waits about 5 ms longer than the previous one. After 100 intervals, the queue alone costs about half a second. Even a protocol that confirms each proposed block quickly can feel slow to users.

### 1.2 Confirmation Spectrum
> Let's dive into the Simplex Consensus to see what P, NC, FC means? 
>

Why does ordinary Simplex take about **3δ** to finalize a block? Let δ be one message delay on a healthy, symmetric network. Assume an honest leader, enough responsive voters, negligible processing and no bandwidth bottleneck. Follow a proposal from time zero.

| Elapsed time | What just happened? | What can a replica conclude? |
|---|---|---|
| 0 | A sends the proposal. | A has chosen an order. |
| δ | Replicas receive and check it, then multicast Notarize votes. | Each voter knows what it signed. |
| 2δ | A quorum of matching votes forms a notarization certificate (NC). Eligible replicas send Finalize votes. | A competing real block cannot win this view. The view may still be skipped. |
| 3δ | A quorum of Finalize votes forms a finalization certificate (FC). | With the required history and data evidence, the committee has decided the block. |

Measure both intervals at the same observer, starting at P(h). **Fast confirmation** is time to a verified NC. For a particular transaction the user also needs a position proof. **Confirmation** is time to regional finalization, which can also come from a decision on a descendant. Neither measures EVM success or global settlement.

In this ideal case a leader can often start the child at 2δ while the parent takes 3δ to finalize. Measuring from input arrival adds the queueing delay. A client also pays for network and proof delivery.

### 1.3 Next-leader proposal gap

Let F(A) be the earliest regional decision covering A’s last real contribution on the selected history. Let P(B) be the instant B actually sends its first legal proposal. On a common clock, measure

> Rotation wait = max(0, P(B) − F(A))

Keep the signed difference and the time between A’s last proposal and B’s first. If B’s first block finalizes A’s last block, the rotation wait can read zero even after a long pause in production.

## 2. What are the bottlenecks in our system?

Follow the same block h through the Full and Coded Simplex controls in our test environment. Both sign a digest. The important difference is **what a replica has to receive and verify before it signs**.

| Stage | Full Simplex | Coded Simplex |
|---|---|---|
| Block Distribution   | A sends a complete copy to each peer. | A encodes the body into 15 shards. Peers echo shards to one another. |
| Notarize | A voter checks and executes the complete body on its local parent state. | A voter verifies its assigned shard and requires a qualified parent. It can vote before decoding the body. |
| Certification and Finalize | The voter needs a verified local chain through the block. | The voter reconstructs from five distinct shards, re-encodes, checks the commitment and executes the block. |
| Send the next proposal | Wait for parent NC and local certification. | Wait for parent NC and local certification. |

### 2.1 Latency and the quorum RTT

Our two-site experiment has one committee. Eight replicas, including A, are at the first site. Seven are at the second. We need 11 votes. Even when all eight local replicas respond, A needs three remote votes.

Local propagation is 2 ms. The header needs 7 ms to reach the other site and a vote needs 8 ms to get back. Sending a smaller header cannot reduce this **15 ms propagation floor at A** for a fresh NC on these links. If A waits for every NC to send the next proposal, the 10 ms target is already out of reach.

### 2.2 Bandwidth and full block delivery

For a body of size S and an effective transfer rate r, one direct delivery takes roughly propagation time plus S/r, plus any queueing. The effective rate depends on how many other transfers share the same uplink.

At 1 Gbit/s, an otherwise idle leader can serialize one 128 KiB copy in about 1.05 ms. Fourteen copies occupy the uplink for at least 14.68 ms. A particular peer may finish sooner, but A cannot sustain this fanout every 10 ms.

Each coded shard is roughly one fifth of the body. Sending the initial 14 shards takes about 14/5 block equivalents. In the Coded control A also echoes its own shard to all 14 peers, bringing its total to about 28/5 before overhead. PoC 1 avoids this extra leader echo. Shard transfers can still queue ahead of votes.

### 2.3 Verification of execution results

A replica can have every byte and still be unable to verify a receipt or a post-state root. It needs the correct parent state, the execution inputs and time to replay the transactions. If voting depends on replay, the leader waits for enough replicas to finish it.

A separate limit remains at the builder. If the state transition itself takes 12 ms of serial work per block, a single builder cannot maintain a 10 ms interval. We must distinguish this cost from the time a transaction spends waiting in the queue.

## 3. Overall summary

### 3.1 Remove execution-state verification from consensus

Use a single block format. The signed header identifies the parent, view and time slot. It commits to the current body and to the cumulative order of transaction bytes. Replicas check signatures on protocol messages, structure, time, history, commitments and resource limits. They leave transaction validity, receipts and EVM state roots out of consensus.

The execution layer must handle every admitted byte sequence deterministically, including malformed or invalid entries. A builder still executes every real block on its chosen parent path before building the next one.

```text
Block h
  ├── Header   → Notarize votes       → NC(h)
  ├── Payload  → STORE / LINK         → AC(h)
  └── Leader A → Execute block h      → State for h+1
```

### 3.2 Rotate the leader less frequently

Give A a term, also called a lease, of 500–1,000 consecutive views. That is about 5–10 seconds if one view succeeds every 10 ms. A view is an attempt. A skipped view produces no block. A real block with an empty list still occupies a time slot. We retain the v11 slot grid and timing slack.

A already has the body it just built. It can update its own state while the network distributes that body. We can prepare B throughout the term instead of making every replica ready to build the next block immediately.

### 3.3 Give the user an earlier, weaker confirmation

A can return the signed header, NC, relevant history and a Merkle proof of a transaction’s position before regional finalization. The claim a client can check is precise.

> If this view contributes a real block, it is this block. If the same term in the same consensus instance finalizes a transaction stream that reaches your position, the transaction there is yours.

That leaves open whether the stream gets that far. A trader still needs execution evidence to know whether a swap succeeded.

### 3.4 Shorten the pipeline gap

**PoC 1** lets the leader continue while the network is still establishing data availability. **PoC 2** lets the next signed header travel while votes for the previous header are still on their way back.

The two changes address different waits. Fewer copies and selective shard relays reduce the bytes sent. Overlap hides part of the remaining transfer time and RTT. Sustained demand must still fit the available bandwidth and execution capacity.

## 4. Core intuitions

### 4.1 What can I vote for if I have only the header?

Suppose A proposes block B1 with three transactions, [a, b, x]. Replica R has received the signed header H1. The body is still on the way. Can R vote?

For a Notarize vote, R checks A’s signature, time slot, parent history and order proofs. These show that the proposed order extends the parent and agrees with R’s prior votes on every shared position. R can verify that with hashes, without the bytes of a, b or x.

| Version | What must R have before voting for B1? |
|---|---|
| Full control | The full body, checked and executed locally. |
| Coded control | The assigned shard, verified against its commitment, and a qualified parent. |
| Both prototypes | The checked header and the required history and proofs. If the window permits it, R can vote with **zero shards**. |

R can now support a particular order. It still cannot tell whether anyone will be able to retrieve that order. We will come back to that question before R votes Finalize.

### 4.2 If A keeps producing, must the next block contain x?

Imagine the trader has H1, a valid NC and a Merkle proof that x is third. Then B1 fails to finalize. A gets the certificate needed to skip the view and tries again. Can A give someone else the third position?

Ordinary notarization only rules out another real block in that view. To keep the promise across retries we number transactions from zero over A’s entire term. **The position belongs to the stream, even when the block boundaries move.**

```text
Position      0    1    2    3
Original    [ a    b    x ]
Retry       [ a ][ b    x    y ]
                        ↑
```

Every header commits to the cumulative length and Merkle root. A voter checks the proposed extension against its actual parent and against the longest prefix it has ever signed in this term. A consistency proof lets it compare prefixes without the full transaction lists. A shorter retry never shrinks the lock. This is **Prefix Retry**.

| What A tries after the skip | What the trader learns |
|---|---|
| [a] followed by [b, x, y] | The retry moved x to another block. It kept position 2. |
| A tries [a] followed by [b, z], with z different from x | The second proposal cannot get a valid NC. It would overwrite position 2. |
| [a] followed by [b], then the term ends | A kept producing, but x never made it into the finalized stream. |

If x is the first outstanding entry, the next nonempty finalized extension in this term must start with x. Otherwise shorter blocks can come first. **The NC protects x if the same instance and term reach its position.** It gives no inclusion deadline or proof that the swap succeeded.

### 4.3 Can R vote Finalize while its copy of B1 is still missing?

Suppose A disappears immediately after R votes. Who can give R the exact body that H1 committed to?

Start with full copies. If five different holders sign that they checked and stored B1, at least one is honest under our four-fault assumption. R can request the body from all five and check what comes back.

With coded delivery, R needs five different shards. Nine signed holdings leave at least five honest holders. There is one more problem. What if A sent nine pieces that do not decode to the order in H1? R also needs evidence linking the encoding to those exact bytes. Together the storage and binding evidence form the **availability certificate (AC)**.

> R can rely on evidence that the correct body is recoverable. The next leader B must actually recover the selected bodies and execute them before it can build on that state.

The distinction matters for time. If honest holders retain and serve data, then after the network stabilizes (GST), a bounded request, transfer and reconstruction give a retrieval bound. GST is unknown. An AC cannot promise delivery within a fixed number of milliseconds of the vote.

Now suppose R has AC2 but no AC1. Finalizing B2 would finalize its parent B1 too. If B1 never became recoverable, B could never compute the state after B2. That is why **every real ancestor needs its own matching AC** before a descendant can finalize.

### 4.4 Does A need NC1 to build B2?

Put yourself in A’s position at 10 ms. You sent H1 at 0 ms and have already executed B1. You know its hash, its transactions, the cumulative stream commitment and the resulting state. The next batch is ready. Votes for B1 are still coming back.

Could you build B2 right now? Yes. What you still lack is proof that enough replicas voted for B1. Does that have to stop you from sending B2 to them?

A plays two roles. Each role signs a different message.

| A’s role | What the signature says |
|---|---|
| Leader signing PROPOSE | “I propose this exact child of B1.” |
| Committee member signing NOTARIZE | “I verified this proposal, including the required proof for B1.” |

**PoC 1 separates ordering from data availability. PoC 2 separates sending a proposal from voting for it.** A can send H2 as leader and sign its own Notarize vote for B2 later as a replica. Let’s follow four blocks through both versions.

## 5. Our optimizations in PoC 1 and PoC 2

### 5.1 PoC 1 · Which parts of block production can run in parallel?

A signs H1, distributes the body and executes B1 locally. Which results does it need to propose B2, and which does it need to finalize B1?

```text
B1 ─┬─ Header      → 11 Notarize votes → NC1
    ├─ Payload     → STORE / LINK      → AC1
    └─ Execute B1  → Updated state

NC1 + state + room in W and byte budget      → Send H2
NC1 + AC1 + qualified ancestry + vote checks → Vote Finalize for B1
```

**What can happen as soon as NC1 arrives?** A can give the trader a conditional position proof. If A has also executed B1 and the windows permit it, it can send H2. Neither step requires every replica to finish downloading B1.

**Who still needs the data?** The holders that provide the evidence do. Here is the work behind a single AC in our 15-replica experiment.

| Data path | PoC 1 Full | PoC 1 Coded |
|---|---|---|
| Distribution | A keeps its copy and sends eight full copies. | A keeps one shard and sends 14 others. Peers relay shards to nine designated witnesses. |
| Checks | A holder checks the body against its data and order commitments. | A holder checks its assigned shard. A LINK witness also reconstructs, re-encodes and checks the committed stream interval. |
| Enough evidence | Five full-copy STORE signatures. | Nine distinct shard STORE signatures and five LINK signatures on the same data statement. |

**When can B1 finalize?** A voter must be resolving this view before its deadline and have signed no dummy vote there. It needs NC and AC for the tip and every real ancestor, plus a dummy certificate (DC) for each skipped view. We call this a qualified history. Eleven matching Finalize votes form the FC. The FC and the qualified history establish regional finality.

### 5.2 How much waiting does W remove?

Start with a nearby committee. From every proposal, suppose execution takes 1 ms, NC takes 4 ms and AC takes 18 ms. A new batch arrives every 10 ms. At 10 ms, A has both the state and NC1. Should A spend another 8 ms waiting for AC1?

**W limits how many blocks can lie between the first missing AC and the candidate, counting both.** When no AC is missing, the count is zero.

| W | What happens at 10 ms? | First three proposal times |
|---|---|---|
| 0 | The parent must be qualified. A obtains the candidate’s AC before formal release. | Timing depends on pre-distribution. |
| 1 | B1 is still missing AC. Adding B2 would cost two positions. A waits. | 0, 18, 36 ms |
| 2 | B1 and B2 fit. AC1 arrives at 18 ms, freeing space for B3 at 20 ms. | 0, 10, 20 ms |

W=2 hides the 18 ms wait in the steady pipeline. It still takes 18 ms to get AC1, and B1 still has to wait for its final votes.

### 5.3 What problem does PoC 1 leave unsolved?

For A to send B2 under PoC 1, three things must be true. A has NC1, has finished executing B1, and can fit B2 within W and the byte budget. Assume throughout that the term, timer, history and slot checks pass.

In the interior of a healthy term with constant delays, enough bandwidth, fixed W ≥ 1 and no other binding limits, the ideal interval is

> Gap = max(target interval, NC delay, execution time, AC delay / W)

For the nearby committee the answer is max(10, 4, 1, 18/2) = 10 ms. Now move the same 15 voters to the two sites in our R2 setup. A stays leader. Only eight votes are local, including its own. It needs at least three remote votes to reach 11.

```text
Site A · 8 replicas                      Site B · 7 replicas
Leader A     ──────── header · 7 ms ──────────→
             ←─────── votes  · 8 ms ───────────
```

Even if the body were free to send and execution were instantaneous, A would have to wait at least 7 + 8 = 15 ms for NC1. Doubling W cannot help. **At 10 ms, the only missing condition for sending H2 is NC1.**

### 5.4 PoC 2 · What exactly changes in the proposal rule?

Allow the leader to send B2 on its own signed, executed B1 while NC1 is in flight. A replica that receives H2 early buffers it, keeps the original receipt time and leaves the timer running. It can vote only after verifying NC1 locally. The same rule applies to A.

The proposal window **K** limits how many signed headers, including the new one, can lie beyond the last contiguous notarized prefix at A. K=1 gives the PoC 1 rule. K=2 permits one additional header. Each block keeps its own vote and certificate.

```text
Leader may send child
  PoC 1    executed(parent) AND budget AND NC(parent)
  PoC 2    executed(parent) AND budget AND
               (NC(parent) OR one_pending_parent)

Every replica may vote for child
  Both     local_NC(parent) AND all_vote_checks_pass
```

The exception requires K=2. The pending parent must be A’s own valid signed proposal in this term. Its predecessor must already have an NC or be the qualified base. A must have proofs for all gaps. A cannot speculate across a term boundary.

Try to send H3 while NC1 is still missing. That would put three proposals beyond the certified prefix. K=2 refuses it. In the implementation, child execution and storage attestations also wait for local admission, so A cannot have executed B2 yet.

> The new permission is to send H2. A still cannot vote for B2 without NC1, and no replica can finalize a chain with missing data evidence.

### 5.5 Put the two pipelines on the same clock

Take four blocks in the middle of A’s term. Set W=2 and target 10 ms between sends. Suppose A sees each NC 15 ms after its header and each AC 18 ms after its header. Execution takes 1 ms once the parent checks pass. These are assumptions for the example. Section 6 gives the measurements.

H marks a header send. A looks for NC and AC in parallel. The markers show when each certificate arrives on the same time scale.

**PoC 1 · K=1.** A finishes executing B1 at 1 ms. The next batch arrives at 10 ms. A waits for NC1 at 15 ms, then sends H2. AC1 arrives at 18 ms. The same wait repeats before H3 and H4.

```text
ms     0    5    10   15   20   25   30   35   40   45   50   55   60   65
B1     H──────────────NC─AC
B2                    H──────────────NC─AC
B3                                   H──────────────NC─AC
B4                                                  H──────────────NC─AC
```

**PoC 2 · K=2.** At 10 ms A sends H2. At 15 ms A receives NC1, votes for B2 and starts executing B2. Execution finishes at 16 ms. AC1 arrives at 18 ms. By 20 ms the leader can send H3, even though NC2 will only arrive at 25 ms.

```text
ms     0    5    10   15   20   25   30   35   40   45   50   55   60   65
B1     H──────────────NC─AC
B2               H──────────────NC─AC
B3                         H──────────────NC─AC
B4                                   H──────────────NC─AC
```

| Block | PoC 1 send | NC | AC | PoC 2 send | NC | AC |
|---|---:|---:|---:|---:|---:|---:|
| B1 | 0 | 15 | 18 | 0 | 15 | 18 |
| B2 | 15 | 30 | 33 | 10 | 25 | 28 |
| B3 | 30 | 45 | 48 | 20 | 35 | 38 |
| B4 | 45 | 60 | 63 | 30 | 45 | 48 |

Read across B2. It takes 30 − 15 = 15 ms to notarize in PoC 1 and 25 − 10 = 15 ms in PoC 2. Now read down the send columns. The interval drops from 15 ms to 10 ms.

**A block can take 15 ms to notarize while a new block goes out every 10 ms.** But why can NC2 really arrive at 25 ms if all voters still wait for NC1? To answer that, we have to follow the votes at both sites.

### 5.6 If every voter still waits, where do we save 5 ms?

Keep A as the only leader. Site B is the remote group of seven voters. We are still inside A’s term. Assume direct vote multicast, 2 ms local propagation and no serialization or queueing.

**Block 1. Who gets NC1 first?**

| Time | Site A · eight voters | Site B · seven voters |
|---|---|---|
| 0 ms | A sends H1 and its vote. | |
| 2 ms | A’s local peers receive H1 and vote. | |
| 7 ms | | H1 arrives. Remote voters vote immediately. |
| 9 ms | | Enough votes arrive to assemble NC1. |
| 15 ms | A has enough votes for NC1. | |

How can a remote voter be 6 ms ahead of A? A local peer votes at 2 ms and its vote reaches Site B at 2 + 7 = 9 ms. A Site B peer votes at 7 ms and its vote reaches its neighbors at 7 + 2 = 9 ms. A itself has to wait for replies on the 7 + 8 ms route.

**Block 2. Follow the early proposal in PoC 2.**

| Time | Site A | Site B |
|---|---|---|
| 10 ms | A sends H2. A cannot vote for it yet. | Voters already have NC1. |
| 12 ms | Local peers receive H2 and buffer it. | |
| 15 ms | NC1 arrives. A and its local peers vote for B2. | |
| 17 ms | | H2 arrives. Voters already have the parent proof and vote immediately. |
| 20 ms | A can send H3. It still cannot vote for B3. | |
| 22 ms | | Votes from Site A arrive. Site B assembles NC2. |
| 25 ms | Votes from Site B arrive. A assembles NC2. | |

In PoC 1, H2 would leave at 15 ms, reach Site B at 22 ms and bring the votes back at 30 ms. In PoC 2 it reaches those same voters at 17 ms. They needed NC1 to vote, and they had it as early as 9 ms.

> At A, the interval between NC1 and NC2 is 25 − 15 = 10 ms. The latency of NC2 from H2 is 25 − 10 = 15 ms.

There is a cost. The remote site now waits 22 − 10 = 12 ms from H2 to NC2, up from 9 ms for H1. And if only A collected votes and forwarded NC1, Site B would learn NC1 at 22 ms. That would use up the entire 5 ms gain.

### 5.7 Why do we need both K and W?

K limits how far proposals can run ahead of notarization. W limits how far they can run ahead of availability. A block may have AC before NC or NC before AC. Count both independently along the same proposed path at A.

On that path, hP counts real proposals including the candidate. hN and hA count how many consecutive real blocks from the start have NC and AC, respectively. An early AC can put hA ahead of hN. hF counts the finalized prefix.

> K used = hP − hN ≤ K.     W used = hP − hA ≤ W.

Take K=2 and W=3. Suppose A has just sent H6.

```text
                 B1    B2    B3    B4    B5    B6
Proposed          ✓     ✓     ✓     ✓     ✓     ✓
Notarized         ✓     ✓     ✓     ✓     ·     ·
Available         ✓     ✓     ✓     ·     ·     ·
Finalized         ✓     ✓     ·     ·     ·     ·
```

Here hP=6, hN=4, hA=3 and hF=2. K is full (6 − 4 = 2) and W is full (6 − 3 = 3). What has to happen before A can send H7?

- If only NC5 arrives, the proposal window has room. Adding B7 would still charge B4 through B7 against W. Four blocks exceed W=3.
- If only AC4 arrives, the data window has room. B5, B6 and B7 would still be ahead of the NC prefix. Three headers exceed K=2.
- Once both arrive, A can send H7 after executing B6 and passing the other checks. Execution of B6 itself needs local NC5. A need not wait for NC6 or AC5.

### 5.8 What if A already sent H2 and NC1 never forms?

If no one can form NC1, no honest replica can vote for B2. Its bytes may arrive, but B2 stays pending. This implementation also withholds fresh STORE and LINK signatures for B2 until the parent check passes. AC1 alone cannot unlock B2.

Suppose B1 contains [a] and B2 contains [b]. A voted for B1 and has only proposed B2. Its voter record `longest` holds [a], while its leader record `offered` holds [a, b]. An honest A retains b on retry. The leader’s signature alone gives b no quorum-backed confirmation.

The timer for the first unresolved view keeps running. To abandon both views A needs DC1 and DC2, then it retries on a qualified base. Section 7 examines the complementary failure where both NCs arrive but the first body is withheld.

## 6. Our evaluation results

We measured the two prototypes on Commonware’s simulated network. Full and Coded are matched controls in the same adapter. The native Simplex engine is unchanged. A control voter needs local verified data for finalization. In the prototypes a voter can rely on an AC. This difference matters when interpreting finality times.

One committee had 15 equal voters and an 11-vote quorum. We offered one 128 KiB input every 10 ms, with 1 Gbit/s per node, 0.25 ms modeled execution per block, zero extra codec delay and seed 42. A was replica 0. R1 has one site. R2 has the 8+7 split. All times are virtual milliseconds.

### 6.1 Same-leader pipeline gap

Compare the same 16-input workload in both layouts. Each entry is the average of 15 consecutive proposal intervals.

| Layout and delivery | Baseline | PoC 1 | PoC 2 |
|---|---:|---:|---:|
| R1 Full | 19.03 | 10.00 | 10.00 |
| R1 Coded | 10.01 | 10.00 | 10.00 |
| R2 Full | 30.03 | 15.10 | 10.00 |
| R2 Coded | 21.01 | 15.09 | 10.00 |

In R1 both prototypes already have NC before the next input. In R2 PoC 1 closes most of the gap between Full and Coded. PoC 2 reaches the offered rate of 100 blocks/s with both. We did not measure the maximum rate.

**Did the actual votes follow the timeline in section 5?** Look at the beginning of the separate 500-input R2 coded runs. Times below are measured from A’s first proposal.

| Event at A | PoC 1 | PoC 2 |
|---|---:|---:|
| Send header 2 | 15.054 ms | 10.000 ms |
| Receive NC1 and vote for block 2 | 15.054 ms | 15.054 ms |
| Finish executing block 2 | 15.304 ms | 15.304 ms |
| Send header 3 | 30.126 ms | 20.000 ms |
| Receive NC2 | 30.126 ms | 25.072 ms |

In PoC 2 the second header was in flight for 5.054 ms before A could vote on it. Across the run, A sent 498 children before seeing their parent NC. The mean interval between regional decisions at A was 10.02 ms as well.

### 6.2 Fast confirmation and regional finalization

Now keep A for 500 inputs in R2. The two prototypes use W=2, tapering to 1 at the final view. The long PoC 2 run uses Coded. We have no 500-input PoC 2 Full run. The first three measurements are means at A from proposal release or between releases. The p95 columns start when an input becomes available to the builder.

| R2 · 500 inputs | Gap | To NC | To final | Input to NC p95 | Input to final p95 |
|---|---:|---:|---:|---:|---:|
| Full control | 30.07 | 30.07 | 32.08 | 9,543.81 | 9,545.82 |
| Coded control | 21.05 | 21.05 | 23.30 | 5,258.08 | 5,260.33 |
| PoC 1 Full | 15.14 | 15.14 | 25.55 | 2,449.79 | 2,460.20 |
| PoC 1 Coded | 15.14 | 15.13 | 23.79 | 2,444.92 | 2,453.58 |
| PoC 2 Coded | 10.02 | 15.13 | 23.79 | 15.16 | 23.83 |

**How much faster is a single proposed block?** Against the Coded control, PoC 2 shortened time to NC by 28%. Regional finalization took 0.49 ms longer. PoC 1 already captured almost all the improvement in NC latency at A. The remote observer can pay a price for overlap. Replica 1’s proposal-to-NC time increased from 9.13 ms in PoC 1 Coded to 13.77 ms in PoC 2 Coded.

**How much less time does an input spend waiting?** The gap fell 52% versus the Coded control. At 10 ms per input, PoC 1 Coded added about 5 ms of queueing per block. PoC 2 sent inputs 1–499 on time. The last interval was 19.80 ms because header 500 waited for AC499. This explains why p95 from input to decision fell from 2,453.58 to 23.83 ms between prototypes even though each proposal took about 24 ms to finalize. The figures exclude client RPC and client proof verification.

By input 500 the wait just to send a proposal was 10.016 s for Full, 5.514 s for Coded, 2.563 s for PoC 1 Coded and 0.010 s for PoC 2 Coded. The trace measures queueing here. It cannot diagnose EVM verification cost.

### 6.3 Next-leader proposal gap

**Unmeasured.** No run started B. In the long PoC 2 trace, replica 1 had executed the tip 9.77 ms before A observed its final decision. The other six remote replicas recorded no execution. In the matched Coded control, all seven recorded execution through the tip. These observations show why the identity of B matters. They cannot establish a handoff time.

### 6.4 Ablation study

## 7. Security analysis and the trade-offs we make

### 7.1 Can two users receive incompatible certified orders?

Assume authenticated messages, binding commitments, at most four static Byzantine faults among 15 equal voters, and honest voters that retain their signing history. Two 11-vote quorums overlap in at least 11 + 11 − 15 = 7 voters. At least three of them are honest.

In one view, an honest voter signs at most one real proposal for notarization. Across views in the same term, it locks the stream domain and keeps the longest prefix it has ever signed. A shorter retry cannot replace that lock. In the example [a, b, x] → [a] → [a, b, z], the last proposal extends its parent, but it conflicts with the retained lock. The honest intersection prevents it from getting a competing NC.

This depends on keeping the lock across crashes. The fixture stores leaf hashes in memory and uses one opaque item per block. The multi-transaction example illustrates the general protocol. The tests do not establish durable restart safety or general Byzantine liveness.

### 7.2 What if A withholds a body after it gets an NC?

Consider two blocks with W=2. A withholds body 1 and distributes body 2 normally.

| Evidence | Block 1 | Block 2 |
|---|---|---|
| Notarized | Yes | Yes |
| Its own data available | No | Yes |
| Eligible for Finalize | No | No, because AC1 is missing |

The oldest unresolved view keeps its timer even if later headers arrive. A voter may notarize and later vote dummy. It cannot vote both dummy and Finalize for the same view. Therefore an NC and a DC can coexist. An FC and a DC cannot. A DC permits omission. If data later arrives, a qualified descendant can still decide the original real block on a compatible history.

In the 4 KiB R2 withholding test, the timeout was 60 ms. The first DC appeared around 67 ms, the second around 135 ms. Neither original block finalized. A retried the same positions in view 3 and later views. One timeout could not discard both proposals.

### 7.3 What do we pay in the bad case?

- **Long leader terms.** A faulty leader can consume many views in a row. Each omitted view needs its own DC. A nominal five-second term can be truncated or fail to deliver the expected blocks.
- **Work that may be discarded.** K limits signed headers beyond the last continuous NC prefix. W limits exposure to unavailable data. Larger windows can increase repair and replay costs. Neither caps all unfinalized work.
- **Invalid transactions and false receipts.** Keep size and work limits. Replay invalid entries deterministically. A false receipt needs a separate signed claim and evidence against its original inputs. A valid revert or a timeout alone proves no offense. The PoCs implement no slashing.

## 8. What changes for sequencer rotation, Force and RESUME?

### 8.1 Can B actually build the next block?

Suppose A produces blocks 1–500 and B must produce block 501. B may already have the 500 headers and all the ACs. Those certificates tell B where recoverable data exists. They do not give B the account balances, nonces and pool prices after block 500.

B needs the bodies and execution inputs for every selected real block since its last matching state. It must execute them in order. If B falls behind by even 1 ms of serial work per 10 ms arrival, a 500-block term can leave roughly 500 ms of work still to do.

**Make the next leader an explicit delivery target.** Stream bodies to B while A is active. Track the last contiguous state B has actually computed. Near the boundary, prioritize B’s first missing input, reduce W or send a direct copy. A slow B should not be able to veto A’s regional decisions.

For the same committee and consensus instance, B must start from a qualified history through A’s term and have authority, executed state and a legal slot. B can propose on that history before A’s tip has its own FC. Requiring that direct FC could deadlock when B’s descendant is what first finalizes A’s tip.

### 8.2 Which state should B keep when authority changes?

Let G be the publicly accepted log and D the history derived independently from finalized L1 inputs and available data. Under the proposed public rules, only a finalized Espresso publication event can append a regional result to G. It needs the selected anchor, decision evidence, ancestry and actual bodies before the deadlines. A regional AC alone cannot advance G.

| Event | Which prefix survives? | What must B do? |
|---|---|---|
| Regular handoff | G stays intact. The last accepted real block, or the starting anchor if none was accepted, determines the next base. | Use only the matching prepared state. A new term starts a fresh stream. Unadopted position promises expire. |
| Force | A public production or publication stall may prompt a control. At activation the target must still be the current branch, with the public status NEXT (assigned) or PENDING (awaiting a plan). Preserve G and close that branch, including prepared successors. | Start from the head of G just before activation. Recheck any work done since the request. Force cannot restart a halted system. |
| RESUME | At the exact finalized L1 control position, take the historical cut of D. Atomically align G to that cut. This can replace a suffix of G. D itself does not rewind. | Wait for missing cut data. Discard incompatible state. RESUME can act from a halt, but an expired new schedule leaves the restored log halted. |

If G ends at block 497 when Force is requested and reaches 499 before activation, B starts from 499. A cached block 500 with only regional evidence does not change the anchor. For RESUME the reference is the exact L1 block, transaction and log of the control. A newer D head cannot replace that historical cut.

### 8.3 What would count as a successful handoff?

Run A and B in the same experiment. Compare B inside and outside the reconstruction group, then stream data directly to B. Record state readiness, authorization, slot availability, first legal send, skipped slots and any difference between A’s regional tip and the public anchor. Report missing A output and a B that never becomes ready separately.

For regular rotation, Force and RESUME, also record when the first successor result enters G. A local timeout cannot authorize a public switch. The two prototypes did not test these transitions or the mapping from this single block format to the derived execution history.

## 9. Future optimizations

### 9.1 Can we make the AC cheaper?

Why do we ask for both d + f shard acknowledgements and f + 1 LINK witnesses? Could we keep the first and drop the second?

**First ask what survives if f holders disappear.** With recovery threshold d=5 and f=4, nine different STORE signers leave at least five honest holders of distinct shards. The holders must retain and serve them. This proves enough pieces will remain under the storage assumptions.

**Now ask what those pieces reconstruct.** A malicious leader can alter a parity shard before committing to the 15 shards. A Merkle proof can still verify for each index. That only proves membership in the committed set. It does not prove that the pieces follow one Reed–Solomon encoding.

A LINK witness decodes the body, re-encodes it, checks the data commitment and verifies that the body opens the exact interval of the ordered stream. Five distinct LINK signers ensure at least one honest witness did this work. The same people may sign both statements. We need both facts before final voting. We can collect the evidence in parallel.

**Is a new cryptographic primitive worth building?** In the 500-block run, PoC 1 Coded used about 0.39 MB of leader traffic per block versus 1.07 MB for PoC 1 Full. Across the committee the totals went the other way, 3.57 MB versus 1.11 MB. This is a reason to study witness traffic. The totals do not isolate the cost of LINK alone.

Verifiable information dispersal (VID) could let each holder check the encoding relation locally. We still need a proof that the encoded bytes match the stream commitment. Benchmark the complete replacement against STORE plus LINK, including proof generation, verification, bytes on congested links, time to AC and B’s recovery time. Actual cryptographic CPU cost was outside the virtual clock. Neither prototype implemented VID.

### 9.2 Can we transfer the optimizations to Kudzu?

Try prefetching for B and prioritizing control messages first. These changes can leave Kudzu’s voting rules intact.

Kudzu v2 lets a voter support multiple Notar subjects under its second-look rules. Our Simplex proof that at most one real proposal per view can obtain an NC does not carry over. With 15 voters, f=4 and fast-path parameter p=1, a fast decision needs 14 First votes and a complete block. Completeness requires a Notar certificate, a checked payload recoverable from six valid distinct fragments, and complete ancestry.

One experiment would encode a small consensus payload containing the header and AC, and distribute the large body separately. Verify that the extra AC wait does not erase the fast-path gain. Changing what counts as a complete block, what a First vote means, or when a child can be voted on requires a new safety and progress argument.

[Simplex](https://simplex.blog/protocol/) · [Kudzu v2 §4](https://arxiv.org/html/2505.08771v2#S4) · [Semi-AVID-PR](https://arxiv.org/abs/2111.12323) · [OS-1 design](../../../formalization_v11/confirmation/06_optimized_simplex_en.md) · [K and RTT](../../../formalization_v11/confirmation/07_rtt_en.md) · [16-input data](../../simplex_variant/results/matched/summary.csv) · [500-input data](../../simplex_variant/results/lease/summary.csv)

PoC 2 code c63878a. Git revision bcd713e contains `LOOKAHEAD_RESULTS.md` and `lookahead_results/records.jsonl.gz` under `poc/simplex_variant/`. Five short K=1 controls reproduced all existing fields of the archived results.
