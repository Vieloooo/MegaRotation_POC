# How early can a user rely on order in OS-1?

2026-12-14 · [中文](07_rtt_zh.md) · [OS-1](06_optimized_simplex_en.md) · [Finite checks](../../poc/simplex_variant/verification/rtt_checks.py) · [Output](../../poc/simplex_variant/verification/rtt_results.txt)

**For a newly chosen order, the proposer in our 8+7 layout needs at least 15 ms to collect transferable N votes excluding a conflicting NC. A replica across the link can have 11 signatures on the same header at 9 ms. Consecutive headers can be 10 ms apart under an additional proposer rule.** These model timings answer different questions.

I would keep the 11-vote protocol, serve proofs from both sites, then test one extra signed header in flight. A weaker receipt helps if we can reach a suitably placed ninth signer early. The present 8+7 layout cannot do that at either leader on its fixed links.

## 1. Fix the question and the adversary

Use the single ordered log and consecutive 500 or 1,000-view leases of [OS-1 §§1–4](06_optimized_simplex_en.md). One committee has 15 authenticated equal voters, at most 4 static Byzantine faults anywhere, and the experiment's **q = 11** for notarization (NC), dummy (DC) and finalization (FC). All messages may be delayed before synchrony. A lease has one scheduled proposer, possibly faulty. There is no extra trust in the proposer or in its site. The 5-member profile in §3 illustrates another committee size. The two sites here are inside one committee.

A signed header binds the history, view, time slot, lease domain, data commitment and cumulative ordered endpoint. Voters check these commitments and history without executing the transactions. Honest builders execute the entire selected real parent path before building. A decision needs an FC on a qualified history, including NC and matching availability and data-link evidence (AC) for **every** real ancestor and DC for each skipped view. N, D and F denote individual votes. An honest replica may sign N and later D at the same view. It cannot sign both D and F there.

Measure from the instant the leader fixes a fresh, previously unknown order and sends its header. For client latency add waiting for the cut, ingress, queueing, proof delivery and verification. For a transaction, the client must also verify the opening at the claimed index. A receiving replica's NC time alone only measures one component.

| Question | Observable | What can make it smaller |
|---|---|---|
| How quickly can the builder keep issuing? | Consecutive signed header releases | Overlap different views, execution and data transfer |
| Can another real block win this view? Can another byte string take this position? | An exclusion proof at the user's observer | Direct vote delivery, suitable signer placement, earlier binding |
| Can the view still be skipped? | Enough F votes to rule out DC | Earlier qualification of the whole path |
| Has the region decided it? | Verified qualified path and FC, possibly for a descendant | Reduce time to NC, AC and final votes |
| Can the next builder act? | Matching state, authorization, selected history and a legal slot | Stream data and execute during the preceding lease |

The [Simplex protocol](https://simplex.blog/protocol/) separates notarization, dummy votes and finalization. The lease locks, availability checks and signed subjects used below are OS-1 rules. In particular the conditional **position** guarantee depends on Prefix Retry.

## 2. Where the round trip enters

Let $d(i,j)$ be a fixed one-way propagation time, with $d(i,i)=0$. A fresh proposal originates at $L$ and observer $o$ collects matching votes directly. With zero work and no queues, the first possible observation of $m$ replies, among eligible senders $S$, is

$$
T_m(o)=\operatorname{kth}_{m,i\in S}\bigl[d(L,i)+d(i,o)\bigr].
$$

This formula assumes every signer first learns the choice from L and responds immediately. Missing votes have infinite delay. Add any local gates before the reply and wait for the header and opening as well. For a transferable proof the two causal legs need not end at L. A synchrony bound $\Delta$ is an upper bound and supplies no universal lower bound in milliseconds.

In R2 there are eight voters at A and seven at B. Local propagation takes 2 ms, A→B takes 7 ms, B→A takes 8 ms. L is at A. At L there is one vote at 0, seven more by 4 and seven at 15. A B-side voting observer has the leader's vote and its own by 7, then enough other votes by 9 via either $2+7$ or $7+2$. Compare the **same B observer** waiting for L to relay an assembled NC. That would take at least $15+7=22$ ms. Sending the B proof back to L would take at least $9+8=17$ ms. With B as leader, direct collection at A takes 10 ms and relay takes at least 23 ms.

### Rechecking the archived OS-1 runs

Times are virtual ms from header release. The table gives means and a separate p95. The peer is the other one of nodes 0 and 1. Every row uses 128 KiB, 1 Gbit/s, 0.25 ms modeled execution, 10 ms input cadence and W=2. The 500-block runs use seed 42 and leader 0. The reverse direction uses 16 blocks, seed 73 and leader 1. These comparisons use the same block at two observers within each run.

| Site and mode | Blocks | Leader NC | Peer NC | Peer NC p95 | Leader decision | Peer decision |
|---|---:|---:|---:|---:|---:|---:|
| R1 coded | 500 | 4.13 | 4.13 | 4.16 | 13.84 | 13.84 |
| R1 full | 500 | 4.13 | 4.13 | 4.16 | 14.55 | 14.55 |
| R2 A→B coded | 500 | 15.13 | 9.13 | 9.16 | 23.79 | 26.78 |
| R2 A→B full | 500 | 15.14 | 9.14 | 9.17 | 25.55 | 22.15 |
| R2 B→A coded | 16 | 15.09 | 10.09 | 10.12 | 23.75 | 27.75 |
| R2 B→A full | 16 | 15.10 | 10.10 | 10.13 | 25.51 | 23.11 |

For every selected R2 block, the recorded leader NC time plus one forwarding leg exceeds the recorded peer NC time by **13 ms**. This compares against hypothetical forwarding from that recorded instant. The existing simulation already multicasts votes. There is no measured additional 13 ms speedup over its existing peer path. No external client RPC was timed. The remote observer can see NC earlier and still decide later, as in the coded row.

**Practical change.** Give a nearby proof service at each site the header, position opening and locally assembled proof as soon as available. A client verifies signatures, signer identities, instance, history and opening independently. For a B-side user, subscribe there. For an A-side user, sending a request to B and back may lose the advantage. Measure submission-to-proof at the actual consuming process. For example, if a B-side client first sends the transaction to A over the same link, add 8 ms before any cut or proposal. The ideal 9 ms B observation would then be at least 17 ms after submission.

## 3. A smaller proof that still rules out a conflicting decision

For every positive claim about $x$ at absolute index $t$, verify the signed proposal, public context, digest and opening. Fix the same cid and lease. Each honest N signer pins exactly one stream domain and retains its longest signed endpoint across retries, hidden votes, dummy certificates and restart. For each honest voter separately, all endpoints it signs in that lease are pairwise prefix-comparable. Signers are counted once per proof.

Let $R$ contain $m$ distinct N signers. A conflicting q-vote real certificate has at least $m+q-n$ signers in common with R. At least one is honest if

$$
m\ge n+f-q+1.
$$

For the experiment this gives **9**. The same-view exclusion follows from one N subject per view. Across different views, the retained prefix lock gives

$$
|S_{\mathrm{decided,lease}}|>t\quad\Longrightarrow\quad S_{\mathrm{decided,lease}}[t]=x.
$$

A different claimed base within that lease cannot evade the lock. View v, time slot k and absolute stream index t are distinct. If a view is skipped, this proof alone does not reserve its proposed slot for x. A shorter stream can stop before $t$. The transaction can miss its slot, never execute or fail. A valid receipt can survive a re-cut as a statement about the bytes at $t$. It promises no deadline, specific block boundary, successful trade or protection after a change of lease or cid.

**Eight is insufficient.** Number the voters so 0–7 are local, with faulty leader 0 and faults 0–3. All eight sign X. The four faulty voters and voters 8–14 can sign Y at the same view, forming 11. With Y's data and path qualified those 11 can finalize Y. Honest signers 4–7 can be delayed until afterward. The local X observation is compatible with both outcomes. An eventual conflicting NC would expose at least four double signers given the signed evidence. Accountability provides no prevention here. This also explains the 15 ms leader-side floor for an exclusion proof based on fresh N votes on these links.

**Two arbitrary nines can disagree.** Take X signers 0–8 and Y signers 0–3 plus 9–13. Only the four faults overlap. Now neither conflicting position can be reached by any decision in the same lease. Both conditional statements can hold vacuously. To have arbitrary receipts agree with each other, require $2u>n+f$, hence $u=10$.

### Get mutual consistency with nine signatures

Fix **one public pool P of 13 voters** for the whole (cid, lease), independent of the disputed base and fixed before voting. A client accepts nine matching N signatures from P, or an ordinary 11-signature NC from anywhere. Every voter still signs and sends the ordinary protocol messages.

* Two pool receipts overlap in at least $9+9-13=5$ signers. At least one is honest.
* A pool receipt and any NC overlap in at least $9+11-15=5$. The same proof covers hidden NCs.
* Any set of 11 responders contains at least nine members of P. Four silent pool members still leave nine. This gives no deadline and assumes responders sign the same admissible proposal.
* At $m=n+f-q+1$, the largest pool justified by N signer-set intersection alone for unrestricted m-subsets has size $p=2m-f-1=m+n-q$. It gives $2m-p=f+1$ and $p+q-n=m$.

| n, f, q | Exclude conflicting NC | Mutual consistency from any signers | Mutually consistent fixed pool |
|---|---:|---:|---:|
| 5, 1, 4 | 3 | 4 | 3 of 4 |
| 15, 4, 11 | 9 | 10 | 9 of 13 |
| 15, 4, 10 | 10 | 10 | 10 of 15 |

The last row is the alternative descriptor default of OS-1. Keep these profiles separate. Clients must agree on the receipt rule. Mixing arbitrary ten-vote receipts with nine-of-thirteen can conflict. Add voter 14 to the Y example above. X still has nine in pool 0–12 and Y has ten unrestricted. A different pool per user or per view also breaks the argument. Use the full NC as fallback. An opaque aggregate may require this fallback if individual signatures are unavailable.

A position-only optimization can also collect distinct signers across retries. Verify every N against its own header and a separate opening of the **same** $(\mathcal D,t,x)$. Require at least nine distinct N signers in the union to exclude a conflicting NC reaching t. For mutual consistency, require nine in the fixed pool or ten under the separate unrestricted policy. This does not produce a same-view receipt or an NC. Multiple proofs and deduplication cost more.

### What can the user rely on?

| Evidence under q=11 | Claim |
|---|---|
| Leader signature and opening | An attributable offer as soon as the message arrives. The proposer can equivocate |
| 5 matching N votes | At least one honest admission and durable position lock. A conflicting NC remains possible |
| 8 matching N votes | At least four honest locks. A conflicting same-view NC would require all four faults to double-sign |
| 9 arbitrary N votes | Excludes a conflicting NC. Another weak receipt may conflict |
| 9 N votes in the fixed 13, or separately an all-clients policy of 10 arbitrary N votes | Mutual consistency within the chosen policy and conditional position safety |
| 11 N votes | Ordinary NC. Can support an admissible child. A DC can still coexist |
| Qualified target and 9 matching F votes | DC would intersect an honest F signer. Every regional decision through this view or later must include the target. Progress can stall |
| Qualified history and 11 matching F votes | Regional Finalization covering that history |

Only ordinary consensus evidence can move the consensus state. Even a unanimous N set alone cannot rule out D under OS-1. [Kudzu v2 §4](https://arxiv.org/html/2505.08771v2#S4) uses a separate First-vote and recovery protocol to enable fast finalization. At $n=15,f=4,p=1$, its fast path needs 14 First votes plus the required complete data. Even that first quorum requires a remote response at L in R2. Importing only its high threshold would leave the N/D counterexample intact.

## 4. Which layout makes the weaker proof faster?

For this example, fix the pool deterministically before the lease using the thirteen lowest baseline round trips to the scheduled leader, with ties broken by public identity. Changes of pool are only permitted at a lease boundary. The table gives propagation-only ms **at the leader** in a healthy first view. Site M is hypothetical, at 4 ms one way from each end, 2 ms internally. A→B and B→A stay 7 and 8 ms. A pair is the A-led then B-led time.

| Voters A+B+M | 9 in fixed 13 | Any 10 | Full 11 | Worst 9 in fixed 13 with four silent nonleaders |
|---|---:|---:|---:|---:|
| 8+7+0 | 15 / 15 | 15 / 15 | 15 / 15 | 15 / 15 |
| 9+6+0 | **4** / 15 | 15 / 15 | 15 / 15 | 15 / 15 |
| 10+5+0 | 4 / 15 | 4 / 15 | 15 / 15 | 15 / 15 |
| 6+6+3 | **8 / 8** | 15 / 15 | 15 / 15 | 15 / 15 |
| 5+5+5 | 8 / 8 | 8 / 8 | 15 / 15 | 15 / 15 |

At 6+6+3 each leader can reach six local and three intermediate voters before it hears from the other end. There is no RTT improvement for the full NC. Four slow or unavailable voters can remove the receipt advantage while quorum safety remains intact. A site-wide failure involving more than four identities exceeds the fault budget. Changing placement changes correlated failure risk. A CEX-side observer with good links is cheaper to try first.

These first-view projections cannot be multiplied by the pipeline gains below. If a leader is waiting for the previous NC for 5 ms, a local voter may also be waiting. The relevant time then starts with the actual vote release.

## 5. Pipeline the proposal, keep the parent proof at every vote

The existing [OS-1 proposer](../../poc/simplex_variant/src/protocol.rs#L676) waits for its own parent NC. Increasing W alone cannot remove that dependency. The following is a proposed change to [OS-1 §4.1](06_optimized_simplex_en.md), with its own versioned descriptor. The archived code has no K switch.

**K** bounds the number of consecutive signed real headers including the new one beyond the last **contiguous** tentative prefix at the proposer. Use K=1 for current issuance and K=2 for one extra header. This K is distinct from the byte sum $K_j$ of OS-1. **W** counts from the first missing AC through the new block inclusive, zero if all ACs are present. Withholding the first AC charges all later positions even if their individual ACs arrive.

1. Allow a leader to sign and multicast the next header while its immediate predecessor still lacks NC locally. Require a qualified lease base, an otherwise fully justified tentative prefix, a contiguous sequence of its own signed, executed, same-lease predecessors, and all original history, placement, time and append checks. Only the missing NCs for that bounded suffix are deferred. No speculative skip or lease crossing. Persist every signed offer, endpoint, suffix byte and retry duty before release. K, W, aggregate bytes and distance from the oldest unresolved view must all fit.
2. The proposal signature is separate from an N vote. On first authenticated receipt save the original time. Buffer a bounded amount of pending work. Allow prefetch and dispersal on the exact committed data statement. Recheck buffered proposals on new evidence. An honest replica **including the leader** signs N only after verifying its own full matching tentative history through the parent, including every NC and DC, and all original vote-time guards. Recheck authority, lifecycle, clock safety, prior votes, longest prefix, cursor and windows. Do not refresh the first receipt or the deadline.
3. Leave F, D, AC, decision and repair rules unchanged. Missing parent proof means no child N. Missing ancestor AC means no F on that path. Keep running the oldest unresolved timer even while later headers are in flight. Freeze additional speculation on a stall. Resolve each displaced view, require a DC for each omission, roll execution back to the selected path, and reissue at a fresh view with the retained prefix. A late proof cannot resurrect a closed signing context.

**Safety argument.** Every honest N, D and F still satisfies the exclusions and ancestry checks in [OS-1 §6.1](06_optimized_simplex_en.md). NCs for two different real subjects at a view, or FC and DC at a view, would require an honest double voter. A later decision must preserve each earlier decided real tip and its bound history. Every real entry still requires a matching AC. Receipts inherit the same durable prefix invariant. No proof relies on the issuer having seen its own parent NC at the instant of header release. Early offers add execution, buffer and retry costs. The argument gives no unconditional progress guarantee. A faulty or stalled leader can consume its authorized lease, and a lost signed suffix can prevent a compatible retry.

### Check the extra dependency at the voters

Consider only a healthy, linear lease interior. $H_j$ is the header release, $I_j$ the input release, $e$ serial parent execution time, $A_j$ the time of continuously available data through j at L, $s_{ij}$ the N send time, and $N_{oj}$ the NC observation. Take nonexistent indices as ready at zero. With positive W and other admission constraints slack,

$$
\begin{aligned}
H_j &= \max\{I_j,H_{j-1}+e,N_{L,j-K},A_{j-W}\},\\
s_{ij} &= \max\{H_j+d(L,i),N_{i,j-1}\},\\
N_{oj} &= \operatorname{kth}_{q,i}\{s_{ij}+d(i,o)\}.
\end{aligned}
$$

The first header has no execution predecessor. The script uses 10 ms offered spacing, $e=0.25$ ms and the same AC-ready time at every replica. For the healthy direct FC calculation each F waits for local NC, continuous AC and the prior local resolution. The observer waits for its qualified path and the q-th F. No simulated cryptography, serialization, drops or arbitration enter these equations.

For A leading R2, all times below are absolute ms. Assume AC is already ready when needed.

| View | Header sent | A leader N | Other A voters N | B voters N | NC at A | NC at B |
|---|---:|---:|---:|---:|---:|---:|
| 1 | 0 | 0 | 2 | 7 | 15 | 9 |
| 2 | 10 | 15 | 15 | 17 | 25 | 22 |
| 3 | 20 | 25 | 25 | 27 | 35 | 32 |

The second header leaves at 10. Every A voter waits until 15 for NC1. Every B voter already saw NC1 by 9 and can vote at 17. B's votes reach A at 25. The slow leg is still 15 ms from the second release. **B pays for the overlap** because A votes arrive at 22, giving B a 12 ms NC instead of 9. With immediate AC, A's direct FC delay also rises from 17 to 20 ms. At a uniform +18 ms AC, A's FC delay is 26 ms for both schedules.

Three checks constrain the conclusion.

* If only L assembles and relays NC, B first learns NC1 at 22. Its next vote cannot return before 30. This repeats every 15 ms. Multicast or equivalent early local proof assembly matters.
* Both sites need at least one remote voter for q. Write $a_j,b_j$ for earliest NCs at the two sites. Strict local gates imply $a_j\ge b_{j-1}+8$ and $b_j\ge a_{j-1}+7$. Hence two successive advances consume at least 15 ms in the long run. Removing the grid gives a 7.5 ms average floor here even for large K. The diagnostic runs alternate 13 and 2 ms gaps after startup. The v11 10 ms grid with bounded slack independently limits the long-run rate of real blocks.
* All 15 active-count placements with zero through four silent nonleaders, in both leader directions, give the same 10 ms cadence in the 30-view ideal check. This covers omission counts with identical delays for members of the same site in each direction. It says nothing about an equivocating proposer, recovery time or packet queues.

### Stress the data and execution assumptions

These are deterministic projections over **500 offered inputs** with 10 ms spacing. The last column is the release delay of header 500 relative to input 500. Times are ms. Only the tail case ends at view 500. It assumes enough slot and signing slack for $H_{500}=5002$ ms. The other cases have no taper. The interval is averaged over the repeating cycle after startup.

| Test | K | W | Steady interval | Last backlog |
|---|---:|---:|---:|---:|
| AC at header +18 | 1 | 2 | 15 | 2,495 |
| Same | 2 | 1 | 18 | 3,992 |
| Same | 2 | 2 | **10** | **0** |
| AC work waits for leader parent NC, then takes 18 | 2 | 2 | 11 | 498 |
| Same | 2 | 3 | **10** | **0** |
| AC at header +21 | 2 | 2 | 10.5 | 249 |
| Same | 2 | 3 | **10** | **0** |
| Same with W tapering to 2 then 1 at lease end | 2 | 3 | 10 interior | 12 |
| Serial leader execution 12 per block | 2 | 3 | 12 | 998 |
| Serial data service 12 per block | 2 | 3 | 12 | 974 |

The gated case is a sensitivity check. If data work waits for the leader's previous NC, $H_{j+2}\ge H_{j-1}+15+18$ at W=2. Three gaps must cover 33 ms. The real [adapter](../../poc/simplex_variant/src/protocol.rs#L479) gates storage signatures and execution scheduling on local admission. Its exact K=2 AC schedule is unknown. A global +18 ms AC is an illustrative assumption. The old coded leader AC maximum of 19.825 ms was measured at a slower proposal cadence. There is little margin at W=2 if service gets worse.

The current R2 coded trace ends with **2,587 ms from input 500 to decision** with a mean 23.79 ms from proposal to decision. The 2,495 ms in the table is a separate idealized backlog calculation. Do not subtract these numbers to claim a measured improvement. Bounded lookahead hides propagation and parallel work. An overloaded serial service will still accumulate delay.

## 6. Variants to reject or defer

**Voting on an unnotarized parent.** With five voters, q=4, faulty leader X sends parent P to a, b, c and a conflicting parent to d. Only a, b, c sign P. A rule allowing a personal parent vote to replace parent NC lets X, a, b, c sign a child of P. The child has four signatures and P can remain at three forever. A raw child aggregate cannot be used as tentative ancestry. If exploring this path later, require a complete verified prefix before activating a certificate. One design transmits each child signer's matching signed parent vote or the parent NC. Check even the faulty signers' contributions. The new vote and recovery rules need their own analysis.

Pinned [Commonware 2026.10.0 optimistic validation](https://github.com/commonwarexyz/monorepo/blob/v2026.10.0/consensus/src/simplex/mod.rs#L224-L246) allows bounded same-term local parent evidence. Its certification, nullification and term rules differ. See also [the voter implementation](https://github.com/commonwarexyz/monorepo/blob/v2026.10.0/consensus/src/simplex/actors/voter/state.rs#L1542-L1595). Setting its optimistic window does not by itself implement the proposed OS-1 change.

**Three short safety regressions.** Keeping only the last signed prefix would accept $[a,b,c]\to[a]\to[a,z]$. The retained longest lock rejects the third offer. With NC1, NC2 and AC2 but no AC1, the child may get an NC but must wait for AC1 before qualification, honest F votes or decision, even if its body is empty. Otherwise the next builder could inherit unrecoverable state. Finally, a Force cut can leave a lease's speculative suffix outside G. A new cid can start at index zero with different bytes. RESUME uses its authenticated historical cut. A receipt in the previous domain gives no guarantee there.

**Moving work ahead of the request.** A client can obtain an earlier binding of an exact payload or a deterministic choice with a unique opening. This can reduce time after a market event if the position was already committed before it. A reservation that lets the leader choose freely between two conflicting payloads still needs evidence about that choice. The earlier commitment also removes the ability to react freely to new prices. Treat a leader-only signature as a separate attributable offer.

## 7. What I would test next

1. **Serve local evidence first.** For a proximity trader expose the position, proof policy, lease end and whether the path is available or qualified. Do not fire an irreversible hedge solely on conditional order when the strategy needs successful execution. Measure both direct and forwarded service at the same client, including the opening.
2. **Keep K=1 in R1 initially.** NC already takes about 4.13 ms for 128 KiB. For R2 test K=2 and W=2/3 with full and coded transport and a K=1 control. Preserve direct vote delivery, isolate control traffic from large data queues, and compare NC and decisions at both sites. Use the same input stream, not just a saturated benchmark. Record failed offers, retries and queue growth.
3. **Adapt only issuance.** Estimate the upper quantiles of leader NC, continuous AC, execution, and serial data service separately. At a 10 ms target, start by testing $K=\lceil P95(NC)/10\rceil$ and $W=\lceil P95(AC)/10\rceil$ within public caps. Include a K=1 baseline and check voter dependencies. Keep or lower the windows on byte pressure, missing data or an approaching handoff. Raise W only when the queue drains and one more delayed AC is the binding constraint. These heuristics cannot override the slot, byte or timer guards. Quantiles do not constitute a worst-case bound.
4. **Make rotation an independent acceptance check.** Pre-stream to the successor. Track its contiguous state-ready prefix and the remaining execution debt as in [OS-1 §8](06_optimized_simplex_en.md). Stop adding speculative work if it threatens the cut. A 10 ms proposal interval gives no bound on the gap from the last regional decision to the successor's first legal production. Force, RESUME and actual handoff were outside the trace experiment.
5. **Introduce smaller receipts only for a measured path advantage.** At 8+7 they can reduce sensitivity to stragglers if real links differ. At fixed 2/7/8 ms the purely geographic gain is zero at L. Test the 9-of-13 policy when the ninth vote can arrive earlier or the placement can change.

### Reproduction and scope

Run from the repository root with Python 3.10 or later. No Rust build or live network is involved.

```sh
python3 -B poc/simplex_variant/verification/rtt_checks.py | diff -u poc/simplex_variant/verification/rtt_results.txt -
```

The [contract](../../poc/simplex_variant/verification/RTT_CONTRACT.md) and [script](../../poc/simplex_variant/verification/rtt_checks.py) cover finite signer intersections by permutation symmetry, placement examples, healthy timing recurrences and a re-read of 2,032 archived observations. The script checks the three compressed archives against [SHA256SUMS](../../poc/simplex_variant/results/SHA256SUMS). The run metadata are in the [lease](../../poc/simplex_variant/results/lease/manifest.json), [lease-cross](../../poc/simplex_variant/results/lease-cross/manifest.json) and [robustness](../../poc/simplex_variant/results/robustness/manifest.json) records. The [original report](../../poc/simplex_variant/REPORT.md) describes the Commonware network and its limits. The timing model is separate from those measurements. The analytical checks cannot establish production latency, Byzantine liveness, execution validity or deployed sequencer rotation.
