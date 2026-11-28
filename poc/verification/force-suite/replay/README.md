# FS06 generator checks

Use the paths defined in the [replay README](../../../web/force-suite/README.md). Run from the FS06 checkout root:

~~~sh
python3 -B poc/verification/force-suite/replay/test_generate.py \
  --fixture "$FS_BUNDLE" --report "$FS_REPORT" --fs04-root "$FS04_ROOT" \
  --scratch "$FS_JOB/fs06"
node --check poc/web/force-suite/replay.js
~~~

The tests change only temporary fixture copies. They cover report binding and locator changes, modified or missing index members, sample mode, repeatable exports, existing-output preservation, same-tick order across chunks, u64 values, text safety and a cut conflict with an FS04 FAIL. The pinned FS04 package constructs reports for edited test copies.
