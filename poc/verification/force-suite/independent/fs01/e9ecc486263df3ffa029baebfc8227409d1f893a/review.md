# Independent review of original FS01-I e9

Review target `e9ecc486263df3ffa029baebfc8227409d1f893a`, read with `git show` only after P1 source freeze. Original contract SHA-256 `177561c8b383de0663665020b952af9e4ed60ebd7afe0d19d7215eb17dfd893b`, scenario schema `c59e833e36b8e2e9bd60e552f7a485569eab71ef9c5b005b09ef82ae78f566c9`, evidence schema `4eb0df2d120a85d36c2e5be0de5bfa1f9de5448980907c5dfbf775aeb090712d`. Copies are exact original bytes, never edits to FS01. Revised candidate **not supplied/not reviewed**, original review does not approve a future revision.

Docer and Verifier read frozen sources first, then this exact contract/schema. Semantics suffice to start a bounded consumer: contract§3 lines45,49–53 names raw trace, RegionPort, full signer observations/budget and output references; §4 lines61–65 names G key vs virtual acceptance time, raw receipt positions and independent D; §5 lines71–75 names controlled persistence/journal and artifact streams. Existing fields should be wired, not duplicated.

Minimum unresolved encoding/locator blockers for proof assertions:

1. **Exercised raw roles and joins.** Outer FileRefs alone do not define how to decode direct artifact vs ordered index, find a record, or join trace→raw Grant/Ack→identity/incarnation/journal seq/state hash→released effect, probe/signature/receipt/G/D. Agree small codecs and completeness witnesses for the first actual trace. The local FS04 JSONL/index adapter can consume bound outer bytes now; no opaque bytes are promoted to protocol facts. A self-consistent rehashed manifest/trace deletion cannot prove source completeness without an independently decoded frame/journal prefix. Missing such support is INCONCLUSIVE, not invented PASS.
2. **Governance replay cut.** Original contract line76/schema Snapshot requires six component refs if present. Coordinator decision3 narrows the prerequisite to complete durable governance snapshot bound to committed cut and existing identity journal/public/delivery refs, replay from through.seq+1 including WAIT/retry attempts. It does not establish universal online atomic snapshot/restore. Await precise revised shape/codec without blocking raw short-trace intake.

Sources: C2§§2–8,11 (reply/deadline/inputs/persistence and six replay outputs); F1§4 lines150–155 (actual control/stage/prefix/replay evidence); v10 GFR§4.7–4.8 (ordered record and unchanged WAIT pc). Named decisions1–2 resolve age equality and payload-changing prebroadcast expansion. They are adapter decisions, not retroactive C2 claims.

The supplied example is synthetic/dirty with zero hashes and missing streams; it is a loader negative, not a recorded short run. First positive recorded path may use e9 interface example line86 (Close pending cid→reload→old Grant redelivery→new cid Ready/Enter) once the actual joins are emitted. Real K1–K4/final crypto and full-prefix verdicts remain pending.

Models: named Docer catalog `gpt-6.2-astra/high`, Verifier `gpt-6.2-sol/xhigh`; project config `service_tier=default`. Actual runtime tier/Fast telemetry is unavailable. No FS01 path, protocol source, submodule or another chat's registration was edited in this review.
