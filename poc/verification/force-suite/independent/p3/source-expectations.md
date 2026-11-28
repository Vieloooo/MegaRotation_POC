# P3 independent known facts and first negative cases

Prepared from F1/C2/v10 and pinned originals before P3 code. This supplements the tiny contract at `f0159403d5f5fde878b46a8765126761203deca1`; no production reducer is an oracle.

## Native worker source answers

Docer directly parsed the raw R2a root journals. Each of t1-close/t2-lease has12 committed root records. Whole root SHA-256/length: T1 `d85a6b810c8be6dc74df07239eec96e35f5a6372775f017aefb122a6f9ef3977`/286357; T2 `39ff528afc8b18e3b2e53c1566847ee5e083891eb53cac7fc229ff36ad80b33a`/286144. Detailed exchange/logical/root offsets and terminal ticks are in the contract. The first8 records use A, remaining4 B. Header/head and archived Grant/Ack/private-input joins, not the filenames alone, establish this mapping. Original replay exchanges008/015 match exchange007 Ack without another root commit.

The pinned cached crypto helper source/binary/results are bound in source-bindings. Its correct-namespace and swapped/altered-subject results must bind the same exact original vote/subject/attestation/Grant/Ack/root bytes that P3 locates. Four rows across the two tracks repeat two actual individual vote byte strings. They are **not** four regional signatures or a4/5 Final. No RegionalDelivered or new G may be inferred.

## Actual FS03 receipt and frame answers

Verifier independently validated the174 original archive checksum entries and44 stage FileRefs, then original RPC receipt/calldata, raw transaction Keccak, cursor continuity, configured DA/Certifier signatures, exact DA opening and independently decoded P0B1 rows.

| Actual acceptance (block,tx,transaction-local log) | RPC block logIndex | Range | Signed batch snapshot |
| --- | --- | --- | --- |
| (2,1,0) |1 |[1,1] |ESPRESSO q1,key1010000us |
| (63,0,0) |0 |[2,3] |ESPRESSO q6,key6010000us |
| (64,0,0) |0 |[4,5] |ESPRESSO q6,key6010000us |
| (65,0,0) |0 |[6,6] |ESPRESSO q6,key6010000us |

Some fixture G rows h2–h4 entered at q4/key4010000 but belong to a later immutable q6 batch snapshot. Preserve the distinct positions and require entry≤snapshot and original entry-key agreement; never force entry gpos=signed snapshot gpos. Both D output records match through h7, fixture G matches through h5, h6–h7 are fallbacks, and h7 native hash is `8e46ed9f330ad8e361c4de08ece0a5f72ff89988d9118e69d8791f3cd000ca57`. Reader B has64 archived WAIT observations at(2,1,0). These are recorded-output comparisons unless P3 explicitly independently reexecutes; no production D call is allowed as oracle.

Parent origin e0+64 makes b64 the inclusive last safe parent-window block: h4/h5 are timely at that boundary, h6 b65 cannot rewrite a previously determined fallback. Batch's own origin legality is separate. Inclusion/finalized/reader-visible times remain distinct. This intentionally stressed archive exceeds healthy40s, supplies fixture G, and cannot pass F1 services/production.

## Small mutation expectations

* Root length/complement/checksum/previous/head and Grant/Ack/private cid/witness receipt mismatch → FAIL. A mere unknown/truncated export cannot prove an absence; expose its exact gap.
* Change (2,1,0) local log to1 or point at tx0 Force while retaining original receipt → FAIL wrong position/Inbox role. RPC logIndex1 is not local index1. Late reading does not alter inclusion.
* Rehash an outer FileRef after changing one DA byte but keep its accepted commitment → FAIL opening. Missing accepted data alone is WAIT/INCONCLUSIVE; neither promotes D fallback.
* Unknown gpos tag, wrong kind-sized length or trailing bytes → FAIL. Swapping q4 entry for the q6 signed snapshot must fail that binding; legitimate entry≤snapshot succeeds.
* A correct file digest with a locator aimed at another stage/reader/height → semantic-locator FAIL.

All expectations are bounded to the stated originals. Actual unified K4, signatures/control absence through46s and positive complete G/D prefix remain INCONCLUSIVE until G1 emits their actual inputs and coverage.
