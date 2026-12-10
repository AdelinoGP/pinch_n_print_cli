---
packet: orca-feature-gaps_11_infill-angle-and-multiline-keys
status: draft
---

# Multiline sparse infill and model-aligned fill directions (`_11(b)`)

## Goal

`fill_multiline` turns every shipped sparse pattern line into canonical `multiline_fill` outlines at constant material density. `align_infill_direction_to_model` rotates each fill angle, and the absolute internal-bridge override, by the object's Z rotation. The host retains that rotation from the 3MF build item and publishes it per object as the `HOST_RUNTIME_KEYS` key `model_rotation_deg`.

## Why

Both keys are absent from the tree (no hit for `fill_multiline`, `align_infill_direction_to_model` or `model_rotation` under `crates/*/src` or any production module source; the lightning `feasibility-kernel` crate models them but is not on the production path). `DEV-193` (`docs/DEVIATION_LOG.md`) records the missing alignment, and the cause is structural: `resolve_object` (`crates/slicer-model-io/src/loader.rs`) bakes the composed build-item transform into the vertices, and `assemble_object` writes `transform: identity_transform()`. The object's Z rotation is therefore unrecoverable anywhere downstream. This was verified at authoring.

This is the `_11(b)` half of legacy packet 262a. `_11(a)` (`solid_infill_direction` and the two rotate templates) is direct implementation in [ticket 221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md). The re-authoring corrects five false premises in the legacy draft (ticket 158 row 11; S4, S8, S10):
- **Multiline shape.** Canonical `multiline_fill` (`FillBase.cpp`) does not emit "N parallel copies at line-width offsets". It emits Clipper2 round-ended offset outlines of the pattern lines: a centre line plus rings at `i·spacing` for odd N, and rings at `0.5·spacing + i·spacing` for even N. Each pattern also divides its density by N first.
- **Multiline scope.** Gyroid, lightning, crosshatch and both lateral patterns read the key too. It is not rectilinear-only.
- **Rotation source.** The rotation is the PrintObject trafo, which is the ModelInstance (build item) transform, not the composed transform. For third-party 3MFs it is 0, because the importer bakes and resets it.
- **Per-object route.** Per-object config now flows through `ConfigScope::Object` / `resolve_scope_stack`, not the removed `resolve_per_object_configs` (S10).
- **No typed fields.** New host keys are `HOST_RUNTIME_KEYS` extensions, never typed `ResolvedConfig` fields (S8, ADR-0076 Decision 2).

## Scope

- In:
  - **Kernel.** `slicer_core::fill_lines::{multiline_fill, remove_overlapped}`. Keep exactly one `multiline_fill` call inside packet 13's `fill_surface_by_multilines` — the single insertion point (see Open questions § Ordering with packets 12 and 13).
  - **`fill_multiline` holders.** Declared on and read by `rectilinear-infill` (sparse role, canonical `FillRectilinear::fill_surface` multiline branch), `gyroid-infill`, `lightning-infill`, and the queue-packet holders `crosshatch-infill` (packet 12), `lateral-lattice-infill` and `lateral-honeycomb-infill` (packet 13).
  - **`fill_multiline` linker.** The `infill-linker` short-arc skip (canonical `connect_infill`).
  - **3MF rotation.** The model-io change retains the build-item Z rotation as `ObjectMesh::model_rotation_z_deg`, under canonical's producer rule.
  - **Host keys.** `HOST_RUNTIME_KEYS` rows `align_infill_direction_to_model` and `model_rotation_deg`. The host publishes `model_rotation_deg` into every object's `ConfigScope::Object` delta.
  - **Alignment readers.** `rectilinear-infill`, `gyroid-infill`, and the queue modules `monotonic-infill`, `crosshatch-infill`, `lateral-lattice-infill`, `lateral-honeycomb-infill` and `locked-zag-infill` read the alignment. So does the host internal-bridge override (`internal_bridge_angle > 0`) in `crates/slicer-runtime/src/slice_postprocess_prepass.rs`. Canonical applies `params.angle += align_offset` outside the sparse/solid branch (`Layer::make_fills`, `Fill/Fill.cpp`), so five of packet 14's six surface fillers — `monotonicline-infill`, `alignedrectilinear-infill`, `hilbert-curve-infill`, `archimedean-chords-infill` and `octagram-spiral-infill` — read it too: packet 14 ships those five reads inside its module steps, while the key declarations, the accessors and the angle term defined here stay in this packet. The sixth, `concentric-infill`, is exempt because it has no direction: `FillConcentric::_fill_surface_single` builds concentric offsets from the spacing and never reads `params.angle`.
  - **Collateral.** `slicer_sdk::config_resolution::{resolve_bool, resolve_int}`, registration, docs, the guest rebuild, and narrowing `DEV-193`.
- Out (each with its owner):
  - **Ticket 221.** `solid_infill_direction` and the rotate templates (`_11(a)`). Alignment for `bridge_angle` and `relative_bridge_angle` (item 48(a)): the canonical sites are `LayerRegion::process_external_surfaces` and `PerimeterGenerator::process_no_bridge`. Alignment for `ironing_angle` (item 18, canonical `Layer::make_ironing`). None of those keys exists in the tree yet. Ticket 221 inherits the obligation; see Open questions.
  - **Ticket 255** ([255-port-internal-bridge-angle-from-lower-sparse-direction.md](../../specs/orca-feature-gap/issues/255-port-internal-bridge-angle-from-lower-sparse-direction.md), filed by 212). The canonical sparse-direction branch of `PrintObject::bridge_over_infill`: lower-layer sparse angle + 90° + alignment, `fmod π`. The port never uses the lower layer's sparse direction for internal bridges; it always calls `determine_bridging_angle`. So there is no in-tree site to align.
  - **Ticket 256** ([256-unshipped-sparse-patterns-must-read-multiline-and-alignment.md](../../specs/orca-feature-gap/issues/256-unshipped-sparse-patterns-must-read-multiline-and-alignment.md), filed by 212). The unshipped canonical sparse patterns that read `fill_multiline`:
    - `FillHoneycomb`, `Fill3DHoneycomb`, `FillTpmsD`, `FillTpmsFK`, `FillConcentric` and `FillPlanePath` (as sparse);
    - `FillAdaptive` (adaptive and support cubic, including its `n_multiline` line-spacing factor);
    - the `FillRectilinear` subclasses `FillGrid` / `FillTriangles` / `FillStars` / `FillCubic` and their `fill_surface_trapezoidal`.
    Each must read `fill_multiline` and the alignment when it ships. Queue row #5's surface fillers are covered by the `[FWD]` below if they hold `claim:sparse-fill`.
  - **Locked zag.** `locked-zag-infill` and `monotonic-infill` do not read `fill_multiline`. Canonical `FillRectilinear::fill_surface` sends `ipLockedZag` to `fill_surface_by_lines`, which ignores it, and `FillMonotonic` never reads it. This is not a gap.
  - **Lightning alignment.** `lightning-infill` does not read the alignment. Canonical `FillLightning::_fill_surface_single` never reads `this->angle`. This is not a gap.
  - **Ticket 250.** Rectilinear's per-layer 90° alternation (`_layer_angle`), which canonical's multiline branch also applies.
  - **Ticket 254.** The linker's `line_width/density` clip and short filter.
  - **[Ticket 260](../../specs/orca-feature-gap/issues/260-sparse-role-holders-for-surface-fillers-and-smoothing.md)** (sparse-role holders for surface fillers and smoothing): `smooth_polylines_corners`, whose lightning `max_reach` depends on multiline, and `is_smoothable_infill_pattern(pattern, multiline)`.

## Depends on

- `orca-feature-gaps_12_infill-pattern-holder-mapping` (`status: draft`). It creates `slicer_core::fill_lines`, the `monotonic-infill` and `crosshatch-infill` crates, and the `NativeMeshSource` guard. It must be `implemented` before Step 1, because Step 1 lands `multiline_fill` / `remove_overlapped` in `fill_lines.rs`, and before Step 9, which wires its two crates. Step 6's linker consumes none of it: `connect_infill`, `AnchorParams` and `RegionRecord::anchor_base_mm` are the linker's own current code.
- `orca-feature-gaps_13_infill-pattern-specific-keys` (`status: draft`). It must be `implemented` before Step 1. It creates `fill_lines::{make_fill_lines, fill_surface_by_multilines}` with the `multiline: u32` parameter seam this packet fills, plus the three lateral/locked-zag modules.
- Ticket 221 `_11(a)` is not a prerequisite, but the two orders must agree (Design notes § Angle composition).
- `orca-feature-gaps_14_top-bottom-surface-keys` (`status: draft`) consumes both keys: five of its six surface fillers (`monotonicline-infill`, `alignedrectilinear-infill`, `hilbert-curve-infill`, `archimedean-chords-infill`, `octagram-spiral-infill`) declare the two reader tables and apply § Angle composition to their solid roles; `concentric-infill` has no direction and declares neither reader. It is not a prerequisite (none of those modules exists in this packet's tree) and does not gate this packet's closure; packet 14's AC-15 carries the four alignment cases for the five, and AC-12's packet-14 paragraph records the forward obligation without restating its fixtures.

## Design notes

<!-- snippet: wasm-staleness -->
- Feeds guest WASM. `slicer-ir`, `slicer-core`, `slicer-sdk` and nine module crates change, so every guest goes stale. Run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm. Divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`). Canonical `coord_t` truncations at 1 nm become truncations at 100 nm here. Every count/period AC below allows ±1 unit for that reason.

### Key disposition

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

| Key | Declared where | Decision point (this packet builds) | Canonical consumer | Non-default AC |
|---|---|---|---|---|
| `fill_multiline` (`int`, default `1`, `[1, 10]`, canonical `coInt`) | module key, identical table on `rectilinear-infill`, `gyroid-infill`, `lightning-infill`, `crosshatch-infill`, `lateral-lattice-infill`, `lateral-honeycomb-infill`, `infill-linker` | per-pattern density/spacing division + `multiline_fill`; linker short-arc skip | `Layer::make_fills` (`Fill/Fill.cpp`, `erInternalInfill` gate); `multiline_fill` (`FillBase.cpp`); `FillRectilinear::fill_surface` / `fill_surface_by_multilines`; `FillGyroid::_fill_surface_single`; `FillLightning::_fill_surface_single` + `Lightning::Generator::Generator`; `FillCrossHatch::_fill_surface_single`; `FillLateralLattice::fill_surface` / `FillLateralHoneycomb::fill_surface` + `remove_overlapped` (`FillRectilinear.cpp`); `connect_infill` (`FillBase.cpp`) | AC-1…AC-8 |
| `align_infill_direction_to_model` (`bool`, default `false`, canonical `coBool`, `PrintRegionConfig`) | `HOST_RUNTIME_KEYS` row (host reads it); reader tables without `default` (S9) on the seven angle modules and on packet 14's five angle-computing surface fillers | add `model_rotation_deg` to the resolved fill angle; add it to an absolute `internal_bridge_angle` | `Layer::make_fills` (`params.angle += align_offset`, outside the sparse/solid branch, so solid surface roles read it too); `PrintObject::bridge_over_infill` (`internal_bridge_angle > 0`, non-relative arm) | AC-11…AC-14; AC-12's packet-14 paragraph |
| `model_rotation_deg` (`float`, no registry default, PnP-invented, host-published) | `HOST_RUNTIME_KEYS` row, unseeded (`default: None`); reader tables without `default` on the same twelve modules (the seven angle modules plus packet 14's five angle-computing surface fillers) | the per-object value the two decision points above add | `PrintObject::trafo()`, read as `atan2(m(1,0), m(0,0))` in `Layer::make_fills` | AC-9, AC-10, AC-12 |

Rule 3 (dead-in-canonical): all three canonical sites are in `src/libslic3r/`, not GUI or preset code. Checked against oracle HEAD `3e1daccd`; re-derive at implementation.
S4: none of the three keys has an `ORCA_CONFIG_PADDING` or `ORCA_CONFIG_REJECTED_KEYS` row in `crates/slicer-gcode/src/serialize.rs` (grep at authoring). `model_rotation_deg` sets `HostKeyMeta::omit_from_config_block = true`. It is a host-derived per-object fact canonical does not declare, so it never enters the CONFIG_BLOCK. The other two keys reach the block only through the registry, as a side effect of being live (Rule 2).
`model_rotation_deg`'s `HostRuntimeKey.default` is `None`. A seeded `Some("0")` would present the value as a settable setting whose authored form the host always overwrites, which is a control with no effect; unseeded, the key stays absent until authored and renders `"default": null` on the config-schema wire (`HostRuntimeKey.default`'s doc contract). The effective fallback is still `0.0`, in `ResolvedConfig::model_rotation_deg()` and in each reader's `resolve_float` fallback. `docs/config/host-keys.toml` records `default = 0.0` for that effective fallback, because `xtask/src/gen_config_docs.rs` `host_table_rows` errors (`missing default`) on any `[host_runtime]` row without one, and `infer_type` reads an integer `0` as `int` — the decimal keeps the generated doc-15 type `float`.

### `multiline_fill` (canonical `FillBase.cpp` `multiline_fill`)

`pub fn multiline_fill(polylines: &mut Vec<Vec<Point2>>, multiline: u32, spacing_mm: f64)` in `crates/slicer-core/src/fill_lines.rs`. It is ungated and outside `host-algos`, because guests call it.
- If `multiline <= 1`, return with the input untouched.
- Otherwise drop polylines with fewer than 2 points. Return if none remain.
- Offsets, in mm:
  - odd N: `[0, s, 2s, …, ⌊N/2⌋·s]`;
  - even N: `[0.5s, 1.5s, …]`, `N/2` entries.
- One `clipper2_rust` `ClipperOffset` with miter limit `2.0` and the library-default arc tolerance (canonical constructs `ClipperOffset(miter_limit)`). Add all paths once with `JoinType::Round` and `EndType::Round`.
- For each offset `t`:
  - `t == 0` appends the original polylines unchanged.
  - Otherwise, `Execute(t)` in units. The output is the *union* of every path's band, because one offsetter holds all paths; canonical's "union is not needed here" comment refers to this. Convert each result path to a polyline. Skip paths with fewer than 3 points. Close each by appending its first point when `front != back`. This applies to outer contours and to holes alike.
- The result replaces the input. Canonical calls it *before* the pattern's clip, so the clip then cuts the outlines into legs.
- `spacing_mm` is canonical `Fill::spacing`, the *flow* spacing `line_width_to_spacing(w, h)` of the sparse role (`slicer_core::flow::line_width_to_spacing`). It is never the line pitch and never the raw width.

### `remove_overlapped` (canonical `FillRectilinear.cpp` static `remove_overlapped`)

`pub fn remove_overlapped(polylines: &mut Vec<Vec<Point2>>, line_width_units: i64)`:
- `tolerance = trunc(0.75·line_width_units)`.
- A polyline is dropped when the midpoint of its *first and last point* (integer `(a+b)/2`) lies within `< tolerance` of the same midpoint of an already-kept polyline. The axis early-skip is the canonical one.
- Port the quirk verbatim: for a closed loop, first == last, so the "midpoint" is the start point.
- Lateral modules call it after `fill_surface_by_multilines` returns, only when `multiline > 1`. This matches canonical's post-clip, pre-connect position. `line_width_units` is `mm_to_units(s_flow)` (canonical `coord_t(scale_(this->spacing))`).

### Per-holder `fill_multiline` arithmetic

Notation: `s` = sparse flow spacing, `d` = density fraction, `N` = `fill_multiline`. Each module reads N per region with `resolve_int(region, "fill_multiline", n_global)`. Canonical `fill_multiline` is a `PrintRegionConfig` key, so modifier overrides apply. N applies to the `SparseInfill` role only; solid and bridge roles use N = 1 (canonical `params.multiline = erInternalInfill ? fill_multiline : 1`).

- **`rectilinear-infill`.**
  - Condition: `N > 1` and `!(d > 0.9999)`. Canonical's guard is `params.full_infill()`, which is `density > 0.9999f` (`FillBase.hpp`), so `d == 0.9999` is *not* full infill and the multiline branch runs. Writing this as `d < 0.9999` inverts the boundary.
  - The sparse role then calls `fill_surface_by_multilines(expoly, mm_to_units(s), d, N, base_angle_rad, reference, &[(0.0, 0)])` instead of `scan_expolygon`.
  - The reference is packet 12/13's object-bbox centre.
  - The kernel already does `ls = trunc(s·N/d)`, the `+0.5·N·s` base offset and the `−0.5·s` contraction clip (packet 13). This packet guarantees exactly one `multiline_fill(lines, N, s)` call between `make_fill_lines` and the contraction clip, exactly where canonical `fill_surface_by_multilines` calls it (Step 1; the single insertion point in Open questions).
  - `N = 1` keeps today's `scan_expolygon` path byte-identical.
- **`gyroid-infill`.**
  - In `fill_expolygon`, for the sparse role: `density_adjusted = d·DENSITY_ADJUST / N` (canonical `std::max(0., params.density * DensityAdjust / params.multiline)`).
  - Then `multiline_fill(waves, N, s)` on the generated waves, *before* the region clip and short drop.
  - Here `s = line_width_to_spacing(sparse_width, layer_height)`. The module's existing wave-period base for the sparse role is the resolved width, not `s`. That is a pre-existing divergence, not this packet's: ticket 257 ([257-gyroid-wave-spacing-uses-line-width-not-flow-spacing.md](../../specs/orca-feature-gap/issues/257-gyroid-wave-spacing-uses-line-width-not-flow-spacing.md), filed by 212). It is unchanged here, so the period stays `spacing_base_mm·N/(d·DENSITY_ADJUST)`.
  - `gyroid_optimized` is not in the tree, so `compute_omega_factor`'s multiline term has no site.
- **`lightning-infill`.**
  - Add `fill_multiline` to `PlannerScalars` (`modules/core-modules/lightning-infill/src/planning_input.rs`), with `read` (`require_int`) and the `agree_with` disagreement check. Canonical `Lightning::Generator::Generator` reads the object's first region, and the planner already requires region agreement.
  - Thread N into `generate_lightning_trees` (`modules/core-modules/lightning-infill/src/kernel/mod.rs`) and pass it as `Generator::new`'s `n_multiline` argument (today the literal `1`). `supporting_radius = round(w·N/d)` is already implemented there.
  - Apply `multiline_fill(committed_polylines, N, s)` before the inset clip, as canonical `FillLightning::_fill_surface_single` does.
- **`crosshatch-infill` (packet 12).**
  - `density_adjusted = d/N`, `line_spacing = trunc(s_units/density_adjusted)`, then `·1.08` when `d < 0.999`, truncated again.
  - `repeat_ratio` and the 1.08 gate keep reading the *unadjusted* `d` (canonical `FillCrossHatch::_fill_surface_single`).
  - `multiline_fill(polylines, N, s)` runs after the (row #5) smoothing slot and before `intersection_pl`, followed by the existing `0.8·s` short drop.
- **`lateral-lattice-infill` / `lateral-honeycomb-infill` (packet 13).**
  - Pass the region's N, instead of packet 13's literal `1`, as the `multiline` argument everywhere packet 13's formulas name `multiline` (`ls`, the base offset, honeycomb's `hhp`).
  - Then call `remove_overlapped(lines, mm_to_units(s))` when `N > 1`.
- **`infill-linker`.**
  - Add `multiline_min_arc_mm: f32` to `AnchorParams` (`modules/core-modules/infill-linker/src/connect.rs`). The value is `0.0` = disabled for the solid bucket.
  - For the sparse bucket the value is `if N > 1 { N as f32 * anchor_base_mm } else { 0.0 }`, where `RegionRecord::anchor_base_mm` is already the flow spacing `line_width_to_spacing(line_width, layer_height)` that `orchestrate.rs` computes for the region, and N is read per region alongside `sparse_infill_density`. The `N > 1` arm is canonical's guard, not a convenience: `connect_infill` skips only under `params.multiline > 1 && arc_length < scale_(spacing) * params.multiline`, so at `N = 1` every connection is kept, including arcs shorter than `s`. An unconditional `N·anchor_base_mm` would give `s` at `N = 1` and drop connections canonical makes. The residual `line_width` versus sparse-flow-width difference stays ticket 254's, not this packet's.
  - `connect_infill` skips a `Candidate` whose `distance` (the boundary-arc distance between the two endpoints, in port units) is `< mm_to_units(multiline_min_arc_mm) as f64`. This mirrors canonical `connect_infill`'s `if (params.multiline > 1 && arc.arc_length < scale_(spacing) * params.multiline) continue;`. Canonical's `spacing` there is the fill's flow spacing.
  - Interior closed outlines have no boundary endpoints. They are never candidates and pass through unchanged, as in canonical, where only endpoints on the contour enter `map_infill_end_point_to_boundary`.
  - The linker's own clip and short filter stay on ticket 254's `line_width/density` divergence. They may drop short clipped outline pieces that canonical keeps; Rule 8 case 2 measures this.

### Model rotation (canonical `PrintObject::trafo`)

**Canonical chain (opaque parts written out).**
- `print_objects_from_model_object` (`PrintApply.cpp`) sets each PrintObject's trafo to its ModelInstance transform with filament-shrinkage compensation applied, and zeroes the XY translation. Shrinkage scales X and Y by one factor, so it cancels inside `atan2`.
- `Layer::make_fills` computes `align_offset = atan2((float)m(1,0), (float)m(0,0))`, in radians, added in `f32` to `params.angle`. Here `m(r,c)` is row r, column c of the column-vector matrix.
- In the port's column-major `[f64; 16]` 3MF matrix (`parse_3mf_transform`), `m(1,0) = m[1]` and `m(0,0) = m[0]`.
- No normalisation follows. A mirrored item `diag(−1, 1, 1)` gives `atan2(0, −1) = π`.

**Which transform is the instance transform.** `_BBS_3MF_Importer::_create_object_instance` (`Format/bbs_3mf.cpp`) uses the `<build><item transform>` alone. Component transforms become *volume* transforms and are not part of the trafo. Then, when the 3MF is neither Bambu/Orca-produced nor published (`!m_is_bbl_3mf && !_is_published_3mf()`):
- `_load_model_from_file` splits multi-instance objects into single-instance objects;
- volume generation bakes the single instance's transform into the mesh and resets the instance to identity.

Every object of a third-party 3MF therefore has rotation 0. `m_is_bbl_3mf` is set in `_handle_end_metadata` when either of these holds:
- root-model `<metadata name="Application">` starts with `BambuStudio-` or `OrcaSlicer-`;
- `<metadata name="OrcaSlicer">` parses as a version.

`_is_published_3mf` holds when root-model `<metadata name="orca_published">` is `"1"` (`is_published_3mf_flag`).

**Port rule (`crates/slicer-model-io/src/loader.rs`).**
- `parse_3mf_model_xml` additionally records those three root-model metadata values.
- For each build item it records `rotation = atan2(item_transform[1], item_transform[0]).to_degrees()`. The rotation is recorded only when the producer test passes; otherwise it is `0.0`. A missing item transform is the identity, which gives 0.
- It is carried as a fifth `ThreeMfPart` element (the empty-build branch yields `0.0`). `load_model`'s 3MF branch writes it into the assembled object.
- Vertex baking is unchanged. The field is a record and is never re-applied to geometry.
- STL, OBJ, SCAD and STEP objects record `0.0`. Canonical CLI `--rotate` rotates volumes, not instances (`OrcaSlicer.cpp`), and `pnp_cli` has no rotate option.
- The "version" check accepts a value whose first three dot-separated fields parse as unsigned integers. This approximates `Semver::parse` for the tags Orca writes; record any mismatch found in Rule 8 case 5.

**IR field.** `ObjectMesh::model_rotation_z_deg: f64` (`crates/slicer-ir/src/slice_ir.rs`), `#[serde(default)]`.
- `assemble_object` writes `0.0`.
- `CURRENT_MESH_IR_SCHEMA_VERSION` goes **1.2.0 → 1.3.0**. The field is serialized (`#[serde(default)]` writes it and reads it), so it changes the MeshIR wire format and takes the additive semver-minor bump the section's own practice records (1.1.0 → 1.2.0 was the same kind of additive field bump). The `world_z_extent` no-bump precedent does not apply, and not for the reason an earlier draft gave: `#[serde(skip_deserializing, default)]` skips only the *deserialize* direction — the field is still written on serialize. It skipped its bump because MeshIR v1.0.0 was not yet released when it landed (the `world_z_extent` doc comment records that), a pre-release exemption this field cannot claim. `docs/02_ir_schemas.md` § IR 0 records the bump.
- Fallout of the bump: `crates/slicer-ir/tests/ir_tests.rs` `typed_modifier_kind_mesh_ir_minor_contract` (its `pre_activation_mesh_version` baseline moves to 1.2.0 so its "+1 minor" relation still holds), and `crates/slicer-runtime/tests/e2e/cube_4color_modifier_part_e2e_tdd.rs` `modifier_part_excluded_from_solid_mesh` (replace the literal `1.2.0` with `CURRENT_MESH_IR_SCHEMA_VERSION`). `MeshIR` never crosses WIT.

### Publication (`ConfigScope::Object`)

New private `fn publish_model_rotation(scoped: &mut ScopedConfig, mesh: &MeshIR) -> Vec<ConfigScope>` in `crates/slicer-runtime/src/run.rs`.
- It is called immediately after each of the two `merge_model_scopes` call sites in `run.rs` (`run_slice_shared` and `prepare_prepass_context`), before `resolve_runtime_scopes`. Each call site logs one `log::warn!` per returned scope; the returned vector is the only thing a test can observe, so the warning claim is asserted through it.
- For every `mesh.objects` entry it writes
  `scoped.deltas.entry(ConfigScope::Object(object.id.clone())).or_default().values.insert(ConfigKey::from("model_rotation_deg"), ConfigValue::Float(object.model_rotation_z_deg))`.
  The `entry(..).or_default()` is required: `ScopedConfig::deltas` is a `BTreeMap<ConfigScope, ScopeDelta>` and `ScopeDelta` owns the `values` map, so indexing alone would panic on an object with no authored delta. It overwrites any value already there, runs for every object (unrotated ones included), and a global user statement therefore never reaches any object.
- It returns one `ConfigScope` per shadowed authored statement: `ConfigScope::Global` when the global delta stated `model_rotation_deg`, then one `ConfigScope::Object(id)` per object delta that stated it, in `mesh.objects` order. A global statement yields one entry, never one per object.
- It does not call `merge_model_scopes`, so the existing assertion that model ingestion manufactures no defaults (the `run.rs` `mod tests` case that checks `values.len() == 1`) stays true.
- The value is published **ungated**. `align_infill_direction_to_model` is a canonical *region* key (a modifier may set it), so the gate is evaluated per region by each reader, never per object by the host. This is why the legacy draft's host-side gate was wrong.

`model_rotation_deg`'s row:
- `field_type "float"`, `SCOPE_PRINT`, `default: None`, `selector false`.
- The unseeded default is the GUI contract, not an omission (S4 above): `module config-schema` renders `"default": null`, so the key is not offered as a prefilled setting the host would always overwrite. The accessor and every reader fall back to `0.0`.
- `denied_scopes` is a new `pub const MODEL_ROTATION_DENIED_SCOPES: &[&str] = &["layer_range", "modifier", "paint_semantic", "tool"]`, in canonical order (ADR-0069). The object scope must stay statable, because the host publishes there.
- `HostKeyMeta { omit_from_config_block: true, group: Some("Infill"), advanced: true, .. }`, with a description stating that it is host-published and that an authored value is overwritten.

`align_infill_direction_to_model`'s row:
- `field_type "bool"`, `SCOPE_PRINT`, `default Some("false")`, `denied_scopes: &[]` (permissive, ADR-0069).
- Display/group/description carry canonical's label "Align directions to model".

Accessors: `ResolvedConfig::{align_infill_direction_to_model() -> bool, model_rotation_deg() -> f64}` read `extensions` like `ResolvedConfig::resolution`. They are not typed fields (S8).

### Angle composition

- Canonical order: `angle = calculate_infill_rotation_angle(direction, template)`, or `top/bottom_layer_direction` when set. Then `angle += align_offset`. Then `_infill_direction` adds `_layer_angle` alternation (ticket 250) unless the angle is fixed.
- Bridge surfaces replace the angle with `surface.bridge_angle`, so alignment never reaches a bridge fill except through the bridge-angle sites.
- **Module rule.** Each alignment reader — the seven angle modules above and packet 14's five angle-computing surface fillers — computes, per region:

  `angle_deg = base_angle_deg + (resolve_bool(region, "align_infill_direction_to_model", g) ? resolve_float(region, "model_rotation_deg", 0) : 0)`

  `base_angle_deg` is the module's existing resolved fill angle (for the seven angle modules, their current direction/template expression; for packet 14's five, `solid_infill_direction` plus `_layer_angle` where the pattern alternates). The reader applies this to every non-bridge role it emits (sparse, top, bottom, internal solid). Bridge-role paths (`BridgeInfill`, `InternalBridgeInfill`, including gyroid's port-specific bridge emission) keep their current angle.
- **Packet 14's five angle-computing surface fillers.** Their base angle is `solid_infill_direction` plus `_layer_angle` where the pattern alternates (`monotonicline-infill`, ticket 250). Canonical adds `align_offset` after the direction and before `_infill_direction`'s alternation, and addition commutes, so either order gives the same angle. They hold no sparse claim, so `fill_multiline` is not theirs.
- **Ticket 221 obligation (Open questions).** When 221 lands the templates, `top_layer_direction` and `bottom_layer_direction`, it must add the alignment after them.
- **Host internal-bridge override.** In the `PrePass::ShellClassification` internal-bridge pass, after `compute_internal_bridge_layer` returns, apply one rule per region (canonical absolute arm).
  - The rule: when `internal_bridge_angle > 0` and the region's resolved `align_infill_direction_to_model()`, add `model_rotation_deg()` to every angle `internal_bridge_angles` returned.
  - The `> 0` gate is evaluated on the raw key before adding, so a negative sum stays an override and never falls back to automatic detection.
  - With the override, every returned angle equals the override, including collision copies. So post-adding is identical to canonical's per-candidate `custom + align`.
  - Automatic angles (`internal_bridge_angle == 0`) are never aligned, as in canonical.
  - No `slicer-core` signature changes.

### Recorded divergences

- **Lightning N source.** Canonical's lightning generator reads N from the object's first region. The port's generator is per region (ADR-0029), and its planner already rejects disagreeing regions, so the value is the same whenever the port slices at all. No ticket: this is not a behaviour difference.
- **Multi-instance Bambu/Orca 3MF.** Canonical keeps one ModelObject whose identical-trafo instances share a PrintObject. The port mints one `ObjectMesh` per build item. The rotation per object is the same either way.

## OrcaSlicer references

<!-- snippet: orca-delegation -->
Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number. The oracle is `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented\src\libslic3r` (HEAD `3e1daccd` at authoring).

- `Fill/Fill.cpp` `Layer::make_fills`: the `erInternalInfill` multiline gate; `align_offset = atan2((float)m(1,0), (float)m(0,0))` added outside the sparse/solid branch, after `calculate_infill_rotation_angle` and the top/bottom direction override, so every fill role including the solid surface fillers reads it. `Layer::make_ironing` alignment is owned by ticket 221.
- `Fill/FillBase.cpp` `multiline_fill` (offset list, Round/Round, miter 2.0, closing) and `connect_infill` (the multiline short-arc `continue`).
- `Fill/FillRectilinear.cpp`:
  - `FillRectilinear::fill_surface` (the multiline branch condition, with LockedZag/ZigZag/CrossZag excluded);
  - `fill_surface_by_multilines` (`line_spacing·N`, the `+0.5·N·spacing` base offset, `multiline_fill` before the contraction clip, `remove_overlapped` for lateral patterns);
  - static `remove_overlapped`.
- `Fill/FillGyroid.cpp` `FillGyroid::_fill_surface_single`; `Fill/FillCrossHatch.cpp` `FillCrossHatch::_fill_surface_single`; `Fill/FillLightning.cpp` `Filler::_fill_surface_single`; `Fill/Lightning/Generator.cpp` `Generator::Generator` (`n_multiline`, `m_supporting_radius`).
- `PrintApply.cpp` `print_objects_from_model_object`; `Print.hpp` `PrintObject::trafo`.
- `Format/bbs_3mf.cpp`:
  - `_BBS_3MF_Importer::_create_object_instance`;
  - `_handle_end_metadata` (`m_is_bbl_3mf`);
  - `_is_published_3mf`;
  - the third-party split and the bake-and-reset in volume generation.
- `PrintObject.cpp` `PrintObject::bridge_over_infill`: the `internal_bridge_angle` absolute arm. The sparse-direction branch is not borrowed (ticket 255).
- `LayerRegion.cpp` `LayerRegion::process_external_surfaces` and `PerimeterGenerator.cpp` `process_no_bridge`: `bridge_angle` alignment, not borrowed here (ticket 221 48(a)).
- `PrintConfig.cpp` `PrintConfigDef::init_fff_params`: `fill_multiline` (`coInt` 1, `[1, 10]`) and `align_infill_direction_to_model` (`coBool` false).

## Rule 8 — canonical equivalence plan (runs at `/swarm` closure)

**Setup.**
- Installed binary: `C:\Program Files\OrcaSlicer\orca-slicer.exe`; record its version.
- Presets from `target/orca-vendor`, via `prepare_orca_vendor.ps1 -RepoRoot <abs path>`.
- Override keys on the CLI (`--fill_multiline N`, `--align_infill_direction_to_model=1`).
- Select patterns with the `sparse_infill_pattern` spelling from `PrintConfig.cpp` `s_keys_map_InfillPattern` on the Orca side, and the matching `sparse_fill_holder` on the port side.

**Models.** All synthetic:
- a 20 × 20 × 10 mm cube;
- a 20 × 20 mm plate with a 6 mm hole (interior outlines);
- 3MFs written by a script with the `Application` tag and a rotated `<build><item>`.

**Measurements.**
- Per layer: the length-weighted direction histogram of `;TYPE:Sparse infill` moves, the leg-gap histogram, and the total sparse extrusion length.
- Per print: E totals.
- Paste a per-case port-vs-Orca table into the closure record.

| # | Orca CLI | Port | Measured |
|---|---|---|---|
| 1 | each of rectilinear, gyroid, lightning, crosshatch, lateral lattice, lateral honeycomb at `--sparse_infill_density 20%`, `--fill_multiline 1, 2, 3, 10` | same holder, same N | leg gap = `s` (N even: pair centres; N odd: centre + rings), pattern period `·N`, total sparse length within ±5 % of N = 1 (density preserved), the line-end gap to the wall; record rectilinear's alternation against ticket 250 |
| 2 | case 1 with gyroid and lightning at N = 2 over the holed plate | same | short-arc connections absent below `N·s`; interior closed outlines intact; any short clipped pieces the port's linker drops recorded against ticket 254 |
| 3 | `--fill_multiline 2 --sparse_infill_density 100%` rectilinear, and the same at `--sparse_infill_density 99.99%` | same holder, same keys | at 100 % `full_infill()` ⇒ N ignored (single lines); at 99.99 % the multiline branch is taken, because canonical `full_infill()` is `density > 0.9999f` and 0.9999 is therefore not full — outlines pair at the N = 2 gap |
| 4 | Orca-tagged 3MF, item rotated 0°, 30°, −30°, 90°, mirrored `diag(−1,1,1)`; `--align_infill_direction_to_model=1` and `=0`; `--infill_direction 45`, rectilinear sparse + top/bottom | same 3MF, same keys | sparse and solid move direction = 135 (+ rotation when on), mod 180, ±0.1°; bridge directions unchanged |
| 5 | the 30° item 3MF **without** any producer tag; and with only `orca_published=1`; and with only `<metadata name="OrcaSlicer">2.3.2</metadata>` | same | untagged ⇒ no offset (Orca bakes); the other two ⇒ 30° offset |
| 6 | 30° Orca-tagged 3MF, `--internal_bridge_angle 10`, align on/off, a cube with an internal bridge over 15 % sparse | same | internal bridge direction 40° (on) / 10° (off); with `--internal_bridge_angle 0`, unchanged by the alignment |
| 7 | 30° Orca-tagged 3MF, `--fill_multiline 2`, align on, gyroid | same | both keys compose (wave orientation +30°, outlines at `s/2`) |

Case 4's expected move direction is **135°**, not 45°: `Fill::_infill_direction` (`FillBase.cpp`) adds `M_PI/2` to `params.angle` before the fill consumes it, so an emitted leg runs at `infill_direction + 90°` (mod 180). AC-2's fixture states the same fact from the other end — `infill_direction = 0` puts the kernel's lines parallel to the world Y axis. The model rotation is added to `params.angle`, so it enters the measurement as `135 + rotation` mod 180.

If the installed binary and the oracle source disagree, record both versions and file a ticket; do not pick one silently.

Packet 14 extends case 4 to its five angle-computing surface holders when those modules exist, selecting each module with `top_fill_holder` / `bottom_fill_holder` on the port side and the matching `--top_surface_pattern` / `--bottom_surface_pattern` on the Orca side; this packet measures only the holders present in its own tree.

## Acceptance criteria

Fixture conventions for AC-2…AC-7, AC-11 and AC-13, unless an AC says otherwise:
- **Region.** One sparse region, an axis-aligned 20 × 20 mm square with corners `(0,0)` and `(20,20)` in the **world frame**.
- **Flow.** `line_width = sparse_infill_line_width = 0.45`, `layer_height = 0.2`, so `s = 0.45 − 0.2·(1 − π/4) = 0.4070796 mm` → `mm_to_units` = **4071** units. `sparse_infill_density = 20` (`d = 0.2`).
- **Angle.** `infill_direction = 0`, so packet 13's kernel lines are parallel to the world Y axis (`infill_direction + 90°`).
- **Distances.** Every distance tolerance is ±2 units unless stated otherwise.

Each test comment cites the oracle function it derives from.

- **AC-1** `multiline_fill` kernel (`crates/slicer-core/src/fill_lines.rs` `mod tests`, no `host-algos`). Each case is hand-derived from canonical `multiline_fill`'s offset list.
  - **Identity.** `N = 1` returns the input unchanged, including a 1-point polyline. For `N = 2`, a 1-point polyline is dropped.
  - **Single segment** (0,0)→(10,0) mm, `s = 0.5`:
    - `N = 2`: exactly 1 polyline, closed (`first == last`). Every vertex is at distance 0.25 mm ±2 units from the segment. The shoelace area lies in `[5.186, 5.19635]` mm² (`10·0.5 + π·0.25²` = 5.19635 is the upper bound for an inscribed arc).
    - `N = 3`: exactly 2 polylines. One equals the input; the other is closed at 0.5 mm.
    - `N = 4`: exactly 2 closed polylines, at 0.25 and 0.75 mm.
  - **Union.**
    - Input: the four segments y = 0 and y = 5 for x ∈ [−2, 7], and x = 0 and x = 5 for y ∈ [−2, 7]. `N = 2`, `s = 0.5`.
    - Expect exactly 2 closed polylines. One is the hole: shoelace |area| = 4.5² = 20.25 mm² ±0.0005, with every vertex in `[0.25, 4.75]²` ±2 units.
    - A per-segment implementation yields 4 loops and fails.

  `mkdir -p target && cargo test -p slicer-core --lib fill_lines::tests::multiline 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-2** `fill_surface_by_multilines` with `multiline_fill` (`fill_lines.rs` `mod tests`). Each case calls the packet 13 signature in full: `fill_surface_by_multilines(&expoly, 4071, 0.2, N, 0.0, Point2::from_mm(10.0, 10.0), &[(0.0, 0)])`, over the fixture square. `N` is the case's multiline, `base_angle_rad = 0.0` (`infill_direction = 0`; the kernel adds `+π/2` itself), and `reference` is the object-bbox centre `(10, 10)` mm, which the kernel rotates internally into `refpt` (packet 13's `fill_surface_by_multilines`).
  - **N = 2.**
    - `ls = trunc(4071·2/0.2) = 40710` units.
    - Every output polyline is a straight leg parallel to Y (±0.01°) running from y = 0.5·s to 20 − 0.5·s (the `−0.5·s` contraction; ±2 units).
    - The sorted leg x-positions split into consecutive pairs. Each pair's gap is 4071 ±2 units (`2·0.5·s`). Consecutive pair centres differ by 40710 ±1 unit.
    - The only exception is at most one unpaired leg next to each side of the contracted square: a leg whose partner at ±s falls outside `[0.5·s, 20 − 0.5·s]`. The test computes the expected unpaired legs from the pair-centre grid rather than assuming none.
    - At least 4 full pairs are present, since the contracted width 19.593 mm ≥ 4·ls.
  - **N = 3.** Triples with gaps 4071, 4071 (±2) and centre-to-centre `trunc(4071·3/0.2) = 61065` ±1.
  - **Conservation.** The total leg length at N = 2 is within `2·(20 − s)` mm of the N = 1 kernel output's total.

  These assertions reject three plausible wrong implementations: a gap of 0.45 mm (raw width), a period of 20355 (no `·N`), and line copies without the union outline (no pair structure).

  `cargo test -p slicer-core --lib fill_lines::tests::multilines 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-3** `remove_overlapped` (`fill_lines.rs` `mod tests`), `line_width_units = 4000` → tolerance 3000.
  - Input order: A (0,0)→(100000,0); B (0,2000)→(100000,2000); C (0,10000)→(100000,10000); D, a closed loop starting and ending at (50000,1000).
  - Expected output: exactly A and C, in that order. B's midpoint is 2000 from A's. D's degenerate "midpoint" (50000,1000) is 1000 from A's.

  `cargo test -p slicer-core --lib fill_lines::tests::remove_overlapped 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-4** `rectilinear-infill` sparse multiline (`modules/core-modules/rectilinear-infill/tests/rectilinear_raw_emit_tdd.rs`), over the fixture with the module's real config path.
  - **Host fixture.** Each test installs `MockHost::new().with_object_bounds(BoundingBox3 { min: Point3 { x: 0.0, y: 0.0, z: 0.0 }, max: Point3 { x: 20.0, y: 20.0, z: 1.0 } }).install()` and calls `MockHost::uninstall()` at the end (`slicer_sdk::test_support::mock_host`, enabled by the crate's `slicer-sdk` dev-dependency with feature `test`). Without it `object_bounds` returns `Err(HostUnavailable)` and the sparse reference point cannot be resolved.
  - **`fill_multiline = 2`.** The emitted `SparseInfill` paths satisfy AC-2's N = 2 pair structure (gap 4071 ±2, centres 40710 ±1). The pair centres are congruent mod 40710 to the packet 12/13 object-centre anchor `(10, 10)` world, which is the centre of the installed bounds.
  - **Solid unchanged.** A `top_solid_fill` square in the same region emits byte-identical `TopSolidInfill` paths at `fill_multiline = 1` and `2`.
  - **Default unchanged.** At `fill_multiline = 1`, the sparse output is byte-identical to the pre-packet `scan_expolygon` output (additional evidence only).
  - **Full infill.** At `sparse_infill_density = 100` and `fill_multiline = 2`, sparse output is byte-identical to `fill_multiline = 1` (canonical `full_infill()`: `density > 0.9999f`).
  - **Full-infill boundary.** At `sparse_infill_density = 99.99` and `fill_multiline = 2` the multiline branch is taken — the module's predicate is `!(region_density > 0.9999)` — so the sparse output is not byte-identical to `fill_multiline = 1` and pairs at gap 4071 ±2. An implementation using `region_density < 0.9999` fails this case at the exact boundary.

  `cargo test -p rectilinear-infill --test rectilinear_raw_emit_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-5** `gyroid-infill` sparse multiline (`modules/core-modules/gyroid-infill/tests/gyroid_infill_tdd.rs`), over the fixture.
  - **Reference.** R = the module's sparse output at `fill_multiline = 1` and `sparse_infill_density = 10`. `d/N = 0.2/2` gives the same `density_adjusted` as canonical `density·DensityAdjust/multiline`.
  - **N = 2 outlines.** At `fill_multiline = 2` and `sparse_infill_density = 20`, every output vertex at least 2 mm from the square's boundary lies at distance `0.5·s = 0.2035398` mm ±3 units from R's polylines. No such vertex lies within `0.25·s` of R (even N has no centre line).
  - **N = 3 centre line.** At `fill_multiline = 3` and density 30, the R′ wave set (density 10) appears as a centre line: every R′ vertex at least 2 mm inside has an output vertex within 1 unit.
  - **Conservation.** Total sparse length at N = 2 / total at N = 1 (density 20) ∈ [0.9, 1.1]. Canonical preserves density by dividing it by N.
  - **Solid unchanged.** Solid roles are byte-identical at N = 1 and 2.

  An implementation that skips the `/N` fails the distance check, because R would then be the density-20 waves. One that offsets by the raw width (0.225 mm) misses ±3 units by more than 200 units.

  `cargo test -p gyroid-infill --test gyroid_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-6** `lightning-infill` multiline (`modules/core-modules/lightning-infill/src/kernel/tests.rs`, `mod tests` of the crate).
  - **Radius.** `Generator::new(…, extrusion_width = 4500, n_multiline = 2, …)` with density `0.2` yields `supporting_radius == 45000` units (`round(4500·2/0.2)`); `n_multiline = 1` yields 22500.
  - **Wiring.** Over a 3-layer 20 × 20 mm fixture, `build_planner_inputs` with `fill_multiline = 2` in the region config returns a `ResolvedConfig` whose `extensions["fill_multiline"]` is `ConfigValue::Int(2)`, and `generate_lightning_trees` over that config:
    - builds its generator with `n_multiline = 2`: its committed segments equal those of a direct `Generator::new(…, 2, …)` over the same outlines;
    - every emitted vertex at least 2 mm inside lies at `0.5·s` ±3 units from those committed segments.
    A `generate_lightning_trees` call over a config with no `fill_multiline` extension uses `n_multiline = 1`.
  - **Disagreement.** `PlannerScalars` disagreement on `fill_multiline` across two regions is a fatal `ModuleError` with `CONFIG_DISAGREEMENT_CODE` naming `fill_multiline` (AC-N2).

  `cargo test -p lightning-infill --lib 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-7** Queue-packet sparse holders at `fill_multiline = 2`, each in its own crate's test file, all over the fixture.
  - **`crosshatch-infill`** (`crosshatch_infill_tdd.rs`), at packet 12 AC-7's repeat-layer `print_z`:
    - legs pair with gap 4071 ±2;
    - pair centres repeat at `trunc(trunc(4071/(0.2/2))·1.08) = trunc(40710·1.08) = 43966` ±1;
    - `repeat_ratio` is unchanged (`clamp(1 − e^(−5·0.2), 0.2, 1) = 0.632121`, from `d`, not `d/N`).
  - **`lateral-lattice-infill`** (`lateral_lattice_infill_tdd.rs`):
    - no two emitted polylines have first/last-point midpoints closer than `0.75·4071 → 3053` units;
    - the fixture is chosen so that the pre-filter `fill_surface_by_multilines` output (asserted in the same test) contains at least one such pair, so the filter is exercised;
    - within one sweep, legs pair with gap 4071 ±2.
  - **`lateral-honeycomb-infill`** (`lateral_honeycomb_infill_tdd.rs`): the same two assertions.

  `cargo test -p crosshatch-infill --test crosshatch_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`; same form for `lateral-lattice-infill --test lateral_lattice_infill_tdd` and `lateral-honeycomb-infill --test lateral_honeycomb_infill_tdd`

- **AC-8** `infill-linker` short-arc skip (`modules/core-modules/infill-linker/tests/connect_tdd.rs`, plus `orchestrate_tdd.rs` for the derived-threshold cases).
  - **Fixture.** Boundary: the 20 × 20 mm square, world frame. Three separate cases, each with two sparse open vertical segments running from the bottom edge y = 0 up to y = 5 mm. Only the bottom endpoints lie on the boundary, so each case has exactly one candidate pair.
    - Case (i): segments at x = 5.0 and 5.6 (arc distance 0.6 mm).
    - Case (ii): segments at x = 10.0 and 10.85 (arc distance 0.85 mm).
    - Case (iii): segments at x = 15.0 and 15.3 (arc distance 0.3 mm — shorter than `s = 0.4070796`).
    - Direct `connect_infill` cases build `AnchorParams { anchor_length_mm: AnchorParams::UNLIMITED_MM, anchor_length_max_mm: AnchorParams::UNLIMITED_MM, multiline_min_arc_mm: … }`, so `dont_connect()` is false and the anchor-max clip (1000 mm) never fires.
  - **N = 2.** `multiline_min_arc_mm = 2·0.4070796 = 0.8141592` (millimetres on `AnchorParams`; `connect_infill` converts it with `mm_to_units(..) as f64` before comparing the port-unit `Candidate::distance`).
    - Case (i) is **not** connected.
    - Case (ii) **is** connected.
    - Case (iii) is **not** connected: the skip is `< N·s`, so a sub-`s` arc is dropped at `N = 2`.
    - A width-based threshold (`2·0.45 = 0.9`) fails the second; the linker's `line_width/density` spacing fails both.
  - **N = 1, derived through `orchestrate`.** With `multiline_min_arc_mm = 0`, all three direct cases connect. The derivation itself is pinned by routing this fixture through `orchestrate_infill` (`orchestrate_tdd.rs`) with `fill_multiline = 1` in the region config (`ConfigViewBuilder::int("fill_multiline", 1)`, `line_width = 0.45`, `layer_height = 0.2`) and the segments in the region's sparse bucket (`RegionRecord` is private to `orchestrate.rs`, so the threshold is observable only through connectivity):
    - case (iii)'s 0.3 mm pair **is** connected, i.e. the derived threshold is `0.0`. This is the case a bare `N as f32 * anchor_base_mm` fails: it would yield `s = 0.4070796`, `mm_to_units` 4071, and skip a 3000-unit arc that canonical keeps under its `params.multiline > 1` guard;
    - The same fixture with `fill_multiline = 2` skips (iii) and (i) and connects (ii), so the derived threshold at `N = 2` is `2·anchor_base_mm`, not `anchor_base_mm`.
    - The same fixture with `fill_multiline = 2` and the segments in the region's solid bucket as `TopSolidInfill` connects all three cases: the solid bucket keeps `0.0` and ignores N.
  - **Interior loop.** A closed interior outline (a 2 × 2 mm square loop at (9,9)–(11,11), `first == last`) is emitted unchanged.

  `cargo test -p infill-linker 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-9** Model-io rotation record (new `crates/slicer-model-io/tests/model_rotation_tdd.rs`).
  - **Fixtures.** In-test 3MFs built as in `nonuniform_scale_bake_tdd.rs`. The 3MF row-major item `transform="c s 0 −s c 0 0 0 1 tx ty 0"` with `(c, s) = (cos θ, sin θ)` maps the X axis to `(c, s)`.
  - **Recorded values.** `ObjectMesh::model_rotation_z_deg`, ±1e-6:
    - `Application = "OrcaSlicer-2.3.0"`, θ = 30° → `30.0`; θ = −30° → `−30.0` (no normalisation);
    - mirrored item `transform="-1 0 0 0 1 0 0 0 1 0 0 0"` → `180.0`;
    - `Application = "BambuStudio-01.10.00.00"`, θ = 30° → `30.0`;
    - only `<metadata name="OrcaSlicer">2.3.2</metadata>` → `30.0`;
    - only `<metadata name="orca_published">1</metadata>` → `30.0`;
    - **no producer metadata**, θ = 30° → `0.0` (canonical bakes third-party transforms);
    - Orca-tagged, identity item, object built from a component whose transform rotates 45° → `0.0` (component transforms are volume transforms; a composed-transform implementation yields 45 and fails);
    - an STL load → `0.0`.
  - **Geometry unchanged.** In every case the baked vertices equal the pre-packet loader's output (vertex check as in `assert_baked_vertex`), and `transform` is the identity.

  `cargo test -p slicer-model-io --test model_rotation_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-10** Registry rows and publication.
  - **Registry** (new `crates/slicer-config/tests/model_alignment_keys_registry_tdd.rs`, real registry through `assemble_registry(…, &HostChannels::from_live())` as packet 12's `fill_holder_axis_registry_tdd.rs` does):
    - `align_infill_direction_to_model` is `bool`, default `false`, no denied scopes;
    - `model_rotation_deg` is `float` with `default: None` — the `module config-schema` wire renders `"default": null` — and denied exactly `["layer_range", "modifier", "paint_semantic", "tool"]`;
    - neither raises `RegistryWarning::ModuleDefaultForHostKey`, so the twelve reader tables (the seven angle modules, plus packet 14's five angle-computing surface fillers once they ship) carry no `default`. In this packet's tree only the seven exist and none of them raises it, so the count is the design total, not a claim that twelve tables are loaded here.
    - `resolve_scope_stack` with `model_rotation_deg` in a modifier delta fails with `ResolutionError::ScopeDenied` naming the key;
    - `align_infill_direction_to_model = "maybe"` in a global `ScopeDelta` fails `resolve_scope_stack` with `ResolutionError::Application(ConfigResolutionError::TypeMismatch { key, .. })` where `key == "align_infill_direction_to_model"`. `validate_extension` is private to `crates/slicer-config/src/resolution.rs`, so the error is observed through the public entry point.
  - **Publication** (`crates/slicer-runtime/src/run.rs` `mod tests`, modelled on `model_object_strings_are_typed_before_production_resolution`):
    - Fixture: a `MeshIR` with objects `a` (`model_rotation_z_deg = 30`) and `b` (`0`), with the user stating `model_rotation_deg = 99` globally and in `a`'s object delta;
    - Run `merge_model_scopes` → `publish_model_rotation` → `resolve_runtime_scopes`;
    - Expect `target_configs["a"].model_rotation_deg() == 30.0` and `target_configs["b"].model_rotation_deg() == 0.0`. The ungated publication holds with `align_infill_direction_to_model` false.
    - **Shadow warning.** The behavioural assertion is the returned vector: the same fixture returns exactly `[ConfigScope::Global, ConfigScope::Object("a".into())]` from `publish_model_rotation`, in that order, and a fixture with no authored `model_rotation_deg` returns an empty vector. The `log::warn!` emission is not observable from a test, so its check is **structural only**: `rg 'for scope in publish_model_rotation' crates/slicer-runtime/src/run.rs` finds the two non-test call-site loops, one per `merge_model_scopes` site. The test never claims to observe a log record.

  `cargo test -p slicer-config --test model_alignment_keys_registry_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` and `cargo test -p slicer-runtime --lib publish_model_rotation 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-11** Module alignment, rectilinear and gyroid (`rectilinear_raw_emit_tdd.rs`, `gyroid_infill_tdd.rs`). The fixture region carries a sparse square, a `top_solid_fill` square and a `bridge_areas` square, with `bridge_orientation_deg = 0`, and installs AC-4's `MockHost::new().with_object_bounds(BoundingBox3 { min: Point3 { x: 0.0, y: 0.0, z: 0.0 }, max: Point3 { x: 20.0, y: 20.0, z: 1.0 } }).install()` (uninstalled at the end), because the sparse role resolves the same `(10, 10)` reference in both crates' tests.
  - **Composition.**
    - Case A: `infill_direction = 45`, `align_infill_direction_to_model = true`, `model_rotation_deg = 30`.
    - Case B: `infill_direction = 75`, alignment `false`.
    - The two emit the same `SparseInfill` and `TopSolidInfill` path sets: same count, and every vertex within 1 unit after sorting.
    - Canonical `params.angle += align_offset` is additive to the direction. A sign error gives 15° and fails.
  - **Bridges.** Case A's bridge paths are byte-identical to the case with alignment `false` and `infill_direction = 45`.
  - **Absolute anchor (rectilinear).** In case A every sparse segment's direction is 75° + the module's existing line offset relative to `infill_direction`, mod 180, ±0.01°. The offset is measured from the `infill_direction = 0` run in the same test, so the frame is the world frame.
  - **Negative rotation.** `model_rotation_deg = −30` with `infill_direction = 45` equals `infill_direction = 15`.
  - **Gate off.** Alignment `false` with `model_rotation_deg = 30` is byte-identical to `model_rotation_deg = 0`.
  - **Coverage.** Case A's sparse perpendicular pitch equals the alignment-off pitch ±1 unit.

  `cargo test -p rectilinear-infill --test rectilinear_raw_emit_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` and `cargo test -p gyroid-infill --test gyroid_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-12** Module alignment, queue modules. AC-11's three cases apply to each module's own observable: Composition (A ≡ B, within 1 unit), Gate off, and Negative rotation.
  - **`monotonic-infill`** (`monotonic_infill_tdd.rs`): top, bottom and internal-solid roles; order-lock grouping identical.
  - **`crosshatch-infill`** (`crosshatch_infill_tdd.rs`).
  - **`lateral-lattice-infill`** (`lateral_lattice_infill_tdd.rs`).
  - **`lateral-honeycomb-infill`** (`lateral_honeycomb_infill_tdd.rs`).
  - **`locked-zag-infill`** (`locked_zag_infill_tdd.rs`).
  - **Packet 14's five angle-computing surface fillers (forward obligation).** `orca-feature-gaps_14_top-bottom-surface-keys`'s **AC-15** owns these cases for `monotonicline-infill` (`monotonicline_infill_tdd.rs`), `alignedrectilinear-infill` (`alignedrectilinear_infill_tdd.rs`), `hilbert-curve-infill` (`hilbert_curve_infill_tdd.rs`), `archimedean-chords-infill` (`archimedean_chords_infill_tdd.rs`) and `octagram-spiral-infill` (`octagram_spiral_infill_tdd.rs`). AC-15's four cases mirror AC-11's Composition, Gate-off and Negative-rotation cases and add a Discrimination check; packet 14 states them as an exact path-set equality rather than a direction measurement:
    - **Composition:** alignment on with `model_rotation_deg = 30` emits the same paths as alignment off with the module's base direction advanced by 30° (`solid_infill_direction = 30` for a zero base), because the term is additive.
    - **Gate off:** `align_infill_direction_to_model = false` with `model_rotation_deg = 30` emits the same paths as rotation 0.
    - **Negative rotation:** `model_rotation_deg = −30` emits the same paths as the base direction advanced by −30° (no normalisation).
    - **Discrimination:** alignment on at 30° differs from the unaligned `solid_infill_direction = 0` run, so a no-op read is caught.
    Each applies to the module's one solid role (top, bottom or internal solid as its test file emits), with base angle `solid_infill_direction` plus `_layer_angle` where the pattern alternates (`monotonicline-infill`, ticket 250). `concentric-infill` is exempt: it has no direction, so it declares neither reader and takes no alignment term. Those modules do not exist in this packet's tree, so the cases run in packet 14's test binaries when it ships them; this packet records the obligation, does not restate packet 14's fixtures, and does not weaken the five in-tree cases above.

  `cargo test -p monotonic-infill --test monotonic_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`; `cargo test -p crosshatch-infill --test crosshatch_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`; `cargo test -p lateral-lattice-infill --test lateral_lattice_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`; `cargo test -p lateral-honeycomb-infill --test lateral_honeycomb_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`; `cargo test -p locked-zag-infill --test locked_zag_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-13** Host internal-bridge override alignment. New `crates/slicer-runtime/tests/integration/internal_bridge_angle_alignment_tdd.rs`, registered in `crates/slicer-runtime/tests/integration/main.rs`, using the internal-bridge fixture of `extra_bridge_layer_emission_semantics.rs`. The asserted value is `SlicedRegion::internal_bridge_angles_deg` of the qualified polygon.
  - `internal_bridge_angle = 10`, alignment on, rotation −30 → `−20.0` ±1e-4. An implementation that adds before the `> 0` gate would return the automatic angle and fails.
  - The same with alignment off → `10.0`.
  - `internal_bridge_angle = 0`, alignment on, rotation 30 → equal to the alignment-off automatic angle (canonical never aligns detected angles).

  `cargo test -p slicer-runtime --test integration internal_bridge_angle_alignment 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-14** End to end. New `crates/slicer-runtime/tests/e2e/model_rotation_alignment_e2e_tdd.rs`, registered in `crates/slicer-runtime/tests/e2e/main.rs`, with `run_slice` as in `by_object_emission_e2e_tdd.rs`.
  - **Model.** An Orca-tagged 3MF of a 20 × 20 × 3 mm box whose build item rotates 30°, written in-test. Config: `infill_direction = 0`, `sparse_infill_density = 20`, rectilinear holder.
  - **Publication.** `SliceOutcome::region_map`'s config for the object's regions has `model_rotation_deg() == 30.0`.
  - **Direction.** The length-weighted modal direction (1° bins, mod 180) of G1 extrusion moves inside `;TYPE:Sparse infill` blocks, run with alignment on, equals the alignment-off modal direction + 30 (mod 180) ±1°.
  - **Untagged.** The same 3MF without producer metadata gives modal directions equal on and off.

  `cargo test -p slicer-runtime --test e2e model_rotation_alignment 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-15** Native/WASM parity (ADR-0056 Decision 4). Each existing parity test gains one case at `fill_multiline = 2` with `align_infill_direction_to_model = true` and `model_rotation_deg = 30` in the region config, asserting the native and WASM legs are equal under the harness's comparison (packet 12's order-lock grouping check included).
  - In-tree tests: `integrated_parity_rectilinear_infill_tdd.rs`, `integrated_parity_gyroid_infill_tdd.rs`, `integrated_parity_lightning_infill_tdd.rs` (multiline only), `integrated_parity_infill_linker_tdd.rs` (multiline only).
  - Packet 12/13 tests: `integrated_parity_crosshatch_infill`, `integrated_parity_lateral_lattice_infill`, `integrated_parity_lateral_honeycomb_infill`; `integrated_parity_monotonic_infill` and `integrated_parity_locked_zag_infill` (alignment only).

  `cargo test -p slicer-runtime --test contract integrated_parity 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-N1** Bounds through the registry path. `resolve_scope_stack` over the real registry rejects:
  - `fill_multiline = 0` and `= 11` with `ResolutionError::Application(ConfigResolutionError::OutOfRange { key, .. })` where `key == "fill_multiline"`;
  - `fill_multiline = "abc"` with `ResolutionError::Application(ConfigResolutionError::TypeMismatch { key, .. })` where `key == "fill_multiline"`.

  The seven `fill_multiline` declarations reconcile without `TypeDisagreement` (`int`, default 1, `[1, 10]` everywhere). Test lives in `model_alignment_keys_registry_tdd.rs`.

  `cargo test -p slicer-config --test model_alignment_keys_registry_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

- **AC-N2** Lightning region disagreement on `fill_multiline` is fatal (AC-6, third bullet).

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`; `cargo xtask check-fmt`; `cargo xtask check-test-quality --report` (fix or waive findings in touched code)
- `cargo xtask build-guests --check; echo "exit=$?"` (must be `0` before any guest-facing AC is claimed)
- `cargo test -p slicer-core --features host-algos --no-fail-fast 2>&1 | tee target/test-output.log`. Its binary count must equal the pre-packet run (AGENTS.md § Feature-gated test files).
- Every AC command above
- `cargo test -p slicer-ir --test ir_tests typed_modifier_kind_mesh_ir_minor_contract 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` (MeshIR 1.2.0 → 1.3.0 fallout)
- `cargo test -p slicer-runtime --test e2e modifier_part_excluded_from_solid_mesh 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` (same fallout)
- `cargo test -p slicer-runtime --test unit host_keys_doc_lock 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- `cargo test -p slicer-config --test registry_census_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- `cargo test -p slicer-runtime --test integration gcode_header_thumbnail_config_blocks 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` (the CONFIG_BLOCK lacks `model_rotation_deg`)
- `cargo xtask gen-config-docs --check`
- Closure gate (once): `cargo xtask test --summary --workspace`, dispatched with a FACT pass/fail return.

## Docs impact

- `docs/02_ir_schemas.md` § IR 0 — MeshIR: the 1.2.0 → 1.3.0 bump, `ObjectMesh::model_rotation_z_deg` (the producer rule, never re-applied), and why this field bumps where `world_z_extent` did not — both are written on serialize, `#[serde(skip_deserializing, default)]` skips only the deserialize direction, and `world_z_extent` skipped its bump because MeshIR v1.0.0 was not yet released when it landed. Do not write "never serialized". Check: `rg -q 'model_rotation_z_deg' docs/02_ir_schemas.md`
- `docs/config/host-keys.toml`: rows for `align_infill_direction_to_model` and `model_rotation_deg`, the latter carrying `default = 0.0` (the decimal keeps `infer_type` reporting `float`) as the effective fallback while the registry row stays unseeded. Check: `host_keys_doc_lock` (Verification).
- `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs`. Check: `cargo xtask gen-config-docs --check`
- `docs/adr/0025-infill-linker-as-raw-emit-post-pass.md`, a new amendment section headed `## Amendment <landing date> — multiline outlines are raw module output (packet 11)`, matching the file's existing dated heading form (`## Amendment 2026-08-05 — anchor-length contract (packet 192)`). The file has no section titled `§ Amendments`; every amendment is its own dated `## Amendment …` section, so cite the new one by its date. It records: multiline outlines (closed rings and clipped legs) are raw module output; the linker applies the canonical multiline short-arc skip to the sparse bucket only, and at `N = 1` it keeps every connection. Do not cite a `§ Amendments` section. Check: `rg -q 'multiline' docs/adr/0025-infill-linker-as-raw-emit-post-pass.md`
- `docs/DEVIATION_LOG.md` `DEV-193`: narrow it to the sites this packet does not align (`bridge_angle` / `relative_bridge_angle` / ironing → ticket 221; the sparse-direction internal bridge → ticket 255). State what this packet closed. Check: `rg -q 'model_rotation_deg' docs/DEVIATION_LOG.md`
- `docs/04_host_scheduler.md`: a new `### Host-published per-object keys (Normative)` subsection in the config cluster, placed after `### Config scope admission (Normative — ADR-0069)`, naming `merge_model_scopes` → `publish_model_rotation` → `resolve_runtime_scopes`, the unconditional overwrite, the returned shadow scopes, and the `MODEL_ROTATION_DENIED_SCOPES` set. The existing `### Unified config-resolution entry points (Normative — TASK-566)` section is the `slicer-config` API description and never mentions `merge_model_scopes`, so the paragraph does not belong there. Check: `rg -q 'publish_model_rotation' docs/04_host_scheduler.md`

## Open questions

- `[FWD]` **Ticket 221.** When `_11(a)` lands `solid_infill_direction`, the rotate templates and `top/bottom_layer_direction`, the per-region alignment term this packet adds must stay last.
  - It applies on top of `calculate_infill_rotation_angle` and on top of the direction override, as canonical `Layer::make_fills` does.
  - Items 18 (`ironing_angle`) and 48(a) (`bridge_angle`, `relative_bridge_angle`) must add `model_rotation_deg()` under `align_infill_direction_to_model()` at canonical `Layer::make_ironing`, `LayerRegion::process_external_surfaces` and `PerimeterGenerator::process_no_bridge`.
  - Under `relative_bridge_angle`, the `internal_bridge_angle` arm adds the custom angle to the detected one and does *not* align. AC-13's post-add must then be restricted to the absolute arm.
  - The orchestrator annotates ticket 221.
- `[FWD]` **Packet 14 / [Ticket 260](../../specs/orca-feature-gap/issues/260-sparse-role-holders-for-surface-fillers-and-smoothing.md).**
  - Crosshatch and lightning smoothing take `params.multiline` (lightning `max_reach = 0.5·(N > 1 ? s·N : s·N/d)`).
  - `is_smoothable_infill_pattern(pattern, multiline)` gates `sparse_infill_smooth_factor`.
  - Any row #5 module that holds `claim:sparse-fill` must read `fill_multiline` (its canonical class reads it) and the alignment.
- `[FWD]` **Ordering with packets 12 and 13.**
  - `multiline_fill` has exactly one call site in the tree: inside `fill_surface_by_multilines`, after the sweep loop and before the `−0.5·spacing` contraction clip. If packet 13 already ships that call (its `[FWD]` says `fill_surface_by_multilines` applies `multiline_fill`), Step 1 does not add a second one: it checks that the function body contains exactly one `multiline_fill(` call and leaves it in place. Modules never call `multiline_fill` on lines that came out of `fill_surface_by_multilines`; the lateral modules' own call is `remove_overlapped` only. That is the invariant that makes a double application impossible.
  - If packet 12 renames `MonotonicInfill`'s angle source, Step 7 follows it.
  - Re-verify every packet-12/13 symbol named here against their implemented code before Step 1.
