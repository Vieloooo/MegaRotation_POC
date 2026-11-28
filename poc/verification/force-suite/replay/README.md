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

The same `generate.py` entry point handles `fs04-actual-g1-prefix-v1` for the sealed 630 original bundle and companion pinned in `actual_companion.py`. Use the pinned paths for `--bundle` and `--report`, and the clean `/home/jy/.codex/worktrees/fce4/megaroation_poc` checkout at `8b308e6361f0d3f007b9995757e44ed4280d9730` for `--fs04-root`. Run with the Python interpreter that has the FS04 checker dependencies installed. Supply a fresh `--output` directory outside both the checker checkout and the original archive.

The actual view shows the scoped FS04 verdict, whole F1 verdict, evidence integrity and runtime exit separately. The first difference selects its original trace event and shows the referenced byte range in the raw pane. Frame, root-ledger and governance associations come from the exactly matched checker report. Keep the sealed archive for full original bytes and open **Exact companion report text** for the complete report.

Run the synthetic format checks with the job scratch directory as `TMPDIR`.

~~~sh
TMPDIR="$FS_JOB/fs06/actual-companion/tmp" \
  python3 -B poc/verification/force-suite/replay/test_actual_companion.py
~~~

These tests run a synthetic checker in an isolated subprocess, verify scoped FAIL and INCONCLUSIVE handling, and exercise pin, report and locator rejection. They replace pins only inside the test process. The standalone CLI checks its fixed pins, including when invoked with `--sample`.
