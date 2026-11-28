# Actual009 companion handoff

This is the next finite slice of the existing `actual_g1` checker. Source-first contract `18b0bbe0238d66ff6a55229b4ae4c7af4c2ab4fe` and supplemental source preparation `9073f73c9ba81c48189019a2defc58766caaf39e` precede the implementation. See `task-contract.md`, `source-first-findings.md`, `source-pins.json` and `input-bindings.json` for norms, independent expectations, source reuse, exact immutable input pins and six separately pinned supplemental originals. They do not alter the producer archive or imply that those six files were producer-indexed.

The existing CLI remains:

```sh
python3 -B poc/verification/force-suite/actual_g1/intake.py \
  --root /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/g1/k4-delivery-009dc2f-1 \
  --output OUTSIDE_ORIGINAL/009-report.json
```

Python API: `actual_g1/intake.py:check_prefix(root)`. Use its exact verified checker checkout and source hashes. Companion format remains `fs04-actual-g1-prefix-v1`, with runtime, evidence integrity, scoped assertions, whole-F1 verdict and locators separate. This is not the P2 `fs04-report-v1` format. Existing FS06630 static pages/pins are preserved; no FS06 report adapter, page code or schema is changed here.

Each new official report must bind checker revision/code hashes, producer009, bundle `996602404c7f16ec7ff9ab3ce36ce4f3ddfe463358126f275c4b10c87c4519ce`, outer `c3574699510fd45d0346bc4830bebc10a436b725a1954d7a631938e984d466d8`, and this independent input binding. Do not reuse the630 report's nonce/hash or scoped deadline failure. Replay completion at46s/seq32351 is a runtime fact, not full F1 acceptance.

The first completed thin acceptance is checker `3aa5a6f51ba242a67de71d28f78f5ab66fd1edd5`; its original record is preserved byte-for-byte in `thin-checkpoint.json` and the data-disk Tester outputs. Its report SHA256 remains `6b4e575d1e5fea50b6ac4f210658c85fd5dcd434730da7a10b86da5590fc8788`. See `review-3aa.md`.

The authorized Final supplement is now accepted at checker `95989f224fb02d807ef23bfa77b048508110e61b`; current `checkpoint.json` records exact report/tool/source/Tester hashes. Official report SHA256 is `b0f9eb5b75d9d216d87366e54a1e71edd8763a7f3c558b8ace709754651d10a8`. See `review-959.md`. A later documentation commit is distinct from either tested checker SHA.

Use the same CLI above with both optional arguments to consume the independently verified Final tool:

```sh
--final-build-record /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/actual-g1-009/final-builder-01/build-record.json \
--final-build-record-sha256 1097ed17facc4737ad00030961ced4eb00d71eeb3d76d2fa631b31f64ada747c
```

Python equivalent: `check_prefix(root, final_build=(Path(record_path), externally_trusted_sha256))`. The externally trusted record hash and actual tool/source hashes authorize this exact binary; a report's own revision claim does not. Without both optional inputs, Final crypto remains explicitly INCONCLUSIVE. The actual helper is generic over its registry/config/H3RS/package input files and has no case-id or caller-supplied subject/namespace override.

The current companion adds `protocol_assertions[id=009_H1_FINAL_CRYPTO]=PASS` and `checked_prefix.controls.delivery.h1_publication.final.status=FINAL_AND_SUBJECT_VERIFIED`. Consumers keep this separate from top-level `verdict`, `f1_suite_verdict`, runtime and `missing_facts`. The same report format/API is retained; FS06's completed630 static pages are preserved.

Proof limits remain explicit: no full production GFR/Merge/D reducer is used as oracle. Full G-admission/public replay and intermediate governance State replay remain unverified; independently reconstructed D execution is bounded toh1. Whole F1 case count remains0 and verdict INCONCLUSIVE. Any actual checked violation retains FAIL precedence. No all-system online snapshot prerequisite is introduced.
