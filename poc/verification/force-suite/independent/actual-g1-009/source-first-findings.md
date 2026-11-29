# Independent009 source preparation

Before implementation: spec/Docer and verifier independently read the frozen norms and009 raw inputs. Neither production reducers nor producer report claims served as expected output. `source-pins.json` records exact norms/codec sources; `input-bindings.json` records the immutable input bytes and shared independent primitive sources.

F1 source: `poc/docs/milestones/Force专项测试规范.md` §1, K4, §3 (actual inclusion/N64/per-height comparison), §4 (evidence and verdict scope). C2 source: `poc/docs/milestones/多签委员会轮换状态机规范.md` §§2,3.1,5,8–10. Source-only codec inspection locates H3RS/GFRP/PELG/typed domain bytes and exact release-State envelope; no source execution constitutes protocol proof.

The h1 original `runtime/results/01.bin` (1493 bytes, H3RSv1) contains descriptor bytes `[10,969)`, body `[973,1090)`, 92-byte Final `[1094,1186)`, physical chain repeat `[1194,1311)`, and genesis evidence `[1358,1493)`. These match the corresponding q5 publication and supplied genesis descriptor/anchor. The q5 publication is finalized at its actual public key11073000, G recorded seq1005/received11074000 with gpos `00010000000000a8f5e8040000000000000005`. These are measured archive facts, not rewritten F1 reference times.

The two readers independently see b6 at13.500000/13.510000 and DA/execution at13.500250/13.510250. Each reader's own DA/frame/parent/DEP produces the contract's known h1 state and native hash. There are23 covered L1 blocks, one derived row and one batch action in each checkpoint. The official checker must check all these joins itself; this preparatory spot computation is not its acceptance result.

Control preparation independently recovered three original RLP EOA senders/receipts over canonical b0…23. CREATE b3/tx0, Inbox batch b6/tx0 and submitForce b8/tx0 have nonce0/1/2; queue batch1 then governance2. Three actual indexed Sign effects recover committee members0/1/2 on the same digest; the included pack is the sorted two-member subset0/1. Seven release attempts preserve the same governance bytes/hash/nonce. One batch, one authorized Force, three Sign effects and seven release attempts remain distinct counts.

The governance index supplies2765 decision/Ack pairs,11 release-State files and final state-current. Independent preparation recomputed the11 State digests and exact `[binding,State]` head envelopes, predecessor declarations and final envelope. It did not recreate every intermediate State. The ForceResolution atseq12090/t26.001 records next missingh2, Expire42, SessionEnd48, deadline42; the frontier SHA is source provenance. PublicHalt isseq28376/t42.001;250 subsequent governor steps have no actions throughseq32351/t46. The33.001/.011/.021 budget quotes forecast completion50.75, beyond Expire42.

Raw Final/registry/key material is present. The old standalone verifier hardcodes `I1b/storage/pop/v1` while009 uses `PoC/Registry/PoP/v1`; it is incompatible without a specifically verified adaptation. Matching92-byte Final copies, subject/bitmap and body hashes cannot establish BLS validity. Keep full Final/G admissibility and whole F1 INCONCLUSIVE. No full-system atomic snapshot is required to make these finite raw/execution checks.

This document freezes independent expectations and proof limits; it does not claim that the new checker has passed. Later candidate review and exact-SHA Tester evidence are recorded separately. Original8b630 report/pins and all three archive inputs are preserved.

Preparatory evidence on the data disk (not candidate acceptance):

- `fs04/actual-g1-009/source-preparation/h1-source-check.txt`, SHA256 `1a4db4c70b68b4d73a6a2fa95c105077842c9ecd628920da8661c3c5ff63f0f7`: original inline command and observed h1 output, transcribed from the session without rerun.
- `fs04/actual-g1-009/independent-preparation/SHA256SUMS`, SHA256 `380ccbad68cadeb7495c3d9051dd22c7ed19351ab532c3d386762cd86a0b6e46`: six archived control-preparation files, including script `original_009_control.py` SHA256 `4ddb6a6d93bbd9ee14cf8198a95850b34ee2faa98d0c7251ec1361662bd51647` and observed `original-009-control.log` SHA256 `d1196a5d6ae0c8a562d68bbe05f38473604322b6a299275011f5b38265ceb1e5`.

All paths above share `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/`. These checks do not authenticate BLS Final, re-execute producer reducers, prove a full governance replay or count as F1 cases.
