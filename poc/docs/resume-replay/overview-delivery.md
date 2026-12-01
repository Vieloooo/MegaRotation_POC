# RESUME overview delivery — 2026-12-01

Published to the existing private [replay site](https://sequencer-rotation-replay-20261130.vielooo.chatgpt.site). The root RESUME card now opens the [overview](https://sequencer-rotation-replay-20261130.vielooo.chatgpt.site/resume-overview/index.html), before detailed replay. Existing account access is unchanged; no SSH tunnel is required.

## Delivered behavior

The Force-style overview selects all 14 RESUME cases plus E2-pause. It shows four independent reader height curves, a virtual-time slider and numeric input, recorded-height readouts, filterable recovery events, per-run report/source information and links into the detailed player. Event links retain the selected case and the original runtime, position-event or route-receipt sequence. Browser history and scenario deep links are supported.

Reader values are unknown until their first recorded observation. The time cursor includes records through the selected tick; exact within-tick order remains available in detailed replay. Report endpoint and latest observed head are separate. Curve-height equality does not imply native-hash equality. E1/E3a/b31 zero-control conclusions come from their reports; fourth-enter h69 padding/h70 physical and b61 h71-only first batch with h72 in the following [72,73] batch remain traceable.

## Data and verification

The compact index is 140,239 bytes, SHA-256 `e605074ad5b03ec91989a1b8fbaa7b0177b5308fe77bd4852636614ff501eb20`. Independent checks matched all 15 runs, 34 report references, 1,254 curve points and 883 event references against the frozen verified replay. The original detailed HTML and provenance, and all 24 existing hosted gzip chunks, are byte-for-byte unchanged. [Source-first expectations](overview-independent-expectations.md) · [Independent review](overview-independent-review.md).

```sh
python3 -B poc/verification/resume-replay/project_overview.py --check
python3 -B -m unittest discover -s poc/verification/resume-replay -p 'test_*.py'
python3 -B poc/hosting/replay-site/build.py --verify
```

Projection checks, nine Python tests, JavaScript syntax checks and whitespace checks passed. Firefox 161.0 passed 24 browser groups across local file and hosted-dist HTTP modes: 15 scenario switches, independent reader starts, slider/numeric/event controls, rewind, exact detail links, E2 report separation, B1 cut application, fourth-enter, b61, filtering, back/forward, source navigation and Force/M4/M5 regression. Both 390 px viewports fit without horizontal overflow. Application JavaScript and external-request counts were zero; no task-owned browser processes remained. This verifies the view, not new protocol or simulation results.

Browser acceptance is `.build/commander-jobs/resume-replay-20261130/overview/browser/overview-browser-acceptance.json`, SHA-256 `bda71637b9ef32d5c529c5f1045a32b06f45f9ff813ad0d475ef39b744fe864d`. Full passing run: `run-003`, 17.319 seconds, sampled summed RSS peak 1,659,800 KiB (includes shared-page duplication). Earlier probe-only failures remain in their original records. Screenshots include desktop and 390 px first-screen views.

## Publication record

- Project: `appgprj_6b0d831371908191bd0d08bc7ef59267`, same owner-private audience.
- Isolated Site source commit: `98bd65ce9f544e4f610326a5b3f7d7d5c4a3931a`.
- Native deployment: `appgdep_6b0e452c6e7081919c5ca4a189ae6e75`, `succeeded`.
- Native version: `appgprj_6b0d831371908191bd0d08bc7ef59267~appgver_44c3eabd53e08191a31801d12bb60bb8`.
- Returned publication timestamp: `2026-12-01T03:55:47.864274+00:00` (11:55 Shanghai time).
- Asset manifest: 44 files, 70,721,935 bytes, maximum 4 MiB; SHA-256 `aa3e62e28352c1593efa974e181f3172170d4811bcb540ab00458589dd5ffeb2`.
- Matching deployment archive: `.build/commander-jobs/resume-replay-20261130/hosting/replay-site-overview-v2.tar.gz`, 70,281,347 bytes, SHA-256 `c311b78452c9bffc13841d865146fc8025d753993c6edd79ca3232a4ee02a6f1`.

Archive contents were checked against all 44 browser-verified asset records and the isolated committed Site source before publication. Native response and checked input are retained under `.build/commander-jobs/resume-replay-20261130/overview/lead/`. The previous dist is preserved outside Site Git at `overview/dist-before-overview-20261201/`.

These validation records were captured before the consolidated replay-source commit. Existing user formalization files, PDF and current regional_BFT_sim HEAD/status were preserved; final hashes match this task's protection snapshot. No simulation, signature revalidation or N64 work was performed.
