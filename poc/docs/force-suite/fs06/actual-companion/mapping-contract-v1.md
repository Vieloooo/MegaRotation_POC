# FS06 actual-G1 companion mapping v1

Scope is offline presentation on FS06 baseline `2d60e8709149b9ba4681b0f9bff6fe291628b5fb`. The coordinator’s [FS06 task](</mnt/reth/jy/megaroation_poc/poc/docs/commander/force-suite-20261128/fs06-actual-companion.md>) and FS04’s `independent/actual-g1-630/fs06-handoff.md` and `actual_g1/intake.py` at `90b65938cd32e3e33b719ea192ffb232335865fe` define the interface. Formal 630 intake awaits the coordinator’s final checker and companion pins.

## Intake

1. Keep the existing `--bundle --report --fs04-root --output` entry point and viewer. Dispatch explicitly on `report_version`. P2 retains its exact `8a4d18f76c72842ef8f422896682cbb72df85291` checker, file digests and `validate_report`. The new branch accepts `fs04-actual-g1-prefix-v1`. Reject unknown versions.
2. For real actual-G1 input, require the independently approved clean checker revision and content digests, sealed original bundle, and named original companion path and SHA-256. Authenticate them before executing checker code. Until those final pins arrive, reject real imports. Reference revision `90b65938…` authorizes interface inspection only. The 630 archive is `k4-control-630b5ef-1/evidence-bundle.json`, SHA-256 `b417f6d072aa8f1eaf4de92018019728a19fba371127b82875f2671e638e3f14`.
3. Recompute with that checker's `check_prefix(bundle.parent)` in an isolated Python process. Require strict equality of the complete JSON values including types against the supplied companion. If using the checker CLI, exit 1 with a valid scoped FAIL and exit 2 with a valid INCONCLUSIVE are report outcomes. An execution error or missing report cannot satisfy this check. Reject a mismatch before publishing output.

## Projection

| Source | Required display or binding |
| --- | --- |
| `checker.revision`, `binding` | Identify checker and producer candidate separately. Bind bundle and official bundle, outer manifest bytes, run ID and attempt ID to this archive. Shared run IDs or transaction hashes cannot establish attempt identity. |
| `verdict`, `f1_suite_verdict`, `evidence_integrity` | Give each its own label. For the 630 handoff show scoped FAIL, whole-F1 INCONCLUSIVE and CHECKED_AVAILABLE_PREFIX. Preserve the supplied JSON in the raw pane. |
| `protocol_assertions`, `first_difference` | Keep ID, verdict, source detail and original location. Show the 630 deadline’s expected `42000000` and observed `32750000` µs. Link the first difference to its original evidence in the same viewer. |
| Protocol locators | Resolve each absolute original path under the supplied archive root, including symlinks. Verify whole-file SHA-256 and integer offset and length within the file. When `trace_seq` is present, a trace-file locator must identify that exact LF-terminated row span; a payload locator must match that row's `raw_ref` path/hash and its own byte range. This follows FS04 `controls._loc(event)` and `intake._trace`, which produce both forms. Then emit a relative artifact and half-open `bytes:start:end`, retaining the original trace jump. Treat only identified shared-code references (`binding.pins`, `binding.native_proto`, checker shared primitives and control shared primitives) as attribution text. Reject escaped protocol paths and digest, range, trace or binding mismatches. |
| `checked_prefix.controls`, `runtime`, `producer_observations`, `missing_facts` | Preserve each source and scope. Distinguish one authorized record, seven releases and producer resolutions. Keep remaining GFR/D evidence gaps visible. Use only reported coverage fields. |

## Acceptance

Source addendum (before ancillary-locator implementation): `controls.py:252,284` also attaches `trace_seq` to governance decision/Ack files; `native.py:45,107` attaches it to frame payloads and root-ledger spans. These archive-contained references retain file/hash/range checks and must name an existing original trace sequence. Their recorded association is attributed to the isolated, exactly matched FS04 report; FS06 does not add journal/frame/ledger decoders. The extra direct row-span/raw-ref checks above apply to trace rows and event payloads. The first deadline difference uses an event payload and supports the direct original trace jump. Original ancillary locator fields remain inspectable and identified as checker-supplied associations.

Before final pins, use small format-only fixtures for presentation and rejection cases and run the direct P2 regression. Keep fixture access outside the real-input trust path. Neither a fixture nor its declared checker may select executable code. Implementation ownership is limited to FS06 replay generation, its tests and README, necessary assets in the existing viewer, and small adjacent helpers or fixtures.

After delivery of final pins, verify the integrated FS06 candidate and run one bounded browser check on that same revision. Record 31,907 original trace events, at most 50 mounted trace rows, a cross-page seek and first-difference navigation to original bytes. Count trace events separately from F1 cases. The previous 321-attempt fixture covers only its measured size.
