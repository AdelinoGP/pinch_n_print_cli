# Pinch 'n Print — slicer-helpers Crate

> **Status (as of this writing).**
> - The `repair`, `decimate`, and STEP import Rust APIs in this document are
>   implemented and shipped in `crates/slicer-helpers/src/`.
> - The CLI subcommands described below are exposed via the **`pnp_cli`**
>   binary (Packet 69). The live invocations are `pnp_cli mesh repair`,
>   `pnp_cli mesh decimate`, `pnp_cli mesh import`, and `pnp_cli mesh convert`.
>   The `slice` operation is served by the `pnp_cli slice` subcommand.
> - On-disk **STL**, **OBJ**, and **3MF** input and output are all wired
>   through. OBJ and 3MF output writers (`write_obj`, `write_3mf`) are
>   implemented in `crates/slicer-model-io/src/writer.rs` (Packet 71,
>   TASK-060). The `--format obj`, `--format 3mf`, and `--output-format
>   obj|3mf` flags are fully operational end-to-end.

> **Signatures are authoritative in rustdoc, not here.** Run
> `cargo doc -p slicer-helpers --no-deps` (and `-p slicer-model-io` for the mesh
> writers/loaders) for exact function and type signatures. This document owns what code
> cannot express — invariants, ordering, error semantics, CLI surface, and the
> coordinate contract — and links to the API rather than restating it, so a
> renamed parameter or changed return type cannot silently drift the docs.

## Purpose

`slicer-helpers` is a library crate providing **pre-pipeline mesh processing operations**. It runs before any WASM module is loaded and before the slicing pipeline starts. Its outputs are `MeshIR` values (or modified `MeshIR` values) consumed by the host's standard pipeline entry point.

These operations are hosted here because they require native libraries or algorithms that cannot be expressed inside the WASM sandbox, produce or transform `MeshIR` that the pipeline then consumes, and are invoked directly via host CLI subcommands rather than through the module scheduler.

---

## Scope

**In scope:**

| Feature             | CLI subcommand           | Description                                                                       |
|---------------------|--------------------------|-----------------------------------------------------------------------------------|
| Mesh repair         | `pnp_cli mesh repair`    | Manifold fixing: degenerate removal, orientation normalization, open-edge closure |
| Mesh decimation     | `pnp_cli mesh decimate`  | QEM triangle-count reduction with configurable error budget                       |
| STEP import         | `pnp_cli mesh import`    | STEP/STP → triangulated `MeshIR`, including unit normalization                    |
| OBJ / 3MF output   | (writer API)             | `write_obj` / `write_3mf` serializers in `crates/slicer-model-io/src/writer.rs` |
| Mesh convert/split  | `pnp_cli mesh convert`   | Load STL/OBJ/3MF, split into connected components, write target format            |

**Out of scope:**

| Item                              | Reason                                                          |
|-----------------------------------|-----------------------------------------------------------------|
| STL / OBJ / 3MF import            | Handled by the host's existing format loaders in `pnp_cli`      |
| Per-layer geometry operations     | Pipeline module concerns using `slicer-core` and Clipper        |
| WASM module execution             | Owned by `slicer-runtime` scheduler                             |
| Boolean modifier volume execution | Handled per-layer by `slicer-core` Clipper ops (pipeline stage) |
| Any rendering or preview code     | Frontend (Bevy) concern                                        |
| Paint / region metadata in 3MF    | GUI-authored; `write_3mf` emits geometry-only packages          |

---

## Crate Structure

```
crates/slicer-helpers/
├── Cargo.toml
└── src/
    ├── lib.rs               — public API surface; re-exports from sub-modules
    ├── repair.rs            — mesh manifold repair
    ├── decimate.rs          — QEM mesh decimation
    ├── split.rs             — connected-component splitting (`mesh convert`)
    └── import/
        ├── mod.rs           — shared import utilities, unit conversion
        └── step.rs          — STEP/STP → MeshIR pipeline
```

Test files follow the project-wide TDD convention (tests fail before implementation):

```
crates/slicer-helpers/
└── tests/
    ├── repair_tdd.rs
    ├── decimate_tdd.rs
    ├── split_tdd.rs
    └── import_step_tdd.rs
```

---

## Dependency Rules

`slicer-helpers` must obey the following dependency constraints:

| Dependency      | Allowed | Reason                                                              |
|-----------------|---------|---------------------------------------------------------------------|
| `slicer-ir`     | Yes     | Reads and writes `MeshIR`                                           |
| `nalgebra`      | Yes     | Geometry math for repair and decimation                             |
| `meshopt`       | Yes     | QEM decimation (see §Decimation)                                    |
| `truck-stepio`  | Yes     | STEP parser (see §STEP Import)                                      |
| `truck-meshalgo` | Yes     | BRep triangulation via `robust_triangulation` (see §STEP Import)   |
| `slicer-core`   | No      | Core is a peer crate; helpers must not create circular dependencies |
| `slicer-runtime`| No      | Host depends on helpers, not the reverse                            |
| `wasmtime`      | No      | No WASM runtime in this crate                                       |
| Any GUI crate   | No      | Zero UI code                                                        |

Workspace dependencies pinned in the root `Cargo.toml`:

```toml
meshopt       = "0.6"
truck-stepio  = "0.3"
truck-meshalgo = "0.4"   # provides BRep meshing; truck-meshing was not used
truck-modeling = "0.6"   # dev-dependency for test fixtures
```

---

## Fixture Feature Inventory Helper

<!-- VERIFY: this section previously documented a `measure_stl_feature_inventory`
     function and a `FeatureInventory` struct in this crate, plus a
     `crates/slicer-helpers/tests/feature_inventory_tdd.rs` test. None of those
     symbols or that test file exist anywhere in the tree (grep returns zero
     hits). They appear to have been planned but never implemented. The fixture
     feature-inventory gate itself is real and lives in
     `12_architecture_gate_metrics.md` § "Fixture Feature Inventory
     Verification", which describes the inventory as regenerated by a dispatched
     binary-STL parser without naming a `slicer-helpers` entry point. Restore a
     concrete API description here only once such a helper actually exists. -->

The fixture feature-inventory gate is defined in
`12_architecture_gate_metrics.md` § "Fixture Feature Inventory Verification".
No `slicer-helpers` public function currently implements it under the names this
section once claimed — see the note above.

## Coordinate System Contract

All operations in this crate input and output values via `slicer_ir::Point3`,
whose storage is **`f32` in millimetres** today. The "1 internal unit = 100 nm"
hazard described in `docs/08_coordinate_system.md` applies to the per-layer
integer-coordinate modules (Clipper / `slicer-core` polygon math); it does
**not** describe how `MeshIR` vertices are stored. The STEP importer therefore
converts a STEP file's declared units directly into `f32 mm` and stores into
`Point3`. All other operations (repair, decimate) receive and emit already-
converted `mm` coordinates and must not apply any unit conversion.

Reference: `08_coordinate_system.md` — integer-coord unit definitions
for downstream pipeline modules.

Unit conversion table for STEP import (STEP native → `f32 mm` in `Point3`):

| STEP declared unit       | Factor to `f32 mm` |
|--------------------------|--------------------|
| Millimetre (most common) | × 1                |
| Metre                    | × 1,000            |
| Inch                     | × 25.4             |
| Micrometre               | × 0.001            |

If the STEP file declares no unit, the importer must default to millimetres and emit a structured warning.

---

## Feature: Mesh Repair

### Purpose

Fixes non-manifold geometry in imported meshes so the slicer pipeline always receives a closed, consistently oriented triangle mesh. Equivalent to OrcaSlicer's admesh-based repair pipeline applied at import time.

### Algorithm (Three Phases, Sequential)

**Phase 1 — Degenerate triangle removal**

A triangle is degenerate if the squared magnitude of its edge-vector cross
product is below `2e-16` (the code's `is_degenerate` predicate in
`crates/slicer-helpers/src/repair.rs`). This is a near-zero-area test on the
mesh's native `f32` mm coordinates; it is not tied to the 100 nm integer-unit
system described in `docs/08_coordinate_system.md`, which does not apply to
`MeshIR` storage. Degenerate triangles are removed before any other operation
because they poison normal computation.

Criterion: `||(v1 - v0).cross(v2 - v0)||² < 2e-16`

**Phase 2 — Face orientation normalization**

Starting from the triangle with the most negative Z centroid (chosen for determinism), flood-fill across shared edges and flip any neighbouring triangle whose shared-edge winding is inconsistent with the propagation front.

If the mesh has multiple disconnected components, run one flood-fill per component. Orientation of each component is resolved independently; the final orientation of a component is set so its outward normals point away from its centroid.

**Phase 3 — Open-edge closure**

An open edge is an edge referenced by exactly one triangle. After Phases 1 and 2, collect all open edges, group them into boundary loops by shared vertex, and cap each loop with a fan of triangles originating at the loop centroid.

If a boundary loop contains more than `MAX_REPAIR_CAP_VERTICES = 256` vertices, the repair emits a non-fatal `RepairWarning::LargeCapLoop { vertex_count }` and skips that loop (it is too large to fan-cap reliably without introducing self-intersections). The caller still receives `Ok(result)` with the partially-repaired mesh; the presence of `LargeCapLoop` in `result.stats.warnings` is the signal that one or more components were not fully closed. (There is no per-component `repaired` boolean; the warning vector is the sole indicator.)

### Output

```rust
pub struct RepairResult {
    pub mesh: MeshIR,
    pub stats: RepairStats,
}

pub struct RepairStats {
    pub degenerate_removed: usize,
    pub faces_reoriented: usize,
    pub open_edges_closed: usize,
    pub components: usize,
    pub warnings: Vec<RepairWarning>,
}

pub enum RepairWarning {
    LargeCapLoop { vertex_count: usize },
    MultipleComponents { count: usize },
}
```

### Public API

`slicer_helpers::repair` (see rustdoc for the exact signature) takes a possibly
non-manifold `MeshIR` and returns a `RepairResult`. **Contract:** the output mesh
is manifold *unless* `result.stats.warnings` contains a `LargeCapLoop` (a loop
too large to fan-cap was skipped); the warning vector — not any per-component
boolean — is the sole indicator of an incomplete repair.

### CLI Subcommand: `pnp_cli mesh repair`

```
pnp_cli mesh repair --input <path> --output <path> [--format <stl|obj|3mf>] [--stats]

Options:
  --input     Input mesh file (STL, OBJ, or 3MF)
  --output    Output mesh file path
  --format    Output format (stl | obj | 3mf). Defaults to inferring from the
              output extension, then from the input extension. All three
              formats are wired through `write_mesh` in
              crates/pnp-cli/src/helpers_cmd.rs.
  --stats     Emit start / warning / done events as line-delimited JSON
              on stderr.
```

Exit codes:

| Code | Meaning                                                                |
|------|------------------------------------------------------------------------|
| 0    | Repair succeeded; mesh is fully manifold                               |
| 1    | Repair partially succeeded; some loops were skipped (warnings present) |
| 2    | Input file not found or unreadable, or output writer unsupported       |
| 3    | Input mesh is empty                                                    |

---

## Feature: Mesh Decimation

### Purpose

Reduces triangle count via quadric error metric (QEM) edge collapse. Used to reduce high-resolution imported meshes (photogrammetry scans, STEP tessellations) to a size the slicer pipeline can process efficiently without losing print-relevant detail.

### Library: `meshopt`

Decimation is implemented via the `meshopt` crate (Rust bindings to meshoptimizer), which provides `simplify_decoder` (quality-preserving) and `simplify_sloppy_decoder` (faster, aggressive) functions. `meshopt` was chosen over a custom QEM implementation because:

- Battle-tested in game engine production use cases
- The `simplify` function implements the same Garland-Heckbert QEM algorithm used in OrcaSlicer's `QuadricEdgeCollapse.cpp`
- Pure C with no LGPL/GPL — clean licensing for redistribution
- No additional geometry library required beyond nalgebra for pre/post-processing

### Algorithm

1. Convert `MeshIR` vertices and indices into `meshopt`'s flat `f32` vertex buffer and `u32` index buffer.
2. Call `meshopt::simplify_decoder` (or `simplify_sloppy_decoder` with `aggressive`) with `target_count` and `target_error` derived from CLI arguments. Note that meshopt's target count is in *indices*, so the CLI's triangle target is multiplied by 3 before the call.
3. Reconstruct a `MeshIR` from the simplified buffers.
4. Run a single pass of Phase 2 (orientation normalization) from the repair module to correct any winding inconsistencies introduced by edge collapse.

`MeshIR` vertices are already `f32 mm` (`slicer_ir::Point3`), so the
conversion to meshopt's flat `f32` buffer is a direct copy. Phase 2 from
`repair.rs` is run on each compacted `IndexedTriangleSet` before it is
returned, so any winding inconsistencies introduced by edge collapse are
normalised before downstream consumers see the result.

### Configuration

| Parameter      | Type    | Default | Description                                                                                                |
|----------------|---------|---------|------------------------------------------------------------------------------------------------------------|
| `target_count` | `usize` | —       | Absolute target triangle count. Mutually exclusive with `target_ratio`.                                    |
| `target_ratio` | `f32`   | —       | Fraction of original count to retain (0.0–1.0). Mutually exclusive with `target_count`.                    |
| `max_error`    | `f32`   | `0.01`  | Maximum allowed quadric error in internal units. Decimation stops early if this would be exceeded.         |
| `aggressive`   | `bool`  | `false` | Use `simplify_sloppy_decoder` instead of `simplify_decoder`. Faster but may produce lower-quality results near boundaries. |

Exactly one of `target_count` or `target_ratio` must be specified. Construct
`DecimateConfig` via [`DecimateConfigBuilder`]; `build()` validates the
exactly-one-target rule and `max_error > 0.0`, returning
`DecimateError::InvalidConfig` on violation.

### Output

```rust
pub struct DecimateResult {
    pub mesh: MeshIR,
    pub original_triangle_count: usize,
    pub final_triangle_count: usize,
    pub achieved_error: f32,
}
```

### Public API

See rustdoc for exact signatures. The surface (re-exported from
`slicer_helpers`):

- `DecimateConfigBuilder` — the only way to construct a `DecimateConfig` (its
  fields are private). **Contract:** `build()` validates the exactly-one-of
  `target_count` / `target_ratio` rule and `max_error > 0.0`, returning
  `DecimateError::InvalidConfig` on violation.
- `decimate(mesh, config)` — runs QEM decimation and returns a `DecimateResult`.
- `simplify_polyline_mm(pts, tolerance_mm)` — Douglas-Peucker polyline
  simplification on `(f32, f32)` millimetre points (packet 60). **Contract:**
  `tolerance_mm = 0.0` short-circuits and returns the input unchanged
  (zero-cost legacy path). Used at per-role G-code emit for wall, infill, and
  support polylines.
- `drop_short_segments_mm(pts, min_len_mm)` — collapses runs of segments shorter
  than `min_len_mm` into single segments to the next viable vertex (packet 60).
  **Contract:** endpoints are preserved unconditionally; `min_len_mm = 0.0` is a
  no-op (zero-cost legacy path).

### CLI Subcommand: `pnp_cli mesh decimate`

```
pnp_cli mesh decimate --input <path> --output <path>
                     (--target-count <n> | --target-ratio <0.0–1.0>)
                     [--max-error <f32>]
                     [--aggressive]
                     [--stats]

Options:
  --input          Input mesh file (STL, OBJ, or 3MF)
  --output         Output mesh file path (STL, OBJ, or 3MF — format inferred from the output extension)
  --target-count   Absolute target triangle count
  --target-ratio   Fraction of triangles to retain (e.g. 0.25 = keep 25%)
  --max-error      Maximum quadric error budget (default: 0.01)
  --aggressive     Use sloppy simplification (faster, lower quality)
  --stats          Emit start / done events as line-delimited JSON on stderr.
```

`--target-count` and `--target-ratio` are mutually exclusive and exactly one
is required. clap enforces this at parse time via an `ArgGroup`.

Exit codes:

| Code | Meaning                                                                           |
|------|-----------------------------------------------------------------------------------|
| 0    | Decimation succeeded; target was reached                                          |
| 1    | Decimation stopped early (max_error budget exhausted before target count reached) |
| 2    | Input file not found or unreadable, or output writer unsupported                  |
| 3    | Input mesh is empty or has fewer triangles than target                            |

---

## Feature: STEP Import

### Purpose

Converts STEP (ISO 10303) files to triangulated `MeshIR`. STEP is common for mechanical CAD parts (gears, enclosures, brackets) that users may wish to print. Unity has no STEP support; the CLI handles conversion before the mesh is passed to the frontend or pipeline.

### Library: `truck`

STEP import is implemented using the `truck` crate ecosystem (pure Rust CAD kernel):

- `truck-stepio`: STEP AP203/AP214 parser — reads B-Rep solids from `.step`/`.stp` files
- `truck-meshalgo`: triangulates B-Rep shells into indexed triangle meshes via `robust_triangulation`

`truck` was chosen over an OpenCASCADE FFI binding because:

- Pure Rust — no C++ build dependency, cross-compiles cleanly to all target platforms
- AP203 and AP214 coverage is sufficient for mechanical FDM print use cases
- Maintained actively as of 2026
- No LGPL entanglement

**Limitation:** AP242 (the newer STEP standard used by Siemens NX and CATIA for assemblies with PMI) is not a supported input. When a `FILE_SCHEMA` header entry contains `AP242` or the object identifier `10303 442`, the importer emits `StepWarning::UnsupportedSchema { schema }` and still imports whatever B-Rep geometry the parser understands. A file with no such geometry fails with `StepImportError::NoGeometry`. No real AP242 export is in the test fixtures; the tests rewrite the header of an AP214-style cube.

### Pipeline

```
.step / .stp file
       │
       ▼
truck-stepio::read()          — parse STEP entities into B-Rep shell(s)
       │
       ▼
unit normalization             — read LENGTH_UNIT from STEP header,
       │                         apply conversion factor to all vertices
       ▼
robust_triangulation()        — tessellate each B-Rep shell into
        │                         indexed triangle mesh; two-pass tolerance
        │                         (see "Tessellation Tolerance" below)
       ▼
component merging              — if STEP file contains multiple solids,
       │                         each becomes a separate MeshIR (array output)
       ▼
repair pass                    — the full `repair()` pipeline (all three
        │                         phases: degenerate removal, orientation,
        │                         open-edge closure) applied per component
        ▼
Vec<MeshIR>                   — one MeshIR per solid in the STEP file
```

### Order and Names

Meshes are ordered by the ascending STEP entity id of their shell, so the
`<stem>_<i>` output files are the same on every run.

`NamedMesh::name` follows canonical `getNamedSolids` (`STEP.cpp`):

1. The `PRODUCT` name owning the shape representation that holds the solid. A
   representation joined to it by a plain `SHAPE_REPRESENTATION_RELATIONSHIP`
   counts. When one product holds several imported shells they are named
   `<name>-SOLID-1`, `<name>-SOLID-2`, and so on.
2. Otherwise the solid's or surface model's own label, then the shell's label.
3. Otherwise `None`. Canonical assigns a running number here.

ISO 10303-21 escapes (`''`, `\\`, `\S\`, `\X\`, `\X2\`, `\X4\`) are decoded.
Names are returned to library callers only: `pnp_cli mesh import` does not write
them into its output files. `merge_step_meshes` drops them.

### Tessellation Tolerance

Tessellation uses a two-pass tolerance scheme in `crates/slicer-helpers/src/import/step.rs`:

1. A coarse pass with `INITIAL_TESSELLATION_TOL = 0.01` (in the STEP file's native
   units) to measure the shell's bounding-box diagonal.
2. A refined pass with tolerance `diag * RELATIVE_TOL` where `RELATIVE_TOL = 0.001`
   (bounded below by `1e-9`), so the mesh resolution scales with part size.

The tolerance is not user-configurable at the CLI level; use
`pnp_cli mesh decimate` afterward to reduce triangle count if needed.

### Output

```rust
pub struct StepImportResult {
    pub meshes: Vec<NamedMesh>,
    pub source_unit: StepLengthUnit,
    pub warnings: Vec<StepWarning>,
}

pub struct NamedMesh {
    pub name: Option<String>,   // see "Order and Names"
    pub mesh: MeshIR,
}

pub enum StepLengthUnit {
    Millimetre,
    Metre,
    Inch,
    Micrometre,
    Unknown,                    // triggers default-to-mm warning
}

pub enum StepWarning {
    UnsupportedSchema { schema: String }, // AP242 header (see "Limitation")
    UnknownUnit,
    RepairApplied { component_index: usize, stats: RepairStats },
    MultipleComponents { count: usize },
}
```

### Public API

See rustdoc for exact signatures. The surface (re-exported from
`slicer_helpers`):

- `import_step(path)` — import with default options (repair pass enabled);
  returns one `MeshIR` per solid found in the file.
- `import_step_with_options(path, opts)` — same, with a `StepImportOptions`.
  **Contract:** `import_step(path)` is exactly
  `import_step_with_options(path, StepImportOptions::default())`; the only option
  today is `skip_repair` (backs the CLI `--no-repair` flag), which suppresses the
  automatic full `repair()` pass applied to each tessellated component.

### CLI Subcommand: `pnp_cli mesh import`

```
pnp_cli mesh import --input <path.step|path.stp>
                   --output <path>
                   [--output-format <stl|obj|3mf>]
                   [--merge-components]
                   [--no-repair]
                   [--stats]

Options:
  --input             Input STEP or STP file
  --output            Output mesh file path. If the STEP file contains multiple
                      solids and --merge-components is not set, output path is
                      used as a stem: <stem>_0.<ext>, <stem>_1.<ext>, etc.,
                      where <ext> is taken from the supplied --output extension.
                      Exception: with `--output-format 3mf`, all solids are
                      combined into ONE package containing N `<object>` entries.
  --output-format     Output format (default: stl; obj and 3mf are fully
                      operational — see §Mesh output writers)
  --merge-components  Merge all solids into a single MeshIR before output
  --no-repair         Skip the automatic repair pass (sets
                      StepImportOptions { skip_repair: true })
  --stats             Emit start / warning / done events as line-delimited
                      JSON on stderr.
```

Exit codes:

| Code | Meaning                                              |
|------|------------------------------------------------------|
| 0    | Import succeeded; all solids converted               |
| 1    | Import partially succeeded; some solids had warnings |
| 2    | Input file not found or unreadable                   |
| 3    | STEP file contains no recognisable geometry          |
| 4    | Parse error — file is not valid STEP                 |

#### Optional SCAD input (STEP-only flags and STEP's table stay unchanged)

`pnp_cli mesh import` also accepts a self-contained `.scad` script **when the CLI
is built with `pnp-cli/scad`** (`cargo build -p pnp-cli --features pnp-cli/scad`).
The branch lives in `crates/pnp-cli/src/helpers_cmd.rs`: `run_import_command`
detects the format and routes `.scad` to `run_scad_import`, while `run_import`
itself remains STEP-only and calls `import_step_with_options` exactly as before.
`slicer-helpers` does **not** own a SCAD evaluator or converter — the branch
calls `slicer_model_io::load_scad_model`, which owns the strict adapter boundary.

Differences from STEP on this command:

- **One fused object, no repair.** SCAD output is already one checked object, so
  `--merge-components` and `--no-repair` are rejected with exit `2` and
  `SCAD_STEP_OPTION_CONFLICT` (the message names the offending flag) rather than
  silently ignored.
- **Source coordinates only.** No bed placement and no bed/config option; the
  written mesh is exactly the script's millimetre geometry.
- **`--output-format` still selects the writer** (`stl`, `obj`, `3mf`), and each
  format preserves the evaluated geometry without component splitting or
  `_<i>` output files.
- **`--stats` rows:** `start`/`done` keep their shape, with `source_unit: "mm"`,
  `mesh_count: 1` and `warnings: 0`; each accepted SCAD information diagnostic is
  emitted once as `{"event":"diagnostic","kind":"scad_information",…}`. Without
  `--stats` the information is printed as a plain stderr line and no JSON row is
  emitted.

SCAD exit codes for this command: `0` success, `2` unreadable input or write
failure, `3` empty evaluated geometry, `4` disabled support / 2D without an
explicit height / any adapter rejection. `1` is never used for SCAD: accepted
information is not a warning, and partial SCAD geometry is a failure. Feature-off
builds do not accept the two SCAD flags and refuse a `.scad` input with
`SCAD_SUPPORT_DISABLED` (exit `4`) instead of a STEP parse error.

Full contract: [`docs/scad/ingestion.md`](scad/ingestion.md).

---

## Error Types (Normative)

Each operation has its own error enum. All errors implement `std::error::Error` and are structured for programmatic consumption by the host.

```rust
pub enum RepairError {
    EmptyMesh,
    IoError(std::io::Error),
}

pub enum DecimateError {
    EmptyMesh,
    InvalidConfig(String),   // e.g. both target_count and target_ratio specified
    IoError(std::io::Error),
}

pub enum StepImportError {
    FileNotFound(PathBuf),
    ParseError(String),
    NoGeometry,
    IoError(std::io::Error),
}
```

Warnings are **not** errors. Operations that produce warnings still return `Ok(result)` with the warnings embedded in the result struct. The CLI prints warnings to stderr and uses exit code 1 to indicate their presence.

---

## Mesh output writers (OBJ / 3MF)

Both writers live in `crates/slicer-model-io/src/writer.rs` (re-exported from
the `slicer-model-io` crate root) and serialize `MeshIR` to geometry-only wire
formats. They do not touch the WASM runtime or the slicing pipeline.

### Public API

See rustdoc (`cargo doc -p slicer-model-io`) for exact signatures:

- `slicer_model_io::write_obj(mesh, writer)` — serialize a `MeshIR`
  as a Wavefront OBJ (`writer: &mut impl Write`).
- `slicer_model_io::write_3mf(mesh, writer)` — serialize a `MeshIR`
  as an OrcaSlicer-shaped OPC 3MF package (`writer: impl Write + Seek`).

Both return `std::io::Result<()>`. They do not touch the WASM runtime or the
slicing pipeline.

### OBJ format

`write_obj` emits a minimal Wavefront OBJ: one `o <object-id>` group line per
`MeshIR` object, one `v x y z` line per vertex (millimetres, shortest round-trip
f32 representation) and one `f i j k` line per triangle (1-based, global across
the file per OBJ convention). No material, texture, or normal lines are emitted.

### 3MF format

`write_3mf` produces an OrcaSlicer-shaped OPC package with the following fixed entry set:

| OPC entry path                    | Content                                      |
|-----------------------------------|----------------------------------------------|
| `[Content_Types].xml`             | OPC content-type manifest                    |
| `_rels/.rels`                     | Root relationship pointing at `3D/3dmodel.model` |
| `3D/3dmodel.model`                | Core geometry, `<model unit="millimeter">` with namespace `http://schemas.microsoft.com/3dmanufacturing/core/2015/02` |
| `Metadata/model_settings.config`  | Sidecar `<part subtype="normal_part">` skeleton (no paint or region data) |

One `<object type="model">` element is emitted per `MeshIR` object, followed by a `<build><item>` entry using the identity transform `1 0 0 0 1 0 0 0 1 0 0 0`. Vertices are emitted in millimetres as-is — no unit conversion is applied, consistent with how `MeshIR` stores coordinates.

**Round-trip guarantee.** Vertex coordinates are serialized using shortest-round-trip f32 formatting (Rust's default float `Display`) so that `load_3mf → write_3mf → load_3mf` produces bit-exact vertex values.

**Paint and region data** (OrcaSlicer face-paint layers, support-enforcer volumes) are GUI-authored and are intentionally out of scope. The sidecar skeleton is included for OrcaSlicer compatibility but carries no annotations.

**Splitting vs. serializing.** `write_3mf` is a pure 1:1 serializer: one `<object>` per `MeshIR` object, no topology analysis. Connected-component splitting happens upstream in the CLI (`pnp_cli mesh convert`), never inside the writer.

---

## `mesh convert` (split-to-objects)

`pnp_cli mesh convert` loads an existing STL, OBJ, or 3MF file, optionally repairs it, splits it into connected components, and writes the result in the requested output format. It is the front-end for the `split_connected_components` function in `crates/slicer-helpers/src/split.rs`.

### CLI reference

```
pnp_cli mesh convert --input <path>
                     --output <path>
                     [--output-format <stl|obj|3mf>]
                     [--format <stl|obj|3mf>]       (alias for --output-format)
                     [--merge-components]
                     [--repair]

Options:
  --input            Input mesh file (STL, OBJ, or 3MF)
  --output           Output path. When splitting, components are written as
                     objects into ONE output file (see "Splitting behaviour")
  --output-format    Output format; default inferred from --output extension
  --format           Alias for --output-format
  --merge-components Keep each input object's mesh whole (no splitting)
  --repair           Run the standard repair pass before splitting/writing
```

(`mesh convert` does not emit `--stats` events; that flag exists on `mesh
repair`, `mesh decimate`, and `mesh import` only.)

### Splitting behaviour

Connected-component detection uses OrcaSlicer's `its_split` adjacency model: two triangles belong to the same component if they share an edge **and** their shared-edge windings are opposite (i.e. normal manifold adjacency). No area or volume threshold is applied — a single isolated triangle becomes its own component.

The witness is **index** topology, not coordinate proximity: two faces join only when one carries the directed edge `(a→b)` and the other carries `(b→a)`. A shared edge traversed in the same direction does **not** join, and a vertex-only contact does **not** join even when the two faces share a vertex index. Components are seeded in ascending first-face order, and every component's faces appear in ascending original face index. Vertices are compacted per component in first-seen order and unreferenced vertices are dropped, so concatenating the components does not reproduce the input vertex array; the partition is claimed over faces, not over vertex layout.

This behaviour is covered by one bounded property and two deterministic controls: the property charter [`H-HELPERS-SPLIT`](testing/properties.md#h-helpers-split) compares the output against an independent pairwise face-reachability model over oriented face multisets, `crates/slicer-helpers/tests/property_helper_controls.rs` rejects the corresponding wrong results (a vertex-adjacency mutant, a same-direction-edge mutant, a dropped singleton, a wrong component order and an extra or missing face), and `crates/slicer-helpers/tests/split_tdd.rs` keeps the concrete component-count and tiny-fragment regressions. None of them claims that repair or decimation preserves geometry.

Each input `ObjectMesh`'s triangle set is split into connected components,
and each component becomes one output `ObjectMesh` (named `<stem>_<i>` for
multi-component inputs, `<stem>` for single-component ones) inside a single
`MeshIR` written to `--output`. With `--merge-components`, the input objects
are written as-is (no splitting).

### `.step` / `.stp` inputs are rejected

`mesh convert` does not accept STEP inputs. Passing a `.step` or `.stp` file exits with code 2 and a message directing the user to `pnp_cli mesh import`, which handles STEP tessellation.

### Relationship to `mesh import`

`pnp_cli mesh import --output-format 3mf` (without `--merge-components`)
combines all STEP solids from the source file into a **single** `.3mf`
package containing N `<object>` entries — one per solid. STEP inputs routed
through `mesh import` with other output formats instead follow the per-file
`_i` split behaviour (`<stem>_0.<ext>`, `<stem>_1.<ext>`, …), matching the
`derive_indexed_output` naming in `crates/pnp-cli/src/helpers_cmd.rs`. STL/OBJ
inputs have no `mesh import` path (it accepts only `.step`/`.stp`) and go
through `mesh convert`.

Exit codes:

| Code         | Meaning                                               |
|--------------|-------------------------------------------------------|
| 0            | All components written successfully                   |
| 2            | Input format not supported (e.g. `.step`/`.stp`) or input unreadable |
| 3            | Input contains no geometry / zero triangles           |

(`mesh convert` has no warning/partial-success path: it does not accept
`--stats`, so its only outcomes are success or an error code.)

---

## Integration with Host CLI

The helpers are exposed via the `pnp_cli` binary's clap subcommand surface
under the `mesh` verb. The `pnp_cli` binary hosts the STL/OBJ/3MF mesh
loaders (`crates/slicer-model-io/src/loader.rs`) and the JSON-Lines
emitter machinery (`crates/slicer-runtime/src/progress_events.rs`).

```
pnp_cli slice             — full slicing pipeline (WASM modules, scheduler)
pnp_cli module config-schema — query combined config schema from loaded modules
pnp_cli mesh repair       — slicer_helpers::repair()
pnp_cli mesh decimate     — slicer_helpers::decimate()
pnp_cli mesh import       — slicer_helpers::import_step_with_options()
pnp_cli mesh convert      — slicer_helpers::split_connected_components() + model_writer
```

The three mesh subcommands are implemented in
`crates/pnp-cli/src/helpers_cmd.rs`. They do not initialise the WASM
runtime — they short-circuit before any module loading happens.

When `--stats` is passed, each subcommand emits a sequence of line-delimited
JSON events to **stderr**. The envelope is a flat `{"event": "<name>",
"operation": "repair|decimate|import", ...payload}` shape (intentionally
distinct from the slice-pipeline `ProgressEvent` schema in
`09_progress_events.md`, which carries `slice_id`, `phase`, and
other fields that do not apply to one-shot mesh operations). Event names
are `start`, `warning` (zero or more), and `done`.

Example output for `pnp_cli mesh repair --stats`:

```jsonc
{"event":"start","operation":"repair","input":"in.stl","output":"out.stl"}
{"event":"done","operation":"repair","degenerate_removed":14,
 "faces_reoriented":3,"open_edges_closed":0,"components":1,"warnings":[]}
```

---

## TDD Contract

Tests must be written and confirmed failing before any implementation begins. Each test file maps to one feature module.

### `tests/repair_tdd.rs`

| Test                                  | Input                               | Expected                                                                |
|---------------------------------------|-------------------------------------|-------------------------------------------------------------------------|
| `repair_removes_degenerate_triangles` | Mesh with 3 zero-area triangles     | `stats.degenerate_removed == 3`                                         |
| `repair_normalizes_flipped_face`      | Cube with one face winding reversed | `stats.faces_reoriented >= 1`, output is manifold                       |
| `repair_closes_open_edge`             | Cube with one face removed          | `stats.open_edges_closed > 0`, output is closed                         |
| `repair_noop_on_clean_mesh`           | Valid cube mesh                     | All stats == 0, output identical to input                               |
| `repair_large_cap_loop_warning`       | Mesh with 300-vertex open boundary  | `RepairWarning::LargeCapLoop` present in `stats.warnings` (the warning vector is the sole indicator of an incompletely-repaired mesh; there is no per-component boolean) |
| `repair_disjoint_cubes_warns_multiple_components` | Two disjoint closed cubes | `stats.components == 2`, the only warning is `RepairWarning::MultipleComponents { count: 2 }` |

### `tests/decimate_tdd.rs`

| Test                             | Input                                              | Expected                               |
|----------------------------------|----------------------------------------------------|----------------------------------------|
| `decimate_by_ratio`              | Sphere with 2000 triangles, `target_ratio = 0.5`   | Output has ≤ 1000 triangles            |
| `decimate_by_count`              | Sphere with 2000 triangles, `target_count = 400`   | Output has ≤ 400 triangles             |
| `decimate_respects_error_budget` | Sphere, tight `max_error = 0.001`                  | `achieved_error ≤ 0.001`               |
| `decimate_stops_early`           | Sphere, `target_ratio = 0.01`, `max_error = 0.001` | Exit code 1 (budget hit before target) |
| `decimate_empty_mesh_error`      | Empty `MeshIR`                                     | `Err(DecimateError::EmptyMesh)`        |

Rejection of a config that sets both `target_count` and `target_ratio` is pinned
by `build_errors_when_both_targets_set` (`crates/slicer-helpers/src/decimate.rs`)
for the builder, and by `decimate_conflicting_targets_clap_error`
(`crates/pnp-cli/tests/helpers_cli.rs`) for the CLI.

### `tests/import_step_tdd.rs`

| Test                               | Input                                           | Expected                                           |
|------------------------------------|-------------------------------------------------|----------------------------------------------------|
| `import_step_single_solid`         | `tests/resources/cube.step` (mm units)          | 1 mesh, vertices scaled to internal units          |
| `import_step_unit_metre`           | `tests/resources/cube_metres.step`              | Metre file (× 1,000 to mm) yields the same ~10 mm extent as the mm cube |
| `import_step_multi_solid`          | `tests/resources/assembly.step` (2 solids)      | `result.meshes.len() == 2`                         |
| `import_step_merge_components`     | `tests/resources/assembly.step`, `merge = true` | 1 mesh, combined vertex count                      |
| `import_step_repair_applied`       | `tests/resources/step_open_face.step`           | `StepWarning::RepairApplied` present               |
| `import_step_unknown_unit_warning` | STEP file with no unit declaration              | `StepWarning::UnknownUnit` present, defaults to mm |
| `import_step_not_found_error`      | Non-existent path                               | `Err(StepImportError::FileNotFound(_))`            |
| `import_step_invalid_file_error`   | Binary garbage file                             | `Err(StepImportError::ParseError(_))`              |
| `import_step_multiple_components_warning_counts_solids` | `tests/resources/assembly.step` (2 solids) | One `StepWarning::MultipleComponents { count: 2 }` |
| `import_step_single_solid_emits_no_multiple_components` | `tests/resources/cube.step` | No `StepWarning::MultipleComponents` |
| `import_step_unit_inch_scales_by_25_4` | `cube.step` with its length unit rewritten to inch | `StepLengthUnit::Inch`, coordinates scaled × 25.4 |
| `import_step_unit_micrometre_scales_by_0_001` | `cube.step` with its length unit rewritten to micrometre | `StepLengthUnit::Micrometre`, coordinates scaled × 0.001 |
| `import_step_unlabelled_solids_have_no_name` | `cube.step`, `assembly.step` | Every `NamedMesh::name` is `None` |
| `import_step_mesh_order_follows_entity_ids` | `assembly.step`, imported repeatedly | First-declared solid is always first |
| `import_step_name_comes_from_product` | `cube.step` with a product name and a solid label | The product name |
| `import_step_shared_product_name_numbers_solids` | `assembly.step` with a product name | `<name>-SOLID-1`, `<name>-SOLID-2` |
| `import_step_name_falls_back_to_solid_label` | `assembly.step` with solid labels only | The solid labels |
| `import_step_name_follows_representation_relationship` | Product linked through a related representation | The product name |
| `import_step_name_follows_oriented_shell` | `BREP_WITH_VOIDS` over `ORIENTED_CLOSED_SHELL` | The solid label |
| `import_step_name_from_surface_model_then_shell_label` | Labelled surface model; labelled shell | Those labels |
| `import_step_name_decodes_step_escapes` | Escaped product name | Decoded Unicode |
| `import_step_accepts_doubled_apostrophes` | `''` in a name, an apostrophe in a comment | Parses; single apostrophes in the name |
| `import_step_ap242_schema_warns_and_imports` | AP242 header, by name and by object identifier | `StepWarning::UnsupportedSchema`, mesh imported |
| `import_step_supported_schemas_do_not_warn` | Truck, AP203 and AP214 headers | No `UnsupportedSchema` |

Test fixture files required in `tests/resources/`:

- `cube.step` — single 10mm cube, millimetre units
- `cube_metres.step` — same cube, metre units
- `assembly.step` — two distinct solids in one STEP file
- `step_open_face.step` — STEP file whose tessellation produces a non-manifold mesh

---

## Implementation Tasks

These tasks extend the Phase B sequence in `07_implementation_status.md`.

| Task ID  | Description                                                                                                                                                                                                                                                          | Phase | Status |
|----------|----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|-------|--------|
| TASK-055 | Create `crates/slicer-helpers/` workspace member; add `meshopt`, `truck-stepio`, `truck-meshalgo` to root `Cargo.toml`                                                                                                                                               | D     | done   |
| TASK-056 | Write failing tests in `repair_tdd.rs`; implement `repair.rs` (all three phases); all tests pass                                                                                                                                                                     | D     | done   |
| TASK-057 | Write failing tests in `decimate_tdd.rs`; implement `decimate.rs` via meshopt; all tests pass. Includes the post-decimation Phase 2 orientation pass and the `decimate_normalizes_winding_after_simplify` regression test.                                            | D     | done   |
| TASK-058 | Create STEP test fixtures; write failing tests in `import_step_tdd.rs`; implement `import/step.rs` via truck; all tests pass. Includes `StepImportOptions { skip_repair }` + `import_step_with_options` for CLI `--no-repair`.                                        | D     | done   |
| TASK-059 | Wire `pnp_cli mesh repair`, `pnp_cli mesh decimate`, `pnp_cli mesh import` subcommands (`crates/pnp-cli/src/helpers_cmd.rs`); STL writer; JSONL `--stats` events; integration tests in `crates/pnp-cli/tests/helpers_cli.rs`.                           | D     | done   |
| TASK-060 | Add OBJ and 3MF output writers; light up `--format obj` / `--format 3mf` / `--output-format obj|3mf` end-to-end. TASK-060 (done): OBJ/3MF writers + `mesh convert` implemented in Packet 71.                                                                          | D     | done   |

TASK-076 in Phase E ("File format loaders + admesh-based mesh repair integration") is superseded by TASK-056 for the repair component. TASK-076 retains responsibility for STL/OBJ/3MF host-side loaders only.
