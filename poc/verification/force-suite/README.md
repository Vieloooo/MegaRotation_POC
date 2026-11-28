# FS04 independent Force verification — P1 checkpoint

Status: **source expectations ready; SUT NOT RUN**. Worktree `/home/jy/.codex/worktrees/fce4/megaroation_poc`, branch `codex/fs04-source-expectations`, exact documentation baseline `64cf3edb88275b9bb62c617c7b5c427471b807b1`. This directory is FS04-owned except reserved `tester/` and `replay/` subpaths.

Consume:

* [source-expectations.md](source-expectations.md): source rules and K1–K4, N64/service/long-run/replay expectations.
* [coverage.md](coverage.md): every identity-mask assertion,64 pairs and ordered paths with feasible duty/request contexts, F01–F17 boundaries and mutation obligations.
* [evidence-requirements.md](evidence-requirements.md), [local report schema](check_report_schema.json): minimum actual evidence and per-assertion CheckReport proposal; these do not change FS01's schema.
* [source manifest](independent/p1/source-manifest.json): source paths, exact hashes, baseline and missing FS01/candidate bindings.
* [independent review](independent/p1/review.md): source-before-implementation preparation and addressed findings.

The base32768 inputs classify6144/4992/4056/17576; six real label bijections require196608 input rows. The64 directed changes require64 atomic plus128 ordered path labels (264 changed intermediate steps). Seven full duty/request contexts plus two feasible unbroadcast contexts define1632 planned paths, with20 named PENDING vectors and explicit boundary overlays. These are **requirements/source arithmetic**, not executed production coverage.

K1/K2/K3/K4 expect1/2/1/1 effective Force controls. K4 passes when it rejects a second Force and remains HALT through46s; no new RESUME is required. No full processes, Rust builds or heavy simulations were started.

Two questions remain for exact FS01/FS02 contract coordination: proposal expiration at exactly1s and whether pure candidate expansion before broadcast invalidates a still-viable immutable reservation. Surrounding boundaries and all non-mutation invariants are frozen now.

Next gate: receive the exact FS01-I full SHA/contract SHA-256, bind actual step/RegionPort and evidence fields, then implement the small checker against that interface. No latest-main assumption, production edits, push or other user-chat message is authorized by this checkpoint. Raw large future evidence belongs under `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/`; P1 tracked artifacts are small.
