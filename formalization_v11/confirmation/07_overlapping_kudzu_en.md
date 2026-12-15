# OK-1 · Overlapping Kudzu v2 instances for a long sequencer lease

2026-12-14 · [中文](07_overlapping_kudzu_zh.md) · [OS-1](06_optimized_simplex_en.md) · [Kudzu v2 source map](02_kudzu_v2_zh_v0_1.md) · [Experiment](../../poc/kudzu_variant/README.md)

**Decision.** Keep the order-only object, storage certificates, v11 slack and producer execution rule. Change what a Kudzu instance chooses. Each instance can adopt an entire exact prefix of one producer's lease. Its proposal can be in flight while the preceding instance is still gathering votes. A client waits for evidence to cross the network. A healthy producer can issue the next offer after local execution without waiting for that evidence. The price is an extra certification step, an all-to-all control path and a more rigid retry rule.

This is a new regional protocol with a Kudzu one-slot voting rule. It is incompatible with the native wire format and its timeout has different semantics. Below, *decide* means regional ordering, including recoverability under the stated storage assumptions. All safety claims are relative to one authorized context unless public replay is explicitly mentioned.

## 1. What actually costs a round trip

In [Kudzu v2 §§3–5](https://arxiv.org/html/2505.08771v2) First includes Notar and the voter's own certified fragment. A complete real parent needs a notarization, a reconstructed and checked payload and the earlier path. A good slot can fast finalize from First, or exit on completion and gather Final later. If A leads again it still needs a complete parent. In [OS-1 §4](06_optimized_simplex_en.md) A can outrun missing ACs but the next proposal still needs the preceding notarization certificate (NC). At 10 ms pacing, a 15 ms quorum return gives at most about 67 proposals/s on either serial dependency even with free execution. It does not prove a universal 15 ms lower bound on distributed computation.

| Intervention | Effect on a single offer | Effect on spacing and risk |
|---|---|---|
| Remove receipt, tx validity and state commitments | Saves verification work when it was on the critical path | Sustained execution at A and B still matters |
| Native First on a bare hash, then wait for AC | Dangerous even if Final checks AC | A uniform First with missing data need never unlock. Unilateral timeout can conflict with delayed fast evidence |
| Pre-certify data, then run a serial small-payload chain | Safe with complete ancestry and deterministic evidence | Still pays the previous NC. A useful control |
| Range of up to K offers per serial vote | Amortizes the parent wait over K, with up to K−1 offers of fill delay | Simplest fallback if one can tolerate bursty decisions and insists on the original slot interpretation |
| Independent cumulative instances, multicast PC and AC | Positions become conditionally known before availability. Direct finality may be slower on small inputs | No parent NC on the issue path. Exact prefix, bounded resources, stronger coordination at lease end |
| Faster networking or a smaller fast quorum | Topology can improve the relevant order statistic | Lowering the threshold alone breaks the Kudzu argument. Measure slow fallback as well |

For example, at n=15, f=4, p=1 even 13 First signatures leave room for six observed First votes elsewhere via equivocation, sufficient to trigger the second look. A q-Notar set need not itself be single-choice in plain Kudzu. The design below gets prefix uniqueness from an independent quorum. It does not infer it from notarization.

## 2. Objects and assumptions

### 2.1 Configuration and time

Fix a canonical authenticated descriptor, its digest cid, one anchored single-level history, a committee of n equal voters, registered keys, bound f on static faulty voters, parameter p, a schedule of lease leaders A, B, … and length L (500 or 1000 attempts in the target profile). Include the execution basis, input policy, encoding, resource limits, custody obligations, grid, authority and signing interval. Count distinct registered identities for each exact statement. Require

$$
n\ge 3f+2p+1,\qquad q=n-f-p,\qquad d_K=f+p+1,\qquad r=n-p .
$$

For 15/4/1 these are q=10, second look at 6 and fast at 14. For 5/1/0 they are 4, 2 and 5. The q for PC is chosen to equal q for Notar. It satisfies $2q-n\ge f+1$. Assume authenticated communication, unforgeability, protected historical keys, canonical length-delimited serialization, collision resistance, binding commitments, sound proofs and independent persistent signing state. Safety tolerates arbitrary delay. Retention and eventual service are separate assumptions.

An instance key is $(cid,e,i)$, lease e and index $1\le i\le L$. **All proposed bases for the same key compete in the same vote namespace.** Timeout has no base. Different cids cannot be mixed. Physical grid slot k increases strictly along a real path, including transitions between leases. The actual ordinal m counts only real blocks. There is exactly one real object type. A timeout certificate (TC) concerns a voting attempt. It does not create an idle marker, delete data or advance the grid.

Import [v11 slack](../00_arch_zh_v0_1.md#L507) as in [OS-1 §1.3](06_optimized_simplex_en.md). Honest continuous nondecreasing clocks have at most 50 ms absolute error. For the signed issue sample u and first authenticated matching header receipt c, in ms, require

$$
c-150\le t^*(k)\le c+120,\qquad c-120\le u\le c+100,\qquad c<S_{\rm stop}.
$$

Here $t^*(k)=T_0+10(k-k_0)$. Persist c keyed by instance and header identity on first arrival, even if a predecessor is missing. Check at Preview. PC is public evidence of timely endorsement by at least q−f honest voters. Late recipients use that evidence. Timers, data and resends cannot refresh c. With an assumed 20 ms bound from sampling to header arrival, $t^*(k)\in[u-30,u+20]$ suffices for the numerical bands since $c-u\in[-100,120]$. Recheck entered, open, authorized, clock-safe and $S_{\rm start}\le C_i<S_{\rm stop}$ at **every** new protocol signature and issue, including timeouts and supplements. Stop is irreversible. Certificates can assemble later. Serving already signed evidence and retained data continues.

### 2.2 Headers, exact retry and position

The first base is the authenticated anchor. A later base is an admissible cut in §5. Let $x_0$ commit to that selected history, including prior lease cuts and the execution reference. For each offer define

$$
H_i=(cid,e,i,x_{i-1},k_i,u_i,\text{profile},\text{length},\text{count},\text{orderRoot},\text{dataCommit}),\qquad x_i=H(\text{domain},H_i).
$$

Use independent domains for the issuer signature on $x_i$, Preview, STORE with assigned index, LINK, First, Notar, Final, timeout and external receipts. The issuer signature is also authorization to vote on this exact proposal once qualified. Exclude signature subsets, interchangeable proofs and arrival order from history identity. Bind ordered, framed opaque occurrences with indices and count. Fixed bounded decoding must assign *every* permitted byte string a deterministic outcome, including malformed user inputs, under the authenticated external inputs. Unexecutable entries may consume resources and yield a defined failure or no-op. An EVM revert is not evidence of misconduct. No vote checks execution, transaction validity, receipt or state root.

**Preview.** On a valid signed header, verify the base, exact consecutive authenticated header chain, fresh receipt test for this header, slot, issuer, profile and size bounds. Persist and multicast at most one Preview per key. An honest signer retains its longest endorsed sequence in this lease and endorses only comparable sequences with the same base, including across restart or attempted rebase. Out-of-order headers can wait for authenticated predecessors. No AC or parent NC is needed. A PC is q Previews on the same $x_i$. The protocol requires a PC **at every index** in an eligible prefix.

A user needs the issuer, PC, authenticated ancestry and index opening or full ordered list. This promises the exact position and block identity **if that index is reached in this lease**. For a named grid slot suffixes of this lease cannot substitute another block there once the preceding exact path is enforced. No promise survives a truncation followed by a different lease using that slot. The promise includes neither data recovery nor execution. A later endpoint retains the entire old block and its slot. Repacking a failed block as the leading transactions of a new block, as in OS-1, is deliberately unavailable. If a poisoned prefix cannot be recovered, abandon the suffix at a certified boundary. An equivocal leader can deny service for its own lease.

### 2.3 Dispersal, validity and repair

A releases header and data in parallel. Storage and Preview are independent. Under a separate custody fault budget F among N custodians, a full AC needs signed STORE attestations from at least F+1 distinct custodians, promising checked durable full copies. At least one is honest. Progress requires N−F ≥ F+1. Check exact length, framing, order and data commitment before signing STORE. A coded AC needs a distinct assigned valid shard per STORE, with reconstruction threshold d and certificate size a satisfying

$$
d+F\le a\le N-F .
$$

Require in addition a sound encoding-to-content link. The reference profile requires F+1 distinct registered LINK signers from those N custodians under the same fault bound, each reconstructing, checking the bytes and order, re-encoding and matching the commitment before signing. An assigned opening alone cannot exclude malformed coding. Here N=15, F=4, d=5, a=9 and five LINKs. **d and $d_K$ have different jobs.** Each certificate binds the exact header and profile. Honest custody requires durable retention and service until a separately certified durable replacement or the end of every promised retrieval period. Assume these periods cover all admissible decisions and subsequent retrieval, including late assembly. Recovery needs eventual honest responses and enough bandwidth. Targeting a subset first needs fallback to all eligible participants for progress under failures.

Define $Q_i$ as the verified selected base and signed sequence $1..i$ with PC and AC at **every** index and all structural checks. Cache each valid incremental extension. This is a public predicate independent of private locks, local execution, fresh clocks and the current sender. A voter may have zero body bytes. It still needs actual certificate verification. Retrieve missing headers, votes and proof material by digest. Every honest real First/Notar and every reported certificate must make the full validating evidence repairable, via retained objects and reliable relay under the progress assumptions. Missing evidence is WAIT. Cache variants by authenticated digest, bound untrusted input and prioritize old gaps and repair. Never count signatures for different statements together.

## 3. Voting, resolution and decisions

Instantiate one independent Kudzu slot with a fixed synthetic genesis per $(cid,e,i)$. Its real payload is the certified descriptor $Q_i$ identified by $x_i$. The physical history is inside the descriptor. There is no inter-instance parent NC check. Parallelize slots and use separate release and timeout schedules. Every index must eventually activate and time out even if nothing is offered. Configure a lease start, opening cadence, deadline slack and wall-clock drainage budget. Reaching a future array index on the wire cannot authorize early signing. An honest issuer can send speculative headers subject to §4. Real First requires an open attempt and $Q_i$. The schedule may open all bounded slots at lease start with staggered timeouts. The timer runs even when the issue window is exhausted.

For each key keep its durable opening and deadline, first-seen map, First choice, set of sent Notars, Final choice, second looks, exit and certificates. Treat a valid signed First as two separately verified statements from the same voter, First and its matching Notar. Record at most one First per identity in the local split map. Deduplicate supplement and embedded Notar by signer and subject. A certificate can also be verified independently of a local first-seen equivocation. Honest real First and Notar attest verified $Q_i$. Evidence can arrive separately. Count only valid real proposals with their proofs for real actions. Use the following priority among enabled actions, rerunning after new evidence.

1. If still active, no First yet and $Q_i$ is ready before the deadline, multicast First(real) including Notar(real). At or after deadline while still active with no First send First(timeout) including Notar(timeout). No second First. A timeout First signs no Final for a real value.
2. On $Q_i$ and q distinct Notar(real), record Complete(i). On q Notar(timeout), record TC(i). On either proof exit once and relay evidence. Prefer Complete on a tie. On successful exit send Final(real) only if every own Notar was for that real value, allowing an empty set. Freeze all further voting for this key after the exit action. Never sign a different Notar after Final.
3. While active after First, on $d_K$ distinct First(real) for one eligible value take a second look. Verify its portable evidence and multicast Notar(real) if not already sent, including after a timeout First. A missing object triggers repair. No new private time, Preview or execution test applies. In contrast to native data reconstruction, structurally invalid descriptors never qualify as real inputs. Honest real First already guarantees a publicly valid descriptor. A set of $d_K$ includes an honest signer.
4. While active after First, if the total distinct First count less the largest real First count is at least $d_K$, multicast Notar(timeout) once. Use zero for an absent real maximum. Timeout after real First requires this evidence. Local delay alone cannot trigger it.
5. Keep learning after exit. A **direct decision** requires Complete(i) and either r matching First (fast) or q Final (slow). A fast bundle supplies its own q Notars. A slow certificate needs the separate Complete proof. On decision adopt the entire exact certified history, including the selected base. Mark previously unseen ancestors decided by coverage. Extend by identity, never by matching length alone. TC and Complete may coexist, so do not drop delayed decisions or control evidence merely because a cursor advanced.

| Client evidence | Statement |
|---|---|
| Issuer and opening | Attributable offer |
| PC and opening | Position if reached in this lease. Can still disappear |
| AC and verified link | Eventual data access on the custody assumptions |
| Complete | Eligible to carry over. May coexist with TC. No unconditional inclusion |
| Direct decision or authenticated coverage | Fixed regional order plus recoverability. Requires an opening to identify a user's occurrence |
| Local replay, signed receipt, authenticated state, public inclusion | Separate claims, none implied by a regional timestamp |

## 4. Issue window and cost

Before releasing i, an honest A has fetched and executed its selected base and every actual preceding entry on the proposed path, including speculative ones. Persist and sign one chain. Issue the next header after predecessor execution, pacing and legal grid selection. Stream bodies and inputs to B concurrently. A voter cannot prove A actually did this work. Do not penalize a user solely because a later state-dependent retry failed. Objective signed false receipt claims need the exact branch, input position, signed claim, ordering proof, data opening and authenticated replay or sound execution proof. Slashing needs external custody and adjudication. No economic assumption enters safety.

Use a hard cap W on exposure. Let b be the greatest contiguous index through which the issuer has Complete for **every** attempt. Admit $i\le\min(L,b+W)$ and cap unresolved bytes and queued sends separately. $W=1$ is the serial control. This conservative issuer does not advance b on a TC alone. A delayed Complete can fill the hole. Otherwise stop offering at the cap, continue repair and resolve every timer. No receiver uses the issuer's private b to invalidate evidence. This bounds honest issuance, not a Byzantine sender's memory footprint. Enforce per-peer budgets, lease and proof size limits independently.

For target spacing $\tau$ use an initial $W=\lceil R_{\rm complete,p95}/\tau\rceil$ clipped to the hard cap. Estimate using observed release-to-Complete, including queueing and AC. Increase by one after a clean measurement epoch with persistent window stalls and spare capacity. Halve on rising queues, repair debt, misses or successor backlog, rounding down with minimum one. Near the end also cap by the unissued indices and keep outstanding work within B's predicted execution and transfer deadlines. A reduction below current exposure pauses release. Keep voting and serving. This is a scheduling heuristic with no stability claim. Increasing W cannot repair a saturated NIC, unavailable bytes or a slow executor.

With identical isolated Complete delay R, constant execution E and spacing floor $\tau$, the ideal interior gap is

$$
g^*=\max(\tau,E,R/W).
$$

Indeed $s_i\ge s_{i-1}+\max(\tau,E)$ and $s_i\ge s_{i-W}+R$. Uniform spacing at the maximum attains both. Add a sustained service lower bound $b_l/C_l$ for each shared link l with bytes per block $b_l$ and service rate $C_l$. Real queues make R endogenous. At R=24 ms, E=1 ms, $\tau=10$ ms, W=1,2,3 give 24,12,10 ms. This calculation describes spacing, not a 10 ms decision.

Let $U_i$ be the time enough actual voters have all $Q_i$ evidence including the slowest required ancestor. With one-way delay bound $\delta$ and clean votes, fast is by $U_i+\delta$ given r actual First broadcasts at $U_i$, slow by $U_i+2\delta$ given q clean First and subsequent clean exits. These bounds require the observer to receive and verify all supporting evidence by the corresponding deadline. With simultaneous release, timely full custody and direct multicast, $U_i$ may be about two hops from issue, so about three hops fast or four slow. Coded repair and LINK can add hops. A collector rebroadcast can add another. Native [Kudzu v2 §5](https://arxiv.org/html/2505.08771v2) can win on single-block latency with its two-hop good case. For each occurrence measure the first actual covering decision over all descendants, plus its own direct path separately. Report offer gap, decision gap, blocked issue time, skipped offers, unresolved attempts, byte load, client location and observation cutoff. Bursts with zero internal decision gaps are not steady arrivals.

## 5. Same-committee rotation and security

### 5.1 Proof carried by the next producer

A valid cut through lease e has one of two forms.

* Select $j>0$ with Complete(j) including its recursively validated predecessor cut and exact first j headers. Supply a TC for **every** $j<i\le L$. A higher endpoint does not need NC or TC for lower covered indices.
* Select $j=0$ with TC at every index and **any** recursively valid predecessor cut. For the first lease use the anchor.

Hash the semantic predecessor identity, lease, j and chosen endpoint or empty tag. There is no dependence on which signatures transported a proof. The next offer commits to this cut. A proposer can select its highest known Complete once every larger index has TC. A verifier checks the submitted proof without comparing private maxima. Never graft a different predecessor onto a nonempty cut. In particular an empty lease cannot reset previously decided history. No cut is itself a decision. Two cuts may differ on undecided suffixes. A later decision makes its own chosen base irrevocable within cid.

Example with L=3. If attempt 1 times out, 2 obtains a fast decision over [a,b] and 3 times out, B must keep both a and b. TC(1) did not decide an empty physical slot. If 3 instead has Complete and TC, B may carry [a,b,c] or [a,b]. Neither a late NC alone nor a local readiness forecast is a reason to discard b. L timeout certificates in the empty case have a real bandwidth and time cost. One timeout cannot certify the rest of a failed lease.

### 5.2 Safety argument

1. **Unique prefixes.** Two PCs at the same key intersect in at least $2q-n>f$ voters. An honest voter signs at most one. Every $Q_j$ contains the PC for every smaller positive index. Hash binding includes the exact base, slots, block boundaries and ordered bytes. Thus any two eligible real prefixes in one lease are comparable. A hidden PC still protects its index. If the domain were reset for each proposed base, two incompatible histories could each get a fresh set of signatures.
2. **Direct decision excludes TC.** With r First for X, at least $r-f$ honest voters first voted X. At most $p+f=d_K-1$ identities can appear off X in any first-seen map. Neither another real second look nor split can justify an honest timeout supplement to X. Missing data cannot invalidate $Q_i$. Thus fewer than q identities can Notar timeout. For the slow path q Final and q timeout intersect honestly. Such a voter would have signed timeout before Final or after exit, both forbidden. This proof includes private certificates assembled later. A timer allowing every X voter to sign timeout merely on missing AC would break the fast argument.
3. **Every cut through e preserves all direct decisions in leases through e and their ancestors.** Induct over leases. The anchor starts the invariant. For any direct decision at i, a valid cut with $j<i$ would need TC(i), impossible by step 2. For $j\ge i$ the exact prefix follows from step 1. Every admissible predecessor contains all earlier direct decisions by induction, even when $j=0$. Earlier tentative cuts need not contain blocks first covered by a later lease. Implicit decisions are ancestors of direct ones. Therefore any two direct decisions, even with different visibility or lease numbers, lie on one chain. This does not require arbitrary tentative cuts to form a chain.
4. **Recoverability.** A full AC leaves one honest complete copy. A coded AC leaves at least $a-F\ge d$ distinct assigned honest holders and at least one honest LINK check. Binding and re-encoding give a unique matching ordered body. Apply to every index and the recursively selected base. Eventual service yields recovery for a finite prefix. No inference follows about B's present execution or an unconditional time deadline.
5. **Crash discipline.** Persist domain, issuance, receipt samples, longest prefix, votes, exit, closure and retained data before effects. Atomically record exit, signing and retransmission obligations. Replay idempotently. A process unable to restore them must fail closed. Never treat switching candidate branches as a new signing instance. Loss of more than the fault budget, mobile compromise of historical keys or a broken retention contract lies outside the claim.

### 5.3 Conditional progress

Assume eventual timely reliable dissemination of signed evidence, repair and timers, fair processing, bounded live work, time to sign before stop and at least $h=\max(q,2d_K-1)$ active honest voters present throughout dissemination and repair. The standard n−f is sufficient. Once a participant exits with a repairable proof, all can learn that resolution. Otherwise all h eventually send First. If $d_K$ honest First match a real value then every active voter can verify it and supplement it, yielding q Notars. Otherwise for each receiver either an observed real count reaches $d_K$ or total minus the maximum is at least $h-(d_K-1)\ge d_K$. More directly, if fewer than $d_K$ *honest* First match any real value, the split bound already holds on the honest subset and cannot decrease when faulty votes are added. All can then Notar timeout. Consequently every index eventually has Complete or TC. Take the largest known Complete, or zero. This gives a cut. Exactly ten active honest voters split five real and five timeout at 15/4/1 can stall with five silent identities. A q-only recovery assumption is insufficient.

A clean authorized lease also needs one agreed-by-issuer base, no prior equivocation by that issuer, available inputs, sufficient storage contacts and enough prompt voters before deadlines. Under those assumptions q clean real First yield completion and clean Final, with fast if r actually First vote. A faulty leader, a PC with missing bytes, overaggressive timers or an expired session may give zero useful output. There is no finite-height inclusion theorem. Relaying whole histories per packet can cost quadratic bytes in L. Cache and repair by digest, bound proof work and budget the TC tail explicitly.

## 6. MegaETH compatibility and handoff metrics

For A→B within cid use §5 and require B to execute the selected path before production. Stream speculative candidates to B throughout A's run. On divergence throw away only incompatible work and restore the last matching execution checkpoint. If B was not a full holder, fetch the missing bodies from the AC signers. For body and input readiness $R_i,I_i$ and remaining serial work $E_i$, the earliest ideal completion is $T_i=\max(T_{i-1},R_i,I_i)+E_i$. To meet target t each input and body must be ready by $t-\sum_{m=i}^jE_m$ and the initial state by $t-\sum_{m=1}^jE_m$. Account separately for contention, base validation, the entire TC suffix, authorization and grid opportunity. Body recovery cannot replace execution. Give B a direct mirror when it shortens this critical path within the upload budget.

Let $F_A$ be the first decision covering the last selected A contribution, even if this is B's decision. Report $(T_B^{ready}-F_A)^+$ and $(T_B^{send}-F_A)^+$, signed overlaps, last A send to first B send, last directly decided A index, selected j, missing proofs and retries. Empty A, no successor or no covering decision require explicit censored outcomes. A zero clipped gap can hide a long handoff. Tapering W cannot shorten a fixed schedule of still unopened timeout attempts.

**Across cids.** Adopt the single-level public projection of [OS-1 §7.2](06_optimized_simplex_en.md), importing all its preconditions and substituting the decision verifier in §3. A cut, PC, AC, TC or NC alone is inadmissible. Replay finalized Espresso and L1 inputs with immutable event ordering and sufficient watermarks. At equal keys process controls by source order, Expire, SessionEnd and then Espresso by index. Missing required public data is WAIT at the same event. An absent authorized plan with complete inputs gives PENDING. G is selected public history, D independently derived history.

* Only an Espresso event may append a complete regional decision with matching anchor, all bodies, interpretation inputs and ancestry. Its first public completion and admission must both precede the session deadline. Every newly covered grid slot including idle slots must be unexpired. Require a strict compatible extension, admit the whole new suffix in canonical candidate order, recheck eligibility after each change and use no later index. Only actual extension across grid gaps covers idle positions.
* At upper-slot acceptance switch immediately and repeat eligible admission at that index. Otherwise SessionEnd keeps the accepted tip or initial anchor, opens the next window after the old upper bound and appends nothing by itself. Late old-context evidence cannot backfill it.
* Force applies to the targeted live branch in NEXT or PENDING. Retain actual last(G), close all old and prepared contexts, use a fresh branch and the OS-1 lower bound $\max(k_G+1,\operatorname{slot}(x+T_{\rm init})+1)$ or PENDING. Local latency cannot justify a public change. Expire at the first uncovered slot in NEXT or PENDING closes the branch and enters HALT. Force cannot revive HALT.
* RESUME needs the authenticated derived cut at the exact finalized L1 control position, including execution reference and next slot. Atomically align G, preserve D, invalidate old contexts and start a fresh plan or PENDING, even from HALT. Check overdue deadlines immediately. No local cached tip can substitute for that cut.

Within a context §5 gives comparable decisions. Given deterministic authorization and the same public prefixes, induction over ordered public events gives identical G. Each same-index iteration strictly advances a finite candidate set. Only the authenticated RESUME rule can replace an accepted prefix. Different committees alone cannot establish continuity. A regional suffix can fail public selection, and an existing native derivation discarding invalid bytes or block boundaries needs a compatible authenticated adapter. This analysis establishes neither native deployment compatibility nor public service liveness.

## 7. Implementation contract

The [consensus experiment](../../poc/kudzu_variant/README.md) targets one fixed authorized lease, one opaque bounded occurrence per block, a fixed leader, 15/4/1, BLS signatures, real full or coded payload handling, Commonware deterministic networking and a constant W. Isolate W=1 versus W>1 with identical authentication, then compare to fixed-leader OS-1 and native controls where observables agree. Distinguish earliest PC, leader Complete, fast, slow and first covering decision. Inspect withholding, missing voters, threshold and timeout schedules, prefix binding and missing ancestry. Keep wire accounting, censored runs, model assumptions and commands alongside the data.

The experiment need not implement multi-committee replay, live sequencer migration, durable crash recovery, adversarial networking, dynamic W or a real execution engine. Those are protocol requirements or separate research questions. A clean simulated run cannot establish the theorems. The [primary Kudzu v2 paper](https://arxiv.org/abs/2505.08771v2) supplies the underlying voting logic. Independent cumulative instances, Preview, external custody and recursive lease cuts are changes proposed here.
