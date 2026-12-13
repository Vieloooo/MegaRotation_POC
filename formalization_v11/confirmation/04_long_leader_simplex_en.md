# Simplex with 500–1000 views per leader, header votes and prefix retries

Theory note · 2026-12-13 · [Definitions](00_spectrum_zh_v0_1.md) · [Simplex](01_simplex_zh_v0_1.md) · [Availability](03_availability_zh_v0_1.md)

[中文译稿](04_long_leader_simplex_zh.md) · NC = Notarization Certificate · AC = Availability Certificate · ACK = storage acknowledgment · DA = Data Availability

Quick reading guide · §2 Fast Confirmation and Regional Finalization · §3 Prefix Retry · §4 Ex-post Slashing and signed Receipts · §5 Full Delivery, Coded Delivery and Rotation Gap · §6 Force and RESUME · §8 scheduling and conditional liveness

**Recommendation.** Send the header immediately, obtain storage acknowledgments in parallel, and require a recoverable prefix before a block can authorize its child or receive finalization votes. Stream the same data to the successor throughout the term. Protect the first replacement by a voting rule. Use penalties for provable false statements. These choices give distinct guarantees, and their costs occur at different times.

## 1. Setup and objectives

### 1.1 One clock grid, one chain, several schedules

Fix a context $\nu$ with a chain, cid, anchor, rules and a committee of $n$ equal members, at most $f<n/3$ statically faulty. Use authenticated proposals, binding commitments and unforgeable votes, persistent honest voting history, and a quorum $q$ with $2q>n+f$ and $q\le n-f$. The paper's $q=\lceil 2n/3\rceil$ gives 4 of 5 and 10 of 15. The separate $n-f$ choice gives 4 and 11. A simple majority is not a general replacement for q. With 15 voters, two eight-vote sets can meet in a single faulty member. Require the full q for a marketed notarization.

Let $v$ be the Simplex view, $k$ the skippable time slot and $j$ the index of a real block on one candidate chain. A lease $e(v)=\lfloor(v-1)/L\rfloor$ assigns the first $L$ views to A and the next $L$ to B, with $L=500$ or $1000$. These are **view opportunities**. A dummy consumes a view but has no block, slot or state transition. A real block can skip several slots. One block per 10 ms for 500 or 1000 successful views gives a nominal 5 or 10 s, with no such duration guaranteed.

First consider a change of proposer within the same committee and cid. A change of region, committee or anchor needs a separate authority transition (§6). Neither switch is triggered just by a local count of successful transactions. A fixed protocol-time stop can end a lease short. If exactly 1000 real blocks are required, a counter of views cannot enforce that requirement. A block-count-only lease would also let a silent proposer keep control indefinitely without an independent escape rule.

Use **one dummy certificate per skipped view**, even though the leader is stable. This keeps the proof of [Simplex §2–3](https://simplex.blog/protocol/) applicable to the two vote exclusions. A timeout that skips the remainder of a term has different rules (§6.2).

### 1.2 One block type

For an ordered list of framed byte strings $X=(x_0,\ldots,x_{m-1})$, define

$$
\begin{aligned}
M&=\mathrm{enc}(X),\quad s=|M|,\quad R=\mathrm{OrderRoot}(m,X),\\
C_\gamma&=\mathrm{DataCommit}_\gamma(M),\\
H&=(ph,k,p,m,s,R,\gamma,C_\gamma),\\
b_v&=(\nu,e,v,v_{\rm par},\mathrm{historyDigest},H).
\end{aligned}
$$

The scheduled leader signs $b_v$. The history binds all intervening dummy positions. $ph$ identifies the actual parent. $p$ is the leader's clock sample. The profile $\gamma$ fixes full or coded delivery, membership, coding, storage obligations and their duration. $R$ binds indices, boundaries, count and bytes independently of the transport. It is useful even for an empty list. No balance, nonce, execution-validity bit, receipt or state root enters H.

A **structural** relation must bind $R,m,s$ and $C_\gamma$ to the same uniquely decodable M. Full holders check this directly. Coded holders need a sound dispersal proof including the connection to R, or an equivalent additional check. A Merkle path for an individual shard alone does not prove this. A bare header vote can precede this check. Consequently its transaction guarantee is conditional on adoption through the later check.

### 1.3 The proposer's duty

Give builders an execution basis $(\sigma_0,\mathcal R,U)$ fixed independently of their claims. $\mathcal R$ is a deterministic, total transition on every admitted byte sequence with bounded work. It specifies exactly what happens on malformed input, state-invalid input, duplicate occurrences, revert, and exhaustion of a resource budget. For example, skip an invalid entry and record a failure marker, execute a valid reverting entry with its defined effects. These are example choices, not implied by ordering.

Before signing a proposal on actual parent P, an honest leader **must have executed every real block on the selected path through P**, including an eligible but not yet finalized parent. For each block i on that path, compute

$$
(\sigma_i,Y_i)=\mathsf{Step}_{\mathcal R}(\sigma_{i-1},M_i,U_i),\quad i=1,\ldots,j(P).
$$

It may reuse exactly matching computation. A changed parent requires rolling back to the common prefix and replaying the differing suffix. A change of slot or external input can invalidate cached execution even for identical transaction bytes. A trusted shortcut that replaces this execution would weaken the stated duty.

This is an honest-proposer rule. Two proposers can sign identical public bytes while only one computed the state. No verifier of those bytes can distinguish them. Under the proposed exclusions one can penalize provably wrong outputs, not prove the private act of execution. If universal enforcement against Byzantine leaders is required, an additional verifiable computation or trust assumption is necessary.

### 1.4 Time and objective functions

Keep the [slack windows](00_spectrum_zh_v0_1.md) with 10 ms spacing, single-clock error at most 50 ms, pairwise at most 100 ms, and the same start, stop and close guards. For this variant the recorded event $r$ is the **first authenticated matching header**, per $(\nu,v,v_{\rm par},\mathrm{id}(H))$, with $c_r=C_i(r)$. The two time tests are

$$
c_r-150\le t^*(k)\le c_r+120,\qquad
c_r-120\le p\le c_r+100,\qquad c_r<S_{\rm stop}
\quad(\mathrm{ms}).
$$

This changes the event timed by the earlier AC-first design. AC arrival and full-body arrival have separate timestamps. With a 20 ms bound from sampling to header receipt, the honest leader's inner band is $[C_A-30,C_A+20]$ ms. Precomputation before sampling still counts toward user latency. If AC is also required in that first receipt, its residual delay must fit the same budget. None of these bounds promises a 10 ms handoff.

For a submitted order x and a specified client, measure

$$
L_{\rm fast}=t_{\rm client}(b_v,\mathrm{NC}_v,\mathrm{open}_x)-t_{\rm submit}(x),
\qquad L_{\rm reg}=t_{\rm dec}(H)-t_{\rm submit}(x).
$$

The first event requires the leader signature, verified real-block notarization, position opening or full claimed list, and the claimed scope of the retry rule. $t_{\rm dec}$ is the first existence of a valid regional decision proof covering H, directly or through a descendant. Separately record client receipt of that proof. If a retry wins, record both the original block's fate and the first decision containing the promised occurrence. A dropped original does not acquire a fictional decision timestamp.

Let $a$ be the last actual A-block in the eventually selected regional history for the handoff. Let $F_A=t_{\rm dec}(a)$. Use the following events for the incoming leader B.

| Event | Meaning |
|---|---|
| $T_{\rm parent}$ | B knows the parent it may safely use and has the requisite ordering proofs |
| $T_{\rm auth}$ | B has authority to produce in the correct context |
| $T_{\rm state}$ | B has executed through that exact parent |
| $T_{\rm slot}$ | Earliest feasible authorized build opportunity at or after the other necessary inputs are ready |

Write $T_B^{\rm ready}$ for the first instant all four conditions hold together. The primary rotation gap is

$$
G_{\rm ready}=[T_B^{\rm ready}-F_A]^+,\qquad
G_{\rm send}=[T_B^{\rm send}-F_A]^+,\quad [z]^+=\max(0,z).
$$

Report signed overlap too. A same-committee leader can sometimes build before $F_A$. If the decision of B's child first finalizes a, this gap alone conceals time spent waiting. Always pair it with $T_B^{\rm send}-t_A^{\rm last\ send}$, finality latency and the number of skipped slots. Report absent A output, no B readiness, wrong-anchor work, and forced transitions separately. For cross-region handoff report the last regional A decision and the actual selected anchor separately when they differ.

Optimize the Pareto frontier of tail $L_{\rm fast}, L_{\rm reg},G_{\rm ready}$ under delivery, capacity and safety constraints. Also bound nonfulfilment of quoted orders, finalization misses and the fallback delay. A percentile requires an explicit workload and delay distribution. The analysis below gives conditional bounds and examples, not measured percentiles.

## 2. A two-stage Simplex variant

Use two independent prerequisites. The first is a notarization of a specific order commitment. The second is an availability certificate for the data. Neither alone implies regional decision.

### 2.1 Decision and progression rules

1. **Propose.** After satisfying §1.3, A signs the small proposal. Send H and user openings immediately, while sending full copies or checked coded fragments to custodians and streaming data toward B. Neither the next leader nor every replica has to acknowledge the body.
2. **Notarize.** An honest member may vote on the header alone after checking the leader, instance, schedule, parent and skipped-view proofs, monotone slot, advertised bounds and allowed profile, time window, one real vote per view and the retry rule in §3. Every actual ancestor must already be eligible. No transaction check. The q real votes produce $\mathrm{NC}_v(H)$.
3. **Disperse.** In parallel, distinct custodians sign domain-separated ACKs only after checking and storing the assigned data under the stated service obligation. Bind the same $R,m,s,\gamma,C_\gamma$, domain and allocation. With N custodians, at most F faulty and one distinct MDS shard each, require $d+F\le a_{\rm ack}\le N-F$. For full copies $d=1$. At least $a_{\rm ack}-F$ distinct honest holdings then suffice. To tolerate r additional unavailable holders at fetch time require $a_{\rm ack}-F-r\ge d$. See [Semi-AVID-PR §§4–5](https://arxiv.org/pdf/2111.12323#page=7) and [the data assumptions](03_availability_zh_v0_1.md). The index root relation is an additional obligation.
4. **Qualify.** Let $\mathsf{Eligible}(b_v)$ require the real NC, matching AC, structural proof, and recursively eligible parent with a dummy certificate for each intervening skipped view. Genesis is eligible. An honest node forwards the complete small evidence. Bare NC never disarms the progress timer and never authorizes a real child.
5. **Finalize or skip.** On eligibility, a member may advance along this real path. Only if it has not voted dummy for v and is still authorized may it issue its finalize vote. Bind this vote to $(\nu,v,\mathrm{id}(H))$ in this variant. It never votes dummy and finalize for the same v. If eligibility stalls it must be able to vote dummy on timeout even after a real notarization vote. A q-vote dummy certificate permits advance **without** this block. A late AC cannot undo a dummy vote or resurrect a closed signer.
6. **Decide.** Require a q-vote finalization certificate and the eligible history. Decide every real ancestor. The verifier need not download M. It must verify AC evidence back to a trusted eligible prefix. Storage and repair duties survive changes of proposer. Historical certificate validity and current service availability are separate predicates.

This modifies the [paper's advancement rule](https://simplex.blog/protocol/). Keep receiving and relaying late evidence after a timeout. Both real and dummy notarizations may exist. The chosen parent path must satisfy the evidence rules, and an honest A retains its own branch choice for retry purposes. A future timer cannot manufacture missing data.

### 2.2 What the client actually gets

| Evidence | Consequence |
|---|---|
| Signed header and list opening | Attributable claim, no order guarantee |
| Header NC plus opening | If view v contributes a real block to a decision, it is this commitment and contains the claimed bytes. It may be skipped or never resolved |
| NC and AC on an eligible path | The same conditional order plus retrievability under the storage and communication assumptions. A dummy path may still win |
| Eligible path plus $m=n+f-q+1$ distinct finalize votes | A conflicting q-vote dummy is impossible. A decision reaching v or beyond must contain the block. This may precede a full finalization certificate |
| Regional decision plus opening | The order and index are fixed in that cid. Success, receipt and global adoption remain separate |

For a bare NC the conditional statement is about **view v**. Another view may occupy the same time slot k. If an adversary never supplies data, an NC can be genuine yet commercially useless. Offer a distinct label for NC with AC. Track the probability or rate of actually fulfilling the promise separately from how quickly it was issued.

**Order safety.** Two q-vote real notarizations for different headers in one view would intersect in an honest double voter. A finalize quorum and a dummy quorum for that view also have an honest intersection. Both are excluded. Every later decided history either contains that view's real header or would need its dummy certificate. The latter is impossible for a finalized view. History binding gives prefix agreement. The same intersection proves the m-vote statement since $m+q>n+f$. Repeating the leader does not enter this proof.

**Data safety.** Induct on eligible history. Every real link adds its own structural and storage evidence. If a descendant could finalize a parent with NC alone, A could withhold the parent, obtain AC for a tiny child, and leave B unable to replay the decided chain. This is why checking only the latest AC is unsafe.

**Conditional progress.** Assume a sufficiently long synchronous interval, q active honest voters, a reachable custodian set large enough to certify, reachable matching ancestry, an honest scheduled leader with current state, a legal slot, bounded computation and adequate remaining authorization. Allow the timer to cover outstanding preparation, NC, AC, their relay and entry skew. Then all participating honest members can see the same eligible proposal before timing out and q can finalize. Otherwise the dummy path must remain available. A hidden AC revealed to a subset can split participation. Relay of eligible histories, catch-up and eventual timely views are needed. The original Simplex latency theorem does not prove liveness with these new timers and resource constraints.

### 2.3 Time on the healthy path

Measure from the release of H. At replica i let $N_i$ and $D_i$ be its verified NC and AC arrival times, including any relay, and $s_i$ its remaining signing cost. With a ready parent and no conflicting timeout, a local collector o can finish as early as

$$
T_{\rm reg,o}\simeq\max\left(T_{\rm eligible,o},
  \operatorname{ord}_q\{\max(N_i,D_i)+s_i+\delta_{io}\}\right)
$$

for direct vote collection with aggregation overhead omitted. $\operatorname{ord}_q$ counts distinct voters. A relayed final certificate is another possible route. The client fast time waits for its NC and opening, not $D_i$. In a symmetric healthy model the two headline latencies from proposal are roughly $2\delta$ and $\max(2\delta,T_{\rm AC})+\delta$, plus any client path. A separate collector returning AC may add another hop.

A may execute its current proposal while the votes are in flight. The next official proposal on that path waits for both eligibility and completed execution, then for a legal slot and any remaining construction. On identical inputs, allowing early NC chiefly benefits fast confirmation. It need not speed regional decision if AC is consistently late. Freezing an order root, encoding, proving its relation to R and waiting for earlier work can also delay header release. Charge all such work to the submission clock.

## 3. Preserving the prefix across a failed view

### 3.1 Make the promise about ordered history

Fix an NC for $b_v$ with list $X_v$ and proposer A. In any decided history reaching view v or later within the same lease, require the following.

- If $b_v$ is an actual ancestor, the obligation is discharged there. **Do not execute it twice.**
- If v is skipped and w is the first real view after v in that lease, require $X_v\preceq X_w$, where $\preceq$ means an exact ordered prefix, including duplicates. For the position-sensitive version also require the same actual parent identity, including the execution basis used for the position claim.
- If no such real view is decided, the obligation is unfulfilled. A later lease by the same public key is outside this rule.

The first real block is determined by chain order. Receiving two final certificates out of order does not change it. A single descendant proof can decide several blocks at once. Literal repetition on every next finalization would turn a previously successful transaction into a duplicate.

This is a same-leader continuation promise. It is neither a fixed slot guarantee nor a bound on the time to fulfilment. For instance an NC at slot 40 followed by a dummy and a replacement at slot 43 preserves the list, while a handoff immediately after view v can leave it unused.

### 3.2 Why a promise to retry only known certificates is insufficient

A client can privately aggregate a valid NC from votes while the leader sees only the dummy certificate. Requiring proof that A received the NC is unworkable from these two public certificates. Also, A can obtain header NCs for $X=[x]$ and $Y=[y]$ on two consecutive speculative descendants and then lose both. If $x\ne y$, no next block starts with both. Two independently protected lists can both be prefixes of a third list only if they are comparable by prefix. Arbitrarily deep optimistic header chains therefore conflict with the literal retry rule.

### 3.3 A quorum-enforced rule

Start with exact-list retry. Check equality of $(m,R)$ and allow the transport, sampling time and slot to change. For appendable retries, use a binding ordered commitment with a verifiable prefix relation, for example a count-bound append-only tree and a consistency proof. Ordinary independent transaction openings do not prove a prefix.

Before signing a real notarization vote in w, each honest voter checks the following against its durable real votes in the same $(\nu,e,A)$. Let $u$ be the view of the proposed actual parent, with dummy views removed.

$$
\forall v\text{ previously signed with }u<v<w:
\quad ph_w=ph_v,\qquad X_v\preceq X_w .
\tag{P}
$$

Here equality of parents is part of the recommended strong version. The test for the list uses the signed commitments and proof. Require the proposer to supply necessary proofs, or use exact equality in the initial rule. Keep an authenticated record before signing, refuse retrospective votes in earlier views, and preserve it across recovery. Never block a dummy vote on this rule. If an eligible ancestor has already satisfied a retry, later descendants with $u\ge v$ do not pay it again.

**Proof.** If v is skipped, the first real replacement w in the decided chain has actual parent view $u<v$. Both the NC at v and the NC at w exist, including when w is finalized indirectly. Their two signer sets have intersection at least $2q-n>f$. An honest voter in the intersection had already recorded its vote for v before signing for w. It checked (P), which proves the claim even for a privately assembled NC. When the original block is in the chain, no replay is required. This proof uses the same committee, persistent guards and a common signature domain for the period. It cannot be transferred to a new committee by reusing A's name.

**How an honest A avoids self-conflict.** Persist the following discipline even if no NC has been seen. On a dummy exit, keep the pending list and its actual parent. Retry that list, or a permitted extension. On choosing an eligible real parent for a new proposal, never abandon that parent during this lease. Keep the corresponding evidence available even if a concurrent dummy certificate appears. Do not start an unrelated protected list until this choice is fixed. A chain of repeated skipped attempts therefore has compatible obligations. Several eligible, unfinalized ancestors are allowed, but A cannot later unwind them and promise both independent lists at the head of a single block. In paper-style Simplex a certified dummy does not by itself invalidate a competing eligible real parent.

**Cost and limit.** A faulty leader can split voters across incompatible unnotarized proposals and prevent real progress for its own lease. A lost pending list, obsolete data or an expired retry can have the same effect. Dummy progress, lease limits and a replacement leader are essential. A guard that disappears on local timeout is unsafe because delayed votes may complete the old NC. Restrict new protected offers near a scheduled end, or explicitly sell only the same-lease conditional right. If a new leader must inherit it, the transfer needs a unique public list, available bytes, capacity and explicit successor acceptance in the rules before the original right is sold.

**Example.** A signs view 41 with parent P and list $[x,y]$. Four of five members sign the header, but a dummy certificate also forms. If A retries on P in view 42, the lists $[y,x]$ and $[z,x,y]$ are forbidden. $[x,y]$ is sufficient, and $[x,y,z]$ is allowed with a prefix proof in the appendable variant. If view 42 instead extends the eligible real view 41, the child may contain just $[z]$. Its later decision will include 41 in its ancestry. If 42 is B's first view, the protection has already ended.

### 3.4 A useful separation between two products

An NC plus position proof gives the inexpensive conditional claim. A stronger continuation claim needs (P), and a finite deadline additionally needs a healthy successful view before expiry. If one wants lighter accountability only, A can sign a retry covenant with a domain, parent, list root, lease and expiry. A client can later present the covenant, NC, skipped ancestry and decided conflicting replacement. This proves breach when the terms are objectively checkable. It does not prevent the replacement. A customer cannot infer a success probability from A being scheduled for 999 more views.

## 4. Ex-post accountability without execution in the vote

Keep transaction accountability outside Simplex. Require an attributable proposer signature on each proposal. Define a published adjudication rule, historical data retention, challenge interval, escrow and a verifier capable of reconstructing or proving the exact transition. A penalty is meaningful only if this system can actually enforce it.

| Allegation | Sufficient evidence and objective test | Limits |
|---|---|---|
| False receipt | A separate leader-signed attestation binding chain, cid, term, view, actual block identity, parent, occurrence index, transaction bytes or digest, execution rules, external inputs and claimed result. Supply regional decision including ancestor coverage, opening and a verified replay or sound fraud/validity proof of a different result | An unsigned response or silence is not a false signed receipt. For mandatory publication, omission needs a public deadline and provable absence. A preview must be labeled separately |
| Invalid entry in a decided block | Signed proposal, decision and occurrence proof, with the exact prior state and ordered prefix reconstructed from authenticated inputs. Demonstrate failure of a predetermined admission or byte rule | Revert can be valid. A low-value but valid transaction is not objectively “trash”. Define duplicates, malformed bytes, fee and resource bounds precisely |
| Retry breach | Prior signed undertaking or protected proposal and NC, evidence of its omission, the first same-lease replacement and proof of a shorter or conflicting prefix | No replacement, an adopted ancestor, or a change of lease is not by itself a breach |

A leader can also waste bandwidth on proposals that never finalize. Limit byte counts, unresolved candidates and work per proposer before dispersal. A post-decision penalty alone does not bound that load. If expected detection and collection probability is p and avoidable penalty is D, even a risk-neutral economic deterrence argument needs $pD$ to exceed the gain. This assumption never enters the Byzantine safety proof.

**Retry versus validity can be inconsistent.** Assume x is admissible at slot 40, but a rule or external input makes it inadmissible at 43. A dummy skips the original view and the retry uses slot 43. Forcing x to be retried at 43 and punishing every invalid occurrence gives A no compliant real proposal. A can remain silent, hurting liveness.

For unconditional byte-prefix rights, admit only lists whose eligibility can be maintained throughout a bounded retry range, or explicitly exempt a forced occurrence invalidated solely by a provable context change. If every invalid occurrence must be punished, use an objectively defined expiry or cancellation rule and market the weaker promise. An exemption must cover only that occurrence, with proof of the original context. A failed execution need not imply a failed admission. The default below offers exact-list protection with a disclosed lease horizon, and requires selecting one of these validity policies before penalties are enabled.

Judge a signed regional claim on the parent and inputs to which it was bound. Later Force or RESUME must not turn a correct old claim into a false one. Conversely, removal from the global chain does not erase proof of an already signed regional lie. Missing evidence is unresolved, not proof of guilt. Disputes and penalties do not retroactively change the regional order.

## 5. Full, coded or hybrid delivery

### 5.1 Give B a continuous execution path

Let $R_i^B$ be the time B has verified body i, $U_i^B$ the time it has all other inputs, and $e_i^B$ the time to execute the remaining state-dependent work. Along the selected path, assuming a single serial dependency and no additional queuing,

$$
T_i^B=\max(T_{i-1}^B,R_i^B,U_i^B)+e_i^B .
$$

For a target block J and a known starting state at $T_0^B$,

$$
T_J^B=\max\left(T_0^B+\sum_{i=1}^J e_i^B,\quad
\max_{1\le i\le J}\left[\max(R_i^B,U_i^B)+\sum_{j=i}^J e_j^B\right]\right).
\tag{R}
$$

The expansion follows by substitution. A single missing early body delays every dependent successor. If B must switch paths, use its last matching state and account for discarded work. At handoff $T_{\rm state}=T_J^B$. For a target gap g, the candidate deadline for obtaining both the body and the external inputs at i is

$$
d_i^B=F_A+g-\sum_{j=i}^{J}e_j^B .
$$

In (R) the initial-state bound and **all** these deadlines are necessary and sufficient for state readiness by $F_A+g$. Authority, parent and clock can still dominate. During a term, use a conservative forecast or a range of possible cut times. An unexpected Force can occur sooner than the scheduled handoff.

For example, if inputs are ready every 10 ms and B needs 11 ms of serial work per block, its debt grows by about 1 ms per interval. After 500 or 1000 blocks the excess is about 0.5 or 1 s even before a path change. No change to the erasure code removes this deficit. If B can execute faster than A produces, it can catch up, provided data arrives sufficiently early.

### 5.2 Candidate profiles

The leader can choose a registered profile per block, before signing H. The reader checks a public admissibility rule. Local measurements guide the choice but do not change the threshold. Do not change the signed encoding root in flight. Redundant delivery of the same data with a verifiable link is allowed.

| Profile | Leader upload for S bytes, excluding metadata | Useful when |
|---|---:|---|
| Full to all other custodians | $(N-1)S$ if the leader is one of them | Small S or wide spare bandwidth. Convenient baseline, excessive for passive replicas |
| Full to a small set | $rS$ for r remote copies | Fast nearby holders. Require enough verified copies and hedges for refusal |
| Coded to the other custodians | Approximately $(N-1)S/d$ | Constrained leader egress. Holders retain shards and return ACKs, no routine all-to-all shard flood |
| Either profile plus a direct B stream | Add up to S if B has no reusable data | Short handoff slack, spare A uplink, weak peer routes |
| Either profile plus selective forwarding | B gets missing bytes from custodians, possibly in parallel | A is saturated and relays have headroom. Include the extra hop, decode and repair tail |

A recovering B with no prior information needs about S independent bytes for arbitrary incompressible data. If B already holds one of d useful equal shards, its deficit is about $(1-1/d)S$. Codes do not invariably increase total traffic. A broadcast of everyone's shard to everyone else does, whereas selective retrieval can cost less than full broadcast. Count bytes across the real bottleneck, including duplicates and shared inter-region links. B can be outside A's custodian set. Its readiness should not give it a veto over A's finalization.

### 5.3 Dynamic policy

For each profile, forecast readiness of the header and index proofs, q-th verified vote time, $a_{\rm ack}$-th eligible ACK, finalized proof, B's verified bytes and (R). Include existing queues, packet sizes, coding and proof generation, shared egress, correlated outages and any speculative waste. Price the cost to later proposals as well as the current one.

1. Discard choices that do not meet the fault, availability, proof, retention and clock rules. Reserve bandwidth for control traffic and for the oldest missing predecessor at B.
2. Maintain per-path progress at B, including last executed identity, missing ranges and outstanding execution work. Use such reports for scheduling only. A dishonest B must not affect safety. Prewarm one alternate if failure recovery matters.
3. Select the cheapest nondominated profile under explicit fast, final and gap budgets. Another objective is to minimize fast latency subject to regional and rotation tail limits and a total bandwidth cap. Evaluate tails on joint paths rather than adding unrelated percentiles. If no profile is feasible, reduce offered bytes or defer intake. Never lower a quorum to hit a deadline.
4. When B has positive slack, let it fetch selectively. As projected slack vanishes, use direct or redundant push, reduce the last blocks' workload and avoid speculative branches. Reevaluate upon size or link changes, with hysteresis against oscillation. A hard-coded “last 50 blocks” rule cannot compensate for an earlier missing block.

### 5.4 A solvable example of conflicting objectives

This is a constructed fluid model, not a benchmark. Five local custodians include A, one may fail. B is outside. For full delivery A retains a copy and sends two remote copies, requiring two ACKs including A. For coded delivery A uses $d=3$, retains its own shard and sends four, requiring four ACKs including A. Both tolerate any single silent remote when A is honest. Let $x=S/U_A$ in ms, and let pre-header work z be 0 ms for full and 1 ms for coded. Take the time origin before this work. H is ready at z. Small control messages take 1 ms per hop and have reserved service.

Assume the data packets share A's upload and finish serialization together. Let u be their total serialization time. With relay to B, $u=2x$ for full and $u=4x/3$ for coded. A concurrent direct copy to B adds x. All required remote ACKs reach voters 2 ms after serialization. Assume negligible extra decoding, no backlog, and a signed position opening arriving with H. The resulting fast and regional times are

$$
t_{\rm fast}=z+2,\qquad t_{\rm reg}=z+u+3 \quad(\mathrm{ms}).
$$

For the last block let B already hold the previous state. Its direct body arrives at $z+u+3$ ms. A relay first receives local data after 1 ms, then needs x ms of aggregate transfer and 3 ms of propagation. B executes for 2 ms. Suppose authority, parent certainty and a feasible slot are available at regional decision. Then the direct gap is 2 ms and the relay gap is $3+x$ ms.

| $x=3$ ms | Fast | Regional | Ready gap | Absolute B-ready time |
|---|---:|---:|---:|---:|
| Full, relay | 2 | 9 | 6 | 15 |
| Full, direct | 2 | 12 | 2 | 14 |
| Coded, relay | 3 | 8 | 6 | 14 |
| Coded, direct | 3 | 11 | 2 | 13 |

For the same B route, coded wins on regional time when $x>1.5$ ms, since it saves $2x/3$ of serialization for 1 ms of coding. Full wins on fast time here. At $x=3$, coded relay meets an 8 ms regional budget but fails a 2 ms gap target. Direct delivery cuts the gap by 4 ms, yet moves B's actual readiness forward by only 1 ms because it also delays regional finality. That is why the absolute readiness column matters. Other schedulers change the crossover. If H can be formed without waiting for encoding, z changes as well.

## 6. Rotation and failure

### 6.1 The normal A to B boundary

**Same committee.** B may stream and speculatively execute A's eligible chain during A's lease. It may start on a protocol-permitted, executed parent before finality, with rollback risk. For an irreversible handoff, B needs proof of the selected parent and the disposition of remaining views. A late NC and a dummy certificate can coexist. A timer or a list of dummies is not automatically a unique final cut.

One possible stronger same-committee rule is a signed boundary statement naming $(\nu,e,\mathrm{lastView},\mathrm{tip},\mathrm{historyDigest})$. It is a control statement, not a new block type. Require a valid finalized tip, and for each omitted tail view a proof excluding any competing real continuation, or an independently proved safe locking and view-change rule. A q-vote unique statement on a stale tip alone could discard a hidden direct decision. The simple safe special case is a finalized last scheduled real view with a complete certified history. Otherwise carry the normal Simplex history into B's views, or wait for the authoritative public cut. Do not require B's first block to finalize A's last one while also requiring that finalization before B is allowed to propose.

**New region or committee.** With disjoint quorums there is no cross-committee intersection. Use a unique authorized anchor. Keep proposal rights separate from the authority to contribute to the global chain. Regions can precompute alternatives, but only the matching parent and independently reconstructed state can be reused. Pin retention long enough for publication, challenge and successor recovery. Do not delete all data on receipt of an ACK from a single successor.

### 6.2 Long leases magnify a bad leader

If A fails just after acquiring the lease, a protocol advancing one dummy at a time can spend roughly L timeout periods before an honest leader appears. Repeating the leader invalidates random-per-view liveness arguments. A steady-state benefit is bought with a correlated outage risk.

Keep per-view dummy as the conservative fallback. An optional acceleration is to abandon an **untouched** suffix after public failure evidence. A range signer must never have signed a real vote or finalize anywhere in that suffix, must durably refuse both thereafter, and signs the equivalent dummy votes for the specified range. With q such signatures, any real NC in the range would intersect an honest refusal. Verify the resolved prefix separately. A partial range vote can immobilize honest voters, so the fallback must still accept individual dummy progression. This is a conditional exclusion argument, not a complete synchronizer proof. Never turn one ordinary timeout into permission to omit an already active suffix without a new proof.

### 6.3 Force and RESUME

Retain the public control **ordering** from [the existing GFR](../../formalization_v10/09_finality_rules_zh_v0_1.md#L261), not its old block types. The [fast-view analysis](../11_global_chain_safety_liveness_zh_v0_1.md#L7) distinguishes regional results from selected public history. For this single-level proposal make the following choices explicit.

- **Regular.** Publish a contiguous accepted prefix of ordered blocks with verified final evidence and accessible bodies. One conservative adaptation keeps complete public bodies as a condition for G. A mere regional AC is not public publication. Freeze the cut at the authoritative event, select the matching cid and transfer the full execution basis independently. Streams can overlap this delay.
- **Force.** Trigger from public production or publication stall of the responsible branch, not a slow local B or lack of all-replica delivery. At activation replay prior public events, preserve G, close the old branch and candidates, and start a new context on last(G). Control priority and watermark still matter. Force cannot wake HALT. It cannot replace missing data of an already accepted prefix.
- **RESUME.** Use the derived cut at the exact authorized control position. Restore the execution basis from that cut, invalidate mismatched cached descendants, and open a new branch. D itself does not roll back. Pending old receipts and retries do not become statements about that new history. Old proof and dispute records remain available.
- **Across all cuts.** Same-lease retry obligations end at their stated boundary. Never inject an old list silently into a new context. A cross-cut promise would require a separately ordered, recoverable transfer record, capacity and new validity terms. If data is temporarily missing, wait or repair rather than manufacturing an empty block.

The single-level chain still needs an explicit projection from its ordered bytes to external execution, publication and the independent derivation log. In particular, a RESUME cut must identify its last ordered position, external inputs, executable state and the next legal time slot. If a derived cut has no original regional block, give it a distinct derived anchor. The former height arithmetic cannot simply be reused. Without this projection and a unique public cutoff rule, end-to-end G/D safety and recovery time remain open.

## 7. Assessment

My preferred baseline is header NC plus parallel selective dispersal, recursive AC before extension and finality, exact-list retry with (P), and a continuously executing B. Start with a registered full-copy profile and a coded profile. Let B's deficit and A's upload determine the route. With ample regional bandwidth, a full copy to a few holders and a warm B can beat coding. With a saturated A, use coded shares and targeted relay well before the boundary.

The key optimization is to separate **which replicas must execute** from **which evidence every voter must check**. A must already have its parent state. B should be close behind. Everyone else may participate in agreement with headers and certificates. That removes broad execution from voting, but does not bypass A's serial state dependency, B's catch-up work, or the need to protect an unavailable proposal from becoming a finalized ancestor.

## 8. Two refinements and a boundary case

### 8.1 How to schedule the last direct copy

In §5.4 even the order of the sends matters. Suppose A has a shared upload, the two jobs are released together, no previous queue exists and the *entire* chosen DA fanout must finish for the worst silent-remote case. Write $u_0$ for serialization of just this fanout and x for a direct copy to B. Measure upload completion times $C_D,C_B$ relative to z. Under the same delay assumptions,

$$
T_R=z+C_D+3,\qquad T_B^{\rm ready}=z+\max(C_D+3,C_B+5).
$$

The extra 2 ms in B's tail is execution. This assumes B can start state work on verified speculative data, while production still waits for parent certainty. Assume here that the next legal slot is immediately available.

For minimizing absolute readiness, B-first is optimal under these assumptions if it satisfies the regional deadline. To see this, any work-conserving schedule finishes its last job at $u_0+x$. If B finishes last, readiness is at least $z+u_0+x+5$. If DA finishes last, moving B to the front minimizes its completion time without delaying the end of DA. This gives $z+\max(x+5,u_0+x+3)$, never worse. If the regional deadline forbids DA finishing last but allows DA first, complete DA first. If even DA first misses it, neither schedule is feasible. Under that constraint B finishes last anyway and moving DA to the front minimizes regional latency.

| Coded, x = 3 ms, z = 1 ms, $u_0=4$ ms | Regional | B state ready | B may produce | Ready gap |
|---|---:|---:|---:|---:|
| DA fanout first | 8 | 13 | 13 | 5 |
| Both finish together | 11 | 13 | 13 | 2 |
| Direct copy to B first | 11 | 9 | 11 | 0 |

The fast time remains 3 ms in all three rows. With an 8 ms regional budget, DA first plus direct delivery improves B readiness by 1 ms over coded relay. With an 11 ms budget, B first hides execution. The result is specific to the two-job model. Streaming partial data, a quorum reached before the fanout ends, independent links or another pending block change the scheduling problem. A zero measured gap alone is not a reason to delay finality.

### 8.2 Removing coding latency from the fast claim

If encoding dominates z, let the proposal sign the ordered root R, count, length and a registered mode **before** computing the shard root. Define a unique deterministic encoding, including padding, index allocation, and any seed, for each $(\gamma,M)$. The later AC carries the shard root and evidence that the unique list bound by R encodes to that root. The signed order identity no longer needs to include a root that cannot be computed until encoding ends. AC proofs are witnesses for the same order, not independently selectable contents.

This is a different header format from §1.2. It can make the fast path independent of erasure encoding, though not of ordering, hashing or forming the client opening. No finalization or parent use before the structural link is checked. If a malicious root has no well-formed opening, only dummy progress remains. Without a sound link, a leader could give the client a proof for x and custodians recoverable bytes that omit x. Do not support this option with a bare shard membership proof.

### 8.3 If A returns after an intervening lease

The literal rule “the next real block after the skipped view is also by A” can be extended beyond §3's default lease when the cid, committee, signing history and rules remain unchanged. In (P), compare all prior real votes by proposer A in the stated protection horizon, not just its current lease. If every intervening view was skipped, the first later A-block still has $u<v<w$ and the same intersection proof applies. If any intervening real block was adopted, it was already the next block, so this particular implication no longer applies.

This stronger promise requires preservation of the old list, guards and proofs across the entire horizon. A returning A can inherit incompatible old obligations and may be unable to propose. An expiry, escape or transfer rule is therefore essential for practical liveness. Across a new committee or cid there is no such local intersection argument. The default same-lease product makes that limit explicit.

### 8.4 Conditional progress bounds for the modified rule

Here is a sufficient progress argument for the per-view fallback. It does not cover the optional range shortcut. Take a fixed set of at least q honest, synchronized and active members with a common eligible starting history. Allow any of them to advance on a valid eligible or dummy history received from a peer. Local first-receipt checks and (P) constrain issuance of one's own real vote. A late observer does not reject an otherwise valid quorum history merely because it would not have signed it. Require prompt relay of all evidence needed for advancement.

Let $t_0$ be the earliest active entry into a view, $\eta$ the maximum entry skew, and $\delta$ a bound for a control multicast including necessary processing. Let timer expiry in real time after entry lie between $\Theta_{\min}$ and $\Theta_{\max}$. Assume the whole interval remains inside the signing window and no earlier exit has cut off a member. If a local duration timer is used under the offset-only model, account for drift or bound its real duration separately.

- **Failed view.** By $t_0+\eta+\Theta_{\max}$ either an active member has advanced, in which case its complete evidence reaches the others within $\delta$, or all active members have timed out and sent dummy votes. In the latter case they can form a dummy certificate within $\delta$. Thus the last active member can leave by $t_0+\eta+\Theta_{\max}+\delta$. This argument breaks if a bare NC cancels the timer, if an honest node must sign a dummy despite having voted finalize, or if advancement depends on downloading the full body. A finalize sender already had evidence for advancement.
- **Good view.** Suppose an honest A can release a compatible proposal within W of its entry. W includes waiting for the parent state and a legal slot. Assume the authenticated header passes the local timing checks, earlier arrivals can be buffered, the prefix proofs are available, all honest voters are free of conflicting obligations, and AC plus structural verification reach them within D of release. A sufficient inequality is
$$
\Theta_{\min}>\eta+W+\max(2\delta,D).
$$
  Then all active members can form or obtain the eligible history before any of their timers expire. With the ordinary immediate finalize rule, a direct regional decision follows within one additional $\delta$. This condition controls the consensus timer. The separate sample-to-header bound still has to hold.
- **Consecutive failures.** With a static cycle through distinct leaders, at most f faulty identities and successful honest views under the preceding conditions, as many as $fL$ consecutive failed views can precede the next honest lease. Multiplying by the failed-view bound gives a conservative waiting budget, provided recovery and slot conditions last that long. If the authorization window ends earlier the calculation proves no within-window success.

These are local conditional bounds. Establishing entry skew, queue stability, continued availability after handoff and the public cut across changing committees remains a separate obligation.
