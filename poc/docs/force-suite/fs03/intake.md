# FS03 component intake — 2026-11-28

Authorized checkout: `/home/jy/.codex/worktrees/force-fs03/megaroation_poc`.
Initial HEAD: `82fc03a2fd3140dcc7605204319bce8827a3fd89`, clean and detached.
Working branch: `codex/force-fs03-continuous-delivery`. No second worktree,
source-checkout implementation writes, main updates or pushes.

FS01-I pin: `a0ce12ba328a6a83c39b447d8e84b627b5088609`;
materialized `force-suite-v1.md` SHA-256 verified as
`8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`.
v2 design SHA-256: `95868b06d71b170dce84c9ec612beae83c161595520390191130feadd12d88ab`.
Regional BFT remains uninitialized in this managed worktree at gitlink
`691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6`; it will not be modified.

Saved local thread metadata confirms lead `gpt-6.1-sol/ultra`, Docer
`gpt-6.2-astra/high`, independent Verifier `gpt-6.2-sol/xhigh`.
Project config explicitly requests `service_tier="default"`. Available turn
records/database do not expose the effective service tier; this is a telemetry
limit, not a claim that config proves runtime tier. The coordinator supplied
the lead default-tier setting before startup. All new agents are instructed
to disable Fast and use default with the specified role effort.

Read: root AGENTS/DESIGN, v10 handoff/setup/v2, FS plan and FS03 handoff,
F1 delivery/long-run requirements, batch/derivation contracts, v10
Batcher/GFR/pipelines, model policy and dispatch/decisions/interface freeze.
The regional-bft-conformance skill frames distinct acceptance/finality/data
delivery and WAIT expectations. Source-first expectations are owned by the
independent Verifier, implementation by one Builder after contract freeze.

FS01 owns shared DTO/schema, module registration, Hub, unified L1 driver,
ABI/proto/manifests/locks and l1-adapter. FS03 supplies two runtime modules
and the batch lane Python adapter; no alternate shared protocol types.
Existing Batcher source replay already supports successive subranges from
one gpos; `DerivationConfig` already supports N64. No crate repair is
currently justified by a concrete failing case.

Artifacts/temporary harness/cache/target belong under
`/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs03/`.
Initial free space was about 1.3 TiB there and only 15 GiB under `/home`.
Every Rust build/heavy run uses `flock /tmp/megaroation-poc-heavy.lock` and
`CARGO_BUILD_JOBS=2`. Component vectors precede integrated K1–K3 and p* gates;
no component result will be reported as F1 completion.
