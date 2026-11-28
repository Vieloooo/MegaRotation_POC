# P3 shared encoding and crypto boundary

Exact file/source/binary SHA-256 entries are frozen in `source-bindings.json` before implementation; the new reader checks that binding file's own SHA and each consumed original/helper. No production selector,GFR reducer,Merge orD implementation computes expected values. P2 source and reports remain unmodified.

| Shared primitive / codec | P3 use and independence limit |
| --- | --- |
| `poc/verification/m2-healthy-force/wire.py` NativeProto,h,wire/only_variants; `poc/proto/native.proto` | Existing native varints/message codec and hash framing. Decode original Grant/Ack,join to independently checked original root/witness/private frames. Assertions must be enabled. Sharing the codec is not an independent proof of its entire format; actual known-byte/locator/mutation cases supply bounded checks. |
| FS01 `r2a/crypto-verifier/check_votes.rs` / cached `check_votes` | SHA-pinned source84896a… and binary0db7457… rerun read-only on the original archive. Shared fixed Commonware2026.10.0 Vote::decode/Notarize::verify,BLS/PoP,prost DTO and registry codec. Outputs are rebound to this reader's actual source bytes/locators. Correct namespace,other cid namespace and altered subject controls are explicit. Four rows repeat two personal votes,not4/5 Final. |
| `anvil-l1/independent_codec.py` | Existing Keccak,ABI,typed digest and secp256k1 recovery primitives. It uses installed `coincurve==20.0.0`, which is disclosed; no new crypto library installation. |
| `anvil-l1/golden_vectors.py` | Inbox ABI/domain/struct/cursor hash constants/helpers. May overlap the producer's encoding chain; do not call two uses fully independent encoding proofs. Original RPC/log comparisons and semantic resealed mutations remain necessary. |
| `anvil-l1/receipt_checker.py` targeted decode_call/decode_event/abi_decode | Decode actual recorded transaction and receipt. Do not run its whole legacy Authority checker or borrow outdated authority assumptions. |
| `viewer-gfr/src/codec.rs` ReplayPosition layout | Source for small independent gpos decoding only; no reducer or Plan selection. Actual row entry and signed snapshot positions remain distinct. |

Remaining unsupported proofs are explicit: Hub validated-release completeness,actual G1/native Final/body/ancestry/G,governance replay and entire independent D execution. Existing native-engine-fresh cached verifier hardcodes a different PoP domain (`I1b/storage/pop/v1`),so it is not silently applied to the legacy M3 PoC registry (`PoC/Registry/PoP/v1`). Legacy Final compatibility is deferred rather than invoking the full old GFR/projection matrix. Any future narrowly required helper uses approved cache/heavy lock; it is not a prerequisite for G1 development smoke.

Official CLI uses only pinned original inventories. Internal `Archive(...,fixture_inventory_sha256=...)` exists for independently resealed mutant copies; those are explicitly fixture-only and cannot activate the pinned native crypto helper. No fixture copy is described as a fresh actual run.
