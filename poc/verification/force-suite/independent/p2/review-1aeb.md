# Bounded P2 independent acceptance

**PASS for this component scope** at exact clean candidate `1aeb204c78f59636488319768ee0192246b64653`. This does not accept F1 or establish any production SUT case. Source-first Verifier `gpt-6.2-sol/xhigh` used the same independently prepared tests and four focused regressions after the fixes; no broad protocol audit or production implementation expectation reuse.

| Independent check | Observed result |
| --- | --- |
| Historical e9 reader CLI matrix |33/33 expected exits/verdicts and preserved raw bundles |
| Active exact r2 delta matrix |9/9 expected results, including three-ref governance scope and crossed contract/schema rejection |
| Focused opaque/cut/fanout CLI regressions |4/4 expected; opaque `[` stays INCONCLUSIVE, known contradictory cuts FAIL, valid fanout INCONCLUSIVE, changed original bytes FAIL |
| Report mutations |19/19 rejected, including canonical observed/source edits and isolated summary downgrade of existing FAIL under RESOURCE_LIMIT |
| Independent mask arithmetic and mocked callback observations |196608 labeled classifications +196608 explicitly mocked callback matches, including all32768 role masks |
| Reachability ledger and time guards |64 atomic/128 ordered paths; strict deadline/overflow, budget half-open validity and18-way proposal cross-check |

Twelve local selftest groups also passed after corrections. Enumerating path labels and mock callbacks is not authenticated step execution. The actual64 transition rules/32768 masks, K1–K4, long run and paired controlled replay still need their real adapters/evidence. The1632-context extension remains optional cheap work.

Four findings from `review-2fd.md` are closed. Reviewed source hashes are in `source-1aeb-SHA256SUMS`. Final packaging may change documentation only; source-byte identity must be checked before Tester runs the final packaged SHA.

Original replay working directory `/tmp/fs04-p2-independent.F6ePCXMS/`. Commands from this checkout, with a fresh output directory on rerun:

```sh
python3 -B /tmp/fs04-p2-independent.F6ePCXMS/replay_cli.py /home/jy/.codex/worktrees/fce4/megaroation_poc/poc/verification/force-suite/check.py /tmp/fs04-p2-independent.F6ePCXMS/candidate-1aeb-e9 /tmp/fs04-p2-independent.F6ePCXMS/result-1aeb-e9
python3 -B /tmp/fs04-p2-independent.F6ePCXMS/replay_cli.py /home/jy/.codex/worktrees/fce4/megaroation_poc/poc/verification/force-suite/check.py /tmp/fs04-p2-independent.F6ePCXMS/candidate-1aeb-r2 /tmp/fs04-p2-independent.F6ePCXMS/result-1aeb-r2
python3 -B /tmp/fs04-p2-independent.F6ePCXMS/replay_cli.py /home/jy/.codex/worktrees/fce4/megaroation_poc/poc/verification/force-suite/check.py /tmp/fs04-p2-independent.F6ePCXMS/candidate-1aeb-regressions /tmp/fs04-p2-independent.F6ePCXMS/result-1aeb-regressions
python3 -B /tmp/fs04-p2-independent.F6ePCXMS/replay_reports.py /tmp/fs04-p2-independent.F6ePCXMS/candidate-1aeb-e9/positive_partial/bundle.json /tmp/fs04-p2-independent.F6ePCXMS/result-1aeb-e9/positive_partial.json /tmp/fs04-p2-independent.F6ePCXMS/candidate-1aeb-e9/resource_after_trace_gap/bundle.json /tmp/fs04-p2-independent.F6ePCXMS/result-1aeb-e9/resource_after_trace_gap.json /tmp/fs04-p2-independent.F6ePCXMS/report-mutants-1aeb
python3 -B /tmp/fs04-p2-independent.F6ePCXMS/oracle_replay.py
```

Persistent data-disk evidence: `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/p2-lightweight/independent-1aeb204.tar.gz`, SHA-256 `96fca5d2dc3f0b78ff0f968f7fe9768ca7c1890d0ec197f73c5e7f335366e55f` (5533035 bytes). The archive preserves fixture symlinks without dereferencing. Its adjacent `independent-1aeb204.json` records scope and counts; original `review-1aeb-SHA256SUMS` digest is `97e490246c67df9945f23ccbae29f23c38985f1f17b85ee869c94ccc135e32d7`. Fixture seeds are explicit case data, not actual F1 long-run seeds or runtime measurements.

Remaining real work: first actual recorded short trace; raw frame/signature codecs, gpos/journal locators and controlled completeness joins; real governance snapshot/stream replay and complete G/Inbox/D prefix/crypto/service checks. Missing support is reported INCONCLUSIVE; F1 is not passed. No heavy build/15-process/EVM run was launched. Default tier is requested in config, actual runtime tier/Fast telemetry unavailable.
