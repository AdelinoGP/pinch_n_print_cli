# `plain-layer-perimeters.component.wasm` receipt

Frozen plain-world component used by `preparation_transport_tdd`
(`crates/slicer-wasm-host/tests/contract/`) through
`preparation_transport_driver::old_artifact_path`.

- Source: `crates/slicer-wasm-host/test-guests/dispatch-layer-perimeters-guest`
  build output, copied on 2026-12-04 from a tree at commit `438b040a`.
- SHA-256: `d2088da81d881973f7a35cf9a80bf12bc616feff5f3276d3a277d6c047b023e2`
- Embedded world (`wasm-tools component wit`): imports
  `slicer:config/config-types`, `slicer:ir-handles/ir-handles@1.0.0`,
  `slicer:common/module-errors`; exports
  `slicer:layer-perimeters/perimeters@1.0.0`. No `slicer:layer-preparation`
  import or export.

It replaces the gitignored `target/preparation-pilot/plain-before.component.wasm`
archive (ADR-0066), which cannot exist on a clean checkout. Do not rebuild or
replace this file to make a test pass: its value is that it predates later
additive WIT changes. If a WIT change makes it fail to instantiate, that is a
breaking change to the ordinary world and must be treated as such.
