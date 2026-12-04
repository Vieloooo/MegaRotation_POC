# Single-slot batch catch-up

This contract applies to Force and RESUME suite batch delivery. It extends the PoC batch-services v1 contract for larger closed frames. The v10 Batcher §§3.2–3.5, derivation window, finalized cursor, and RESUME replacement rules still govern delivery.

## Selection

At the first eligible preparation grant with an available L1 batch lane, use the Batcher's own finalized Inbox cursor and the committed G snapshot selected by the existing replay adapter. Select the longest ascending contiguous prefix after that cursor, bounded by 256 records and 1 MiB (1,048,576 bytes) of complete encoded payload. Include padding records and retain each record's original height, origin and executed ordinary transactions. A batch with one or two rows is eligible immediately. Subsequent G commits belong to a later selection once a plan is durable. The Certifier independently verifies the selected snapshot and its current finalized cursor before signing. If inputs arrive too late for inclusion, retain and reconcile the original job under the existing rules.

Keep one batch-lane transaction per L1 slot and one outstanding cursor transition. The next-slot property applies when the selected range fits both bounds, the verified inputs and services become ready in time, and the resulting transaction is eligible for that slot. The Hub's virtual schedule tests this behavior. Large-payload wall-clock latency remains a separate measurement.

## Wire and recovery

Keep the closed-frame field layout. Version 1 stays canonical for 1–2 records, including the existing 47,175-byte maximum. Version 2 uses the same layout and is canonical for 3–256 records within 1 MiB. Both versions check nonzero count, consecutive heights, per-record bounds and exact payload length. Enforce the expanded range bound in the Rust batch-service inputs and signed submission, and in BatchInbox. Keep the attestation and transaction ABI fields. DA authenticates the complete payload, and D parses either version from the actual accepted commitment and independently executes records in wire order. Keep digest and raw transaction identities stable across retries.

Keep the B1 explicitly authorized old-branch drain limited to one original job of at most two rows, followed by its existing reconcile-only gate. Other jobs use normal catch-up. Preserve all existing held and signed jobs and L1 transaction ordering when RESUME advances the cursor. D still determines eligibility per height using actual L1 inclusion and its actual parent. An accepted batch with unavailable DA still stops D at that input.

## Acceptance

- With a ready snapshot offering more than two rows including padding, one eligible slot clears the complete bounded prefix. Continued G production after plan selection becomes later work.
- At the record or byte bound, select the largest fitting prefix. After finalized acceptance, select the remainder from the new cursor. A conflicting or incomplete source cannot advance the cursor.
- Historical v1 bytes, golden vectors and previously signed jobs remain usable. Reject over-limit, malformed, noncontiguous and noncanonical v2 payloads and submissions.
- Verify one wide batch through DA, Certifier, actual Inbox receipt and independent D execution. Bodies unavailable, expired origins, and RESUME cursor races retain their existing outcomes. Reuse the actual Force and RESUME entry points when exercising the schedule.
