# Scheme C. Windowed Simplex and Prefix Retry

Theory note · 2026-12-13 · [中文](05_windowed_simplex_zh.md) · [Single-block definitions](00_spectrum_zh_v0_1.md) · [Scheme B and the original retry rule](04_long_leader_simplex_en.md)

**Recommendation.** Separate permission to extend a header from permission to finalize it. Let the leader get a bounded distance ahead of contiguous data availability. For the first design, protect each logical batch at its own ordinal, using equality of ordered transaction roots. If re-batching is important, protect positions in an append-only transaction stream instead. Reserve the stronger “first in the very next replacement” promise for one outstanding batch.

The three promises have different meanings. With two pending lists $[a,b]$ and $[c]$, replaying $[a,b]$ then $[c]$ preserves batch order. Replaying $[a]$ then $[b,c]$ preserves stream order. Neither makes both a and c the first transaction of the next block.

This is a proposed variant. The safety arguments below are conditional on the specified voting, availability and recovery rules. The dynamic policy is a scheduling proposal, not a theorem about network stability.

## 1. Model and promises

### 1.1 Fixed assumptions

A single cid has an ordered set of n equal voters, at most f statically faulty including clock faults, $3f<n$, $2q>n+f$ and $q\le n-f$. Use authenticated leaders, unforgeable signatures, binding commitments, persistent voting history and one dummy certificate for each skipped view. A is the scheduled leader for $L=500$ or $1000$ consecutive views of lease e. B takes the next lease. A view is a proposal opportunity. A 10 ms slot k may be skipped, and j counts actual blocks on a particular branch. These are three distinct coordinates.

There is one block type. A header binds the actual parent, slot, physical sample, list count, byte length, ordered root, delivery profile and data commitment. The proposal also binds cid, lease, view, parent view and complete consensus history including skipped views. Transport and retry metadata must be signed. No receipt, execution root or transaction-validity predicate enters voting.

Before proposing on P, an honest leader must have executed **every actual block through P on that path**, including speculative blocks. It needs the actual bytes. A may hold these before any other replica does. A changed parent, slot or external input requires rechecking the affected execution. Voters cannot infer private execution from a header. External execution must be deterministic and defined even on invalid entries. Slashing a signed false claim remains separate from order safety.

Keep the [header-first time convention of §1.4](04_long_leader_simplex_en.md). For the original authenticated header receipt $c_r$, in ms, require $c_r-150\le t^*(k)\le c_r+120$ and $c_r-120\le p\le c_r+100$. Retain first receipt across retries of the same proposal. Check authority, start, stop and Close at signing. Late AC never resets first receipt. A new attempt in a later view has a new signed context. With the earlier clock assumptions, a 20 ms header-delivery budget gives the honest sampling band $[C_A-30,C_A+20]$ ms. It imposes no such bound on AC or state readiness.

### 1.2 Different evidence

- **NC** is q real notarization votes on the same proposal. A client fast claim includes the opening of its specific occurrence under the signed order commitment. Without AC the claim is conditional. A missing or malformed payload may never be adopted.
- **AC** authenticates storage and recovery of the exact committed data. Under the [one-shard model](03_availability_zh_v0_1.md), N custodians, F faults and recovery threshold d require $d+F\le a_{\rm ack}\le N-F$ for a robust ACK certificate. Full copies use $d=1$. Include the proof linking the ordered data to a unique encoding and a retention obligation. An ACK for a hash alone does not suffice.
- **DC** is q signed dummy votes for a view. It permits a later path to omit that view. An NC and a DC may coexist.
- **FC** is q finalization votes bound to the same proposal and history. A regional decision requires FC **and** a verifiable history with every actual ancestor qualified. It covers those ancestors.

A real view has at most one NC subject, by quorum intersection. This only gives the old “this view is skipped or carries this order” claim. It does not reserve a time slot. The new contracts in §§4–5 instead protect the first replacement, a batch ordinal or a stream position. DC excludes a direct FC at that view. DC by itself does not exclude indirect adoption on another path. These two distinctions matter during recovery. The [original Simplex protocol](https://simplex.blog/protocol/) advances on a notarized chain. The separation of the two progress rules below is new.

### 1.3 Formal objectives

Keep user submission-to-NC-and-opening, submission-to-regional-decision, and $G=[T_B^{\rm ready}-F_A]^+$ from [§1.4](04_long_leader_simplex_en.md). Include queueing before release. Also measure absolute B readiness, the last-A-send to first-B-send interval, unresolved and failed promises, and time spent waiting for the oldest missing data. When an old proposal is skipped, report when the promised **occurrence** was decided, without relabeling the original header as finalized.

The choices are a window, a pacing rate, block size, full or coded mode and the route to B. One objective is to minimize a tail quantile of fast latency subject to budgets on regional latency, gap, nonfulfilment and upload. If the feasible set is empty, reduce intake or change the budgets. No quorum or proof rule is a congestion-control knob.

## 2. What W bounds

### 2.1 Three frontiers on one candidate

Fix an observer, a candidate path through its verified final prefix and an evidence snapshot. Count real blocks from a common anchor. For position i let $N_i$ mean its NC and history are verified. Let $D_i$ mean its AC and structural link to the ordered bytes are verified. Define

$$
\begin{aligned}
h_N&=\max\{j:\ \forall i\le j,\ N_i\},\\
h_A&=\max\{j:\ \forall i\le j,\ N_i\land D_i\},\\
h_F&=\text{last real index covered by a verified decision on this path},\\
0&\le h_F\le h_A\le h_N.
\end{aligned}
$$

Use zero for the anchor. Here $h_A$ is the **available notarized prefix**, not the highest standalone AC. A voter need not have downloaded the bodies. On rebase compute the frontiers for the new path. Never combine evidence from incompatible paths. Only the decided prefix is irrevocable within the cid. Today's retrievability also needs continuing custody or renewal beyond the historical AC.

Example. NCs have reached 7 and ACs exist for 1–4, 6 and 7. The debt is $h_N-h_A=3$, even though only AC5 is missing. AC5 can release all three positions together. Speculating on position 8 cannot help finalize 6 or 7.

### 2.2 Correcting the window convention

In Scheme B, the current block can already get NC while waiting for its own AC. Thus its peak $h_N-h_A$ is **one**, even though it permits zero additional speculative parents. Use the following convention throughout this note.

| Total window W | Extra unresolved ancestors allowed on a fresh proposal | Meaning |
|---:|---:|---|
| 0 | 0 | Drain. Only admit a new proposal if the whole path including the new body is pre-certified |
| 1 | 0 | Scheme B. A header may lead its own AC |
| 2 | 1 | A child can obtain NC while its parent lacks AC |
| 3 | 2 | Up to three positions behind the first hole, counting that hole |

If the old label $W_{\rm extra}=0$ is preferred for Scheme B, use $W=1+W_{\rm extra}$ outside drain mode. A positive W is a maximum, not a target that must be filled.

### 2.3 Check admission before issuing votes

For a proposed real block j, verify its parent chain of NCs and the DC for every gap. Using the **attached evidence** and counting the proposed header provisionally as notarized, compute $a^*$, the last position of the continuous AC-covered prefix through j. Charge

$$
b(j)=j-a^*,\qquad b_{\rm bytes}(j)=\sum_{i=a^*+1}^j s_i.
\tag{W}
$$

The new proposal adds one unit if any gap remains, even before its NC is formed. Its own AC does not free a position behind a hole. If all data is certified, both charges are zero. A proposal can name an earlier certified checkpoint plus the necessary suffix witnesses. More valid evidence can only reduce the charge. Certificates are witnesses, not alternative orders for the same header.

**Hard limits.** A voter requires $b(j)\le W_{\rm hard}(v)$ and $b_{\rm bytes}(j)\le K_{\rm hard}$ as well as a per-block size bound. Check against one authenticated path, including proof of membership in a fixed profile. An honest signer in every NC then witnesses this admission bound, even if a collector temporarily hides the attached proofs from a client. This does not bound an uninformed observer's apparent lag. Require forwarding of the witnesses and allow fetching them.

Cap how far the header votes may lead the local resolution cursor in **views** as well (§3). Limit unaccepted candidate traffic and old in-flight transfers separately. Formula (W) alone bounds the debt of a certified path. It does not bound all forks, all retransmissions, the lag of final signatures, or B's execution backlog.

**Soft limits.** The proposer aims at $W_{\rm send}\le W_{\rm hard}$ and a byte budget. If a target drops from 5 to 2 with four outstanding positions, keep their votes, finish their data and stop issuing new debt until the projected charge fits. The invariant is admission under the applicable cap at signing, not an instantaneous retroactive inequality after every shrink.

## 3. A concrete protocol with delayed resolution

### 3.1 Two progress rules

Each voter maintains a durable record of its votes and retry commitments, and a cursor $r_i$ for the **first view it has not resolved for progress**. Resolving a view means that the voter has an eligible real history through it or a certified dummy path through it. It does not require FC. Speculative NCs can be ahead of this cursor. Opening the next speculative view never cancels the timer of the oldest unresolved view.

Bind real proposals, NCs and FCs to the lease, view and history. Dummy votes bind the cid, lease and view, with no parent digest. Otherwise honest members on different tentative branches could split their dummy votes. Require that a view change cannot reset the retry obligations in §§4–5. A certified tentative history has NC on every real view and DC on every skipped view. An eligible history additionally has AC and the structural binding for **every real block**, including the tip. Define both recursively from the anchor. An honest node verifies those public facts even when it arrived too late to have personally voted on the proposal. The private signing checks are enforced by quorum intersection, not by demanding identical local observations.

| Transition | Guard and output |
|---|---|
| Propose j in view v | A has executed its proposed parent. It selects a legal slot, supplies the tentative parent history, window witnesses and retry proof, starts data dispersal and signs the header |
| Notarize | Check schedule, signature, header bounds, original timing, tentative history, (W) and the chosen retry rule. Require $r_i\le v<r_i+V_{\max}$, with $V_{\max}\ge1$. All real positions in this proposal before $r_i$ must already have AC. No unresolved parent from another lease. Persist before emitting at most one real vote per view. No retrospective real votes or real vote after one's dummy for v |
| Get NC | Forward NC and witnesses. Permit another tentative header if admission and proposer execution permit. Give the client only the specified conditional claim |
| Get AC | Validate the association to the order and store it for that candidate. Update the contiguous prefix. Out-of-order ACs are useful but cannot bypass the first gap |
| Resolve real at $r_i$ | On an eligible real history through the cursor, relay the complete small evidence. If still authorized, before timeout and without a dummy or conflicting final vote, sign Finalize for this view and history. Advance the cursor, processing any already buffered certificates in order |
| Timeout at $r_i$ | If unresolved and no Finalize was signed for this view, sign dummy, even after voting for its header or tentative descendants. Keep trying to relay and recover. A dummy vote alone never advances the cursor |
| Resolve dummy | On DC with a resolved history before the cursor, forward the evidence and advance. Do not manufacture a body for the skipped view |
| Decide | Accept a verified FC and eligible history, including all actual ancestors. A descendant may cover earlier real views. Advance any covered cursor and retain all outstanding safety obligations |

Use $V_{\max}$ at least as large as the intended normal pipeline to avoid a second, tighter limit. If both real and dummy histories are available, deterministic local tie-breaking is convenient. Different nodes can see different histories first. Later proposals must supply the full path they actually choose and remain compatible with all decisions. Never accept an uncertified ancestor merely because the local cursor advanced via a different path.

A timeout vote is incompatible with Finalize for **that same view**, not with a future vote on a properly evidenced history. Earlier-view Finalize after a later speculative notarization is allowed. Otherwise pipelining would itself disable finalization. A signer that already resolved a view as dummy does not reopen that view for a direct final vote.

### 3.2 Why a missing AC cannot be finalized

**Order.** If an earlier view v has FC, any later decision omitting it requires a DC at v. The signer sets would intersect in an honest voter that signed both, impossible. A different real block at v needs a second NC, also excluded by honest intersection. Parent-history binding then identifies the entire earlier prefix.

**Data.** Every accepted decision carries a recursively eligible history. By induction each actual ancestor supplies its own binding and availability witness. Thus withholding AC5 excludes a decision through that particular block 5 and all its descendants. A valid AC7 does not change this. Increasing W changes the number of tentative claims exposed to failure, not either proof.

**Recovery.** Freeze new speculative debt at a stalled prefix. Prioritize repair. If that fails, obtain an eligible parent plus a DC for **each** omitted view through the end of the abandoned suffix. Start a new proposal in a fresh view with those proofs, execute the selected parent, and apply the retry guard. A single DC cannot erase a whole NC suffix. If some view cannot be skipped because an eligible path has advanced there, relay and reconcile that evidence. A late AC can still enable indirect adoption of an old real path consistent with all decisions. Do not label the old header permanently lost just because a local timeout fired.

### 3.3 A progress bound and its limits

Let a fixed set of at least q honest members be active and able to relay, recover and verify complete small progress evidence within $\delta$. Let the oldest-view timer expire within $\Theta$ of entry. Assume signing remains authorized and no operator action interrupts the interval. Once all of this set have reached cursor r or beyond, within $\Theta+\delta$ all can get past r. If any has advanced, its evidence suffices after relay. Otherwise by the timeout all have sent dummy votes, giving DC after delivery. This requires advancing on public evidence even when the node itself would not have signed the original header.

Consequently a frozen suffix of m unresolved **views**, counted from a synchronized cursor through the last outstanding proposal, can drain or be accounted for in at most $m(\Theta+\delta)$ under those assumptions. Count m explicitly. A bound on unresolved real blocks alone is not a bound on views. Real output additionally needs a compatible live leader, data service, executed parent, admissible retry, slot and time budget. No rule forces a Byzantine A to supply missing bytes, or ensures a first real block before a fixed stop under unknown GST.

A later leader must be able to start on a resolved parent without inheriting impossible private obligations. If all dummy progress were forbidden by Prefix Retry, a single withheld block could halt the lease and its successors. The retry guard only constrains real votes.

## 4. Which Prefix Retry guarantee is feasible?

### 4.1 The literal guarantee fails under two independent promises

The rule in [Scheme B §3](04_long_leader_simplex_en.md) protected a notarized list $X_v$ as the prefix of the **first** real replacement if v was omitted and the same leader continued. Consider the following execution.

1. P is decided. A gets $\mathrm{NC}_1$ for $[a,b]$ on P. AC1 is delayed.
2. With $W=2$, A executes locally and obtains $\mathrm{NC}_2$ for $[c]$ on block 1. AC2 arrives.
3. AC1 remains absent. Neither real path is eligible. Both views get DC. A attempts to continue on P.

The first real replacement would have to start with both a and c. This is impossible for $a\ne c$. With the additional same-parent requirement, the obligations also demand different parents. Even a verifier holding all transaction bytes cannot solve this. Verification cost and inconsistent promises are separate questions.

The dilemma is conditional. If A can always repair block 1 and keep its chain, there is no conflict. A protocol can also refuse every replacement and wait for a different leader. It cannot promise unrestricted same-leader recovery, literal first-place retry for every independent NC, and arbitrary loss of speculative prefixes all at once.

### 4.2 Four useful contracts

| Contract | What a client learns | What happens after the two-block loss |
|---|---|---|
| One protected batch | Only one incompatible NC gets the special first-replacement right. Others carry ordinary conditional view evidence | Retry $[a,b]$ first. c had no first-place promise |
| Fixed logical batch ordinal | The batch at ordinal j in this lease, if reached, has exactly the quoted count and root | Retry $[a,b]$ at ordinal 1, then $[c]$ at ordinal 2 |
| Transaction stream | Raw transaction occurrence at position t in this lease, if reached, has the quoted bytes | Retry $[a]$ then $[b,c]$, or $[a,b,c]$ if it fits |
| Full cumulative catch-up in the next block | The first replacement contains the entire missing ordered suffix | Pack $[a,b,c]$ into one block. Requires the bytes and enough block capacity |

The last three change the original promise. c follows b and is not independently first. The last contract requires a bound on the total **rollback suffix**, which can exceed the unavailability window because even available but unfinalized blocks may be skipped. Never assume W alone makes that suffix fit.

**One protected batch.** To preserve the literal contract, issue it on an already decided parent and refuse to grant a second incompatible right until the first has been discharged by a decision or a publicly specified release. Mark protection in the signed proposal before votes. Enforce the original same-parent and prefix test on every real vote that jumps over a protected attempt, including a replacement that itself has no protection. Persist obligations even for a single vote. Timeout is not a release. Later headers can use Scheme C without selling the same promise again. The first-replacement proof uses the intersection of the old and new NCs.

**Fixed batch ordinal.** Fix a lease base and number actual blocks after it, independent of view and slot. A voter records $(j,m_j,R_j)$ at its first real vote for ordinal j and only votes again at j for identical count and root. The ordinal must be derived from the proposed real ancestry. A new slot, transport or authenticated proposal may carry the same batch. Two NCs at j intersect in an honest voter, so they cannot quote different lists. Protect all ordinals, including unfinalized ones. A candidate at ordinal 2 must prove an NC at ordinal 1. This is the cheapest header-only choice and forbids re-batching. An honest leader keeps the bytes for every issued batch until discharge. It does not wait to learn that a private NC exists.

## 5. One commitment can merge order and retry

The flexible alternative is a single append-only log of transaction **occurrences** inside the lease. Blocks choose cuts in that log. On a rollback the cuts can move. The committed order of any two positions that survive cannot change. No execution data enters the log.

### 5.1 Header and witnesses

Fix a stream domain $D=(\mathrm{chain},\nu,e,A,\mathrm{baseID},\mathrm{rules})$. The base is a resolved authorized predecessor outside the lease. If it is not predetermined, pin one base at the first vote for $(\nu,e)$ and refuse to switch it within that lease. Do not let a proposer evade earlier locks by selecting a fresh base ID as a new voting namespace.

Let $S_v$ be the concatenation of real lists after the base through proposal v. Its signed stream endpoint is $T_v=(n_v,R_v)$, where $n_v=|S_v|$. For clarity this R is a **cumulative** order root, distinct from the batch root in §4. The parent endpoint is $T_u=(a,R_u)$. The proposed block appends the interval $[a,b)$ with $b=n_v$. Its header binds

$$
(D,v,u,ph,k,p,T_u,T_v,b-a,s,\gamma,C_\gamma,\mathrm{historyDigest}).
$$

The first block starts at the public empty endpoint. Require $b\ge a$, declared limits, a genuine parent endpoint and a canonical append witness. A zero-length interval makes no progress on transaction obligations. Hash canonical, length-delimited bytes with domain, absolute stream index and separate leaf/internal-node tags. Exclude view, physical slot and delivery profile from leaf identity, otherwise a retry would change the root. Bind those fields in the signed header.

**How a voter checks without a body.** Use an ordered append-only Merkle tree with signed sizes and roots. A consistency proof from $(a,R_u)$ to $(b,R_v)$ authenticates that the first a leaves are unchanged. A light client verifies its own inclusion at position t against $T_v$. One inclusion proof does not prove a whole prefix. Two unrelated ordinary hashes also do not show a prefix relation. See [RFC 9162 §§2.1.3–2.1.4](https://www.rfc-editor.org/rfc/rfc9162.html#section-2.1.4) for the tree and consistency proof primitive. Its logarithmic hash witnesses do not provide data availability or a view-change protocol.

The following construction uses subtree hashes without transaction execution.

- Represent the prior prefix $[0,a)$ by the roots of its canonical aligned power-of-two subtrees. Check their fold against the signed prior root. Supply the canonical subtree roots covering $[a,b)$. Merge adjacent equal-sized aligned siblings in order, and fold the resulting frontier to verify the new root. Sizes determine the layout. For empty and equal lengths enforce the canonical empty root or equality directly.
- Bind the new interval roots, endpoints, framing, count and byte length to the proposal. At AC time require evidence that the exact bytes recoverable under $C_\gamma$ generate those interval roots at those indices. Full holders can recompute them. With coded shards require a sound linking proof or a separate authenticated verification of the relation. No such link follows from a plain Merkle proof for one shard.
- The same endpoint pair can be used by the order proof, the retry check and the AC statement. A cumulative root need not replace the data commitment. It can replace a redundant per-block order root when interval membership and the link are proved this way. A transaction's promised position is absolute within D, even when its block-local index changes.

Before AC a malicious endpoint may have no valid full opening. Assume the proof system is sound against adversarially chosen roots, including consistent projections of any authenticated leaf at a common index. If an endpoint is unopenable, comparison can constrain future votes but cannot recover its data. A malformed offer may block further real proposals during A's own lease. This is why the claim is conditional, and why termination of the lease must not depend on that leader supplying its missing data.

### 5.2 The additional proof that resists hidden NCs

Checking extension of the proposed parent alone is insufficient. After a rollback the parent may be short. An adversary can show an NC for $[a,b,c]$ to one user while proposing $[a,z]$ on a path back at $[a]$. Both extend the parent. They disagree about position 1.

Each honest voter i keeps a durable longest endpoint $L_i$ for the lease, initially empty. Before **any** real vote for T require a proof of

$$
\mathsf{Comparable}(L_i,T) \iff
\begin{cases}
\mathsf{Extend}(L_i,T),& |L_i|\le |T|,\\
\mathsf{Extend}(T,L_i),& |T|<|L_i|.
\end{cases}
\tag{P-stream}
$$

Here length denotes the signed leaf count. Equal lengths require identical roots. Keep the longer endpoint before signing. Never lower it on rollback, DC, a smaller window, restart or a shorter retry. The record is indexed by the fixed lease, not by the latest fork, encoding or window generation. The leader need not know which NCs were privately assembled. It must retain the stream and the ability to produce proofs for earlier signed offers. A voter can announce its prior endpoint, receive a tailored consistency proof, or use cached witnesses. Bind that proof to the exact two endpoints. Different witnesses do not change the vote subject. A missing witness prevents a real vote, not a dummy vote.

The check against the actual parent and the check against $L_i$ can share a witness if the endpoints coincide. They do not generally coincide. Checking only the last proposal seen is unsafe. The sequence $[a,b,c]\to[a]\to[a,z]$ would pass adjacent comparability checks. Retaining $[a,b,c]$ rejects the last proposal. Shorter retries are essential if the full lost suffix no longer fits one block.

**Theorem.** In one fixed domain with the stated quorum, any two real NC endpoints are prefix-comparable. If a client proves position t under one NC, every adopted same-domain prefix of length greater than t contains that same occurrence at t.

*Proof.* Each voter signs a family of prefixes of its longest signed endpoint. A shorter accepted endpoint is a prefix of the retained one. A longer one extends it and therefore contains all prior prefixes. This proves the invariant inductively. The two NC signer sets intersect in at least $2q-n>f$ members. An honest one signed both, so their endpoints are comparable. The parent append check connects each chosen interval to its parent. The recursive AC check identifies the actual bytes of each adopted interval. Thus an authenticated common position cannot differ without violating a proof or commitment assumption. The argument includes undisclosed NCs. ∎

The same argument covers an earlier adopted chain that was already long enough when a delayed receipt appeared. It does not imply that the decided stream will ever reach t. A lease may end early, a hidden suffix may be unavailable, or the leader may propose only empty lists. Require sustained data service, compatible state-ready construction, inclusion progress and lease time for a deadline claim. Order positions alone do not preserve transaction validity, execution success, a timestamp or a receipt.

**Client contract.** Let $S_{\rm dec}^D$ denote the stream contributed by this lease in any compatible decided history. For an authenticated occurrence $(D,t,x)$, the safety claim is

$$
\lvert S_{\rm dec}^D\rvert>t\quad\Longrightarrow\quad S_{\rm dec}^D[t]=x .
$$

To conclude actual inclusion add $\exists T<\infty:\,|S_{\rm dec}^D(T)|>t$. This is an independent progress condition. A later lease's bytes do not count toward that length.

### 5.3 Replaying the failure in §4

Use zero-based offsets. Votes for the old path commit $T_1=[a,b]$ and $T_2=[a,b,c]$. After two DCs, on a new view the leader proposes $[a]$ from the base. Voters with $L_i=T_2$ verify $[a]\preceq T_2$ and keep $T_2$. The next proposal appends $[b,c]$, restoring $T_2$ exactly. Appending $[z]$ instead fails. Both new blocks require their own time checks and data witnesses. The old AC for the interval containing only c cannot certify the new interval $[b,c]$.

If A actually lost b, no hash witness can recreate b. A cannot advance past that missing position under this promise. The options are retrieval, waiting, or ending the lease with an explicitly unfulfilled suffix. Selling an unconditional cross-lease right from bare NC is unsound.

**Hash-only example.** Write $A_0,B_1,C_2$ for the domain-separated leaf hashes of a, b and c at indices 0, 1 and 2. Write $H$ for an internal-node hash. The endpoint of length three is $R_3=H(H(A_0,B_1),C_2)$. A voter that retained $(3,R_3)$ can check a shorter retry $(1,A_0)$ using the two sibling hashes $B_1,C_2$, with no transaction bytes. On appending the interval $[1,3)$ it recomputes the same root. A proposed length-two endpoint $U_2$ has to satisfy $H(U_2,C_2)=R_3$ with a valid consistency witness. Replacing b with z would require breaking binding. These hashes do not give the voter b or c. The AC still has to tie the new recoverable interval to those precise leaf commitments.

### 5.4 How much can be merged?

One range AC can advance several positions if it proves availability of the entire contiguous ordered interval and its mapping to **each** signed block, including its decoding parameters and unambiguous boundaries. A verified collection of individual ACs can also be compressed by an appropriate proof. A signature over the latest cumulative root alone gives no evidence that anyone stores earlier bytes. A common codeword spanning several blocks changes the independently recoverable unit. It can delay the first AC until the batch closes.

A storage vote can be fused with a later consensus message only if the signer has already validated and stored the data it acknowledges, the signed statements are unambiguous, and the distinct qualifying signers satisfy both thresholds. Requiring every earliest header vote to be a storage ACK would remove the zero-shard fast path. The most useful merger is **one order log, two separate facts**: an order certificate and evidence that bytes for a specified part of that log are retrievable.

## 6. Throughput and a dynamic W

### 6.1 How many positions actually help?

On a healthy, unrebranched path let $P_j$ be the proposal release time. Let $N(j),E(j),A(j)$ be the absolute times at which A has the NC, finishes executing block j and verifies its AC plus the data link. Define $Q(j)=\max_{\ell\le j}\{N(\ell),A(\ell)\}$, with the anchor already ready. With total window $W\ge1$ and minimum pacing interval $\tau$, a lower bound for fresh headers is

$$
P_j\ge\max\{P_{j-1}+\tau,\ N(j-1),\ E(j-1),\ Q(j-W)\}.
\tag{T}
$$

Terms before the anchor are omitted. The last term releases credit. It is deliberately absent as an immediate-parent requirement when $W>1$. The leader must still execute the immediate parent and see its NC. Count construction, first-receipt limits, permitted slots and any cursor or byte limits separately. An AC-first proposal in a fully certified path is a separate admission case.

For constant delays $n_0,e_0,d_0$ from release, instantaneous remaining work and no competing bottleneck, take equality in (T). The steady mean interval is

$$
I(W)=\max\{\tau,n_0,e_0,d_0/W\}.
$$

*Derivation.* The recurrence has a one-step bound $g=\max(\tau,n_0,e_0)$ and a W-step bound $d_0$. Iterating each gives the respective lower bounds on the mean. Conversely the evenly spaced schedule of interval $\max(g,d_0/W)$ satisfies both. Individual gaps of the earliest-release schedule can differ. The smallest W that eliminates the DA delay in this model is $\max(1,\lceil d_0/g\rceil)$. To meet a target interval $\tau$ also require $n_0,e_0\le\tau$.

With $\tau=10$ ms, $n_0=4$ ms, $e_0=3$ ms, $d_0=18$ ms and 2 ms from eligibility to final proof, the following times are relative to the first release. They are calculated examples.

| W | Releases of blocks 1–4 | Fast claim for 4 | Final proof for 4 | Steady interval |
|---:|---|---:|---:|---:|
| 1 | 0, 18, 36, 54 | 58 | 74 | 18 |
| 2 | 0, 10, 20, 30 | 34 | 50 | 10 |
| 4 | 0, 10, 20, 30 | 34 | 50 | 10 |

Block 1 still finalizes at 20 ms. The improvement for block 4 comes from earlier release and less queueing. W does not shorten an individual 18 ms data transfer. With 10 ms pacing a transient 35 ms first AC can justify W = 4 to absorb that delay, provided capacity is available. A persistent 35 ms **serial service cost per block** cannot be absorbed at 100 blocks/s by any window.

For average offered work $\bar b$ bytes per block on a bottleneck of useful capacity U bytes/s, require $\bar b/\tau<U$ with $\tau$ in seconds, and a similar condition on A's execution and B's replay. Repeatedly increasing W beyond this point only grows the queue or the speculative loss on failure.

### 6.2 Two limits and one clock

**Consensus hard limit.** Let $r=L-((v-1)\bmod L)$ count remaining views including the proposed one. Fix a maximum $W_{\max}$, byte limit and a reserve of $g_{\rm tail}$ final opportunities in the public lease rules. One simple public taper is

$$
W_{\rm hard}(v)=\min(W_{\max},[r-g_{\rm tail}]^+).
$$

If $g_{\rm tail}=1$, the penultimate view admits only Scheme B depth and the last view requires a fully certified path at admission or dummy progress. If pre-certification is impractical set $g_{\rm tail}=0$ and require only that the last proposal have no unresolved parent. A public taper is optional. It trades some tail utilization for a verifiable bound on what may be put at risk. It does not force outstanding ACs to arrive.

**Leader target.** Only the leader computes a network-adaptive target. Nodes do not reject the same valid history because they measured different RTTs. If the system needs a hard common response to measured conditions, it must first define an agreed, authenticated, lagged input. A Byzantine leader can ignore a private target but cannot exceed the per-path admission checks with a valid NC.

**Time reserve.** Remaining views do not measure remaining time. Use a conservative soft cut estimate $T_*$ bounded by the earliest applicable signing stop, expected handoff and known control events, in one time coordinate. Include clock and estimation uncertainty. The estimate is a scheduling aid. An unannounced Force may always beat it.

### 6.3 An explicit control policy

Let $\tau$ be the target spacing. For each delivery profile $\gamma$ and size class, estimate the following quantities at each control epoch.

- $D^0_\gamma$, a healthy low-queue time to usable AC at the required voters. Include serialization and validation. Measure completed **contiguous** service and separately measure ACK delays for out-of-order bodies.
- $C$, an adaptive byte allowance for outstanding dispersal work on the congested link, with per-link copies when resources differ. Charge actual outgoing copies, proof bytes and expected repair, not only logical block size.
- $b_\gamma$, the expected bottleneck bytes of a typical new proposal, and $B_{\rm live}$, still charged work. Track old abandoned traffic until actually canceled or served. Do not count a repeated ACK twice.
- The oldest unresolved prefix age, observed queue delay above baseline, repair rate, B's missing intervals and remaining execution work. Authentic progress reports guide scheduling. No report from B changes a quorum.

For nonzero $b_\gamma$, with $s_{\rm jitter}$ a bounded time margin, one proposal target is

$$
\begin{aligned}
W_{\rm need}(\gamma)&=\max(1,\lceil(D^0_\gamma+s_{\rm jitter})/\tau\rceil),\\
W_{\rm net}(\gamma)&=\lfloor C/b_\gamma\rfloor,\\
W_{\rm send}(\gamma)&=\min\{W_{\rm hard}(v),W_{\rm need}(\gamma),
 W_{\rm net}(\gamma),W_{\rm drain}(\gamma)\}.
\end{aligned}
\tag{C}
$$

Use the minimum net limit across bottlenecks. The counts are planning estimates. On each actual admission also test projected (W), $B_{\rm live}+b_{\rm new}\le C$, the hard byte cap, and the candidate-specific deadlines below. A profile with a large block can fail even if its count fits. If no block fits, lower the size or pace, complete prior work or use separately budgeted pre-dispersal. Zero window never suspends repair, AC forwarding, finalization, dummy progress or existing custody.

**Feedback.** Update at most once per representative feedback interval, using completed observations from that interval. One AIMD-style choice is

$$
C'=
\begin{cases}
\max(C_{\min},\beta C),&\text{persistent congestion},\\
\min(C_{\max},C+\alpha),&\text{clean, window-limited, contiguous progress},\\
C,&\text{otherwise},
\end{cases}
\quad 0<\beta<1,\quad\alpha>0.
$$

A starting example uses $\beta=1/2$ and $\alpha$ one normal block's bottleneck cost. Hold after a cut until feedback for the new allowance arrives. Require distinct high and low thresholds for sustained queue delay and repeated repair. This borrows the additive-increase and multiplicative-decrease intuition from [RFC 5681 §3.1](https://www.rfc-editor.org/rfc/rfc5681.html#section-3.1). An AC certifies distributed service, not an individual packet delivery.

**Separate loss of availability from congestion.** If the first hole expires its repair budget while later ACs arrive normally, freeze new debt, repair that hole using other holders, then let the view timeout and recovery rules operate. This might be withholding. Do not reward it by raising $D^0_\gamma$ or issuing more headers. A stable change of propagation delay without increasing queues may instead merit a larger baseline window. Observing an AC delay increase from 18 to 38 ms after queues form is not a reason to double W.

### 6.4 Computing the drain limit with the successor

A pipeline can be clear of AC debt while B is behind on all the data. Therefore track B separately. For the selected path, let $R_i^B,U_i^B$ be the times B obtains and verifies body i and its other inputs, and let $e_i^B$ be serial execution work. The earliest state completion under the model of [§5.1 of the earlier note](04_long_leader_simplex_en.md) satisfies

$$
T_i^B=\max\{T_{i-1}^B,R_i^B,U_i^B\}+e_i^B.
$$

Given a possible cut at J and a target readiness time $T_{\rm goal}$, each body and its inputs must be available at B by

$$
d_i^B=T_{\rm goal}-\sum_{\ell=i}^{J}e_\ell^B .
$$

Take $T_{\rm goal}$ as a target last-A decision time plus the allowed gap and keep a separate absolute-time budget. Count checkpoint readiness and any replay from a different branch. Prioritize the most urgent missing predecessor, not the newest header.

A constructive $W_{\rm drain}$ is the largest total exposure allowed by a conservative forecast. For each candidate total debt depth w from 1 through the hard cap, forecast the actual outstanding prefix plus enough releases to reach w at the intended pace, and then stop adding debt. Include existing queues, likely last block sizes and actual or conservative estimates for unissued jobs. Require all three tests to hold for every cut position under consideration.

1. All outstanding NCs, data links and ACs complete by $T_*-\Delta_{\rm final}$, reserving $\Delta_{\rm final}$ for final voting, forwarding and uncertainty.
2. The recurrence for B satisfies the chosen state deadline. Account separately for authority, parent identity, physical slot and any public activation wait.
3. Enough time remains to accept the proposed header and complete its intended transfer. Use per-resource reservations if the same upload is shared by B and the custodians.

Use zero if no positive exposure passes. If existing debt already exceeds the candidate, stop new debt and drain. Do not pretend that testing a smaller w cancels existing work. For a cheap conservative screen, with remaining DA serialization work $Q_D$, guaranteed reserved service $U_D$, fixed residual delay $\ell_D$ and time t, admit new DA work b only if

$$
t+(Q_D+b)/U_D+\ell_D+\Delta_{\rm final}\le T_* .
$$

This is a sufficient serialization budget for the stated single-resource model. It says nothing about an unmodeled queue at B. Under uncertain cuts use multiple cut scenarios, and avoid reliance on a claimed deterministic forecast after a partition.

**Example.** Let $W_{\max}=6$, $g_{\rm tail}=1$, $\tau=10$ ms, a clean AC budget of 28 ms including jitter, and a network allowance of four typical blocks. In the middle of the lease with ample drain time the target is 3. Congestion halves the allowance to two blocks. With two views left the public taper is 1. In the final view it is 0. A large body or slow B can force a smaller target earlier. The same policy applies to a 500-view lease and a 1000-view lease, but their accumulated backlogs may differ.

## 7. Boundary and design choice

At a scheduled boundary reject unresolved parents from the outgoing lease. A new leader needs a resolved, authorized history and local state, not every old replica's full body. It may repair an eligible branch or use a certified dummy path, subject to all earlier final evidence. A branch abandoned by local policy is not a public cut. An in-context leader switch retains order safety and the duties attached to old decisions.

For a region, committee or cid change, use the [public rotation rules and limits](04_long_leader_simplex_en.md). Force preserves the accepted public prefix. RESUME uses the exact derived cut and may replace a suffix. Clear speculation on incompatible branches, preserve historical evidence, and never carry an uncertified transaction promise across a cut by default. An inherited stream needs a unique transferred endpoint, available bytes, a matching execution basis and new authority. An old committee's hidden NC is insufficient. Any forced replay whose slot changes transaction admissibility requires the explicit expiry or penalty policy of the earlier note.

**My choice.** Use W = 2 as an illustrative start only when about two proposal intervals cover healthy AC latency. First use fixed batch ordinals and exact root matching. Add the stream variant when size adaptation or splitting during recovery justifies it. If needed, use a separate profile for one literal first-replacement promise. Do not stack it on arbitrary re-batching without checking compatibility. Use the byte controller to protect queues and the drain test to protect rotation. Keep $W=1$ as a low-risk operating mode and $W=0$ as a drain mode.

The model gives conditional ordering, availability, retry and local progress arguments. It does not prove end-to-end partial-synchrony liveness of a new pacemaker across changing committees, optimality or stability of the controller, or bounded completion under arbitrary withholding. No simulation or performance measurements are used here.
