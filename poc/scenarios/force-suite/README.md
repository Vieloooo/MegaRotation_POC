# FS05-D Force suite preparation

Use the same loader and named `m1-smoke` binary for K1–K4 and `long`. This checkpoint verifies and archives inputs. Each manifest records `execution=NOT_RUN`, `runtime_ready=false` and `suite_verdict=INCONCLUSIVE` while the integrated runtime and checker are pending. [FS05-D contract](../../verification/force-suite/tester/task-contract-d.md) · [FS01-I interface](../../docs/contracts/force-suite-v1.md)

## Validate the distributed inputs

Run from the checkout root with Python 3.11 or later and the installed `jsonschema` package. The distributed N64 profile carries six zero-hash role placeholders. Use `--structure-only` to examine those inputs and cases. Change `K2.json` to `K1.json`, `K3.json`, `K4.json` or `long.json` to inspect another case.

```sh
python3 -B poc/scenarios/force-suite/validate_inputs.py \
  --profile poc/scenarios/force-suite/profiles/force-f1-n64-v1.json \
  --case poc/scenarios/force-suite/cases/K2.json \
  --input-root . --structure-only
```

The loader validates the profile and assembled scenario using the shared FS01-I schema. It checks the bytes of non-placeholder references under `--input-root`. Strict preparation rejects placeholders and synthetic scenario provenance. The role codecs, actual identity/key mapping, DEP, ordinary workload, and public clock/link and reader bindings require the FS01/FS03 runtime fixtures. The checked-in limits are provisional inputs for later resource calibration. The read-only FS01-R1 DTO reference is `899e7698e3a99a86063fc08b51c139c2ffdf6946`, module `poc_native_runtime::m1_smoke::force_suite::types`.

All case ticks are integer microseconds. The cases specify physical inputs and capture/stop conditions. K2's B cut and K3's B cut use the preregistered fixed times. The checker later measures the actual relative order of production and the cuts. The long case references the original seeded JSONL. Preparation regenerates it byte for byte with the pinned generator and maps its 60 data rows to 54 atomic ticks. `fault-plan.json` preserves each batch and its one-based source data rows, excluding the header. The long case freezes at 1800 seconds and has a hard end at 1860 seconds. The checker owns the 1840.5-second full-prefix delivery condition. [F1 Force specification](../../docs/milestones/Force专项测试规范.md)

## Prepare an attempt

Provide a complete clean checkout SHA, the path to the same named `m1-smoke` file for each case and its independently recorded SHA-256. The output parent must already exist under `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05`. The last component names a new attempt.

```sh
python3 -B poc/scenarios/force-suite/run.py \
  --candidate FULL_CHECKOUT_SHA \
  --profile poc/scenarios/force-suite/profiles/force-f1-n64-v1.json \
  --case poc/scenarios/force-suite/cases/K2.json \
  --input-root . --structure-only \
  --binary PATH_TO_M1_SMOKE --binary-sha256 M1_SMOKE_SHA256 \
  --output /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/k2-plain
```

For a paired K2 or long attempt, use the same input bindings and a new output directory. Add `--paired-manifest PATH_TO_PREVIOUS_MANIFEST --pause-grant before-first-controlled-grant` to record the intent to pause 650000 µs before the first controlled Grant. The preparation manifest keeps the pause and attempt metadata outside the logical run ID and protocol input. The pairing check verifies the earlier archive and compares its input binding. The raw case and assembled scenario retain the archive label. The comparison digest omits only `case_id` from the assembled scenario.

`manifest.json` records the exact archived files and their hashes. `manifest.sha256` binds that record. The archive retains original profile, case, role and schedule bytes as available, the assembled scenario and grouped fault plan, source contracts, expectations, schemas, toolchain and lock references, and the named binary bytes. The planned runtime argument vector is a proposal pending FS01 CLI freeze. All trace positions, evidence streams and the checker report remain null. The manifest reports `PREPARED`, `REJECT`, `RESOURCE_LIMIT` or `INTERRUPTED`. The payload ceiling applies to archived files, with the manifest and checksum reserved for diagnostics. Failed attempts retain their own directory and manifest. An existing attempt cannot be overwritten.
