# Optimized Simplex for MegaETH sequencer rotation

**Proposed protocol OS-1 · 2026-12-13 · [中文](06_optimized_simplex_zh.md)**

This specification fixes one version of [Scheme C](05_windowed_simplex_en.md). A scheduled leader can pipeline signed headers while data is in flight. Voters protect positions in an ordered transaction stream without executing transactions. A real block may be finalized only with evidence that its entire real prefix is recoverable. The next leader executes that prefix before proposing.

Sections 1–5 specify the regional protocol. Section 6 proves its conditional properties. Sections 7–8 specify a single-level rotation model, its external assumptions and the performance objective. “Must” denotes a rule for honest participants. The optional scheduling policy does not change proof validity. This is a theory draft. The proposed public projection requires a MegaETH derivation adapter.

## 1. Setup

### 1.1 Instance and faults

A public descriptor fixes a chain, version, session $s=(\beta,r_s)$, anchor $A_0$ with identity and last grid position, authorization evidence, an ordered committee V, registered keys, leader schedule, signing interval $[S_{\rm start},S_{\rm stop})$, authorized slots $[k_{\min},k_{\max}]$, and every rule, limit and permitted delivery profile below. The anchor precedes the first authorized slot. Its identity fixes the external execution basis by reference. The descriptor’s canonical domain-separated digest is cid. Write $\nu$ for this instance. Genesis or the authenticated anchor is qualified by definition. Separate anchors create separate instances, even under the same schedule.

Use n equal voters and at most f static faults per instance, including any clock failures and lost signing history. Require

$$
3f<n,\qquad 2q>n+f,\qquad q\le n-f.
$$

Use $q=\lceil 2n/3\rceil$ unless the descriptor fixes a different admissible q. With five voters and $f=1$, q is four. With fifteen and $f=4$, this default is ten. Count only distinct registered identities. NC, DC and FC require identical signed subjects within each certificate. AC uses a shared storage statement with a distinct assigned index for each signer. Assume unforgeable signatures, collision resistance, binding commitments, sound proofs and authenticated channels. Protect historical signing keys against later forgery. Claims omit negligible cryptographic error. Safety permits arbitrary message delays. Progress needs the conditions in §6.

### 1.2 Three coordinates

Views are numbered $v=1,2,\ldots$ within cid. The lease index is $e(v)=\lfloor(v-1)/L\rfloor$. A public schedule over committee identities gives one leader $\ell_e$ each lease, for example A for 1000 views, then B for 1000. A profile may instead use 500. The public stop can truncate a lease. Changing the proposer inside a cid keeps the voter set and history. Changing the committee uses §7.

A real block occupies a strictly increasing time slot k. Its ordinal j counts real blocks along that branch. A dummy consumes a view, contributes no block and executes nothing. An empty real list still occupies a slot. A later real block can cross several unused slots. No formula identifies v, k and j. In particular L views do not promise L blocks.

### 1.3 Clock and authorization

Adopt the [v11 offset model](../00_arch_zh_v0_1.md#L294). At real time t each honest clock $C_i(t)$ is continuous, nondecreasing and within 50 ms of t. Consensus and the local authorization logic use the same clock. Pairwise offset and duration error are at most 100 ms. Slots have labels $t^*(k)=T_0+10(k-k_0)$ in ms. For a proposed header sampled at leader clock p, record $c_r$ at the first authenticated matching signed header, keyed by cid, view, parent view and proposal digest. Retransmission, late proofs, body recovery and restart do not refresh it.

$$
\mathsf{TimeOK}(H,c_r)\iff
c_r-150\le t^*(k)\le c_r+120
\ \land\ c_r-120\le p\le c_r+100
\ \land\ c_r<S_{\rm stop}.
$$

This retains the numerical [v11 bands](../00_arch_zh_v0_1.md#L507) and changes the timed event to header receipt. Before every new proposal or consensus signature, including a delayed completion, check that the instance is entered, authorized, active, clock-safe, not closed and the current clock is in the signing interval. Local stop or Close permanently ends new signing for that cid. Previously signed material may arrive later. Retain relay, storage and historical verification duties independently.

With a 20 ms sampling-to-header bound and exact sampling, an honest leader chooses the smallest legal successor slot in $[p-30,p+20]$ ms of labels. Indeed $c_r-p\in[-100,120]$ ms, so both tests pass apart from the separate stop guard. No legal slot means wait and recompute, or time out. The 20 ms bound is a premise on header production and delivery, not on data certification. No reader reruns the historical time test against its own clock.

## 2. Objects and verifiers

### 2.1 A single history

Fix canonical length-delimited encoding and domain-separated hashes. Write $g_0$ for the anchor history digest. Every view contributes exactly one entry to a proposed history. The next digest commits to the prior digest and the selected entry.

$$
\begin{aligned}
H_v&=(ph,u,k,p,\mathcal D,T_u,T_v,m,s_M,\gamma,c_M),\\
b_v&=(\mathrm{cid},e,v,\ell_e,g_{v-1},H_v),\qquad z_v=\mathsf H(\texttt{REAL},b_v),\\
g_v&=\mathsf H(\texttt{STEP},g_{v-1},v,y_v),\quad
y_v\in\{z_v,\bot_v\}.
\end{aligned}
$$

The leader signs the real proposal. u and ph identify the last real view and block in the supplied history, or view 0 and the anchor. All intermediate positions must be certified dummies. Use $z_v$ as the real block identity. A dummy has a single identity for its cid and view. Its **vote** has no parent digest. This lets honest voters with different tentative paths combine dummy votes. Its placement in a path is bound by $g_v$. Signatures and interchangeable proof encodings are witnesses outside the identity.

$M=\mathrm{enc}(X)$ is a bounded ordered list of m framed byte strings of encoded length $s_M$. Allow duplicates. Its commitment $c_M$ uses registered profile $\gamma$. The descriptor bounds frame count, bytes, proof sizes and accepted work. Consensus does not check user signatures, nonce, balance, execution validity, receipts or state roots. Execution rules and external input selection are fixed independently. There is no second block type or seal.

### 2.2 Lease stream

Let base be the actual predecessor at the start of e, obtained from the history through view $eL$. This history must already be qualified. Define $\mathcal D=(\mathrm{cid},e,\ell_e,\mathrm{baseID},g_{eL})$. A new stream begins at the public empty endpoint. On the first real entry of a lease use this empty endpoint as the header’s parent-stream field $T_u$ even if u belongs to an earlier lease. This field is interpreted relative to the new domain. Otherwise $T_u=(a,R_a)$ is the actual parent's cumulative endpoint. $T_v=(b,R_b)$ with $b=a+m$. Dummies leave the endpoint unchanged within the lease.

Use the ordered Merkle tree shape and consistency relation of [RFC 9162 §2.1](https://www.rfc-editor.org/rfc/rfc9162.html#section-2.1.4) with separate domain tags and leaves binding $\mathcal D$, zero-based absolute position and canonical item bytes. Leaf identity excludes view, slot and transport. All three remain bound by the proposal. Define $\mathsf{Ext}(T,T')$ to require a valid proof that T is the exact prefix of $T'$, with nondecreasing size. Equal lengths require equal roots. Enforce canonical empty roots and proof lengths.

The leader supplies an append witness $T_u\to T_v$. One representation uses the aligned subtree hashes covering $[0,a)$ and $[a,b)$. Check the old fold and combine aligned sibling subtrees into the new fold. Bind the interval description to both endpoints. An honest voter can check this using hashes. At availability certification require proof that the **same interval** opens to the encoding M at the declared indices. A proof for one transaction cannot replace the append proof.

Assume consistency and inclusion proofs are sound even for adversarially chosen roots. In particular two accepted prefixes of the same endpoint must agree where they overlap. Before data certification a root may have no usable opening. No execution claim follows from a stream proof.

### 2.3 Consensus and availability certificates

All subjects below include protocol version, chain and cid. NC, DC and FC bind the lease and view. STORE binds its own assignment and shared U, independently of the proposal view. Use separate domains for different kinds.

| Certificate | Signed subject | Formation |
|---|---|---|
| NC | $\langle\texttt{NOTAR},e,v,z_v\rangle$ | q real votes |
| DC | $\langle\texttt{DUMMY},e,v\rangle$ | q dummy votes |
| FC | $\langle\texttt{FINAL},e,v,z_v\rangle$ | q final votes |
| AC | $\langle\texttt{STORE},U,i\rangle$ from custodian i | at least $a_{\rm ack}$ distinct valid assigned holdings and a sound data link |

Let $U=(\mathcal D,T_u,T_v,m,s_M,\gamma,c_M,\mathrm{policy})$, where policy binds the storage epoch, assignment, coding parameters and release obligation. Pre-dispersal is possible because U is independent of a new clock sample and view. Reuse an AC only for exactly its signed U under a still applicable service obligation. Re-cutting a stream normally needs new data evidence.

For N custodians with at most F static faults, use one distinct MDS shard per identity with reconstruction threshold d, or whole copies with $d=1$. Require

$$
d+F\le a_{\rm ack}\le N-F.
$$

An honest custodian checks its actual bytes, its index and the specified evidence of one consistent encoding linked to the ordered interval, durably stores the recovery material, then signs. It may store competing candidates. Full holders can check by recomputation. Coded delivery requires a sound verifiable dispersal construction plus the interval link. A plain shard membership path is insufficient. The counting condition follows the model in [Semi-AVID-PR §§4–5](https://arxiv.org/pdf/2111.12323#page=7). That scheme alone does not supply the stream link.

For the abstract protocol require service through publication, recovery, successor execution and dispute retention, with no deletion until an authenticated release or equivalent custody transfer. Permit release only when no admissible path, including one decided late, still needs the data and all retention duties have ended, or when verified replacement custody takes over with equal guarantees. Neither a DC nor local abandonment authorizes deletion. Include enough signer or directory information to request repair. Fault and service assumptions must persist through that interval. If a deployment uses a finite expiry alone, state the shorter retrieval guarantee. Unknown GST can outlast any fixed expiry. Historical verification does not renew service.

### 2.4 Public predicates

- **Tentative** $T(C_v)$ verifies an authorized anchor and exactly one entry per view through v. Check schedule, signed header, parent and history links, strict slot increase and range, all public size and profile bounds, lease base and append proofs. Require NC for every real entry and DC for every dummy. Require all prior lease histories to be qualified. For each real entry verify the public window evidence in §3.2 on its own prefix. The history at view zero is valid only for the authorized anchor.
- **Qualified** $Q(C_v)$ requires $T(C_v)$ and a verified matching AC and structural link for every real entry, including the tip. A qualified history may end in a dummy. The definition is recursive on shorter prefixes. A current admission witness in §3.2 counts the candidate as if notarized and does not require its own NC.
- **Decision** $\mathsf{CheckFINAL}(C_v,\pi)$ requires $Q(C_v)$, a real tip and a valid matching FC for that tip. A decision covers its actual ancestors. A verifier can start from an already authenticated prefix. Reject invalid evidence, wait for missing components, and distinguish observation of a certificate from decision and complete local body delivery.

A transferable verifier checks public facts. It does not reproduce private first-receipt times, local cursor state or a signer's hidden earlier votes. The proofs in §6 explain why honest witnesses for those checks exist.

## 3. Replica state and admission

### 3.1 Durable state

For each cid a replica stores its lifecycle and clock status, first receipts, signed subjects, largest real-vote view, certificates and histories, last decision, and a resolution cursor r initially 1. For each lease it stores a pinned domain and its longest signed endpoint $L^*$, initially unset. A leader additionally stores its selected base, signed proposals, full longest offered stream, dispersal work and executed path. Keep the information needed for historical proofs and repair. Persist obligations and signing intent atomically before releasing a signature. On restart restore them before rejoining, including the original timer deadline. Missing safety state disables signing.

The cursor is the first view not yet resolved **for progress**. It advances on a qualified real path or dummy evidence, without waiting for FC. It never retreats and does not lock in a private choice of history. A separate timer runs from entry into each cursor view. A speculative NC alone never cancels that timer. Proofs can arrive out of order and are retried when dependencies arrive.

### 3.2 Projected window

Fix one candidate path. Let $h_N$ count its real notarized positions, $h_A$ count the longest consecutive prefix of those positions with ACs and links, and $h_F$ count real positions covered by the last decision on that path. Then $h_F\le h_A\le h_N$. Never add evidence across forks.

For admission of a proposed real position j, include it provisionally in the candidate path. With the attached witnesses let $a^*$ be the last continuously available real index, zero at the anchor. Define

$$
b_j=j-a^*,\qquad K_j=\sum_{t=a^*+1}^{j}s_{M,t},\qquad
W_h(v)=\min\{W_{\max},[L-((v-1)\bmod L)-g_{\rm tail}]^+\}.
$$

Here $[x]^+=\max(0,x)$, $W_{\max}\ge1$ and $0\le g_{\rm tail}<L$ are public. Require $b_j\le W_h(v)$ and $K_j\le K_{\max}$. Witnesses can be strengthened by more valid ACs. If AC5 is missing while 6 and 7 have ACs, through position 7 the charge is three blocks and the sum of all three lengths. With W = 1 all ancestors must be available. With W = 0 even the candidate must have AC before voting. Set $g_{\rm tail}=0$ to avoid requiring AC-first at the last view. Setting it to 1 reserves that last opportunity for draining or a pre-certified proposal.

A separate public cap $V_{\max}\ge1$ limits speculative distance in views. An honest voter at r may sign a real vote for $r\le v<r+V_{\max}$. Require AC for every real ancestor in a view strictly below r and every earlier lease. Window checks apply when issuing votes. Shrinking the target does not invalidate issued votes or release old custody. The cap covers a path at admission, not traffic across all unaccepted forks or the successor's execution backlog.

### 3.3 Prefix Retry

For a real vote at v, key the private lock by **(cid, lease)**. Pin $\mathcal D$ on the first vote. On every subsequent vote require the same $\mathcal D$ and a consistency witness

$$
\mathsf{Comparable}(L^*,T_v)=
\begin{cases}
\mathsf{Ext}(L^*,T_v), & |L^*|\le |T_v|,\\
\mathsf{Ext}(T_v,L^*), & |T_v|<|L^*|.
\end{cases}
$$

Length denotes the signed count. Before releasing the vote retain the longer endpoint. Check the actual parent append separately. If the required witness is missing, request it from the leader using the recorded endpoint and wait without suppressing timeout. Different witnesses do not change the signed subject. No rollback, DC, new encoding, expiry of a local timer or restart lowers $L^*$. Refuse a second base for the same lease even if the proposer changes the claimed domain.

A leader must retain every earlier signed offer, its bytes and proofs for the whole lease, even after rebase or qualification without finality and even if it never saw an NC. Custody or dispute obligations may last longer. For the transition $[a,b,c]\to[a]\to[a,z]$ an adjacent-only test would pass twice. The retained length-three endpoint rejects the last transition. Replaying $[a]$ then $[b,c]$ is allowed. The promise is about positions in this lease. A separate first-place guarantee for every skipped block would be inconsistent when two lost batches start with different transactions.

## 4. Protocol

The following transitions define the voting rules. Each incoming protocol message is authenticated, deduplicated and checked in its domain. Failed guards do not create a vote. A local signing refusal is not a reason to discard a valid public quorum history. All outputs respect §1.3.

### 4.1 Proposer and builder

1. **Select a path.** Propose at most once per view, in increasing order within $r\le v<r+V_{\max}$. Never propose for a view already locally timed out. For a fresh lease start from a qualified history through its previous view. Choose one such base compatible with known decisions and persist it at first proposal. Within the lease extend the selected tentative history through $v-1$. When several valid paths are known, prefer a compatible path retaining the longest already executed stream, breaking ties by canonical digest. This preference is local and never overrides the voting guards. Every gap needs its own DC. A new lease cannot inherit unresolved speculation.
2. **Execute first.** Starting with the authenticated execution basis for the anchor, compute $(\sigma_j,Y_j)=\mathsf{Step}_{\mathcal R}(\sigma_{j-1},M_j,I_j)$ in actual order through the chosen parent. This includes speculative ancestors. Use a deterministic total rule on all admitted bytes, fixed external inputs I and bounded work. A specific example skips malformed or inadmissible entries with an error marker and applies valid reverting transactions with their defined effects. Reuse computation only for the identical path and execution context. Missing inputs cause waiting, never an assumed empty block. This wait does not stop a voter's cursor timer.
3. **Choose contents.** If a signed stream suffix is outstanding, reproduce it in order starting at the parent's endpoint. The next block may contain a shorter initial slice, or include new entries only after that suffix. Retain each signed stream before sending a proposal. Otherwise select fresh framed entries subject to the size limits. A zero-length entry list cannot discharge an outstanding occurrence. Honest leaders with available pending bytes include a nonempty fitting prefix when legal. Never promise insertion of an occurrence that cannot fit a block.
4. **Issue.** Choose an allowed full or coded profile, start or reuse matching dispersal, obtain any required pre-certification, sample p and select a legal k. Supply the signed header, tentative history, window evidence and stream witnesses. Recheck the clock and authority at emission. In parallel continue dispersal, provide client openings, execute the new proposal locally and stream the relevant path to the next scheduled builder. The child's earliest release depends on both parent NC and completed parent execution, even if AC is still pending.

A leader may fall back to qualified history after timeouts under §4.4. It may not alter a signed proposal, reassign a missing transaction position, or produce on a parent it has not executed. Other voters cannot verify the private act of execution just from signed bytes.

### 4.2 Vote, disperse and relay

**Notarize.** On a proposal in v, verify the scheduled signature, original receipt and $\mathsf{TimeOK}$, public tentative history through $v-1$, all public candidate checks of §2, both admission bounds and §3.3. Require no prior dummy for v, no prior real vote for v and v above the largest previous real-vote view. Persist and multicast one real vote. The signer can own zero body shards. Never wait for the candidate NC to cast its real vote. Wait for the candidate AC only when required by the window. A leader's own vote follows the same guards.

**Storage.** A designated custodian may sign STORE under §2.3 independently of its consensus vote. It can hold competing candidates. Aggregate ACKs only for the identical U. Keep copies retrievable and serve authenticated repair requests. On a qualified request fetch distinct matching holdings, validate them, reconstruct, and check the order and framing link before marking the body available locally. Missing, invalid and locally delivered are different states.

**Evidence.** Assemble each certificate on reaching its threshold. Broadcast newly verified certificates with the necessary small witnesses or authenticated references that can be repaired. Fetch missing headers, history, evidence and consistency proofs. Relay complete resolution histories on progress and answer late catch-up requests. An NC permits bounded speculative extension. AC receipt fills only the indicated interval. Only the resolution rule can issue Finalize. Reconsider the first admissible buffered proposal promptly. If a signed vote or certificate may have been lost, retransmit it and answer catch-up requests, including after restart. Relay any prior NC needed for a higher real vote.

### 4.3 Resolve and decide

Enter initializes local processing. Do not arm the initial timer before active signing is permitted. At each new active cursor r persist its local entry time plus timer duration $\theta$ as the deadline. Recheck it immediately before committing Finalize. A pause or restart never grants a fresh deadline for the same cursor. If temporarily ineligible when expiry occurs, recheck overdue duties immediately on reactivation. Stop and Close remain terminal. Process evidence serially, checking the cursor after every transition. Treat updates to the cursor, signing record, supporting histories, timer and recoverable outgoing obligations as one durable transition. Handle expiry before any new Finalize at the deadline.

| Event | Required action |
|---|---|
| Timer expires at unresolved r | If authorized and no Finalize or dummy was signed at r, persist and multicast the dummy vote. This is allowed after speculative votes in higher views. Continue processing evidence. A single vote does not advance r |
| Qualified real history through r | Relay that history. If before expiry, still authorized, with neither dummy nor Finalize signed at r, persist and multicast Finalize for its real tip. Advance to $r+1$ even if no final vote was possible |
| DC at r | Append the dummy to a qualified prefix through $r-1$, relay the resulting path and advance. If the predecessor evidence is missing, fetch it. DC does not select the predecessor |
| Valid FC and qualified history through w | Keep the longer compatible decided history, ignore a stale shorter tip, output only newly covered real identities in order, and set $r\gets\max(r,w+1)$. When the cursor changes arm the new timer. Retain previous vote and retry records |
| Missing AC or other prerequisite | Buffer and repair. No decision or timer reset. Absence of a reply cannot certify malformed data |

If a qualified real history and DC are simultaneously ready at r, process the real history first. Once r has advanced do not issue retrospective Finalize votes. Signing a later speculative notarization does not prevent signing Finalize or dummy at the current earlier cursor. Repeat on buffered evidence. On verifying two incompatible decisions, do not switch locally. Halt that instance's new signing and preserve the evidence for investigation.

Emit each of the following as a distinct observation.

- **Fast Confirmation** carries the authenticated proposal, verified NC, stream coordinates, the position opening and enough evidence to check the claimed context. Expose whether the prefix is already qualified.
- **Regional Finalization** requires $\mathsf{CheckFINAL}$. Confirm the specific ordered position when the opening is also verified. A proof for a descendant can cover an earlier real block.
- **Delivery** requires a contiguous verified decided prefix with recovered bodies. **Execution** additionally requires the verified execution basis and the deterministic replay. Neither event is implied by a local observation of a bare FC.

### 4.4 Rebase, restart and handoff

On a stalled first gap, stop adding speculative debt, prioritize repair and keep the cursor moving. For a finite set of already issued views, resolve each through the highest issued view to be abandoned. Select a qualified history through that view, consistent with decisions, the pinned lease base and the retained stream. Such a history may retain real ancestors. Every omitted view must have a DC. If no compatible path or required data is locally available, request evidence and continue timeout processing. Do not invent a new base to escape the lock.

Roll back private execution to the common prefix, recompute through the chosen parent, and resume at a fresh permitted view after giving evidence for all intervening views. A displaced AC may be reused only if its U still matches. If the leader lost an outstanding byte it cannot propose a different one for that position. It may have to forgo real output until the next lease. One DC does not erase a whole speculative suffix. A late AC can enable indirect adoption along another qualified path, subject to prior decisions.

A restarted leader recovers its full signing and stream obligations before resuming. At reactivation retransmit already signed outstanding votes, including dummy votes, and process an overdue unresolved cursor immediately if still authorized. A stopped or closed signer stays closed. The next lease begins a separate stream and does not need to recover private unadopted promises. It still needs the actual history it selects.

## 5. Reference delivery and window policy

The following policy is local to the leader. Voters enforce the descriptor and §3, never agreement on measured RTT. The public window is an upper bound. W includes the proposed block.

For each permitted profile $\gamma$, forecast the low-queue time to AC $D^0_\gamma$, a jitter allowance $J_{\rm net}$, wire cost $b_\gamma$ on the bottleneck, outstanding work and successor lag. Use actual cost for admission. Let $\tau$ be the intended spacing, C an outstanding-byte allowance and $W_d$ the largest total exposure predicted to drain by the handoff budget in §8. One choice is

$$
W_{\rm send}=\min\left(W_h(v),\ \max(1,\lceil(D^0_\gamma+J_{\rm net})/\tau\rceil),\quad
\lfloor C/b_\gamma\rfloor,\ W_d\right).
$$

For zero wire cost omit the byte term. Test all shared links and require live wire work plus the proposed wire cost to fit C on each. Reduce offered bytes or delay issuance when none fits. Do not count ACKs twice. Count bytes already in flight on abandoned candidates until canceled or served. If exposure exceeds a reduced target, keep earlier votes and repair obligations. Do not add debt until the projected prefix fits again. Even at W = 0, allow separately budgeted pre-dispersal, repair, forwarding, finalization and dummy progress.

An example feedback rule increments C by one typical block per clean, window-limited feedback interval with contiguous progress, halves it on persistent queue growth, and otherwise holds it within configured limits. Use distinct high and low thresholds. Freeze rather than increase on an isolated missing AC with healthy later arrivals. This borrows [AIMD intuition](https://www.rfc-editor.org/rfc/rfc5681.html#section-3.1). It is not a stability theorem.

Use small-set full replication when coding and proof overheads dominate. At $N=5,F=1$, two verified full holdings suffice, with additional targets for refusal. Alternatively four distinct ACKs of five coded shards with $d=3$ suffice. Count a leader's own copy only if it is an authorized durable holder. For large bodies and a saturated leader, route verified shards toward custodians and selectively relay to B. Reserve control bandwidth and prioritize B's earliest missing input. When B's deadline tightens, consider a direct copy, redundant transport, smaller blocks or a lower window. Never change a signed profile in flight. B's progress reports do not grant it a veto.

## 6. Security and conditional progress

### 6.1 Assumptions and inherited reasoning

The [Simplex protocol](https://simplex.blog/protocol/) motivates the real-vote and dummy/final-vote exclusions. OS-1 changes the signed final subject, early header voting, data guards, leader schedule, stream locks and timing. Its guarantees must be proved for these rules. All statements below are within one correctly authorized cid unless explicitly extended.

**Theorem 1. Regional agreement.** Any two accepted decision histories are prefix-comparable, including indirect decisions.

*Proof.* Two real NCs for different subjects at v would share at least $2q-n>f$ members and therefore an honest double voter. Similarly an FC at v excludes DC at v. Take an accepted shorter decision ending in real view v. Every accepted longer decision has a certificate at v. It cannot use a dummy or a different real entry. The same signed history digest at v binds the same entire preceding sequence. Removing dummies preserves prefix comparability. Leader repetition, arrival order and the speculative depth do not enter this argument. ∎

**Corollary.** At the view level, an NC guarantees that if v contributes a real block it is the certified one. NC and DC can coexist. A child of that NC can later decide it indirectly despite DC. If the qualified target also has $m_F=n+f-q+1$ individually attributable final votes, any q-vote DC would share an honest signer, so all decisions reaching v or later must include it. This observation neither produces a missing FC nor promises further progress. With five voters $m_F=3$ and $q=4$.

**Theorem 2. Validity of a decided prefix.** Every decided real entry has a timely honest header witness, a matching data link and sufficient committed recovery material under the stated storage assumptions.

*Proof.* Each real entry requires NC, hence at least one honest notarizer checked its original header, authorization and admission rules. For that witness $t^*(k)-t_{\rm recv}\in[-200,170]$ ms and $p-t_{\rm recv}\in[-170,150]$ ms by §1.3. These are receive-time bounds. A late certificate does not prove freshness at decision. Qualification requires an AC and structural link at every real position. At least $a_{\rm ack}-F\ge d$ honest distinct assigned holdings exist under each such AC. Unique decoding and the sound link identify precisely the committed interval. Induction to the anchor gives the claim for indirect decisions too. A network partition can still delay retrieval. ∎

Two failures motivate the guards. If only the tip needed AC, a leader could withhold $M_1$ and finalize an empty child, leaving B unable to execute its parent. If only shard membership mattered, a malicious vector could have valid Merkle openings but no consistent codeword. Neither a majority of header signatures nor slashing repairs either failure.

**Theorem 3. Conditional position safety.** In a lease, let a verified NC authenticate byte string x at absolute zero-based index t. Every decided contribution of that lease reaching t has x at t. In symbols, for the decided lease sequence $S_{\rm dec}$,

$$
\lvert S_{\rm dec}\rvert>t\ \Longrightarrow\ S_{\rm dec}[t]=x .
$$

*Proof.* Each honest signer pins one domain and by induction all endpoints it signs are prefixes of its longest retained endpoint. This remains true on a shorter retry. Two NCs in the lease must share such a signer. Hence their domains match and their endpoints are prefix-comparable, even if one NC was assembled privately. Each adopted endpoint extends the empty lease endpoint or its same-lease parent by the checked interval, whose actual data is linked by AC. Binding preserves the authenticated occurrence at the common index. ∎

No statement here ensures that the stream reaches t, keeps block boundaries, preserves the slot, executes x successfully or survives a cid switch. The lists $[a,b]$ and $[c]$ cannot both be independent first-place retries on the next replacement. To infer a finite deadline one must additionally guarantee sufficient decided stream growth before the lease ends. The bound on missing ACs does not bound rollback of available but unfinalized history.

### 6.2 Local progress and a healthy lease

Let a fixed set of at least q honest members remain active and authorized. Let $\delta$ bound multicast, retrieval of small progress proofs and verification, including signing, re-delivery of old votes, on-demand catch-up and aggregation. This bound applies to previously issued evidence from the start of the healthy interval as well as fresh messages. Assume active members evaluate enabled steps within these bounds, have armed timers and do not pause or lose state. For Lemma 5 budget the additional local processing and durable Finalize transition separately by $\sigma_F$. Let $\Theta_{\min},\Theta_{\max}$ bound the real expiration duration of a newly armed timer. Offset bounds alone give the conservative interval $[\max(0,\theta-100),\theta+100]$ ms for local duration $\theta$ measured in ms. Tighter duration assumptions must be explicit.

**Lemma 4. Resolving a view.** Once all these members have reached cursor v or beyond, all can get past v within $\Theta_{\max}+\delta$.

*Proof.* If any has progressed by the end of that timer budget, it can relay its complete progress evidence within $\delta$. Otherwise all still at v have timed out and sent dummy. No member still unresolved could have issued Finalize without simultaneously progressing. Dummy votes have a common subject, so the q active votes yield DC within $\delta$. This requires retry of missing public material and timers independent of later header progress. ∎

A frozen suffix of m outstanding views after cursor synchronization therefore needs at most $m(\Theta_{\max}+\delta)$ for progress under those assumptions. This counts views. The result does not promise m real decisions or restoration of a lost body.

**Lemma 5. A clean successful view.** From the first active cursor entry $t_0$, let all members of this set enter within $\eta$ or advance further by proof during that interval. None has signed dummy for v or expired there before $t_0$. An honest scheduled leader releases one compatible proposal by $t_0+\eta+B_{\rm build}$, including state preparation, window and legal-slot waits. Let $t_b=t_0+\eta+B_{\rm build}$. By $t_1=t_b+\delta$ each member has the complete proposal, qualified predecessor and required admission witnesses, including window and retry proofs. By then it has either relayed the NC, progressed by proof, or sent its real vote. Its original receipt passes §1.3. Predecessors are qualified, the voting guards are otherwise satisfied, and all members, including late entrants, obtain the verified AC and link by $t_b+D_{\rm ac}$. If

$$
\Theta_{\min}>\eta+B_{\rm build}+\max(2\delta,D_{\rm ac})+\sigma_F
$$

and authorization lasts through final voting, the view is directly or indirectly decided by $t_b+\max(2\delta,D_{\rm ac})+\sigma_F+\delta$.

*Proof.* No active timer can fire through the durable signing bound, so no DC for v can form because it would need an active signer. If any member has passed v by $t_1$, its evidence includes a qualified real history through v, relayed by $t_1+\delta$. If a member already holds NC, including through a higher real vote, its relay supplies that NC within the same bound. Otherwise all active members send or retransmit real votes by $t_1$, forming NC by $t_1+\delta$. Hence by $t_b+\max(2\delta,D_{\rm ac})$ all have the inputs to resolve the real history. Within $\sigma_F$ they complete the guarded durable transition and send Finalize, unless already sent or a decision already covers v. One more multicast suffices. ∎

For a static cycle of distinct leaders, at most f consecutive faulty leaders can consume up to $fL$ failed views before a good lease, assuming no new committee or cut and the next honest leader has all its prerequisites. Dummy progress does not solve a persistent throughput deficit, missing historical state or an expired authorization. A single timeout never certifies the unsent remainder of a lease. No fast range-skip rule is assumed.

### 6.3 Accountability

Keep receipts outside the header. For an attributable claim the producer signs the instance, proposal identity, occurrence index, execution version, input reference and claimed result under a separate receipt domain. An adjudicator checks proposer attribution, decision and ancestry, data opening and an authenticated replay or sound proof of the disputed transition. An unsigned report or silence is insufficient. Missing evidence leaves a dispute pending.

Only objective admission or resource violations can justify an invalid-entry penalty. Revert can be valid. A coherent policy penalizes objectively malformed bytes and demonstrably false receipts, and excludes state-dependent invalidity from mandatory-retry penalties unless eligibility is guaranteed across all retries. Otherwise a slot-dependent expiry can make the same bytes mandatory and punishable. Economic enforcement requires collateral, challenge procedures, retention and an external verifier. It never changes an existing decision and is not a safety premise. A correct receipt on an old branch is judged on its original inputs after rotation. Two different signed real votes from one voter in one view, or a dummy and Finalize for that view, are public evidence of rule violation. A real notarization vote followed by a dummy vote is allowed. Refusal to deliver cannot be inferred from one reader’s local timeout.

## 7. MegaETH sequencer rotation

### 7.1 Public interface for a single-level log

**Same cid.** B can prefetch and execute competing branches throughout A's lease. To sign the first proposal in a new lease it must possess one qualified history through the old lease and the state through its selected real tip. Every omitted view needs its own DC. This is ordinary Simplex continuation. It does not require A's last actual block to have direct FC. Requiring that FC could deadlock when B's later decision is what first covers the block.

**Different cid.** Independent quorums need a public choice of predecessor. For this note define a single-level public projection inspired by [v10 GFR §§3–4](../../formalization_v10/09_finality_rules_zh_v0_1.md#L80) and the [v11 rapid-view boundary](../11_global_chain_safety_liveness_zh_v0_1.md#L7). Do not import the former two-level height arithmetic.

Let G be the selected public log through slot $k_G$. A real entry identifies the exact signed block, bytes and deterministic interpretation inputs. A jump from $k_G$ to k covers intervening slots with idle markers that have no block, signature or execution. Their only function is to index coverage. Wall time alone never appends markers. A block with an empty list remains real. Let D be the independent derived history obtained from finalized L1 inputs and DA, with an externally authenticated mapping to an ordered cut. D is not read from G.

The authority supplies unambiguous plans, authorization windows and controls. A successor's region may be known before its anchor. New contexts are selected by session, anchor identity, window and configuration. A successor can prepare candidate contexts early, but their outputs retain separate cids and share no signing state. The authority must fix the execution basis and input schedule for each candidate. A conditional adapter assumption for RESUME is given below.

### 7.2 Public transitions

Let $x$ denote the public event key. For each session s set $E_s=S_{\rm stop}+g_s$ with a fixed publication grace $g_s>0$. Grace never extends signing. Require successive regular deadlines to be strictly increasing, with a positive minimum separation. Thus an upper-slot handoff inside Espresso at $x<E_s$ cannot install a regular successor already due at x. Use a fixed expiry function $X(k)=t^*(k)+W_{\rm exp}$ on this grid. Require immutable, monotonically ordered finalized source logs. Replay x only with sufficient source coverage for that event. For controls and timers require the Espresso watermark through x and finalized L1 controls through the activation horizon. When consuming an Espresso event use only the log through its specific index plus the necessary L1 prefix. At equal keys use controls, Expire, SessionEnd, then Espresso publications. Break ties by the canonical source index. Process activated controls in their actual public order.

The public tail is NEXT with a selected descriptor, PENDING when the complete inputs give no authorized plan, or HALT. Missing required public inputs cause WAIT at the same replay position, with no partial update. A reader's local readiness and clock cannot change the public tail.

1. **Espresso admission.** Only a finalized Espresso event of index i can append regional results. At that event, with key x, use the prefix through i, including cached candidates. No lookahead to later publications even at the same key. Let $i_{\rm avail}$ be the first index at which a proof, all necessary real ancestry and bodies are publicly complete. Require NEXT, $i_{\rm avail}\le i$, $\theta_{i_{\rm avail}}<E_s$ and $x<E_s$. For the selected open context require a verified decision extending G's accepted portion, matching anchor, slots and authenticated interpretation inputs. Require $x<X(k)$ at every new covered slot, including idle ones. Append the entire new suffix or none of it. Process candidates by canonical digest, rechecking against the updated G and omitting existing entries. A regional AC alone is insufficient. A candidate incomplete in the public prefix cannot enter yet. Published inputs missing locally cause WAIT.
2. **Regular.** On accepting the upper slot, close that session and assign the next immediately. In this case repeat admission for the new NEXT at the same Espresso index until no strict extension is possible. Otherwise at SessionEnd, only for that still-current NEXT, take the last accepted real tip, or the initial anchor if nothing was accepted, and keep G. Start the next window one slot after the old upper bound. Only a matching candidate may contribute. SessionEnd itself never appends a cached result. A later actual entry may cover an idle gap. Install the deterministic plan or PENDING, with a fresh stream and no hidden inherited promises.
3. **Force.** A public stall of the responsible producer or publisher may motivate a control. Local B delay, a timeout or slow passive replicas prove no offense. At activation ignore the control unless the current branch matches the target and the tail is NEXT or PENDING. On success preserve G, close every old-branch context including prepared successors and start a new branch at the actual last(G) before activation. For the single-level profile let the new lower bound be $\max(k_G+1,\operatorname{slot}(x+T_{\rm init})+1)$, with $\operatorname{slot}$ the grid floor and $T_{\rm init}$ the public preparation budget. Use the configured window width and new plan or PENDING. A regular switch within the same branch does not alone invalidate Force. Same-key old publications cannot race ahead of it. A missing accepted prefix is not repaired by Force.
4. **Expire.** When $X(k_G+1)$ is due in NEXT or PENDING, close the current branch, retain G and enter HALT. Neither a timer local to a voter nor a late body can wake HALT.
5. **RESUME.** Require an authenticated cut at the exact finalized control position (L1 block, transaction, log). It supplies a derived prefix, last ordered position, anchor identity, execution basis and next legal slot. Atomically align G to that prefix, close all contexts of the outgoing branch, preserve D itself, and start the new branch with the authorized plan or PENDING. Apply even from HALT. If material is missing, wait without partial replacement. An already expired new schedule leaves the restored prefix halted. A derived anchor without a regional identity gets its own unambiguous derived identity. Never substitute the latest D tip for the specified cut.

On installation, check strictly overdue deadlines immediately. For RESUME, even if the new schedule is already expired, apply the cut first and then enter HALT. A deadline equal to the installation key waits for all same-key controls, then runs in its normal phase. If its phase has passed, process it immediately after installation before further admission. Ignore stale timer events for old targets. Preserve historical proofs and disputes. Pending retry promises expire with their scope. Discard incompatible speculative execution. Correct old regional claims do not become false merely because of a new global selection.

**Proposition 6. Public replay.** Given the same genesis, complete public inputs, deterministic plans, interpretation rules and cut mapping, two readers completing the same event position compute the same G and selected authority state. Between RESUMEs the accepted G is append-only.

*Proof.* Induct over ordered events. The induction hypothesis fixes the next deadline, eligible context, predecessor and public candidates. Public guards and the tie-break choose the same extension. Regular, Force and Expire retain the old G. Only RESUME can replace it, by the same authenticated historical cut. The same-index loop terminates since the prefix contains finitely many candidates and each accepted extension strictly increases the covered tip. A reader waiting on material has not completed the event. ∎

**Boundary check.** A successor result becomes publicly complete at key 97 and is selected by SessionEnd at 100. If the next uncovered slot expires at 103 and the next Espresso event has key 106, expiry wins. Admitting the cached result during SessionEnd would produce a different G.

An unselected regional suffix can disappear even without RESUME. No theorem above shows that today's native MegaETH batches encode these single-level coordinates, or that G always equals D. In particular a native result that loses invalid bytes or slot cuts cannot reconstruct this ordered history by hashing executed transactions alone. The adapter must supply authenticated boundary and input information, or map a derived cut to a fresh synthetic anchor with independently specified coordinates. Without such a mapping the RESUME precondition is absent. Production compatibility and liveness of the external services are open.

## 8. Latency and examples

For client x measure submission to verified NC plus position proof, and submission to first regional decision covering that occurrence. Separately report local delivery, execution, public acceptance, failed offers and retries. If the original header is skipped, its replacement does not give the original a finalization timestamp.

On the selected path let $R_j^B$ be B's verified body arrival, $I_j^B$ its input readiness, and $e_j^B$ the remaining serial execution time. With a matching initial state and no additional contention,

$$
T_j^B=\max(T_{j-1}^B,R_j^B,I_j^B)+e_j^B,\qquad
d_j^B=T_{\rm goal}-\sum_{i=j}^{J}e_i^B .
$$

To finish through J by $T_{\rm goal}$ each body and input must arrive by $d_j^B$, and the initial state by $T_{\rm goal}-\sum_{i=1}^{J}e_i^B$. Substituting the recurrence shows these conditions are sufficient in this model. For §5 choose the largest candidate exposure satisfying these tests and leaving time to complete NC, AC and final voting before the conservative cut estimate. If none fits, drain. Include separate budgets for public activation and a legal slot.

Let $F_A$ be the earliest regional decision covering A's last real contribution on the selected history. Let $T_B$ be the earliest time authority, parent evidence, executed state and a legal build opportunity coincide. Define

$$
G_{\rm ready}=[T_B-F_A]^+,\qquad G_{\rm send}=[T_B^{\rm send}-F_A]^+ .
$$

Also report signed overlap, B's absolute send time, last-A-send to first-B-send interval, skipped slots and whether the selected public anchor differed from A's last regional tip. If B's descendant first finalizes A's tip, a zero gap can conceal a long wait. Record missing A output and an unready B explicitly.

**Healthy path.** In the interior of a lease, without taper, with constant NC, execution and usable AC delays $n_0,e_0,d_0$ from release, minimum pacing $\tau$, fixed positive total W, and no other binding constraints, the ideal steady interval is $\max(\tau,n_0,e_0,d_0/W)$. A release waits for the previous NC and execution, and for contiguous availability through position $j-W$. Thus the one-step and W-step lower bounds hold, and uniform spacing at their maximum attains them. For 10 ms pacing, 4 ms NC, 3 ms execution and 18 ms AC, W = 2 hides the DA wait in steady production. The first block still needs 18 ms plus final voting. More window cannot fix sustained excess traffic or B taking 11 ms to execute each 10 ms arrival.

**Failed path.** Five voters, q = 4, W = 2. A gets NC for $[a,b]$ and then for $[c]$ after executing the first block. Only the second AC arrives. No final vote is permitted on either path. If both views get DC, a fresh view can replay $[a]$ on the old base. Honest signers of the second NC retain the signed length-three endpoint. A subsequent interval $[b,c]$ can restore it. $[b,z]$ with $z\ne c$ cannot obtain a conflicting NC. Both replacements need matching data evidence. If the old first AC arrives instead, a decision on the original chain is possible only with all required evidence. Two conflicting histories cannot both decide.

**Scope.** The result is a formal protocol proposal with hand proofs and analytic examples. It supplies regional safety and local conditional bounds, plus deterministic public replay under an explicit adapter assumption. It does not establish unconditional transaction inclusion, global availability after arbitrary service failure, stability of the controller or an end-to-end timing theorem for changes of committee.
