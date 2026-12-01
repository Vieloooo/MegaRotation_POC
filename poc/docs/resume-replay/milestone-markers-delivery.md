# RESUME overview phase times — 2026-12-01

Published to the existing owner-private [overview](https://sequencer-rotation-replay-20261130.vielooo.chatgpt.site/resume-overview/index.html?case=E2). The chart now has colored phase guides and timestamp cards for RESUME broadcast, L1 inclusion, finalized and activation. Actual record times use solid guides; the explicit public activation key is a green dashed reference. Reader application times remain separate.

Phase cards describe the sealed run. Future cards stay visible as muted references with a not-yet-reached label. The public-key row's label refers to its record time; clicking it seeks the actual record, not a fabricated observation at the public key. Dynamic heights and the event table still follow the selected virtual-tick prefix. Exact source links retain case and seq. Unrecorded or zero-control runs receive no invented timestamps.

## E2 source example

| Fact | Recorded virtual seconds | Source | Recorded L1 position |
| --- | ---: | --- | --- |
| Actual broadcast RPC | 63.530502 | e27541 | Not recorded at broadcast |
| Inclusion | 64 | e27708 | b32/tx0 |
| Finalized | 65.5 | e28416 | b32/tx0 |
| Explicit public activation key = 74 s | record at 74.001 | raw33354 | b32/tx0/log1 |
| G-A actual application | 74.001 | e32417 | b32/tx0/log1 |
| G-B actual application | 74.006 | e32455 | b32/tx0/log1 |

The finalized event does not claim every reader had already seen it. Inclusion/finalized records contain block/transaction only; the UI does not invent a log index. The public key is read from its actual source field, never calculated using a presumed delay.

## Validation

72 typed markers across the 12 recovery runs match their source tick, seq, kind, reader, position and key. All 12 broadcast records were rechecked against the actual eth_sendRawTransaction RPC and result hash. Three report-backed zero-control runs have no markers. The old index is fully equal after removing only the new milestones fields. Existing detailed exports and all 24 hosted gzip chunks remain byte-for-byte unchanged. [Independent review](milestone-markers-independent-review.md).

Ten Python tests, projection reproduction, JavaScript syntax and distribution verification passed. Firefox 161.0 / geckodriver 0.37.1 passed six groups in local-file and isolated HTTP modes: E2 guides and cards, every marker seek button, exact finalized source navigation, rewind/pending behavior, pause and B1 selection, zero-control cases and 390 px readability. Browser local wall time was 10.275 s; peak sampled summed process-group RSS was 1,617,036 KiB. Application JavaScript, console, fetch, external request and leftover-process counts were zero.

Browser result: `.build/commander-jobs/resume-replay-20261130/markers/browser/run-001/result.json`, SHA-256 `1d6259faa9e08ba5059072a3299908b9ed2b03321828d1e4f3bb3baffcef09a0`.

## Publication

- Same project: `appgprj_6b0d831371908191bd0d08bc7ef59267`, owner-private access preserved.
- Isolated Site commit: `4ee3e79c87cf42ec3d5d65e79dd5f5709962f317`.
- Native deployment: `appgdep_6b0e54ce323c81919a2c4a0f2bc91137`, succeeded.
- Native version: `appgprj_6b0d831371908191bd0d08bc7ef59267~appgver_bca9a0f99b148191b0ef4c9a9d12a75e`.
- Native publication timestamp: `2026-12-01T05:02:27.144791+00:00` (13:02 Shanghai time).
- Compact index: 154,387 bytes; SHA-256 `bc4bd16bdc4c6a4773641e7ef13cfcb5444eac8cbbaaa95279cc41327eba80ec`.
- Distribution: 44 files, 70,740,707 bytes; manifest SHA-256 `52cd78c1eceedec063e8e600ded4a9ee423125d5e7553365eb52e8b6e95ce5f1`.
- Matching archive: `hosting/replay-site-markers-v3.tar.gz` under the dedicated replay job, 70,285,383 bytes; SHA-256 `1360c3086127a09a7eb59ae980f81d1bb2016f92574b8e3d8ddeda537048576a`.

Only the four overview files and the asset manifest changed in the distribution. Publication input/result and candidate pins are retained in the dedicated job's `markers/lead/`; the prior dist is preserved outside Site Git. The earlier overview delivery note's initial index-size typo was corrected to the actual 140,239-byte e605… source; its content and hash never changed. No simulation or protocol rerun was performed.

```sh
python3 -B poc/verification/resume-replay/project_overview.py --check
python3 -B -m unittest discover -s poc/verification/resume-replay -p 'test_*.py'
python3 -B poc/hosting/replay-site/build.py --verify
```
