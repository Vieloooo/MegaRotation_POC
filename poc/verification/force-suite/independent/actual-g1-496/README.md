# Thin actual G1 prefix intake

Contract and input/source pins were frozen at `9477fb2149d43d9156ec91eba59581c9f81345a6` before implementation. The reader is separate from accepted P2 and P3 raw modules/reports; it does not call the fixed12-record R2a adapter. It currently accepts only the sealed496 failed prefix named in `input-bindings.json`.

Bounded independent intake acceptance is at `7c9617e0af69603cc086f12f180277ea2937d26d`;see [review and replay](review-7c9.md). The reader is usable now without a complete K4 run. [Subsequent owner observations](deadline-and-next-inputs.md) keep unsealed630 and static-only305 separate from current verified inputs.

```sh
python3 -B poc/verification/force-suite/actual_g1/intake.py \
  --root /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/g1/k4-prefix-496f09c-1 \
  --output NEW_COMPANION_OUTSIDE_ORIGINAL.json
```

Expected intact-original result: **exit2/INCONCLUSIVE with available prefix integrity checked**,one observed real runtime attempt,and separately runtime FAILED/exit1 atseq10358/tick29002000. Completed/passed F1 cases are0; verified controls0 is incomplete verification,not a claim that total controls are0. `effective_control_total=null` and coverage ends before46000000us. Output never overwrites the original or accepted reports. Actual contradictions fail; missing facts remain explicit.

The reader checks original manifest/input-package mappings and hash-bound stream/index/rawrefs,dynamic wire/header/Grant/Ack/root joins,canonical probe authentication,PELG headers/messages and actual L1 command/RPC/receipt observations. It keeps trace/native/causal IDs,profile/native config hashes,receipt statuses and producer ProofObserved/RegionalDelivered/GAccepted/Handoff observations distinct. It does not independently validate Final→G,full D,governance or absence through46s. Bare Python module caches cannot substitute old P3 `native.py` for the actual G1 decoder.

No new FS01 schema or source change is required for these limited reads. Index existing final heads/witness/installation files only when stronger persistence claims need them; supply actual signer/G/Inbox/D/DA/governance refs when emitted. The missing streams do not prohibit immediate prefix intake,and do not prove events were absent.

New producer attempt `630b5ef4f8b596b94597adf740eecc3820c89544` is owner-reported running with successful b3 bootstrap. At this checkpoint it is unsealed,not consumed or rebound into496. Its eventual original directory/hashes and endpoint will receive separate input binding; no46s outcome is guessed. The old b1 reverted creation and worker5 failure remain at their original locators.

Local bounded tests:

```sh
python3 -B -m unittest discover -s poc/verification/force-suite/actual_g1 -v
```

Private overlay hooks are for clearly labeled resealed mutations only,not a public override of official pins. No worker/EVM/build/legacy matrix or callback SUT is launched. FS02 actual-step preflight is a separate small job on verified341 with frozen plan `55d4dbc096ab00067fef3042005ff18851c0120f`;full32768/64+orders and new optional fixture_order await their own scope/version.
