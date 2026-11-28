# P3 first named candidate independent review

Candidate `c34b31501dde961faa8834bac6f426a992c76f18`, clean checkout. Source-first Verifier derived expectations/mutants from F1/C2/v10 and pinned originals before reading this implementation; no repository writes or new protocol run.

Original R2a+FS03+cached crypto CLI returned the expected INCONCLUSIVE/exit2 with no failed facts,4 actual Inbox acceptances and0 F1 SUT/effective-control counts. All13 independently resealed semantic mutants were rejected:9 native ledger/Grant/Ack/cid/witness/replay and4 receipt-local-index/DA/gpos/foreign-reader cases. Independent auditing matched366 reported byte spans across186 originals,24 root commits and4 personal Notarize records/crypto controls. Malformed gpos version/tag/length/trailing bytes and official-inventory pin rejection also behaved as expected.

Two first-difference locators required correction before acceptance:

1. Native first-frame length failure referenced unchanged `root-step.head`; it must reference the actual `root-step`16-byte framing header at offset0/root_seq1. Actual head failures retain the head locator.
2. q4 entry substituted for signed q6 snapshot failure referenced only the unchanged Inbox inclusion. It must identify the conflicting G snapshot row in `run/delivery/raw/g-committed-2.json`,height2 (with its actual hash/span),rather than lose that source linkage.

The verdicts were already FAIL. The replacement candidate must prove the corrected source locations and rerun the same bounded tests; no new protocol conditions or comprehensive audit are required. Review evidence is at `/tmp/fs04-p3-independent.dnV0fOPL/review-c34-SHA256SUMS`,SHA-256 `fbd45b681c7b3c46f1d188a035addcd6e1dcdd8da8103caa4fae0691235c0e58`,with `candidate-c34-mutations.json` and `candidate-c34-originals.json`. Source replay/native crypto and fixture generators are also preserved there.

P2 files/reports stayed byte-identical to `8a4d18f76c72842ef8f422896682cbb72df85291`. No worker/EVM/build/old matrix was run. G1/K4 and F1 remain open. The FS02 port remains with its original owner,not part of this decoder change.
