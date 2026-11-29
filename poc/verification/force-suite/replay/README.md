# FS06 generator checks

Use the paths defined in the [replay README](../../../web/force-suite/README.md). Run from the FS06 checkout root:

~~~sh
python3 -B poc/verification/force-suite/replay/test_generate.py \
  --fixture "$FS_BUNDLE" --report "$FS_REPORT" --fs04-root "$FS04_ROOT" \
  --scratch "$FS_JOB/fs06"
node --check poc/web/force-suite/replay.js
~~~

The tests change only temporary fixture copies. They cover report binding and locator changes, modified or missing index members, sample mode, repeatable exports, existing-output preservation, same-tick order across chunks, u64 values, text safety and a cut conflict with an FS04 FAIL. The pinned FS04 package constructs reports for edited test copies.

## Actual G1 companion

The same `generate.py` entry point handles `fs04-actual-g1-prefix-v1` for the approved 630 and K3 bundle/report pairs in `actual_companion.py`. For 630, use the pinned paths for `--bundle` and `--report` and the clean original checker checkout at `8b308e6361f0d3f007b9995757e44ed4280d9730` for `--fs04-root`. Run with the Python interpreter that has the FS04 checker dependencies installed. Supply a fresh `--output` directory outside both the checker checkout and the original archive.

The actual view shows the scoped FS04 verdict, whole F1 verdict, evidence integrity and runtime exit separately. The first difference selects its original trace event and shows the referenced byte range in the raw pane. Frame, root-ledger and governance associations come from the matched checker report. Keep the sealed archive for full original bytes. The 630 page carries **Exact companion report text**.

### Sealed K3 Final

Use the approved K3 paths below. This command uses the existing Final executable through the pinned build record.

~~~sh
FS_JOB=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128
FS04_ROOT=/home/jy/.codex/worktrees/fce4/megaroation_poc
TMPDIR="$FS_JOB/fs06/k3-final/tmp" python3 -B poc/verification/force-suite/replay/generate.py \
  --bundle "$FS_JOB/fs05/live-b431a1e/k3-001/evidence-bundle.json" \
  --report "$FS_JOB/fs04/k3-001/tester-b353fe7/official/k3-report.json" \
  --fs04-root "$FS04_ROOT" \
  --final-build-record "$FS_JOB/fs04/actual-g1-009/final-builder-01/build-record.json" \
  --final-build-record-sha256 1097ed17facc4737ad00030961ced4eb00d71eeb3d76d2fa631b31f64ada747c \
  --output "$FS_JOB/fs06/k3-final/my-replay"
~~~

K3 requires the clean checker checkout at `da9767a6bce1342e59119f86776e6dad535b882a`. The official report carries its accepted checker revision `b353fe7faba2648e075abb076892b12bf4d530b6`. The exporter verifies the four approved documentation differences and compares the complete typed JSON after projecting only `checker.revision` in a local comparison copy. The output directory contains the page, both unchanged JSON byte streams and the intake audit with the revision pair, projection and source hashes. Open the report files from the page on demand. The frozen rows, two reader histories, slow-reader recovery and Authority controls link to their original byte ranges.

Run the synthetic format checks with the job scratch directory as `TMPDIR`.

~~~sh
TMPDIR="$FS_JOB/fs06/actual-companion/tmp" \
  python3 -B poc/verification/force-suite/replay/test_actual_companion.py
~~~

These tests run synthetic checkers in isolated subprocesses, verify scoped FAIL and INCONCLUSIVE handling, and exercise binding, Final tuple, exact typed projection and locator rejection. They replace pins only inside the test process. The standalone CLI checks its fixed pins, including when invoked with `--sample`.

For the current sealed suite or a new user-supplied trace, see [Saved trace inputs and state updates](../../../web/force-suite/TRACE-FORMAT.md). The browser imports local files directly. `pack_trace.py` optionally binds JSON payloads from the archive, and `export_short_suite.py --empty` produces the portable file picker without case data. Run `node poc/verification/force-suite/replay/test_trace_input.js` with Node 22+ for the input contract checks.
