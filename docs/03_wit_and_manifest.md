# Pinch 'n Print — WIT Interfaces & Module Manifest Schema

**What this covers:** the WIT contract between host and modules — how the `.wit`
files are organized, how host and guest each consume them, what the host
enforces at the boundary, and the TOML manifest schema a module ships.

**Who it's for:** module authors writing a manifest or binding to a world, and
anyone changing the WIT contract.

**Prerequisites:** `00_project_overview.md` for crate layout;
`02_ir_schemas.md` for the IR types the WIT surface marshals. WIT ("WebAssembly
Interface Types") is the interface-definition language the Component Model uses
to describe what a module imports and exports.

> **Source of truth.** `crates/slicer-schema/wit/` is the **single canonical WIT contract**.
> It is consumed directly by both the host (`wasmtime::component::bindgen!{ path: … }`) and the
> guest proc-macro (`crates/slicer-macros` via `include_str!` + nested-package inline). WIT
> surface is described in this document in prose and tables (there are no
> verbatim `.wit` blocks to drift) — where prose here and the on-disk schema
> disagree, the on-disk files win; treat the doc
> divergence as a bug to be filed against this document. The phantom top-level `wit/` directory
> was deleted in packet 72; do not recreate it.
>
> Likewise, the TOML manifest schema in this document is the parsed surface
> recognised by `crates/slicer-scheduler/src/manifest.rs` (re-exported as
> `slicer_runtime::manifest`). Sections or keys that appear here but are not
> read by the parser are noted inline with a `<!-- VERIFY: ... -->` tag.

---

## WIT File Organization

The canonical source lives under `crates/slicer-schema/wit/` in an umbrella layout where
`root.wit` is the anchor package and `deps/` holds the shared dependency packages plus one
directory for each versioned stage package. The delivered surface has 16 versioned stage
packages: 8 layer, 5 prepass, 2 postpass, and 1 finalization — plus the versioned
**specialist query package** `slicer:support-queries@1.0.0` (see
`### Shared core and specialist query ownership` below). `PrePass::PaintSegmentation`
is host-built-in and has no WIT package. The shared prepass view records live in the flat,
unversioned `slicer:prepass-types` dependency:

```text
crates/slicer-schema/wit/
  root.wit                                   # package slicer:root@1.0.0 (anchor)
  deps/
    types.wit          # package slicer:types       — interface geometry
    config.wit         # package slicer:config      — interface config-types
    ir-types.wit       # package slicer:ir-handles@2.0.0 — interface ir-handles (core handles, versioned)
    common.wit         # package slicer:common      — interfaces module-errors, host-services, profiling
    prepass-types.wit                     # package slicer:prepass-types (unversioned)
    support-queries/support-queries.wit                      # package slicer:support-queries@1.0.0 (specialist)
    layer-perimeters/layer-perimeters.wit                                  # package slicer:layer-perimeters@1.0.0
    layer-perimeters-postprocess/layer-perimeters-postprocess.wit           # package slicer:layer-perimeters-postprocess@1.0.0
    layer-infill/layer-infill.wit                                            # package slicer:layer-infill@2.0.0
    layer-infill-postprocess/layer-infill-postprocess.wit                    # package slicer:layer-infill-postprocess@2.0.0
    layer-support/layer-support.wit                                          # package slicer:layer-support@2.0.0
    layer-support-postprocess/layer-support-postprocess.wit                  # package slicer:layer-support-postprocess@2.0.0
    layer-path-optimization/layer-path-optimization.wit                      # package slicer:layer-path-optimization@1.0.0
    layer-anchored-events/layer-anchored-events.wit                            # package slicer:layer-anchored-events@1.0.0
    prepass-mesh-analysis/prepass-mesh-analysis.wit                          # package slicer:prepass-mesh-analysis@1.0.0
    prepass-layer-planning/prepass-layer-planning.wit                        # package slicer:prepass-layer-planning@3.0.0
    prepass-slice-postprocess/prepass-slice-postprocess.wit                  # package slicer:prepass-slice-postprocess@1.0.0 (two stage ids)
    prepass-seam-planning/prepass-seam-planning.wit                          # package slicer:prepass-seam-planning@1.0.0
    prepass-support-geometry/prepass-support-geometry.wit                    # package slicer:prepass-support-geometry@2.1.0
    postpass-gcode-postprocess/postpass-gcode-postprocess.wit          # package slicer:postpass-gcode-postprocess@1.0.0
    postpass-text-postprocess/postpass-text-postprocess.wit             # package slicer:postpass-text-postprocess@1.0.0
    finalization-layer-finalization/finalization-layer-finalization.wit  # package slicer:finalization-layer-finalization@1.5.0
```

**Host** consumption is defined in `crates/slicer-wasm-host/src/host.rs`. That file
holds one `bindgen!` invocation per versioned stage package so the generated Rust
types retain identity across dispatch (see ADR-0002); there is no inline WIT.
`PrePass::PaintSegmentation` is executed by the host and therefore has no bindgen
module.

**Guest** consumption (`crates/slicer-macros/src/lib.rs`): the `#[slicer_module]` proc-macro
reads dep files via `include_str!`, wraps each `package x;` in nested-package braces, concatenates
with the world file, and passes the result to `wit_bindgen::generate!{ inline: … }`. Both sides
parse the same bytes from `deps/*.wit` — identity agreement is structural, not by convention.

### Nested-package directory layout (Normative — Packet 72)

Each versioned stage package is in its own subdirectory under `deps/`
(`deps/<stage-package>/<stage-package>.wit`) because `wasmtime`'s `push_path` /
`push_dir` resolution requires **one main package per directory**.
The unversioned `prepass-types.wit` file is intentionally flat alongside the other shared
dependency files.
The umbrella structure (`root.wit` at top + `deps/`) lets host
`bindgen!{ path: ... }` and guest `include_str!` resolve cross-package
`use` statements natively without inline copies.

Dead-code retirement (Packet 72): the unused `gcode-output-interface`
was deleted during the single-source unification. It does NOT appear
in the canonical `crates/slicer-schema/wit/` and must not be
re-introduced — emit `gcode-output-builder` operations through the stage packages instead.

Three rules govern all WIT design decisions:

1. The host never trusts module declarations at runtime. Access control is enforced per-call.
2. Modules never receive more data than declared in their manifest `ir-access.reads`.
3. WIT versions are independent from IR schema versions.

### Shared core and specialist query ownership

Following the lightning retirement, the handle surface splits between core
and the support specialist (building on ADR-0073):

- **Core** — versioned `slicer:ir-handles@2.0.0`
  (`crates/slicer-schema/wit/deps/ir-types.wit`). The core package RETAINS the
  builders and core views: the read-view resources (`slice-region-view`,
  `perimeter-region-view`) together with the anchored-cluster records, the
  output-builder resources (`infill-output-builder`,
  `perimeter-output-builder`, `slice-postprocess-builder`,
  `gcode-output-builder`, `support-output-builder`,
  `layer-collection-builder`), the core paint/identity aliases (`object-id`,
  `region-id`, `paint-value`, `layer-idx`), the wall and Arachne types, and
  `paint-region-layer-view` with ONLY its core accessors (`get-regions`,
  `get-custom-regions`, `layer-index`, `is-raft`). The support accessors
  that previously hung off `paint-region-layer-view` (`support-plan-segments`,
  `raft-plan`) and the support view records moved to the support specialist;
  `lightning-tree-segments` is deleted. Core MUST NOT import any specialist.
- **Support specialist** — versioned `slicer:support-queries@1.0.0`, interface
  `support-queries` (`crates/slicer-schema/wit/deps/support-queries/support-queries.wit`).
  The `support-query-view` resource owns every support plan read:
  `support-plan-segments` (the legacy segment carrier — retained, currently
  always empty; structural plans read through entries), `support-plan-entries`
  (full `support-plan-entry-view` records), and the print-wide
  `raft-plan: func() -> option<raft-plan-view>` (layer-independent, projected
  from `SupportPlanIR.raft_plan`; `none` when no raft was planned). The
  segment/entry queries take the exact full-origin three-key form
  `(object-id, region-id, variant-chain: list<tuple<string, paint-value>>)`;
  an empty chain is the exact identity of a genuinely chain-less source, never
  a wildcard, and same-number different ordered chains never collapse. The
  view records (`support-plan-entry-view`, `raft-plan-view`, the role /
  skeleton / decline records) are declared locally in this package rather
  than imported back from the prepass package, because the prepass package
  already imports the core — importing back would risk a world-satisfaction
  cycle — so the specialist mirrors those record shapes instead.
Import discipline is one-way. The support specialist imports version-qualified core
identity types (`use slicer:ir-handles/ir-handles@2.0.0.{object-id, region-id,
paint-value}`) plus the unversioned `slicer:types/geometry` shapes; consuming
stage worlds import the specialist behind their core import —
`slicer:layer-support@2.0.0` imports `support-queries`, and
`slicer:layer-infill@2.0.0` imports `support-queries` — and no other stage consumes it. On consuming stages
the specialist appears exactly as an `own<support-query-view>` parameter of the exported `run` function, after
the paint view and before the output builder; SDK stage method parameter lists
(`crates/slicer-sdk/src/traits.rs`) are unchanged — the query handles ride on
the existing paint-view trait surface, and exact three-key source identity is
carried in the accessor arguments.

Nominal resource identity is pinned end to end: the host `bindgen!` selectors
name the same versioned resource
(`slicer:support-queries/support-queries@1.0.0.support-query-view` in
`crates/slicer-wasm-host/src/host.rs`) that every importing world imports, so
`support-query-view` is one resource across
host, guest macro and SDK — never two type-compatible copies.

The WIT dialect requires a reference to a versioned package to be
version-qualified: `use slicer:ir-handles.{...}` against the now-versioned
`slicer:ir-handles@2.0.0` declaration is rejected when the WIT resolves, so
every shared-package reference — each stage world import, the specialists'
`use` lines, and `slicer:common`'s `use` of `ir-handles` — spells the full
`@2.0.0`. Host projections allocate the query resources per layer keyed by
full origin: the `SupportQueryViewData` maps
(`crates/slicer-wasm-host/src/host.rs`) are keyed
`(object_id, region_id, ordered variant_chain)` with chains taken from the IR
entries' own `variant_chain` fields, never guessed or derived — see
`build_paint_layer_data_with_plan` (`crates/slicer-wasm-host/src/dispatch.rs`),
which returns the paint data plus the support query-view dataset. The unversioned
`slicer:common`, `slicer:config`, `slicer:types` and `slicer:prepass-types`
packages keep no versions of their own.

This split carries no experimental-isolation claim: incompatible old
components are rejected at typed instantiation (see "WIT Package ↔ IR
Compatibility Matrix" below); the frozen pre-split fixture is test evidence,
not a dual-version runtime adapter.

## Host-Boundary Access Enforcement (Normative)

Access control is enforced at the host WIT boundary, not only in SDK helpers.
Modules that bypass SDK wrappers must still be constrained identically.

| Operation class               | Manifest declaration required                                   | Host behavior when undeclared                                                 |
|-------------------------------|-----------------------------------------------------------------|-------------------------------------------------------------------------------|
| Read structured IR view field | `[ir-access].reads` path                                        | Return fatal contract error (no implicit empty fallback for undeclared paths) |
| Read paint semantic regions   | `[ir-access].reads` includes semantic-specific path             | Return fatal contract error                                                   |
| Read custom paint regions     | `[ir-access].reads` includes the `SliceIR` paint path carrying that semantic | Return fatal contract error                                                   |
| Write structured IR field     | `[ir-access].writes` path                                       | Reject commit with fatal contract error                                       |
| Write via output builders     | `[ir-access].writes` path mapped to builder operation           | Reject operation and keep pre-stage IR                                        |

Required diagnostics on undeclared access:

- module id
- stage id
- attempted operation (`read|write`)
- requested path/semantic
- manifest path set used for comparison

Determinism rule:

- Access-denied outcomes are deterministic and must not depend on invocation order or thread scheduling.

## Concurrency & Instance Isolation (Normative)

`layer-parallel-safe` contract:

- `true`: host may execute the module concurrently across multiple layers/regions by using an instance pool.
- `false`: host must serialize invocations for the module.

Runtime model:

- Each WASM instance owns isolated linear memory.
- No module may rely on cross-instance mutable shared state for correctness.
- Host-owned IR/resources are the only allowed communication channel.

Host validation requirements:

- If manifest sets `layer-parallel-safe = true` and component imports/declares shared WASM memory, host rejects module load as fatal.
- For `PostPass::LayerFinalization`, effective parallel safety is always treated as `false` regardless of manifest hint.
- Host emits startup diagnostics showing final pool mode (`parallel` or `serialized`) per module.

## WIT Package ↔ IR Compatibility Matrix (Normative)

WIT stage-package identity and IR schema versions are independent. Module load is allowed
only when the canonical stage lookup and the IR compatibility check both pass.

| Canonical stage package | Module declaration | Host IR schema | Module IR range | Load result |
|-------------------------|--------------------|----------------|-----------------|-------------|
| `slicer:layer-perimeters@1.0.0` | `[stage] id = "Layer::Perimeters"` | `4.12.0` (global `SliceIR`) | `>=1.0.0, <5.0.0` | Typed package instantiation, then allowed |
| `slicer:prepass-slice-postprocess@1.0.0` | `[stage] id = "PrePass::SliceTransform"` (or `PrePass::SlicePostProcess`) | `4.12.0` (global `SliceIR`) | `>=1.0.0, <5.0.0` | Typed package instantiation, then allowed |
| `slicer:prepass-mesh-analysis@1.0.0` | `[stage] id = "PrePass::MeshAnalysis"` | `4.12.0` (global `SliceIR`) | `>=1.0.0, <5.0.0` | Typed package instantiation, then allowed |

Startup checks:

1. Resolve `[stage].id` through the canonical stage table to its qualified package export.
2. Let wasmtime typed instantiation validate the package, interface, version, export, and
   signatures; a missing or incompatible stage export is fatal.
3. Validate host IR schema is within the module-declared IR range and emit explicit
   diagnostics with expected/actual versions and blocking symbol names when incompatible.

**Bounds scope (normative — packet `layer-module-preparation_01`).** The
`[compatibility]` `min-ir-schema` / `max-ir-schema` range is checked against
the ONE global host `SliceIR` schema version, never against an individual
sub-IR version (`InfillIR`, `SupportIR`, `SupportPlanIR`,
`SupportGeometryIR`, `SupportAnalysisIR`, …). A sub-IR
owner bumping its own schema therefore requires no manifest-bound edits while
the global `SliceIR` is unchanged, and no per-subIR compatibility enforcement
exists or is implied by those bumps — the only IR gate at load is the
single global range check. For example packet `orca-feature-gaps_09` bumps
`CURRENT_PERIMETER_IR_SCHEMA_VERSION` to 1.2.0 for the additive
`LoopType::Hole` variant without moving the global `SliceIR` version or any
manifest `min-ir-schema` / `max-ir-schema` range.

### Why `wit-world` is now legacy

The manifest `wit-world` key is legacy tolerated-and-ignored metadata. The parser tolerates the
key in legacy manifests and ignores it; new manifests do not need it. The canonical stage
ID selects the package, and typed instantiation checks the package identity against the
guest component — compatibility is established by the qualified per-stage package export
(`slicer:<package>/<interface>@<version>#run`) during typed instantiation, never by the
manifest key.

The old key could not enforce the version it appeared to describe. It was an exact-string
allowlist claim, while the package version was not mechanically checked against a guest
component. The per-stage shape fixes that: a declaration such as
`package slicer:layer-perimeters@1.0.0;` gives the stage package a versioned identity, and
the resulting qualified export carries `slicer:layer-perimeters/perimeters@1.0.0#run` for
wasmtime to check. The version now lives in the package identity, not in manifest metadata.

What actually enforces compatibility today:

| Guard | Catches |
|---|---|
| wasmtime typed instantiation (`crates/slicer-wasm-host/src/dispatch.rs`) | Structural export/signature mismatch, at first dispatch |
| `cargo xtask build-guests --check` | Stale in-tree guest (artifact verification — decodes embedded WIT world and compares against canonical), and guest-lockfile divergence within a semver-compatibility line (remedy: `--sync-locks`) |
| `[compatibility]` min/max-ir-schema (`crates/slicer-scheduler/src/validation.rs`) | IR range, fatal at startup |

The package version is therefore load-bearing for `bindgen!`/`generate!` resolution and
component export matching. That reasoning is recorded in
`docs/adr/0044-wit-world-version-is-not-an-identity-token.md`, and the decision to
restructure is `docs/adr/0045-per-stage-versioned-interfaces-over-monolithic-tier-worlds.md`.

---

## Preparation capability pilot composition

**PILOT evidence only — not production availability.** Packet
`layer-module-preparation_02_preparation-capability-pilot` proves composition
with controlled fixtures; it does not activate production preparation.

The canonical `slicer:layer-preparation@1.0.0` package lives in
`crates/slicer-schema/wit/deps/layer-preparation/layer-preparation.wit`.
Its imported `preparation-types` interface owns the host resources:

| Resource | Pilot surface |
|---|---|
| `print-preparation-input` | `read-fixture` (pilot-only transport) |
| `prepared-plan-output` | `put` (one complete, unique named piece) |
| `prepared-plan-view` | `open` |
| `prepared-piece` | `len`, bounded `read` |

The defining interface is imported, never exported: resource identity remains
host-owned. `plan-access.current()` reuses that same `prepared-plan-view`,
without redeclaring it. The `preparation-error` variants are `not-ready`,
`invalid-name`, `duplicate-name`, `poisoned-output`, `range-error`,
`arithmetic-overflow`, and `access-denied`.

The exported `prepare.prepare-print(input: print-preparation-input, output:
prepared-plan-output) -> result<_, slicer:common/module-errors.module-error>`
reuses the existing `module-error` identity. Its qualified export is
`slicer:layer-preparation/prepare@1.0.0#prepare-print`, recorded by
`PREPARATION_QUALIFIED_EXPORT` (`crates/slicer-schema/src/lib.rs`).

Nine `prepared-<ordinary-world>` worlds compose the ordinary world through
`include slicer:<pkg>/<world>@<version>;`, then `import preparation-types;`,
`import plan-access;`, and `export prepare;`. The observed set exactly matches
`STAGES` rows with `tier_id == TIER_LAYER` and nonempty `wit_package`
(`crates/slicer-schema/src/lib.rs`). Plain worlds, ordinary stage signatures,
and shared imported interfaces remain unchanged. Preparation is a capability,
not a scheduled stage: metadata belongs to the `PreparationExportSchema`
sidecar, not a `StageSpec` row (`crates/slicer-schema/src/lib.rs`).
`resolve_stage_from_world` (`xtask/src/wit_verify.rs`) excludes only the
recognized capability and retains exactly one scheduled-stage candidate;
`compare_worlds` (`xtask/src/wit_verify.rs`) pins the exported preparation
surface in both directions.

Executed pilot evidence: `wasm-tools component wit crates/slicer-schema/wit`
exited 0 and resolved all nine composed worlds. The contract command
`cargo test -p slicer-wasm-host --test contract preparation_pilot_` passed
9 tests, including stage-surface and export-mismatch checks. Its compile matrix
covered 18 plain/prepared scratch crates across native and componentized WASM
(36 configurations), derived from the 9 Layer rows; missing `prepare_print`
on opt-in failed compilation as required. `cargo xtask build-guests --check`
and `cargo build --workspace --tests` both exited 0.

The pre-edit `classic-perimeters.wasm` archive at
`target/preparation-pilot/plain-before.component.wasm` (SHA-256
`6499a7d809a1812bc581adab2bc394ca660f209b0f38b9ce459e9c47c43e5c5c`)
loads through the typed ordinary path with preparation imports registered
alongside the ordinary linker, without a preparation export or parameter.
This archive is a pre-edit snapshot, never a freshly rebuilt replacement.

**Amendment (2026-12-04).** The gitignored archive cannot exist on a clean
checkout and its recorded SHA cannot be reproduced, so the remaining
`preparation-test-fixtures` contract tests (`preparation_transport_tdd`) load a
committed frozen plain-world component instead:
`crates/slicer-wasm-host/tests/fixtures/plain-layer-perimeters.component.wasm`
(SHA-256 `d2088da81d881973f7a35cf9a80bf12bc616feff5f3276d3a277d6c047b023e2`,
receipt `plain-layer-perimeters.receipt.md` beside it). It is likewise never
rebuilt into compatibility; `plain_artifact_and_stage_bindings` checks its
digest.

**Scope boundary:** controlled-fixture evidence only. Row 03 still owns
production declaration parsing/validation and normalized host storage;
test-local staging and `read-fixture` are not that production API. Row 04 owns
typed whole-print input projections; row 05 owns scheduling, selection,
override, and cancellation lifecycle activation; row 06 owns diagnostic/visual
projections. None is marked complete here. No lightning algorithm, migration,
or parity claim is made. Allocator/process overhead and process peak memory
are **UNMEASURED**; no latency acceptance threshold is claimed.

## Preparation declaration and frozen capability validation

`parse_preparation_declaration` (`crates/slicer-scheduler/src/preparation.rs`)
reads optional `[preparation]` metadata. `interface` must equal
`slicer:layer-preparation/prepare@1.0.0` exactly: a package, world, unqualified
name, or another version is not accepted. `input_reads` is required, even if
empty; `views` is optional and defaults to empty. Both arrays preserve exact,
nonempty string names and reject duplicates. No other keys are accepted.
`PreparationDeclaration` (`crates/slicer-schema/src/preparation.rs`) has private
fields exposed through `interface()`, `input_reads()`, and `views()`.

Parser failures are `InvalidTable`, `MissingInterface`, `UnsupportedInterface`,
`MissingInputReads`, `InvalidInputRead`, `DuplicateInputRead`, `InvalidViewName`,
`DuplicateViewName`, and `UnknownKey`. Artifact validation is bidirectional:
a declaration without its capability is `MissingExport`; a capability without
a declaration is `UndeclaredExport`. Incompatible compiled metadata, signatures,
or resource identity produce `IncompatibleExport`; non-Layer capability bindings
produce `UnsupportedStage`. These are `PreparationDeclarationError` variants,
wrapped by the host's `PreparationFailure::Declaration`.

Native freezing accepts one paired `NativePreparationArtifact`: `Plain` or
`Prepared`, not a separately selected preparation provider. The ordinary entry
and preparation metadata therefore belong to the same selected artifact.
`freeze_wasm` (`crates/slicer-wasm-host/src/preparation.rs`) also validates the
ordinary Layer stage and the typed composed component indices before a binding
can invoke preparation. Export-name presence alone is insufficient: the composed
typed world must match its ordinary signatures and host-owned resource identities.
Ordinary artifacts without a preparation declaration retain ordinary binding;
their worlds do not acquire mandatory preparation parameters or exports.

## Typed whole-print preparation input permissions

Production `[preparation].input_reads` accepts exactly these snake_case tokens:
`layer_plan`, `slices`, `region_map`, `mesh`, `selected_targets`,
`surface_classification`, `surface_classification_optional`, `seam_plan`,
`seam_plan_optional`, `support_analysis`, `support_analysis_optional`,
`support_geometry`, `support_geometry_optional`, `support_plan`, `support_plan_optional`.
Required/optional alternatives for one product are mutually exclusive:
`InvalidInput { detail }` names both conflicting tokens; unknown strings yield
`UnsupportedRead { read }`. Row 03's recognized pilot token `fixture` remains
syntactically accepted, with no production prerequisite or grant effect; fixture
reads enable only in row 03's feature-gated controlled input mode.

| Operations | Required declaration / committed input |
|---|---|
| `layer_count`, `layers` | `layer_plan` |
| `regions` | `slices` |
| `region_configs` | `region_map`; exact authoritative map/config |
| `mesh_objects`, `mesh_vertices`, `mesh_triangles`, `mesh_queries` | `mesh` |
| `selected_targets` | `selected_targets`; shared selection projection and matching frozen owner |
| `surface_objects`, `surface_layers` | `surface_classification` or `surface_classification_optional` |
| `seams` | `seam_plan` or `seam_plan_optional` |
| `support_analysis` | `support_analysis` or `support_analysis_optional` |
| `support_geometry` | `support_geometry` or `support_geometry_optional` |
| `support_plan` | `support_plan` or `support_plan_optional` |

Required products must exist: absence yields `MissingRequired { read }` at
`from_committed` (`crates/slicer-wasm-host/src/preparation_input.rs`), before
any invocation or transaction. Constructor/`from_committed` rejection has zero
invocation markers and no transaction. Handler rejection (undeclared, foreign,
or disposed resource; bad range; unknown query object; checked overflow) occurs
inside an already-entered invocation: markers are nonzero and the exact error is recorded.

`slicer_schema::preparation::PreparationInputError` maps one-to-one to the new
WIT `preparation-input-error`: `AccessDenied` → `access-denied`, `RangeError` →
`range-error`, `ArithmeticOverflow` → `arithmetic-overflow`, `MissingRequired { read }` →
`missing-required(string)`, `UnsupportedRead { read }` → `unsupported-read(string)`,
`InvalidInput { detail }` → `invalid-input(string)`, `UnknownObject { object_id }` →
`unknown-object(string)`, `SelectionRejected { detail }` → `selection-rejected(string)`.
Payload text is preserved, including the original stage or full missing key.
A read error never poisons output: `PoisonedOutput` remains exclusively row 03's
output-writer fault contract. Preparation-call ordinary host-services mesh adapters
gate `mesh` identically; ordinary-call behavior is unchanged. Grants are checked
before existence/range lookup. Granted optional absence is `None`; present-empty
is `Some(empty)`, never flattened. No method exposes `PerimeterIR`, `InfillIR`,
`SupportIR`, `LayerCollectionIR`, or provider plan ids.

### Preparation diagnostic projection transport (Normative)

The `slicer:layer-preparation@1.0.0` package gains typed diagnostic projection
transport only through growth of its imported `preparation-types` interface.
The canonical source is
`crates/slicer-schema/wit/deps/layer-preparation/layer-preparation.wit`:

```wit
record preparation-projection-polygon {
    polygon: ex-polygon,
    filled: bool,
}

variant preparation-projection-geometry {
    point(point2),
    polyline(list<point2>),
    polygon(preparation-projection-polygon),
}

record preparation-projection-primitive {
    id: string,
    global-layer-index: u32,
    class: string,
    label: option<string>,
    geometry: preparation-projection-geometry,
}

record preparation-projection-scene {
    scene-id: string,
    view: string,
    classes: list<string>,
    primitives: list<preparation-projection-primitive>,
}

resource preparation-projection-output {
    requested-views: func() -> result<list<string>, preparation-projection-error>;
    publish: func(scene: preparation-projection-scene) -> result<_, preparation-projection-error>;
}

resource prepared-plan-output {
    /// Publish one complete, unique named piece into staging.
    put: func(name: string, bytes: list<u8>) -> result<_, preparation-error>;
    projection: func() -> result<option<preparation-projection-output>, preparation-projection-error>;
}
```

`point2` is the canonical `slicer:types/geometry.point2`; `ex-polygon` is the
single `slicer:ir-handles/ir-handles@2.0.0` re-export already in scope in
`preparation-types`. All projection coordinates are exact integer units
(1 unit = 100 nm); no float millimetre value crosses this boundary.

`preparation-projection-error` is the diagnostic error domain and has variants
`access-denied`, `not-requested`, `undeclared-view`, `duplicate-scene`,
`missing-scene`, `invalid-reference`, `invalid-shape`, `invalid-coordinate`,
`arithmetic-overflow`, and `poisoned-output`. It maps one-to-one to
`PreparationProjectionError` (`crates/slicer-schema/src/preparation.rs`) through
`wit_variant`. Opaque-plan failures continue to use `preparation-error`;
diagnostic failures never use that domain.

`prepared-plan-output.projection()` acquires the optional, host-provided
`preparation-projection-output` for the active preparation invocation. The
resource is imported, never exported: the guest has no resource declaration for
it, and the SDK retains no raw resource index. `requested-views()` returns the
exact declared view names requested for this invocation; `publish(scene)` stages
one complete scene for a requested view.

**Package version.** The package declaration stays
`package slicer:layer-preparation@1.0.0;`. Only the imported `preparation-types`
interface grows: new records, one geometry variant, one imported resource, and
one method on the existing host-provided `prepared-plan-output`. The exported
`prepare` interface, `plan-access`, and the
`prepare-print(input: print-preparation-input, output: prepared-plan-output) ->
result<_, slicer:common/module-errors.module-error>` signature are unchanged.
Every committed guest manifest keeps
`[preparation] interface = "slicer:layer-preparation/prepare@1.0.0"` valid;
there is no new `[preparation]` key, and the exact-version rule in
"Preparation declaration and frozen capability validation" plus the existing
`views` declaration are unchanged. The composed gate is the proof: every
`prepared-<ordinary-world>` world resolves through
`wasm-tools component wit crates/slicer-schema/wit`, and `compare_worlds`
(`xtask/src/wit_verify.rs`) pins the exported preparation surface in both
directions while existing guests link against a superset of host-provided
imports. A hypothetical `slicer:layer-preparation@1.1.0` package with a
manifest compatibility rule is a rejected out-of-scope alternative, never
current behavior; it would be required only if that composed gate failed.

**Metadata-only opaque-plan boundary.** The host never parses, decodes, or
infers geometry from `prepared-plan-output.put` payloads, and the projection
path reads only typed metadata supplied by the module. A projection is a typed
diagnostic sidecar, not a view of private plan state: it grants no read or write
access to another module's plan, and a whole-print scene may legitimately
reference context layers where its owner is not selected. Accepted scenes are
validated into immutable `CommittedPreparationProjection` values
(`crates/slicer-wasm-host/src/preparation_projection.rs`: typed scene DTO, owner
module id, logical diagnostic bytes, host-attached committed schedule Z) and
staged in the same preparation transaction as the opaque pieces. At finish, one
atomic commit publishes pieces, metadata, and diagnostics together; a typed
diagnostic rejection or a missing scene rejects the whole publication.

**Validation and identity.** One scene is allowed per requested declared view
per owner. An empty or duplicate scene id, class id, or primitive id, a class
not listed in `classes`, or a `global-layer-index` absent from the committed
schedule is `invalid-reference`; publishing a second scene for the same view is
`duplicate-scene` regardless of scene id. The host attaches finite, nonnegative
schedule Z and never accepts module-authored Z. Geometry is validated without
repair or normalization: a polyline is open with at least two distinct
consecutive vertices; a polygon has a simple CCW contour and simple, strictly
contained, non-intersecting CW holes, each with at least three distinct vertices
and nonzero signed area; touching, crossing, self-crossing, and degenerate rings
are `invalid-shape`. Checked `i128` predicates report `invalid-coordinate` on
overflow; diagnostic byte/count overflow is `arithmetic-overflow`. No arbitrary
coordinate or scene-size quota exists, and an explicitly completed scene with an
empty `primitives` list is valid. A requested view with no scene is
`missing-scene` at finish, including when `projection()` was never called. An
original module error or trap wins over a diagnosed sink poison.

The projection resource is bound to the same host-table `PreparationOwner` as
its `prepared-plan-output` and to the active call's identity. `projection()`
rechecks owner, liveness, and active call identity; `requested-views()` and
`publish()` additionally require the staging phase. A foreign owner, a disposed
store, a sink used outside its invocation, or any access after finish/abort
returns the WIT `access-denied` (`PreparationProjectionError::AccessDenied`)
without mutating or poisoning the foreign owner's transaction. A rejected
`requested-views()` or `publish()` call is sticky: the transaction records the
first `preparation-projection-error`, later calls on that sink return
`poisoned-output`, and the transaction cannot reach Ready even if the module
catches the error.

Diagnostic accounting is a separate sidecar,
`PreparationDiagnosticAccounting { staged_bytes, retained_bytes,
published_scenes }` (`crates/slicer-wasm-host/src/preparation_projection.rs`).
It counts logical diagnostic bytes only: UTF-8 scene/view/class/id/label bytes,
16 bytes per `point2`, 4 bytes per `global-layer-index`, and 1 byte per geometry
tag or `filled` flag, each counted once per stored occurrence. It excludes
`Vec`/`Arc`/allocator overhead, prepared-piece payload bytes, prepared-piece
names, and ordinary transferred-byte totals. Success moves staged bytes to
retained bytes; abort or disposal clears staged and retained bytes, while
`published_scenes` remains the cumulative count of accepted publications.

## `deps/types.wit`

**Source of truth:** `crates/slicer-schema/wit/deps/types.wit` (package
`slicer:types`, interface `geometry`). Read that file for the exact record and
variant definitions; the notes below are the contract points that the file
alone does not spell out.

The `geometry` interface defines the shared geometric primitives: `point2`
(scaled `s64` integer coordinates — 1 unit = 100 nm), `point3` /
`point3-with-width` (millimeter `f32`), `bounding-box2` / `bounding-box3`,
`polygon`, `ex-polygon`, `extrusion-path3d`, the `extrusion-role` variant, and
`semver`.

The current `point3-with-width` record has eight fields: `x`, `y`, `z`,
`width`, `flow-factor`, `overhang-quartile`, `dist-to-top-mm`, and
`overhang-distance-mm`. The first five are millimeter `f32` geometry/flow
values; `overhang-quartile` is the optional wall-family classification;
`dist-to-top-mm` is the per-point support-planner distance from the point to
the top of its support column; and `overhang-distance-mm` is the optional
signed perpendicular distance in millimeters from the point to the previous
layer's slice boundary, normalised by `boundary_offset` where
`boundary_offset = 0.5 × width`.

Seam candidates intentionally use the separate six-field
`seam-point3-with-width` record (`x`, `y`, `z`, `width`, `flow-factor`, and
`overhang-quartile`). It does not carry `dist-to-top-mm`; keeping this ABI
shape separate avoids widening the seam record when the support point changes.

The WIT `extrusion-role` variant is **narrower than the Rust `ExtrusionRole`
enum** (`02_ir_schemas.md`). Roles with no dedicated WIT case round-trip
losslessly through reserved `custom(string)` tags:

- `PrimeTower` maps to `custom("slicer.builtin/prime-tower@1")`
- `Skirt` maps to `custom("slicer.builtin/skirt@1")`
- `Brim` maps to `custom("slicer.builtin/brim@1")`
- `InternalSolidInfill` maps to `custom("slicer.builtin/internal-solid-infill@1")`
- `OverhangPerimeter` maps to `custom("slicer.builtin/overhang-perimeter@1")`
- `InternalBridgeInfill` maps to the dedicated `internal-bridge-infill` WIT variant.
- Third-party modules must not mint any reserved `slicer.builtin/…` tag.

The tag constants and marshalling live in `crates/slicer-macros/src/lib.rs` and
`crates/slicer-wasm-host/src/host.rs`.

---

## `deps/config.wit`

**Source of truth:** `crates/slicer-schema/wit/deps/config.wit` (package
`slicer:config`, interface `config-types`).

Two items:

- `config-value` — the variant every config value marshals as: bool, int, float,
  string, float-list, string-list, percent, and float-or-percent forms. Read
  the file for the exact case names and payload types.
- `config-view` — a **read-only** resource, pre-filtered to the module's
  declared reads only. Its `get` / `get-bool` / `get-float` / `get-int` /
  `get-string` accessors each return `option<…>`, and `keys()` lists the
  visible keys. A module can never see a key it did not declare (see
  "Host-Boundary Access Enforcement" above).
  - `get-float-list: func(key: string) -> option<list<f64>>` and
    `get-string-list: func(key: string) -> option<list<string>>` read the whole
    vector for a list-declared key. They never apply the first-element
    envelope the scalar readers use, and they fail closed (`none`) on a scalar,
    an absent key, or a vector with a non-numeric / non-string element, so a
    caller cannot mistake a truncated list for the authored one. SDK wrappers:
    `ConfigView::get_float_list` / `require_float_list`,
    `ConfigView::get_string_list` / `require_string_list`.
  - `for-tool: func(tool-index: u32) -> option<config-view>` and
    `for-extruder: func(extruder-index: u32) -> option<config-view>` return the
    per-logical-tool / per-physical-extruder child view (ADR-0075). A child is
    projected through the **same** manifest `[config.schema]` whitelist as its
    parent, so asking for a tool never widens what the module may read. A child
    is flat: calling `for-tool` or `for-extruder` on it returns `none`, so a
    module cannot walk tool → extruder → tool. An out-of-range index is `none`,
    never a fabricated empty view.

---

## `deps/ir-types.wit`

**Source of truth:** `crates/slicer-schema/wit/deps/ir-types.wit` (package
`slicer:ir-handles@2.0.0`, interface `ir-handles` — the versioned shared core
per `### Shared core and specialist query ownership` above). This is the largest interface in
the contract — the read-view resources (`slice-region-view`,
`perimeter-region-view`, `paint-region-layer-view`), the output-builder
resources (`infill-output-builder`, `perimeter-output-builder`,
`slice-postprocess-builder`, `gcode-output-builder`, `support-output-builder`,
`layer-collection-builder`), the paint types (`paint-semantic`, `paint-value`,
`segment-annotations-*`), the wall types (`wall-loop-view`, `wall-loop-type`
— the WIT mirror of `LoopType`, including the additive `Hole` variant —,
`wall-feature-flag`, `wall-boundary-type`, `material-boundary-segment`), and
the Arachne types
(`extrusion-junction`, `extrusion-line`). It changes often; read the on-disk
file for the current method and field sets rather than relying on a snapshot
here.

Notable records/methods worth surfacing (not obvious from the resource names):
- `slice-region-view` exposes `surface-group: func() -> option<surface-group>`,
  returning the read-side `record surface-group` (`type surface-group-id = u64`;
  fields `id`, `facet-indices`, `z-min`, `z-max`, `area-mm2`, `printable`,
  `shell-count`) — distinct from the smaller write-side `surface-group-proposal`
  (PrePass). Added packet 104.
- `slice-region-view` exposes `prev-layer-boundary: func() -> list<ex-polygon>`,
  returning the previous layer's slice boundary contours for the current
  region.
- `slice-region-view` exposes `top-surface-polygons: func() -> list<ex-polygon>`
  and `bottom-surface-polygons: func() -> list<ex-polygon>`, mirroring
  `SlicedRegion.top_surface_polygons` / `bottom_surface_polygons` (schema
  4.12.0): full-width exposed `stTop` / `stBottom` slice surfaces including the
  wall footprint, with upper/lower-layer coverage excluded (`bottom` excludes
  bottom bridge areas), authored before wall-inset fill partitioning. Empty on
  covered layers.
- `internal-solid-fill` is exposed in the canonical region WIT type and SDK
  view as `internal_solid_fill`.
- `slice-region-view` exposes `internal-bridge-areas: func() -> list<ex-polygon>`
  and `internal-bridge-angles-deg: func() -> list<f32>` (SDK
  `internal_bridge_areas()` / `internal_bridge_angles_deg()`, plus the
  `internal_bridge_angle_deg(index)` fallback helper). The angles are
  index-aligned with the areas, in degrees of line direction (the
  `bridge-orientation-deg` convention); an empty list means every internal
  polygon uses `bridge-orientation-deg`. Both are authored by the host's
  `PrePass::ShellClassification` internal-bridge gate (SliceIR 4.10.0).
- `slice-region-view` and `perimeter-region-view` expose
  `config: func() -> config-view`, providing a per-region config accessor for
  resolved settings inside each region loop. Packet 131 bumps the then-monolithic `world-layer`
  from 2.0.0 to 2.1.0 for this additive contract change.
- `perimeter-output-builder` and `infill-output-builder` both carry
   `set-current-origin: func(object-id: string, region-id: string, variant-chain: list<tuple<string, paint-value>>) -> result<_, string>`,
   which tags the region currently being iterated — full identity, including
   the paint variant chain — so buffered per-region pushes are
   attributed correctly (packet 127, ADR-0022; see the `begin_region` SDK
   method). Widened from the original two-field form by the seam-identity
   change; the builders live in the versioned shared `slicer:ir-handles@2.0.0`
   package (versioned as part of the full-source-variant-chain migration). The
   builder methods above were landed when the package was still unversioned and
   broke the unversioned world in place, a migration now expressed as the
   package's `1.0.0` identity: compatibility is enforced structurally by
   wasmtime typed instantiation at first dispatch, and every
   guest must be rebuilt (`cargo xtask build-guests`).
- `support-output-builder` also carries
  `set-current-origin: func(object-id: string, region-id: string, variant-chain: list<tuple<string, paint-value>>) -> result<_, string>`,
  which tags the support region currently being iterated so buffered per-region pushes
  are attributed correctly (packet 205c; see the `begin_region` SDK method).
- `perimeter-region-view` exposes
  `variant-chain: func() -> list<tuple<string, paint-value>>`, mirroring
  `slice-region-view`; guests forward it through `begin_region`. The
  `prior-infill-region` record carries `variant-chain` as a field so the
  infill linker can re-attribute its re-emitted paths to the source variant.
- `perimeter-region-view` also exposes `z: func() -> f32`,
  `effective-layer-height: func() -> f32`, `top-shell-index: func() -> option<u8>`
  and `bottom-shell-index: func() -> option<u8>` (packet 63), each mirroring the
  matching `slice-region-view` accessor. The host fills them at the
  `Layer::InfillPostProcess` enrichment points — `z` from the current layer's
  `SliceIR.z` (a `SlicedRegion` carries no `z`), the other three from the
  matching `SlicedRegion` — and every other stage leaves them at `0.0` /
  `None`. `infill-gap-fill` is the concrete consumer: `z` stamps the appended
  paths, `effective-layer-height` is canonical `Flow::height()` for the band and
  width conversions, and the shell indices distinguish `stTop` / `stBottom`
  from `stInternalSolid`.
- `slice-region-view` also exposes additive infill-combination accessors
  (packet `orca-feature-gaps_45_object-level-shell-infill-planning`):
  `sparse-infill-height-mm: func() -> option<f32>`,
  `combined-sparse-infill-areas: func() -> list<ex-polygon>`, and
  `sparse-infill-void-areas: func() -> list<ex-polygon>`, mirroring the
  `SlicedRegion` carriers of the same names (schema 4.12.0). Existing accessors
  are unchanged, and `preparation-region` carries the same three fields so
  whole-print preparation (lightning-infill) observes the post-combination
  sparse domain and height metadata.
- `slice-region-view` and `perimeter-region-view` both expose
  `raft-fill: func() -> list<ex-polygon>` (packet 240a), mirroring
  `SlicedRegion.raft_fill`. The `raft-default` module writes raft polygons through
  `infill-output-builder::push-raft-fill`; the host commits them to
  `SlicedRegion.raft_fill`, and these accessors return the committed polygons on
  applicable raft layers. Layers without committed raft fill return an empty list.
- `paint-region-layer-view` exposes `is-raft: func() -> bool`
  (packet 240a; retained on the core view — a guest's only way to tell a raft
  layer from a model layer). The print-wide `raft-plan` read MOVED to the
  support specialist with the full-source-variant-chain migration:
  `support-query-view.raft-plan: func() -> option<raft-plan-view>`
  (`crates/slicer-schema/wit/deps/support-queries/support-queries.wit`), where
  `raft-plan-view` is declared **locally** in that specialist package — there
  is no cross-world import — and mirrors `RaftPlan`'s four fields:
  `raft-layers: u32`, `raft-first-layer-density: f32`, `base-raft-layers: u32`,
  `interface-raft-layers: u32`. `is-raft` remains threaded through the host,
  the macro guest shim, and the SDK on both the wasm and the native leg; the
  raft-plan read is threaded to consuming stages through the
  `support-query-view` resource instead.

### Paint values on guest outputs (Normative)

`variant paint-value` has no `custom` case, and is not widened. Every
guest-to-host conversion of a `PaintValue::Custom` (`set-current-origin`,
`region-key.variant-chain`, seam-plan and support-plan `variant-chain`,
`wall-feature-flag.custom`) makes the stage export return
`module-error { code: 12, fatal: true }`. Native (integrated) modules return the
same error. `region-key` in that list is the `ir-handles` record. Two outputs are
exceptions: the finalization world's local `region-key` has no `variant-chain`
field, so the WASM glue silently drops the chain without an error (the native
builder keeps it), and slice-postprocess segment-annotation updates are drained
by neither leg. The rule, its two messages, and the open host-to-guest follow-up are
in `docs/02_ir_schemas.md` § "`PaintValue::Custom` on module outputs".

### Infill output builder raft fill (Normative — packet 240b)

`infill-output-builder` exposes the additive
`push-raft-fill(polygons: list<ex-polygon>) -> result<_, string>` method. Each
call is correlated with the current region by `set-current-origin`; the host
and SDK native leg mirror the same builder contract. The host delivers the
polygons into the per-region `SlicedRegion.raft_fill` carrier without a
`SliceIR` schema-version bump.

Two contract points that the file alone does not state are the ID
canonicalization rule and the wall-loop flag invariant below.

### Infill output builder narrow internal-solid fill (Normative — packet 64)

`infill-output-builder` exposes the additive
`push-narrow-internal-solid-fill(polygons: list<ex-polygon>) -> result<_, string>`
method, and `prior-infill-region` carries
`narrow-internal-solid-fill: list<ex-polygon>`. The `Layer::Infill`
internal-solid holder publishes canonical `split_solid_surface`'s narrow part
here (the area it filled with `FillConcentricInternal`), so `infill-gap-fill` can
exclude that exact area; every `Layer::InfillPostProcess` module re-emits the
bucket verbatim under ADR-0028's full re-emit contract. Both producer-boundary
emptiness predicates count it, so a polygon-only output is not the empty case.

The record field is a breaking shared-type change, so `slicer:ir-handles` majors
to `2.0.0` and `slicer:layer-infill-postprocess` majors to `2.0.0` (ADR-0045:
only the packages that changed). `layer-preparation` keeps `1.0.0` while its
`include` moves to `infill-postprocess-module@2.0.0`, and `layer-infill` keeps
`2.0.0`. Every guest is rebuilt.

### ID canonicalization

- `region-id` string must carry canonical decimal `u64` representation from host IR.
- Any non-canonical `region-id` observed at a module boundary is a fatal contract error.
- Modules must treat IDs as opaque tokens and must not derive ordering from lexical string comparison.

### Wall Loop Flag Invariant

- `wall-loop-view.feature-flags` is required and must remain parallel to `path.points`.
- For segment-level behavior, segment `i -> i+1` reads `feature-flags[i]`.
- Host-side debug validation should enforce `feature-flags.len() == path.points.len()` at module boundaries.
- A module that changes path cardinality must also update `feature-flags` cardinality in the same write.

---

## `host-api.wit`

There is **no `host-api.wit` file.** The host-service functions a module
imports live in `crates/slicer-schema/wit/deps/common.wit`, package
`slicer:common`, split across three interfaces:

- `host-services` — logging (`log`), mesh queries that keep mesh data host-side
  (`raycast-z-down`, `raycast-z-up-hit`, `raycast-z-up-hit-batch`,
  `surface-normal-at`, `object-bounds`), host-side Clipper2
  geometry ops (`clip-polygons`, `offset-polygons`, `simplify-polygon`), the
  host-only-algorithm bridges (`medial-axis`, `generate-arachne-walls`), and
  `now-us` and `tool-count`. Modules import it as
  `slicer:common/host-services`.
  - `tool-count: func() -> u32` — returns the number of configured
    tools/filaments for the current print (minimum 1), so a module can
    range-check an authored per-path tool index before emitting it. SDK
    wrapper: `slicer_sdk::host::tool_count()`.
    The count is **host-computed** from authored evidence — explicit scope
    indices, the authored length of per-tool / per-extruder arrays, and the
    tool indices the model references — so it is truthful even for a module
    that declares no per-filament key at all. A module no longer has to declare
    `filament_density` to get a real answer, which is what made the old
    `derive_tool_count` stand-in unsound.
  - `extruder-count: func() -> u32` — number of physical extruders (minimum 1),
    canonical `Print::extruder_count`. Distinct from `tool-count`: several
    logical tools may share one extruder. SDK wrapper:
    `slicer_sdk::host::extruder_count()`.
  - `extruder-for-tool: func(tool-index: u32) -> option<u32>` — the physical
    extruder printing that logical tool, resolved through the authored
    `filament_map`. `none` for a tool this print does not model on a
    multi-extruder machine; on a single-extruder machine every tool maps to
    extruder 0, matching canonical `Print::get_extruder_id`. SDK wrapper:
    `slicer_sdk::host::extruder_for_tool()`.
  - `offset-polygons` and `offset-request` carry `arc-tolerance-mm: f32` in
    millimeters; the value is passed through unchanged.
  - `simplify-polygon` carries `tolerance-mm: f32`, and the argument is
    implemented, not reserved: a positive tolerance runs Douglas-Peucker,
    while a zero, negative or `NaN` tolerance takes the exact collinear
    drop. Both branches are owned by
    `slicer_core::polygon_ops::simplify_polygon_mm`
    (`crates/slicer-core/src/polygon_ops.rs`), which the host impl and the
    native SDK arm both delegate to, so the guest, the host and native
    builds cannot drift apart. SDK wrappers:
    `slicer_sdk::host::simplify_polygon()` and
    `slicer_sdk::host_batch::simplify_polygon_batch()`; the batch form
    (`simplify-polygon-batch`) applies the same rule per item, each
    `simplify-request` carrying its own `tolerance-mm`, and returns one
    result per request in request order.
- `module-errors` — the shared `module-error` record. Every world imports it as
  `slicer:common/module-errors.{module-error}` rather than redefining it.
- `profiling` — the optional fuel-based profiling marks and scope registration
  imported by the versioned worlds.

The host-only-algorithm bridges exist because a guest cannot link `host-algos`
code (rayon + boostvoronoi are `cfg(not(target_arch = "wasm32"))` only): the
function runs host-side and only the result crosses the WASM boundary.
`generate-arachne-walls` returns a `(toolpaths, inner-contour)` pair, not a
single list. Read `common.wit` for the exact signatures.

### `arachne-params` record

`generate-arachne-walls` takes an `arachne-params` record (defined in the
`common.wit` `host-services` interface, mirroring
`slicer_core::arachne::pipeline::ArachneParams` field-for-field, packet 112
Step 9A). Every distance/width field is in millimeters. `wall-sequence` is the
three-state WIT enum `inner-outer`, `outer-inner`, or `inner-outer-inner`.
The perimeter module resolves the existing `wall_sequence` config and the
SDK/WASM host transports that resolved enum unchanged; the host algorithm does
not re-read module config. The perimeter module owns final `WallLoop` order,
including finalized Arachne region ordering, and path optimization preserves
that committed wall subsequence while optimizing permitted travel. This
boundary documentation records the implementation contract; packet closure
remains subject to the packet's final acceptance ceremony.

The three layer-position bool fields are **G10 plumbing; set by the module
from region top/bottom metadata**:

- `is-initial-layer: bool` — true when the region is on the first printed
  layer (`layer-index() == 0`).
- `is-bottom-layer: bool` — true when the region is the bottom of a shell
  (derived from `SliceRegionView` bottom metadata).
- `is-topmost-layer: bool` — true when the region is the topmost solid shell
  layer (derived from `SliceRegionView` top metadata; G10). Together with
  `is-bottom-layer` it lets `remove_small_lines` express OrcaSlicer's
  `is_top_or_bottom_layer` lenient-threshold condition instead of keying only
  on `is-initial-layer`.

---

## Per-stage layer WIT packages

The eight layer stages each have one versioned package, one world, and one exported
`run` function. A module implements only the package selected by its `[stage] id`:

| Stage | Source package | Package identity |
|-------|----------------|------------------|
| `Layer::Perimeters` | `deps/layer-perimeters/layer-perimeters.wit` | `slicer:layer-perimeters@1.0.0` |
| `Layer::PerimetersPostProcess` | `deps/layer-perimeters-postprocess/layer-perimeters-postprocess.wit` | `slicer:layer-perimeters-postprocess@1.0.0` |
| `Layer::Infill` | `deps/layer-infill/layer-infill.wit` | `slicer:layer-infill@2.0.0` |
| `Layer::InfillPostProcess` | `deps/layer-infill-postprocess/layer-infill-postprocess.wit` | `slicer:layer-infill-postprocess@2.0.0` |
| `Layer::Support` | `deps/layer-support/layer-support.wit` | `slicer:layer-support@2.0.0` |
| `Layer::SupportPostProcess` | `deps/layer-support-postprocess/layer-support-postprocess.wit` | `slicer:layer-support-postprocess@2.0.0` |
| `Layer::PathOptimization` | `deps/layer-path-optimization/layer-path-optimization.wit` | `slicer:layer-path-optimization@1.0.0` |
| `Layer::AnchoredEvents` | `deps/layer-anchored-events/layer-anchored-events.wit` | `slicer:layer-anchored-events@1.0.0` |

The `layer-infill` and `layer-support` identities moved from `1.0.0` to
`2.0.0` with the full-source-variant-chain migration (the stages gained
specialist query imports/`run` parameters; incompatible old components reject
at typed instantiation with no runtime adapter).

Read the on-disk package for each stage's exact parameter list and return type. The
`layer-infill@2.0.0` `run` signature is
`run(layer-index, regions: list<slice-region-view>, paint: paint-region-layer-view, support-queries: own<support-query-view>, output: infill-output-builder, config: config-view) -> result<_, module-error>`
(`deps/layer-infill/layer-infill.wit`): the core paint view plus the
specialist own-handle from `slicer:support-queries@1.0.0`, which delivers
committed support-plan reads keyed by full source origin. The handle sits between
the paint view and the `infill-output-builder`. `slicer:layer-support@2.0.0` also takes
`own<support-query-view>` and the handle sits
between its paint view and the `support-output-builder`.
Only these two stage packages import specialist
packages; all other stages import the core `slicer:ir-handles@2.0.0` alone.
The `layer-infill-postprocess` package retains the read-only `prior-infill`
view of the committed `InfillIR`, and its commit is REPLACE — the module must re-emit
every path it wants kept.

### `layer-collection-builder` resource (packet 32)

Available to `Layer::PathOptimization` modules. Replaces the previous reserved-future placeholder.

**Source of truth:** `crates/slicer-schema/wit/deps/ir-types.wit`. The resource and the
`ordered-entity-view` record are defined there.

The `layer-collection-builder` resource exposes `set-entity-order` and
`get-ordered-entities`; `ordered-entity-view` carries the entity index, tool,
region key, role, endpoints, and point count. Read the source for the exact
field order and signatures.

`ordered-entity-view.tool-index: u32` is the first-class tool selector from the
region_id↔tool split. The `path-optimization` guest reads it (via SDK
`OrderedEntityView.tool_index`) to cluster entities by tool — **not**
`region-key.region-id`, which is now a pure region identity.

`set-entity-order` accepts `(entity-index, reverse-direction)` tuples. Setting `reverse-direction = true` flips the path's point order at apply time. Host rejects entries that reference unknown `entity-index` values or include duplicates; either condition produces an `Err(string)` diagnostic with no mutation.

PathOptimization output contract restricts builder usage to this resource and the existing `push-tool-change` / `push-comment` / `push-raw` methods. `push-move` / `push-retract` / `push-unretract` / `push-fan-speed` / `push-temperature` remain rejected at the host boundary (see Path Optimization Output Contract below).

### Anchored event contract (additive)

The WIT boundary carries anchored execution through additive records in
`deps/ir-types.wit`. These records describe anchored entities, their planar or
Z-spanning geometry, capability declarations, provenance, path points, and
ordered event collections. The anchor field is named
`anchor-global-layer-index` in WIT (kebab-case); it identifies the global layer
whose ordinary model event anchors the collection.

The SDK exposes the corresponding anchored collection builder API in
`crates/slicer-sdk/src/layer_collection_builder.rs`. Host validation and
ordering remain authoritative: a collection is committed as one event, and
the additive WIT records do not change the existing layer collection schema
version or ordinary builder contract.

One ordered-event collection proposal is allowed per dispatch. A second
proposal rejects the dispatch without committing the first; no proposal yields
no commit and leaves the arena unchanged. The wasm and native dispatch legs
must produce equal `LayerStageCommit::AnchoredEvents` values.

### Lightning accessor retirement

The legacy path is retired.
The selected `com.core.lightning-infill` artifact plans during `prepare_print` from typed committed
regions, region configs, and layer plan, publishing one private `lightning-layer-{global_layer_index}` piece per schedule layer.
Ordinary `Layer::Infill` consumers require and decode their own layer's piece through the module's decoder.
Deleted surfaces are `commit_lightning_tree_ir_builtin`, `PrePass::LightningTreeGen` and its `STAGE_ORDER` entry,
`BlackboardPrepassSlot::LightningTreeIR`, `BlackboardError::LightningTreeGeneration`,
public `LightningTreeIR`/`LightningTreeEntry`/`CURRENT_LIGHTNING_TREE_IR_SCHEMA_VERSION`,
the `lightning-tree-segments` WIT method and whole `slicer:lightning-queries` package,
and SDK `lightning_tree_segments_for`/`with_lightning_tree_ir` accessors.
Plan types live only as module-private `KernelPlan`/`PlanEntry`, never public IR.
`docs/feasibility-probes/` is a stale historical mirror outside the live contract and is not regenerated.
This records behavioural equivalence to the pre-migration producer: ownership moves with no intended output change,
not a canonical-parity claim; the recorded Gate A/B outcomes remain unchanged.

---

## Per-stage prepass WIT packages

The six module-implementable prepass stages use five versioned packages (the two
slice-mutator stages share one). Their output resources live in imported
`<iface>-types` interfaces, while the exported interface contains the single
`run` function:

| Stage | Source package | Package identity |
|-------|----------------|------------------|
| `PrePass::MeshAnalysis` | `deps/prepass-mesh-analysis/prepass-mesh-analysis.wit` | `slicer:prepass-mesh-analysis@1.0.0` |
| `PrePass::LayerPlanning` | `deps/prepass-layer-planning/prepass-layer-planning.wit` | `slicer:prepass-layer-planning@3.0.0` |
| `PrePass::SeamPlanning` | `deps/prepass-seam-planning/prepass-seam-planning.wit` | `slicer:prepass-seam-planning@1.0.0` |
| `PrePass::SupportGeometry` | `deps/prepass-support-geometry/prepass-support-geometry.wit` | `slicer:prepass-support-geometry@2.1.0` |
| `PrePass::SliceTransform` | `deps/prepass-slice-postprocess/prepass-slice-postprocess.wit` | `slicer:prepass-slice-postprocess@1.0.0` |
| `PrePass::SlicePostProcess` | `deps/prepass-slice-postprocess/prepass-slice-postprocess.wit` | `slicer:prepass-slice-postprocess@1.0.0` |

The two slice-mutator stage ids deliberately share one package, interface,
world and qualified export (`slicer:prepass-slice-postprocess/slice-postprocess@1.0.0#run`);
the manifest `[stage].id` selects placement, and the SDK method differs
(`run_slice_transform` vs `run_prepass_slice_postprocess`). The package's view is
whole-print (`SlicePostProcessView`: every committed region across every layer,
object and variant chain) and its output builder is `SlicePostProcessOutput`
(`set_polygons`, `set_uncompensated_polygons`, `set_path_z`).

The `prepass-support-geometry` identity moved from `1.0.0` to `2.0.0` with the
full-source-variant-chain migration: six view records carry the ordered
`variant-chain` field (`support-plan-entry`, `region-support-config`,
`support-geometry-view-entry`, `support-analysis-candidate`,
`support-analysis-geometry-entry`, `support-family-assignment`), the
`region-segmentation-view-entry` gains the
`region-source-origin { region-id, variant-chain }` record and replaces
`region_ids` with the `region-origins: list<region-source-origin>` list (one
full SOURCE origin per row, mirrored SDK-side by `RegionSourceOrigin` /
`region_origins` in `crates/slicer-sdk/src/prepass_types.rs`), and the
`exact-z-support-query.query` seam takes the exact-z four-argument form
`(object-id, region-id, variant-chain, physical-z-mm)`. Incompatible old
components reject at typed instantiation with no runtime adapter.

The shared view records (`mesh-object-view`, `paint-value-view`, `paint-stroke-view`, and
`paint-layer-view`) are defined once in the unversioned flat package
`deps/prepass-types.wit` (`slicer:prepass-types`). Read each stage package for its exact
parameters, view records, and imported output resource.

### `PrePass::LayerPlanning` v3 object configuration (Normative — TASK-566)

`slicer:prepass-layer-planning@3.0.0` retains the layer-planning `objects`,
`output`, and `config` inputs and adds `object-configs:
list<object-layer-config>`. The `object-layer-config` record has exactly these
six fields:

| WIT field | Meaning |
|-----------|---------|
| `object-id` | Stable object identity for the resolved record. |
| `object-height` | Resolved object height in millimetres. |
| `layer-height` | Effective resolved layer height. |
| `first-layer-height` | Effective resolved first-layer height. |
| `support-raft-layers` | Resolved number of raft prefix layers. |
| `layer-zs` | Host-derived object-local top Zs; empty preserves the uniform fallback. |

The host resolves these values before dispatch; the guest receives the typed
record rather than reconstructing namespaced keys.

`PrePass::PaintSegmentation` is host-built-in (packet 97; see
`01_system_architecture.md`) and has no module package or WIT export.

**`PrePass::SeamPlanning` inputs (packets 168 + 178):** the seam-planning
prepass export accepts a `layer-plan: layer-plan-view` parameter — added by
packet 168 as a **required** parameter (a type change to an existing export,
hence a major world-version bump of the then-monolithic `world-prepass`
1.0.0 → 2.0.0) — and per packet 178 additionally consumes per-active-region
`SliceIR` geometry via a `seam-planning-view` resource (`SeamPlanningView`),
which carries per-region identity (`global-layer-index`, `object-id`,
`region-id`, `variant-chain`), Z/height, ex-polygons, segment annotations,
and scoring width. Packet 178's further type change major-bumped
`world-prepass` to 3.0.0; since packet 164 the canonical contract is the
per-stage package `slicer:prepass-seam-planning@1.0.0`, whose `run` takes
`objects`, `layer-plan`, `output`, `config`, and `region-input` (see the
on-disk WIT).

### `PrePass::LayerPlanning` raft prefix (Normative — packet 240a)

`layer-proposal`
(`crates/slicer-schema/wit/deps/prepass-layer-planning/prepass-layer-planning.wit`)
carries `is-raft-prefix: bool`, set on **both** harvest legs and harvested into
`GlobalLayer.is_raft`. It marks membership of the positive raft offset band —
global layer indices `0..support_raft_layers-1`, with model layers shifted to
`support_raft_layers..`. The band must be a contiguous prefix: a non-contiguous
raft prefix is rejected by the shared helper `validate_raft_prefix_contiguity`
(`crates/slicer-wasm-host/src/marshal/in_.rs`). `com.core.layer-planner-default`
emits the band from its declared `support_raft_layers` config key
(`type = "int"`, default `0`). Full semantics: the "Raft substrate" section of
`docs/02_ir_schemas.md`.

### `PrePass::LayerPlanning` sync marker (Normative)

`layer-proposal` also carries `is-sync-layer: bool`, harvested into
`GlobalLayer.is_sync_layer` on **both** harvest legs (`harvest_layer_plan_ir_from`
in `crates/slicer-wasm-host/src/marshal/in_.rs` and
`commit_native_prepass_response_with_inputs` in
`crates/slicer-wasm-host/src/marshal/native.rs`). The planner owns the flag:
`com.core.layer-planner-default` sets it on mixed-height sync planes and never
on raft-band layers. Semantics: docs/01 "Catch-Up Layer Semantics". The field
was added without a package version bump, following the `is-raft-prefix`
precedent; every guest rebuilds because the world changed.

### Support-plan output seam (Normative — Packet 119)

The support-geometry stage package carries branch entries and one optional
configuration-only raft plan through the same output resource:

**Source of truth:** `crates/slicer-schema/wit/deps/prepass-support-geometry/prepass-support-geometry.wit`.
It declares `support-plan-entry`, `raft-plan`, and the
`support-geometry-output` resource with three push methods:
 `push-support-plan-entry`, `push-raft-plan`, and
 `push-diagnostic`. The host harvests the new base-interface role into
 `SupportPlanIR`.

`push-raft-plan` may be called at most once per support-geometry invocation.
The host harvests it into `SupportPlanIR.raft_plan: Option<RaftPlan>`; no call
produces `None`. The current support planner calls it only when
`support_raft_layers > 0`, and the record carries configuration rather than
raft polygons or generated raft layers.

### `support-geometry-output.push-diagnostic` (Normative — Packet 118)

`support-geometry-output` exposes a typed diagnostic method in addition to
`push-support-plan-entry` and `push-raft-plan`:

The source package
`crates/slicer-schema/wit/deps/prepass-support-geometry/prepass-support-geometry.wit`
defines `push-diagnostic`, the five-value `severity-level` enum, and the
`diagnostic` record with severity, module code, optional layer/object scope, and
message.

Field and variant notes (match the on-disk file in
`crates/slicer-schema/wit/deps/prepass-support-geometry/prepass-support-geometry.wit`):

- Field names are kebab-case in WIT (`object-id`), converted to snake_case
  (`object_id`) in the Rust SDK and IR.
- Field order in the record is `severity, code, layer, object-id, message` —
  bindgen-generated structs follow this order; do not reorder.
- The `severity-level` enum has exactly five variants; the WIT order is
  `trace, debug, info, warn, error` (lowest verbosity first).
- `layer: option<s32>` remains signed for historical compatibility with
  layer-scoped support diagnostics and off-grid support identities; the
  positive raft band itself uses non-negative indices. `None` means
  prepass-global diagnostics.
- `code: u32` is module-allocated. The support-planner reserves
  `1000..=1999`; the host does not enforce a range (out-of-range codes pass
  through unchanged).
- `push-diagnostic` is the only new method on `support-geometry-output`;
  no other prepass output builder gains a diagnostic method in Packet 118.

---

## Per-stage postpass + finalization packages (packet 163 pilot)

The previous `world-postpass` and `world-finalization` tier worlds have been
replaced by three per-stage packages. Each pairs an **imported** `<iface>-types`
interface (which holds the resources and plain data types so the host keeps
ownership of them — a resource declared in an *exported* interface would be
guest-owned and would invert `host.rs::postpass_impls` / `finalization_impls`)
with the **exported** interface holding the single `run` func.

The func is named `run`, not `<stage>` — the stage name already lives in the
package and interface, so `slicer:postpass-gcode-postprocess/gcode-postprocess@1.0.0#run`
is the idiomatic component-model spelling (cf. `wasi:cli/run@0.2.0#run`).

### `postpass-gcode-postprocess/postpass-gcode-postprocess.wit`

**Source of truth:** `crates/slicer-schema/wit/deps/postpass-gcode-postprocess/postpass-gcode-postprocess.wit`
(package `slicer:postpass-gcode-postprocess@1.0.0`).

- `interface gcode-postprocess-types` (imported): `gcode-move-cmd`, `retract-mode`
  (`gcode`/`firmware`), `gcode-retract-cmd`, `gcode-fan-speed-cmd`,
  `gcode-temperature-cmd`, `gcode-tool-change-cmd`, `resource gcode-output-builder`
  (with `push-move`/`push-retract`/`push-unretract`/`push-fan-speed`/`push-temperature`/
  `push-tool-change`/`push-comment`/`push-raw`/`push-z-hop`), `variant gcode-command`
  (move / retract / unretract / fan-speed / temperature / tool-change / comment / raw).
- `interface gcode-postprocess` (exported): `run: func(commands: list<gcode-command>,
  output: gcode-output-builder, config: config-view) -> result<_, module-error>`.
- `world gcode-postprocess-module`: imports `slicer:common/host-services`,
  `slicer:common/profiling`, `slicer:config/config-types`, and the local
  `gcode-postprocess-types`; exports `gcode-postprocess`.

### `postpass-text-postprocess/postpass-text-postprocess.wit`

**Source of truth:** `crates/slicer-schema/wit/deps/postpass-text-postprocess/postpass-text-postprocess.wit`
(package `slicer:postpass-text-postprocess@1.0.0`).

- `interface text-postprocess` (exported): `run: func(gcode-text: string,
  config: config-view) -> result<string, module-error>`.
- `world text-postprocess-module`: imports `slicer:common/host-services`,
  `slicer:common/profiling`, `slicer:config/config-types`; exports
  `text-postprocess`. No `<iface>-types` companion — text postprocess takes
  no host-owned resource.

### `finalization-layer-finalization/finalization-layer-finalization.wit`

**Source of truth:** `crates/slicer-schema/wit/deps/finalization-layer-finalization/finalization-layer-finalization.wit`
(package `slicer:finalization-layer-finalization@1.5.0` — 1.4.0 → 1.5.0 added
the additive `entity-mutation` variant `set-contoured-path-points` (ZAA
subdivision permitted on `order_lock`-bearing entities, ADR-0081) and
`finalization-output-builder.config-for-region(region-key) -> option<config-view>`
for per-region config projection; 1.3.0 → 1.4.0 added
the additive `finalization-output-builder.push-point-annotation` method, the
guest channel for the entity-keyed mid-path `LayerCollectionIR.point_annotations`
side table (packet 62, ADR-0080). 1.2.0 → 1.3.0 added
the local view records `travel-move-view`, `retract-mode-view`,
`travel-retract-view` and `entity-speed-profile-view`, and four read-only
`layer-collection-view` accessors: `travel-moves: func`, `retracts: func`,
`speed-profiles: func` and `annotations: func` (reusing `annotation-view`), so
part-cooling can run the canonical layer-time and slowdown model (packet 56);
1.1.0 → 1.2.0 added
`variant-chain` to the local `region-key`, with a local `paint-value` variant
of the same cases as `ir-handles`' (before it the WASM glue dropped a painted
entity's chain in both directions while the native builder kept it); 1.0.0 →
1.1.0 added
the `finalization-output-builder.push-annotation` relay, ticket 47: without it
the WASM drain-back silently dropped `FinalizationOutputBuilder`'s
`push_annotation`/`push_fan_speed` stream — part-cooling's `M106`/`M107` fan
commands — while the native leg merged them via `apply_to`, so the external
leg's emitted G-code carried zero fan commands).

Read `crates/slicer-schema/wit/deps/finalization-layer-finalization/finalization-layer-finalization.wit`
for the exact field order, parameter names, and return types. The imported
`layer-finalization-types` interface owns the read-only layer views and the
mutation resource; its local `region-key` has four fields (`layer-index`,
`object-id`, `region-id`, and the ordered `variant-chain`). `print-entity-view` carries the stable entity ID,
path, role, explicit tool index, region key, and topology order.
`layer-collection-view` exposes the layer metadata plus the motion side tables
`travel-moves` (`travel-move-view`: entity ID and optional x/y/z/f),
`retracts` (`travel-retract-view` with `retract-mode-view` gcode/firmware),
`speed-profiles` (`entity-speed-profile-view`: entity ID and per-point factor
list) and `annotations`. The mutation
variant currently includes speed-factor, flow-factor, point-speed-factor, and
path-point replacement cases.

The exported `layer-finalization` interface has one `run` function receiving
layer views, the output builder, and a config view; the
`layer-finalization-module` world imports the shared host services, profiling,
config, and local types.

`finalization-output-builder.push-annotation` requires the exact manifest write
path `LayerCollectionIR.annotations`, for both comment and raw annotations
(including fan commands). Empty write sets, unrelated field declarations,
and a bare `LayerCollectionIR` declaration do not authorize this operation.
Both transports must report undeclared annotation writes as fatal contract
errors and retain the pre-call layers. Successful WASM pushes record
`LayerCollectionIR.annotations` in the runtime write audit. This maps the
existing annotation operation to its IR carrier; it does not change WIT.

Host validation: the host validates that `entity-id` in `modify-entity`
resolves to a real entity within `layer`; unknown IDs are rejected with an `Err(string)` diagnostic and no mutation. The closure-based API from packet 40 is
superseded by the enum-based mutation API so the contract is fully
serialisable across the WIT boundary.

**Positional insertion and permutation (Packet 58, 2026-05-18)**:
`finalization-output-builder` exposes three additional methods that mirror PathOptimization's `layer-collection-builder` capability surface:

- `insert-entity-at(layer-index, position: u32, path, tool-index, region-key) -> result<_, string>` — inserts an entity at a specific position in the layer's `ordered_entities` list. `tool-index: u32` is the explicit tool selector (region_id↔tool split). On apply, `ToolChange.after_entity_index >= position` and `ZHop.after_entity_index >= position` are each incremented by 1 to preserve their positional references. Out-of-bounds position returns `Err` with no mutation.
- `set-entity-order(layer-index, items: list<tuple<u32, bool>>) -> result<_, string>` — permutes the layer's entities by the supplied index list (one entry per existing entity; the boolean is a reverse flag). On apply, `ToolChange.after_entity_index` and `ZHop.after_entity_index` are remapped through the inverse permutation. Malformed proposals (length mismatch, duplicates, out-of-range indices) return `Err` with no mutation.
- `get-ordered-entities(layer-index) -> list<print-entity-view>` — returns the staged state of the layer's `ordered_entities`. The SDK path observes both completed and in-flight builder state; the host-side WIT impl currently returns the pre-apply layer snapshot only (in-flight pushes are not reflected until `apply_to` runs). Module authors who need the staged state during the same `run_finalization` call should rely on the SDK side; the host accessor is a snapshot of pre-existing entities.

The index-remap invariants are owned by the SDK's `apply_to` (`crates/slicer-sdk/src/traits.rs::FinalizationOutputBuilder::apply_to`); modules must not pre-adjust indices themselves. `wipe-tower` uses `insert-entity-at(layer, tc.after_entity_index + 1 + offset, ...)` to bracket each `T<n>` with retract + travel + prime + wipe entities.

---

## Module Manifest Schema (TOML)

For package-backed module stages, the manifest's `[stage].id` selects the canonical
versioned stage package. Host-built-in stage IDs such as
`PrePass::PaintSegmentation` are valid scheduler stages but do not select a guest
package. Legacy manifests
may still carry a `wit-world` key; the parser tolerates and ignores it — it is legacy
tolerated-and-ignored metadata, not part of the current schema or compatibility check.
Compatibility is established by the qualified per-stage package export during typed
instantiation: the host resolves `[stage].id` to `slicer:<package>/<interface>@<version>#run`
and wasmtime validates that export against the guest component (see "Why `wit-world` is
now legacy" above).

At ingestion, `ingest_manifest` in `crates/slicer-scheduler/src/manifest.rs`
requires `[module].id`/`version`, `[stage].id`, `[ir-access].reads`/`writes`,
`[claims].holds`/`requires`, the five required `[compatibility]` fields
(`after` / `before` are optional), and
`hints.layer-parallel-safe`. `[config.schema]`, `[[region_split]]`, and the
top-level `paint_only` metadata are optional; their field entries and
declarations are parsed when present. Other TOML keys are tolerated but are
not stored by the manifest loader.

`[stage].id` is validated against `VALID_STAGES` (`crates/slicer-schema/src/lib.rs`),
the set derived from the `STAGES` table. It contains the two whole-print
slice-mutator stages `PrePass::SliceTransform` and `PrePass::SlicePostProcess`
(both resolving to `slicer:prepass-slice-postprocess@1.0.0`) and no longer
contains the retired `Layer::SlicePostProcess`; a manifest declaring the retired
id fails startup with `SchedulerError::UnknownStage`.

`[compatibility].after` and `[compatibility].before` are **soft** intra-stage
ordering hints: the named module must be loaded on the same stage for the edge
to exist, an unloaded or cross-stage name is ignored without error, and a
declaration that closes a cycle fails validation with
`SchedulerError::CyclicDependency`. `[module].priority` is an unsigned integer
tie-break among modules with no edge between them: lower runs first, equal
priorities fall back to module id, and an edge always wins over priority.
Core modules (`com.core.` prefix) must declare a priority `< 1000` (default `0`);
community modules must declare `>= 1000` (default `COMMUNITY_PRIORITY_FLOOR`,
`crates/slicer-schema/src/lib.rs`, value `1000`). An out-of-range value is
rejected at manifest load (`crates/slicer-scheduler/src/manifest.rs`,
`LoadErrorKind::CorePriorityOutOfRange` or `CommunityPriorityOutOfRange`).
The two PrePass slice-mutator stages use these hints plus the shared-path
scheduler exemption to order several modules that each read and write `SliceIR`.

`slice-postprocess-view` (`slicer:prepass-slice-postprocess@1.0.0`) exposes
`regions()` plus the additive
`region-config: func(key: region-key) -> option<config-view>` accessor (packet
43). `region-config` projects `RegionMapIR::config_for` through the same
`project_declared_config_view` filter as Tier-2 `slice-region-view.config`,
restricted to the invoking module's declared config keys, so whole-print slice
mutators observe `ConfigScope::Object` / `resolve_scope_stack` overrides per
region. An unknown `region-key` answers `none` and never falls back to another
region's or object's config. The native SDK mirrors this with
`SlicePostProcessView::region_config(&RegionKey) -> Option<&ConfigView>` backed
by `SlicePostProcessView::region_configs`.

Declaring `[[region_split]]` registers paint semantics in the cross-manifest
aggregate; `paint_only = true` is a separate opt-in that makes the declaration
also gate per-layer invocation. A module may declare semantics and still run
on every layer (the core `classic-perimeters`, `arachne-perimeters`, and
`fuzzy-skin` modules do exactly that — fuzzy-skin's canonical `should_fuzzify`
loop-selection gate (`fuzzy_skin`, e.g. `external` / `allwalls`) requires
invocation on unpainted layers). See ADR-0071.

`[module].toggleable` and `[module].enabled-by-default` are optional lifecycle
metadata consumed by `LoadedModule` in
`crates/slicer-scheduler/src/manifest.rs`. External modules and post-process
stages default to toggleable; other integrated modules default to fixed.
`enabled-by-default` defaults to `true`. The frontend catalog reports both
values together with the effective `enabled` state. Request/config disabling
uses `pnp_disabled_modules`; explicit role winners use `pnp_claim_holders`
string-list entries of the form `claim_id=module_id`. Both reserved keys are
omitted from the G-code config block.

The sibling module manifest is a build-relevant declaration input: `[stage].id`
drives stage expectation, and `[config.schema]` controls the keys forwarded
through `ConfigView`, so freshness tooling must charge edits to it.

Full annotated example for a TPMS infill module:

```toml
# ── Identity ────────────────────────────────────────────────────────────────
# The host parser (`crates/slicer-scheduler/src/manifest.rs`) reads `id` and `version`.
# Stage selection is read from `[stage].id`. `display-name`, `description`,
# `author`, and `license` are stored on LoadedModule for the frontend catalog;
# `homepage` remains informational metadata for humans / future tooling.
[module]
id           = "com.community.tpms-infill"  # reverse-domain, globally unique (parsed)
version      = "1.2.0"                       # semver (parsed)
priority     = 1500                          # optional tie-break (parsed); core < 1000, community >= 1000
display-name = "TPMS Infill"                 # catalog display metadata
description  = "Schwartz-D and Fischer-Koch-S triply periodic minimal surface infill"  # catalog metadata
author       = "community"                   # catalog metadata
license      = "MIT"                         # catalog metadata
homepage     = "https://github.com/example/tpms-infill"  # informational
toggleable   = true                          # optional frontend lifecycle toggle
enabled-by-default = true                    # optional initial enabled state
# ── Stage declaration ────────────────────────────────────────────────────────
# Exactly one stage per module. Two stages = two .wasm files.
[stage]
id = "Layer::Infill"

# ── IR access ────────────────────────────────────────────────────────────────
# Host enforces per-call. An undeclared read or write is a fatal contract error
# — there is no implicit empty/none fallback. See "Host-Boundary Access
# Enforcement" in this document.
[ir-access]
reads  = [
    "SliceIR.regions.infill_areas",
    "SliceIR.regions.effective_layer_height",
    "SliceIR.regions.z",
    "RegionMapIR",
]
writes = ["InfillIR.regions.sparse_infill"]

# ── Claims ───────────────────────────────────────────────────────────────────
[claims]
holds    = ["claim:sparse-fill"]   # exclusive per-role slot; one module per region (packet 37; the blanket `infill-generator` claim is deprecated — see Known claim IDs)
requires = []                     # claim slots that MUST be held by another module
```

### Known claim IDs

| Claim ID                  | Purpose                                                                   |
|---------------------------|---------------------------------------------------------------------------|
| `perimeter-generator`     | Held by the module producing wall loops on a given region.                |
| `infill-generator`        | **Deprecated 2026-06-09.** Held by the module producing infill paths on a given region. Packet 37's per-role claims (`claim:top-fill` … `claim:sparse-fill`, plus `claim:internal-solid-fill`) supersede this blanket gate. No current core infill manifest declares it. Third-party modules that still declare it continue to load, but cannot coexist with another module holding the same claim (first-winner dedup applies). |
| `support-generator`       | Held by the module producing support extrusions on a given layer/region.  |
| `support-planner`         | Held by the PrePass module emitting `SupportPlanIR`.                      |
| `seam-placer`             | Held by the module placing seam candidates and resolving seam positions.  |
| `seam-planner`            | Held by the PrePass module emitting `SeamPlanIR` (`seam-planner-default`). |
| `layer-planner`           | Held by the module proposing layer Z heights and active-region lists.     |
| `path-optimizer`          | Held by the module ordering entities and emitting travels/retracts at `Layer::PathOptimization` (`path-optimization-default`). |
| `mesh-analyzer`           | Recognized claim for a module annotating facets and proposing surface groups; no current core manifest holds it. |
| `slice-postprocessor`     | Recognized claim for a module that mutates `SliceIR` polygons after initial slicing; no current core manifest holds it. |
| `gcode-postprocessor`     | Recognized claim for a PostPass module that processes the `GCodeCommand` stream; no current core manifest holds it. |
| `text-postprocessor`      | Recognized claim for a PostPass module that mutates the final G-code text string; no current core manifest holds it. |
| `claim:top-fill`          | Held by the module producing `TopSolidInfill` extrusions on this layer (`rectilinear-infill`, `gyroid-infill`, `monotonic-infill`, `monotonicline-infill`, `alignedrectilinear-infill`, `concentric-infill`, `hilbert-curve-infill`, `archimedean-chords-infill`, `octagram-spiral-infill`). |
| `claim:bottom-fill`       | Held by the module producing `BottomSolidInfill` extrusions (same holders as `claim:top-fill`). |
| `claim:bridge-fill`       | Held by the module producing `BridgeInfill` extrusions.                  |
| `claim:sparse-fill`       | Held by the module producing `SparseInfill` extrusions (`rectilinear-infill`, `gyroid-infill`, `crosshatch-infill`, `lightning-infill`, `lateral-lattice-infill`, `lateral-honeycomb-infill`, `locked-zag-infill`). |
| `claim:internal-solid-fill` | Held by the module producing `InternalSolidInfill` extrusions (deep top/bottom shells and converted islands; selected by `internal_solid_fill_holder`, ADR-0076). Surface fillers holding it include `rectilinear-infill`, `gyroid-infill`, `monotonic-infill`, `monotonicline-infill`, `alignedrectilinear-infill`, `concentric-infill`, `hilbert-curve-infill`, `archimedean-chords-infill` and `octagram-spiral-infill`. |
| `claim:raft-fill`         | Held by `com.core.raft-default` under the SDK's `RaftInfill` role mapping (packet 240b; ADR-0009). |
| `claim:ironing`           | Held by the module producing `Ironing` extrusions (`top-surface-ironing`). |
| `claim:authored-coloring` | Capability claim a module discloses to request per-path tool authorship (`ExtrusionPath3D.tool_index`; ADR-0058). Disclosure alone grants nothing: the grant is two-sided, and also requires the fill-role claim the module holds for the region to be listed in that region's `fill_authored_coloring` config key. Ungranted — or out of range against `tool-count` — the authored value is silently stripped to `None` at the infill commit boundary and the host resolves the region tool as before. |
| `claim:support-base-fill` | Held by traditional support body holders (`traditional-support-body`, `traditional-support-body-grid`, `traditional-support-body-honeycomb`); each also holds `support-family:traditional` (no `support-generator`), selected per region by the ADR-0076 `support_base_fill_holder` host runtime key, exempt from global single-winner dedup/conflict (`SUPPORT_FILL_CLAIM_IDS`; packets orca-feature-gaps_61 and orca-feature-gaps_53). |
| `claim:support-interface-fill` | Held by traditional support interface holders (`traditional-support`, the default renderer-holder, and `traditional-support-interface-grid`); multiple holders, selection by `support_interface_fill_holder` per region, exempt from global single-winner dedup/conflict (`SUPPORT_FILL_CLAIM_IDS`; packet orca-feature-gaps_16). |
| `claim:support-link`      | Held by the support body linker (`support-linker`) at `Layer::SupportPostProcess` (ADR-0025 support post-process seam; packet orca-feature-gaps_61). |
| `claim:fuzzy-skin-generator` | Held by the six fuzzy-skin noise generator modules at `Layer::PerimetersPostProcess`: `com.core.fuzzy-skin` (`classic`), `com.core.perlin-fuzzy-skin` (`perlin`), `com.core.billow-fuzzy-skin` (`billow`), `com.core.ridged-multi-fuzzy-skin` (`ridgedmulti`), `com.core.voronoi-fuzzy-skin` (`voronoi`), and `com.core.ripple-fuzzy-skin` (`ripple`). Resolved at module-load dedup time by the host-side selector key `fuzzy_skin_noise_type` (default `classic`; an unrecognised value is rejected naming the key, value, and six legal values — never silently defaulted). |

| Claim ID                 | Kind     | Dedup          | Owner                                                                    |
|--------------------------|----------|----------------|--------------------------------------------------------------------------|
| `claim:infill-link`      | non-fill | first-winner   | `infill-linker` (`Layer::InfillPostProcess`, packet 130; ADR-0025)       |
| `claim:infill-gap-fill`  | non-fill | first-winner   | `infill-gap-fill` (`Layer::InfillPostProcess`, packet 63; ADR-0028 §Amendment) |
| `claim:support-link`     | non-fill | first-winner   | `support-linker` (`Layer::SupportPostProcess`, packet orca-feature-gaps_61; ADR-0025) |
| `claim:fuzzy-skin-generator` | non-fill | selection-key (`fuzzy_skin_noise_type`) | six holders — `fuzzy-skin` (classic), `perlin-fuzzy-skin`, `billow-fuzzy-skin`, `ridged-multi-fuzzy-skin`, `voronoi-fuzzy-skin`, `ripple-fuzzy-skin` (packet orca-feature-gaps_10) |

### Support-family claims (Normative — packet 220)

Support families use a claims vocabulary of the form `support-family:<id>`,
where `<id>` is the family identifier. A family planner and its renderer are
paired by holding the **same** `support-family:<id>` claim:

- **Planners** hold `support-planner` (the PrePass claim emitting
  `SupportPlanIR`) **and** `support-family:<id>`.
- **Renderers** hold `support-generator` (the `Layer::Support` claim) **and**
  the same `support-family:<id>`.

`support_family` is the canonical per-region selector. `support_type` is a
**compatibility alias** only: values starting with `normal*` or `classic*`
select the traditional family; values starting with `tree*` or `hybrid*`
select the tree family. A missing or mismatched planner/renderer pair — a
planner or renderer whose `support-family:<id>` has no matching counterpart
holding the same `<id>` — is **not** fatal: it yields a structured warning
diagnostic at load (see `docs/04_host_scheduler.md` § "Planner-Renderer
Pairing"), and the affected family's regions simply produce no support plan
(degraded, not aborted) until the pair is completed. Complete pairs such as
`support-family:tree` dispatch normally.

The tree family pairs `tree-support-planner` (planner role, `support-family:tree`)
with `tree-support` (generator role, `support-family:tree`).

The tree brim keys `tree_support_auto_brim` / `tree_support_brim_width` are
classic-engine first-layer geometry: they are read only by
`tree-support-planner`'s classic `TreeSupport::draw_circles` emit pass (the
bed-contact cross-section widening at object layer 0) and are deliberately not
read by the organic engine (`TreeSupport3D.cpp` has no occurrence of either
key), so an organic-style plan is identical at any value of the two keys.

The support contact-filter keys `support_critical_regions_only` and
`support_remove_small_overhang` are host-owned: they are resolved and applied
in `PrePass::SupportAnalysis` (`resolve_contact_params` in
`crates/slicer-runtime/src/builtins/support_analysis_producer.rs`) and
family-gated exactly as canonical's engines gate them — the critical-regions
filter only for the tree family in an auto mode, the small-overhang filter for
the traditional family always and for the classic tree engine in an auto mode —
so a planner must not re-apply either filter to the finished contact set.

The traditional family pairs `traditional-support-planner` (planner role,
`support-family:traditional`) with `traditional-support` (generator role,
`support-family:traditional`, owning interface and raft roles), a
`claim:support-base-fill` body holder selected per region through the ADR-0076
`support_base_fill_holder` host runtime key, and a
`claim:support-interface-fill` interface holder selected per region through the
ADR-0076 `support_interface_fill_holder` host runtime key.

The traditional family has one body-fill claim with several holders, each
declaring `["support-family:traditional", "claim:support-base-fill"]` and no
`support-generator`: `traditional-support-body` (default, constant
`support_angle` rectilinear scan fill), `traditional-support-body-grid`
(canonical `smpRectilinearGrid` angle schedule — `support_angle` on even support
layers and `support_angle + 90°` on odd ones), and
`traditional-support-body-honeycomb` (pure clipped honeycomb walls). Selection
is the `support_base_fill_holder` extension key alone; the three holders differ
in the body fill they emit, never in planning.

The renderer `traditional-support` is itself the default holder of
`claim:support-interface-fill` (canonical's interface fill lives inside
`generate_support_toolpaths`, the same function that owns the family's other
geometry). `traditional-support-interface-grid` is the second holder, carrying
`["support-family:traditional", "claim:support-interface-fill"]` and **no**
`support-generator` claim. A holder that is not the renderer carries no
`support-generator`; an unmatched holder name is a startup validation failure
(`SchedulerError::UnmatchedClaimHolder`), never a degraded pair. Selection is
per claim: a module holding both fill claims must be named by both holder keys.

Contact loops (`support_interface_loop_pattern`, canonical
`LoopInterfaceProcessor::generate` in `Support/SupportCommon.cpp`) are
interface-holder geometry: both `traditional-support` and
`traditional-support-interface-grid` honour the key on the top contact only
(`n_contact_loops = 1`, the top-interface role), matching canonical's
pattern-independent loop pass; neither tree engine runs them.

The five fill-role claims (`claim:top-fill`, `claim:bottom-fill`, `claim:bridge-fill`, `claim:sparse-fill`, `claim:internal-solid-fill`) were added in packet 37 and the internal-solid packet. A single module may hold multiple fill-role claims (e.g. `rectilinear-infill` holds all five by default; the packet-14 surface fillers `monotonicline-infill`, `alignedrectilinear-infill`, `concentric-infill`, `hilbert-curve-infill`, `archimedean-chords-infill` and `octagram-spiral-infill` each hold `claim:top-fill`, `claim:bottom-fill` and `claim:internal-solid-fill`). Claim-conflict validation runs in DAG validation pass 2; per-region overrides may transfer a fill-role claim to a different module.

### Holder identifier matching

The `ResolvedConfig.{top,bottom,bridge,sparse}_fill_holder` config keys, the `internal_solid_fill_holder` extension holder key, and any future per-claim holder keys accept either the full module ID or its short name. The matcher (see `crates/slicer-scheduler/src/validation.rs::module_id_matches_holder`) compares:

- Exact match (`"com.core.rectilinear-infill" == "com.core.rectilinear-infill"`), OR
- Short-name match after stripping the canonical built-in namespace `com.core.` from the module ID (`"com.core.rectilinear-infill"` matches `"rectilinear-infill"`).

The `com.core.` prefix is reserved for built-in modules; community modules (e.g. `com.acme.foo`) must be referenced by full ID in config because no other short form is unambiguous.

The configured holder per claim is selected by five holder keys —
`top_fill_holder`, `bottom_fill_holder`, `bridge_fill_holder`,
`sparse_fill_holder` (typed `ResolvedConfig` fields) and
`internal_solid_fill_holder` (a `HOST_RUNTIME_KEYS` extension key, ADR-0076) —
each defaulting to `"rectilinear-infill"` (defined in
`docs/02_ir_schemas.md`; resolved per
`docs/04_host_scheduler.md` § "Claim Resolution with Runtime Disable Rules").
Per-region
overrides flow through `RegionMapIR.entries[*].config` (reused from
packet 35). At dispatch time the host computes the effective held set per
region by intersecting each module's manifest `[claims].holds` with the
configured holders (see
`slicer_scheduler::validation::resolve_held_claims`).

**Validator boundary.** `ConflictScope` stores `object_id` and `region_id` as
opaque strings and promises no delimiter grammar, so claim scopes are compared as
typed values, never as concatenated text. The validator groups global and
region observations separately; the four non-transitionable claims key on the
object alone (one holder across every layer and region of one object) while other
claims key on the full `(object, region, layer)` triple. Property `H-CLAIMS`
(`docs/testing/properties.md#h-claims`) models this with typed tuples and pins
delimiter-rich ids as a boundary case. This is validator-contract coverage: live
per-region support uniqueness is enforced at host aggregation, not by this pass.

Before execution, `validate_configured_claim_holders` in
`crates/slicer-scheduler/src/validation.rs` checks each configured holder against
the loaded manifests using the same `module_id_matches_holder` rule. A holder
that matches no loaded module produces `SchedulerError::UnmatchedClaimHolder`;
a holder that matches a loaded module but whose module does not declare the
selected claim produces `SchedulerError::ClaimHolderDoesNotDeclareClaim`.
Both diagnostics are fatal and include the claim, configured holder, and the
loaded modules that declare the claim, so a bad selection cannot silently
produce an empty fill role.

The set is exposed across the WIT boundary via
`slice-region-view.held-claims` and consumed by guest modules through
`SliceRegionView::should_emit(role)`. An **empty held-claims list suppresses all
fill-role emission**; test fixtures that bypass `dispatch_layer_call` must set
the claims they intend to exercise. Production dispatch populates the set
authoritatively, so `should_emit` returns the configured truth in real runs.

```toml
# ── Compatibility ─────────────────────────────────────────────────────────────
[compatibility]
incompatible-with = []            # module IDs or globs that cannot coexist in same region
requires          = []            # module IDs that must be present and enabled
after             = []            # soft intra-stage order: run after these loaded modules
before            = []            # soft intra-stage order: run before these loaded modules
min-host-version  = "0.5.0"
min-ir-schema     = "1.2.0"      # inclusive
max-ir-schema     = "2.0.0"      # exclusive upper bound

# ── Config schema ─────────────────────────────────────────────────────────────
[config.schema]

  [config.schema.pattern]
  type        = "enum"
  values      = ["schwartz-d", "fischer-koch-s"]
  default     = "schwartz-d"
  display     = "TPMS Pattern"
  description = "Which TPMS surface family to use"
  group       = "Pattern"

  [config.schema.density]
  type     = "float"
  default  = 0.15
  min      = 0.05
  max      = 0.95
  step     = 0.01
  display  = "Infill Density"
  unit     = "ratio"          # UI renders as percentage
  group    = "Pattern"

   [config.schema.multiline_count]
  type    = "int"
  default = 1
  min     = 1
  max     = 4
  display = "Parallel Passes"
  group   = "Pattern"

   [config.schema.marching_cell_size]
  type     = "float"
  default  = 0.40
  min      = 0.10
  max      = 1.00
  step     = 0.05
  display  = "Marching Cell Size (mm)"
  group    = "Advanced"
  advanced = true             # hidden unless user expands section

   [config.schema.raster_precision]
  type     = "float"
  default  = 0.004
  min      = 0.001
  max      = 0.010
  display  = "Raster Precision (mm)"
  group    = "Advanced"
  advanced = true

# ── Scope eligibility (per key; ADR-0069, widened by ADR-0075) ────────────────
# A key's scope eligibility is declared per field, on the key's own
# `[config.schema.<key>]` entry, via `denied_scopes` (see "Config Field Types
# Reference" below). Absent `denied_scopes` means the key may be stated at
# every scope: `global`, `object`, `layer_range`, `modifier`, `paint_semantic`,
# `extruder`, `tool`. There is no per-module override allow list. Illustrative entry:
#   [config.schema.some_machine_key]
#   type          = "float"
#   denied_scopes = ["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]

# ── Array explosion axis (per key; ADR-0075) ─────────────────────────────────
# `vector_scope` declares which Orca per-index array a scalar key's values
# belong to: absent or "none" (not a per-index vector — the key keeps its own
# decoding, e.g. the stride-2 `machine_max_*` MachineLimitPair pairs),
# "tool" (array index i becomes `tool_config:<i>:<key>`) or "extruder"
# (array index i becomes `extruder_config:<i>:<key>`). A `-list` field must
# leave it `none`. Two declarers that disagree on a key's `vector_scope` fail
# registry assembly with `RegistryLoadError::VectorScopeDisagreement`.
# Illustrative entry:
#   [config.schema.nozzle_diameter]
#   type         = "float"
#   vector_scope = "extruder"

# ── Region-split semantics declaration (Normative — Packet 92) ─────────────
# Each [[region_split]] entry declares one paint semantic this module wants
# the host to split regions on. The host aggregates entries across all
# loaded manifests into a BTreeMap keyed and iterated by semantic name. The
# separate canonical_variant_chain_order helper returns the canonical
# (priority, semantic name) sequence, which the RegionMapping kernel computes
# locally as its chain axis order; raw map iteration is not that sequence.
# See ADR-0018 (including its amendment) and docs/04 §"[[region_split]]
# Aggregation and Tied-Priority Diagnostic".
[[region_split]]
semantic   = "material"        # PaintSemantic name (snake_case)
priority   = 100               # Core priorities (locked):
                                #   material   = 100
                                #   fuzzy_skin = 200
                                # Community semantics must have priority >= 1000
                                # (COMMUNITY_PRIORITY_FLOOR).
value_type = "tool_index"      # flag | tool_index | custom_string
                                # `scalar` is REJECTED at manifest load —
                                # Scalar paints route through
                                # SlicedRegion.segment_annotations instead.

# ── Paint-only dispatch opt-in (Normative — ADR-0071) ────────────────────────
# paint_only = true makes the host skip this module on any layer whose regions
# carry none of the declared [[region_split]] semantics. Omitted or false
# (the default) keeps the module dispatch-transparent: it runs on every layer
# and its declarations still register semantics in the aggregate. Setting
# paint_only = true REQUIRES at least one [[region_split]] entry; a paint-only
# module with no semantics would be skipped on every layer and is rejected at
# load time with PaintOnlyWithoutRegionSplit. Uncomment both lines together:
# paint_only = true

# ── Hints ─────────────────────────────────────────────────────────────────────
[hints]
# <!-- VERIFY: `manifest.rs` parses only `layer-parallel-safe`; other hint
#      keys (e.g. `estimated-ms-per-layer`) are accepted in TOML but not stored
#      on LoadedModule. They are no-ops at runtime today. -->
estimated-ms-per-layer = 12    # informational; not consumed by the host today
# layer-parallel-safe must be false for PostPass::LayerFinalization modules.
# The host normalises finalization-stage manifests to `false` and logs a
# warning if `true` is set (`manifest.rs::finalization_parallel_hint_is_normalized_and_warned`).
# All other stages: true allows the host to run multiple layers simultaneously.
layer-parallel-safe    = true
```

### Config-Key Wildcard Syntax (Normative — Packet 76)

Config schema entries declared in `[config.schema]` may use the `<prefix>:*`
wildcard form. A declared key of the form
`<prefix>:*` matches all runtime keys whose name begins with `<prefix>:`,
enabling modules to declare a single schema entry for dynamically-named
keys such as `object_height:<uuid>` or `paint_config:<semantic>:<key>`.
Static keys (without the `:*` suffix) require exact-match, except for registered
legacy config-key spellings: resolution stores canonical identities, and
`bind_module_config_view` (`crates/slicer-scheduler/src/execution_plan.rs`)
binds the canonical value under a module's declared legacy spelling through
`project_declared_config_view` in the same file. Native and WASM regional config
transports use that same ownership-preserving projection. This does
not expose aliases to undeclared readers or permit authoring both spellings in
the same scope.
The matcher is `source_key_matches_declared` in
`crates/slicer-scheduler/src/execution_plan.rs`.

### `[[region_split]]` Validation Rules (Normative — Packet 92, ADR-0071)

Per-manifest:

1. **Duplicate semantic** within a single manifest →
   `LoadErrorKind::DuplicateRegionSplitSemantic`.
2. **`value_type = "scalar"`** → rejected
   (`LoadErrorKind::ScalarValueTypeNotAllowedInRegionSplit`). See
   `docs/02_ir_schemas.md` for the routing rationale.
3. **Community semantic with `priority < 1000`** → rejected
   (`LoadErrorKind::CommunityPriorityBelowFloor`). `COMMUNITY_PRIORITY_FLOOR = 1000`.
4. **Core semantic (`material`, `fuzzy_skin`) with `priority` ≠ registry
   value** → rejected (`LoadErrorKind::CorePriorityMismatch`).
   `CORE_REGION_SPLIT_PRIORITIES = { "material" => 100, "fuzzy_skin" => 200 }`.
5. **Top-level `paint_only = true` with no `[[region_split]]` entry** →
   rejected (`LoadErrorKind::PaintOnlyWithoutRegionSplit`). A non-boolean
   `paint_only` is a `Schema` error naming the field.

The aggregate is declaration-only: `material` and `fuzzy_skin` are present in
`aggregated_region_split` because the core perimeter and fuzzy-skin manifests
declare them, not because the host seeds them. Removing every declaration
empties the aggregate. See ADR-0071.

Cross-manifest aggregation (`slicer_scheduler::region_split::aggregate_region_splits`):

- **Compatible repeats** (same semantic, same priority and value type, different
  modules) merge their declaring-module lists and emit no diagnostic. Declaration
  order is invariant for this case.
- **Conflicting declaration** (same semantic, different priority or value type):
  the first declaration seen wins and one `DiagnosticLevel::Warning` is appended
  per later incompatible declaration, carrying that later module's **WASM path**
  (`LoadedModule::wasm_path` in `crates/slicer-scheduler/src/manifest.rs`, the
  module's built artifact) rather than its manifest TOML path, and naming both
  contracts. For external modules that field is the on-disk `.wasm`; for
  integrated modules it carries the registration origin label, so it identifies
  the conflicting module's artifact either way. There is no order-invariance
  claim for this case.
- **Tied priority** (two or more *distinct* semantics sharing a priority, including
  two semantics declared by the same module): one non-fatal
  `LoadDiagnostic { level: Warning, path, field, message }` per tied priority
  group. `path` is an empty `PathBuf` sentinel (no single manifest is
  authoritative), `field` is `Some("region_split")`, and the message names the
  shared priority, the tied semantic names, each semantic's declaring module IDs
  and the lexical tiebreaker order. It does not name both manifest paths.
  Aggregation continues.

Property `H-REGISTRY` (`docs/testing/properties.md#h-registry`) drives both the
aggregate and the separate `canonical_variant_chain_order` helper against an
independent relational group model, and asserts the plan-level aggregate produced
by `build_execution_plan`.

### Variant-chain enumeration order is contract (Normative — Packet 93)

`enumerate_canonical_chains` (`crates/slicer-ir/src/region_split_registry.rs`)
preserves the axis order it is **given**, and within each semantic it preserves
the caller's `Vec<PaintValue>` **verbatim** — it does not re-sort those values.
It does not sort the supplied semantic list. The
`Flag(false) < Flag(true) < ToolIndex(0) < ToolIndex(1) < ... < Custom(s_lex)`
value order is an obligation on the **caller**, discharged in production by
`scan_paint_data` (`crates/slicer-core/src/algos/region_mapping.rs`), which
de-duplicates each semantic's values through a `BTreeSet` ordered by
`paint_value_canonical_cmp` in that file (the `OrdPaintValue` wrapper) before
handing the vectors to the enumerator. Do not infer the value order from the
enumerator's signature; it is a caller-supplied contract, exactly as the semantic
axis is.

The enumerator preserves the caller's axis and value order. The scheduler's
`canonical_variant_chain_order` (`crates/slicer-scheduler/src/region_split.rs`)
returns the ascending `(priority, semantic name)` sequence. The RegionMapping
kernel (`commit_region_mapping_builtin` → `execute_region_mapping_inner` in
`crates/slicer-core/src/algos/region_mapping.rs`) computes that same sequence
locally from `aggregated_region_split` before calling the enumerator; it does not
call the helper, and `slicer-core` has no `slicer-scheduler` dependency. Paint
composition (`compose_variants`) and selection/exact-chain config identity
(`crates/slicer-wasm-host/src/selection.rs`) keep the same ordered vector without
re-sorting it. Do not infer the contract from raw `BTreeMap` iteration, which is
name order. ADR-0018's 2026-11-19 amendment records the shared identity; the
driver ordering is covered by `H-REGIONMAP`
([`docs/testing/properties.md#h-regionmap`](testing/properties.md#h-regionmap)).

Reordering breaks every existing region-split test suite. Any change to the
enumeration order must be a coordinated packet with explicit test-fixture updates
(the driver-level property is `H-REGIONMAP`, not `H-REGISTRY`).

### Configuration keys added by recent packets

The following `[config.schema.<key>]` blocks document config keys introduced after the TPMS annotated example above. Keys follow the snake_case convention throughout (see CLAUDE.md), including the `_mm` PnP-provenance marker rule there.

#### Packet 34 — retraction mode

Retraction mode is chosen **per retract**, not by a config key. A module calls
`push-retract` / `push-unretract` with a `retract-mode` argument, and the emitter
honours it per command. `RetractMode::Gcode` (the default) emits standard
`G1 E<n> F<speed>` retract/unretract moves; `RetractMode::Firmware` emits `G10`
(retract) / `G11` (unretract). M207/M208 are intentionally never emitted
regardless of mode. The `speed` argument is mm/s at `Layer::PathOptimization`,
where the emitter converts it to mm/min, and mm/min (the `F` value itself) at
`PostPass::GCodePostProcess`. The enum is `RetractMode` in
`crates/slicer-ir/src/slice_ir.rs`; emission is in
`crates/slicer-gcode/src/serialize.rs`.

<!-- VERIFY: this section previously documented a `[config.schema.retraction_mode]`
     manifest key (enum ["gcode","firmware"], default "gcode"). No such key exists:
     `retraction_mode` appears in no manifest under modules/ and is read by no code
     under crates/. The mode is carried per-command via the WIT `retract-mode`
     argument instead. Removed as fabricated; restore only if a global config key
     is actually introduced. -->

> See also `docs/15_config_keys_reference.md` for the full catalogue of
> recognised keys across all packets, organised by functional domain.

#### Packet 52 — per-role speed schema

The per-role speed family is the `[speeds]` table in `docs/config/host-keys.toml` (all `float`, unit `mm/s`): the emitter starts from `FeedrateConfig::default()` and overlays configured keys via `from_raw_config`, so absent keys keep the table default. The blocks below show manifest-declaration shape only — each declaring manifest sets its own schema defaults. One representative block is shown; the rest share the same shape.

```toml
[config.schema.outer_wall_speed]
type    = "float"
default = 60.0
min     = 1.0
unit    = "mm/s"
display = "Outer wall speed"
group   = "Speed"

[config.schema.inner_wall_speed]
type    = "float"
default = 60.0
min     = 1.0
unit    = "mm/s"
display = "Inner wall speed"
group   = "Speed"
```

Complete key list: the `[speeds]` table in `docs/config/host-keys.toml` (26 keys). Top/bottom solid roles reuse `top_surface_speed` / `bottom_surface_speed` at emit (role dispatch in `crates/slicer-gcode/src/emit.rs`); there are no separate `top_solid_infill_speed` / `bottom_solid_infill_speed` keys and no acceleration keys.

After packet 52, every emitted move carries an F-token (`F<feedrate>`); the emitter does not elide F for unchanged feedrates.

#### Packet 54 — relative extrusion

```toml
[config.schema.use_relative_e_distances]
type    = "bool"
default = true
display = "Use relative E distances"
group   = "Extruder"
```

Maps to M83 when `true` (default), M82 when `false`. `G92 E0` is issued on mode transitions and layer-reset boundaries. See also `docs/02_ir_schemas.md` IR 11 (GCodeCommand stream-level invariant).

#### Packet 57 — overhang speed

```toml
[config.schema.overhang_1_4_speed]
type    = "float"
default = 0.0
min     = 0.0
unit    = "mm/s"
display = "Overhang speed (0–25 %)"
group   = "Speed"

[config.schema.overhang_2_4_speed]
type    = "float"
default = 0.0
min     = 0.0
unit    = "mm/s"
display = "Overhang speed (25–50 %)"
group   = "Speed"

[config.schema.overhang_3_4_speed]
type    = "float"
default = 0.0
min     = 0.0
unit    = "mm/s"
display = "Overhang speed (50–75 %)"
group   = "Speed"

[config.schema.overhang_4_4_speed]
type    = "float"
default = 0.0
min     = 0.0
unit    = "mm/s"
display = "Overhang speed (75–100 %)"
group   = "Speed"
```

The classifier short-circuits when all four values are exactly `0.0` (byte-identical no-op path). Quartile assignment is documented in `docs/02_ir_schemas.md` (`Point3WithWidth.overhang_quartile`).

#### Packet 60 — precision

Units and defaults mirror `02_ir_schemas.md` "Polyline simplification and precision" subsection.

**These are host-side keys, not module-manifest keys.** Their authoritative
defaults live in the `declare_resolved_config!` invocation in
`crates/slicer-ir/src/resolved_config.rs`, and `docs/config/host-keys.toml`
mirrors host-registered keys in machine-readable form. Of the seven, only
`perimeter_arc_tolerance` is additionally declared in a module manifest
(`modules/core-modules/classic-perimeters/classic-perimeters.toml`, which reads
it per-module). Current host defaults:

| Key | Type | Default | Purpose |
|---|---|---|---|
| `gcode_resolution` | f32 | `0.0125 mm` | Douglas-Peucker tolerance for wall/brim |
| `infill_resolution` | f32 | `0.04 mm` | Douglas-Peucker tolerance for infill |
| `support_resolution` | f32 | `0.0375 mm` | Douglas-Peucker tolerance for support |
| `min_segment_length` | f32 | `0.05 mm` | Drop adjacent segments shorter than this |
| `gcode_xy_decimals` | u32 | `3` | Decimal places for X/Y/Z tokens |
| `perimeter_arc_tolerance` | f32 | `0.0125 mm` | Clipper2 arc tolerance for perimeter offsets |
| `slice_closing_radius` | f32 | `0.049 mm` | Per-layer inflate(+r) → inflate(−r) round-trip |

#### Packet 55 — G-code preamble (header, thumbnail, config block)

The four envelope blocks (`HEADER_BLOCK_*`, `THUMBNAIL_BLOCK_*`, per-role
width comments, `CONFIG_BLOCK_*`) are documented under
`docs/02_ir_schemas.md` "G-code envelope blocks". Four host-side config keys
feed the header/output path. They are shown in schema-like TOML below for
illustration; they are not `[config.schema]` entries in a module manifest.

```toml
[config.schema.filament_diameter]
type    = "float"
default = 1.75
min     = 0.5
max     = 5.0
unit    = "mm"
display = "Filament diameter"
group   = "Filament"

[config.schema.filament_density]
type    = "float"
default = 1.24
min     = 0.5
max     = 5.0
unit    = "g/cm^3"
display = "Filament density"
group   = "Filament"

[config.schema.max_z_height]
type    = "float"
default = 0.0
min     = 0.0
unit    = "mm"
display = "Maximum Z height (0 = auto from per-print Z extent)"
group   = "Machine"

[config.schema.thumbnail_path]
type    = "string"
default = ""
display = "Thumbnail PNG path (alternative to --thumbnail CLI flag)"
group   = "Output"
```

CLI flag:

```text
--thumbnail <PATH>      # one source PNG; PNP decodes/rescales/encodes the
                        # entries requested by the `thumbnails` raw-config key
                        # CLI flag wins over thumbnail_path config when both set.
```

Thumbnail output is not generic base64: `--thumbnail` supplies **one** source
PNG and PNP emits the configured thumbnail entries through the `thumbnails`
raw-config key (an Orca-format `"WxH/EXT,WxH/EXT"` string, e.g.
`"48x48/PNG,300x300/PNG"`) using the per-entry wire format documented in
`docs/02_ir_schemas.md` (per-entry `; <tag> begin <W>x<H> <len>` /
`; <tag> end` framing, 78-column wrap, outer sentinels retained). Without a
`thumbnails` key, one `thumbnail` (PNG) entry is emitted at the source
dimensions, source bytes passed through. Packet 173.

#### Packet 31b — tree-support OrcaSlicer parity

The following twelve keys map directly to OrcaSlicer keys of the same name.

```toml
[config.schema.tree_support_branch_angle]
type    = "float"
default = 45.0
unit    = "deg"
display = "Tree support branch angle"
group   = "Support"

[config.schema.tree_support_branch_diameter]
type    = "float"
default = 5.0
unit    = "mm"
display = "Tree support branch diameter"
group   = "Support"

[config.schema.tree_support_branch_diameter_angle]
type    = "float"
default = 5.0
unit    = "deg"
display = "Tree support branch diameter angle"
group   = "Support"

[config.schema.tree_support_branch_distance]
type    = "float"
default = 1.0
unit    = "mm"
display = "Tree support branch distance"
group   = "Support"

[config.schema.tree_support_wall_count]
type    = "int"
default = 1
min     = 0
display = "Tree support wall count"
group   = "Support"

[config.schema.support_raft_layers]
type    = "int"
default = 0
min     = 0
display = "Support raft layers"
group   = "Support"

# `support_raft_layers > 0` emits the optional raft-plan seam. These three
# fields are mirrored into the configuration-only `RaftPlan` record.
[config.schema.raft_first_layer_density]
type    = "float"
default = 90.0
min     = 10.0
max     = 100.0
display = "Raft First Layer Density"
group   = "Support"

[config.schema.base_raft_layers]
type    = "int"
default = 1
min     = 0
max     = 20
display = "Base Raft Layers"
group   = "Support"

[config.schema.interface_raft_layers]
type    = "int"
default = 0
min     = 0
max     = 20
display = "Interface Raft Layers"
group   = "Support"

[config.schema.support_interface_top_layers]
type    = "int"
default = 2
min     = 0
display = "Support interface top layers"
group   = "Support"

[config.schema.support_interface_bottom_layers]
type    = "int"
default = -1          # -1 = all layers (OrcaSlicer convention)
min     = -1
max     = 10
display = "Support interface bottom layers"
group   = "Support"

[config.schema.tree_support_interface_spacing_mm]
type    = "float"
default = 0.4
unit    = "mm"
display = "Tree support interface spacing"
group   = "Support"
```

#### Packet 185 — first-layer line width canonical key

`initial_layer_line_width` is the **canonical key** for the first-layer
extrusion-width override (declared on the width-consuming core modules:
`classic-perimeters`, `arachne-perimeters`, `rectilinear-infill`,
`gyroid-infill`, `lightning-infill`). `first_layer_line_width` is retained
only as a **scheduler compatibility alias** for legacy profiles: the
scheduler resolves it onto the canonical `ResolvedConfig` field
(`initial_layer_line_width`) at config resolution. A profile specifying
**both** keys is rejected with a named validation error (both key names
appear in one error message — never silently deduplicated; packet 185
AC-N1). This rename is not a WIT/schema-version change: the key string
carries no WIT identifier, and `ResolvedConfig`'s serde shape is
constructed in-process and marshalled over WIT, never persisted — no
`CURRENT_*_SCHEMA_VERSION` bump.

### Per-paint-region config overrides (packet 51)

The namespace `paint_config:<semantic>:<key>` is recognised at module-load time as a per-paint-region config override.

Both the `<semantic>` config segment and the `paint-layer-view.semantic` / `paint-stroke-view.semantic` wire strings are `PaintSemantic::key()` — owned by `BUILTIN_PAINT_SEMANTIC_KEYS` in `crates/slicer-ir/src/paint_wire.rs` (see `02_ir_schemas.md` § "PaintSemantic key registry (Normative)"): `material`, `fuzzy_skin`, `support_enforcer`, `support_blocker` for the built-ins, and the inner string verbatim for a community `PaintSemantic::Custom(s)`. Hyphenated or PascalCase spellings are not aliases on either path.

Override precedence (lowest → highest):

```text
global < object_config:<id>:<key> < paint_config:<semantic>:<key>
```

Per-extruder and per-tool overrides sit above both of these; see § "Per-extruder and per-tool config namespaces (ADR-0075)" below for the full precedence chain.

The audit trail for applied paint overrides surfaces in `RegionMapIR.paint_overrides` (see `02_ir_schemas.md` § "IR 4 — RegionMapIR").

### Per-object config overrides (packet 35a)

Per-object overrides use the namespace `object_config:<id>:<key>`. These flow through `RegionPlan.config: ResolvedConfig` and are stamped on every `RegionPlan` and `ActiveRegion` during the resolved-config builder stage added in packet 35a. The propagation path is: CLI JSON → per-object overlay → `ResolvedConfig` stamped per-region. See `02_ir_schemas.md` § "`ResolvedConfig`" for that type's contract, and its § "IR 4 — RegionMapIR" for `RegionMapIR.entries[*].config`.

### Per-extruder and per-tool config namespaces (ADR-0075)

Two additional config namespaces name a machine axis rather than a region:

- `extruder_config:<u32>:<key>` — a value stated for one **physical extruder**. Decoded by `decode_wire_key` into `ConfigScope::Extruder(<u32>)`.
- `tool_config:<u32>:<key>` — a value stated for one **logical tool** (filament). Decoded into `ConfigScope::Tool(<u32>)`.

Both indices are **0-based**. Both are denied on keys whose `denied_scopes` lists the corresponding scope, and a malformed key (a non-numeric index, a missing `<key>` segment) fails ingestion with `ConfigIngestionError::MalformedScopeKey`. A whole-print-only key stated as `extruder_config:0:<key>` fails resolution with `ResolutionError::ScopeDenied`.

**Full scope precedence** (lowest → highest), composed by `resolve_scope_stack`:

```text
Global < Object < LayerRange < Modifier < PaintSemantic < Extruder(e) < Tool(f)
```

`Extruder(e)` is selected through the resolved `filament_map`: for tool `f`, `e = filament_map(f)`.

**Where the namespaces come from.** Canonical OrcaSlicer writes per-tool and per-extruder values as JSON arrays on a scalar key (`filament_density = ["1.24", "1.27"]`). A module declares the axis on the key with `vector_scope = "tool" | "extruder"`, and `ConfigIngestor::tolerant` explodes the array: element `0` writes to `Global` only (so object/modifier/paint overrides on tool or extruder `0` keep winning), and elements `1..N` write to `Tool(1..N)` / `Extruder(1..N)`. An explicit `tool_config:` / `extruder_config:` statement for the same key and index wins over the array element. `[]` emits an `IngestionWarning` and leaves the key unset — never a fabricated `0`. Keys with `vector_scope = "none"` keep their own decoding; the `machine_max_*` stride-2 `MachineLimitPair` pairs are unchanged. Strict `ConfigIngestor::new` (per-object / modifier deltas) rejects an array on a scalar key with `ConfigIngestionError::TypeMismatch`, because the explosion is a whole-print load-time concern.

**`filament_map`.** The map itself is an Orca `int-list` authored 1-based (`["1", "1", "2"]`) and converted at resolution to 0-based tool → extruder indices (`[0, 0, 1]`). Unauthored, it defaults from the topology: with `extruder_count == 1` every tool maps to extruder 0, and with `extruder_count > 1` and `tool_count <= extruder_count` tool `f` maps 1:1 to extruder `f`. An entry that is `0` or above `extruder_count` in 1-based input fails with `ResolutionError::InvalidFilamentMap`; an unauthored map with `tool_count > extruder_count > 1` fails with `ResolutionError::UnmappedMultiExtruderTools`.

**Consumers.** Modules read the tiers through `config-view.for-tool` / `for-extruder` (schema-whitelisted, see § `deps/config.wit`) and the topology through `host-services.tool-count` / `extruder-count` / `extruder-for-tool` (see § `host-api.wit`). An unpainted object can be placed on a tool with `extensions["extruder"] = <n>`, which selects `Extruder(filament_map(n))` and `Tool(n)` exactly as a painted region does.

**Third-party manifest compatibility.** `denied_scopes` gained `extruder` in ADR-0075, so a manifest that still carries the pre-ADR-0075 five-scope list (`["object", "layer_range", "modifier", "paint_semantic", "tool"]`) **leaves that key statable per extruder** — the deny list is per scope, and a scope that is not denied is allowed. Worse, a third-party field with `selector = true` and that older list now **fails to load** with `RegistryLoadError::SelectorStatablePerRegion`, because selector keys must be denied at every per-region scope and `extruder` is one. Only the selector case is loud. The statable-per-extruder case loads silently and simply accepts an `extruder_config:` statement the key was never meant to take, so nothing warns the author; the fix for both is the same one-line edit — add `"extruder"` to every deny list that contains `"tool"`.

### Machine start / end G-code emission (packet 59)

Module-owned machine start/end G-code is emitted by a designated module running at `PostPass::GCodePostProcess`. The bundled implementation is `machine-gcode-emit` (`modules/core-modules/machine-gcode-emit/`); the audit boundary is the contract, not the module ID. The stage is `GCodePostProcess` (not `LayerFinalization`) because the module operates on the typed `GCodeIR` command stream before serialization — it prepends a Raw start block before the first command and appends a Raw end block after the last, so ordering is natural and type-safe.

The module declares twelve registered G-code injection-point string keys and
three additional value keys. The five keys below are the ones used by the
default start/end templates:

```toml
[config.schema.machine_start_gcode]
type    = "string"
default = """M190 S[bed_temperature_initial_layer_single]
M109 S[nozzle_temperature_initial_layer]
PRINT_START EXTRUDER=[nozzle_temperature_initial_layer] BED=[bed_temperature_initial_layer_single]"""
display = "Machine Start G-code"
group   = "Machine G-code"

[config.schema.machine_end_gcode]
type    = "string"
default = "PRINT_END"
display = "Machine End G-code"
group   = "Machine G-code"

[config.schema.bed_temperature_initial_layer_single]
type    = "int"
default = 60
display = "Bed Temperature (Initial Layer)"
group   = "Machine G-code"

[config.schema.nozzle_temperature_initial_layer]
type    = "int"
default = 215
display = "Nozzle Temperature (Initial Layer)"
group   = "Machine G-code"

[config.schema.nozzle_diameter]
type    = "float"
default = 0.4
min     = 0.1
max     = 2.0
unit    = "mm"
display = "Nozzle Diameter"
group   = "Machine G-code"
```

The remaining injection-point declarations are in
`modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`. The defaults
are Klipper-flavoured (`PRINT_START` / `PRINT_END` macros). Every configured
template supports `[key]` placeholder substitution: each `[snake_case_key]` is
replaced with the effective value of that config key resolved from the
`ConfigView` (for example, the default `machine_start_gcode` references
`[bed_temperature_initial_layer_single]` and
`[nozzle_temperature_initial_layer]`). Substitution runs against the effective
config before the Raw commands are emitted.

The module emits the start block before the first `GCodeIR` command and the end block after the last.

#### By-object transition site (packet `orca-feature-gaps_59`)

The twelfth point, `printing_by_object_gcode`, lives at
`InjectionSite::ByObjectTransition`. It completes canonical's by-object
inter-object block (`GCode::_do_export`, the `finished_objects > 0` branch). The
emitter (`DefaultGCodeEmitter::emit_gcode_for`) keeps the motion half: the
boundary retract or toolchange, the lift and the travel. The module keeps the
template half. The two meet at the PnP-only `;OBJECT:<id>` marker, which the
emitter pushes at the start of every non-empty instance (marker contract: ADR-0051).

- **Placement.** The site splices immediately **before every `;OBJECT:` marker
  after the first**, then re-emits the marker. The splice order is bed, nozzle,
  then the resolved template, matching canonical. The template is resolved first
  because the temperature writers scan the resolved text. A blank template emits
  nothing, but the temperature lines still apply. By-layer streams carry no
  marker, and a single-object print takes the by-layer driver
  (`by_object_driver_active` requires `objects.len() > 1`), so it carries zero
  markers and the site never fires in either.
- **`current_object_idx`.** This is canonical persistent parser state, set to `0`
  at export start and to `finished_objects` at each transition. The module binds
  it at **every** site: `0` before the second marker (including
  `machine_start_gcode`), then `k` from the marker of the (k+1)-th emitted
  instance onward. That covers the instance's layer and toolchange sites and
  `machine_end_gcode`. Degenerate instances emit no marker and are not counted.
  `layer_num` / `layer_z` are not bound at this site; canonical binds them only
  through per-call overrides.
- **Bed (`_print_first_layer_bed_temperature` + `GCodeWriter::set_bed_temperature`).**
  The module tracks the bed writer state as `last_bed_temperature`:
  - **Start sync.** After the start block the state is
    `bed_temperature_initial_layer_single`. Under `gcode_flavor = "klipper"` it
    is `0`, because canonical skips the start sync for Klipper. The start
    template is not parsed; canonical's template-`S` adoption is inside `#if 0`.
  - **Second-layer sync.** The state is set to that value again at the second
    `;LAYER_CHANGE` after any `;OBJECT:` marker. This stands in for canonical's
    per-object second-layer transition under the single-bed-key model (ticket 138).
  - **At a boundary.** If the resolved template has a line-leading `M140`/`M190`,
    only the state syncs. Otherwise `M140 S<bed> ; set bed temperature` is written
    when it differs from the state (equality de-dupe).
- **Nozzle (`_print_first_layer_extruder_temperatures` + `GCodeWriter::set_temperature`).**
  The module writes `nozzle_temperature_initial_layer` when it is > 0. There is
  no de-dupe. The line is spelled:
  - `M104 S<t> ; set nozzle temperature` for a single extruder;
  - `M104 S<t> T<n> ; set nozzle temperature` when the stream has any
    `ToolChange` with `from > 0 || to > 0`;
  - `G10 S<t>` / `G10 S<t> P<n>` under RepRapFirmware.

  `n` is the incoming tool, which is the `to` of the last `ToolChange` walked. The
  module emits these as `GCodeCommand::Raw`, not through
  `GcodeFlavor::set_temperature`. Per-filament fan-out and the SEMM arm are
  ticket 204.
- **Suppression (`custom_gcode_sets_temperature`).** The port is a module-private
  fn. A resolved-template line counts if, after leading spaces and tabs, it starts
  with `M<set>` / `M<wait>` (with or without `S`). `G10` counts only when
  `include_g10` is set and an `S<int>` parses. The match is case-sensitive and
  line-leading only: `;`-led lines and `M1040` do not count. The bed scan uses
  `140`/`190` with no `G10`. The nozzle scan uses `104`/`109`, with `G10` under
  RepRapFirmware.
- **`gcode_flavor`.** The module co-declares this host-runtime key as
  `type = "string"` with no `default`. An absent value means Marlin. Only two
  values change behaviour:
  - `"klipper"` skips the start-time bed state sync;
  - `"reprapfirmware"` selects the `G10` spelling and `include_g10`.
- **Deferred.** The BBL label-object block (`; stop printing object`, `M625`) and
  the `M624` skip/flush mask are not emitted; ticket 203
  (`docs/specs/orca-feature-gap/issues/203-by-object-m624-skip-flush-mask.md`)
  carries them. `M624` is not an injection point.

#### Placeholder engine (packet 186)

The `[key]` substitution domain is exactly the module's full
manifest-declared config-key set plus the legacy alias table. A `ConfigView` is
scoped to the module's own manifest, so a key that `machine-gcode-emit` cannot
resolve may be owned by a module that is not loaded. Key behaviour:

- **List-valued keys resolve from their first element, recursively.**
  Real 3MF input supplies per-extruder settings as vectors, so
  `nozzle_diameter` reaches the module as `ConfigValue::List(['0.4'])`
  rather than a scalar; `format_placeholder_value` renders element 0
  (canonical does the same `get_at(0)` read). An **empty** list is "no
  value" — the key stays out of the lookup and its placeholder stays
  unresolved rather than collapsing to an empty string (`M104 S` is a
  worse printer command than `M104 S[nozzle_temperature]`).
- **`first_layer_temperature` is an alias, not a manifest key.**
  It resolves through the `PLACEHOLDER_ALIASES` table entry
  `("first_layer_temperature", "nozzle_temperature_initial_layer")`,
  applied after the config sweep so a real key of the same name would win.
  Canonical's `GCode::update_placeholder_parser_with_variant_params` sets it
  unconditionally (`first_layer_temperature is a legacy alias of
  nozzle_temperature_initial_layer`); two config keys for one value could
  disagree, so it must not become a sixth `[config.schema]` key.
- **Unresolved placeholders pass through verbatim (brackets included) and
  do not fail the slice.** `run_gcode_postprocess` unions the unresolved
  keys from all configured templates into a `BTreeSet` and emits exactly **one**
  `slicer_sdk::host::log_warn` naming every unresolved key (sorted,
  deduplicated) and every injection point that contributed one, then
  continues and returns `Ok`. A fatal-on-unresolved policy was built and
  then **reverted before landing** (packet 186) after it broke three e2e
  tests on real OrcaSlicer-authored 3MF fixtures — failing the slice breaks
  composition because a template may legitimately reference keys owned by
  modules that are not loaded. An unclosed `[` is literal text and never
  enters the unresolved set.

## Path Optimization Output Contract (Normative)

This section pins down what `Layer::PathOptimization` guests are allowed to
emit through `gcode-output-builder` and how the host commits that output into
`LayerCollectionIR` (see `docs/02_ir_schemas.md` § IR 10).

### Inputs

- `layer-index: layer-idx` — the current layer.
- `regions: list<perimeter-region-view>` — read-only view of the layer.
- `output: gcode-output-builder` — same WIT resource used by post-pass, but
   the accepted method set is restricted by stage as described below.
- `collection: layer-collection-builder` — the staged entity-order view and
  permutation builder.
- `config: config-view` — the module's filtered configuration view.

### Pre-staged ordered_entities

- The host assembles `LayerCollectionIR.ordered_entities` deterministically
  from the committed per-layer arena (`PerimeterIR`, `InfillIR`, `SupportIR`)
  immediately *before* `Layer::PathOptimization` runs.
- Guests cannot append to or remove entries directly. They may reorder and
  reverse paths through the `layer-collection-builder` resource (packet 32;
  see "Per-stage layer WIT packages" above). An accepted permutation reassigns
  `topo_order`; arbitrary mutation outside that resource remains rejected at
  the host boundary.

### Accepted `gcode-output-builder` methods at PathOptimization

| Method                                 | Accepted? | Commit destination                                                                                                  |
|----------------------------------------|-----------|---------------------------------------------------------------------------------------------------------------------|
| `push-tool-change(from-tool, to-tool)` | yes       | Appended to `LayerCollectionIR.tool_changes` with `after_entity_index = ordered_entities.len() - 1` (or 0 if empty) |
| `push-comment(text)`                   | yes       | Appended to `LayerCollectionIR.annotations` as `Comment(text)` with the same anchor rule                            |
| `push-raw(text)`                       | yes       | Appended to `LayerCollectionIR.annotations` as `Raw(text)` with the same anchor rule                                |
| `push-move(cmd)`                       | rejected  | Fatal `FatalModule` diagnostic — no documented `LayerCollectionIR` mapping                                          |
| `push-retract(length, speed)`          | rejected  | Fatal `FatalModule` diagnostic                                                                                      |
| `push-unretract(length, speed)`        | rejected  | Fatal `FatalModule` diagnostic                                                                                      |
| `push-fan-speed(value)`                | rejected  | Fatal `FatalModule` diagnostic                                                                                      |
| `push-temperature(...)`                | rejected  | Fatal `FatalModule` diagnostic                                                                                      |

The `LayerAnnotation { after_entity_index, kind: Comment(..)|Raw(..) }` IR
record is the host-side carrier for guest comment/raw output. The default
`PostPass::GCodeEmit` emitter inserts each annotation as
`GCodeCommand::Comment` or `GCodeCommand::Raw` immediately after the entity
identified by its `after_entity_index`. Annotations whose anchor lies past
the last entity are emitted in declaration order at the end of the layer
(this covers empty-layer comments). Declaration order is preserved both
within an anchor and across the layer.

### z-hops

`gcode-output-builder` exposes one z-hop method available *only* at
`Layer::PathOptimization`:

The canonical declaration is `push-z-hop` in
`crates/slicer-schema/wit/deps/ir-types.wit`; the host accepts it for the
`Layer::PathOptimization` contract and commits it to `LayerCollectionIR.z_hops`.

This is the single, minimal z-hop output channel. Entity-order rewriting uses the `layer-collection-builder` resource (packet 32; see "Per-stage layer WIT packages" above).

#### Commit destination

- Each accepted call appends one `ZHop { after_entity_index, hop_height }`
  entry onto `LayerCollectionIR.z_hops`.
- Guests that never call `push-z-hop` leave `z_hops` empty.

#### Validation (host, normative)

The host validates each `push-z-hop` call at commit time. A failed call
aborts the layer with `LayerStageError::FatalModule` (no partial commit).

| Rule                                  | Reject condition                                                                     |
|---------------------------------------|--------------------------------------------------------------------------------------|
| `after-entity-index` in bounds        | `after_entity_index >= ordered_entities.len()` (and `ordered_entities` is non-empty) |
| `after-entity-index` for empty layers | any value other than `0` when `ordered_entities.len() == 0`                          |
| `hop-height` finite                   | `!hop_height.is_finite()`                                                            |
| `hop-height` strictly positive        | `hop_height <= 0.0`                                                                  |

Required diagnostic fields on rejection:

- stage id (`Layer::PathOptimization`)
- module id
- the rejected method (`push-z-hop`)
- the index of the rejected call in the guest's emit sequence
- the failing field (`after-entity-index` or `hop-height`) and its value

#### Deterministic insertion semantics

- The host commit step preserves the guest's emit order across all
  `push-z-hop` calls within a single invocation.
- When multiple z-hops share the same `after-entity-index`, they appear in
  `LayerCollectionIR.z_hops` in the order the guest emitted them.
- Repeated runs over identical input produce bit-identical `z_hops` vectors.

#### Downstream emission

- `DefaultGCodeEmitter` consumes `LayerCollectionIR.z_hops` deterministically
  by `after_entity_index`, lifting to `layer.z + hop_height` and returning to
  `layer.z` immediately after the entity at that index. An empty `z_hops`
  vector emits no hop commands.

#### Out of contract

- `push-move`, `push-retract`, `push-fan-speed`, and `push-temperature`
  remain rejected at `Layer::PathOptimization`.
- Reordering `ordered_entities` uses `layer-collection-builder.set-entity-order` (packet 32). Appending arbitrary new entities or removing existing entries outside of that resource is still rejected.

### Determinism & identity

- For a fixed input layer arena, repeated runs of `Layer::PathOptimization`
  must produce the same `tool_changes`, `annotations`, and (since the host
  forbids reorder) the same `ordered_entities` and `topo_order`.
- The host commit step is order-preserving with respect to the guest's call
  sequence on the builder.

### Out-of-contract rejection

- The diagnostic produced for any rejected method must include: stage id,
  module id, the rejected method name (or `GcodeCommandCollected` discriminant),
  and the index of the rejected call in the guest's emit sequence.
- Rejection aborts the layer (per the existing `LayerStageError::FatalModule`
  contract). The pre-staged `LayerCollectionIR` is *not* surfaced to
  downstream stages when commit fails.

### Host nearest-neighbour fallback (packet 33)

Packet 33 migrated the host's nearest-neighbour entity-ordering fallback into the `path-optimization-default` module. The host no longer carries an entity-ordering fallback; if no module claims `path-optimization` on a layer, the layer's `ordered_entities` is the order produced by upstream stages (no NN reorder). Packet 18 is marked superseded.

## Builder Lifecycle Contract (Normative)

Output builder resources (`*-output-builder`) are invocation-scoped:

- Valid only during the active exported function call.
- Must not be cached across calls by the module.
- Host invalidates/drops builders immediately after return.

Attempting to reuse an invalidated builder is a fatal contract error.

## Valid Reads/Writes

### Paint reads

Paint data reaches modules through `SliceIR`, not through a dedicated paint IR.
Per-variant polygons and per-segment annotations are written into
`SliceIR.regions` by `PrePass::PaintSegmentation`. The
`Layer::PaintRegionAnnotation` stage remains a reserved no-op host boundary;
declare the slice paths you need:

```toml
reads = ["SliceIR.regions.segment_annotations"]
```

<!-- NOTE: Packet 95 deleted the standalone `PaintRegionIR` *Rust struct* (per-variant
     polygons were inlined into `SliceIR.regions[*]` via `SlicedRegion.variant_chain`),
     so the per-semantic dotted read paths `PaintRegionIR.FuzzySkin` / `.SupportEnforcer`
     / `.SupportBlocker` / `.Material` / `.Custom.<id>` no longer exist and were removed
     from this section. HOWEVER, `PaintRegionIR` survives as the ir-access
     read-attribution NAME for the `PaintRegionLayerView` WIT accessor <!-- VERIFY: no `runtime_reads.push("PaintRegionIR")` call site exists in `crates/slicer-wasm-host/src/`; confirm where the host stamps this attribution -->: the ir-access contract mandates
     `Layer::Perimeters => reads ["SliceIR", "PaintRegionIR"]`
     (`crates/slicer-scheduler/tests/contract/core_module_ir_access_contract_tdd.rs`).
     The `classic-perimeters` / `arachne-perimeters` manifests declaring
     `reads = ["SliceIR", "PaintRegionIR"]` are therefore CORRECT and contract-required —
     NOT dangling. Do not remove them. -->

### Wall feature flags

```toml
reads  = ["PerimeterIR.regions.walls.feature_flags"]   # fuzzy skin post-processor
writes = ["PerimeterIR.regions.walls.feature_flags"]   # if modifying flags
```

### Narrow write paths (Normative — packets 24 / 25)

Write declarations must use the **narrowest path that covers every host-side
write instrument the module triggers**. Coarse top-level paths
(e.g. plain `"PerimeterIR"`) are no longer acceptable for modules that mutate
specific sub-fields; the host rejects manifests whose declared writes are
broader than the writes the host actually performs. The narrow-path canon for
the perimeter / seam pipeline:

| Builder call                                                      | Narrow write path required                                                            |
|-------------------------------------------------------------------|---------------------------------------------------------------------------------------|
| `perimeter-output-builder.push-wall-loop(...)`                    | `"PerimeterIR.regions.walls"`                                                         |
| `perimeter-output-builder.push-reordered-wall-loop(...)`          | `"PerimeterIR.regions.walls"` (rotates feature flags in place — same write target)    |
| `perimeter-output-builder.push-resolved-seam(...)`                | `"PerimeterIR.resolved-seam"` (note dot-separated; not `regions.resolved_seam`)       |

IR path format:

- Dot-separated, host-canonical (snake_case identifiers; for example,
  `paint_config:fuzzy_skin:line_width` uses the wire form).
- The leading IR name (e.g. `PerimeterIR`, `SliceIR`) is required.
- No wildcards — every write target must be explicit. Host emits a fatal
  diagnostic listing the actual write targets if a module's `writes`
  declaration does not cover all of them.

---

## Config Field Types Reference

| Type            | Description                | Extra keys                   |
|-----------------|----------------------------|------------------------------|
| `"bool"`        | Boolean checkbox           | —                            |
| `"int"`         | Integer                    | `min`, `max`, `step`         |
| `"float"`       | Floating point             | `min`, `max`, `step`, `unit` |
| `"string"`      | Free text                  | `max_length`                 |
| `"enum"`        | Fixed set of string values | `values` (expected for an enum) |
| `"float-list"`  | List of floats             | `min`, `max`, `min_list_length`, `max_list_length` |
| `"string-list"` | List of strings            | `min_list_length`, `max_list_length` |
| `"percent"`     | Value expressed as a % of a caller-supplied base (resolved module-side via `ConfigView::get_abs_value(key, base)`) | `min`, `max`, `step` |
| `"float_or_percent"` | Absolute float OR a percent literal, resolved at read time via `ConfigView::get_abs_value(key, base)` | `min`, `max`, `step`, `unit` |

The supported type strings are `bool`, `int`, `float`, `string`, `enum`,
`float-list`, `string-list`, `percent`, and `float_or_percent`. The scheduler
parser stores the `type` string and the optional fields; the exact supported
set is listed by `slicer_schema::VALID_CONFIG_TYPES`.

### Common per-field keys (apply to every type)

| Key       | Type             | Purpose                                                          |
|-----------|------------------|------------------------------------------------------------------|
| `display` | string           | UI label shown next to the field.                                |
| `description` | string       | UI tooltip / help text.                                          |
| `group`   | string           | UI grouping hint (becomes a section header in the settings tab). |
| `advanced` | bool            | Hidden by default; revealed only in advanced view.               |
| `selector` | bool           | Marks a key used to select a module or execution path; selector keys must be unavailable at narrower per-region scopes. |
| `base_key` | string          | Absolute config key used as the base for `percent` and `float_or_percent` values. |
| `denied_scopes` | array of strings | The key's scope eligibility, as a per-key **deny list** (ADR-0069): scopes where the key **cannot** be stated. Statable scopes are `global`, `object`, `layer_range`, `modifier`, `paint_semantic`, `extruder`, and `tool`; an absent (or empty) `denied_scopes` means the key may be stated at every scope (`global`, `object`, `layer_range`, `modifier`, `paint_semantic`, `extruder`, `tool`). This is the sole per-key scope-eligibility mechanism for both host and module-declared keys. A statement at a denied scope is rejected loudly at resolution (`ResolutionError::ScopeDenied`, see `docs/04_host_scheduler.md`). Every unknown scope string is rejected at manifest load. `extruder` joined the vocabulary in ADR-0075; see "Per-extruder and per-tool config namespaces (ADR-0075)" for what that costs an un-updated third-party manifest. |
| `vector_scope` | string | The key's Orca array explosion axis (ADR-0075): `"none"` (or absent) means the key is not a per-index vector, `"tool"` means element `i` of an authored `["…", …]` belongs to `tool_config:<i>:<key>`, and `"extruder"` means it belongs to `extruder_config:<i>:<key>`. Required to be `none` on `-list` field types. Reconciled across declarers; disagreement is fatal (`RegistryLoadError::VectorScopeDisagreement`). See "Per-extruder and per-tool config namespaces (ADR-0075)". |
| `tags`    | array of strings | UI taxonomy tags for sub-tab filtering and search (free-form). Emitted as `[]` when absent. |
| `config_block` | bool (optional) | Whether the key is emitted in the G-code `CONFIG_BLOCK`. Default `true`: any declaration (host or module manifest) that does not set the flag emits the key whenever the resolved config carries it. A `false` on any declaration wins — reconciliation marks the key `omit_from_config_block` when any host row or declaring module sets it. |

The live registry's `config_block = false` roster (pinned by
`resolved_config_view_tdd`) includes `thumbnail_path`, `silent_mode`,
`mmu_segmented_region_max_width`, `mmu_segmented_region_interlocking_depth`,
`interlocking_beam`, the wipe-tower fast-purge keys, the
lifecycle/holder keys, `bed_exclude_area`, `start_end_points`,
`small_perimeter_speed`, `small_perimeter_threshold`, and the six fuzzy-skin
noise parameters (`fuzzy_skin_scale`, `fuzzy_skin_octaves`,
`fuzzy_skin_persistence`, `fuzzy_skin_ripples_per_layer`,
`fuzzy_skin_ripple_offset`, `fuzzy_skin_layers_between_ripple_offset`) plus the
host-only `fuzzy_skin_noise_type` selector row. The `mmu_segmented_region_*`
rows and `interlocking_beam` are excluded because their emission would change
`CONFIG_BLOCK` bytes for every print; `silent_mode` is excluded because it only
selects the stealth
variant of the configured `machine_max_*` pairs for the time estimator (the
emitted envelope keeps the normal entry), so it must not move the block's
bytes; `thumbnail_path` is the fork-only runtime key; the fuzzy-skin noise
parameters are excluded so adding the five noise generator modules keeps
default `CONFIG_BLOCK` bytes identical to the post-259a baseline (packet
orca-feature-gaps_10 AC-N1). Emission order is deterministic (`BTreeMap`).

When a `CONFIG_BLOCK` value is a string, the serializer escapes it per
canonical `escape_string_cstyle` (`ConfigOptionString::serialize`, OrcaSlicer
`Config.cpp`): a string value in any declaration's key is serialized with
`\n`, `\r`, `\\`, and `\"` escapes so multi-line values (for example
`machine_start_gcode`) round-trip on one `; key = value` line through
OrcaSlicer's `ConfigBase::load_from_gcode_file`.

#### Tag conventions

Tags are free-form strings; the host does not validate them. Module authors
should follow these conventions so the studio's filters and search behave
consistently across modules:

- **Difficulty:** `"basic"`, `"advanced"`, `"experimental"`.
- **Area:** `"walls"`, `"infill"`, `"support"`, `"cooling"`, `"top-bottom"`,
  `"adhesion"`, `"seam"`, `"speed"`, `"travel"`, `"quality"`.
- **Mode flags:** `"multi-material"`, `"tree-support"`, `"ironing"`.

Do not namespace tags (e.g. write `"walls"`, not `"area:walls"`). The studio
matches bare strings against its taxonomy; namespacing only adds parsing
burden for no semantic gain.

### Numeric Bounds Enforcement

`min` and `max` on numeric fields (`int`, `float`, `float-list`, `percent`,
`float_or_percent`)
are not UI hints — they are enforced by the host resolver. The host builds a
`ConfigBoundsIndex` from every loaded module's `[config.schema]` at startup,
and `resolve_global_config` / `resolve_per_object_configs` /
`resolve_per_paint_semantic_configs` reject out-of-range values with
`ConfigResolutionError::OutOfRange` before the value is written into
`ResolvedConfig`. Inclusive bounds on both ends: `min <= value <= max`.

- **NaN and non-finite values** for numeric fields are treated as out-of-range
  and rejected.
- **List elements** (`float-list`, including integer-valued entries) are validated element-wise
  against the same `[min, max]`; the first offending element is reported
  with its `index`.
- **Strictest wins on collision**: when several modules declare bounds for
  the same key, the effective range is the intersection. If two modules
  declare disjoint ranges, every value for that key is rejected and the
  host emits a `log::warn!` at module-load time naming the contributors.

### Unit Values (for UI rendering)

| Unit      | Renders as         |
|-----------|--------------------|
| `"mm"`    | `X mm`             |
| `"ratio"` | `X%` (value × 100) |
| `"deg"`   | `X°`               |
| `"mm/s"`  | `X mm/s`           |
| `"ms"`    | `X ms`             |

---

## Test Guest Fixtures (Informative)

`crates/slicer-wasm-host/test-guests/` holds minimal WASM components used as fixtures by host
integration tests under `crates/slicer-runtime/tests/`. They exercise the
WIT boundary with real `wasm32-unknown-unknown` artifacts, complementing
the in-process mock host provided by `slicer-sdk`'s `test` feature
(see `docs/05_module_sdk.md`'s test-support guidance). The two paths
target different concerns and are not interchangeable:

| Concern                                                  | Vehicle                          |
|----------------------------------------------------------|----------------------------------|
| Module author unit-tests their stage logic               | `slicer-sdk` test support (no WASM) |
| Host verifies dispatch, IR resources, ABI, surface drift | `crates/slicer-wasm-host/test-guests/*.component.wasm` |

### Layout

Each guest under `crates/slicer-wasm-host/test-guests/` is a standalone Cargo crate with its own `[workspace]` (it
targets `wasm32-unknown-unknown`, so it cannot live inside the host
workspace) and `crate-type = ["cdylib"]`. The build pipeline produces
`<guest>.component.wasm` next to the source directory; that file is the
artifact host tests load via `include_bytes!` / `std::fs::read`.

```text
crates/slicer-wasm-host/test-guests/
├── layer-infill-guest/
│   ├── Cargo.toml                      # standalone workspace, cdylib
│   └── src/lib.rs
├── layer-infill-guest.component.wasm   # built artifact, checked in
├── …
└── sdk-prepass-guest/
    └── …
```

### Two families

**Hand-rolled WIT guests** spell the WIT inline via
`wit_bindgen::generate!({ inline: r#"…"# })` rather than referencing
the canonical `crates/slicer-schema/wit/`. They are deliberately decoupled from the canonical
surface so host instantiation will fail loudly if the canonical WIT drifts in a way
that breaks ABI compatibility. They are the primary regression vehicle
for type-identity, resource-handle, and dispatch correctness.

| Guest                | World                       | Verifies                                                                  |
|----------------------|-----------------------------|---------------------------------------------------------------------------|
| `layer-infill-guest` | `slicer:layer-infill/infill-module` | One-stage target: the `Layer::Infill` export, output builders, paint queries, region-key commit |
| `prepass-guest`      | `slicer:prepass-mesh-analysis/mesh-analysis-module` | One-stage target: the `PrePass::MeshAnalysis` export (mesh analysis, paint) |
| `finalization-guest` | `slicer:finalization-layer-finalization/layer-finalization-module` | One-stage target: the `PostPass::LayerFinalization` export — `LayerCollectionView` reads + `FinalizationOutputBuilder` writes |
| `postpass-guest`     | `slicer:postpass-gcode-postprocess/gcode-postprocess-module` | One-stage target: the `PostPass::GCodePostProcess` export — `gcode-command` round-trip; gcode-only (text coverage is provided by `sdk-postpass-text-guest`) |

**SDK round-trip witnesses** are authored *purely* through the
`#[slicer_module]` proc-macro from `slicer-sdk`. They contain no inline
WIT and no manual `wit_bindgen` glue; the macro must emit every binding
for the binary to link. They prove the SDK codegen path produces valid
guests against `crates/slicer-schema/wit/`.

| Guest                          | Stage                         | Notes                                                                                           |
|--------------------------------|-------------------------------|-------------------------------------------------------------------------------------------------|
| `sdk-prepass-guest`            | `PrePass::MeshAnalysis`       | Macro-only PrePass round-trip witness                                                            |
| `sdk-layer-infill-guest`       | `Layer::Infill`               | Macro-only Layer round-trip witness                                                              |
| `sdk-layer-pathopt-guest`      | `Layer::PathOptimization`     | Macro-only PathOptimization witness                                                              |
| `sdk-finalization-guest`       | `PostPass::LayerFinalization` | Macro-only finalization witness                                                                  |
| `sdk-postpass-text-guest`      | `PostPass::TextPostProcess`   | Macro-only text-postprocess witness                                                              |
| `path-optimization-multi-read` | `Layer::PathOptimization`     | Asserts the macro `get-ordered-entities`-call-once cache contract; counterpart to the host counter `HOST_GET_ORDERED_ENTITIES_TOTAL_CALLS` |

The tables above name the primary witnesses. The directory also holds dispatch-coverage guests (`dispatch-layer-*`), roundtrip guests (`*-roundtrip-guest`), an echo guest (`infill-postprocess-echo-guest`), and diagnostic/bridge guests (`sdk-host-bridge-guest`, `sdk-support-diagnostic-guest`, `support-anchored-reach-guest`, `prepass-layer-planning-guest`); the on-disk listing under `crates/slicer-wasm-host/test-guests/` is authoritative for the full set.

### Build & Freshness Contract (Normative)

Each guest is built with `cargo build --target wasm32-unknown-unknown --release`
followed by `wasm-tools component new` to produce the `.component.wasm` artifact.
Every guest of both trees builds into the single shared target directory
`<ws_root>/target/guests` (real layout
`target/guests/wasm32-unknown-unknown/release/`), so dependency compilation is
reused across guests. Per-guest `[workspace]` sentinels are retained; guests
remain separate workspaces.

- `cargo xtask build-guests` — consults the freshness check and rebuilds **only
  the guests it reports stale**; a clean tree is a no-op. An infrastructure
  error (exit `3`) aborts and never falls back to a full rebuild.
- `cargo xtask build-guests --force` — unconditional full rebuild of every
  discovered guest, the pre-packet-253 behaviour; skips the freshness check
  entirely.
- `cargo xtask build-guests --check` — verify only; decodes each
  `.component.wasm` artifact and compares its embedded WIT world against the
  canonical WIT for its stage, answering freshness by exit code: `0` fresh,
  `1` stale (embedded world drift), `3` infrastructure error when
  `wasm-tools` is unavailable, the canonical WIT set is unreadable/empty, zero guests are discovered, or a guest manifest fails its shape predicate during discovery (a fatal skip). Skip lines are informational only for directories
  on the `NON_GUEST_DIRS` roster in `xtask/src/build_guests.rs` — today the
  single sanctioned non-guest is
  `crates/slicer-wasm-host/test-guests/witness` — never for a manifest under a
  guest walk root that stopped matching the guest contract. The check has a
  second staleness source:
  **guest-lockfile divergence**, where two guest lockfiles resolve different
  versions of the same crate within one semver-compatibility line. It prints one
  deterministic line per diverging crate naming `--sync-locks` as the remedy, and
  it folds into exit `1`, never exit `3`. Semver-major coexistence inside a
  single lock (syn 1.x alongside 2.x) is not divergence.
- `cargo xtask build-guests --accelerated --check` — verify accelerated guest
  artifacts under the mode-distinct namespace `target/guests-accelerated/`,
  with the same exit-code semantics (`0` fresh, `1` stale, `3` infrastructure
  error) and the accelerated policy/toolchain identity. It never accepts an
  opposite-mode artifact: a clean ordinary artifact is not evidence that the
  accelerated artifact is fresh, and vice versa. `cargo xtask build-guests
  --accelerated` rebuilds only the stale accelerated guests; `--accelerated
  --force` is the unconditional accelerated rebuild.
- `cargo xtask build-guests --sync-locks` — regenerates every guest lockfile in
  one pass. It skips guests that are members of the root workspace (those
  without their own `[workspace]` sentinel), because `cargo generate-lockfile`
  there would clobber the ROOT `Cargo.lock`; those guests resolve against the
  root workspace lock, and their own committed lockfiles are vestigial and are
  excluded from divergence analysis.
- `cargo xtask build-guests --list` — list the discovered guests without
  building.

Shared-crate Cargo.toml inputs, including `crates/slicer-sdk/Cargo.toml`, may
trigger guest staleness even when the edit is guest-inert. After such an edit,
run `cargo xtask build-guests` and then `cargo xtask build-guests --check`.

Artifact verification compares the resolved stage export with canonical
declarations in both directions; non-exported stage and shared interfaces are
checked as embedded subsets, and embedded packages outside `root:component`,
the five shared packages, and the resolved stage package are rejected. An
empty or unreadable canonical WIT set, or an embedded WIT parse failure, is an
infrastructure error and never a fresh result.

Artifact-derived stage resolution is cross-checked against core guests'
manifest `[stage].id`; test guests without manifests use artifact resolution
as their sole stage resolver, and mismatches are stale.

There are two independent gates that enforce freshness, each with its own owner and rule:

- **xtask artifact gate** (`cargo xtask build-guests --check` in `xtask/src/build_guests.rs`): artifact verification as above; the fingerprint covers code inputs only, derived per guest from its Cargo path-dependency closure (dependencies, target-specific dependencies, and build-dependencies; never `dev-dependencies`). Version probes (`rustc -vV`, `wasm-tools --version`) and the canonical-WIT parse are memoized once per invocation rather than once per guest. This gate also carries the lock-convergence check described above.

The freshness sidecar uses format/version `v3-` (`FINGERPRINT_VERSION`). It is
written last, only after verification succeeds, and is invalidated on failed
verification. Complete v3 inputs are the workspace `Cargo.toml`, guest
`Cargo.lock`, `rustc -vV`, `wasm-tools --version`, and the per-guest code-input
closure. v3 differs from v2 only in how every `Cargo.toml` is hashed: through
`manifest_fingerprint_bytes`, which parses the manifest, strips
`[dev-dependencies]` (top-level and per-`target.<cfg>`) and the
`[[test]]`/`[[bench]]`/`[[example]]` arrays, and re-serializes it, so comments,
formatting and test-only sections cannot mark a guest stale while `package`,
`lib`, `features`, dependency, build-dependency, `workspace` and profile edits
still do. An unparseable manifest is hashed raw. Moving from v2 to v3 makes
every existing sidecar stale once; one `cargo xtask build-guests` refreshes them.

- **host-side contract test** (`crates/slicer-runtime/tests/contract/guest_fixture_freshness_tdd.rs`): independent of xtask and unaffected by packets 229–231. It hardcodes its own guest list (`GUESTS`, 8 entries measured 2026-08-19), applies its own mtime rule (a guest's `src/lib.rs` newer than its artifact is stale), and fails when an expected `.component.wasm` is missing, an artifact is suspiciously small (< 100 bytes — i.e. not a real component), or the mtime rule is violated. The test `build_script_check_mode_reports_freshness` in that file currently asserts nothing — it early-returns when `test-guests/build-test-guests.sh` is absent (which it is). Packet context lives in `docs/spec_packets/_OLD/232-freshness-gate-docs.md`. See that section (heading `## Reported, not fixed`).

Prerequisites for rebuilding (`rustup target add wasm32-unknown-unknown`
and `cargo install wasm-tools`) are required only when modifying a guest.
Contributors who do not touch `crates/slicer-wasm-host/test-guests/` can run
`cargo test --workspace` against an unmodified tree because the
`.component.wasm` artifacts are committed.

### Signal-Encoding Convention

Test guests have no real geometry to emit. To make boundary semantics
observable from host-side asserts, they encode inputs into the spare
fields of output records. The recurring pattern across the hand-rolled
guests is:

- `point3-with-width.z`           — echo of input `region.z`.
- `point3-with-width.flow_factor` — input region count or layer index.
- `point3-with-width.width`       — total polygon count across regions.
- A single `push-comment("regions=N walls=M infill=K")` per layer.
- One `push-tool-change` per active region for ordering proofs.

Host tests then assert against `ExtrusionPathIR.points[0]` (or the
flushed `LayerCollectionIR.tool_changes` / `annotations`) to verify
that data crossed the boundary intact, paint queries were honoured,
and per-region identity (`region-key`) survived the commit path.
This convention is *informative* — guest authors are free to encode
signals differently as long as the matching host test reads them back.

### 3MF TriangleSelector child ordering

OrcaSlicer / PrusaSlicer / BambuStudio's `TriangleSelector::serialize`
walks subdivided children in **reverse index order**
(`for child_idx = split_sides; child_idx >= 0; --child_idx`). Any decoder
of 3MF paint hex sequences MUST iterate child slots in reverse before
recursing, otherwise painted states land on the wrong sub-triangle
positions. The canonical handling lives in
`decode_strokes_for_channel` (`crates/slicer-model-io/src/loader.rs`).
