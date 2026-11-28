# FS04-E/P1 coverage map

Version `fs04-coverage-v2`; baseline `64cf3edb88275b9bb62c617c7b5c427471b807b1`. All SUT rows are **NOT_RUN**, exact entrypoints pending the source checkpoint and supplied FS01-I SHA/hash. Arithmetic checks are source sanity only. Sources use the manifest-pinned F1/C2/v10 and `source-expectations.md` assertion IDs.

## A. Every concrete identity mask

F1 §2 lines67–69, C2 §§4–6. For u=0..32767, masks are `(u&31,(u>>5)&31,(u>>10)&31)`. Use two authenticated complete rounds at the real RegionPort/step; never feed precomputed ONLINE or expected target to the SUT. Freeze administrative mask7, cyclic role order A→B→C, current A, safe fresh inputs/no request, valid legal proposers. When A has ≥4 timely respondents supply continuing independent qualified production; otherwise supply independent completed stall/live/budget facts. Popcount is not a production oracle outside this paired base fixture.

| Predicate | Expected action | Exact rows |
| --- | --- | ---: |
| popcount(A)≥4 | zero new Force, A continues | `6*32*32=6144` |
| A<4, B≥4 | target B, one proposal/at most one effective control after legitimate 2/3 submission | `26*6*32=4992` |
| A<4, B<4, C≥4 | target C, same single-request rule | `26*26*6=4056` |
| A<4, B<4, C<4 | WAIT NO_TARGET, zero control | `26^3=17576` |

Every u needs assertions for distinct accepted identities/counts; first-round ONLINE/SUSPECT; second-round ONLINE/UNREACHABLE; failure continuity; unchanged administrative and installed masks before control; candidate set/order/mask; current duty/qualified progress; reason/action/request count; selected region after actual activation if driven. Computed candidate mask remains a diagnostic when current A progresses, **not** a forced policy update. If both B,C qualify mask6 selects B, regardless of counts4/5. If only B qualifies mask2; only C mask4. Driver may test proposal only if downstream control execution is explicitly a separate row; it must not claim effective L1 control coverage from emitted action alone.

All six bijections of region labels apply to the real labeled interface, registry mapping, candidate mask and cyclic role order. u's bits remain role-local registered identity bits and map to physical region/pid before delivery. `6*32768=196608` labeled rows (identity permutation includes base; do not count it twice). Do not permute B/C priority independently of role order. Also separately test ONLINE+stalled production and deficient-probe+qualified ongoing production.

## B. 64 directed reachability changes, intermediate states included

F1 §2 line65, FS04 §3B. Abstract bit i means a healthy authenticated complete round for region i has ≥4 replies. Canonical representatives 31 (up), 7 (down) retain concrete registered identities; other identity arrangements are A. Initialize two complete old-state rounds then inject complete changed input, retaining persistent state. A first down round is SUSPECT and is already ineligible; a second down round becomes UNREACHABLE. No-op edges still deliver fresh rounds (and advance TTL/round IDs); they are not omitted.

For each source s and target t in0..7, let changed={regions whose bits differ}. Inject physical faults once as an atomic same-tick batch, **and** in every permutation of changed regions as sequential input, checking after every subsequently delivered report/step and the second complete round. Physical atomicity does not imply that all authenticated reports arrive together: include a complete same-delivery report arm with one evaluation (no transient partial-input proposal) and a delayed-report-reader arm whose decisions use only delivered evidence. This does not posit a new SUT batch schema. Exact serialization is for FS01-I to bind. Do not reset to genesis inside an ordered path. Re-evaluate actual branch/duty/request after every input; do not force the initial context to remain after an action.

| Hamming distance | Directed pairs | Ordered paths incl. all permutations |
| --- | ---: | ---: |
| 0 | 8 | 8 (explicit no-op) |
| 1 | 24 | 24 |
| 2 | 24 | 48 |
| 3 | 8 | 48 |
| Total | 64 | 128 |

Atomic64 + ordered128 =192 identified path variants per context. Ordered paths contain264 changed-region steps, plus8 explicit no-op observations. Preserve atomic vs ordered provenance even where one-step/no-op inputs match. No missing pair can be compensated by repeated final states.

Freeze the following context cover before coding the driver. The default incumbent is role A, with A/B/C rotation under label permutations. Separate post-event rows assert actual duty transitions and the saved request:

| Context | Full64 pairs and192 paths? | Mandatory pre-state and expectations |
| --- | --- | --- |
| NEXT progressing, OBSERVING | yes | Recent qualified progress, spare changes never propose Force; probes continue. |
| NEXT stalled, OBSERVING, zero contribution | yes | Fresh public stall/live/budget; dynamic candidates; at activation preserve r. |
| NEXT stalled, OBSERVING, contributed | yes | Same with prior physical contribution; increment r at activation. |
| NEXT, PROPOSED | reachable subset | Establish real authenticated proposal prehistory with a viable target in source state (`s&6 !=0`); new inputs recheck guards, abandon when invalid, new ID if reproposed; never mutate signed content. |
| NEXT, SIGNED | reachable subset | Same viable-source prehistory, two same-digest signatures and explicit permitted delayed export; recheck and persist before release, cancellation only known unbroadcast. |
| NEXT, SUBMITTED_UNKNOWN | yes | Continue probes, immutable existing request/raw hash, no second request. |
| NEXT, INCLUDED | yes | Continue probes/reconcile canonical receipt; no second request or speculative activation. |
| NEXT, FINALIZED but activation/material gate pending | yes | Continue probes; WAIT until original public position complete, no second request. |
| HALT, OBSERVING | yes | Probe changes cannot Force or install policy or reopen cid. |

Nine canonical contexts: seven full contexts ×192=1344 paths plus PROPOSED/SIGNED each48 atomic+96 ordered=144 reachable-source paths, total1632 named driver paths before report-timing overlays. Source states0/1 with no target exclude16 pairs/48 path labels from each unbroadcast context: under fully delivered source reports the request would already have been invalidated. Their invalidation is tested on incoming viable-source→0/1 edges; do not seed impossible durable state. APPLIED/NOOP/FAILED are durable terminal records with slot-release/idempotence vectors, not fictitious pending slots. Every row has key `(context,s,t,mode,permutation,step,round)`; count idempotent event replay separately. NEXT labels are rotated on real labeled inputs in every context; F03/F04 cover actual B duty with real policies. Arithmetic totals are optional cheap rule-layer extensions, never SUT execution counts or a first-vertical-path prerequisite (named coordinator decision4). The mandatory64 pairs+atomic/ordered paths and32768 identity masks remain unchanged.

PENDING has20 targeted vectors: each source=None/A/B/C × {all-online, sole historical source (None uses first order item), no eligible region, missing history, absent public NoEligiblePlan}. Real saved Boundary/live/budget are required. Source-only remains eligible after a full cyclic scan; PENDING has no incumbent subtraction or NEXT-stall wait. All-online expected targets None→A, A→B, B→C, C→A. Add simultaneous/ordered candidate-change overlays. WAIT_FIRST_G probe continuity, administrative overrides, UNKNOWN/TTL/service failures and high-priority recovery reasons are overlays, not encoded by the3 bits. No exhaustive protocol-state cross product is claimed. Named adapter decision2 resolves pure expansion: if the canonical payload changes before a proven-unbroadcast export, abandon the old reservation with audit and allocate higher requestId/controlSeq; no mutation or mixed signatures. Unknown/broadcast state remains immutable.

## C. F01–F17 to independent assertions and future real entry

All entry names below denote required semantic ports, **not discovered API spelling**. Each execution must register candidate SHA, exact entry file/symbol, input bytes/hash and per-assertion report; old M2/M3 PASS links cannot fill a row. Source mapping is F1 §2 lines54–69 and E4's F01–F17 headings.

| F ID | Cases plus remaining independent branches | Expected assertions | Required tested port |
| --- | --- | --- | --- |
| F01 | K1; all healthy/subthreshold identity layouts | GOV-01, OBS-01: progressing current region→zero Force | RegionPort/step, public acceptance |
| F02 | K1 C failure/recovery, only spare changes | OBS-02, GOV-01/02: logs durable, no policy/tx | RegionPort/step |
| F03 | K1 new B duty, real signed policy allows C | OBS-03,GOV-02,GFR-02: new x_begin; target C | Governance, real Authority, historical Plan |
| F04 | K1 variant B failed, only A eligible | GOV-02,GFR-02: new mask1 targetA, not NO_TARGET | Same production step, Authority/Plan |
| F05 | K2 plus(B,C)=(4,5) | GOV-02: mask6 targetB; later mask5 fromB targetC | step/Plan |
| F06 | K2 onlyB then recoveredA/new B stall | REQ-02,GOV-02: mask2→mask1, no recovery-only tx | Same continuous runtime |
| F07 | A/B deficient, C4 | GOV-02: mask4, skipB→C | step/Plan |
| F08 | Static all deficient→NO_TARGET; persistent-deficiency arm→HALT; K4 initial no-target phase | GOV-01/02: NO_TARGET zero tx; persistent arm has zero total controls, K4 later has exactly one | step/GFR |
| F09 | 0..5,4→3→3→4; duplicate/cross-round/bad auth; fourth reply300ms/+1us | OBS-01: identity/domain/deadline/continuity | Real authenticated probe/step |
| F10 | Service failure/missing challenge/report/unsafe clock; TTL2.300s/+1us; interrupted continuity; restart/log failure | OBS-02: UNKNOWN; no inferred region failure; log bounds | probe/step/persistence |
| F11 | All pings ONLINE yet production stalls; deficient probes but G continues | OBS-03,GOV-01: evidence domains independent | step/public G acceptance |
| F12 | stall3s−1us/=3s/+1us; same batch first install progress; old/duplicate/unselected/incomplete result | OBS-03/04,GOV-01: equality threshold only with all guards; no false progress | step/GFR |
| F13 | Target fails before vs after broadcast; expiry/restart/late signature | REQ-02: unbroadcast abandon/new IDs vs immutable raw tx | signer/reload/controlled outbox |
| F14 | K4 restore3 vs4; before/after public HALT; temporary vs administrative exclusion | GOV-02/03: four first-round ONLINE; no HALT Force | step/historical authorization |
| F15 | K3; NEXT zero/contributed; PENDING source=None/non-None/no candidates/missing history; stale branch/HALT; floor/Ref; same-key control→Expire→SessionEnd→old result | GFR-01/02/03,GOV-03: actual anchor/source/r, atomic WAIT | real GFR/Plan/Manager |
| F16 | K2 lost response,K3 missing log;1/2 signatures, mixed digest/duplicate/bad domain/sig; same request other valid signer group/conflict/old sequence/cache-bad-sig rollback | REQ-01/02,GFR-01: one effective control, immutable unknown reconciliation, storage rollback | real Authority/Anvil + independent signer/readers |
| F17 | B matrix all64 and orders, healthy/partial persistence contexts | OBS/GOV/REQ per intermediate actual state; no endpoint-only substitution | identical production step/RegionPort |

Additional required overlays (F1 §2, C2 §§2–8, FS04 §3C):

| Vector family | Exact boundaries/expectations |
| --- | --- |
| QTHETA | Three complete observations spanning two strict dual advances; repeated tip; q↑/θ frozen; both stop; missing published input. No stall signature without live proof. |
| CLOCK | Freshness1s/+1us/negative with uncertainty; lease−1us/equal/+1us; own BFT clock separately. Equal lease prohibits new signature. |
| PROPOSAL | Persistent age1s−1us/equal/+1us; equality expires by named adapter decision1; old IDs/signatures retained. One signer; abandon/reload/reserved IDs not reused; late old signature excluded. |
| HISTORY | Both real masks F03/F04; order preserving(4,5)/(3,4); pending activation/floor vs Ref; administrative revoked/re-authorized and temporary exclusion history; missing reason WAIT. |
| REQUEST | Unknown send/reload original bytes/hash; finalized revert vs pending receipt; removed unfinalized inclusion recomputes act; finalized contradiction halts automatic control, history preserved. |
| AUTHORITY | Real 1/3 vs2/3, repeated/same-content different valid sets, conflicts, old sequence, bad domain/nonmember/low-s/v/order and cache-hit bad sig. Record pre/post storage/seq/policy/logs to prove revert atomicity. Shared encoding gets hand bytes/domain/tamper vectors. |
| GFR | Public/material missing WAIT atomic pc/effects; publicly incomplete proof→late body/ancestor→new true q_avail and reassessed G eligibility; already-public but locally missing body WAIT then same pc; actual anchor/floor; same-key competing controls and timers; no cid veto; preserve G; every expanded padding expiry strict. |
| LIFECYCLE | Close of Preparing/Running/Paused; journal restart; NotBefore−1us/equal; Ready and staggered Enter;4 same cid vs3/2; no terminal new signature or unauthorized output. |
| DELIVERY | N64 parent e+63/e+64/e+65; batch's own origin and tx order; late reader vs actual inclusion; accepted missing DA WAIT; actual ordinary transfer/root/DEP; every G/D intermediate height. |
| RECOVERY | APPLIED≠RECOVERED; probes through WAIT_FIRST_G; only selected physical G marks recovered; deadline/priority reason separate from occupied request slot. K4 zero new RESUME. |
| SERVICE | Actual arrival d+34 for every interval; service inf curve/left/right limits; τ≤x+2.1,batch-source≤0.1,queue0.250,progress2.5,broadcast0.120,per-h40; configured overrun FAIL. |
| REPLAY | K2/long +650ms at named Grant; stable protocol run_id; raw frames/logs/receipts/journal/p*/semantic report; genesis/snapshot C2§11 state fields. |
| MUTATION | Delete fault receipt; forge fourth/cross-round response; old-cid progress refresh; alter mask/anchor/inclusion; missing sig/wrong digest; erase terminal before signature; changed DA/commitment; missing middle G/D; changed transfer/root; Final-as-G; changed p*/backend; deleted protocol event under normalization; stale candidate/hash report. Each must be rejected, no PASS. |

## D. Completion accounting

K1–K4 and long-run obligations are `source-expectations.md` §§3–4. Reports must keep required/executed/passed/missing IDs and per-region/per-target counts, plus each concrete u/context/path/vector key. A context path must not claim effective control if only proposal was tested. Lightweight source arithmetic below is **not** any of these execution counters. SUT coverage remains zero until evidence at one independently verified integrated SHA exists. The checker implementation, tamper self-check and fast/real/long tiers are P2+ work after the exact FS01 interface gate.
