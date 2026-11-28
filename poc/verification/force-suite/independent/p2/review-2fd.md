# First named P2 candidate independent review

Candidate `2fd5f0cdef2cf047a0020f92cd4e800188249baa`, root checkout `/home/jy/.codex/worktrees/fce4/megaroation_poc`. Verifier derived cases from P1/F1/C2/v10 and named decisions before reading candidate code. Requested named role `gpt-6.2-sol/xhigh`, project default tier; runtime tier telemetry unavailable. Read-only review, test files only under `/tmp/fs04-p2-independent.F6ePCXMS/`.

Pre-registered tests:33 original-e9 reader CLI expectations,9 r2 delta cases and15 report mutants all matched. Independent arithmetic covered196608 labeled mask cases and196608 callback test doubles,64 atomic/128 ordered ledger paths, proposal/budget boundaries. These are fixture/source checks, **zero SUT cases**; they do not establish authenticated RegionPort transitions, native Final, EVM controls or F1 runtime coverage.

Additional bounded review found four defects requiring a new candidate:

| Finding | Minimum reproduction and impact | Required correction |
| --- | --- | --- |
| Opaque bytes guessed as index | `repro-opaque-bracket-byte/bundle.json`: hash-bound `frames.bin` containing `[` was FAIL rather than opaque+INCONCLUSIVE | Explicit local `.json` index / `.jsonl` direct / other opaque adapter convention; no content-prefix guessing |
| Contradictory unavailable-trace cuts | `repro-missing-trace-contradictory-cuts/bundle.json`: provided start.tick>last.tick accepted as missing-input only | Independently validate known endpoint claims before trace availability; range/same-sequence contradiction is FAIL |
| Legitimate fanout rejected | `repro-trace-multirecipient/bundle.json`: original same source event/seq/time/kind/raw bytes delivered to another recipient | Preserve original-source consistency but allow distinct recipients; receiver dedup is `(run_id,recipient,event_id)` per FS01§3 |
| Self-contradictory report details | `repro-bound-report-pass-contradicts-observed.json`, invented source_ref accepted while values/axis remained shaped | Validate the three P2-owned canonical assertion rows from actual bound Intake, not merely verdict/count syntax |

Prior positive/negative outputs are in `result-2fd-{e9,r2}/outcomes.json`, `report-mutants-2fd/`; reproducible script/result manifest is `review-2fd-SHA256SUMS`, arithmetic script `oracle_replay.py`. The exact replacement candidate must rerun affected cases and the same bounded suite. Code fix success does not retroactively mark this original candidate verified. No broader protocol audit or FS01/shared-file modification is required.
