# FS06 offline UI component checkpoint

Status: **offline component checkpoint accepted**, after independent review and browser checks on source candidate `fb1f2bba420eca25025f2569416d767fe7aa3c64`. **Formal FS06 / F1 remains open.** The supplied archive is a TEST ONLY FS04 component fixture, with zero SUT cases established. No K1–K4 or long-run protocol execution is claimed. The delivery adds review documents to that candidate without changing implementation.

## Immutable inputs and ownership

- Worktree: `/home/jy/.codex/worktrees/23bc/megaroation_poc`; branch `codex/fs06-force-evidence-replay`.
- Exact baseline: `5b7ea5aa526c03e4a13d0b9539f1bfe63df69a21`.
- Display contract and independent expectations commit: `46d6928ca68c1e9544e360ae85d0e4beec32c2ee`.
- Display contract SHA-256: `4e770f514fd2a4ad638258b0c818f8fddf05cfd4d86b5896c41817f7a9c75047`.
- Independent expectations SHA-256: `3e8c0a87638cceb1256b062c38951289d26c9e4cecdb05d78ec9e1feb7ea78f2`.
- Public FS01-I interface: `a0ce12ba328a6a83c39b447d8e84b627b5088609`; contract SHA-256 `8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`.
- Independently pinned FS04 consumer: `8a4d18f76c72842ef8f422896682cbb72df85291`, read-only checkout `/home/jy/.codex/worktrees/fce4/megaroation_poc`. FS06 consumes its `validate_report` API and existing `jsonschema` dependency, without editing or replacing FS04.
- Allowed implementation paths: `poc/web/force-suite/`, `poc/verification/force-suite/replay/`; feature documents: this directory. No public navigation or submodule edits.

The managed worktree was already present. Creating this task branch and saving commits required the sandbox's reviewed Git metadata permission because its common Git directory is in the source checkout; no second worktree was created.

## Supplied sample

The original archive member was safely copied into this feature's data directory. Its bytes retain the original `recorded` field; the fixture notice says `TEST ONLY. No runtime or production evidence.` Its FS04 scope is `RECORDED_LABEL_ONLY` / `UNVERIFIED`. The sample banner must remain visible.

| Input | Absolute path | SHA-256 |
| --- | --- | --- |
| Bundle | `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs06/provided-fixture/bundle.json` | `8b306b94b9c020ba8f81314a19a9aa7c575c26969e1870901e4238d699b4e9b3` |
| Unchanged supplied report | `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/p2-lightweight/tester-8a4d18f/r2/r2_three_ref_committed_snapshot.json` | `ebab011776712027512d4c9a9e3746d474906ec2b991a1b891582877868fd43b` |
| Original trace | `fs06/provided-fixture/streams/trace.jsonl` under the data root above | `719d43ffeb37e093350e7ece1822daaf89d774a76c3f17be2f755e41d8a983a3` |

Sample candidate `1aeb204c78f59636488319768ee0192246b64653` and checker `8a4d18f76c72842ef8f422896682cbb72df85291` are separate fields. The protocol run ID is `5454545454545454545454545454545454545454545454545454545454545454`; the archive attempt is `isolated-fixture`. The four trace rows are COMMITTED, WAIT, REJECT and REPLAY. All four report axes and the whole summary remain INCONCLUSIVE.

Nine streams are null: D, DA, G, identity journals, Inbox, L1 transactions/receipts, probes, public bytes and signer decisions. Frames are opaque. Those are actual input/codec gaps, not evidence of zero events or recovery.

## Execution configuration

Saved turn metadata confirms lead `gpt-6.1-sol/ultra`, Docer `gpt-6.2-astra/high`, Verifier `gpt-6.2-sol/xhigh`, Builder and Tester `gpt-6.2-sol/high`. Project configuration explicitly sets `service_tier="default"`; Fast is disabled by the user's dispatched settings. Available saved-turn telemetry and thread-table fields do not expose effective service tier, so runtime tier cannot independently be attested here. No global configuration was changed.

## Consume and reproduce

Primary standalone page: `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs06/checkpoint-fb1f2bb/index.html` (94,891 bytes), SHA-256 `ebf39c188cc3abe117712d07d8e3c295b10d1c9ae319942bb24c0b9cf50a6167`. It opens directly from disk and requires no server. The page embeds the original report text, exact trace lines and bounded evidence previews; full original artifacts remain in the input archive.

Run from this checkout with a **new** output directory:

```sh
FS_JOB=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128
python3 -B poc/verification/force-suite/replay/generate.py \
  --bundle "$FS_JOB/fs06/provided-fixture/bundle.json" \
  --report "$FS_JOB/fs04/p2-lightweight/tester-8a4d18f/r2/r2_three_ref_committed_snapshot.json" \
  --fs04-root /home/jy/.codex/worktrees/fce4/megaroation_poc \
  --sample --output "$FS_JOB/fs06/new-replay"
```

For another compatible case, replace the bundle/report pair; the renderer is unchanged. The pinned FS04 validator's existing `jsonschema` dependency is required. The original pre-report bundle (`check_report=null`) and detached report are supported. A final linked index gives a diagnostic requesting its original/attached pair. Opaque protocol records stay unknown. Region/pid/cid/request/height filters in the synthetic interaction fixture are explicitly marked fixture fields; real protocol-specific joins remain gated on supported codecs.

The viewer embeds its own checkout HEAD and source hashes separately from the sample's candidate and checker bindings. Therefore a regeneration at a documentation-only descendant has new viewer-HEAD metadata and a different page digest. The archived page above records the actual tested source SHA. Implementation tree IDs are `84e1df6ca98549e53e26881dd1185f24c3a93235` for `poc/web/force-suite` and `59ae57c8069201a9f0d7e57205bda19ab6bc3ff5` for `poc/verification/force-suite/replay`.

## Verification and measured scope

- Builder's six focused generator tests, JavaScript syntax check and diff checks passed. These include report/locator/hash/index mutations, sample labels, u64/order/escaping, output preservation and a bound FS04 cut FAIL.
- [Independent review](independent-review.md) accepts the exact source candidate. Four exported projections were compared to original byte hashes, raw line locations and complete FS04 report values. Wrong candidate/checker/run/attempt/profile pairing, missing/tampered/reordered members, unsupported report changes and unsafe output reuse were refused. The original fixture and report were unchanged. Valid bound FAIL retains its exact first-difference evidence; FS06 never replaces it with an import success verdict.
- Tester ran the same candidate in Firefox 161.0 / geckodriver 0.37.1, viewport 1366×864, with `file:` pages in a loopback-only network namespace with no routes. All four browser cases passed. Page resource-entry lists were empty. The existing installed browser needed task-local executable stubs and core24 libraries; no packages or global configuration were changed.
- Browser checks covered play/pause, step/back, native seek keys, filtering, details, last-page navigation, exact u64 values above `2^53`, same-tick cross-chunk order, synthetic request/height filters, and a valid bound FAIL jump to seq 5 / `streams/z-pagination.jsonl` line 5. Lead also inspected the primary screenshot.
- Largest tested page: 321 attempts, 479,870 bytes. Event DOM was capped at 50 rows; the last page held 21. Source arrays and embedded data still scale with the complete input; this is no million-event or long-run capacity claim. Stream-reference display and large filter choices are also bounded.
- Primary generation: 0.30s wall / 31,488 KiB maximum RSS. Across the four tester exports: 0.29–0.33s / 31,488–34,560 KiB. File navigation: about 138/58/67/77ms. Browser session: 8.31s, peak sampled summed process-group RSS 1,026,488 KiB at 11 processes; that sum counts shared pages repeatedly and includes browser infrastructure. These are host diagnostics, not protocol time or a service guarantee.

Machine-readable generation/browser commands, input/report/page hashes and per-interaction outcomes: `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs06/tester/candidate-fb1f2bb/{exports.json,browser/browser-checks.json}`. Independent CLI commands and comparisons: `fs06/independent/run_checks.py`, `compare_outputs.py` and `cli-i4paf8t5/` under the same data root. Screenshots accompany the raw results; they do not replace them. No Rust build, BFT/EVM run or heavy simulation was needed for this checkpoint.

Tester handoff: `fs06/tester/handoff.md`, SHA-256 `1adfb40473a824683c95a1440001b068ef26e48a67eb8d5be0d3c3e65d6bc46f`. The verified 153-entry `fs06/tester/SHA256SUMS` has SHA-256 `9ee750699a2f0b87f1a703e562a3cefd59c119a5d705718b9f52648a2232bc13`. Both are under the same data root. Task-owned browser/geckodriver processes exited cleanly. The source-file checksum list and final delivery metadata are `fs06/source-SHA256SUMS` and `fs06/delivery.json`.

## Remaining formal gates

Real K1–K4 and continuous 1860s evidence from one verified integrated revision, original stage codecs and report mappings, complete G/Inbox/D prefixes, per-signer historical context, K3/K4 marker checks, pause comparisons and actual long-run browser scale remain pending delivery. The UI must not create their control, anchor, block, recovery or success points. The pinned FS04 report's controlled-frame/journal/gpos/crypto/governance-replay and full-prefix checks remain unresolved.
