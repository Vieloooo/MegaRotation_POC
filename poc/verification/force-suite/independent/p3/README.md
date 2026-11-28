# P3 original-evidence companion

Source contract/expectations were frozen at `f0159403d5f5fde878b46a8765126761203deca1` and `802764f01706aef7c9746502ab274c5e061bca72` before code. This slice adds only new `raw_evidence/` files and P3 records. Accepted P2 `8a4d18f76c72842ef8f422896682cbb72df85291` and its34 artifact bytes/reports stay unchanged. No FS01 production/shared interface or other-chat registration edit.

The bounded adapter passed independent verification at `23e33f59dd77b47fc37579262fd9af279b8ee0c4`:7 local groups,13 semantic mutants,366 original byte spans checked. See [acceptance and limits](review-23e.md). This accepts the decoder slice,not F1. No unified G1 bundle or new FS02 port SHA has been supplied to this checkpoint.

The CLI reads the explicitly pinned old FS01 and/or FS03 originals and creates a new report outside those archives:

```sh
python3 -B poc/verification/force-suite/raw_evidence/check.py \
  --native-root /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/r2a/verification \
  --inbox-root /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs03/tester-a952925 \
  --crypto-dir /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/r2a/crypto-verifier \
  --output NEW_FILE_OUTSIDE_ORIGINALS.json
```

Expected original result is **exit2/INCONCLUSIVE with checked archive facts and no failures**, because actual G1/K4 and other protocol claims remain unverified. Corruption returns exit1/FAIL. No whole-F1 PASS/exit0 is implemented. Output contains pinned source/code versions,exact original file hashes/byte spans and record identities,checked facts,first difference and unresolved facts; it does not synthesize an FS01 bundle or rebind accepted P2 reports.

Native reader checks each framed record/head and original private/Grant/Ack/witness cross-reference,including exact old replays and optional recovery_receipt absent↔None semantics. The cached crypto helper is optional; without it signature execution remains a gap. Inbox reader checks original RPC/receipts,configured signatures,DA/frame opening,gpos/snapshot/entry roles and recorded D consistency,with source fixture/stress labels. All actual current limitations are in [minimum G1 map](g1-field-map.md) and [shared boundary](shared-boundary.md).

Local bounded tests:

```sh
python3 -B -m unittest discover -s poc/verification/force-suite/raw_evidence -v
```

These run only small offline original/mutant reads; no new worker/EVM,old matrix or Rust build. Any protocol/SUT/on-chain counter in a future actual FS02/G1 run must be reported separately. The FS02 port is assigned to its own owner; current P3 does not create fake callbacks or a selector.
