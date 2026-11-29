# FS04 independent Force verification

Current interface status: **r2 consumable for FS02/03/05 development**, exact `a0ce12ba328a6a83c39b447d8e84b627b5088609`, contract SHA-256 `8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`. [Read-only acceptance checkpoint](independent/fs01/a0ce12ba328a6a83c39b447d8e84b627b5088609/checkpoint.json) is committed at `8461b6f3d9fb3b25bd98e2b2ff646fcd01aa9ac9`. Original e9 review remains separate. P2 lightweight consumer passed [bounded independent verification](independent/p2/review-1aeb.md) at `1aeb204c78f59636488319768ee0192246b64653`; **SUT NOT RUN; whole F1 remains INCONCLUSIVE**.

Historical P1 status: **source expectations ready; SUT NOT RUN**. Worktree `/home/jy/.codex/worktrees/fce4/megaroation_poc`, branch `codex/fs04-source-expectations`, exact documentation baseline `64cf3edb88275b9bb62c617c7b5c427471b807b1`. This directory is FS04-owned except reserved `tester/` and `replay/` subpaths.

Consume:

* [source-expectations.md](source-expectations.md): source rules and K1–K4, N64/service/long-run/replay expectations.
* [coverage.md](coverage.md): every identity-mask assertion,64 pairs and ordered paths with feasible duty/request contexts, F01–F17 boundaries and mutation obligations.
* [evidence-requirements.md](evidence-requirements.md), [local report schema](check_report_schema.json): minimum actual evidence and per-assertion CheckReport proposal; these do not change FS01's schema.
* [source manifest](independent/p1/source-manifest.json): source paths, exact hashes, baseline and missing FS01/candidate bindings.
* [independent review](independent/p1/review.md): source-before-implementation preparation and addressed findings.
* [source recomputation](independent/p1/source-recomputation.json), [calculator](independent/p1/recompute.py): standard-library enumeration and byte-exact original schedule re-generation, with zero SUT executions.
* [entrypoint locations](independent/p1/implementation-locations.md): read-only declaration/import lookup performed after the first source commit.

The base32768 inputs classify6144/4992/4056/17576; six real label bijections require196608 input rows. The64 directed changes require64 atomic plus128 ordered path labels (264 changed intermediate steps). Seven full duty/request contexts plus two feasible unbroadcast contexts define1632 planned paths, with20 named PENDING vectors and explicit boundary overlays. These are **requirements/source arithmetic**, not executed production coverage.

K1/K2/K3/K4 expect1/2/1/1 effective Force controls. K4 passes when it rejects a second Force and remains HALT through46s; no new RESUME is required. No full processes, Rust builds or heavy simulations were started.

The two P1 adapter questions are resolved by `interface-decisions.md` and accepted r2: age≥1s expires for a proven-unbroadcast proposal; canonical payload change before known release abandons it and uses new higher IDs. Unknown/broadcast requests reconcile original bytes/hash. Governance snapshot plus existing journals/public references suffices; no universal online snapshot gate.

Current next gate: finish the small consumer against the accepted exact r2 binding, then connect actual step/RegionPort and raw evidence record locators as those adapters are delivered. No latest-main assumption, production edits, push or other user-chat message is authorized by this checkpoint. Raw large future evidence belongs under `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/`; P1 tracked artifacts are small.

Historical P1 reproduction below requires its exact P1 source checkout (`d8f3745f1d0e1f72cb36bf75501c1bc5589730bf`); authorized later AGENTS/policy/README updates intentionally differ from that manifest. Do not treat this historical command as the P2 acceptance command. Python standard library only:

```sh
python3 -B poc/verification/force-suite/independent/p1/recompute.py --output /tmp/fs04-source-recomputed.json
cmp /tmp/fs04-source-recomputed.json poc/verification/force-suite/independent/p1/source-recomputation.json
sha256sum -c poc/verification/force-suite/SHA256SUMS
```

The first source-only commit is `32c8ef5231d38d9e4295f13c69d94314130130b3`. The final delivery commit includes this source checkpoint plus small review clarifications, arithmetic evidence and post-freeze locations. `SHA256SUMS` uses checkout-root-relative paths and excludes itself; its digest and the final full commit are reported at handoff. No CheckReport for an actual protocol run has been produced.

## P2 small component entrypoints

`check.py BUNDLE --report OUT [--candidate SHA]` reads an original pre-report recorded EvidenceBundle. OUT must be a new file outside the evidence archive root. Approved r2 and explicitly historical e9 archives are bound to their exact contract/schema pair; schema version text alone does not select compatibility. The local `fs04-e9-jsonl-index-v1` adapter reads direct JSONL or ordered FileRef indexes and checks original raw bytes, attempt order/retries and endpoint cuts. It does not decode opaque native/protocol frames or prove completeness against undecoded journals.

The local adapter's explicit archive convention is `.json` for an ordered FileRef array, `.jsonl` for direct trace records, other suffixes for opaque original bytes. It does not guess an index from a binary first byte. Missing a real codec remains an unresolved assertion. Known contradictory manifest cuts fail even when trace bytes are unavailable; same original source event may fan out to distinct recipients while each receiver's retry remains idempotent.

Valid partial inputs produce `fs04-report-v1` with explicit unresolved assertions and exit2 INCONCLUSIVE; bad hashes, identity/version pairing or trace consistency produce exit1 FAIL. If essential original binding bytes are unavailable, output is a tagged diagnostic rather than a fabricated schema-valid binding. The current component cannot produce whole-F1 PASS. Exit0 remains reserved for fully completed checks in a later version. Existing raw evidence and reports are never overwritten.

`report.validate_report(report,bundle_or_intake)` verifies report structure, local checker revision/source binding, evidence locators, actual component assertions, axes/summary precedence and exact coverage accounting. The P2 normalization whitelist is empty. `oracle/rules.py` contains independent mask/budget/proposal helpers. `quick_driver.run_masks(deliver_case)` sends fixture inputs to an injected real-port adapter, compares observations separately and records the first difference; current selftest callbacks are test doubles, not a substitute RegionPort. `reachability_paths()` yields64 atomic+128 ordered source-ledger paths; no production-transition coverage is claimed from enumeration.

Bounded check from the checkout root:

```sh
python3 -B -m unittest discover -s poc/verification/force-suite/selftest -v
```

No BFT/EVM process or Rust build is launched. The first real recorded short trace can be read now; raw frame/signature codecs, gpos/journal joins, governance replay and complete G/Inbox/D prefix verification remain actual adaptation work. The1632-context extension does not block those first paths.
