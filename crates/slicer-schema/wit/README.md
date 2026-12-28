# Canonical WIT Contract

This directory (`crates/slicer-schema/wit/`) is the **single canonical WIT contract** for
the Pinch 'n Print pipeline. Both the host and the guest macro read these exact files — there
are no flattened copies, no inline literals elsewhere.

## Layout

```
wit/
  root.wit                      # package slicer:root@1.0.0 (umbrella anchor)
  deps/
    types.wit                   # package slicer:types       — interface geometry (unversioned)
    config.wit                  # package slicer:config      — interface config-types (unversioned)
    ir-types.wit                # package slicer:ir-handles@2.0.0 — interface ir-handles (core handles, versioned)
    common.wit                  # package slicer:common      — interfaces module-errors, host-services, profiling (unversioned)
    prepass-types.wit                                                   # package slicer:prepass-types (unversioned)
    layer-perimeters/layer-perimeters.wit                                # package slicer:layer-perimeters@1.0.0
    layer-perimeters-postprocess/layer-perimeters-postprocess.wit         # package slicer:layer-perimeters-postprocess@1.0.0
    layer-infill/layer-infill.wit                                        # package slicer:layer-infill@1.0.0
    layer-infill-postprocess/layer-infill-postprocess.wit                # package slicer:layer-infill-postprocess@2.0.0
    layer-support/layer-support.wit                                      # package slicer:layer-support@1.0.0
    layer-support-postprocess/layer-support-postprocess.wit              # package slicer:layer-support-postprocess@2.0.0
    layer-path-optimization/layer-path-optimization.wit                  # package slicer:layer-path-optimization@1.0.0
    prepass-mesh-analysis/prepass-mesh-analysis.wit                      # package slicer:prepass-mesh-analysis@1.0.0
    prepass-layer-planning/prepass-layer-planning.wit                    # package slicer:prepass-layer-planning@3.0.0
    prepass-slice-postprocess/prepass-slice-postprocess.wit              # package slicer:prepass-slice-postprocess@1.0.0
    prepass-seam-planning/prepass-seam-planning.wit                      # package slicer:prepass-seam-planning@1.0.0
    prepass-support-geometry/prepass-support-geometry.wit                # package slicer:prepass-support-geometry@1.0.0
    postpass-gcode-postprocess/postpass-gcode-postprocess.wit          # package slicer:postpass-gcode-postprocess@1.0.0
    postpass-text-postprocess/postpass-text-postprocess.wit             # package slicer:postpass-text-postprocess@1.0.0
    finalization-layer-finalization/finalization-layer-finalization.wit  # package slicer:finalization-layer-finalization@1.5.0
```

Dep packages (`slicer:types`, `slicer:config`, etc.) are **unversioned** — required for
cross-package resolution with `wit_parser`. Each **stage** package carries `@1.0.0`
(the version is load-bearing for wasmtime's `alternate_lookup_key`; a `0.x` stage
would disable the major-track compatibility claim — see ADR-0045
§"Verified empirically, not just read" and the contract test
`every_stage_package_major_is_at_least_one`).

## How each consumer reads these files

There are 15 versioned stage packages: 8 layer, 4 prepass, 2 postpass, and 1 finalization.
`PrePass::PaintSegmentation` is host-built-in and has no WIT package. The shared prepass
view records are defined once in the unversioned flat `slicer:prepass-types` package.

**Host** (`crates/slicer-wasm-host/src/host.rs`):
```rust
wasmtime::component::bindgen!{
    path: "../slicer-schema/wit",
    world: "slicer:layer-perimeters/perimeters-module",
    // with: { "slicer:config/config-types.config-view" => ..., ... }
}
```
One `bindgen!` call per stage package, all pointing at this directory. No inline WIT.

**Guest proc-macro** (`crates/slicer-macros/src/lib.rs`):
The `#[slicer_module]` macro reads the dep files via `include_str!`, wraps each
`package x;` declaration in nested-package braces `package x { … }`, concatenates with
the world file, and feeds the result to `wit_bindgen::generate!{ inline: … }`. Both sides
ultimately parse the same bytes from `deps/*.wit`.

## Naming rule

The geometry path type is **`extrusion-path3d`**. The digit is fused directly to
`path` (one segment), giving the ABI-stable single-segment form that the host's
hand-written bindings already use. Any hyphen-before-digit spelling such as
`extrusion-path-<n>` (where `<n>` is a numeral) is **avoided** because it would
produce a different ABI symbol and break the host↔guest linking contract — even
though wit-parser 0.247 technically permits such labels. The canonical name is
therefore `extrusion-path3d` for consistency, not legality.

## Drift trap — never add a flattened copy

If you copy these files to a flat location and edit them, the guest and host may diverge
silently. Both consumers **must** read these files directly. The conformance tests in
`wit_single_source_tdd.rs` assert:
- No `*-flat*` files exist here (`no_flat_copies`).
- World files cross-reference dep packages (`worlds_are_not_self_contained`).
- Each shared interface is defined exactly once (`shared_interface_defined_once`).
