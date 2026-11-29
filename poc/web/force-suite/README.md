# Force evidence replay

Generate a standalone page from one sealed EvidenceBundle and its detached FS04 CheckReport. The command uses Python 3.10+ and the existing FS04 `jsonschema` dependency. The result opens in a browser directly from disk.

Run from the FS06 checkout root:

~~~sh
FS_JOB=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128
FS04_ROOT=/home/jy/.codex/worktrees/fce4/megaroation_poc
FS_BUNDLE="$FS_JOB/fs06/provided-fixture/bundle.json"
FS_REPORT="$FS_JOB/fs04/p2-lightweight/tester-8a4d18f/r2/r2_three_ref_committed_snapshot.json"

python3 -B poc/verification/force-suite/replay/generate.py \
  --bundle "$FS_BUNDLE" --report "$FS_REPORT" --fs04-root "$FS04_ROOT" \
  --sample --output "$FS_JOB/fs06/my-fixture-replay"
~~~

Open `my-fixture-replay/index.html` from the output directory. Use **Last attempt** or the seek control to locate the end of the trace. Select any sequence number for its original trace line, digest and frame reference. The event table mounts up to 50 attempt rows per page. Use **First checker difference** to jump to its reported location when supplied.

`--output` names a new directory outside the input archive and the checker checkout. Use the original `check_report: null` bundle and its matching report. For a final index, use the linked original bundle and its detached report. `--sample` enables the persistent fixture banner and is required when the archive identifies itself as a fixture. Keep the original archive for full byte inspection. The page carries bounded raw previews and the exact CheckReport text.

The pinned FS04 package decodes the delivery trace and reports gaps for other codecs. Protocol observation panels show those evidence limits. The supplied fixture has four attempts, an INCONCLUSIVE summary and zero SUT cases. The [display contract](../../docs/force-suite/fs06/display-contract-v1.md) defines the checkpoint and remaining evidence requirements.

## Saved traces and current short suite

Use the same offline player to open an arbitrary local trace or select a built-in sealed short run. The dynamic cursor projects the recorded duty and state at the selected sequence. The full event table, 50-row pagination and evidence inspector remain available. Supported inputs, versioned state updates and the optional FileRef packer are documented in [the trace format](TRACE-FORMAT.md).

The detailed single-file suite output is `fs06/final-suite-41d3ff2/index.html` under the Force job data root. The small general player is `fs06/final-suite-41d3ff2/open-trace.html`. Query links such as `?case=K3&seq=13781` address an exact run and sequence. The suite embeds its traces and selected evidence previews. Links to full sealed artifacts require access to their original local paths.
