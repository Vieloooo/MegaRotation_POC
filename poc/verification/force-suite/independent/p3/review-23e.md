# P3 bounded independent acceptance

Exact clean reviewed candidate: `23e33f59dd77b47fc37579262fd9af279b8ee0c4`. **PASS for the bounded original-evidence adapter; official original-data result remains INCONCLUSIVE/exit2 and F1 unexecuted.** Source expectations and independent fixture mutations preceded implementation review. No production selector/GFR/Merge/D algorithm supplied oracle results.

Independent checks:

* Official R2a+FS03+cached crypto CLI: zero failed facts,24 root commits/two tracks,four personal Notarize rows representing two distinct original votes,correct namespace/PoP and wrong-namespace/altered-subject controls,four actual Inbox acceptances,recorded D readers compared through h7 and64 B WAIT observations. These are old component originals,not new worker/EVM or F1 execution.
* All13 independently resealed semantic mutants rejected:9 root/head/Grant/Ack/cid/witness/replay cases and4 receipt-local-index/DA-opening/signed-snapshot/foreign-reader cases. Official CLI also rejects a resealed fixture at the original inventory pin; the private fixture hook reaches the intended semantic check.
* Audited366 reported byte spans across186 original files,including native root/exchange/step joins,receipt-local vs RPC positions,DA rows,gpos source roles and both corrected failure locations. Root-length failure points to `root-step`offset0/length16/root_seq1; q4-for-signed-q6 points to `g-committed-2.json`height2.
* Malformed gpos version/tag/truncation/trailing bytes rejected. All7 local test groups passed. Accepted P2's34 file checksums matched unchanged.

The original-data report's F1 SUT case/effective-control counts are0. It leaves unified G1/K4,Hub validated output release,actual Regional Final/body/ancestry/G,governance replay,independent D execution and healthy service unresolved. FS03 fixture G and pressure max123989000us G→inclusion do not count as healthy40s success. Legacy M3 Final compatibility is available-input/decoder work still deferred; the old full matrix was not rerun.

Commands are saved in `candidate-23e-commands.txt` in the replay archive; key invocations:

```sh
python3 -B poc/verification/force-suite/raw_evidence/check.py --native-root /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/r2a/verification --inbox-root /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs03/tester-a952925 --crypto-dir /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/r2a/crypto-verifier --output /tmp/fs04-p3-independent.dnV0fOPL/candidate-23e-originals.json
python3 -B /tmp/fs04-p3-independent.dnV0fOPL/verify_candidate_report.py /tmp/fs04-p3-independent.dnV0fOPL/candidate-23e-originals.json 23e33f59dd77b47fc37579262fd9af279b8ee0c4
python3 -B /tmp/fs04-p3-independent.dnV0fOPL/candidate_mutation_replay.py /tmp/fs04-p3-independent.dnV0fOPL/candidate-23e-mutations.json
python3 -B /tmp/fs04-p3-independent.dnV0fOPL/verify_p3_regressions.py /tmp/fs04-p3-independent.dnV0fOPL/candidate-23e-mutations.json
python3 -B -m unittest discover -s poc/verification/force-suite/raw_evidence -v
```

Replay output paths must be new. The verifier wrote only `/tmp` results,not source files. Permanent archive: `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/p3/independent-23e33f5.tar.gz`,SHA-256 `cd39f127060a4a27f517f141631b69b6e5023f0c1de602148f02d1474d8f93ef`,9511403 bytes. `review-23e-SHA256SUMS` digest `8d74e42cc39feb3370abf2552ecd92bd99a5d7eb224bfafa7bff64fe5847de4a`; reviewed five Python files+source-pins list digest `ed15570de1bcb6f271a71cec32882a4c134ff8423dcc6a4f10f87fb97837c96c`. Original R2a seed42 and explicit FS03 fixture inputs are retained; no new F1 long-run seeds/time measurements.

Future final packaging may change only P3 documentation/checksums; code/source-pin byte identity must be attested before Tester uses that exact final SHA. Effective runtime tier remains unavailable; project config requests Ultra/default and6.2 role efforts as authorized.
