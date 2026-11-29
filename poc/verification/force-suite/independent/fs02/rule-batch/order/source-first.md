# FS02 fixture order independent expectations

Frozen on 2026-11-28 at `c1430b862efb386715dc68660f7a30933d8645a9`, before reading the candidate, its diff or the builder's explanation. Rule source `adf96aa687f737ba36135dd5aecf24de2c13fdc2`; FS01 R1 DTOs `899e7698e3a99a86063fc08b51c139c2ffdf6946`; original carrier `341341fbff10c333180dd66184e9d9db148d131a`; supplement SHA-256 `51695c1b65cf0250ab57b0f58173c7796d26d371d081dfdd80d91f5da5c3463b`. The P3 actual-step port is Git object `802764f01706aef7c9746502ab274c5e061bca72:poc/verification/force-suite/independent/p3/fs02-batch-port.md`. [Frozen supplement](../../../../../../docs/force-suite/fs02/rule-batch-order-contract.md) · [Original wire binding](../wire-binding.md)

C2 §6 keeps authorized, fresh `ONLINE` regions with eligible proposers, excluding the incumbent. Scan from the incumbent's successor around the historical cycle. The first eligible region is the target, the mask includes every candidate, and the proposal retains the exact historical order. Authority §§3.2 and 3.12 define the full permutation and source-first cyclic scan. The later activated Plan also needs the actual public boundary and history. [C2 §6](../../../../../../docs/milestones/多签委员会轮换状态机规范.md) · [Authority §3.12](../../../../../../../formalization_v10/01_l1_authority_zh_v0_1.md)

Each witness reuses the frozen `c01` or `c02` input's two authenticated rounds and three complete public observations. Public progress remains at `11000000`, so the final observation at `14000000` meets the 3 s threshold. The existing lease and budget pass. One signer receives inputs. At the final step expect signer 0 `STALL_ELIGIBLE`, outer `NO_QUORUM`, and one real `Propose` with the candidate mask and original order. Governance sign effects, releases, receipts and effective controls remain at zero. [C2 §§4–5](../../../../../../docs/milestones/多签委员会轮换状态机规范.md) · [Original expectations](../source-first.md) · [v2 §9.2](../../../../../../../formalization_v10/poc_design_zh_v2.md)

| Case | Order | Incumbent | Replies R0/R1/R2 per round | Scan after incumbent | Target | Mask |
| --- | --- | --- | --- | --- | --- | --- |
| `o01` | `[1,2,0]` | R0 | 3/4/5 | wrap to R1, then R2 | R1 | 6 |
| `o02`, `opaque-r` | `[2,1,0]` | R0 | 3/4/5 | wrap to R2, then R1 | R2 | 6 |
| `o04` | `[2,1,0]` | R2 | 5/4/3 | R1, then R0 | R1 | 3 |
| `o05` | `[2,0,1]` | R0 | 3/4/5 | R1, then R2 | R1 | 6 |
| `o06` | `[2,0,1]` | R0 | 3/3/4 | skip R1, wrap to R2 | R2 | 4 |
| `o07` | omitted | R0 | 3/4/5 | R1, then R2 | R1 | 6 |

`o04` exchanges R0 and R2 in the original `c01` incumbent, probe region and registered reply `pid=5*region+member`. R1 retains priority among the relabeled candidates. `opaque-r` changes only `case_id` from `o02`. All its corresponding Step/state rows must agree after removing that label. Resolved history evidence must distinguish different orders, stay constant for the same order within and across cases, and match the shared reference. Cases are fresh and reuse their own `PolicyBasis.order` on every observation. The source binding follows `Event::observation` into the original `State::step` using the four pinned path-loaded files.

Replay the old 17-case, 171-event input SHA-256 `51da31c8a73b56d388ee9e63d52d49e87ab66706a3bb3926812a4b8fb53acaf7` and a copy with literal case-level insertion of `[0,1,2]`. Both full outputs must byte-match `0ed9c42b4655362c0f2c7ae5403e73cacfa4d70ab394cc6d80bd6990cba61393`. Invalid permutations and the three frozen expected-output marker inputs each fail visibly at the offending line, without a completion summary. The independent oracle stays separate from the carrier. Scope covers the fixture-order binding and these finite replays. Native Final, public readers, Authority/Plan, the full mask/transition matrix and end-to-end recovery are separate exercises. [Prior review](../review-341341f.md)
