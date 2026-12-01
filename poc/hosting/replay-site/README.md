# Hosted replay mirror

Live owner-private HTTPS: [https://sequencer-rotation-replay-20261130.vielooo.chatgpt.site](https://sequencer-rotation-replay-20261130.vielooo.chatgpt.site). No SSH tunnel is needed.

The mirror publishes only the existing replay pages, their required static assets and the complete RESUME provenance index. Simulation archives, source repositories and credentials are excluded. The registered Site is owner-private; another device uses the HTTPS URL and signs in with the same account.

```sh
python3 -B poc/hosting/replay-site/build.py --verify
```

The generator reads the replay entrances, required Force/RESUME overview assets and the RESUME provenance export through an explicit allowlist. Eight large pages and the provenance index are deterministically compressed and split into files no larger than 4 MiB. The browser validates the compressed and original SHA-256 values before restoring the original HTML at the same URL. Original query and hash navigation remain available. A navigation adapter offers a hosted source summary and explains that full `file://` originals remain on the archive server.

Generated output: `.build/commander-jobs/resume-replay-20261130/https-site/dist/`. Initial generation uses `build.py` without `--verify` and requires that output directory to be absent; preserve an existing published tree before regeneration. No original export is overwritten.

The generated Site has its own Git repository and `.openai/hosting.json` under `https-site/`; it does not use the parent PoC repository history. Reuse its persisted `project_id` for later publications. Never create a replacement Site merely to retry an upload. Official Site source preparation, commit/push, packaging and deployment are coordinated by the lead. The first source upload exceeded the service's 64 MiB per-push limit; two smaller source commits transferred the identical final tree. The incomplete staging archive is explicitly marked not for deployment.

Validation and publication records are under `.build/commander-jobs/resume-replay-20261130/hosting/`, including `deployment-input.json`, `browser/hosting-browser-acceptance.json` and the native deployment result. The independent source and loader review is in `poc/docs/resume-replay/hosting-independent-review.md`.
