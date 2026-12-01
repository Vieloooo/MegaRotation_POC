# HTTPS replay delivery — 2026-11-30

Live URL: [Sequencer Rotation · Evidence Replay](https://sequencer-rotation-replay-20261130.vielooo.chatgpt.site).

No SSH tunnel is needed. The Site is restricted to its owner account; sign in with that account on the other device. It includes the RESUME 15-run selector, Force overview/details and M1–M5. Original evidence files stay on the archive server; the hosted copy provides embedded evidence, original coordinates, a readable source index and the complete compressed provenance download.

## Publication

Native Sites publication returned `succeeded` at `2026-11-30T14:26:28.296046+00:00` (22:26 Shanghai time).

- Project: `appgprj_6b0d831371908191bd0d08bc7ef59267`.
- Version: `appgprj_6b0d831371908191bd0d08bc7ef59267~appgver_c615617eff7081918f8b248cb2989d94`.
- Deployment: `appgdep_6b0d878037ec819186ff1d92a73fa54f`.
- Isolated Site source commit: `b6474977912fff1ef1af27ebaf5a25bfd90eeae5`.
- Exact source tree: `efe2c58e49c0aed5d4a12da7cd253f8382368419`.
- Deployment archive: `.build/commander-jobs/resume-replay-20261130/hosting/replay-site-v1.tar.gz`, 70,254,769 bytes, SHA-256 `af38774c87444bb7d1b65fea69a6577daa3ec54b0832fc029dc365fa1204b55b`.
- Asset manifest SHA-256: `900b390b8ed6bb023b767d84ba775790dc9a9a90eef4b20a76b4a5b5561aecb1`.

Native response and checked publication input are retained as `hosting/deployment-result.json` and `hosting/deployment-input.json` below the dedicated replay job. The Site identity is persisted in `https-site/.openai/hosting.json`; reuse it for future updates.

The first source push exceeded the service's 64 MiB per-push cap. Two smaller source commits uploaded the identical final tree. Partial source was never deployed. The original rejected local commit is preserved on the isolated Site repository's backup branch. Parent PoC HEAD remained `e918ead18cd8567ba539aa0bd5ecfaf8ae4d99d7`; its history, user documents and regional_BFT_sim were not changed by hosting.

## Verification

Independent static review passed: 40 explicit assets, 70,565,283 bytes, maximum 4 MiB; no symlinks or archive directory exposure. Nine gzip bundles reconstruct the original HTML/provenance byte for byte. Corrupt, short, missing and wrong-original-digest data were rejected before writing a replay page. [Independent review](hosting-independent-review.md).

Firefox 161.0 / geckodriver 0.37.1 returned `PASS_HOSTING_BROWSER`. Actual checks covered RESUME 15-entry navigation, E2 exact query/seq/hash, b61, Force K2 and paused pairing, M4/M5 steps, original-file notices without client-file requests, archive-path 404, and a real complete provenance download matching its original SHA-256. Application JavaScript errors, external requests and client-file requests were all zero. The completed full session took 18.235 seconds; the Force pairing check took 8.606 seconds. The first Force probe's incorrect assumption about an HTTP evidence anchor is preserved in its original record.

Browser acceptance: `.build/commander-jobs/resume-replay-20261130/hosting/browser/hosting-browser-acceptance.json`, SHA-256 `c015b787bd647c2f8f8568b3c956bb04df45a1aced0531e400ba4a38420cbf9c`.

The complete deployment archive was independently checked against all 40 asset records and the isolated committed source tree before publication. Publication was confirmed by the native Sites result. The temporary loopback server on port 18762 was then stopped; no local server or tunnel is required for the HTTPS URL.

```sh
python3 -B poc/hosting/replay-site/build.py --verify
```

[Generator and maintenance notes](../../hosting/replay-site/README.md) · [Hosting contract](hosting-contract-v1.md)
