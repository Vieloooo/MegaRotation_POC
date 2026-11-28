# FS06 independent component review

**Accepted for the offline UI checkpoint.** Reviewed `fb1f2bba420eca25025f2569416d767fe7aa3c64` in the managed checkout `/home/jy/.codex/worktrees/23bc/megaroation_poc`. The baseline is `5b7ea5aa526c03e4a13d0b9539f1bfe63df69a21`. The [display contract](display-contract-v1.md) and [source-first expectations](source-expectations-v1.md) were frozen at `46d6928ca68c1e9544e360ae85d0e4beec32c2ee` before implementation inspection. Their SHA-256 values are `4e770f514fd2a4ad638258b0c818f8fddf05cfd4d86b5896c41817f7a9c75047` and `3e8c0a87638cceb1256b062c38951289d26c9e4cecdb05d78ec9e1feb7ea78f2`.

## Review and results

| Contract boundary | Candidate location and independent observation |
| --- | --- |
| FS04 owns report decisions | [`generate.py`](../../../verification/force-suite/replay/generate.py) lines 41–85 verify the exact FS04 checkout SHA, clean state and module/schema file hashes before loading source. Lines 253–271 pass the original archive to FS04 Intake and the supplied report to `validate_report`. The supplied fixture shows sample candidate `1aeb204c78f59636488319768ee0192246b64653` and checker `8a4d18f76c72842ef8f422896682cbb72df85291` independently, with its logical run ID, `isolated-fixture` attempt, source scope and zero SUT cases. |
| FS01 trace order and evidence | Projection retains delivery seq and original record refs. Independently compared every displayed row's bytes and its containing file, LF-delimited line digest and raw frame hash to the archive. The supplied four attempt outcomes remain COMMITTED, WAIT, REJECT, REPLAY. The indexed case crosses two out-of-name-order files, preserves same-tick seq 2 and 3 and carries exact µs above `2^53`. Its 650000 µs host-pause marker stays separate. |
| Presentation guard | Wrong candidate/checker/run/attempt/profile binding, a different archive's report, absent report, altered assertion count/summary/locator, missing or modified index child, reordered children, omitted sample mode and wrong checker checkout were refused. The prior output hash and original fixture/report bytes were preserved. Final index input gives the contract's supported diagnostic naming its original pre-report bundle and detached report. Lines 97–135 and 337–376 contain the fixture, member and output guards. |
| FS04 outcome fidelity | All four exports retain exact report text and identical assertions, summary, axes, coverage, scope and artifact references. The primary fixture remains INCONCLUSIVE on all four axes and summary. The separately sealed 321-attempt case displays FS04's bound FAIL for `trace.delivered_us`, 12200002 vs the 12000003 scenario cut, and its original `streams/z-pagination.jsonl` line 5 reference. The page labels that conflict. An invalid or missing FileRef is refused even when FS04 can emit a diagnostic report. |
| Unknown state and display | The sample shows nine declared-null streams, an opaque frame stream and a separately verified empty fault-receipt stream. [`replay.js`](../../../web/force-suite/replay.js) lines 229–261 expose distinct fault, signer, control, proof, G, Inbox/DA and D evidence groups as unknown where undecoded. No recovery, control absence or protocol verdict is computed from those gaps. Rendering preserves literal closing-tag-looking fixture data as text. The cursor only advances within recorded input; the rendered event page is bounded to 50 rows. |

## Reproduction and artifacts

The job directory is `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs06`. The unchanged provided bundle SHA-256 is `8b306b94b9c020ba8f81314a19a9aa7c575c26969e1870901e4238d699b4e9b3`. The unchanged supplied report SHA-256 is `ebab011776712027512d4c9a9e3746d474906ec2b991a1b891582877868fd43b`. All derived inputs are TEST ONLY and have zero SUT cases. Their seeds were kept from the supplied manifest (`20261128`, `42`, `42`).

From the candidate checkout root, with `FS06_JOB` set to the job directory above:

```sh
python3 -B "$FS06_JOB/independent/run_checks.py" poc/verification/force-suite/replay/generate.py
python3 -B "$FS06_JOB/independent/compare_outputs.py" "$FS06_JOB/independent/cli-i4paf8t5"
node --check poc/web/force-suite/replay.js
git diff --check 46d6928ca68c1e9544e360ae85d0e4beec32c2ee fb1f2bba420eca25025f2569416d767fe7aa3c64
```

`independent/cli-i4paf8t5/cli-checks.json` retains each command, exit, diagnostic and output digest. The independent CLI matrix completed in about 6.5 seconds under Python 3.12.8. The primary export is `independent/cli-i4paf8t5/provided/index.html`, 94891 bytes, SHA-256 `ebf39c188cc3abe117712d07d8e3c295b10d1c9ae319942bb24c0b9cf50a6167`. The largest checked export for the CLI and source comparison was the 321-attempt bound FAIL page, 433900 bytes. Browser execution and interaction metrics belong to the Tester on the verified revision.

## Limits

This review covers archive binding, projection, source locations and bounded component fixtures. Real K1–K4 and continuous long-run archives, per-signer and lifecycle codecs, actual recovery/absence markers, reader conflicts, complete G/Inbox/D delivery and service/coverage assertions remain open. Trace projection requires the pinned FS04 adapter. The valid FS04 cut findings exercised here remain separate from rejected byte/identity or unusable order evidence. Final index input is diagnosed with instructions to use the original/attached pair. The page embeds the complete supplied CheckReport text and bounded artifact previews. Complete artifact bytes remain in the source archive. The largest fixture checked here supplies no million-event capacity or F1 result.

The verifier's saved turn configuration is `gpt-6.2-sol/xhigh`. The project specifies standard service tier `default`; available turn telemetry did not expose the effective tier. No configuration or production files were changed during review.
