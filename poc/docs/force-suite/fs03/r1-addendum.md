# FS03 R1 dependency and harness addendum

User-authorized exact FS01-R1 dependency:
`899e7698e3a99a86063fc08b51c139c2ffdf6946`, consumed conflict-free as
`f81fe3828527df4191d36e7559bcc2057fec121f` on the FS03 branch.
The frozen v1 semantic contract and independent expectations remain unchanged.
R1 is a shared-interface checkpoint, not full runtime acceptance.

Use `poc_native_runtime::m1_smoke::force_suite::types` for shared values,
including `DeliveryEvent` (u64 event_id), `DeliveryStage`, `FileRef`,
`L1Enqueue`, `L1Lane` and the existing source/position reexports. FS03 owns
only its implementation; it must not edit the imported `types.rs`, either
shared `mod.rs`, Hub, unified L1 driver, manifests, lockfiles or ABI.

The user additionally assigned Builder regression harness
`poc/prototypes/i1b-runtime/tests/fs03_component.rs`. It may load the two
FS03 modules with `#[path]` and reexport the upstream shared types. This
allows actual-crate compilation without changing shared module registration
or using the independent Verifier's path. Prefer this harness to the
previously allowed temporary standalone probe. Target, cache and evidence
stay on the FS03 data disk; every build/heavy run takes the global flock
with two Cargo jobs. Tester runs only a named independently verified SHA.
