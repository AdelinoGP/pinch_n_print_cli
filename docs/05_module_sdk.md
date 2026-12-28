# Pinch 'n Print — Module Development SDK

**What this covers:** how to author a slicing module — the `#[slicer_module]`
macro, the four stage traits, the output builders, host-service wrappers, and
the test harness.

**Who it's for:** module authors. If you are changing the host or the contract
itself, read `03_wit_and_manifest.md` and `04_host_scheduler.md` instead.

**Prerequisites:** `00_project_overview.md` for crate layout, `02_ir_schemas.md`
for the IR types your module reads and writes, and `03_wit_and_manifest.md` for
the manifest you ship alongside the `.wasm`.

## Overview

The SDK is a set of Rust crates that make writing, testing, and validating modules fast. A module author needs no knowledge of the host internals — only the SDK crates and the WIT interface.

The relevant crates live directly under the workspace root:

```
crates/
├── slicer-sdk/      # Core: re-exports WIT types, provides helpers, registers exports
│                    # (test support lives inside slicer-sdk under the `test` feature)
├── slicer-macros/   # Proc-macros: #[slicer_module], #[module_test]
├── pnp-cli/         # Single binary `pnp_cli`: includes `module new|diagnose|config-schema` verbs
└── pnp-cli-locator/ # Host-side test support: locates the `pnp_cli` binary and asserts it
                     # is fresh before tests spawn it (ADR-0054)
```

> **Source of truth.** This document is the authoring guide. For the exact
> trait signatures, output-builder methods, and return types, read
> `crates/slicer-sdk/src/traits.rs` and `crates/slicer-sdk/src/prelude.rs`.
> Examples below are illustrative; if a signature here disagrees with the
> SDK source, the SDK source wins.

---

## `slicer-sdk` Crate

### `Cargo.toml` (for a module author)

```toml
[package]
name = "my-infill-module"
version = "0.1.0"
edition = "2021"

[lib]
# `cdylib` is the WASM component artifact. Add `rlib` only if the module ships
# integration tests under `tests/`; without it they cannot import the crate.
crate-type = ["cdylib", "rlib"]

[dependencies]
slicer-sdk = "0.1"

[dev-dependencies]
slicer-sdk = { version = "0.1", features = ["test"] }

[profile.release]
opt-level = "s"    # optimize for size in WASM output
lto = true
```

### Guest Build Invariants (Normative — Packets 56, 63, 84, 88)

These rules govern what a guest WASM crate may depend on. Violating
them re-introduces host-only baggage (rayon, log, wasmtime,
slicer-runtime) into the guest dependency tree and breaks WASM build
isolation.

- **No transitive `slicer-runtime` / `slicer-wasm-host` / `wasmtime`
  dep.** A guest must depend only on `slicer-sdk` (and indirectly on
  `slicer-ir`, `slicer-schema`, `slicer-macros`). Verify with
  `cargo tree -p <your-guest> --edges normal | grep -E
  '(slicer-runtime|slicer-wasm-host|wasmtime)'` (must be empty).
- **No `slicer-core` dep when the `host-algos` feature is the only way
  in.** `slicer-core` exposes pure geometry primitives unconditionally
  (`polygon_ops` — including `clip_polylines`, a Clipper2 open-path
  intersection of polylines against an ExPolygon set —, `aabb_tree`,
  `triangle_mesh_slicer`), but the
  host-side algorithm kernels (`algos::mesh_analysis`,
  `algos::paint_segmentation`, `algos::support_geometry`,
  `algos::region_mapping`, `algos::overhang_annotation`) live
  behind the `host-algos` feature, which is enabled by `slicer-runtime`
  and NOT by `slicer-sdk`. Depending on `slicer-core` from a guest
  would risk pulling `host-algos` into the guest's build graph, which
  would pull `rayon` and `log` with it (P84 lesson).
- **Native deps must be WASM-compatible.** Any third-party dep loaded
  via the SDK must compile to `wasm32-unknown-unknown` (or be gated
  off for that target). Example: `rstar` was confirmed WASM-compatible
  in Packet 63; check `cargo build
  --target wasm32-unknown-unknown` before adding new deps.
- **Test-support APIs never leak into production.**
  `slicer_sdk::test_support` and `slicer_sdk::test_prelude` are gated
  by `#![cfg(any(test, feature = "test"))]`; `cargo xtask
  build-guests` never enables the `test` feature, so guest `.wasm`
  artifacts carry no test symbols.

#### Self-Contained Module Pattern (Normative — Packet 88)

Some host-side algorithms are good candidates for **relocation into a
FinalizationModule guest** rather than reuse via a `slicer-core`
dependency. Selection criteria:

- The algorithm is a deterministic, self-contained kernel (accepts IR
  views, emits mutations) with no external state.
- Users benefit from being able to swap or disable it.
- Its `slicer-core` dependencies (if any) would pull `host-algos` into
  the guest tree.

Authoring rules:

1. Copy the algorithm source into
   `modules/core-modules/<name>/src/`.
2. Replicate any primitives it needs from `slicer-core`
   (e.g. `LinesDistancer2D` for overhang classification — Packet 88
   precedent).
3. Depend on `slicer-ir` + `slicer-sdk` only; verify with `cargo tree`
   per the rules above.
4. Document in the module manifest which host-side algorithm is being
   replaced so future auditors can locate the divergence.

ADR-0008 (`overhang-as-finalization-module`) is the worked example;
follow the same shape for any future kernel that meets the selection
criteria.

#### Host Logging Conventions (Normative — Packet 56)

Modules may use the project's existing `log` facade
(`log::warn!`, `log::trace!`). Use a stable `target:` to make output
greppable. The host loader and built-in services follow these
conventions:

- `slicer_model_io::loader` — STL/OBJ/3MF parse path.
- `slicer_model_io::sidecar` — 3MF sidecar (`Metadata/model_settings.config`)
  parser. Malformed XML emits `log::warn!` containing
  `"treating all parts as normal_part"` (non-fatal fallback). Missing
  sidecar files are silent.
- `slicer_runtime::*` — runtime / dispatch / instrumentation.

Community modules: pick `target: "<module-id>::<component>"` so users
can filter your output independently.

**WASM module log forwarding.** When a module calls `host::log_*` from
inside a WASM component, the message is forwarded across the WIT boundary
to the host's `log` facade with target `slicer_module::<module_id>`.
This means `RUST_LOG` filtering works per-module — for example,
`RUST_LOG=slicer_module::com.acme.foo=debug` enables debug-level messages
from that module while keeping others at their default level. In native
test mode (no WASM), `host::log_*` writes directly to stderr via the
SDK's thread-local sink.

### Misplaced-vs-Legitimately-Located Test Heuristic (Normative — Packet 80)

When migrating module tests between crates, the question is whether a test that imports a module belongs in the module's own crate or in the runtime/host crate. The heuristic:

1. **System-under-test is the module's public trait impl** (e.g. `MyInfillModule::run_infill` is what the assertions hit) → relocate the test into the module crate. The runtime is fixture; the module is the SUT.
2. **System-under-test is a runtime symbol** (e.g. `Blackboard`, `commit_*_builtin`, `GCodeEmitter`) that happens to consume the module as an input → leave the test in the runtime crate and annotate it. The module is fixture; the runtime is the SUT.

Tests that fall into category (2) must carry an explicit `// NOT RELOCATABLE: <reason>` comment on the test function or module so future bulk-migration passes do not silently move them. Two canonical examples under `crates/slicer-runtime/tests/`:

- `integration/gcode_part_cooling_emission_tdd.rs` — exercises `DefaultGCodeEmitter::emit_gcode`'s cooling/fan path; the cooling module is fixture input.
- `e2e/slicing_promotion_e2e_dispatch_regression_tdd.rs` — exercises the host's slice-promotion dispatch glue; consumed modules are fixture input.

A future `GCodeEmitter` crate extraction (already prefigured by Packet 86's `slicer-gcode`) will re-evaluate these annotations: tests whose SUT migrates with the emitter will follow it; tests that remain runtime-coupled stay.

### G-code Emission Crate (Informative — Packet 86)

If your module's output reaches G-code, the formatting layer is the
`slicer-gcode` crate (extracted in Packet 86 from
`slicer-runtime`'s `gcode_emit` path). It owns `DefaultGCodeEmitter`,
`DefaultGCodeSerializer`, and the `GCodeEmitter` / `GCodeSerializer`
traits. The crate has no dependency on `slicer-runtime` / `slicer-wasm-host`
/ `slicer-scheduler`, which means it can be exercised in unit tests
without instantiating a full pipeline — useful when authoring
`PostPass::GCodePostProcess` or `PostPass::TextPostProcess` modules
that need golden fixtures for the host's pre-mutation output.
See `crates/slicer-gcode/tests/golden_emit_tdd.rs` for a working
construct-a-tiny-GCodeIR-and-serialise example.

### Module Entry Point (`#[slicer_module]`)

The `#[slicer_module]` macro generates the WIT export bindings, validates that the impl matches the declared stage, and wires up the detected stage export.

For native host dispatch, the macro also emits
`__slicer_native_entry()`: a `#[cfg(not(target_arch = "wasm32"))]` inherent
`pub fn` returning the `::slicer_sdk::native::NativeStageEntry` family variant
matching the implemented SDK trait. Its adapter body
constructs the module with `from_config`, calls the trait stage method, and
drains the SDK output builder. The adapter is generated from the same
`slicer_schema::STAGES` table as the wasm32 glue, providing a single-source
dual-target module model: the same crate compiles both to a WASM component and
natively into the host.

```rust
use slicer_sdk::prelude::*;

// The struct name is arbitrary. The macro detects the stage from the
// implemented trait method name (see `Single-Stage-Per-Impl Constraint`).
pub struct MyInfillModule {
    // Configuration is validated for each stage call.
}

#[slicer_module]
impl LayerModule for MyInfillModule {

    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Validate config for this stage call.
        let density = config.get_float("density").unwrap_or(0.15);
        if density <= 0.0 || density >= 1.0 {
            return Err(ModuleError::fatal(1, "density must be in (0, 1)"));
        }
        Ok(Self {})
    }

    // Implement the function matching your stage.
    // The macro enforces at compile time that you implement exactly one.
    fn run_infill(
        &self,
        layer_index: u32,
        regions: &[SliceRegionView],
        output: &mut InfillOutputBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let density = config.get_float("density").unwrap_or(0.15) as f32;
        let pattern = config.get_string("pattern")
            .map(|s| s.to_string())
            .unwrap_or_else(|| "schwartz-d".into());

        for region in regions {
            let infill_areas = region.infill_areas();
            let z = region.z();
            let layer_height = region.effective_layer_height();

            let paths = match pattern.as_str() {
                "schwartz-d"    => generate_schwartz_d(&infill_areas, z, density, layer_height),
                "fischer-koch-s"=> generate_fischer_koch(&infill_areas, z, density, layer_height),
                _ => return Err(ModuleError::non_fatal(2, format!("Unknown pattern: {}", pattern))),
            };

            for path in paths {
                output.push_sparse_path(path)
                    .map_err(|e| ModuleError::non_fatal(3, e))?;
            }
        }
        Ok(())
    }
}

fn generate_schwartz_d(
    areas: &[ExPolygon],
    z: f32,
    density: f32,
    layer_height: f32,
) -> Vec<ExtrusionPath3D> {
    // pure Rust geometry — no host calls needed for most infill generation
    todo!()
 }
 ```

**Note on the illustrative `run_infill` above.** It omits the `paint`
parameter and uses a hypothetical `region.config()`. The real signature, from
`crates/slicer-sdk/src/traits.rs::LayerModule`:

```rust
fn run_infill(
    &self,
    layer_index: u32,
    regions: &[SliceRegionView],
    paint: &PaintRegionLayerView,
    output: &mut InfillOutputBuilder,
    config: &ConfigView,
) -> Result<(), ModuleError>
```

There is no `region.config()` accessor; read per-region config via the
region-view accessor `SliceRegionView::config()` (packet 131) when a
per-region override applies, otherwise `config` once per invocation:

```rust
// `SliceRegionView::config()` (packet 131) returns the per-region override
// view; it is `None` when no per-region overrides apply to this region.
if let Some(region_config) = region.config() {
    let density = region_config.get_float("density").unwrap_or(0.15);
    generate_for_region(region, density);
}
```

### `run_infill_postprocess` (Layer::InfillPostProcess, packet 130)

Modules whose manifest declares `Layer::InfillPostProcess` implement
`LayerModule::run_infill_postprocess`, defined in
`crates/slicer-sdk/src/traits.rs` — it takes `layer_index`, `regions:
&[PerimeterRegionView]`, `prior_infill: &[slicer_ir::InfillRegion]`, `output:
&mut InfillOutputBuilder`, and `config: &ConfigView`.

`prior_infill` is a **read-only** snapshot of the `InfillIR` committed by
`Layer::Infill` — one `InfillRegion` per region bucket, carrying the
`sparse_infill`, `solid_infill`, and `ironing` path lists.

**Full re-emit contract:** the commit is a *replace*, not a merge. The module
must re-emit **every** path it wants kept — including paths it did not
transform — via `InfillOutputBuilder` (`push_sparse_path` /
`push_solid_path` / `push_ironing_path`). Any path present in `prior_infill`
but not re-emitted is dropped from the layer's `InfillIR`.

Each `PerimeterRegionView` additionally exposes the InfillPostProcess
accessors `sparse_infill_area()`, `top_solid_fill()`, `bottom_solid_fill()`,
`bridge_areas()`, `tool_index()`, and `wall_source_region_id()` (`None` =
the region owns its walls; `Some(base)` = virtual variant sharing the base
region's walls).

### PrePass Module Authoring Pattern

PrePass modules implement the `PrepassModule` trait. The `#[slicer_module]`
macro routes the module's stage to the matching trait method. Existing prepass
stages each have a default trait method so a module only needs to override the
one for its own stage (`run_mesh_analysis`, `run_layer_planning`,
`run_paint_segmentation`, `run_seam_planning`, `run_slice_transform` and
`run_prepass_slice_postprocess` default to `Ok(())`;
`run_support_geometry` defaults to `Err(ModuleError::from_str(...))` — see
`crates/slicer-sdk/src/traits.rs::PrepassModule`).

Note `PrePass::PaintSegmentation` is a **host-built-in** stage: no per-stage
WIT package or macro export module exists for it, and a WASM guest cannot
claim it (the host runs its own implementation).

| Manifest `stage.id`               | Trait method called                           | Output builder              |
|-----------------------------------|-----------------------------------------------|-----------------------------|
| `PrePass::MeshAnalysis`           | `run_mesh_analysis`                           | `MeshAnalysisOutput`        |
| `PrePass::LayerPlanning`          | `run_layer_planning`                          | `LayerPlanOutput`           |
| `PrePass::PaintSegmentation`      | `run_paint_segmentation`                      | `PaintSegmentationOutput`   |
| `PrePass::SeamPlanning`           | `run_seam_planning`                           | `SeamPlanningOutput`        |
| `PrePass::SliceTransform`         | `run_slice_transform`                         | `SlicePostProcessOutput`    |
| `PrePass::SlicePostProcess`       | `run_prepass_slice_postprocess`               | `SlicePostProcessOutput`    |
| `PrePass::SupportGeometry`        | `run_support_geometry`                        | `SupportGeometryOutput`     |

`PrePass::SliceTransform` and `PrePass::SlicePostProcess` share one WIT world
(`slicer:prepass-slice-postprocess@1.0.0`); only the manifest `[stage].id` and
the SDK method differ. Both receive a whole-print `SlicePostProcessView` (one
flat list of committed regions across every layer, object and variant chain)
and write through `SlicePostProcessOutput`
(`crates/slicer-sdk/src/prepass_builders.rs`): `set_polygons`,
`set_uncompensated_polygons`, and `set_path_z`. A `SliceTransform` commit
synchronizes `infill_areas` for updated regions; a `SlicePostProcess` commit
also re-clips `top_solid_fill`, `bottom_solid_fill`, `bridge_areas` and
`internal_solid_fill`. `set_path_z` is carried through the contract but has no
`SlicedRegion` carrier yet; a non-empty list produces a typed non-fatal
diagnostic and the polygon updates still commit.

Example: a `PrePass::SupportGeometry` module that emits one branch entry
per overhanging facet.

```rust
use slicer_sdk::prelude::*;

pub struct MySupportPlanner;

#[slicer_module]
impl PrepassModule for MySupportPlanner {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    // Real signature (see `crates/slicer-sdk/src/traits.rs::PrepassModule`):
    // takes `objects`, `layer_plan`, `region_segmentation`, `support_geometry`,
    // `output`, and `config` — read those for the current view types.
    fn run_support_geometry(
        &self,
        objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        _region_segmentation: &RegionSegmentationView,
        _support_geometry: &SupportGeometryView,
        output: &mut SupportGeometryOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        for obj in objects {
            // Compute branches across layers (top-down propagation, etc.)
            let entry = SupportPlanEntry {
                global_layer_index: 5,
                object_id: obj.object_id.clone(),
                region_id: "0".to_string(),
                branch_segments: vec![vec![
                    Point3WithWidth {
                        x: 1.0, y: 2.0, z: 1.0, width: 0.4, flow_factor: 1.0,
                        overhang_quartile: None, dist_to_top_mm: 0.0,
                    },
                    Point3WithWidth {
                        x: 7.0, y: 8.0, z: 1.0, width: 0.4, flow_factor: 1.0,
                        overhang_quartile: None, dist_to_top_mm: 0.0,
                    },
                ]],
            };
            output.push_support_plan_entry(entry).map_err(|e| {
                ModuleError::fatal(1, format!("push_support_plan_entry failed: {e}"))
            })?;
        }
        Ok(())
    }
}
```

The matching manifest declares `[stage] id = "PrePass::SupportGeometry"`,
`[claims] holds = ["support-planner"]`, `[ir-access] reads = ["MeshIR",
"SurfaceClassificationIR", "LayerPlanIR", "RegionMapIR",
"SupportGeometryIR"]`, and `writes = ["SupportPlanIR"]` (the bundled
`support-planner.toml` is the reference). The legacy `[module] wit-world` key
is tolerated-and-ignored metadata — see `03_wit_and_manifest.md` § "Why
`wit-world` is now legacy".

The bundled `support-planner` produces one `SupportPlanEntry` per active
`(global_layer_index, object_id, region_id)` with branch paths carrying
millimeter `Point3WithWidth` values. Its optional
`SupportGeometryOutput::push_raft_plan` call mirrors `support_raft_layers`,
`raft_first_layer_density`, `base_raft_layers`, and
`interface_raft_layers` into `SupportPlanIR.raft_plan: Option<RaftPlan>`. The
output builder accepts only one raft plan per invocation, and
`support_raft_layers = 0` leaves the option as `None`.

This is a configuration seam, not a raft renderer: the support planner emits
no raft polygons or raft-layer geometry. Packet 124 owns that geometry and its
downstream rendering contract.

#### `SupportGeometryOutput::push_diagnostic` (Normative — Packet 118)

`SupportGeometryOutput` (`crates/slicer-sdk/src/prepass_builders.rs`) is the
SDK builder that backs the WIT `support-geometry-output` resource. In addition
to `push_support_plan_entry` and `push_raft_plan`, it exposes a typed
diagnostic channel that mirrors the WIT `push-diagnostic` method — see the
builder source for the exact field layout and `push_diagnostic` /
`diagnostics` signatures.

Contract (matches the WIT contract in `03_wit_and_manifest.md` §
`support-geometry-output.push-diagnostic`):

- **FIFO ordering.** Each `push_diagnostic` call appends to the internal
  `Vec<Diagnostic>`. The host drains the SDK's `diagnostics()` accessor in
  the same order on the way to `ModuleAccessAudit.diagnostics` — see
  `02_ir_schemas.md` § "`ModuleAccessAudit.diagnostics`".
- **`Result<(), String>` return.** Mirrors the WIT signature; current
  implementation always returns `Ok(())` (no allocation-failure path). Code
  must still `.map_err(...)` the result so future validation does not require
  refactors at the call site.
- **`diagnostics()` test accessor.** `pub fn diagnostics(&self) -> &[Diagnostic]`
  is `#[doc(hidden)]` and intended for round-trip and parity tests only
  (e.g. `prepass_diagnostic_roundtrip_tdd`); production module code should
  not call it.
- **Not on every output builder.** The diagnostic method is added to
  `SupportGeometryOutput` only. Other prepass output builders
  (`MeshAnalysisOutput`, `LayerPlanOutput`, `PaintSegmentationOutput`,
  `SeamPlanningOutput`) are unchanged in Packet 118.
- **Guest rebuild obligation.** `support-geometry-output` gained a new WIT
  method; any pre-built guest WASM that imports the world will fail typed
  instantiation at runtime. After `cargo build` of `slicer-schema` /
  `slicer-sdk` / `slicer-macros`, run `cargo xtask build-guests` (drop
  `--check`) and re-run the full test suite. The enforced pre-test entry
  point is `cargo xtask test`; `cargo xtask build-guests --check` reports
  freshness by exit code (`0` fresh / `1` stale / `3` infrastructure error).

#### PrePass Config-View Plumbing (Normative — Packet 73)

Every PrePass export receives a `config-view` parameter providing
read-only access to declared config keys (uniform across
`layer-planning`, `seam-planning`, `support-geometry`, and
`paint-segmentation`). Modules declaring no `[config.schema]` receive
an empty `ConfigView`; keys absent from the view return `None` on
lookup. This was normalised in Packet 73 for `support-geometry` (the
final holdout) — two behavioural consequences for module authors:

- Honour `enable_support` (and analogous keys) directly. Earlier hosts
  injected an empty `ConfigView`, so a planner that probed
  `enable_support` saw `None` and ran anyway; that path is gone.
- Surface planner fatals as `Err(ModuleError::fatal(...))`. They are
  propagated by the host as `DispatchError` (no longer swallowed by
  macro/host glue).

### `Layer::AnchoredEvents` stage method

`Layer::AnchoredEvents` is user-targetable through the `run_anchored_events`
stage method. Modules receive the layer context and submit anchored, ordered
event collections through `LayerCollectionBuilder`; the host commits those
collections at their declared anchor plane rather than treating them as an
ordinary on-grid layer response.

### Single-Stage-Per-Impl Constraint

`#[slicer_module]` is single-stage per impl block. The macro in
`crates/slicer-macros/src/lib.rs` raises a `compile_error!` when
`detect_stage_methods` finds more than one stage method on the impl. There is
no `#[slicer_module(stage = "...")]` attribute argument — the only stage selector is
the method name lookup against the `STAGES` table in
`crates/slicer-schema/src/lib.rs`. Additionally, the macro hardcodes the WIT
export module name per stage (`__slicer_<stage>_world_export`, e.g.
`__slicer_layer_infill_world_export`, in `crates/slicer-macros/src/lib.rs`). Two
`#[slicer_module]` impl
blocks in the same crate that target the same world will fail to link with
duplicate-symbol errors.

Workaround: when one trait permits multiple stages (e.g. `PrepassModule`
permits `run_mesh_analysis`, `run_paint_segmentation`, `run_layer_planning`,
`run_seam_planning`, `run_slice_transform`, `run_prepass_slice_postprocess`,
`run_support_geometry`), author one
sibling crate per stage. Each sibling overrides only the one stage method it
implements and relies on the trait's default `Ok(())` bodies for the rest. The test guest `crates/slicer-wasm-host/test-guests/sdk-prepass-guest/` is a reference exemplar: a standalone crate (empty `[workspace]` table; lists `slicer-sdk`, `slicer-ir`, `slicer-schema`, `wit-bindgen` as deps) with a `#[slicer_module] impl PrepassModule for ...` block overriding `from_config` plus the prepass stage method(s) it implements.

<!-- VERIFY: the `build_prepass_world_glue` / `segmentation_helpers` discussion
     below refers to wit-bindgen 0.24-era inline WIT. The current macro
     (wit-bindgen 0.60.0) has no `build_prepass_world_glue` symbol and no
     `segmentation_helpers` quote block; the prepass glue is per-stage
     (`__slicer_prepass_mesh_analysis_world_export`, etc.) and there is no
     `paint_seg_arm`. The claim is plausible as history but unverifiable
     against current source; retained pending archaeology. -->

<!-- VERIFY: no `LinesDistancer2D` symbol was found anywhere in the current
     tree (crates/ or modules/); the Packet 88 precedent referenced by the
     self-contained-module rules cites it as the replicated primitive. The
     overhang classifier now lives in
     `modules/core-modules/overhang-classifier-default/` with a `slicer-core`-free
     dep tree. -->
Macro authors note (relevant when the prepass world inline WIT or the
`segmentation_helpers` quote block in `build_prepass_world_glue` is touched):
wit-bindgen 0.24 does not generate flat type re-exports for world-level `use`
items whose alias `TypeId` lacks `TypeInfo.owned`/`borrowed` (i.e. `modes_of()`
returns empty). The prepass world's paint_seg_arm constructs WIT geometry via
bare `Polygon { ... }` and `Point2 { ... }` names; for those names to resolve,
the inline WIT needs `use geometry.{ex-polygon, polygon, point2};` (declarative
intent) AND the `segmentation_helpers` quote block needs explicit
`use self::slicer::world_prepass::geometry::{Polygon, Point2};` statements
(matching the finalization-world pattern in the same macro file). Both are required;
the WIT-level fix alone is insufficient under wit-bindgen 0.24.

### SDK Type Re-Exports

The SDK re-exports the traits, view types, output builders, geometry types,
error type, coordinate helpers, and the `host` service module under clean names,
so a module author writes `use slicer_sdk::prelude::*;` and needs nothing else.

**Source of truth:** `crates/slicer-sdk/src/prelude.rs` — that file is the
authoritative re-export list. It pulls the traits (`LayerModule`,
`PrepassModule`, `PostpassModule`, `FinalizationModule`) and builders from
`crate::traits` / `crate::builders`, the views from `crate::views`, the paint
and IR types from `slicer_ir`, and the host wrappers and their enums
(`ClipOperation`, `OffsetJoinType`, `LogLevel`) from `crate::host`. Read it for
the exact set rather than relying on a snapshot here.

### Consuming a PrePass IR from a Layer Stage

`Layer::Support` modules that want to emit pre-planned tree-support branches
(produced by guests of `PrePass::SupportGeometry`) read from `SupportPlanIR` via the
`PaintRegionLayerView` accessor:

```rust
fn run_support(
    &self,
    layer_index: u32,
    regions: &[SliceRegionView],
    paint: &PaintRegionLayerView,
    output: &mut SupportOutputBuilder,
    _config: &ConfigView,
) -> Result<(), ModuleError> {
    for region in regions {
        let planned = paint
            .support_plan_segments_for(region.object_id().as_str(), *region.region_id());
        if !planned.is_empty() {
            // Plan-driven path: emit committed branches with SupportMaterial role.
            for segment in planned {
                let mut path = segment.clone();
                path.role = ExtrusionRole::SupportMaterial;
                output.push_support_path(path).ok();
            }
            continue;
        }
        // Fallback path: per-layer filler (grid-MST, scan-line, etc.).
    }
    Ok(())
}
```

The module must declare `SupportPlanIR` in its manifest `[ir-access].reads`
to receive a non-empty plan. Modules whose algorithm is inherently per-layer
(e.g. `traditional-support`'s scan-line filler) intentionally omit the
declaration so the audit contract reflects that they ignore the plan.

Renderers place each planned support entry at `SupportPlanEntry.anchor_z`.
On-grid entries use the ordinary support builder; off-grid paths are submitted
through `LayerCollectionBuilder` as anchored, ordered event collections.

For native host-side tests, `SliceRegionView` also exposes paint annotation
accessors so perimeter generators can consume contour-parallel segment
annotations ergonomically (via `segment_annotations()` / the `variant_chain`
per-vertex jitter path — the v1 `PaintRegionIR` / `boundary-paint` resource
was deleted in packet 95).

### `LayerCollectionBuilder` — Path Optimization (packet 32)

`Layer::PathOptimization` modules receive a `LayerCollectionView` (read-only)
and write their reorder decision into a `LayerCollectionBuilder` resource.

```rust
fn run_path_optimization(
    &self,
    layer_index: u32,
    regions: &[PerimeterRegionView],
    output: &mut GcodeOutputBuilder,
    collection: &mut LayerCollectionBuilder,
    config: &ConfigView,
) -> Result<(), ModuleError> {
    // Read current entity order from the collection builder.
    let entities = collection.get_ordered_entities();

    // Apply nearest-neighbour reorder (or any module-specific algorithm).
    let order = nearest_neighbour_order(&entities);

    // Each tuple: (entity_index_in_input_order, reverse_direction).
    collection.set_entity_order(order.iter().map(|&i| (i as u32, false)).collect());
    Ok(())
}
```

The host validates `set_entity_order`: indices must be unique and in
`0..ordered_entities().len()`, and `set_entity_order` may be called at most
once per layer per invocation (packet 58 invariant). `get_ordered_entities()`
returns the previously-set ordering as `Vec<OrderedEntityView>` for diagnostic
use.

The builder serves two independent at-most-once channels — the entity-order
proposal (`set_entity_order`) and the anchored-event proposal
(`set_anchored_event_collection`) — each pairing a host-staged snapshot with at
most one proposal per dispatch. A second proposal on either channel is rejected
with an `Err` and leaves the earlier proposal intact; writing a snapshot
(`set_ordered_entities`, `set_anchored_event_snapshot`) before or after a
proposal never drops it.

### Host Service Wrappers

Direct calls to host services are ergonomic:

```rust
use slicer_sdk::host;

// Logging — each log fn takes a single &str; format the message yourself.
host::log_info(&format!("Processing layer {layer_index}"));
host::log_warn(&format!("Density near limit: {density}"));

// Mesh queries
let surface_z: Option<f32> = host::raycast_z_down(object_id, x, y, start_z);
let normal: Option<Point3> = host::surface_normal_at(object_id, x, y, z);

// Geometry is bridged to the host on wasm32; native builds use the local
// slicer_core::polygon_ops implementation.
let clipped: Vec<ExPolygon> = host::clip_polygons(&subject, &clip, ClipOperation::Intersection);
let offset:  Vec<ExPolygon> = host::offset_polygons(&polys, -0.2, OffsetJoinType::Miter, arc_tolerance_mm);
let simple:  Polygon        = host::simplify_polygon(&poly, 0.05);

// `raycast_z_down`, `surface_normal_at`, `object_bounds`, `clip_polygons`,
// `offset_polygons`, `simplify_polygon`, and `now_us` use host imports on
// wasm32; native builds retain local implementations. An unknown object id
// propagates as a dispatch failure, never as `None` or an empty result.
//
// `simplify_polygon` honours its tolerance on every path, native and wasm
// alike: a positive tolerance runs Douglas-Peucker, while a zero, negative
// or NaN tolerance takes the exact collinear drop — both branches owned by
// `slicer_core::polygon_ops::simplify_polygon_mm`, so the native arm, the
// wasm arm (through the host) and the host impl cannot drift apart. The
// batch form `host::simplify_polygon_batch` applies the same rule per item,
// each request carrying its own tolerance, and returns one result per
// request in request order.

// Timing
let t0 = host::now_us();
// ... work ...
host::log_debug(&format!("Took {} µs", host::now_us() - t0));

// Paint annotations: paint reaches modules through SliceIR, keyed by semantic.
// `SliceRegionView::segment_annotations()` returns the per-semantic annotation
// map for this region (the module must declare the corresponding SliceIR read).
let annotations = region.segment_annotations();  // &HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>
```

#### Topology wrappers (ADR-0075)

Three wrapper functions report the print's tool/extruder topology, and all
three are truthful even for a module that declares no per-filament key:

```rust
use slicer_sdk::host;

let tools = host::tool_count();                  // >= 1
let extruders = host::extruder_count();          // >= 1
let on: Option<u32> = host::extruder_for_tool(1); // None if the print does not model tool 1

// Gate anything multi-extruder on the physical count, not on the command stream.
let is_multi_extruder = host::extruder_count() > 1;
```

On `wasm32` these call the `slicer:common/host-services` imports
(`tool-count`, `extruder-count`, `extruder-for-tool`), so the answer is the
host's. On native builds there is no guest boundary, so the host installs the
same answer in a thread-local `ToolTopology` scope:

```rust
use slicer_sdk::host::{with_tool_topology, ToolTopology};

let emitted = host::with_tool_topology(
    ToolTopology { tool_count: 2, extruder_count: 2, filament_map: vec![0, 1] },
    || run_the_module(),
);
```

`with_tool_topology` restores the previous scope on return **and on panic**
(a drop guard), so nested invocations compose. With no scope installed the
defaults are `tool_count = 1`, `extruder_count = 1`, `filament_map = [0]` — the
single-extruder machine — which is what a unit test that never installs a scope
sees. The host installs a scope around every native module invocation, so a
module never has to ask for it.

#### Host Call Performance Contract (Normative)

- Boundary crossings are not free; modules must avoid per-point host calls in hot loops when batch alternatives exist.
- For geometry transforms, aggregate polygon sets and invoke clipping/offset in fewer larger calls.

Recommended budgeting:

- Target host-service call count per module invocation should scale with region count, not vertex count.
- Module benchmarks should report boundary-crossing counts alongside elapsed time.

#### `ConfigView` Accessors

A module sees only the keys its own `[config.schema]` declares. Every accessor
below enforces that whitelist — a key the module does not declare is
indistinguishable from an absent key, and `require_*` fails closed with a
`ConfigReadError` naming the key.

Scalar reads return `None` on a missing key or a different type:

| Accessor | Returns |
|----------|---------|
| `get_bool` / `get_int` / `get_float` / `get_string` | the scalar, or `None` |
| `get_float_list` / `get_string_list` | the whole vector, or `None` |
| `get` | the raw `ConfigValue` |
| `get_abs_value(key, base)` | `percent` / `float_or_percent` resolved against `base` |

`require_bool` / `require_int` / `require_float` / `require_string` /
`require_float_list` / `require_string_list` return `Result<_, ConfigReadError>`
and convert into a fatal `ModuleError`, for keys where absence must abort the
slice rather than fall back silently.

When a module requires the raw magnitude of a percent-typed key, use
`slicer_sdk::config_predicates::required_percent_magnitude(&ConfigView, &str)`.
It returns `Result<f32, ConfigReadError>`: `ConfigValue::Percent(magnitude)`
produces `Ok(magnitude)` without dividing by 100, while a missing or non-percent
key produces `Err(ConfigReadError { expected: "percent", .. })`. Consumption
sites apply their own canonical ratio conversion; this shared read replaces
hand-rolled `ConfigValue` matches.

No read applies a first-element envelope: scalar reads are type-directed, so
a `List` value answers `None` from `get_bool` / `get_int` / `get_float` /
`get_string` / `get_abs_value` (and a `ConfigReadError` from the `require_*`
family), never its element 0, and whole-vector reads (`get_float_list` /
`get_string_list`) are the only path to a vector. List reads reject a
mixed/incorrect element type outright rather than dropping entries — a
truncated vector must not read as the authored one. A vector whose
declared type is scalar is never visible through them: the registry splits such
keys into scalar per-index values before dispatch (`vector_scope`, ADR-0075).
CoStrings list keys are `List` of `String`; numeric lists accept `Int` and
`Float` elements interchangeably, so `1` and `1.0` both read as `1.0`. The
native and WIT legs agree — `HostExecutionContext`'s scalar arms match the
storage variant without consulting an element — so a future change cannot
reintroduce the envelope on one leg only.

Per-tool and per-extruder tiers arrive as child views, built by the host with
the same whitelist as the parent:

```rust
// Values stated for one logical tool / one physical extruder.
for tool in 0..host::tool_count() {
    if let Some(view) = config.for_tool(tool) {
        let density = view.get_float("filament_density");      // None when unauthored
        let diameter = view.require_float("filament_diameter")?;
    }
}

if let Some(view) = config.for_extruder(0) {
    let nozzle = view.get_float("nozzle_diameter");
}
```

`for_tool` / `for_extruder` return `None` for an out-of-range index **or** for
a child view — a tool view cannot walk to an extruder view and back out to
another tool, so the tiers stay one level deep. On both the WASM and native
legs the child views come from the same projection, so the two legs answer
identically. `config.topology()` exposes the `ConfigTopology` the view was
projected from (`tool_count`, `extruder_count`, `filament_map`), which a
`PostPass` module uses because it receives no `LayerSelection`.

#### Config Lookup Complexity

- `ConfigView` lookups are expected to be amortized O(1).
- Modules should cache frequently used keys once per invocation (`density`, `pattern`, etc.) instead of querying repeatedly in inner loops.

### Geometry Helpers

Geometry utilities for module authors live in the `slicer-core` crate (add `slicer-core = { path = "..." }` to `[dependencies]` — already declared by `classic-perimeters`, `rectilinear-infill`, `traditional-support`, `tree-support`, and the live `arachne-perimeters` generator).

```rust
use slicer_core::{segment_path, distribute_points, path_length, seg_len_3d, flow_correction};
use slicer_ir::Point2;

// Subdivide a 2D segment so no piece exceeds `max_len_mm`; endpoints are preserved.
let segments: Vec<Point2> = segment_path(start, end, max_len_mm);

// Distribute exactly `count` evenly-spaced points along a polyline (endpoints kept).
let pts: Vec<Point3WithWidth> = distribute_points(&path.points, count);

// Total arc length of a 3D path in mm.
let len: f32 = path_length(&path.points);

// Euclidean length of a 3D segment given its component deltas.
let len_3d: f32 = seg_len_3d(dx, dy, dz);

// Extrusion volume correction factor for a segment with Z deviation.
let flow: f32 = flow_correction(dx, dy, dz);
```
### `slicer_core::paint_policy::support_eligibility` (packet 120)

Canonical support-eligibility entry point for the `Layer::Support` paint precedence rules (see `docs/01_system_architecture.md` §"Support Stage Paint Precedence"). It replaces the centroid-based paint-classification probe that previously lived in `slicer_sdk::traits::PaintRegionLayerView::paint_policy_for` (`crates/slicer-sdk/src/traits.rs`) — that function is now a thin wrapper that first filters `SliceIR.regions[*]` to the cells whose polygon contains at least one vertex of the caller's `expoly` (the *region-ownership* check, performed via the `region_covers_expoly` contour-vertex probe; a centroid probe is intentionally NOT used here either, because in the L-shape regression fixture the caller's `expoly` IS the L-shape and its vertex-mean centroid falls in the L's notch), then forwards each matching region to this helper for paint classification.

The helper is a **presence check on `segment_annotations` with a region-area floor** — NOT a polygon-intersection between region and a separate annotation polygon. The `SlicedRegion` IR stores paint as per-polygon per-vertex `Some(_)` flags (see `docs/02_ir_schemas.md` §"IR 6 — SliceIR"), not as separate annotation polygons, so the painted area is implicitly the region polygon itself; the area floor (`NON_TRIVIAL_AREA_UNITS_SQ = 200` workspace units², ≈ 2 µm²) is used only to suppress degenerate / empty regions from being classified as enforcer or blocker. Why this fixes the centroid bug: the pre-packet `paint_policy_for` used a centroid probe to *classify paint*, which failed for L-shaped regions whose vertex-mean centroid fell in the L's notch (outside the polygon) — see the `enforcer_works_for_l_shape_with_centroid_outside_polygon` regression test in `crates/slicer-core/tests/paint_policy.rs` (L-shape vertex-mean centroid (4.667, 4.667) mm lies in the notch, outside the polygon; the helper still returns `Enforced`). Signature:

```rust
use slicer_core::paint_policy::{support_eligibility, SupportPaintPolicy};
use slicer_ir::{ExPolygon, PaintSemantic, PaintValue};
use std::collections::HashMap;

pub fn support_eligibility(
    region_polygons: &[ExPolygon],
    segment_annotations: &HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>,
) -> SupportPaintPolicy;
```

Precedence: `Blocked > Enforced > DefaultEligible`. The signature takes the two fields directly (rather than a `SliceRegionView` reference) to keep `slicer-core` independent of `slicer-sdk` and avoid a Cargo cycle. `SupportPaintPolicy` is the canonical three-variant enum declared in `slicer_ir::paint_policy`; it is re-exported at `slicer_core::paint_policy::SupportPaintPolicy` and aliased at `slicer_sdk::traits::SupportPaintPolicy` for call-site compatibility with code that already names the SDK path.

### `ModuleError` Builder

```rust
// Fatal: host aborts the current slice
return Err(ModuleError::fatal(code, "message"));

// Non-fatal: host logs and continues with unmodified IR for this layer
return Err(ModuleError::non_fatal(code, "message"));

// Convenience — non-fatal from a string error
.map_err(ModuleError::from_str)?
```

**`PaintValue::Custom` cannot be emitted.** Putting one in a variant chain
(`begin_region`, a `RegionKey`, a seam-plan or support-plan entry) or in
`WallFeatureFlags::custom` fails the stage with a fatal `ModuleError` code 12,
for WASM and native modules alike; the builder call itself still returns `Ok`.
A `begin_region` chain that no emitted item uses is not an error, and a failing
`Layer::Support` module reports its own error instead.
Two `RegionKey` uses are exceptions and raise no error. A finalization
`RegionKey` is not checked: the finalization WIT `region-key` has no
`variant-chain` field, so the WASM glue silently drops the whole chain, while
the native builder keeps it. The retired Tier-2 `SlicePostprocessBuilder`
segment-annotation path is gone with `Layer::SlicePostProcess`; the whole-print
`SlicePostProcessOutput` carries only polygons, the un-compensated footprint
and path-Z updates.
See `docs/02_ir_schemas.md` § "`PaintValue::Custom` on module outputs".

**A colliding `Custom` paint-semantic name fails with code 14.** A `Custom`
paint-semantic name that collides with a built-in registry key is rejected on
both boundary legs: the generated WIT→IR converters route every `Custom`
through `PaintSemantic::custom`, and the WASM glue propagates the rejection as
a fatal `ModuleError` code 14
(`slicer_sdk::paint_wire::COLLIDING_CUSTOM_SEMANTIC_CODE`, projected by
`slicer_sdk::paint_wire::custom_semantic_error` and carried field-wise by each
world's `__slicer_error_out` shim; the preparation-input world reports the
same rejection as `PreparationInputError::InvalidInput`), while the host-side
guest→host converter `marshal::leaf::convert_paint_semantic` returns an `Err`
naming the collision. A community name still crosses unchanged on every path.
The collision rule and the registry it protects are normative in
`02_ir_schemas.md` § "PaintSemantic key registry (Normative)".

### Slice-run and finalization error surfaces (Normative — Packet 09)

Two error types a module author meets beyond `ModuleError` gained
machine-readable classes in packet 09; both keep their operator-facing
message text unchanged.

**`slicer_runtime::SliceRunError`** is the error `run_slice` returns when a
stage failure reaches the top of a slice. It carries a private
`kind: SliceRunErrorKind` plus the message, exposed through `kind()` and
`message()`; `Display` still prints exactly the message. `SliceRunErrorKind`
classifies the failure into `ModelIngestion`, `ConfigIngestion`,
`ConfigResolution`, `ModuleLoading`, `PlanAssembly`, `Execution`,
`VisualCapture`, or `Internal` (the class is genuinely lost at an
error-collapse boundary, e.g. a `PipelineError` flattened to its string).
Per-class constructors (`SliceRunError::config_resolution(..)`,
`::module_loading(..)`, …) let each construction site name the class it
knows; `From<String>`/`From<&str>` map to `Internal`.

**`FinalizationOutputBuilder::apply_to`** returns
`Result<(), FinalizationApplyError>` instead of `Result<(), String>`.
`FinalizationApplyError` is a typed enum whose `Display` reproduces the
wording the untyped string errors returned, so no operator-visible text
moves; the batch stays atomic (the layer vector is unchanged after any
error). Variants grouped by op:

- `ModifyEntity` arms: `EntityNotFound { layer, entity_id }`,
  `PointCountMismatch { layer, entity_id, expected, actual }` (ADR-0052:
  `factors.len()` MUST equal the point count), `EmptyPathPoints`,
  `UnclosedLoop`, `LockedEntityGeometry { entity_id }`,
  `ContouredGeometryChanged { layer, entity_id }` (ADR-0081: a
  `SetContouredPathPoints` edit left the original XY polyline).
- `SortLayer`: `LockedEntityBlockViolation { tag }` (ADR-0062: locked blocks
  stay contiguous and ordered).
- `InsertSynthLayer`: `SyntheticLayerOutOfBounds { index, layer_count }`.
- `InsertEntityAt` / `SetEntityOrder` arms: `LayerNotFound { layer, op }`
  (the `ApplyOp` carries which arm's spelling the message uses),
  `PositionOutOfBounds { layer, position, entity_count }`,
  `PermutationLengthMismatch { expected, actual }`,
  `PermutationIndexOutOfRange { index, entity_count }`,
  `PermutationDuplicateIndex { index }`.
- Annotation merge and order-lock remap (errors `apply_to` propagates without
  formatting itself): `AnnotationUnknownLayer { layer_index }` and
  `OrderLockRemap(String)` (the message is held verbatim because
  `remap_order_locks_to_global` owns tag validity).

The five record-time signatures under §"Finalization Mutation API
(`PostPass::LayerFinalization`)" (`push_entity_with_priority`,
`modify_entity`, `sort_layer_by`, `insert_synthetic_layer_after`,
`push_entity_to_layer`) keep `Result<(), String>` — only `apply_to` changed.

## PerimeterOutputBuilder failure modes

The `PerimeterOutputBuilder` (see `crates/slicer-sdk/src/builders.rs`) is the
output sink for `Layer::Perimeters` and `Layer::PerimetersPostProcess` modules.
Every write method returns `Result<(), String>`. Module authors **MUST**
propagate these errors via `?` — silently ignoring a failed write produces an
incomplete perimeter IR that the host will reject at commit time.

| Failure mode | Condition | Error |
|---|---|---|
| Collection at capacity | A push exceeds a per-collection limit set via `with_capacity` | `"builder at capacity: <collection> (limit=N)"` |

`set_infill_areas` is per-call accumulation (append, not replace): a
perimeters guest that calls it once per region keeps every region's infill
areas. The builder performs no structural validation of empty wall loops or
`set_infill_areas` call counts — those are host-side commit-time checks (see
"Contract violation" below).

### Capacity limit

The builder supports optional per-collection capacity limits via
`PerimeterOutputBuilder::with_capacity(max_wall_loops, max_infill_areas,
max_seam_candidates, max_rotated_wall_loops)`. When a push exceeds its limit
the method returns `Err("builder at capacity: <collection> (limit=N)")`.
The default constructor `PerimeterOutputBuilder::new()` sets no limits
(unbounded).

### `SupportOutputBuilder` capacity limit (Normative — Packet 09)

`SupportOutputBuilder` supports the same lever via
`SupportOutputBuilder::with_capacity(max_support_paths, max_interface_paths,
max_raft_paths)`; `SupportOutputBuilder::new()` sets no limits (unbounded),
so existing support-output behaviour is unchanged. All four pushes check
their limit before pushing:

| Push | Limited collection | Error at capacity |
|---|---|---|
| `push_support_path` | `support_paths` | `"builder at capacity: support_paths (limit=N)"` |
| `push_interface_path` | `interface_paths` | `"builder at capacity: interface_paths (limit=N)"` |
| `push_base_interface_path` | `interface_paths` (shared with `push_interface_path`) | `"builder at capacity: interface_paths (limit=N)"` |
| `push_raft_path` | `raft_paths` | `"builder at capacity: raft_paths (limit=N)"` |

`push_base_interface_path` pushes into the same `interface_paths` /
`interface_path_origins` vectors as `push_interface_path`, so
`max_interface_paths` bounds both — a limit enforced on only one of them
would be a one-call bypass. A module that encounters a capacity error
**MUST** return it as a fatal `ModuleError`, never discard it:
`support-surface-ironing`'s `run_support_postprocess` propagates via
`output.push_support_path(path).map_err(|message| ModuleError::fatal(2, message))?;`
(pre-packet-09 it bound `let _ = …` and silently dropped every rejected
path). The contract test
`crates/slicer-runtime/tests/contract/support_builder_capacity_error_tdd.rs`
pins both the fatal propagation and the shared-collection limit.

Modules that encounter a capacity error **MUST** return it as a
`ModuleError` — typically via `map_err(|e| ModuleError::fatal(code, e))?`:

```rust
output.push_wall_loop(wall.clone())
    .map_err(|e| ModuleError::fatal(1, e))?;
```

### Contract violation

The host validates structural invariants at commit time (feature-flag
cardinality, NaN rejection, seam-candidate validity — see
`docs/03_wit_and_manifest.md`). A module that emits structurally invalid
data will receive a host-side rejection, not a builder-side error.
Builders are a first line of defence for capacity; the host is the
second line for structural correctness.

### Result propagation expectation

Full `run_perimeters` signature (`crates/slicer-sdk/src/traits.rs::LayerModule`):
`run_perimeters(&self, layer_index: u32, regions: &[SliceRegionView], paint: &PaintRegionLayerView, output: &mut PerimeterOutputBuilder, config: &ConfigView) -> Result<(), ModuleError>`.

The `run_perimeters` and `run_wall_postprocess` trait methods return
`Result<(), ModuleError>`. Every builder write that returns `Result` must
be propagated. The TDD contract test
`crates/slicer-runtime/tests/contract/perimeter_builder_capacity_error_tdd.rs`
asserts that a capacity-rejecting builder causes the module to return
`Err(ModuleError)` whose message contains `"builder at capacity"` — not
silently `Ok(())`.

### Seam-candidate generation convention (packet 108)

Perimeter-generation modules (`classic-perimeters` and `arachne-perimeters`) emit
`seam_candidates` for the outer wall only, via
`slicer_core::perimeter_utils::generate_sharp_corner_seam_candidates(contour,
z, angle_threshold_deg)`. A vertex becomes a candidate only when its absolute
turn angle (deviation from a straight pass-through) clears
`angle_threshold_deg` — the per-invocation config key
`seam_candidate_angle_threshold_deg` (default **30.0** degrees). This filters
dense runs of near-collinear tessellation points down to one candidate per
genuine corner (see `crates/slicer-core/tests/sharp_corner_seam_threshold_tdd.rs`).
If no vertex clears the threshold (e.g. a low-curvature MMU bisector-fragment
perimeter), the function falls back to a single candidate at the sharpest-turn
vertex so the result is never empty for a non-degenerate contour — OrcaSlicer
has no binary candidacy cutoff, so the sharpest corner always competes.
The deprecated `generate_seam_candidates` (no threshold — every non-collinear
vertex qualifies) is kept only for callers that have not migrated.

**Paint-seam consumption.** Before candidates are pushed to the builder, the
perimeter module consumes painted `PaintSemantic::Custom("seam_enforcer")` /
`Custom("seam_blocker")` segment annotations via
`slicer_core::perimeter_utils::apply_seam_paint_bias(candidates,
enforcer_polys, blocker_polys)`:

- `seam_blocker` **excludes** — any candidate whose position falls inside a
  blocker polygon is removed from the list entirely (hard filter, matching
  OrcaSlicer's `Blocked` top-priority discriminator).
- `seam_enforcer` applies a **bias** — any surviving candidate inside an
  enforcer polygon has its `score` multiplied by `0.1`. `seam-placer`'s
  `SeamMode::Nearest` selects the candidate with the *minimum*
  `effective_score` (`Iterator::min_by`), and perimeter-emitted candidates
  always carry `SeamReason::Aligned` (zero reason-bonus), so shrinking the
  score makes an enforced candidate strictly more likely to win, even against
  an unpainted candidate with a numerically higher geometric score.

**Two consumers, and which one decides.** The same two semantics are consumed
independently by the seam-planning prepass (`seam-planner-default`), whose
`region_candidates` classifies each region *contour* vertex through
`candidate_paint_classification`, drops `Blocked` vertices outright, and ranks
`Enforced` above `Neutral`; `choose_region_candidate` then restricts to the
top score before dispatching on the planning mode, so an enforcer is never
overridden by a geometric preference. Which consumer actually determines the
seam depends on `seam_position`: under the default `aligned` (and `aligned_back`),
`seam-placer` takes the planner's injected `resolved_seam` and only falls back
to the perimeter-emitted `seam_candidates` when it is absent — so on default
settings the **planner** decides and the perimeter bias merely shapes the
fallback. Under `nearest`/`rear`/`random` the perimeter candidates decide.
Both paths must therefore stay wired; wiring only the perimeter side leaves
seam paint with no effect on a default slice.

Both consumers read the annotations at **contour-vertex resolution only**:
the planner emits one candidate per contour vertex, and `seam_paint_boxes`
builds one box per painted vertex. A stroke falling strictly between two
vertices affects neither. Hole vertices carry no annotation slots (the index
contract covers `polygons[p].contour.points` only) and always classify
`Neutral`.

`slicer_core` cannot depend on `slicer-sdk` (where `PaintRegionLayerView`
lives), so `apply_seam_paint_bias` is data-driven: it takes plain
`&[ExPolygon]` slices. The callers (`classic-perimeters` and
`arachne-perimeters`) are responsible for extracting
`enforcer_polys`/`blocker_polys` from `SliceRegionView::segment_annotations()`
— per painted outer-wall vertex, a small 1&nbsp;mm half-size square
`ExPolygon` centered on that vertex (see the promoted
`slicer_core::perimeter_utils::seam_paint_boxes` and the private
`seam_paint_box` helper and the corresponding arachne consumer). The producer is
`seam_annotations::stamp_seam_paint_annotations` in the paint-segmentation
prepass. Index alignment
against the original region contour is valid for outer walls specifically
because outer-wall vertex ordering/count is preserved from the source
contour (see the `build_wall_flags` doc comment on the same "outer walls
always use index-based lookup" guarantee).

**Orca-parity note.** OrcaSlicer treats enforcer/blocker as a hard
top-priority discriminator (`Enforced > Neutral > Blocked`, checked before
all geometric scoring) with a `central_enforcer` anchor preference; there
is no soft bias. Packet 179 aligned this port with canonical semantics: the
seam comparator implements the `EnforcedBlockedSeamPoint` priority ordering
(`Blocked < Neutral < Enforced`, `comparator.rs`), so painted enforcers and
blockers are prioritized before any geometric scoring, and `central_enforcer`
vertices are preferred as anchors within an enforced span. Seam-planning
consumes the per-segment paint annotations (`segment_annotations()`), so the
enforcer/blocker distinction is honoured by the planner rather than by a
`seam-placer`-side score bias; the retired `0.1x` soft-bias deviation no
longer applies. Note that `seam-placer`'s own candidate selection in
`SeamMode::Nearest` still uses the minimum-`effective_score` rule
(`Iterator::min_by`), and the `0.1x` factor documented in `slicer_core::perimeter_utils::apply_seam_paint_bias` is the perimeter-side *emission* bias — it is applied by `classic-perimeters` before the builder push, not by the placer.

### Continuous wall projection and degraded fallback (packet 180)

`seam-placer`'s `run_wall_postprocess` applies two orthogonal protections
on top of the seam-candidate convention above:

**Continuous projection** — when the planner's projected target does not
coincide with an existing wall-loop vertex, `seam-placer` projects the
target onto the nearest point of the final wall segment via
`project_onto_wall_segment` (in
`modules/core-modules/seam-placer/src/lib.rs`), inserts a new point at
parameter `t ∈ (0, 1)`, interpolates `feature_flags` and
`width_profile.widths` linearly from the segment endpoints, and re-closes
the loop. The parallel cardinality invariant
(`feature_flags.len() == path.points.len() == width_profile.widths.len()`)
is preserved after insertion. This applies to the `aligned` mode only;
`nearest` / `rear` / `random` modes keep their existing vertex-based
selection and are not modified.

**Degraded fallback via non-fatal `ModuleError`** — when no `SeamPlanIR`
entry matches an active region in aligned mode, the module returns
`Err(ModuleError::non_fatal(6, "missing seam plan entry (layer, object,
region_id, variant_chain=...)"))` naming the region's full identity —
`global_layer_index`, `object_id`, `region_id`, and its actual
`variant_chain` — applies the canonical local-candidate
selection as a fallback, preserves all wall loops, and the slice continues
with degraded status. `PerimeterRegionView`/perimeter-region identity
includes `variant_chain` (packet 178): the seam-planning input preserves the
full `RegionKey` — `global_layer_index`, `object_id`, `region_id`, and
`variant_chain` — and missing-plan diagnostics use the complete matching
`RegionKey` (`resolve_seam_for_perimeter_region` in
`crates/slicer-wasm-host/src/dispatch.rs`). The lookup is exact-identity
only: a painted variant without its own entry degrades rather than receiving
the seam chosen for the chain-less base region.
A degenerate empty wall loop (no points) emits
`Err(ModuleError::non_fatal(7, "degenerate empty wall loop (no points) at
wall_index=N"))` without panicking, and the empty loop is preserved in the
output. The contract is enforced by:

- `modules/core-modules/seam-placer/tests/seam_continuous_projection_tdd.rs`
  (continuous projection, vertex-target, empty-loop, no-walls cases)
- `modules/core-modules/seam-placer/tests/seam_degraded_fallback_tdd.rs`
  (missing plan, non-fatal channel, walls preserved, local-candidate
  fallback)
- `crates/slicer-runtime/tests/e2e/scenario_traces_tdd.rs::seam_aligned_default_e2e`
  (multi-region aligned default + 0.05 mm final-placement tolerance)

**Wall-preservation invariant.** Every region's walls must reach the
output regardless of seam state, missing plan, or degenerate geometry. No
path in this contract may drop, skip, or fail to emit a region's wall
loop. The default `seam_position` is `"aligned"` in both `seam-placer.toml`
and `seam-planner-default.toml` (matching OrcaSlicer's `spAligned`); see
`docs/adr/0046-aligned-seam-in-seam-planning-prepass.md` amendment
recorded in the amendment to `docs/adr/0046-aligned-seam-in-seam-planning-prepass.md`. The
default applies to both manifests simultaneously; a mismatch is a bug.

**T-082 audit — seam-placer's tolerance for sparse/empty candidate lists.**
`seam-placer`'s `run_wall_postprocess` was already robust to a region with
zero seam candidates and no `resolved_seam`: it silently emits the wall loop
unrotated (no `set_resolved_seam` call) rather than panicking or erroring.
This matters beyond paint — a region with only weak/collinear corners under
the 30° threshold (e.g. a densely-tessellated round cross-section) can
legitimately produce zero candidates, and non-planar-shell regions
(`LoopType::NonPlanarShell`, `emit_nonplanar_shells`) never push seam
candidates by design. The audit found no bug in that general path; it stays
a no-op. Packet 108 (AC-N2) originally made this a hard error
(`Err(ModuleError::fatal(6, ..))`) when a `seam_blocker` paint region excluded
every corner candidate. **P109 corrected that, superseding packet 108's
fatal-on-empty behavior:** for a region with
**standard** (non non-planar-shell) wall loops, an empty `seam_candidates` list
**and** no `resolved_seam`, seam-placer now degrades **gracefully** — it emits
the region's walls pristine and leaves `resolved_seam` unset — rather than
aborting the layer. This honours the wall-preservation invariant (dropping or
failing a region's walls corrupts the `(object_id, region_id)` pairing in
`layer_executor::apply` for multi-region prints; the legacy
`commit_layer_outputs` name in earlier revisions of this text refers to the
same commit path, renamed per ADR-0020), matches OrcaSlicer's non-abort
behaviour, and is redundant-safe because the upstream sharpest-vertex fallback
in `slicer_core` normally guarantees a candidate exists. The module-local
`SeamPlacerError` type that carried the old fatal message was removed with the
fatal path.

**T-083 — `seam-planner-default` (PrePass) independence.** Per
`modules/core-modules/seam-planner-default/seam-planner-default.toml`, this
module implements `PrePass::SeamPlanning` (`run_seam_planning`), a
mesh-level, once-per-object stage that runs before per-layer slicing,
reading `MeshIR`/`SurfaceClassificationIR`/`LayerPlanIR` and writing
`SeamPlanIR` per its manifest's `[ir-access]` table. It
classifies exactly `PaintSemantic::Custom("seam_enforcer")` and
`PaintSemantic::Custom("seam_blocker")` via `paint_annotation_type`, while
remaining independent of per-layer outer-wall candidate generation this
section describes (`classic-perimeters` + `seam-placer`). The two seam
mechanisms — PrePass planning and per-layer candidate/placement — operate
independently. Since packet 179, the
planner's independence is scoped to *placement mechanics*: seam-planning
consumes the per-segment paint annotations (enforcer/blocker/central
enforcer) carried on the region, and the per-layer candidate build applies
them through the `EnforcedBlockedSeamPoint` priority ordering. Seam-planning
overhang and embedding scores use the resolved outer-wall scoring width for
the active region (packet 179); they must not assume a fixed 0.4 mm width.

### Module State Lifecycle (Normative)

`from_config` constructs one module value per stage call (per layer, per stage).
No state is retained across calls. Per-print state lives in the prepass tier +
Blackboard (ADR-0029).

The SDK retains neither module values nor prepared plans between calls; prepared-plan storage is host-owned.

## Prepared-plan transport and native facade

Row 03 adds opaque prepared-plan transport without retaining module instances
or changing ordinary per-call reconstruction. In `crates/slicer-sdk/src/preparation.rs`,
the additive non-WASM constructors adapt native host capabilities:

- `PrintPreparationInput::from_host_reader` accepts an `Arc` reader callback
  taking `(offset, max_bytes)` and returning bytes or `PreparationTransportError`.
- `PreparedPlanOutput::from_host_writer` accepts an `Arc` writer callback
  taking a name and complete byte slice, returning success or a transport error.
- `PreparedPlanView::from_host_view` wraps an
  `Arc<dyn PreparedPlanRead + Send + Sync>`; resource validity remains the
  host's responsibility.

The read traits in the same SDK file are `PreparedPlanRead`, with
`check_ready` and `open`, and `PreparedPieceRead`, with `len`, `is_empty`, and
bounded `read(offset, max_bytes)`. `open` returns an optional
`Arc<dyn PreparedPieceRead + Send + Sync>` without interpreting the bytes.
`PreparedPlanView::require(name)` converts optional absence to fatal
`ModuleError` code `57401`, with message
`required preparation piece missing: <name>`. It does not decode payloads;
module-owned decoders retain their own errors (for example, the transport
fixture's malformed-payload code `57403`).

`with_prepared_plan_view(view, call)` binds a native host read facade for one
synchronous call. It delegates to the existing scope guard, restoring any
previous thread-local binding on both return and unwind, including nested
calls; call-scoped wrappers cannot keep the expired scope alive. The
pre-existing `with_prepared_plan` signature is unchanged:
`with_prepared_plan<R>(current: impl Fn() -> Result<PreparedPlanCallbacks, PreparationError> + 'static, body: impl FnOnce() -> R) -> R`.

Host adapters freeze the selected artifact and its declaration rather than a
live module: `freeze_native` (`crates/slicer-wasm-host/src/preparation_native.rs`)
keeps the prepared/ordinary native entry pairing, while `freeze_wasm`
(`crates/slicer-wasm-host/src/preparation.rs`) validates the selected
component's capability and ordinary stage. `FrozenPreparationBinding::with_native_plan`
(`crates/slicer-wasm-host/src/preparation_native.rs`) supplies the paired ordinary
entry under a fresh owner-bound read scope; `FrozenPreparationBinding::with_wasm_plan`
(`crates/slicer-wasm-host/src/preparation.rs`) supplies the frozen component
and a fresh call-local store. Both check owner authority and hold active-call
guards. These are explicit mechanisms only, not scheduling or module selection.

Transport errors map one-to-one between schema `PreparationTransportError`,
SDK `PreparationError` (`crates/slicer-sdk/src/preparation.rs`), and the WIT
variants via `boundary` (`crates/slicer-wasm-host/src/preparation_host.rs`):

| Rust variant | WIT variant |
|---|---|
| `NotReady` | `not-ready` |
| `InvalidName` | `invalid-name` |
| `DuplicateName` | `duplicate-name` |
| `PoisonedOutput` | `poisoned-output` |
| `RangeError` | `range-error` |
| `ArithmeticOverflow` | `arithmetic-overflow` |
| `AccessDenied` | `access-denied` |

Row 03 does not supply row-04 typed input projections, row-05 scheduling,
cancellation or release orchestration, or row-06 diagnostic geometry.

### Prepared plan lifetime (Normative — TASK-574 row 5)

Ordinary `from_config` reconstruction remains per call: preparation does not
retain a module value between Layer invocations. Each ordinary native or
component call receives fresh owner-bound view/resource adapters over the
same immutable print-private plan. Call scopes expire on return or unwind;
the host retains storage until all active calls and the applicable anchored
host closure finish, then disposes it.
The public SDK `dispose_prepared_plan` entry delegates through a callback bound to the runtime's `PrintPreparationScope::dispose`, returning typed `PreparationFailure::Busy` during an active call without waiting, retrying, or forcing revocation, then succeeding after the runtime caller joins.

Reads are cursorless: each request supplies its own offset and bound.
Concurrent immutable reads do not share cursor state and remain subject to
the module's existing parallel-safety limits; preparation grants no new
permission for parallel execution.

Ready-empty is ready, not an unready plan. `PreparedPlanView::open` may return
`None` for an optional missing piece; `PreparedPlanView::require` converts a
missing required piece to the module's fatal `ModuleError` code `57401`.
A present malformed piece is not absence: its module-owned decoder returns
its own error. Modules own all plan-payload decoding; the host transports
opaque bytes and never decodes their format.

### Preparation capability pilot authoring

**PILOT evidence only — not production availability.** This controlled-fixture
opt-in preserves the single-stage-per-impl constraint and ordinary per-Layer
`from_config` reconstruction; it does not retain a live module between calls
or activate production preparation.

Implement the required
`LayerPreparation::prepare_print(input: &PrintPreparationInput, output: &mut PreparedPlanOutput) -> Result<(), ModuleError>`
(`crates/slicer-sdk/src/preparation.rs`), which has no default body and no
print-wide constructor configuration. Apply `#[slicer_module(preparation)]`
to the single ordinary `impl LayerModule for T`; plain `#[slicer_module]`
is unchanged. Omitting `prepare_print` while opting in fails compilation,
as proved by the pilot compile matrix's negative case.

The `PrintPreparationInput`, `PreparedPlanOutput`, `PreparedPlanView`, and
`PreparedPiece` wrappers (`crates/slicer-sdk/src/preparation.rs`) expose the
pilot transport. `PreparedPlanView::current()` yields a fresh call-local read
facade; `with_prepared_plan` (`crates/slicer-sdk/src/preparation.rs`) provides
an unwind-safe, thread-local scoped binding restored on return and unwind.
The macro generates `T::__slicer_prepared_native_entry() -> NativePreparedStageEntry`
on non-WASM targets and `T::__SLICER_PREPARATION_SCHEMA: PreparationExportSchema`
(`crates/slicer-macros/src/lib.rs`), while preserving ordinary reconstruction
per Layer call.

`prepare-print`'s implicit empty-configuration check is provisional: a driver
that never calls `configure-preparation` gets the empty-config verdict recorded
as an implicit default. `PreparationConfiguration::configure` prevents that
provisional implicit verdict from leaking to an explicit `configure-preparation`
call: it runs its own attempt and latches the result as the authoritative
explicit verdict. Once an explicit verdict is latched, it is reused for
subsequent `configure-preparation` and `prepare-print` calls on that instance
(`slicer_sdk::preparation::PreparationConfiguration`, packet 15).

Two real authoring fixtures are registered for guest discovery:

- `crates/slicer-wasm-host/test-guests/preparation-pilot-infill`: module-owned
  numeric codec, publishing `numbers` and an empty `π`, then emitting
  two-point sparse-infill paths.
- `crates/slicer-wasm-host/test-guests/preparation-pilot-path`: module-owned
  text codec, interpreting `alpha|beta` as comments `alpha` and `beta`.

These guest crates are native dev-dependencies of `slicer-wasm-host` and root
workspace members: they **must not** declare a `[workspace]` sentinel. A
sentinel combined with a member path dependency causes the "multiple workspace
roots" manifest error. Non-dev-dependency guests keep their sentinel.

Executed evidence: `cargo test -p slicer-wasm-host --test contract preparation_pilot_`
passed 9 tests in `preparation_capability_pilot_tdd`
(`crates/slicer-wasm-host/tests/contract/preparation_capability_pilot_tdd.rs`).
Within that module's `preparation_pilot_stage_surface`, the observed stage
set exactly equalled the 9 runtime-derived Layer rows; 18 plain/prepared
scratch crates compiled across native and componentized WASM, covering
36 configurations, with the missing-method opt-in rejected. Fresh-instance
WASM and native consumers, isolation, publication failures, bounded ranges,
and ordinary-guest compatibility were also covered. The scoped store's
release after consumer unwinding was proved with weak references.

**Scope boundary:** this is controlled-fixture evidence only. Row 03 still
owns production declaration parsing/validation and normalized host storage
(test-local staging and `read-fixture` are not its production API). Row 04
owns typed whole-print input projections; row 05 owns scheduling, selection,
override, and cancellation lifecycle activation; row 06 owns diagnostic/visual
projections. None is marked complete here. No lightning algorithm, migration,
or parity claim is made. Allocator/process overhead and process peak memory
are **UNMEASURED**; observed durations are evidence, not a bound, and no
latency acceptance threshold is claimed.

### Optional preparation projection sink (Normative)

`PreparedPlanOutput::projection()` is the only acquisition point for the
optional diagnostic sink:

```rust
pub fn projection(
    &self,
) -> Result<Option<PreparationProjectionOutput>, PreparationProjectionError>
```

Sink presence is ordinary data returned by the existing host-provided
`prepared-plan-output` resource, never an optional WIT export: no guest exports
a projection interface, no manifest key enables one, and the `prepare` export
signature is unchanged. When the invocation requested no diagnostic views, the
method returns `Ok(None)`; it allocates no diagnostic collections, creates no
staging, and leaves `PreparationDiagnosticAccounting` at zero. A module may call
`projection()` unconditionally and still publish only opaque pieces.

The SDK types live in `crates/slicer-sdk/src/preparation_visual.rs` and are
re-exported from `slicer_sdk::preparation`:

- `PreparationProjectionScene { scene_id: String, view: String, classes:
  Vec<String>, primitives: Vec<PreparationProjectionPrimitive> }` is one
  completed whole-print diagnostic view.
- `PreparationProjectionPrimitive { id: String, global_layer_index: u32,
  class: String, label: Option<String>, geometry:
  PreparationProjectionGeometry }` is one labeled primitive on a committed
  global schedule layer.
- `PreparationProjectionGeometry::{Point(Point2), Polyline(Vec<Point2>),
  Polygon { polygon: ExPolygon, filled: bool }}` is typed XY geometry in exact
  integer units (1 unit = 100 nm); `Point2`/`ExPolygon` are `slicer_ir`
  geometry, never private algorithm plan types.
- `PreparationProjectionWrite: Send + Sync` is the host-owned writer trait:
  `requested_views(&self) -> Result<Vec<String>, PreparationProjectionError>`
  and `publish(&self, scene: &PreparationProjectionScene) ->
  Result<(), PreparationProjectionError>`.
- `PreparationProjectionOutput` is the private-field, call-local facade with the
  same two methods. Native hosts adapt a writer through
  `PreparationProjectionOutput::from_host_writer(Arc<dyn
  PreparationProjectionWrite + Send + Sync>)`; the WASM path uses
  `from_callbacks`, which retains no raw resource index.
- `PreparationProjectionError` is re-exported from `slicer_sdk::preparation`; it
  is defined in `crates/slicer-schema/src/preparation.rs` with variants
  `AccessDenied`, `NotRequested`, `UndeclaredView`, `DuplicateScene`,
  `MissingScene`, `InvalidReference`, `InvalidShape`, `InvalidCoordinate`,
  `ArithmeticOverflow`, and `PoisonedOutput`.

`requested_views()` returns the exact requested view names, preserving UTF-8
identities and order; it never substitutes an empty-success fallback. It returns
`NotRequested` when no projection was requested for the invocation,
`AccessDenied` when the sink is foreign, disposed, or used outside its owning
call, and `PoisonedOutput` after an earlier rejection. `publish()` returns
`UndeclaredView` for a view not declared by the owner, `NotRequested` for a
declared view not requested this run, `DuplicateScene` for a second scene for
the same view, `InvalidReference` for empty/duplicate identities or unknown
class/layer references, `InvalidShape`/`InvalidCoordinate` for invalid geometry,
and `ArithmeticOverflow` for checked staging overflow. `MissingScene` is raised
by the host at transaction finish, not by `publish()`: a requested view with no
scene still fails publication, including when the module never called
`projection()`. None of these errors use the opaque-plan `PreparationError`
transport domain.

A rejected `publish()` or `requested_views()` is sticky. The host records the
first `PreparationProjectionError` in the preparation transaction and poisons
the output; catching the typed error cannot clear it. Later calls through the
same sink return `PoisonedOutput`, and `finish` rejects the invocation even if
the module later publishes a valid scene. `AccessDenied` for a foreign owner is
checked before the transaction is touched and does not poison that owner's
output. An original module `ModuleError` or trap remains the reported failure
when it occurs alongside a caught sink poison.

The host validates and commits the typed DTO. It never decodes the private plan
payload: `PreparedPlanOutput::put` transports opaque module-owned bytes, and
`requested_views()`/`publish()` carry only diagnostic identity and geometry.
Module-owned payload codecs remain module-owned; see "Prepared plan lifetime".

A minimal authoring shape:

```rust
use slicer_ir::{ExPolygon, Point2, Polygon};
use slicer_sdk::error::ModuleError;
use slicer_sdk::preparation::{
    LayerPreparation, PreparationProjectionError, PreparationProjectionGeometry,
    PreparationProjectionPrimitive, PreparationProjectionScene, PreparedPlanOutput,
    PrintPreparationInput,
};

fn projection_error(error: PreparationProjectionError) -> ModuleError {
    ModuleError::fatal(57504, format!("preparation projection: {error:?}"))
}

impl LayerPreparation for MyModule {
    fn prepare_print(
        _input: &PrintPreparationInput,
        output: &mut PreparedPlanOutput,
    ) -> Result<(), ModuleError> {
        output.put("plan", b"module-owned-plan-bytes")?;

        if let Some(sink) = output.projection().map_err(projection_error)? {
            let requested = sink.requested_views().map_err(projection_error)?;
            if requested.iter().any(|view| view == "xy") {
                let scene = PreparationProjectionScene {
                    scene_id: "final".into(),
                    view: "xy".into(),
                    classes: vec!["domains".into()],
                    primitives: vec![PreparationProjectionPrimitive {
                        id: "domain_a".into(),
                        // Must name an index in the committed layer schedule.
                        global_layer_index: 0,
                        class: "domains".into(),
                        label: Some("domain".into()),
                        geometry: PreparationProjectionGeometry::Polygon {
                            polygon: ExPolygon {
                                contour: Polygon {
                                    points: vec![
                                        Point2 { x: 0, y: 0 },
                                        Point2 { x: 40_000, y: 0 },
                                        Point2 { x: 40_000, y: 40_000 },
                                        Point2 { x: 0, y: 40_000 },
                                    ],
                                },
                                holes: vec![],
                            },
                            filled: true,
                        },
                    }],
                };
                sink.publish(&scene).map_err(projection_error)?;
            }
        }
        Ok(())
    }
}
```

### Stable Entity IDs (packet 39)

Each `PrintEntity` and `TravelMove` carries a `u64 entity_id` populated at construction by a per-layer `LayerEntityIdGen`. Module producers (perimeter, infill, support modules) receive the generator via the per-layer context and call `id_gen.next()` once per entity. Finalization receives fresh IDs from the host at insert time. Travel anchors reference entities by `entity_id`, not positional index, so finalization mutations cannot invalidate them. See `docs/02_ir_schemas.md` IR 10 "Stable entity IDs" for the full contract.

---

### Lightning prepared module consumption

The legacy path is retired.
The selected `com.core.lightning-infill` artifact plans during `prepare_print` from typed committed
regions, region configs, and layer plan, publishing one module-private `lightning-layer-{global_layer_index}` piece per schedule layer.
Ordinary `Layer::Infill` consumers require and decode their own layer's piece through the module's own decoder;
they no longer use the deleted `lightning_tree_segments_for`/`with_lightning_tree_ir` SDK accessors.
`slicer_integrated_modules::prepared_native_entries()` returns the module's generated
`NativePreparedStageEntry`/`PreparationExportSchema` pair for AC-2's native arm.
The advanced, default-`none` `prepared_plan_diagnostic` key accepts `none`, `missing_piece`,
`malformed_piece`, `unsupported_version`, and `empty_plan`.
It is a diagnostic publication mode applied only after planning and never reaches the kernel.
The plan remains module-private `KernelPlan`/`PlanEntry`, never public IR.
This records behavioural equivalence to the pre-migration producer: ownership moves with no intended output change,
not a canonical-parity claim; the recorded Gate A/B outcomes remain unchanged.

## Preparation read context and selected sources

`slicer_sdk::preparation::PreparationTargetSource` preserves these source tags:
- `Model { key, members }`, using `PreparationRegionKey` identities.
- `SupportCarrier { entry_index, object_id, region_id, variant_chain, family, demand_ids, body_ids, provenance, anchor_layer_index }`.
- `Raft { global_layer_index }`.
- `AnchoredStage { anchor_layer_index }`.

`PreparationSelectedTarget` carries `global_layer_index`, `stage_id`, `invoke`,
the source, filtered `config`, `held_claims`, `authored_coloring`, and
`resolved_role_tool: Option<u32>`. Sources describe eligible input contexts, never
predicted Layer, perimeter, or support output. Whole-print read context remains
separate from selected-target context; carrier `entry_index` is never renumbered.
`PreparationPaintValue`, `PreparationVariantChain`, and `PreparationRegionKey`
(`crates/slicer-sdk/src/preparation_input.rs`) preserve lossless identities.
The four bidirectional `From<&…>` implementations convert `PreparationPaintValue`
and `PreparationRegionKey` to/from their `slicer_ir` counterparts, including
variant chains: `Custom` strings remain byte-exact and scalar signed-zero bits
retain their identity. Ordinary shared WIT is unchanged.
Support-plan entry `variant_chain` is projected losslessly from native
`SupportPlanEntry::variant_chain`.

The 15 `PrintPreparationInput` reads (`crates/slicer-sdk/src/preparation.rs`)
all take `&self`; signatures below abbreviate only `PreparationInputError` as `E`:

| Method and arguments | Return type |
|---|---|
| `layer_count()` | `Result<u64, E>` |
| `layers(offset: u64, max_items: u64)` | `Result<Vec<PreparationLayer>, E>` |
| `regions(layer_index: u32, offset: u64, max_items: u64)` | `Result<Vec<PreparationRegion>, E>` |
| `region_configs(layer_index: u32, offset: u64, max_items: u64)` | `Result<Vec<PreparationRegionConfig>, E>` |
| `surface_objects(offset: u64, max_items: u64)` | `Result<Option<Vec<PreparationSurfaceObject>>, E>` |
| `surface_layers(layer_index: u32, offset: u64, max_items: u64)` | `Result<Option<Vec<PreparationSurfaceLayer>>, E>` |
| `mesh_objects(offset: u64, max_items: u64)` | `Result<Vec<PreparationMeshObject>, E>` |
| `mesh_vertices(object_id: &str, offset: u64, max_items: u64)` | `Result<Vec<slicer_ir::Point3>, E>` |
| `mesh_triangles(object_id: &str, offset: u64, max_items: u64)` | `Result<Vec<(u32, u32, u32)>, E>` |
| `mesh_queries(requests: &[PreparationMeshQuery])` | `Result<Vec<PreparationMeshQueryResult>, E>` |
| `seams(layer_index: u32, offset: u64, max_items: u64)` | `Result<Option<Vec<PreparationSeam>>, E>` |
| `support_analysis(offset: u64, max_items: u64)` | `Result<Option<PreparationSupportAnalysisBatch>, E>` |
| `support_geometry(offset: u64, max_items: u64)` | `Result<Option<PreparationSupportGeometryBatch>, E>` |
| `support_plan(offset: u64, max_items: u64)` | `Result<Option<PreparationSupportPlanBatch>, E>` |
| `selected_targets(layer_index: u32, offset: u64, max_items: u64)` | `Result<Vec<PreparationSelectedTarget>, E>` |

Offsets are ordinals, not cursors; batches clip to remaining length, while an
offset beyond length yields `RangeError`. Optional absence stays `None`, distinct
from present-empty `Some(empty)`. `PrintPreparationRead: Send + Sync` supplies
the backing through `from_host_input`; WASM glue uses combined
`from_host_input_with_fixture`, retaining the unchanged row-03 fixture delegate.
Host `from_committed` (`crates/slicer-wasm-host/src/preparation_input.rs`)
prevalidates the frozen owner and guard before any invocation. These reads expose
no Layer-output access and perform no owner payload decoding anywhere.

## Test Support (slicer-sdk feature)

Every module can be tested in complete isolation — no running host, no WASM runtime, no real mesh. Test-support APIs are part of `slicer-sdk` itself, gated behind a Cargo feature named `test`. The convention is to depend on the SDK twice — once for production code, and once as a dev-dependency with the `test` feature enabled:

```toml
[dependencies]
slicer-sdk = { path = "../../crates/slicer-sdk", default-features = false }

[dev-dependencies]
slicer-sdk = { path = "../../crates/slicer-sdk", features = ["test"] }
```

Per ADR-0004 (quoted from its `## Decision` section):

> Test-support APIs are owned by `slicer-sdk` and exposed as
> `slicer_sdk::test_support` (this packet, 77) and — in packet 78 — re-exported
> through a curated `slicer_sdk::test_prelude`. The module is gated behind a Cargo
> feature named `test` (also auto-enabled under `cfg(test)`), so production guest
> WASM builds pay no cost.
>
> The fold direction is deliberate: **test support lives inside slicer-sdk** so
> that module authors get test-support APIs from the same crate they use to author
> modules, the `#[slicer_module]` macro can emit a single fully-qualified path
> (`::slicer_sdk::test_support::…`) that always resolves, and the documented public
> surface becomes honest.

The `test_prelude` is whole-module gated with `#![cfg(any(test, feature = "test"))]` and lives separately from the production `prelude`. The production `slicer_sdk::prelude::*` stays test-free and is what `use slicer_sdk::prelude::*;` brings into scope inside module source files; the test helpers below come in via `use slicer_sdk::test_prelude::*;` from test modules only.

Integration-test binaries that reference `slicer_sdk::test_support` must be
declared as `[[test]]` targets with `required-features = ["test"]`. `cfg(test)`
on an integration-test source does not enable the linked SDK feature, so bare
runs may omit these binaries.

### Property testing

The default-off `slicer-sdk/property_testing` feature implies `test` and enables
the optional Proptest and `serde_json` dependencies. Its
`slicer_sdk::test_support::property_testing` module is available only on native
targets; it is not a guest export. Run registered properties through the
[property-testing workflow](testing/properties.md).

`slicer_sdk::test_support::property_testing::PropertyRun::check` creates a fresh
`slicer_sdk::test_support::property_testing::CaseGuard` for every generated case
and every shrink invocation. The guard resets the thread's log and mesh state,
installs an empty log sink, and owns fresh output captures and entity IDs.
`CaseGuard` is `!Send + !Sync`; same-thread nesting panics before mutating the
active guard's state. On drop, including during unwinding, it retains available
case logs before teardown; `slicer_sdk::test_support::property_testing::take_case_logs`
returns and clears those retained thread-local logs. The guard does not install
or change per-case panic hooks.

**Owner-private modules.** A module kernel that is private must be exercised from
an in-crate `src/property_tests.rs`, declared with two separately stacked gates:

```rust
#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;
```

Do not combine them into `cfg(all(test, feature = "property_testing"))`: the
literal visitor's `cfg_test_module` only recognises a bare `#[cfg(test)]` ident.
An out-of-line `#[cfg(test)]` module also hides its file from both scanners —
`collect_enforced_files` (`xtask/src/check_literals.rs`) covers
`modules/core-modules/*/tests` but not `modules/core-modules/*/src`, and the
literal visitor does not follow a separately declared module file. A green
`cargo xtask check-literals` / `check-test-quality` run is therefore **not**
evidence for a module-`src` property file: review every watched-type literal for
FRU or a reasoned `// exhaustive:` waiver and every `docs/22_test_quality.md`
pattern by hand, and record that review in the file header and the packet's
evidence doc.

Property support does not change private-kernel ownership or expose private
production kernels for tests: test private kernels in their owning crate.

#### Direct input domains, oracles and concrete fixtures

The same feature gates three helper submodules:
`slicer_sdk::test_support::property_testing::domains` (construction-first input
strategies), `oracles` (independent reference predicates) and `regression`
(concrete regression formatting). They are native-only and absent from every
guest and production graph.

`domains::anchor_cases`, `domain`-specific builders such as `geometry_cases`, and
the scalar/graph/ID/permutation helpers are validated by
`crates/slicer-sdk/tests/property_domains.rs` against the registry records
`D-SCALARS`, `D-GRAPHS`, `D-IR`, `D-GEOMETRY` and `D-MESH`. Those properties check
the helpers themselves and are not credits toward host or module SUT coverage.
`GeometryBounds` and `GeometryDomain` (`domains`) provide documented safe `Default`
values for FRU, but live profiles must supply their measured bounds explicitly;
`geometry_cases` rejects bounds its bounded catalog cannot satisfy instead of
narrowing them.

Downstream SUT families consume those helpers directly rather than re-deriving
input shapes: `H-COORD` consumes `domains::finite_f32` and
`domains::rounding_boundary_mm`, `H-IDS` consumes `domains::id_text`, and
`H-IR-SERDE` consumes `domains::entity_layers`. The coordinate family is the SDK's
own example as well: `slicer_sdk::coords::{mm_to_units, units_to_mm}` and
`SCALING_FACTOR` are exercised by `H-COORD`, but that agreement is documented as
**consistency evidence only** — correctness rests on the derived error envelopes,
not on two implementations of the same shape agreeing. See the
[property-testing charters](testing/properties.md#h-coord) for the full family set
(`H-COORD`, `H-IDS`, `H-IR-SERDE`, `H-CONFIG-INTERN`, `H-CONFIG-BOUNDS`,
`H-CHAINS`).

Validity and shrinking are part of the helper contract. Every value produced or
retained by `GeometryValueTree::current` passes `oracles::validate_geometry` for the
requested `GeometryDomain`, must keep its topology class and minimum hole/component
witnesses, and every accepted simplification must be strictly smaller in
`domains::geometry_complexity`. `oracles` import only `slicer-ir` data types and
exact big-rational arithmetic — never Clipper, `geo`, `slicer-core` geometry
helpers, production validators or the scheduler — so an oracle never calls a
production computation. For the geometry families the generator also validates
shrink candidates with `validate_geometry`, so that predicate is shared by design
between generation and checking; deterministic hand-worked counterexamples, not
the generator, are what guard against a shared blind spot there. Oracle and shrink
kernel tests belong in `crates/slicer-sdk/tests/property_domain_contracts.rs`, not
in guest module tests.

`regression::format_regression_fixture` emits a readable Rust statement block for a
concrete failing input and never a generated `#[test]`; the owning crate must add
its own assertion against the real SUT. It needs no Proptest RNG, `PropertyRun`
context or slicing engine to compile or evaluate. See
[`docs/testing/properties.md`](testing/properties.md) for the family charters and
[`docs/testing/proptest-domain-evidence.md`](testing/proptest-domain-evidence.md)
for the measured Windows pilots.

#### Scripted SCAD recipes (`property_testing_scad`, native only)

The separate `property_testing_scad` feature enables the typed scripted surface:

```toml
features = ["slicer-sdk/property_testing_scad"]   # implies property_testing
```

It adds an optional `slicer-scad` dependency with the engine feature and the
`sha2` digest dependency, and gates
`slicer_sdk::test_support::property_testing::scripted` with
`all(feature = "property_testing_scad", not(target_arch = "wasm32"))`. The
feature is **default-off** and is not enabled by `test`, by the SDK's self
dev-dependency, by the production prelude, or by any guest manifest: the default
and `test` graphs resolve neither Proptest nor the engine,
`slicer-sdk/property_testing` enables Proptest but stays engine-free, and only
`property_testing_scad` reaches the adapter. `cargo xtask test`'s
`property_scripted_feature_isolation_and_union` asserts that from resolved
metadata and `cargo tree` rather than from source text.

Ownership is a typed recipe, not arbitrary source text. `Recipe2d` / `Recipe3d` /
`ScadRecipe` carry primitive parameters, transforms, Boolean operations and
extrusions in **canonical units** (1 unit = 100 nm = 10⁻⁴ mm); `emit_scad` renders
a readable, self-contained program with exact millimetre decimal text, explicit
facet counts, and no resource loads, ambient variables, text requests, loops,
recursion or random programs. Emission is a pure function of the recipe and
`RecipeBounds`, so a retained source can be compared byte for byte. Evaluation
goes through the public `slicer_scad::evaluate`; it is never a second renderer.

A successful render is **stimulus, not an oracle**. `ScriptedDomain` names the
converted contour domain (or a bounded constituent profile domain) plus an
optional `SolidWitness` (`ClosedSolid`, `Cavity`, `Bridge`, `Overhang`,
`SeparatedBodies`). `scripted_cases` only exposes values that were emitted,
evaluated and then independently validated: `oracles::validate_geometry` for
converted contours, mesh closure/volume checks plus an axis-aligned occupancy
model for solids. A recipe AST being valid says nothing about its converted
output, and closed edge incidence alone does not prove self-intersection freedom
or a cavity.

Two isolation layers are distinct on purpose:

- `PropertyRun::check` gives every **SUT callback** a fresh `CaseGuard`, on
  failure and shrink invocations alike;
- generation, candidate rendering and shrink rendering happen **outside** that
  guard. A fatal adapter/artifact/accounting error there is recorded as a
  generator fault and fails the run as `generator_or_oracle`; reaching a
  candidate or evaluation limit on a known failure reports
  `shrink_completed = false` and never a pass. A callback-only timeout cannot
  certify this lifecycle, so registered `requires_scad` records also carry a
  positive `bounds.test_process_timeout_ms` that the xtask executor applies to
  the whole libtest child, killing the Windows process tree on deadline.

Artifacts and replay use fixed filenames under
`target/property-testing/<run_token>/<property_id>/attempts/<role>-<pid>-<seq>/`:
`recipe.json`, `recipe-bounds.json`, `source.scad`, `options.json`, `engine.json`
and an honest `state.json` are written **before** the adapter runs, then
`geometry.json`, `diagnostics.json`, `output.json` and a final `state.json`
follow. `write_scripted_artifacts` writes one complete evaluated case with the
same layout; `replay_scripted_case` re-emits the retained recipe, compares it
with the retained source bytes, re-checks the source/input digests, generator
version and active engine identity, and evaluates with the retained options and
bounds. It never regenerates a seed and never falls back to defaults; changed
provenance is `ReplayMismatch`, missing/damaged/oversized or escaping files are
`Artifact`. See
[`docs/testing/proptest-scripted-evidence.md`](testing/proptest-scripted-evidence.md)
for the measured Windows profiles and the combined geometry disposition.

### Module-owned private-kernel property files (packet proptest-openrscad_10)

A module that property-tests its own **private** kernels (functions that `tests/**` integration
tests cannot see) keeps those properties in a crate-internal unit-test module.
`arachne-perimeters` is the reference layout:

- **Declaration.** `src/lib.rs` declares the module with two stacked, separate gates:

  ```rust
  #[cfg(test)]
  #[cfg(feature = "property_testing")]
  mod property_tests;
  ```

  `#[cfg(test)]` confines the module to test builds. `#[cfg(feature = "property_testing")]` makes
  the properties opt-in. The body lives in `src/property_tests.rs`. Production visibility is never
  widened for tests.
- **Owner feature.** The module's `Cargo.toml` declares `property_testing = []`, an empty,
  default-off selection feature. It enables no dependency and never enters a production or guest
  graph.
- **Dev-only edges.** `slicer-sdk` (features `test`, `property_testing`) and `proptest` appear
  only under `[dev-dependencies]`.
- **Registry paths.** Records use `target_kind = "lib"`, the Cargo lib target name, and the exact
  libtest path. For example, `target_name = "arachne_perimeters"` and
  `test_name = "property_tests::proptest_module_arachne_build_walls"`, with
  `features = ["arachne-perimeters/property_testing"]` and `requires_host_algos = false`. Run them
  through `cargo xtask test --properties`. Run bare, a `proptest_` body fails with
  `missing_property_context` by design.
- **Deterministic controls.** These run under plain
  `cargo test -p <module> --features property_testing --lib -- property_tests::<name> --exact`.

**Literal-gate blind spot.** `modules/core-modules/*/src` is outside `cargo xtask check-literals`
scope:

- `collect_enforced_files` (`xtask/src/check_literals.rs`) does not collect that tree.
- `LiteralVisitor::visit_item_mod` does not follow an out-of-line `mod property_tests;`.

A green `check-literals` therefore says nothing about such a file. Before committing, review it
manually per `docs/21_data_defaults_and_fixtures.md` §§1, 3, 4: re-derive the watched types, then
give every watched-type literal a `..` rest (FRU) or an `// exhaustive: <reason>` waiver. Record
the review in the packet's evidence file.

The worked examples are [`M-ARACHNE-BUILD`](testing/properties.md#m-arachne-build) and
[`M-ARACHNE-SEQUENCE`](testing/properties.md#m-arachne-sequence). The manual review is recorded in
[`docs/testing/proptest-arachne-evidence.md`](testing/proptest-arachne-evidence.md). Host-side
Arachne properties, which need `slicer-core/host-algos`, stay standalone `slicer-core` test
targets and are not module files.

Packet `proptest-openrscad_12_pbt-walls` applies the same layout to
`modules/core-modules/classic-perimeters/src/property_tests.rs` and
`modules/core-modules/fuzzy-skin/src/property_tests.rs`. Their `property_testing` features are
empty, default-off selectors; the SDK `test`/`property_testing` support and workspace Proptest
remain dev-only edges, and production visibility is unchanged. The fuzzy file additionally keeps
the ordered span matcher and widened-f64 displacement oracle local because no shared wall/fuzzy
oracle is exported. The `src/**` scanner blind spot and required manual FRU/waiver review apply
unchanged; see
[`docs/testing/proptest-walls-evidence.md`](testing/proptest-walls-evidence.md).

Packet `proptest-openrscad_13_pbt-infill` extends the same layout to five infill-owner modules:
`rectilinear-infill`, `gyroid-infill`, `infill-linker`, `wave-overhangs` and
`top-surface-ironing`. Each carries an empty, default-off `property_testing` feature, a
`src/property_tests.rs` with the stacked `#[cfg(test)]` / `#[cfg(feature = "property_testing")]`
declaration, and a manual watched-type ledger; `M-RECTILINEAR-SCAN`, `M-RECTILINEAR-SPACING`,
`M-GYROID-PHASE`, `M-GYROID-CLIP`, `M-LINKER-GRAPH`, `M-LINKER-CONNECT`, `M-LINKER-CHAIN`,
`M-WAVE-TRIM` and `M-IRONING-ZIGZAG` are their charters, and the manual review plus measured
Windows profiles are recorded in
[`docs/testing/proptest-infill-evidence.md`](testing/proptest-infill-evidence.md).

### Mock Host

```rust
use slicer_sdk::prelude::*;
use slicer_sdk::test_prelude::*;
use slicer_sdk::host;

#[module_test]
fn my_test() {
    MockHost::new()
        .with_raycast_hit(Some(4.8))
        .with_object_bounds(/* slicer_ir::BoundingBox3 { ... } */)
        .install();

    // ... module-under-test code that calls host::raycast_z_down ...
    let z = host::raycast_z_down("obj-1", 0.0, 0.0, 5.0);
    assert_eq!(z, Some(4.8));
}
```

The installed `MockHost` automatically routes through `slicer_sdk::host::log_warn`
once a capture sink is in place; check captured warnings with the static
`MockHost::log_contains("density near limit")`. For independent
"did this branch run?" assertions, use the `record_call` / `call_count`
counter on a `MockHost` value — e.g. `MockHost::new().call_count("clip_polygons")`.

### IR Fixture Builders

```rust
use slicer_sdk::test_prelude::*;

// Build a SliceRegionView from scratch
let region = SliceRegionViewBuilder::new()
    .object_id("test-obj")
    .region_id(42)
    .z(1.2)
    .effective_layer_height(0.2)
    .add_polygon(square_polygon(0.0, 0.0, 20.0))   // 20mm square
    .add_polygon(square_polygon(5.0, 5.0, 10.0))   // 10mm square inset (infill area)
    .build();

// Build a PerimeterRegionView
let perim_region = PerimeterRegionViewBuilder::new()
    .object_id("test-obj")
    .region_id(42)
    .add_outer_wall(rect_path(0.0, 0.0, 20.0, 0.4))
    .add_inner_wall(rect_path(0.4, 0.4, 19.2, 0.4))
    .build();

// Common shapes
let sq:   ExPolygon       = square_polygon(cx, cy, side);
let path: ExtrusionPath3D = rect_path(cx, cy, side, width);
```

The fixture builders are re-exported through `slicer_sdk::test_prelude`; the underlying definitions live at `slicer_sdk::test_support::fixtures` for callers that prefer fully-qualified paths.

### Config Fixture Builder

```rust
use slicer_sdk::test_prelude::*;   // re-exports ConfigViewBuilder

let config = ConfigViewBuilder::new()
    .float("density",            0.20)
    .string("pattern",           "schwartz-d")
    .int("multiline_count",      2)
    .float("marching_cell_size", 0.40)
    .build();
```

### Output Capture

```rust
use slicer_sdk::prelude::*;
use slicer_sdk::test_prelude::*;

let mut infill_output = InfillOutputCapture::new();
let mut perim_output  = PerimeterOutputCapture::new();

// Run the module
let module = MyInfillModule::from_config(&config).unwrap();
module.run_infill(0, &[region], &mut infill_output, &config).unwrap();

// Assert on captured output
let sparse = infill_output.sparse_paths();
assert!(!sparse.is_empty(), "expected infill paths to be generated");
assert!(sparse.iter().all(|p| p.role == ExtrusionRole::SparseInfill));
```

### Assertion Helpers

```rust
use slicer_sdk::test_prelude::*;

// All Z values equal the expected layer Z (module is planar)
assert_paths_planar(&sparse, 1.2, 1e-3);

// No path segment longer than max_len mm
assert_max_segment_length(&sparse, 2.0);

// All extrusion widths within expected range
assert_extrusion_width_range(&sparse, 0.3, 0.5);

// Paths lie within a polygon boundary
assert_paths_inside_polygon(&sparse, &boundary_polygon);

// No two paths intersect
assert_no_path_intersections(&sparse);
```

The assertion helpers, capture types, and other test seams are all owned by `slicer_sdk::test_support::*` and surface through `slicer_sdk::test_prelude::*`; nothing under those paths is reachable in a production guest WASM build, because the `test` feature is off by default and `cargo xtask build-guests` never enables it.

### Extended fixture surfaces (packet 79)

Packet 79 added a batch of additive fixture surfaces — all re-exported through `slicer_sdk::test_prelude` and routed through `slicer_sdk::test_support::fixtures` — covering shapes, tool-change events, seam metadata, layer-collection assembly, and top/bottom/bridge region setters:

- `rect_polygon(cx, cy, w, h)` — freestanding fixture producing an axis-aligned rectangular `ExPolygon` (complements `square_polygon` when width != height).
- `print_entity(...)` — freestanding fixture producing a `PrintEntity` for plan-IR / scheduler tests.
- `tool_change(...)` — freestanding fixture producing a tool-change event, used together with `LayerCollectionFixtureBuilder` to assemble `LayerCollectionIR` inputs for skirt-brim and wipe-tower-style module tests that need multi-layer / multi-extruder context.
- `seam_candidate(...)` — freestanding fixture producing a seam candidate record for seam-placement module tests.
- `LayerCollectionFixtureBuilder` — struct that assembles `LayerCollectionIR` from per-layer pieces (and the `tool_change` fixture above), enabling skirt-brim / wipe-tower-style tests that exercise cross-layer behaviour without spinning up a real pipeline.
- `PerimeterRegionViewBuilder::add_outer_wall_with_flags(...)` — method overload of `add_outer_wall` that lets tests stamp seam/overhang/bridge flag bits onto the outer-wall path being added.
- `SliceRegionViewBuilder` gains seven new top/bottom/bridge setters — `top_shell_index`, `top_solid_fill`, `bottom_shell_index`, `bottom_solid_fill`, `is_bridge`, `bridge_areas`, and `bridge_orientation_deg` — covering the shell-classification and bridge-detection fields that top/bottom infill and bridging modules consume.

### SliceRegionView accessors (packet 104)

Two new read-only accessors are available on `SliceRegionView` from packet 104 onward:

- `overhang_areas(&self) -> &[ExPolygon]` — returns the per-region overhang footprint polygons. Since ticket 142 the host populator fills this from `SurfaceClassificationIR::overhang_areas`, clipped to the region's polygons, keyed by `global_layer_index`; the producer-side quartile band partition no longer feeds it.
- `surface_group(&self) -> Option<&SurfaceGroup>` — resolves the region's `nonplanar_surface` reference to a `SurfaceGroup`. Returns `None` when the region has no nonplanar surface assignment (the common case for planar layers).

### SliceRegionView accessors (packet 107)

- `overhang_quartile_polygons(&self) -> &[QuartileBand]` — returns the per-layer overhang quartile bands for this region, host-pre-filtered so the module only sees bands relevant to its region; returns an empty slice when no overhang data exists for the layer. Populated from `SurfaceClassificationIR.overhang_quartile_polygons` keyed by `global_layer_index` (`crates/slicer-wasm-host/src/marshal/in_.rs`). Ticket 142 removed the producer-side four-band partition, so the overhang annotation builtin leaves this map empty; the accessor remains for other producers and legacy consumers. Backed by the WIT `quartile-band` record and the `overhang-quartile-polygons` function on `slice-region-view` (`crates/slicer-schema/wit/deps/ir-types.wit`). Mapped into the guest `SliceRegionView` by the `#[slicer_module]` macro adapter (`crates/slicer-macros/src/lib.rs`) alongside `overhang_areas`, `bridge_areas`, `is_bridge`, `bridge_orientation_deg`, and `surface_group` — all available to WASM guests today.
- The host marshaller first selects `region.object_id` from the outer map and then `global_layer_index` from the inner map. The WIT accessor exposes only that resulting region-filtered slice.
- `overhang_band_width_mm(&self) -> f32` — returns the producer-resolved overhang band width behind the quartile thresholds (`SurfaceClassificationIR::overhang_band_width_mm`); `0.0` when the producer supplied none. Consumers bucket the signed distance to `prev_layer_boundary` with this width instead of reading band polygons (ticket 142).
- `prev_layer_boundary(&self) -> &[ExPolygon]` — returns the previous layer's slice boundary contours for this region; returns an empty slice when no previous-layer boundary is available. Backed by the WIT `prev-layer-boundary: func() -> list<ex-polygon>` accessor on `slice-region-view`.

---

## `slicer-macros` Crate

### `#[slicer_module]`

Applied to an `impl LayerModule for T` block. At compile time it:

- Detects the stage method(s) present in the impl (`detect_stage_methods`)
  against the canonical `STAGES` table in `crates/slicer-schema/src/lib.rs`
- Emits a compile error if more than one stage method is present, or if the
  method's tier disagrees with the declared SDK trait (e.g. a `run_perimeters`
  under `impl PrepassModule`)
- Generates the WIT WASM export bindings for the detected stage package

```rust
// Compile error example:
// error: slicer_module: impl block contains multiple stage methods: ...
//   A module must implement exactly one stage function.
//
// error: slicer_module: stage method `run_infill` belongs to world `layer`
//   (expected trait `LayerModule`) but the impl declares trait `PrepassModule`
```

### `#[module_test]`

Wrapper around `#[test]` that automatically sets up the mock host, installs the SDK's test panic handler, and resets global state between tests. It accepts only a plain parameterless `fn` (a return type and other attributes such as `#[should_panic]` are kept); attribute arguments, `async`, `const`, `unsafe`, `extern`, generics, `where` clauses and variadics are compile errors.

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use slicer_sdk::test_prelude::*;

    #[module_test]
    fn test_schwartz_d_fills_square() {
        let config = ConfigViewBuilder::new()
            .string("pattern", "schwartz-d")
            .float("density", 0.20)
            .build();

        let region = SliceRegionViewBuilder::new()
            .z(1.0)
            .effective_layer_height(0.2)
            .add_infill_area(square_polygon(0.0, 0.0, 20.0))
            .build();

        let module = MyInfillModule::from_config(&config).unwrap();
        let mut output = InfillOutputCapture::new();
        module.run_infill(0, &[region], &mut output, &config).unwrap();

        assert!(!output.sparse_paths().is_empty());
        assert_paths_inside_polygon(output.sparse_paths(), &square_polygon(0.0, 0.0, 20.0));
        assert_paths_planar(output.sparse_paths(), 1.0, 1e-3);
    }

    #[module_test]
    fn test_invalid_density_returns_error() {
        let config = ConfigViewBuilder::new()
            .float("density", 0.0)  // invalid
            .build();
        let result = MyInfillModule::from_config(&config);
        assert!(result.is_err());
        assert!(result.unwrap_err().fatal);
    }
}
```

---

## `pnp_cli` — Developer CLI

### Building a module (canonical two-step)

The canonical path for compiling a module to a Component Model binary is:

```bash
cargo build --target wasm32-unknown-unknown --release
wasm-tools component new \
    target/wasm32-unknown-unknown/release/<name_underscored>.wasm \
    -o target/slicer/<name_kebab>.wasm
```

`<name_underscored>` is the package name with hyphens replaced by underscores — the Rust `cdylib` artifact naming convention. `<name_kebab>` is the package name as declared in `Cargo.toml`.

`pnp_cli` deliberately has no `build` verb — `cargo` is the canonical build tool. Wrapping it would duplicate flag surface and add failure modes without adding value.

> **Workspace contributors** rebuilding the in-tree guest set (`modules/core-modules/**/wit-guest` and `crates/slicer-wasm-host/test-guests/*`) should use `cargo xtask build-guests`. Freshness can be verified with `cargo xtask build-guests --check`. This is generative — adding a new guest crate matching the validated discovery predicate (cdylib + `[workspace]` sentinel + correct dep shape) is picked up automatically; no hardcoded module list to maintain.

### Other verbs

```
pnp_cli module new <module-name> --stage <stage>
  Scaffold a new module with the correct directory structure,
  Cargo.toml, manifest template, and a passing test suite.

  Options:
    --stage   any stage id from the canonical STAGES table, e.g.
              Layer::Infill | Layer::Perimeters | PrePass::MeshAnalysis
              (required; there is no default)

pnp_cli module diagnose [--module-dir <PATH>]
  Validate the discovered module set and emit structured diagnostics.
  Checks:
    - TOML schema validity
    - Stage ID is a known stage
    - Config field types and ranges
    - Claim names are recognized

pnp_cli module config-schema [--module-dir <PATH>]
  Emit the combined config schema JSON: every config key pnp reads, with its
  type, default and preset scope. Two arrays:
    schema[] - per-module manifest fields, one entry per loaded module
    host[]   - {key, type, default, scope} for the keys host built-ins read,
               which no manifest declares (ResolvedConfig's cli/cli_opt rows,
               FeedrateConfig's speeds, and the [host_runtime] keys)
  Wire version 1.1.0 added `host` and the per-field `scope`. Before it, a
  consumer that treated the reply as the whole key universe was blind to the
  62 host keys - which is what the OrcaSlicer GUI fork hit.
  Wire version 1.2.0 made each host entry carry optional display metadata -
  display/group/unit/description/min/max/values/advanced, null where the
  declaring channel annotates nothing - so a generated settings page can
  label host keys without a fork-side mirror (SchemaBridgeMap ticket 10).

pnp_cli slice --model <file.stl> [--config <config.json>] [--output <file.gcode>]
  Slice a model using the loaded module set.
  Output: writes G-code to --output (default: stdout)
```

Module tests run natively (`cargo test`) against the SDK's mock host; there
is no separate `pnp_cli module test` or `pnp_cli module benchmark` verb —
`cargo test` and `cargo bench` are the canonical tools, and per-module timing
data comes from `slice --instrument-stderr` / `slice --profile`.

### Scaffolded Directory Structure (`pnp_cli module new my-infill --stage Layer::Infill`)

```
my-infill/
├── Cargo.toml               # includes a `build-wasm` alias via .cargo/config.toml
├── .cargo/
│   └── config.toml          # alias: build-wasm = build --target wasm32-unknown-unknown --release
├── my-infill.toml           # manifest (stage, claims, config schema)
├── README.md
├── src/
│   └── lib.rs               # module impl with #[slicer_module]
└── tests/
    ├── basic.rs             # basic correctness tests (auto-generated stubs)
    └── fixtures/
        └── square_20mm.json # pre-built SliceRegionView fixture
```

---

## Module Development Workflow

```
1. pnp_cli module new my-infill --stage Layer::Infill
   └─ Scaffolds directory, generates passing test stub

2. Edit my-infill.toml
   └─ Add config schema fields, set claims, set compatibility

3. pnp_cli module diagnose
   └─ Catches manifest errors before writing any Rust

4. Write failing tests first (TDD)
   └─ tests/basic.rs: assert the geometry you expect

5. cargo test  (runs natively — fast feedback)
   └─ Tests fail (red)

6. Implement run_infill() in src/lib.rs
   └─ cargo test  (tests pass — green)

7. cargo build --target wasm32-unknown-unknown --release && wasm-tools component new target/wasm32-unknown-unknown/release/my_infill.wasm -o target/slicer/my-infill.wasm
   └─ Compiles to target/slicer/my-infill.wasm

8. pnp_cli slice --model test_model.stl
   └─ Verify G-code output visually in slicer frontend

9. pnp_cli slice --model test_model.stl --instrument-stderr
   └─ Confirm per-stage/per-module timing within acceptable range
```

---

## Worked Example: Fuzzy Skin as a Native Module

```toml
# fuzzy-skin.toml  (illustrative — keys below are the module's own)
[module]
id           = "com.core.fuzzy-skin"
version      = "1.0.0"
display-name = "Fuzzy Skin"

[stage]
id = "Layer::PerimetersPostProcess"

[ir-access]
reads  = [
    "PerimeterIR.regions.walls.feature_flags",
    "PerimeterIR.regions.walls.path",
]
writes = ["PerimeterIR.regions.walls.path"]

[claims]
holds = ["fuzzy-skin-generator"]

[compatibility]
incompatible-with = ["*.nonplanar-wall-modulator"]

[config.schema]

  [config.schema.fuzzy_skin_thickness]
  type    = "float"
  default = 0.2
  min     = 0.0
  max     = 2.0
  display = "Fuzzy Skin Thickness (mm)"
  group   = "Fuzzy Skin"

  [config.schema.fuzzy_skin_point_distance]
  type    = "float"
  default = 0.3
  min     = 0.01
  max     = 5.0
  display = "Point Distance (mm)"
  group   = "Fuzzy Skin"

  [config.schema.apply_to_all]
  type    = "bool"
  default = false
  display = "Apply to Entire Model"
  description = "If false, apply only to painted regions"
  group   = "Fuzzy Skin"

[config.overridable-per-region]
keys = ["fuzzy_skin_thickness", "fuzzy_skin_point_distance", "apply_to_all"]

[hints]
layer-parallel-safe = true
```

```rust
// src/lib.rs
use slicer_sdk::prelude::*;

pub struct FuzzySkinModule;

#[slicer_module]
impl LayerModule for FuzzySkinModule {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_wall_postprocess(
        &self,
        _layer_index: u32,
        regions: &[PerimeterRegionView],
        output: &mut PerimeterOutputBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let fuzzy_skin_thickness = config
            .get_float("fuzzy_skin_thickness")
            .unwrap_or(0.2) as f32;
        let fuzzy_skin_point_distance = config
            .get_float("fuzzy_skin_point_distance")
            .unwrap_or(0.3) as f32;
        let apply_to_all = config.get_bool("apply_to_all").unwrap_or(false);

        for region in regions {
            let mut walls = region.wall_loops();
            for wall in &mut walls {
                let should_apply = apply_to_all
                    || wall.feature_flags.iter().any(|f| f.fuzzy_skin);

                if !should_apply {
                    output.push_wall_loop(wall.clone())
                        .map_err(|e| ModuleError::non_fatal(1, e))?;
                    continue;
                }

                let mut fuzzed = wall.clone();
                fuzzed.path = apply_fuzzy_skin(
                    &wall.path,
                    &wall.feature_flags,
                    apply_to_all,
                    fuzzy_skin_thickness,
                    fuzzy_skin_point_distance,
                );
                output.push_wall_loop(fuzzed)
                    .map_err(|e| ModuleError::non_fatal(2, e))?;
            }
        }
        Ok(())
    }
}

fn apply_fuzzy_skin(
    path: &ExtrusionPath3D,
    flags: &[WallFeatureFlags],
    apply_to_all: bool,
    thickness: f32,
    point_dist: f32,
) -> ExtrusionPath3D {
    // For each segment: if apply_to_all OR flags[i].fuzzy_skin,
    // subdivide the segment and add random perpendicular XY perturbation.
    // Otherwise copy the segment geometry through unchanged.
    // Pure geometry — no host calls needed.
    todo!()
}
```

---

## Finalization Mutation API (`PostPass::LayerFinalization`)

`PostPass::LayerFinalization` modules hold exclusive mutable access to the
full `Vec<LayerCollectionIR>` after the parallel per-layer stage completes.
Four mutation primitives are available on the finalization output builder
(packets 40 + 41):

### `push_entity_with_priority`

```rust
output.push_entity_with_priority(
    layer_index: u32,
    path: ExtrusionPath3D,
    tool_index: u32,
    region_key: RegionKey,
    priority: u32,
) -> Result<(), String>
```

Inserts a new `PrintEntity` into the layer at `layer_index`. The
`ExtrusionRole` is carried inside `ExtrusionPath3D`, so there is no
separate `role` parameter; `tool_index` is the explicit tool selector
(`RegionKey.region_id` stays pure region identity). The host stamps a fresh
`entity_id` at insert time (packet 39 + packet 40). Use
`ExtrusionRole::default_priority()` as `priority` if no override is needed —
see `docs/02_ir_schemas.md` §"Extrusion-role default priority" for the full
priority table.

### `modify_entity`

```rust
output.modify_entity(
    layer: u32,
    entity_id: u64,
    mutation: EntityMutation,
) -> Result<(), String>
```

Applies a serialisable `EntityMutation` to the entity identified by
`entity_id`. The mutation variants currently defined in
`crates/slicer-sdk/src/traits.rs::EntityMutation` are:

| Variant | Effect |
|---|---|
| `SetSpeedFactor(f32)` | Override the entity's path-level speed factor. |
| `SetFlowFactor(f32)`  | Scale the entity's extrusion flow. |
| `SetPointSpeedFactors(Vec<f32>)` | Attach a per-point speed profile to the entity (packet 189). `factors.len()` MUST equal the entity's `path.points.len()`; on a length mismatch `apply_to` returns `Err` naming both lengths and the layer is left unmodified. The length rule has a single owner: `EntitySpeedProfile::validate_for` (`crates/slicer-ir/src/slice_ir.rs`), which `apply_to`'s `SetPointSpeedFactors` arm calls while keeping its existing `Err` shape and atomic rejection (rust-audit-remediation_11_layer-and-parallel-vec-invariants). At the WASM boundary, a length-mismatched mutation is logged and ignored by finalization dispatch rather than returned as `Err` (packet 189 error asymmetry); producers must submit a profile whose length exactly matches the entity's current path point count. Each factor REPLACES the whole-entity `speed_factor` for that point. The profile is stored as an `EntitySpeedProfile` row in `LayerCollectionIR::speed_profiles`, keyed by `entity_id`; writes upsert (a second write for the same `entity_id` replaces the row, never appends). An entity with no row keeps its uniform `ExtrusionPath3D::speed_factor` exactly as before. |
| `SetPathPoints(Vec<Point3WithWidth>)` | Replace the entity's path points wholesale. The replacement MUST preserve a loop's closing repeat. For the same entity, submit `SetPointSpeedFactors` AFTER this mutation so the profile length matches the new point count. |
| `SetContouredPathPoints(Vec<Point3WithWidth>)` | Z-contouring point replacement (ADR-0081). Unlike `SetPathPoints`, legal on an `order_lock`-bearing entity when the replacement has >= 2 points, preserves loop closure, keeps every new `(x, y)` within 1e-3 mm of an original segment, and matches the original endpoints within 1e-3 mm. Used to encode Z modulation and the `(height + d) / height` volumetric flow ratio via `Point3WithWidth.flow_factor`. |

Finalization modules can resolve per-region configuration through
`FinalizationOutputBuilder::config_for_region(&RegionKey) -> Option<ConfigView>`
(WIT `finalization-output-builder.config-for-region`, package
`finalization-layer-finalization@1.5.0`). The host projects the committed
`RegionMapIR` entry through the calling module's declared-read whitelist;
an unknown region or absent region map returns `None` (fall back to the
stage's whole-print `ConfigView`).

Every variant is serialisable across the WIT boundary. This replaces the
closure-based draft from packet 40 so that all mutations are fully
serialisable (packet 41 refactor).

### `sort_layer_by`

```rust
output.sort_layer_by(
    layer: u32,
    key: SortKey,
) -> Result<(), String>
```

Reorders the layer's entities by a serialisable `SortKey` (packet 41).
The current `crates/slicer-sdk/src/traits.rs::SortKey` variants are
`ByPriorityAndEntityId`, `ByEntityId`, and `ByObjectIdThenPriority`. Sort
is stable — ties preserve insertion order. An unknown or overflowing recorded
layer identity retains the pre-existing zero-mutation no-op; this is the explicit
`SortLayer` exception to the other recorded ops' typed not-found errors (AC-16).

### `insert_synthetic_layer_after`

```rust
output.insert_synthetic_layer_after(
    idx: u32,
    data: SyntheticLayerData,
) -> Result<(), String>
```

Inserts a new `LayerCollectionIR` after the layer at index `idx`. Useful
for wipe-tower or purge slices (packet 41). `SyntheticLayerData` carries
the new layer's Z plus its extrusion paths — defined in
`crates/slicer-sdk/src/traits.rs` (`pub z: f32`, `pub paths: Vec<ExtrusionPath3D>`).

Record-level consequence (rust-audit-remediation_11_layer-and-parallel-vec-invariants):
the insert is deferred to `apply_to`, where every row at or after the insertion
position shifts up by one — the row's `global_layer_index` and each shifted
entity `region_key.global_layer_index` are re-stamped by
`slicer_ir::layer_index::renumber_rows_for_insert`, and the new row takes
`predecessor + 1`. An operation recorded after the insert is resolved against the pre-insert
identities the guest was handed: `apply_to` carries a `RecordedLayerAddress`
that stores the predecessor `global_layer_index` identity of each insert (not
vec positions or insert counts) and resolves a recorded `layer`/`idx` field
chronologically with strict `cur > predecessor → checked_add(1)`, returning
`Option<u32>` so overflow fails closed rather than wrapping to layer `0`
(`RecordedLayerAddress::resolve`) before looking a row up by identity, so a
later `modify_entity`, `insert_entity_at`, `set_entity_order`, `sort_layer_by`
or annotation still targets the layer the guest named. Unknown or overflowing
identities fail closed with no mutation; `SortLayer` alone retains its documented
zero-mutation no-op. The `ac16_` matrix covers every op and annotations on
gapped/shared fixtures and `u32::MAX` overflow at every call site. Intentional index sharing between an anchored solo
off-grid row and its upper `Model` row (ADR-0059) is preserved by the shift
(`[0, 1, 2, 2]` becomes `[0, 1, 2, 3, 3]`). A shared-pair insert collision —
the row at the insert position already sharing its predecessor's
`global_layer_index` (the `[0, 1, 1]` shape) — is rejected before mutation:
`renumber_rows_for_insert` returns `LayerRowIndexError::SharedPairCollision`
and the SDK maps it to `FinalizationApplyError::SharedPairCollision` (AC-17).

### `insert_synthetic_layer` (legacy WIT method)

```rust
output.insert_synthetic_layer(
    z: f32,
    paths: Vec<ExtrusionPath3D>,
) -> Result<(), String>
```

Legacy synthetic-layer append (rust-audit-remediation_11_layer-and-parallel-vec-invariants,
AC-12..AC-15, AC-18). Unlike `insert_synthetic_layer_after`, this method does
not record a `MergeOp`; it stores `(z, paths)` entries on
`FinalizationOutputBuilder.synthetic_layers`, which `apply_to` does not
consume. A host-only `pub(crate)` helper
`finalization_drain::append_legacy_synthetic_layers`
(`crates/slicer-wasm-host/src/finalization_drain.rs`) drains those entries
incrementally after `apply_to` returns `Ok`:

- Empty synthetic input is a no-op (`Ok(0)`, layers untouched).
- An empty layer collection starts at index `0` without calling the
  insert-after helper. Each entry appended to a nonempty collection uses
  `insert_pos == layers.len()` via
  `slicer_ir::layer_index::renumber_rows_for_insert`, which shifts no existing
  row and returns `last.global_layer_index + 1` with checked overflow.
- A non-mutating preview walks the whole batch in per-entry order before the
  first push, so a later entry's row overflow or ID exhaustion leaves the direct
  helper caller's entire layer vec unchanged.
- Entity IDs allocate above the collection-wide max (computed across all rows
  after `apply_to`), sequential in `topo_order` within each appended row, with
  checked whole-batch `u64` exhaustion (`IdExhausted` before any row is appended,
  including rows for earlier entries) and disjoint ranges across multiple
  appends (AC-15).
- Legacy appends carrying an `order_lock` path are rejected (`OrderLockPresent`)
  because post-`apply_to` appends bypass the order-lock globalization that
  `apply_to` performs at its end (AC-18).

Both the native leg (`crates/slicer-wasm-host/src/marshal/native.rs`
`commit_native_finalization_response`) and the WASM leg
(`crates/slicer-wasm-host/src/dispatch.rs` `apply_finalization_pushes`)
extract the legacy synthetic layers before `apply_to` consumes the builder and
drain afterward through the same helper, returning identical normalized
`FatalModule` errors and leaving caller layers unchanged on failure (AC-13).
The real two-leg parity matrix — dense, ADR-0059 shared-index, gapped,
composed recorded-insert + legacy-append, empty, multiple appends, overflow —
plus order-lock and ID-exhaustion error parity is proven by
`crates/slicer-wasm-host/tests/contract/finalization_legacy_drain_parity_tdd.rs`
(AC-14).

**Known limitation:** legacy appends stay after all recorded ops regardless of
emission order. Read-back simulation, id-rule hoist, and `LayerRowIndexError`
`Display` reword remain follow-up findings only.

### `push_entity_to_layer` (canonical finalization surface, packet 16)

```rust
output.push_entity_to_layer(
    layer_index: u32,
    path: ExtrusionPath3D,
    tool_index: u32,
    region_key: RegionKey,
) -> Result<(), String>
```

Convenience wrapper around `push_entity_with_priority` that records the
entity at priority `0`. The `ExtrusionRole` is carried inside
`ExtrusionPath3D`. This is the canonical surface for live skirt / brim /
wipe-tower emission introduced in packet 16; the legacy
`process(&mut Vec<LayerCollectionIR>)` vector-mutation path is retired and
must not be reintroduced.

Synthetic region-key convention for finalization-stage geometry:

| Geometry kind | `RegionKey.object_id`         |
|---------------|-------------------------------|
| Skirt         | `"__skirt__"`                 |
| Brim          | role `ExtrusionRole::Brim` (object_id is a plain `"brim"`; the `__brim__` marker was retired — the role is the single source of truth) |
| Wipe tower    | `"__wipe_tower__"`            |
| Prime tower   | role `ExtrusionRole::PrimeTower` (no dedicated `object_id` marker is defined) |

Tool changes are emitted from `LayerCollectionIR.tool_changes`, which
finalization records explicitly — synthetic objects do not introduce
implicit tool changes. `RegionKey.region_id` for synthetic finalization
entities is `0`.

## Layer Stage Module Surface Rejections

### `Layer::PathOptimization` rejects fan-speed and cooling overrides (packet 19, locked)

`Layer::PathOptimization` is **not** an emit-time fan / cooling surface. Calls
to fan-speed or cooling-related output-builder methods at this stage return
fatal `FatalModule` diagnostics. This is an **architectural lock** — cooling
lives at `PostPass::LayerFinalization` (packet 53 `part-cooling` module). The
lock is retained even after packet 53 because the per-layer surface cannot
see neighbouring layers' timing budgets, which are required for valid fan
modulation.

Accepted at `Layer::PathOptimization`:
`set-entity-order`, `push-tool-change` (deferred — see `docs/04_host_scheduler.md`
"Deferred Tool-Change Queue"), `push-comment`, `push-raw`, `push-z-hop`.

Rejected at `Layer::PathOptimization`:
`push-fan-speed`, `push-temperature`, `push-move`, `push-retract`,
`push-unretract` — these belong to either `PostPass::LayerFinalization`
(fan/temperature/cooling) or the live wall/infill stage outputs
(move/retract/unretract).

### `Layer::Support` paint precedence (packet 13)

Modules holding the `support-generator` claim must apply paint-driven
overrides **before** any geometric overhang test:

1. `PaintSemantic::SupportBlocker` region → emit nothing; skip the geometry
   path entirely for the blocked region.
2. `PaintSemantic::SupportEnforcer` region → emit support, regardless of
   `needs_support` or the configured overhang angle.
3. Otherwise → run the module's algorithm (overhang threshold, planner
   consumption).

SDK helper: `PaintRegionLayerView::paint_policy_for(&expoly)` (in
`crates/slicer-sdk/src/traits.rs`) returns the region's
`SupportPaintPolicy` (`Blocked` / `Enforced` / `DefaultEligible`); it filters
`SliceIR.regions` to the cells covering `expoly` (the `region_covers_expoly`
contour-vertex probe) and delegates per-region classification to
`slicer_core::paint_policy::support_eligibility` (packet 120). The canonical
`SupportPaintPolicy` enum is declared in `slicer_ir::paint_policy` and
re-exported at both `slicer_core::paint_policy::SupportPaintPolicy` and
`slicer_sdk::traits::SupportPaintPolicy`.

### G-code Serializer Helpers

#### Relative vs. absolute extrusion (packet 54)

`DefaultGCodeSerializer::with_extrusion_mode(relative: bool) -> Self`
(`crates/slicer-gcode/src/serialize.rs`) — the bool selects the mode; there
is no separate `ExtrusionMode` enum on the serializer.

- `true` = relative-E (`M83`); `false` = absolute-E (`M82`). Default is
  `relative = true`. The serializer emits `M82` / `M83` when it encounters
  the `ExtrusionMode` command in the stream (the emitter opens the stream
  with it, once); raw `G92 E0` lines in the input are detected to keep the
  serializer's E-accumulator in sync.
- The config key `use_relative_e_distances` selects the default mode
  (`true` → Relative / M83, `false` → Absolute / M82). Modules typically
  do not need to override this — it is a printer-level setting resolved
  before finalization runs.

---

## SDK Versioning

There is no single "world version" to track: since packet 164 (ADR-0045) every
stage owns its own versioned WIT package (e.g. `slicer:layer-infill@1.0.0`),
selected by `[stage].id` through the canonical `STAGES` table in
`crates/slicer-schema/src/lib.rs`. The old monolithic tier worlds
(`slicer:world-layer`, `slicer:world-prepass`, ...) no longer exist on disk;
the legacy manifest `[module] wit-world` key is tolerated-and-ignored
metadata (see `03_wit_and_manifest.md` § "Why `wit-world` is now legacy").
The SDK crate itself is versioned independently (`slicer-sdk 0.1.0`).

Compatibility is enforced structurally, not by a version string: wasmtime
typed instantiation checks the qualified per-stage package export
(`slicer:<package>/<interface>@<version>#run`) against the guest component at
first dispatch. The stage packages are additive-safe per stage — a change to
`layer-infill`'s package invalidates only guests bound to that package, not
the perimeters module the monolithic-world era's all-or-nothing contract
used to sweep in. See `docs/adr/0045-per-stage-versioned-interfaces-over-monolithic-tier-worlds.md`
for the reasoning.

### Owner-private module properties

A module may keep its own property tests inside its crate instead of a shared SDK
target. `lightning-infill` is the worked example: the
`lightning-infill/property_testing` selection feature gates a private
`kernel::property_tests` lib module (`modules/core-modules/lightning-infill/src/kernel/property_tests.rs`)
behind `#[cfg(all(test, feature = "property_testing"))]`, so the guest build and a
default native test run never compile it, and only
`cargo test -p lightning-infill --features property_testing --lib` (or the
registry's `--features lightning-infill/property_testing`) reaches it. The crate's
existing SDK dev edge carries the `property_testing` feature; no new public API is
exposed for testing. See `docs/testing/properties.md#h-lightning-seeds` and
`#h-lightning-trees`.
