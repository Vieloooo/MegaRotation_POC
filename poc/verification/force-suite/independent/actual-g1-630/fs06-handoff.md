# Existing FS06 consumption boundary

Read-only FS06 reference: branch tip `2d60e8709149b9ba4681b0f9bff6fe291628b5fb`,implementation `fb1f2bba420eca25025f2569416d767fe7aa3c64`. `replay/generate.py:15,44–59,270–306` pins FS04 `8a4d18f76c72842ef8f422896682cbb72df85291`,calls P2 `validate_report`,then requires `assertions/axes/coverage/summary` and P2 binding fields. This current generator **cannot directly import** the new actual-G1 companion. No FS06/replay path was edited by FS04.

Current existing FS04 file/API (same program for both sealed attempts):

```sh
python3 -B poc/verification/force-suite/actual_g1/intake.py --root SEALED_ORIGINAL_ROOT --output NEW_COMPANION.json
```

Python API is `actual_g1/intake.py:check_prefix(root)` (load from its exact verified checkout;the CLI avoids packaging assumptions). The final exact-SHA Tester report path and hash are recorded in the data-disk handoff checkpoint. Old reports remain immutable. A consumer can recompute through this existing API at the report's pinned checker revision and compare the result to the supplied JSON;there is no new validator/report framework to install. Never pass this format to old P2 `validate_report` or quietly remove its pin.

Minimal display adapter mapping for the FS06 owner:

| Actual companion field | Existing view meaning / required distinction |
| --- | --- |
| `report_version=fs04-actual-g1-prefix-v1` | Add one explicit format branch,not a fake P2 report |
| `verdict=FAIL`, `f1_suite_verdict=INCONCLUSIVE`, `evidence_integrity=CHECKED_AVAILABLE_PREFIX` | Display scoped failure,unverified whole suite and intact source separately;import success is not PASS |
| `checker.revision` vs `binding.producer_candidate` | Checker and producer SHA remain different fields |
| `binding.bundle/official_bundle/outer_manifest`,run_id,attempt_id | Bind original input bytes/context;don't join496/630 by shared run_id or deployment hash |
| `protocol_assertions[]`, `first_difference` | Preserve id/verdict/source detail/expected42000000/observed32750000 and original source location |
| Locator `{absolute_original_path,sha256,byte_offset,byte_length,trace_seq?}` | Verify path is within the supplied original root before converting to relative artifact + `bytes:start:end`;trace_seq is a direct original trace jump. Shared-code attribution paths outside the archive are not arbitrary protocol evidence imports. |
| `checked_prefix.controls` | Distinguish authorized record1,releases7 and producer resolutions from full GFR/D verification;don't rename proposal as Force |
| `runtime`, `producer_observations`, `missing_facts` | Runtime exit0/46s or old exit1/29.002s,raw observations and unclosed proofs are separate |

No P2-style full axes/coverage structure is fabricated from this companion. In particular31907 trace rows are not F1 cases or full coverage. The current viewer's321-attempt browser test is not a validated31k-event capacity claim. Original report JSON can be embedded unchanged as the existing raw-report pane once the owner adds the small format/status/location branch;page generation must never suppress the known monitor FAIL. FS04 does not implement that page adapter or alter UI-owned files.

Future aad833b input is unsealed at this handoff. Its queue may change EOA nonce/raw hash. Bind its actual new byte pins and derive transaction values from that archive;630's nonce1/aa75… are known-source facts only,not a production constraint. FS0317d and FS02 monitoring v2 remain separate reviewed dependencies until a new source is delivered.
