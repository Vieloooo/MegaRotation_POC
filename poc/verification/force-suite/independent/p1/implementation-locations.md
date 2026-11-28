# Post-source-commit read-only entrypoint locations

Only after committing independent expectations as `32c8ef5231d38d9e4295f13c69d94314130130b3`, root used `rg -n` on baseline production declarations/imports to locate future consumers. No algorithms were imported/run to derive expected results. These are **old baseline entrypoints, not FS01-I API acceptance**. `poc/docs/contracts/force-suite-v1.md` is absent in this exact baseline; no new FS01 contract was read or guessed.

| Responsibility | Baseline location/symbol | Use/limit |
| --- | --- | --- |
| Existing governance | `poc/prototypes/i1b-runtime/src/m1_smoke/governance.rs:129` `Signer::poll`; old `STALL` at15 | FS02's actual new step entry still needs exact interface binding. The old2s constant does not alter frozen F1's3s. |
| Lifecycle/controlled runtime | `m1_smoke/worker.rs:21` Launch, :76 StepJournal; `hub.rs:43` MAX_EVENTS, :614 Launch | FS01 owns integration and same-identity repeated cid; no changes here. |
| GFR | `poc/crates/viewer-gfr/src/replay.rs:310` advance_global, :553 regular, :612 force, :782 expire | Future independently driven event vectors, not an oracle dependency. |
| Historical selection | `poc/crates/authorization/src/history.rs:33` RegionalPolicy::select; ActivePolicy/HistoricalPlan | Future real Plan vectors call SUT and compare separate expectations. No selection code reused in source calculator. |
| Real Authority | `poc/contracts/src/CommitteeControlAuthority.sol:37` checkSignatures; inherited `ControlAuthority.sol:63` submitForce, :86 accept | Future real Anvil evidence/revert vectors; no Forge/Anvil launched in P1. |
| Existing boundary inputs | `poc/verification/m3-auto-force/l1-vectors/run.py:357` run_profile; `plan-vectors/tests/history.rs:399` policy variants, :543 watermark/same-block, :773 source=None; M2 gfr-vectors/tests/force.rs | Eligible reuse candidates only. Old results or this location list do not satisfy same-integrated-SHA coverage. |
| Batch/D | `poc/crates/batch-services/src/batcher.rs:162` build, :350 reconcile; `poc/crates/derivation/src/derive.rs:396` step, :403 advance | Future actual FIFO/Inbox and independent D inputs; do not use their algorithms for oracle results. |

Shared-code boundary discovered: `poc/scenarios/m3-auto-force/l1.py:10–16` imports M2 l1 and run_anvil; `poc/scenarios/m2-healthy-force/l1.py:13–24` imports `poc/crates/l1-adapter/tests/run_anvil.py` codec/spec. Therefore future FS04 reuse of those encoders/signing helpers would share a dependency with transaction construction. Track exact helper hashes, add independent hand-written known-byte/domain/tamper vectors and disclose the limited independence. **P1 imports none of those modules.** Wire format agreement alone would not prove independent encoding, signature authorization or policy correctness.

P1 stops after source arithmetic and this location map. No FS01/shared contract/schema/runtime/production or submodule file was changed, no main update/push or external-chat message was sent. Exact FS01-I SHA/hash is the next coordination input.
