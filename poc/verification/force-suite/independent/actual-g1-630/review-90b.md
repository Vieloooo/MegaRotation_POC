# Final narrow630 shared-checker acceptance

Exact clean reviewed consumer `90b65938cd32e3e33b719ea192ffb232335865fe`. **Decoder tests pass;sealed630 scoped conformance FAIL remains;whole F1 INCONCLUSIVE.** Source-first contract ad857 and independent original/overlay expectations preceded implementation review. The pending-action gap from8fd is closed without State replay or report-framework changes.

* Both official inputs bind the reviewed consumer.630 returns exit1/FAIL with CHECKED_AVAILABLE_PREFIX and explicit original `C2_WAIT_FIRST_G_PUBLIC_DEADLINE` observed32750000/expected42000000 atseq11869. Runtime remains COMPLETED0/end31907/tick46. Old496 remains its bounded exit2/INCONCLUSIVE failed prefix. Neither input or old report was rewritten.
* All7 independent resealed semantic cases reject as CONTRADICTION,distinct from the intact original's monitor FAIL:signature/pack,payload,receipt position,HALT binding,tail truncation,pending foreign genuine proof and pending wrong actor. The latter two locate decision842/trace5140. All7 local groups pass.
* Audited61,430 original locators across16,567 files and parsed all7191 Grant/Ack/root joins. All10 observed pending actions match cardinality,kind,actor/request/seq/digest,payload/proof bytes and tx release refs. Full2765 governor Ack/decision/trace pairs match;complete State snapshot/replay remains unavailable.
* Actual ABI/RLP/constructor/low-s EIP-712 checks verify b3 bootstrap/Inbox origin3,one b8 authorized Force receipt/two members/mask2/act26,and seven same-raw release attempts. Quote33 arithmetic,public Expire/HALT42.001 and archived suffix/no actions/wake through46 independently agree with the stated bounded facts. Includedb23 and finalizedb22 remain distinct. G/Final/independent D/delivery proofs and fullF1 coverage remain gaps.

Exact replay commands are in data `candidate-90b-commands.txt`;the same CLI/API handles both approvedattempts:

```sh
python3 -B poc/verification/force-suite/actual_g1/intake.py --root /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/g1/k4-control-630b5ef-1 --output NEW_630_REPORT.json
python3 -B poc/verification/force-suite/actual_g1/intake.py --root /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/g1/k4-prefix-496f09c-1 --output NEW_496_REPORT.json
python3 -B -m unittest discover -s poc/verification/force-suite/actual_g1 -v
```

The independent replay also uses `candidate_overlay_replay_with_identity.py` twice for `cases` and `pending-cases`,then `audit_630_candidate.py` and `audit_pending_joins.py`. All commands/fixture byte maps/expected outcomes/raw outputs are preserved in `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/actual-g1-630/independent-90b6593.tar.gz`,SHA-256 `60966adfd81f4499d81da8b7c9915a84a8ecb4f6492f826c87687489687b8a8c`,15714271 bytes. Review-manifest digest `7ae3727a0b987da106025d5a9c4d5a7d32986bcb33e4a1264c51de1e71eeac1d`;five Python files+both pin list digest `69a9c4f54bb41ef2edec5c6368def4fbef403d90682d7129a0054435d30cb5e8`.

Existing verified report file `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/actual-g1-630/report-reviewed-90b-630.json`,SHA-256 `b0fdb16c5d5afb61d6f31fa201e6d5ecafa68a3140f18e718a4f22af661bc2a6`. Its checker binding is90b;the final exact-SHA Tester copy/hashes will be recorded separately and used for FS06 external pins. See `fs06-handoff.md`;do not pass this report to the old pinned P2 format validator or invent PASS axes.

No new SUT,worker,EVM,build,fullmatrix or UI process ran. Default/role settings are requested as authorized;runtime tier telemetry remains unavailable. Final packaging may only change docs/provenance and must attest identical code/source pins before Tester.
