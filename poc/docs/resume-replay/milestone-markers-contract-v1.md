# RESUME overview milestone markers v1 — frozen

User asked for clearer RESUME/finalized/activation times in the overview. Add recorded phase annotations to the existing overview and update the same owner-private HTTPS Site. No simulation, no original archive/detailed-export modification, no Force/M1–M5 behavior changes, no user-document or regional_BFT_sim changes.

## Data and meaning

Extend the compact index with typed milestone records derived from frozen raw/projected records, not Chinese label parsing or case-name rules. Preserve all existing tracks/events/report/endpoint fields. Each marker keeps actual recorded virtual tick, source seq/kind and relevant L1/control position. Include real control broadcast when eth_sendRawTransaction evidence exists, L1 inclusion, finalized, and separate G-A/G-B cut application/activation observations. Retain all recorded occurrences rather than silently collapsing different controls or readers.

Public activation key is a separate value from the virtual tick at which a reader applied the control. Show that key only if explicitly recorded, with a source reference; never compute it from an assumed delay. In E2, explain the recorded distinction between public key 74 s and actual G-A/G-B observations near 74.001/74.006 s. Finalized means the selected control's recorded finalized event, not proof all readers had seen it. Missing phases remain unrecorded. The three report-backed zero-control cases have no fabricated phase times.

## Display and interaction

Add colored vertical guides to the height chart plus readable, non-overlapping phase/time cards or a phase strip. Primary labels distinguish RESUME broadcast, L1 inclusion, finalized and activation. Exact reader times and public activation key remain accessible even when activation guides occupy nearly the same pixel. On narrow screens avoid overlapping labels and horizontal page overflow. Marker buttons seek the actual recorded tick; source links open the selected run and exact source seq in detailed replay.

The strip is explicitly labelled as recorded times from the sealed run. It may retain whole-run reference times on rewind, but phases beyond the selected cursor must be visibly muted and labelled not yet reached. It must not mark future activation as completed. Dynamic chain heights and the event table retain their existing tick-prefix behavior. No hard-coded protocol conclusions or guessed missing values.

## Ownership and checks

One builder owns overview HTML/CSS/JS, project_overview.py, necessary narrow tests/index generation, and regeneration of hosted dist. Lead owns Site API/identity/Git/publication and this contract. Verifier derives expected phase coordinates from frozen sources before candidate review, writes only `milestone-markers-independent-*.md` or temporary checks. Tester writes only `.build/.../markers/browser/`. Preserve other edits and current submodule state. Keep dist backups outside the isolated Site Git root.

Independently match every typed marker to its original event and distinguish public key from observed application tick; verify old index fields and all sealed exports remain unchanged. Browser-check E2, another recovery run, pause and zero-control selection, exact marker click/source navigation, rewind/dimming and 390 px layout. Regress existing time/height/detail controls narrowly. Commit/package the isolated updated Site source, preserve its owner-private audience and confirm native successful publication.
