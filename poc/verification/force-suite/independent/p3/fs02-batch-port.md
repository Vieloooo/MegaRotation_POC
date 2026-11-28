# Minimal actual FS02 step batch port proposal

Exact accepted FS02 source: `adf96aa687f737ba36135dd5aecf24de2c13fdc2`, recorded in its documentation commit `751de6f161649bf190fbcd3126d93c98d7216855` at `poc/docs/force-suite/fs02/checkpoint.md:3`. No latest-branch assumption. Shared DTO dependency is exact FS01 R1 `899e7698e3a99a86063fc08b51c139c2ffdf6946`.

Read-only source mapping at that FS02 revision:

* `poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/governance.rs`: Event::observation at469, Decision at569, ProbeLog at683, Step at696, State::probe_event at812, State::step at933.
* `poc/prototypes/i1b-runtime/tests/fs02_component.rs`: existing registry/signing fixture/report delivery helpers at153,171,211. A runner can reuse the actual signed report and step path; it must not implement a parallel selector.

One verification-side Rust runner process loads the registry/public config and fixture signing keys once, then streams batches of case inputs. For each independent mask it creates only a fresh case-local State, delivers two actual authenticated rounds and explicit public-prefix/clock/budget inputs through the same State::step. For a64 directed transition path retain that State through every simultaneous/ordered intermediate input. Batch boundaries and flushing affect I/O only, not protocol time. Do not start one process per mask. No new production schema or generic plugin API is proposed; serialize existing Event/Step values where available, otherwise a tiny verification-only carrier of the existing fields.

Input supplies only fault/reply identity data and public observations; expected target/mask/reason stays in FS04. Output keys are case/step/round plus actual `Step.probe_log`, `Step.decisions[signer].{reason,target,candidate_mask,order,progress_us}` and `Step.actions` with evidence refs. An envelope `Step.reason=NO_QUORUM` after a valid single-signer proposal is distinct from that signer's STALL_ELIGIBLE decision; do not compare the wrong reason or call a proposal an accepted transaction.

Separate counters: cases completed, actual step invocations, authenticated replies, proposals, signatures, released broadcasts, EVM receipts and unique valid on-chain control logs. A pure step run may honestly have many actual SUT steps and proposals but **zero** on-chain controls. Failed/replayed receipts do not inflate effective controls. Existing P2 mocked callback counts remain historical test-double counts and are not relabeled.

Required owner binding before running this port: the exact registered module/export build at the above SHA, fixture registry/authenticated probe construction and public-observation input hook. FS04 can supply case batches and compare outputs; FS02/FS01 retain ownership of their component and shared build/types. No source changes there are made by P3, no build or actual FS02 matrix has been run here. This cheap runner is not a G1/K4 prerequisite.
