# FS02 rule-batch candidate 341341f

Candidate `341341fbff10c333180dd66184e9d9db148d131a` against frozen contract/checks `4ba59c955eb2b52ec8e89330eef1bfef45abb7a2`. Static scope accepted and independent replay passed. No conformance findings in the checked scope. The review used the [source-first expectations](source-first.md) and [wire binding](wire-binding.md) prepared before candidate inspection.

## Static review

The named diff changed only `tests/fs02_rule_batch.rs`, `tests/common/fs02_fixture.rs` and the fixture portion of `tests/fs02_component.rs`. `git diff --check` passed. The four algorithm files and shared module registration have the same bytes as `adf96aa687f737ba36135dd5aecf24de2c13fdc2`. The shared DTO matches FS01 R1 `899e7698e3a99a86063fc08b51c139c2ffdf6946`. Cargo manifests/locks and proto are outside the change.

| Candidate file in `src/m1_smoke/force_suite/` | Git blob | SHA-256 |
| --- | --- | --- |
| `governance.rs` | `b78784f09bbb01d84263f57bb08a5bff25154a0b` | `4513a0e46ef4ac8bfd752cb4340d50d961f1aa86b8d4bcade040c8cc9bfa130e` |
| `probe.rs` | `6775a4fbaf51dac58902a92c196b3aba9b7c2414` | `7643ca5912032b28d19f4bca525a46d527607bc7903471dda9ab4f28b6f6f0fa` |
| `policy.rs` | `4b2fd19b517cbaaa411884ad5feb0a61ac0e36df` | `9e6792f91e35864722a2a37f03034b14f45a8bdd417895d0770cd92dbf8acdb3` |
| `request.rs` | `04762fc46b7473fc8c1aee3117fa4e2fed0a39f7` | `5c5cb6e3c6adb6fca79b103cc0ba4b3320afbad40ddaa16c1447352e174df79c` |
| `types.rs` | `28467f9e85da20c2c404ffcdd821dced8b83073d` | `ea9cdbcfb833f0f58f4675e9e1997ec65efd4831f7eaea227fd13e41e148b939` |
| `mod.rs` | `cd408564ea089141dd830d4524e027b1064b33d7` | `97d44f2fb0ef7fb79cc8f7c04438d34bc262a99774abb427cd310bceb56c7107` |

| Source rule | Candidate location and result |
| --- | --- |
| P3 same entry path, original production binding | `tests/fs02_rule_batch.rs:15–26` path-loads all four original modules and uses shared library DTOs. The four modules have no `cfg` branches. No alternate selector appears in the runner or fixture. |
| C2 §4, FS02-C §3 probe identities and authentication | `tests/fs02_rule_batch.rs:133–149,170–185` signs each supplied pid's own challenge, applies only the requested reply fault, and hashes the actual `ProbeReport` bytes before `State::probe_event`. `tests/common/fs02_fixture.rs:118–147` preserves the fixed fixture key seeds, registry and five challenges per region. |
| C2 §§3,5–7 and rule-batch v1 explicit public observations | `tests/fs02_rule_batch.rs:198–209` hashes the raw observation event JSON and constructs a normal `Event::observation` from delivered fixture data. Physical rows, prefix completeness, clock lease and budget are input fields. `tests/common/fs02_fixture.rs:150–244` only constructs fixture evidence. |
| Rule-batch v1 persistent process, independent cases, transition paths and output provenance | `tests/fs02_rule_batch.rs:282–331` initializes fixed config and keys once and reads the input file by line. Each line gets a new `State`. Every event in a line calls `State::step` on that state. The full returned `Step` and actual request slot/counters are serialized. The label only appears in output and error context. |
| Rule-batch v1 carrier validation and evidence counts | `tests/fs02_rule_batch.rs:36–96,111–130,292–331` applies strict decoding and case/event errors. `:232–260,311–336` counts calls, `COUNTED`, `Propose` and `Sign` from the assigned levels and writes a terminal summary only after completing the loop. The file-pair interface keeps Rust test-runner diagnostics separate from JSONL. |

`cargo tree --offline --locked --manifest-path poc/prototypes/i1b-runtime/Cargo.toml -e features -i serde_json@1.0.154` confirmed `raw_value` in the existing locked graph via `axum v0.8.9`. It performs dependency inspection only. The component fixture refactor retains the original fixed config, clock/observation fields, seeded signatures and existing budget values by inspecting the named diff. A same-candidate component rerun remains the evidence for actual regression behavior.

## Independent replay

Verifier thread `01a221ec-824e-77f2-928d-548ef7035020` recorded `gpt-6.2-sol`, `xhigh` and `service_tier=default` in its saved `thread_settings_applied` record.

Artifacts are in `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/rule-batch/verifier/`. From the checkout root, the verifier used the following command for the main input and the same invocation with alternate input/output paths for each marker case. The run reused the executable built from the named candidate. Fixture identity seeds are `303000+pid`. Input JSONL fixes the event order and virtual times without a runtime RNG seed.

```sh
RULE_BATCH=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/rule-batch
VERIFY="$RULE_BATCH/verifier"
RUN_DIR="$VERIFY/run-341341f-01"
BIN="$RULE_BATCH/builder/target/debug/deps/fs02_rule_batch-77c3f49e2460137b"
/usr/bin/env CARGO_BUILD_JOBS=2 \
  FS02_BATCH_INPUT="$VERIFY/independent.jsonl" \
  FS02_BATCH_OUTPUT="$RUN_DIR/independent.out.jsonl" \
  /usr/bin/flock -w 5 -E 75 /tmp/megaroation-poc-heavy.lock \
  /usr/bin/timeout 20 "$BIN" --ignored --exact run_rule_batch --test-threads=1
python3 "$VERIFY/check.py" "$VERIFY/independent.jsonl" "$RUN_DIR/independent.out.jsonl"
```

| Evidence | SHA-256 |
| --- | --- |
| Candidate binary | `bab02f5affd0cba2434b1bf99344594115f9cc89fd4cfa993cef8e67575045d1` |
| `independent.jsonl` | `51da31c8a73b56d388ee9e63d52d49e87ab66706a3bb3926812a4b8fb53acaf7` |
| `check.py` | `37b9bbc043625d7c48241546c54076fc176d86820e189309277693cdefbb6240` |
| `run-341341f-01/independent.out.jsonl` | `0ed9c42b4655362c0f2c7ae5403e73cacfa4d70ab394cc6d80bd6990cba61393` |

The main invocation exited zero in 5.81 seconds of test-runner wall time. The observed counters match the independently specified counts and the raw Step recount.

| Cases | Step calls | `COUNTED` probe replies | Proposals | Sign effects | Real signatures | Broadcasts | EVM receipts | Effective on-chain controls |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 17 | 171 | 392 | 11 | 0 | 0 | 0 | 0 | 0 |

| Source rule | Trace evidence from `independent.out.jsonl` |
| --- | --- |
| C2 §§4–6, healthy G advance and single-signer eligibility | `c01/9` returns `STALL_ELIGIBLE`, mask 6 and target R1, with one `Propose` and outer `NO_QUORUM`. `c02/9` selects R2 with mask 4. `c03/9` is `PROGRESSING`, records accepted progress at 13,750,000µs, and has no proposal. The decoded `c01` and `repeat-x` rows match after removing the case label. |
| C2 §§4,6–7, retained state and known-unsent payload change | `c05/9–11` changes `NO_TARGET` to mask 2 when R1 recovers, with `UNREACHABLE→ONLINE` in the real probe log. `t01/12,16–17` and `t02/12,16–17` retain both changing regions' history. Both show R1 `ONLINE→SUSPECT→UNREACHABLE→ONLINE`. The ordered path shows mask 4 first, the same-tick path mask 2 first, and both end at mask 6 with request/control sequences 2→3 on expansion and outer `PAYLOAD_CHANGED`. |
| C2 §4 and FS02-C §5, authenticated fourth reply | R1 at `a0/5` counts the fourth reply at the exact close. `a1/5` through `a5/5` record `OUTSIDE_ROUND`, `DUPLICATE_IDENTITY`, `BAD_SIGNATURE`, `WRONG_CHALLENGE` and `WRONG_REGION` respectively. Each negative has three `COUNTED` replies and ends R1 `UNREACHABLE` with final `NO_TARGET`. |
| C2 §5, public/clock/budget guards | `g0/9`, `g1/9` and `g2/9` respectively return `INPUTS_NOT_READY`, `CLOCK_UNSAFE` and `BUDGET_INPUT_MISSING`, with zero proposal effects. |
| Rule-batch v1, case and event grammar | `expected-target.jsonl`, `expected-reason.jsonl` and `expected-mask.jsonl` each fail at input line 2, with event 9 named for both nested markers. Each exits 101. Each preserves the completed first case's Step rows and omits a completion summary. The nested failures preserve eight partial Step rows from their second case. |

This replay covers FS02's bounded in-process rule adapter with signed Ed25519 probes, one observed signer, and test inputs representing public reader facts. The executable uses a fixture Authority codec. The independent run exercised no new builds, native consensus, real reader delivery, real governance signing, driver release, EVM execution, GFR activation or production recovery. FS04's full 32,768 mask and 64 transition/order matrices and F1's integrated liveness/safety remain separate gates.
