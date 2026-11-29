# Bounded actual G1 intake acceptance

Clean reviewed consumer `7c9617e0af69603cc086f12f180277ea2937d26d`,producer `496f09c542291e0e17b264ee293af71ea6d6976b`. **Thin intake verified; protocol/K4/F1 remains INCONCLUSIVE.** Source expectations and independent overlays preceded reading the new implementation. Accepted P2 and previously verified P3 bytes/reports are unchanged.

Official CLI returned exit2,`CHECKED_AVAILABLE_PREFIX`,one observed real runtime attempt,recorded runtime FAILED/exit1 atseq10358/tick29002000. Completed/passed F1 cases0; independently verified controls0 is incomplete,and effective control total is null,not an absence proof.

The independent verifier audited19,439 original byte locators across5,849 files and parsed every2,515 reported Grant/Ack/root join. Dynamic raw counts are5031 frames,2516 Grants,2515 Acks and one complete terminal unpaired worker5 Grant(native event9630/logical2516). All5 contradiction overlays were rejected:frame offset,CID,terminal frame truncation,orphaned earlier Ack,and truncated trace. A coherently rehashed bad Ed25519 reply remained a valid recorded input:240 counted/1 NOT_COUNTED,with pid3 BAD_SIGNATURE. All5 local groups passed,including cached old P3 module isolation.

Original probes87/435 challenges/241 timely authenticated per-round distinct replies; PELG78 headers q0..77 and q5's two opaque envelopes; RPC76 calls and one reverted creation; faults5. Producer observations5 ProofObserved,5 RegionalDelivered,one GAccepted andone Handoff are retained as unverified observations. Missing dedicated streams never become zero events or a complete negative predicate through46s.

Replay commands are in `candidate-7c9-commands.txt`. Main checks:

```sh
python3 -B poc/verification/force-suite/actual_g1/intake.py --root /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/g1/k4-prefix-496f09c-1 --output /tmp/fs04-g1-independent.qJ9L35V9/candidate-7c9-originals.json
python3 -B /tmp/fs04-g1-independent.qJ9L35V9/candidate_overlay_replay.py /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/g1/k4-prefix-496f09c-1 /tmp/fs04-g1-independent.qJ9L35V9/candidate-7c9-mutations.json
python3 -B /tmp/fs04-g1-independent.qJ9L35V9/audit_candidate_report.py /tmp/fs04-g1-independent.qJ9L35V9/candidate-7c9-originals.json /tmp/fs04-g1-independent.qJ9L35V9/candidate-7c9-mutations.json 7c9617e0af69603cc086f12f180277ea2937d26d
python3 -B -m unittest discover -s poc/verification/force-suite/actual_g1 -v
```

Replay uses fresh output paths; raw originals never overwritten. Persistent archive `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/actual-g1-496/independent-7c9617e.tar.gz`,SHA-256 `e427fc807d441c8309b4a059d2abeeb3308e3fc15db6fe253927179a2078ad37`,4554401 bytes. Review manifest digest `5e6a20b5d502c6ac1e65508f7dfec274d00530d67a89c90a8a33cd2eb5e11af8`;four Python files+input pins manifest `3bd9b734193f3c96e80614a0ac59bd16cefc4113c5f2b863945643c47fce1aab`. Shared primitives are the hash-pinned P2 JSON/schema helpers,P3 original-byte utilities,native wire codec,and cryptography42.0.8 Ed25519 using the source-defined namespace framing; no business reducer is an oracle.

No worker/EVM/build/full FS02 or F1 matrix ran in these checks. Final P3 hashes/report are separately sealed at d7d7faf. Future packaging is documentation-only and must preserve these code/input-pin bytes before same-SHA Tester replay.
