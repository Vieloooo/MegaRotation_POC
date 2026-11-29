# FS03 thin integration API

FS01-R1 is consumed from exact `899e7698e3a99a86063fc08b51c139c2ffdf6946`
(local `f81fe3828527df4191d36e7559bcc2057fec121f`). Shared values come
from `poc_native_runtime::m1_smoke::force_suite::types`. The two FS03
modules are not registered in the shared module by this feature. FS01's
single writer registers `delivery_source` and `delivery` at integration;
the dedicated `tests/fs03_component.rs` loads them with `#[path]` meanwhile.

## Calls supplied by the controlled host

1. Create each `CommittedGSource::new(public, genesis, dep_fixture)`.
   On an actual GFR commit call `capture(ChainView, control_coverage,
   processed_resumes, batch_reader_visible_us, &[RowAcceptance])`.
   `RowAcceptance` supplies height, actual accept sequence/tick and original
   source/physical-ancestry references for each new row. The capture checks
   the actual execution state, DEP, native hash and immutable prefix. Each
   row keeps its own public position/key; the query gpos is the captured
   `encode_position(pc)`. Retain the exact job gpos on both source views.
   `read(&SourceQuery)` returns a range carrier implementing existing
   `BatchSource`; unavailable named material is WAIT. Each source must
   separately cover the cursor's required RESUME. Sufficient control
   coverage may differ between readers; the certified content must agree.
2. Use `Delivery::open(run_root, service_config, batcher_reader,
   certifier_reader, submitter_key, certifier_key, da_key)`, with distinct
   reader names and `source_fixture=delivery_source::SOURCE_ID`.
   `prepare(event_seq, tick_us, &batcher_cursor, certifier_cursor_option,
   &batcher_source, &certifier_source, LegacyTerms)` returns idle or a
   `PreparedBatch`. Supply independently verified `CurrentCursor`s from
   each named gateway reader. FS01 supplies/reserves the real caller nonce;
   terms are pinned once the active FIFO range is selected. An unresolved
   outbox keeps its original raw bytes/hash/nonce and blocks its successor.
   Command IDs use checked `event_seq*16+stage`; preserve host event sequence
   across retries and restarts.
3. After the output Ack is verified, `PreparedBatch::released(release_seq)`
   constructs shared `L1Enqueue` with lane `Batch`. Serializing that action
   allows `delivery_port.release_batch(enqueue, action)` to
   forward the exact fields to FS01's queue. Only the unique FS01 driver
   sends/mines, resolves unknown broadcast and allocates queue order. Never
   derive a fresh nonce or transaction for an unknown original send.
4. Supply successful original driver replies to
   `observe_inclusion(mine_reply, inclusion_us, observed_us, next_event_id)`
   and `observe_finality(finalize_reply, next_event_id)`. These record
   distinct shared stage events. Ordinary inclusion does not reconcile or
   advance either finalized cursor. Call `reconcile(event_seq, prefix)`
   only with the Batcher reader's complete sealed finalized block prefix,
   including genesis. The wrapper checks the original transaction hash
   before delegating to the existing durable Batcher.
5. For each independent D reader, call `DeliveryReader::open(run_root,
   reader, public, genesis, validated_dep, driver_config, l1_genesis_hash)`.
   Deliver only that reader's sealed `FinalizedBlock` through
   `receive_block(block, visible_us, next_event_id)`. Supply original DA
   bytes with `offer_da(position, bytes, tick_us, next_event_id)`; wrong
   bytes reject while leaving the acceptance unresolved. `step(tick_us,
   next_event_id)` returns `ReaderProgress { events, wait }`. This actor
   has no G/source/checker input. It runs the existing `GatewaySource` and
   `Derivation` with window 64. On reopen, replay this reader's verified
   history and DA before restoration can progress. Existing checkpoints
   are validated by the existing D replay code.

`next_event_id` is the host's persisted, nonzero delivery-event allocator.
All stage methods take `&mut u64`; replay returns the original stored event
and advances the supplied allocator past it. Preserve the allocator and
event evidence with the controlled host journal. Source arrivals from the
designated Batcher G view are recorded once using `record_g`; the
Certifier's capture is independent certification material, not a second
arrival. Availability methods independently pause Batcher, Certifier and
DA. Schedule attempts/restoration explicitly; no wall clock advances work.

## Evidence and integration gates

Returned events use shared `DeliveryEvent`, `DeliveryStage` and `FileRef`.
Persist and release them through the existing Grant/Ack path. The module
stores immutable raw material under `run_root/delivery/raw/`, events under
`delivery/events/`, original jobs/raw transactions under `delivery/jobs/`,
and validated reader checkpoints under `delivery/readers/`. A/S are the
raw G_COMMITTED and INCLUDED transitions; FS04 counts continuous heights
and computes the service curves independently. Original inclusion and
observation ticks remain separate. D_EXECUTED raw files carry actual parent,
origin/deadline, DEP, Kept, account state/root, native hash and inclusion.

FS01 must wire the exact G captures, named finalized gateway deliveries,
nonce/queue release, actual mine/finality replies and scheduled service
attempts. These are hooks into existing components, not new Hub/driver
implementations. Bind N64 and the existing public config/DEP/driver identity
in the run manifest/checker; 40 s remains a measured service budget.
Real K1/K2/K3 complete frozen prefixes, same-slot governance plus batch,
two-reader timing/service bounds and the p* long run remain integrated
acceptance gates. Component witnesses cannot mark those gates PASS.
