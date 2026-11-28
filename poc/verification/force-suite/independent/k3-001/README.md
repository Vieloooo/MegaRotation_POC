# Sealed K3-001 independent intake handoff

Accepted bounded checker: `b353fe7faba2648e075abb076892b12bf4d530b6`. Official report is **FAIL / CHECKED_AVAILABLE_PREFIX / whole-F1 INCONCLUSIVE**. The sole failed assertion is `F1_K3_STIMULUS_COVERAGE`: B had no admitted physicalh14 before the first Force, so the intended anchorh14/β1r2 branch was not exercised. The actual zero-contribution sourceB→targetC transition anchored ath1/β1r1 passes the independently checked rule. Source inputs and actual history are preserved.

`checkpoint.json` supplies exact paths/hashes for the official report, tool, commands, input/source/protection ledgers, independent audit, compatibility results and source-lease release. The tested source SHA remainsb353; any subsequent documentation-only commit is a different revision. Recompute using the exact tested revision if byte-for-byte report equality is needed.

## Existing program and API

The same `actual_g1` CLI/API consumes this newly pinned input. No per-case program, production algorithm oracle, schema or report framework was added.

```sh
python3 -B poc/verification/force-suite/actual_g1/intake.py \
  --root /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-b431a1e/k3-001 \
  --output NEW_REPORT_OUTSIDE_ORIGINAL.json \
  --final-build-record /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/actual-g1-009/final-builder-01/build-record.json \
  --final-build-record-sha256 1097ed17facc4737ad00030961ced4eb00d71eeb3d76d2fa631b31f64ada747c
```

Python: `check_prefix(root, final_build=(Path(record_path), externally_trusted_sha256))`. A caller supplies an externally trusted record hash; tool/report self-reported revision does not authorize trust. The existing Final binary SHA remains `aa55dbe100af6d9d3ffc864ff6c39a1616d383cac787128b4088645835cb8e06`, with its original four Rust/build sources and old record unchanged. Both actual physical subjects from this input verified using that same binary.

Companion format remains `fs04-actual-g1-prefix-v1`. Consumers preserve top-level verdict, evidence integrity, whole-F1 scope, assertion results and missing facts separately. `checked_prefix.frozen.original_rows` is an array of21 locators; `physical_results` is an array of2 results; `controls.authority` is an array of2 records. Count their lengths rather than treating them as old summary scalars. Per-result Final assertions share a rule id; original locator/CID/height distinguishes each instance. FS06 can consume the accepted report and external pins without changing its judgment into PASS.

## Independently checked facts

- Original producerb431a1e/binary438f0748… and bundle8585802f…/outer28fa6e09… are bound. RuntimeCOMPLETED0 ended atseq54447/t51.510250, distinct from checker exit1.
- The complete first authoritative Append crossing the configured target fixes p*/H*: record source84, q82/key30.040, native rows0…20, markerseq19824/t30.041. The marker's exact LF hash and original index are checked. A later same-position record or later assignment cannot replace this frozen source.
- All20 non-genesis G rows are independently executed using source anchor metadata, DEP, physical bodies or actual chain omissions. h1 and C20 are physical; h2…19 are padding. Physical parent and native parent are kept separate. Both original Final certificates verify for their actual CID/region/context; C20's Regional anchor evidence is also bound to the already verified h1 result.
- Each D derives from its own original parent, L1/Inbox/DA/DEP. Eleven successful signed batches and22 reader DA openings are checked. Each reader executes the entire certified cursor throughh21, including the final `[20,21]` batch, before comparing frozenh1…20. Forty compared native/state/parent/Kept rows match G;42 actual D execution rows are checked. N64 cutoffs and timestamps are checked per row. Maximum G→actual L1 inclusion is19.959s; observed h20 execution is51.500250/51.510250, and the final stop follows full frozen coverage.
- Two distinct Authority transactions have valid original RLP/sender and two-member EIP712 authorization, successful receipts and finalized observation. First is applied at26.001. Second is included atb22 but its computed act54 exceeds the run's51.510250 endpoint: authorization/finalization2, application1, future inflight1. Queue attempts and signer effects are not renamed controls, and no post-end outcome is predicted.
- Slow reader's actual b8 gap/WAIT and27.200 restoration are checked. Its cache-hit RPC arrays are honestly empty; the corresponding named command reply carries the complete original block and is cross-bound to upstream Anvil. Continuous named orderingq0…69 reachesθ27 before its Force commit and agrees with each WAIT tip. Actual Batcher and slow commit event/ref/role/capture times join the comparison at the same complete Force position. Capture time is separate from authority activation.
- Multi-CID worker witness roots are checked against the matching namespace policy, ledger/head and Ack CID/sequence/hash. A head hash alone does not contain a separate CID; a genuine other-CID ledger/head under a valid suffix is rejected.

## Finite acceptance and limits

Independent source calculations preceded implementation. The first6e report matched real facts but failed four deliberately malformed-source controls. Candidateb353 closes exactly those guards: named ordering input, independently recorded snapshots/capture times, post-cut isolation and application not before public activation. Ten local groups and nine independent targeted checks pass, including physical-versus-padding, foreign D, full-position, valid wrong-CID witness and future-control cases. The exact-SHA Tester then used three separate original nonblocking locks: K3/009/630 exits1/2/1 in32.805/17.201/14.517s. No official K3 rerun occurred. Independent final report/source/raw-pin audit accepted all three outputs.

All75 attempts remain archived. The original Tester recorder mistakenly expected two scalar count fields; its exception is preserved, readback was corrected to use actual arrays, and only the two previously unrun compatibility commands resumed. The report was not edited. Old009 Final PASS and old630 deadline32.75-versus42 FAIL remain; their archived originals and reports are unchanged. No SUT or Rust build ran in this verification.

This accepts the bounded actual intake and stated guards. Full canonical H3 record-digest recomputation, independent scheduler wave, complete general G authorization and full governance State replay remain open, alongside the explicitly listed native-release/identity semantics and whole-F1 obligations. Null snapshot/check-report fields are archive facts, not a new all-system snapshot prerequisite. No general recovery or full-State oracle was introduced. The owner diagnosis of Buildh11 is recorded as attribution; the checker does not infer a BFT production guarantee from Enter.

FS04's source lease is **RELEASED** after final exact-SHA Tester and independent report acceptance; the release artifact and unchanged source hashes are in the checkpoint. Only these dedicated documents were written after testedb353. No other chat registration or owner source was changed.
