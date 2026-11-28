# FS06 actual-G1 companion checkpoint

Status: **the actual-companion intake, export and bounded browser checkpoint passed on source candidate `4b053f5a4821f83eaf8e8f4a77ea3dadb7862648`**. The fce4 source hold was explicitly released immediately after source-dependent verification. The one browser check ran after the coordinator confirmed FS02's narrow validation had finished. Whole F1 remains INCONCLUSIVE; the original scoped deadline failure remains FAIL. Final delivery adds documentation only to the tested source.

## Revision and contract

- Worktree `/home/jy/.codex/worktrees/23bc/megaroation_poc`, branch `codex/force-fs06-actual-companion`, starting exactly from `2d60e8709149b9ba4681b0f9bff6fe291628b5fb`. Original branch `codex/fs06-force-evidence-replay` is preserved. No new worktree or user chat was created.
- Source candidate: `4b053f5a4821f83eaf8e8f4a77ea3dadb7862648`.
- Local mapping/expectations freeze: `96914b0745c5bf7b1c17e6d54fcf70307d6d24c1`. Mapping SHA-256 `cbb1197c6abed100887aac4d781f4e70806a4c8d5ebf70cc69db2b704286b7cd`; independent expectations `515af83f31c2a89eafaa010023df6488c2e26ab06be105540ffbead334f44505`.
- Commander contract file SHA-256 `f2d686904fbfeaf929517d1c6c287bf315154d36bd956adad6701f4e1c62e51d`; exact interface reference `90b65938cd32e3e33b719ea192ffb232335865fe`. Its reviewed report was used only for field structure, not final acceptance.
- [Final pin authority](final-pin-v1.md): checker `8b308e6361f0d3f007b9995757e44ed4280d9730`, external pin file SHA-256 `52ff3647c2e659e7a9338bcd9ab9443b0c5b47dc71f77399b3d0ba5dfa560904`, seven source/binding hashes independently checked. Final report SHA-256 `67c1cc8e4af6aabc05d1c8970f4f8562344ba2bb2f8cc0f04a686aeb4f42d831`.

## Behavior and boundaries

The existing CLI and offline viewer now have an explicit `fs04-actual-g1-prefix-v1` branch. It authenticates independently fixed checker/source, bundle and report pins, runs `check_prefix(bundle.parent)` in an isolated Python process, and compares the complete JSON including types. Scoped FAIL exit 1 and INCONCLUSIVE exit 2 are valid report outcomes. The original P2 pin, code hashes and `validate_report` path are retained.

The actual view separates scoped verdict, whole F1 verdict, evidence integrity, runtime status/exit, authorized Authority record count, governance release count and producer observations. It preserves the exact report text with lazy DOM mounting. It does not invent P2 axes or coverage. Protocol locators retain their complete file/hash/byte-range/trace-sequence origin; supported shared-code references are text attribution. Trace/raw payload links receive direct checks, while frame/journal/root-ledger associations are attributed to the exactly matched FS04 report. File hashes are cached and raw previews are bounded. The renderer remains one page with at most 50 mounted event rows.

The sealed input is the old `k4-control-630b5ef-1` bundle, SHA-256 `b417f6d072aa8f1eaf4de92018019728a19fba371127b82875f2671e638e3f14`, outer manifest `6402bf3164e0bbf2fa93c41c20abb4ce1fc68db310f20c624318aef7f165ee78`, producer `630b5ef4f8b596b94597adf740eecc3820c89544`. It is independent of the unsealed new 009 run. No new mutable prefix is read.

## Generate from the pinned original

From this checkout, while the original checker path is clean at its exact pinned revision:

```sh
FS_JOB=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128
TMPDIR="$FS_JOB/fs06/actual-companion/tmp" GIT_OPTIONAL_LOCKS=0 \
  flock /tmp/megaroation-poc-heavy.lock \
  python3 -B poc/verification/force-suite/replay/generate.py \
    --bundle "$FS_JOB/fs01/g1/k4-control-630b5ef-1/evidence-bundle.json" \
    --report "$FS_JOB/fs04/actual-g1-630/tester-8b308e6/630-report.json" \
    --fs04-root /home/jy/.codex/worktrees/fce4/megaroation_poc \
    --output "$FS_JOB/fs06/actual-companion/new-630-replay"
```

Output must be new and outside the archive/checker. The report retains original checker absolute paths. Moving the checker or changing its revision must not be worked around by rewriting report locators or suppressing strict differences. The exported page is self-contained and requires no checker or server for viewing.

## Verification scope

Builder's seven synthetic format tests, JavaScript syntax and diff checks passed. Independent source review and fixture checks exercise typed JSON comparisons, exact pin/report matching, path/symlink/hash/range/trace binding, known ancillary/source-attribution scope and output preservation. The minimal old-P2 direct CLI uses the coordinator's read-only `readonly-checker-p2-8a4d18f` fixture, retains all four sample attempts and the INCONCLUSIVE result, and does not modify the fixture. Full historical matrices are not repeated.

No Rust build, protocol SUT, formal case rerun or long run was part of this task. The one real 31,907-event page was tested at its actual size; previous 321-event checks are not capacity evidence. Accepted import and presentation checks do not imply F1 PASS. The original deadline assertion remains expected `42000000` versus observed `32750000`, with scoped FAIL / whole F1 INCONCLUSIVE / CHECKED_AVAILABLE_PREFIX kept separate.

## Observed real import and source-hold release

The exact source candidate exported the original 630 archive after one isolated recomputation matched the complete final report JSON including types. The first 180-second heavy-lock wait timed out without calling the checker. A single requeue acquired the lock and executed the one actual checker/export call. The export and lock wrapper exited 0, preserving the report's scoped FAIL. GNU time measured 25.83 seconds wall excluding lock wait and 464,284 KiB maximum RSS, with Python 3.12.8, coincurve 20.0.0 and jsonschema 4.23.0. These are host diagnostics, separate from protocol virtual time.

Primary page: `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs06/actual-companion/actual-630-4b053f5/index.html`, 70,679,341 bytes, SHA-256 `daf3ad34c21285b555802b8a4fd95e09975d4b96ddd3fcbc8f2883e8feb131d7`.

The [independent review](independent-review.md) accepts intake and static projection. Its full round trip checked all 31,907 original trace records, exact bytes, LF-inclusive SHA, source file hash, byte spans and raw `FileRef`, plus the exact original companion text. It preserved runtime COMPLETED / exit 0 separately from scoped FAIL / whole F1 INCONCLUSIVE / CHECKED_AVAILABLE_PREFIX. The first difference locates trace sequence 11869, `runtime/trace-raw/00011869.json`, SHA-256 `f449eda0e6152d7b9d1a549f8efc107cb6d0de4ed919b9b752b8f6ffee323901`, `bytes:0:4185`, with the original 256-byte preview.

All necessary source-dependent direct CLI negatives and the minimal pinned P2 regression completed before the fce4 source hold was explicitly released. FS06 has no further need for that source freeze. Subsequent checks use only the self-contained static artifact. `source-hold-release.json` records this boundary under the job's `fs06/actual-companion/` directory.

Independent artifacts under that directory's `independent/`: `static-export-4b053f5.json`, SHA-256 `af9af7cb4d8a35d78b55cc4cc47ab085d1bec853fb3d428d2e24a391cd33ae6c`; exact commands, logs, timing, fixture and negative results are retained alongside it. The P2 direct page SHA-256 is `2cb83a417d9da39cda7e41a0c0b283d64f49f1ec41ed5b0d632884417d27748b`.

## One actual-size browser check

Firefox 161.0 / geckodriver 0.37.1 loaded the same 70,679,341-byte page from `file:` in one isolated, loopback-only session, with a 1366×864 CSS viewport and zero page resource entries. The run used the shared heavy lock only after the coordinator reported FS02's short compile and five exact targets complete. It used no fce4 source or additional actual recomputation.

The displayed range was seq 1–31,907, and representative first/next/reverse/middle/last/filter/first-difference actions mounted 50/50/50/50/7/1/50 trace rows. Middle seek reached seq 15,951; last navigation reached the actual terminal row. First-difference navigation cleared the filter and selected seq 11869 with the exact payload path, hash, `bytes:0:4185` range and 256-byte preview. Opening the lazy exact-report pane produced 33,659,713 UTF-8 bytes with the approved report SHA-256. Expected/observed deadlines, separate runtime COMPLETED/exit 0, one authorized Authority record, seven governance releases, one producer resolution and unresolved GFR/D facts remained visible. Lead visually inspected the overview and deadline/source-locator screenshots.

Locked wrapper wall time was 13.54s; browser startup 3.390s, navigation 1.630s and browser process-group duration 11.755s. Peak sampled summed RSS was 1,828,136 KiB across at most 11 processes (101 samples). That sum counts shared pages per process and includes browser infrastructure. The lock and all owned browser processes were released. This is one measured 31,907-event archive, with representative browser positions; it gives no million-event, long-run or other-browser capacity claim.

Artifacts under `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs06/actual-companion/tester/`:

- `handoff.md`, SHA-256 `18ecda8e0a23f4d2583eee65a4144485f10a26812ddea12cc31955e1d16a156e`, contains the tested commands, bounds and screenshot links.
- `browser-4b053f5/result.json`, SHA-256 `be7eb281591c54ddd16bfbc18bfe9e723b20a212272d7529c6ae89bd3ca2fcc8`.
- `browser-4b053f5/browser-resources.json`, SHA-256 `9a77a48583cc0b1c26bc485495287a4108c553026a6399d791526bb52d37109f`.
- Verified `SHA256SUMS`, SHA-256 `56cb26f08f0060530da19cf510df43819b87f8a9e7b721fc1e9da79f8a395d50`.

The page embeds its actual generating source SHA `4b053f5…` and source-file digests. A regeneration at a documentation-only descendant records that descendant HEAD and therefore changes the page hash. The archived tested page and its full raw report remain unchanged. `delivery.json` and `source-SHA256SUMS` in the feature data directory record the final delivery and equal implementation trees.

## Execution settings

Saved model/effort settings are lead `gpt-6.1-sol/ultra`, Docer `gpt-6.2-astra/high`, Verifier `gpt-6.2-sol/xhigh`, Builder/Tester `gpt-6.2-sol/high`. Project `service_tier="default"` requests Fast off; effective runtime service tier is not exposed by available saved-turn telemetry. No global configuration or upstream code/schema was changed.
