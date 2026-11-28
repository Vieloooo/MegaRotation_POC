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

The first completed thin acceptance is checker `3aa5a6f51ba242a67de71d28f78f5ab66fd1edd5`; `checkpoint.json` records the official report absolute path/hash, source ledger and finite same-SHA review/Tester results. The report SHA256 is `6b4e575d1e5fea50b6ac4f210658c85fd5dcd434730da7a10b86da5590fc8788`. See `review-3aa.md`. Any later documentation commit is distinct from the checker SHA in that immutable report. The next authorized Final crypto supplement has its own frozen contract/source/input pins and is not yet implemented or tested at this checkpoint.

Proof limits remain explicit: supplied native Final/registry bytes still need a compatible independently verified BLS checker; no full production GFR/Merge/D reducer is used as oracle. The supplied release-State boundaries and predecessor declarations do not amount to recreating every intermediate governance State. Whole F1 case count remains0 and verdict INCONCLUSIVE. Any actual checked violation retains FAIL precedence. No all-system online snapshot prerequisite is introduced.
