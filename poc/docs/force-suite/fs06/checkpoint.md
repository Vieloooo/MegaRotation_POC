# FS06 offline UI component checkpoint

Status: component candidate prepared; independent review and browser checks pending. **Formal FS06 / F1 remains open.** The supplied archive is a TEST ONLY FS04 component fixture, with zero SUT cases established. No K1–K4 or long-run protocol execution is claimed.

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

## Remaining formal gates

Real K1–K4 and continuous 1860s evidence from one verified integrated revision, original stage codecs and report mappings, complete G/Inbox/D prefixes, per-signer historical context, K3/K4 marker checks, pause comparisons and actual long-run browser scale remain pending delivery. The UI must not create their control, anchor, block, recovery or success points. The pinned FS04 report's controlled-frame/journal/gpos/crypto/governance-replay and full-prefix checks remain unresolved.
