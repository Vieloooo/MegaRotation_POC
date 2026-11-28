# Sealed630 control-smoke companion

Source contract/pins were frozen at `ad857199bd59c2a205fad713d0332b1d41b64b40`. This extends the **same** `actual_g1/intake.py` used for old496,with one small control decoder. Approved inputs are selected by original bundle digest,not run_id or raw tx hash. The496 binding/report stays unchanged;the repeated creation raw hash across archives does not merge b1 failure with b3 success.

```sh
python3 -B poc/verification/force-suite/actual_g1/intake.py \
  --root /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/g1/k4-control-630b5ef-1 \
  --output NEW_REPORT_OUTSIDE_ORIGINALS.json
```

The intact630 report is expected to have `evidence_integrity=CHECKED_AVAILABLE_PREFIX`,runtime COMPLETED/exit0/end31907 at46s,and **scoped FAIL/exit1** for the preserved original C2 monitor deadline mismatch32750000 vs42000000. `f1_suite_verdict` remains INCONCLUSIVE;no whole-F1 or completed K4 certification is issued. Honest evidence is not called corrupt because it records this adapter failure. Old496 official behavior remains INCONCLUSIVE/exit2.

Checked control facts use actual raw RPC,RLP,constructor/ABI,EIP-712 signatures and indexed governor/trace joins. They distinguish one authorized Authority record from seven releases/reconciliations and from full independent GFR/D acceptance. HALT and tail checks use the complete recorded source stream;initial Final/G and independent whole-prefix execution remain gaps. Supplied indexed heads/witness material is checked by existing generic framing;other supplied identity material can be hash-bound without claiming semantic validation.

No production selector,reducer,Merge orD is an oracle. Shared old ABI/crypto helpers are targeted primitives,not the whole old matrix. No new worker/EVM/build/FS02 matrix runs. The current FS02 resource preflight and separate F15 guard fix keep their own named versions;they are not injected into630 expectations.
