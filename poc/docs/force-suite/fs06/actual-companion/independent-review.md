# FS06 actual-G1 companion independent review

Candidate `4b053f5a4821f83eaf8e8f4a77ea3dadb7862648`, reviewed from a clean checkout. Expectations were derived from the FS04 interface revision `90b65938cd32e3e33b719ea192ffb232335865fe` before candidate inspection, then frozen with the locator clarification at `96914b0745c5bf7b1c17e6d54fcf70307d6d24c1`. The [mapping contract](mapping-contract-v1.md) and [approved pins](final-pin-v1.md) govern this review.

## Intake and fixture checks

- Verified the approved external pin manifest (`52ff3647c2e659e7a9338bcd9ab9443b0c5b47dc71f77399b3d0ba5dfa560904`), exact clean FS04 checker `8b308e6361f0d3f007b9995757e44ed4280d9730`, its seven file digests, the approved report, bundle, and outer manifest digests. The checked-in actual pin matches the external authority. The actual adapter verifies source and pins before executing an isolated `check_prefix(bundle.parent)`, requires a complete typed JSON match and checks source state and original input bytes again before projection.
- Report metadata identified 15,980 trace tape spans, 14,417 trace event payload locators, 14,382 ancillary frame payload spans, 7,191 ancillary root-record spans, and 25 governance decision locators carrying a trace sequence. Candidate location rules cover each source category. Ancillary sequence associations are attributed to the pinned FS04 match. Shared-code references remain attribution text.
- `python3 -B poc/verification/force-suite/replay/test_actual_companion.py` passed seven format-only tests, and `node --check poc/web/force-suite/replay.js` passed. Independent test-only fixture projection covered two scoped outcomes, accurate original report text and raw byte slices, separate runtime outcomes, exact adjacent event IDs over `2**53`, source attribution text, and nine rejections covering invalid SHA, span, sequence, path and binding.
- The candidate CLI rejected the earlier 90b report, a different bundle, a byte-altered copy of the detached companion, and an unknown format, with no new export. The detached-copy case exercises the required original path rejection. Candidate format-only tests exercise report SHA rejection, typed-value mismatch, dirty checker, checker source mismatch, and a worker exit without report output. The sealed inputs remained read-only.
- One direct old-P2 CLI export using the supplied read-only `8a4d18f76c72842ef8f422896682cbb72df85291` checkout displayed four attempts, INCONCLUSIVE, sample provenance, zero SUT cases, exact original report text and the supplied axes and coverage. All four original checker digests match. The page SHA-256 is `2cb83a417d9da39cda7e41a0c0b283d64f49f1ec41ed5b0d632884417d27748b`.

Artifacts for this review are under `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs06/actual-companion/independent`. Reproduction uses `prepare-format-fixtures.py` and `check-format-fixtures.py` with `format-fixtures-v3`. The P2 output is `p2-direct-4b053f5/index.html`. These are offline intake and projection checks. They carry through the checker’s existing evidence scope and leave protocol execution and whole-F1 acceptance outside this review.

## Sealed 630 export

The exact candidate ran one checker recomputation under the shared heavy-job lock. The first lock wait expired after 180 seconds before it started the checker. One requeue acquired the lock and completed the export in 25.83 seconds, excluding the lock wait, with a maximum RSS of 464,284 KiB reported by GNU time. Python 3.12.8 used coincurve 20.0.0 and jsonschema 4.23.0. The export process and its lock wrapper exited with status 0, and the source hold was released after the source-dependent checks.

```sh
FS_JOB=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128
FS06_OUT="$FS_JOB/fs06/actual-companion"
FS06_REVIEW="$FS06_OUT/independent"
flock -w 900 -E 75 /tmp/megaroation-poc-heavy.lock \
  /usr/bin/time -v -o "$FS06_REVIEW/actual-630-4b053f5.time.txt" \
  env TMPDIR="$FS06_REVIEW" python3 -B poc/verification/force-suite/replay/generate.py \
  --bundle "$FS_JOB/fs01/g1/k4-control-630b5ef-1/evidence-bundle.json" \
  --report "$FS_JOB/fs04/actual-g1-630/tester-8b308e6/630-report.json" \
  --fs04-root /home/jy/.codex/worktrees/fce4/megaroation_poc \
  --output "$FS06_OUT/actual-630-4b053f5"
python3 -B "$FS06_REVIEW/check-static-export.py" "$FS_JOB" \
  "$FS06_OUT/actual-630-4b053f5/index.html"
```

The 70,679,341-byte page has SHA-256 `daf3ad34c21285b555802b8a4fd95e09975d4b96ddd3fcbc8f2883e8feb131d7`. Static round-trip verification checked the full report text against its original bytes and all 31,907 events against the original trace for order, exact raw text, per-line SHA-256, file hash, half-open byte range and payload `FileRef`. It checked the actual status split of scoped FAIL, whole F1 INCONCLUSIVE, and CHECKED_AVAILABLE_PREFIX with runtime COMPLETED and exit 0. The first difference preserved the expected `42000000` and observed `32750000` virtual µs and linked trace sequence 11869 to `runtime/trace-raw/00011869.json` at `bytes:0:4185`. The static page preview matched the first 256 original bytes of that range. The round-trip result is recorded in `static-export-4b053f5.json`.

The candidate met the reviewed intake and static presentation contract. The scoped FAIL remains the protocol finding. Browser pagination and navigation are the separate same-page acceptance check.
