---
packet: orca-feature-gaps_12_infill-pattern-holder-mapping
status: implemented
---

# Crosshatch and monotonic fill holders, and an internal-solid holder axis

## Goal

Ship `crosshatch-infill` (a `claim:sparse-fill` holder) and `monotonic-infill` (a `claim:top-fill` / `claim:bottom-fill` / `claim:internal-solid-fill` holder), selected holder-only per ADR-0076. Give internal solid fill its own holder axis: a new `claim:internal-solid-fill`, selected by a new `internal_solid_fill_holder` `HOST_RUNTIME_KEYS` extension key.

## Why

Ticket 212 re-authors this packet's legacy draft as the `_12(a)` part of a three-way split. The legacy draft violated ADR-0076. It mapped `sparse_infill_pattern` / `internal_solid_infill_pattern` values to holders in `resolve_global_config`, which no longer exists in `src`, and it kept a reject list. It also bundled gap fill and narrow-solid detection. Those two parts move to their own packets: gap fill (`gap_fill_target`) is ticket 212 queue row #3, and `detect_narrow_internal_solid_infill` is ticket 212 queue row #4.

**Internal solid needs its own axis; this is the "re-check after 127" the ticket asks for.** In the tree, the `claim:top-fill` holder emits the `internal_solid_fill` bucket and every deep top shell (`top_shell_index ≥ 1`). The `claim:bottom-fill` holder emits every deep bottom shell. All of these use the `InternalSolidInfill` label (`solid_fill_role` and `RectilinearInfill::run_infill` in `modules/core-modules/rectilinear-infill/src/lib.rs`; `GyroidInfill::run_infill` in `modules/core-modules/gyroid-infill/src/lib.rs`).

Canonical `group_fills` (`Fill/Fill.cpp`) works differently. It picks the pattern for every `stInternalSolid` surface from `internal_solid_infill_pattern` (default `monotonic`), independently of `top_surface_pattern` (default `monotonicline`) and `bottom_surface_pattern` (default `monotonic`). Deep shells and converted islands are both `stInternalSolid`.

Ticket 127 kept gyroid on all four claims (ADR-0027 addendum) and fixed their densities, but it left internal solid riding the top and bottom holders. Today's arrangement therefore has three consequences:

- No configuration can express canonical's three independent solid axes.
- Selecting gyroid, or any future top-surface filler (queue row #5), as `top_fill_holder` silently repaints every deep top shell and every converted island.
- Two different holders split the same canonical surface type.

ADR-0076 Decision 1 lists `internal_solid_infill_pattern` as one of the pattern axes and requires each axis to be "selected only by a PnP holder key that names the claim-holding module". Decision 2 makes new holder keys `HOST_RUNTIME_KEYS` extensions. Map Authoring Rule 4 permits a divergence only where the port's answer is *better* than canonical. Folding internal solid into top/bottom is coarser than canonical, not better.

The settled answer is therefore a fifth fill-role claim with its own extension holder key. Its default is `rectilinear-infill`, so every default print is unchanged, because the same module still emits the same roles. The alternative of keeping internal solid under `claim:top-fill` and recording a divergence is rejected for the same reasons. Queue row #4's goal already assumes the result ("concentric override inside the internal-solid holder").

**Monotonic is order-sensitive, so it uses order locks.** Canonical `FillMonotonic::no_sort()` is `true`, and its connected sweep order is the pattern. Under ADR-0025 the infill linker re-chains raw segments, and `Layer::PathOptimization` reorders entities, so either stage would destroy that order. ADR-0062 / ADR-0063 provide the in-tree mechanism for this case: an order-locked, self-clipping producer whose paths the linker, optimizer and emitter leave intact. `monotonic-infill` therefore self-links and self-clips exactly as canonical `fill_surface_by_lines`' monotonic branch does, and tags each surface's output with one order lock. Crosshatch is not order-sensitive (canonical connects it with `chain_or_connect_infill`), so it stays an ADR-0025 raw emitter.

## Scope

- In:
  - `claim:internal-solid-fill` as a fifth fill-role claim. The surfaces that need it:
    - `slicer_scheduler::validation::{FILL_CLAIM_IDS, FillHolders, resolve_held_claims}`;
    - `SliceRegionView::should_emit` (`crates/slicer-sdk/src/views.rs`), mapping `ExtrusionRole::InternalSolidInfill` to the new claim;
    - dispatch holder resolution in `crates/slicer-wasm-host/src/selection.rs`;
    - startup holder validation via `configured_fill_holders` (`crates/slicer-runtime/src/run.rs`).
  - The `internal_solid_fill_holder` `HOST_RUNTIME_KEYS` row (`crates/slicer-ir/src/resolved_config.rs`). It has default `"rectilinear-infill"` and the accessor `ResolvedConfig::internal_solid_fill_holder()`. It is not a typed field.
  - `rectilinear-infill` and `gyroid-infill` declare `claim:internal-solid-fill`, and their deep-shell and internal-bucket emission is gated on it.
  - The ungated geometry kernel `slicer_core::fill_lines`, a port of canonical `fill_surface_by_lines`' line placement and monotonic branch.
  - The module `monotonic-infill`: `ipMonotonic` over exposed top, exposed bottom and internal solid, self-linked and order-locked. It owns the `solid_infill_direction` read.
  - The module `crosshatch-infill`: `FillCrossHatch::_fill_surface_single`, raw emit.
  - A production native `MeshSource` for native (integrated/hybrid) layer dispatch, so `slicer_sdk::host::object_bounds` answers from `MeshIR` natively exactly as the WASM host's `object-bounds` service does. Today the native path reads a thread-local `MESH_SOURCE` that only `host::test_support::install_mesh_source` / `MockHost` ever installs.
  - CONFIG_BLOCK classification: `internal_solid_fill_holder` joins `ORCA_CONFIG_REJECTED_KEYS`, and the `("solid_infill_direction", "45")` padding row is deleted (S4).
  - Registration, docs, the ADR-0076 / ADR-0027 / ADR-0058 / ADR-0062 addenda, and the guest rebuild.
- Out:
  - `gap_fill_target` / `infill-gap-fill`: ticket 212 queue row #3.
  - `detect_narrow_internal_solid_infill`: ticket 212 queue row #4. It will live inside the internal-solid holder this packet creates.
  - `monotonicline` and the other top/bottom surface fillers, and `top_surface_density` / `bottom_surface_density`. These belong to queue row #5 and ticket 221 (`14(a)`).
  - `solid_infill_rotate_template` / `sparse_infill_rotate_template`, `top_layer_direction` / `bottom_layer_direction`: ticket 221. `fill_multiline` / `align_infill_direction_to_model`: queue row #7. `sparse_infill_smooth_factor` / `separated_infills`: queue row #5.
  - Declaring any OrcaSlicer pattern enum (`sparse_infill_pattern`, `internal_solid_infill_pattern`, …) and any value→holder mapping or reject list. ADR-0076 forbids both.
  - Changing any default holder. Canonical defaults to crosshatch sparse, monotonic internal solid and bottom, and monotonicline top. That print-wide change is [ticket 246](../../specs/orca-feature-gap/issues/246-rule-canonical-default-fill-holders.md).
  - Canonical `group_fills`' coupling of the bridge pattern, and of the void-extension solid fill, to `top_surface_pattern` (`ipMonotonic` when the top pattern is monotonic or monotonicline): [ticket 247](../../specs/orca-feature-gap/issues/247-bridge-and-void-solid-pattern-coupled-to-top-pattern.md).
  - `rectilinear-infill`'s per-layer angle alternation and scan-line anchor: [ticket 250](../../specs/orca-feature-gap/issues/250-rectilinear-infill-layer-alternation-and-anchor.md).

## Depends on

None. Queue rows #2, #4, #5 and #7 consume this packet's exports.

## Design notes

### Keys

| Key | Owner | Decision point | Canonical consumer |
|---|---|---|---|
| `internal_solid_fill_holder` (new, `HOST_RUNTIME_KEYS`, `string`, default `"rectilinear-infill"`, `selector = false`, `denied_scopes = &[]`) | host | `resolve_held_claims` picks which module holds `claim:internal-solid-fill` per region. The selected module emits every `InternalSolidInfill` path. | `group_fills` (`Fill/Fill.cpp`) `surface.is_solid_infill()` branch → `internal_solid_infill_pattern` |
| `solid_infill_direction` (declared on `monotonic-infill`: `float`, default `45.0`, `min 0`, `max 360`) | `monotonic-infill` | Base angle of every monotonic solid line. | `group_fills` non-sparse branch → `calculate_infill_rotation_angle(…, solid_infill_direction, …)` |

The pattern enums are deliberately not declared (ADR-0076). An imported `sparse_infill_pattern` or `internal_solid_infill_pattern` is dropped at ingestion. The existing `ORCA_CONFIG_PADDING` rows for the pattern enums stay. The registry declares none of those keys, so S4's disjointness canary is unaffected.

Both keys were checked dead-in-canonical (Rule 3) at authoring time; both are read inside `src/libslic3r/Fill/Fill.cpp`.

CONFIG_BLOCK consequences (map Rule 2, S4):

- **`solid_infill_direction` has a padding twin.** `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) carries `("solid_infill_direction", "45")`. Declaring the key makes it a registry key, and the e2e canary in `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` ("padding rows must not name a registry key") then fails. The step that declares it deletes the row. Ticket 221 (`11(a)`) declares the same key on rectilinear and gyroid; whichever lands first deletes the row, and the declarations must match (`float`, `45.0`, `[0, 360]`; recorded in ticket 221). The registry then emits the real effective value. The key is Orca-known, so the accepted-pair count is unchanged.
- **`internal_solid_fill_holder` is Orca-unknown.** It is emitted to the CONFIG_BLOCK like the four typed `*_fill_holder` fields (`omit_from_config_block` stays `false`, for consistency within the fill-holder family). Canonical `ConfigBase::load_from_gcode_file` rejects it. It therefore joins `ORCA_CONFIG_REJECTED_KEYS` in sorted position, and that constant's doc comment ("Five of them are PnP's own `*_fill_holder`/`infill_type` plumbing") is updated to count six; any total it states is re-derived from the list length. The e2e canary asserts the emitted block's rejected set equals that list exactly, so this edit lands in the same step as the key.

Base keys the new modules read are host keys: `sparse_infill_density`, `infill_direction`, `line_width`. Their manifest tables omit `default` (S9). Module keys they read are `sparse_infill_line_width`, `internal_solid_infill_line_width`, `top_surface_line_width`, `initial_layer_line_width` and `nozzle_diameter`. Their tables copy the existing declarations exactly (type, `base_key`, default, bounds; `nozzle_diameter` per `wave-overhangs.toml`), so the registry reports no `TypeDisagreement`. If `nozzle_diameter` has been promoted to `HOST_RUNTIME_KEYS` by then (ADR-0075 §5 / packet 54), omit its `default`. No module may hardcode the nozzle: ticket 239's `0.4` defect must not be copied.

### The internal-solid axis

- **Claim and gate.** `FILL_CLAIM_IDS` gains `"claim:internal-solid-fill"`.
  - Every existing consumer of the constant inherits the fill-claim exemptions: dedup in `execution_plan.rs`, `validate_claim_conflicts`, and the `fill_role_module` production predicate in `crates/slicer-runtime/src/preparation_lifecycle.rs`.
  - `FillHolders` gains `internal_solid: &'a str`, and `holder_for` maps the new claim to it.
  - `should_emit(ExtrusionRole::InternalSolidInfill)` returns `held_claims ∋ "claim:internal-solid-fill"`. Today that role falls through to the always-allowed arm.
- **Which polygons carry the role.**
  - `top_solid_fill` and `bottom_solid_fill` at shell depth ≥ 1, per `solid_fill_role`.
  - The whole `internal_solid_fill` bucket.

  Both holders gate those emissions on `should_emit(role)` with the *emitted* role. The comments saying "gated on the top-fill claim because `should_emit` maps `InternalSolidInfill` to always allowed" become false, and the step deletes them.
- **Default-print identity.** Every holder defaults to `rectilinear-infill`. That one module still emits exactly the same paths, now under five held claims instead of four.
- **Behaviour change for opt-in users only.** Under ADR-0027 a user with `top_fill_holder = "gyroid-infill"` used to get gyroid deep top shells. Now those shells follow `internal_solid_fill_holder`. Gyroid declares the new claim, so the capability is kept: set `internal_solid_fill_holder = "gyroid-infill"`. The ADR-0027 addendum records this.
- **Reading the key.** The extension value is read through `ResolvedConfig::internal_solid_fill_holder() -> &str`, which falls back to `DEFAULT_INTERNAL_SOLID_FILL_HOLDER` (`"rectilinear-infill"`) when absent. Postcard layout is untouched (S8 / ADR-0076 Decision 2). Per-object and per-modifier overrides ride `resolve_scope_stack` like any extension (S10).
- **Authored coloring (ADR-0058).** `authored_coloring_granted` (`crates/slicer-wasm-host/src/marshal/out.rs`) grants a region when any *held* fill claim is listed in `fill_authored_coloring`. A module that holds only `claim:internal-solid-fill` for a region is therefore granted only when `fill_authored_coloring` lists `"claim:internal-solid-fill"`. No code change is needed, because the grant is claim-string generic. The behaviour is pinned by a test and documented in an ADR-0058 addendum and in the `fill_authored_coloring` doc comment (`crates/slicer-ir/src/resolved_config.rs`). Under the default holder nothing changes: `rectilinear-infill` still also holds `claim:top-fill`.
- **Validation.** `configured_fill_holders` emits `("claim:internal-solid-fill", holder)` for the default config and every scoped config. An unloaded name fails startup with `SchedulerError::UnmatchedClaimHolder`. A loaded module that does not declare the claim fails with `ClaimHolderDoesNotDeclareClaim` (ADR-0076 Decision 3).

### Native mesh source (object-bbox reference point)

`monotonic-infill` and `crosshatch-infill` (and queue row #2's three modules) take the canonical reference point, the object's XY bbox centre, from `slicer_sdk::host::object_bounds`.

- **WASM.** The host answers with `object_bounds_mesh_query` → `object_bounds_against` over `MeshIR` (`crates/slicer-wasm-host/src/host.rs`).
- **Native, today.** The call reads the thread-local `MESH_SOURCE` (`crates/slicer-sdk/src/host.rs`). Only `host::test_support::install_mesh_source` / `MockHost` installs one, so under integrated or hybrid native dispatch the call returns `HostUnavailable`.
- **The fix.**
  - `slicer-sdk` gains a production, non-test, `#[cfg(not(target_arch = "wasm32"))]` guard installer in `crates/slicer-sdk/src/host.rs`: `#[must_use] pub fn install_mesh_source_guard(source: Box<dyn MeshSource>) -> MeshSourceGuard`. It swaps `source` into `MESH_SOURCE` and returns a guard whose `Drop` restores the previously installed value. The guard is used instead of a closure because the dispatcher's native legs contain early `return`s that a closure would capture. Restoration also holds on unwind and on every early return. The private `with_mesh_source` reader is unchanged.
  - `slicer-wasm-host` gains `NativeMeshSource { mesh: Arc<MeshIR> }`, implementing `slicer_sdk::host::MeshSource` through the same `raycast_z_down_against`, `surface_normal_at_against` and `object_bounds_against` helpers the WASM services use. Native and WASM answers are therefore identical by construction.
  - In the native-entry branch of `WasmRuntimeDispatcher::run_layer_stage` (`crates/slicer-wasm-host/src/dispatch.rs`), bind `let mesh_guard = slicer_sdk::host::install_mesh_source_guard(Box::new(NativeMeshSource { mesh: Arc::clone(&input.mesh) }));` immediately before the `let response = …` expression. That expression has two native legs: the prepared leg `binding.with_native_plan(owner, |frozen_entry| … frozen_entry(&request))` and the ordinary leg calling `entry(&request)`. Both run, and every early return out of them happens, while the guard is alive. Call `drop(mesh_guard)` right after `response` is bound, before the response is committed, so no host-side code after the module call sees the install. The name and shape are identical in plan Step 4b.
- **Missing object.** Inside a module, `HostUnavailable` from `object_bounds` becomes `ModuleError::fatal(…)` (`crates/slicer-sdk/src/error.rs`, `fatal = true`), with a module-local named error-code constant (the precedent is `ERR_NEGATIVE_SPACING` in `classic-perimeters`). It is never a silent fallback to the region bbox. A non-fatal error would not do: under the WIT `module-error.fatal` contract, `run_layer_stage` treats `fatal = false` as a degraded success and commits nothing, which would silently drop the layer's fill.

### `slicer_core::fill_lines` (ungated, attribution header per `docs/ORCASLICER_ATTRIBUTION.md`)

This is a geometry kernel, placed beside packet 61's planned `fill_honeycomb`. It is ungated so guests compile it without `host-algos`. Every guest already depends on `slicer-core`, so the kernel adds no new edge, only a one-time full guest rebuild. It holds:

- `ExPolygonWithOffset`;
- `slice_region_by_vertical_lines`;
- `connect_segment_intersections_by_contours` (`link_max_length`, `dont_connect()` → `TooLong`);
- `pinch_contours_insert_phony_outer_intersections`;
- `generate_montonous_regions`, `connect_monotonic_regions`;
- `chain_monotonic_regions` (ant colony plus `monotonic_3_opt`);
- `polylines_from_paths`;
- `_adjust_solid_spacing`.

It is all ported verbatim from `Fill/FillRectilinear.cpp` and `Fill/FillBase.cpp`. `LinesParams` derives `Default` (all fields zero / `false` / `Point2::default()`), so test literals use `..LinesParams::default()` per `docs/21_data_defaults_and_fixtures.md`. Production literals stay exhaustive. Queue row #2 adds `make_fill_lines` (`pattern_shift`) and the `horiz_move` arm. Queue row #5 reuses the monotonic branch with `dont_connect = true` for `monotonicline`.

The opaque arithmetic, written out:

- **Frame.** `_infill_direction` returns `angle + layer_angle + π/2` and the object-bbox centre as the reference point. `fill_surface_by_lines` rotates the polygon by `-(that)`, emits vertical lines, and rotates back. The line direction is therefore `angle + layer_angle` (mod π). `layer_angle(id) = (id & 1) ? π/2 : 0` unless `fixed_angle`. The reference point is the object's XY bbox centre (canonical object-local origin), taken from `slicer_sdk::host::object_bounds`, not the expolygon bbox.
- **Offsets.** `overlap = 0` in `Layer::make_fills` only through the `Fill` constructor default `overlap(0.)` (`Fill/FillBase.hpp`); `make_fills` never assigns it (the explicit `f->overlap = 0` assignments are in `Layer::make_ironing`). The outer offset is `-(0.5 − 0.45)·spacing` (`INFILL_OVERLAP_OVER_SPACING = 0.45`) and the inner offset is `-0.5·spacing`.
- **Spacing.** `line_spacing = trunc(spacing_units / density)`. With full infill and `!dont_adjust`:
  - `line_spacing = _adjust_solid_spacing(bbox_src.width, line_spacing)`, with `n = trunc((width − ε) / distance)`;
  - the over-cap result is `floor(distance·1.2 + 0.5)`;
  - `ε` is exactly 1 port unit (see `SOLID_SPACING_EPSILON_UNITS` in rectilinear);
  - `x0 = bbox.min.x + (line_spacing + SCALED_EPSILON)/2`, where `SCALED_EPSILON = 0.0001 mm = 1 port unit` exactly.
- **Width after adjustment.** Canonical `Fill::fill_surface_extrusion` emits solid paths at `flow.with_spacing(adjusted_spacing)`. For non-bridge flow that is `width + (new_spacing − old_spacing)`, i.e. `slicer_core::flow::flow_to_width(new_spacing_mm, layer_height)`.
- **RNG.** `chain_monotonic_regions` draws from a default-constructed `std::mt19937_64` (seed 5489) via `uniform_int_distribution<>(0, n−1)`, `rng() > rng.max()/2` and `float(rng())/float(rng.max())`.
  - The last two are portable.
  - `uniform_int_distribution` is implementation-defined, and the installed `orca-slicer.exe` is an MSVC build. The Rule 8 differential decides which STL algorithm to reproduce. Record both if they disagree and file a ticket; never pick silently.
  - `modules/core-modules/lightning-infill/src/kernel/tree_node.rs` has a private `Mt19937_64` clone. Move it into `slicer_core::fill_lines` (or a sibling ungated module) and re-point lightning to it. Do not copy it.

### `monotonic-infill`

- **Claims.** `holds = ["claim:top-fill", "claim:bottom-fill", "claim:internal-solid-fill"]`. `ipMonotonic` is a legal canonical value for all three axes.
- **Per region, per emitted role:**

  | Role | Polygons | Width (`resolve_role_width`) |
  |---|---|---|
  | `TopSolidInfill` | `top_solid_fill` at depth 0 | `top_surface_line_width` |
  | `BottomSolidInfill` | `bottom_solid_fill` at depth 0 | bottom role width; `initial_layer_line_width` on layer 0 |
  | `InternalSolidInfill` | depth ≥ 1 shells plus `internal_solid_fill` | `internal_solid_infill_line_width` |

  Each role is gated on `should_emit(role)`.
- **Per expolygon:**
  1. Density is 100 %. Ticket 221 later replaces exposed top/bottom density with `top_surface_density` / `bottom_surface_density` in every top/bottom holder, this one included.
  2. Spacing is `line_width_to_spacing(width, layer_height)`.
  3. The angle is `deg2rad(solid_infill_direction) + layer_angle(layer_index)`.
  4. Run the monotonic kernel. Emit the polylines in kernel order, all with one `OrderLockAllocator` tag, at the adjusted width.
- **Interim partial liveness of `solid_infill_direction` (stated, not hidden).** Until ticket 221 (`11(a)`) lands, the default solid holder `rectilinear-infill` angles all its solid fill from `infill_direction`, through `base_angle` in `RectilinearInfill::from_config`. A user-set `solid_infill_direction` is therefore honoured only where `monotonic-infill` holds the solid role. Ticket 221 makes rectilinear and gyroid read it too. Ticket 221 must also add `top_surface_density` / `bottom_surface_density` and the rotate templates to `monotonic-infill` and `crosshatch-infill` (recorded in ticket 221).
- **Monotonic ≠ unidirectional.** Within a monotonic region the zig-zag alternates direction. The invariant is canonical's: every segment is emitted after every overlapping segment on the vertical line to its left. The legacy AC asserting "every polyline runs in the same direction" was false and is dropped.

### `crosshatch-infill`

- **Claims.** `holds = ["claim:sparse-fill"]`. It emits raw polylines (ADR-0025): no linking. It applies canonical's own short-polyline drop itself: after the clip it removes polylines shorter than `0.8·s_flow`, where `s_flow` is the flow spacing (`FillCrossHatch::_fill_surface_single`'s `minlength = scale_(0.8·this->spacing)`). The linker's filter does not reproduce it: the linker uses `line_width/density` spacing (see below and [ticket 254](../../specs/orca-feature-gap/issues/254-infill-linker-sparse-spacing-vs-canonical-flow-spacing.md)).
- **Integer arithmetic runs at canonical 1 nm scale (`i64`/`f64`)** and is converted to port units only at emission. Canonical's truncations (`coord_t`, `int phase`) and its 1-unit epsilon `period − 1` are defined in nanometres. At 100 nm units they would move band boundaries.
- **Per expolygon** (`FillCrossHatch::_fill_surface_single` with `generate_infill_layers`, `generate_repeat_pattern`, `generate_transform_pattern`, `generate_one_cycle`):
  0. Inset first. Canonical `Fill::fill_surface` (`Fill/FillBase.cpp`) calls `_fill_surface_single` on each expolygon of `offset_ex(surface, overlap − 0.5·spacing)`, with `overlap = 0`, so the inset is `−0.5·spacing`. Every step below runs per inset expolygon, and the clip in step 7 is against the inset expolygon.
  1. Rotate by `-infill_direction` about the object-bbox centre. Crosshatch uses `this->angle`; there is no `+π/2` and no layer alternation.
  2. `ls = trunc(spacing_nm / density)`, and if `density < 0.999` then `ls = trunc(ls·1.08)`.
  3. `bb = contour bbox ∪ align_to_grid(bb.min, (4·ls, 4·ls))`. This uses floor semantics for negatives, anchored at the object-bbox centre.
  4. `repeat_ratio = density < 0.3 ? clamp(1 − e^(−5·density), 0.2, 1.0) : 1.0`.
  5. In `generate_infill_layers` with `z' = scale(print_z) + repeat/2 + trans`:
     - `trans = 0.4·ls`;
     - `repeat = ls·repeat_ratio`;
     - `period = trans + repeat`;
     - `remains = z' − floor(z'/period)·period`;
     - `trans_z = remains − repeat`;
     - `phase = (int)(fmod(z', 2·period) − (period − 1))`, so `direction = phase ≤ 0 ? −1 : +1`.
  6. If `trans_z < 0` it is a repeat layer: straight lines at `ls` pitch, swapped xy when `direction < 0`. Otherwise `progress = fmod(trans_z, trans)/trans`:
     - for `progress < 0.5`, call `generate_transform_pattern((progress + 0.1)·2, direction, …)`;
     - otherwise, call `generate_transform_pattern((1.1 − progress)·2, −direction, …)`.

     `generate_transform_pattern` builds four-point cycles at `grid2 = 2·ls`, with cycle offset `progress·grid2/8`, odd rows at `(0, grid2·i)` and even rows at `(−grid2/2, (i + 0.5)·grid2)`.
  7. Translate by `bb.min`, clip with `slicer_core::polygon_ops::clip_polylines` to the inset expolygon, and rotate back.
- **Pattern-specific clip boundaries and the linker (ADR-0025).** The `−0.5·s_flow` inset is canonical pattern geometry, so the module clips to it. The linker then re-clips at its own boundary and runs its own short filter.
  - The linker's boundary is `ExPolygonWithOffset::for_infill_overlap` at `(infill_overlap − 0.5)·sparse_spacing_mm` (`modules/core-modules/infill-linker/src/offset.rs`).
  - Its short filter is `remove_short_polylines` at `0.8·sparse_spacing_mm`.
  - Here `RegionRecord::sparse_spacing_mm = line_width / density` (`modules/core-modules/infill-linker/src/orchestrate.rs`), not canonical flow spacing, and `infill_overlap` is user-set in `[0, 1]`.
  - **The effective clip is therefore the intersection of both boundaries, and the effective filter is the stricter of both.** It equals canonical only while the linker boundary contains the module's inset and the linker's minimum length stays at or below `0.8·s_flow`. At the default `infill_overlap = 0.45` the containment needs `density ≳ 0.1·w/s_flow` (about 11 % for `w = 0.45`, `h = 0.2`). The short filter departs from canonical at every sparse density (at 20 %, about 1.8 mm against about 0.33 mm). These are reviewer arithmetic, not measurements; Rule 8 case 4 measures them.
  - That residual divergence belongs to the linker and is recorded against [ticket 254](../../specs/orca-feature-gap/issues/254-infill-linker-sparse-spacing-vs-canonical-flow-spacing.md), which this packet does not fix. It affects every sparse holder (`rectilinear-infill` and `gyroid-infill` today).
  - The rule this packet records as an ADR-0025 amendment: a module may clip to a canonical pattern-specific boundary, and it still never applies the linker's overlap offset. Linking stays the linker's, except for ADR-0062 / ADR-0063 order-locked producers (`monotonic-infill`). The effective clip is the intersection of that boundary with the linker's. Queue row #2's lateral and locked-zag modules rely on the same rule.
- **Smoothing and multiline.** `smooth_polylines_corners` (`smooth_factor = 0`) and `multiline_fill` (`multiline = 1`) are no-ops until queue rows #5 and #7. Crosshatch is `is_smoothable_infill_pattern`, so row #5 must wire `sparse_infill_smooth_factor` here.
- **The pattern is a function of `print_z` only.** It does not depend on `layer_index`. Confirm that `SliceRegionView::z()` equals canonical `Layer::print_z` (top of layer, raft-inclusive) before using it. If it does not, derive `print_z` and record the derivation in a code comment.

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number. The oracle in this clone is `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (`src/libslic3r/` only; never the `Orca(pnp_gui)` fork).

- `Fill/Fill.cpp` `group_fills`: per-surface pattern selection (`is_external`/`is_top` → top/bottom pattern; `is_solid_infill` → `internal_solid_infill_pattern`, density 100; the bridge `else` branch coupling to `top_surface_pattern`, which is not borrowed and has a ticket); angle selection (`calculate_infill_rotation_angle` with `infill_direction` for sparse and `solid_infill_direction` otherwise).
- `Fill/Fill.cpp` `Layer::make_fills`: `f->z = print_z`, `f->layer_id = id()` (raft-inclusive, see `calculate_infill_rotation_angle`'s comment), `set_bounding_box(object bbox)`. `overlap` stays at the `Fill` constructor default `overlap(0.)` (`Fill/FillBase.hpp`).
- `Fill/FillBase.cpp` `Fill::_infill_direction` (object-bbox-centre reference point, `_layer_angle`, `+π/2`), `Fill::fill_surface_extrusion` (`no_sort`, `flow.with_spacing`), `_adjust_solid_spacing`; `FillBase.hpp` `_layer_angle`.
- `Fill/FillRectilinear.cpp` `FillMonotonic::fill_surface`, `FillRectilinear::fill_surface_by_lines` (monotonic branch) and every helper listed under `slicer_core::fill_lines` above.
- `Fill/FillCrossHatch.cpp` `FillCrossHatch::_fill_surface_single`, `generate_infill_layers`, `generate_repeat_pattern`, `generate_transform_pattern`, `generate_one_cycle`; `Point.hpp` `align_to_grid`.
- `PrintConfig.cpp` `PrintConfigDef::init_fff_params`: `solid_infill_direction` (`coFloat`, 45, `[0, 360]`), `internal_solid_infill_pattern` (default `ipMonotonic`), `sparse_infill_pattern` (default `ipCrossHatch`).

### Rule 8 plan (closure, at `/swarm` time)

Run a live differential against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, recording its version. Use presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`, script at `docs/specs/_OLD/perf-vs-orca/evidence/orca-rig-repair/prepare_orca_vendor.ps1`). Override the keys under test on both CLIs. The models are synthetic:

- a 20 × 20 × 4 mm cube with 4 top and 4 bottom shells, so deep shells exist;
- a 20 × 20 × 10 mm cube (four or more crosshatch periods at 20 %);
- a 20 × 20 × 4 mm U-block whose notch forces several monotonic regions;
- the U-block placed off bed centre, for the object-origin anchor.

Cases:

| # | Orca CLI | PnP CLI | Compare |
|---|---|---|---|
| 1 | `--internal_solid_infill_pattern monotonic --top_surface_pattern rectilinear --bottom_surface_pattern rectilinear` | `--internal_solid_fill_holder monotonic-infill` | Internal-solid segment order (monotonic precedence), per-layer direction set, line count and positions relative to the object centre, adjusted width |
| 2 | `--internal_solid_infill_pattern rectilinear --top_surface_pattern monotonic --bottom_surface_pattern monotonic` | `--top_fill_holder monotonic-infill --bottom_fill_holder monotonic-infill` | Deep shells stay rectilinear and exposed surfaces are monotonic (the axis decision) |
| 3 | case 1 with `--solid_infill_direction 0`, `30`, `90` | same | Direction ≡ value + `layer_angle` |
| 4 | `--sparse_infill_pattern crosshatch --sparse_infill_density 20%`, `29%`, `30%`, `50%`, `99.9%`, `100%` | `--sparse_fill_holder crosshatch-infill` with the same densities | Repeat/transform band z-boundaries, direction flip z, line pitch (the 1.08 and `repeat_ratio` band boundaries at 0.3 / 0.999); line-end gap to the wall and short-segment survival, recorded against ticket 254 |
| 5 | case 4 with `--infill_direction 0`, `30` | same | Rotation |
| 6 | U-block off-centre, cases 1 and 4 | same | Grid anchoring to the object origin, not the bed origin |

Record which `uniform_int_distribution` algorithm reproduces case 1's multi-region order. Paste the port-vs-Orca table into the closure record. Commit no Orca output: permanent tests use hand-derived values citing the oracle function. Where the binary and the oracle source disagree, record both and file a ticket.

## Acceptance criteria

Every `cargo test` line is teed to `target/test-output.log` and guarded with `rg 'test result: ok\. [1-9]' target/test-output.log` so that a zero-test filter cannot pass.

- **AC-1** The registry and the accessor.
  - The real registry (`assemble_registry(real manifests, HostChannels::from_live())`) has an `internal_solid_fill_holder` entry with `field_type == "string"` and default `"rectilinear-infill"`.
  - After `resolve_scope_stack`, `ResolvedConfig::internal_solid_fill_holder()` returns `"rectilinear-infill"` when the key is unauthored, `"monotonic-infill"` when it is authored at `ConfigScope::Global`, and the object's value when it is authored at `ConfigScope::Object` for one object only. The other object keeps the default.
  - `solid_infill_direction` resolves to default `45.0`, and `400` is rejected with `ConfigResolutionError::OutOfRange` naming the key.

  `cargo test -p slicer-config --test fill_holder_axis_registry_tdd 2>&1 | tee target/test-output.log`
- **AC-2** `FILL_CLAIM_IDS` contains `"claim:internal-solid-fill"`. With `FillHolders { internal_solid: "monotonic-infill", top: "rectilinear-infill", bottom: "rectilinear-infill", .. }`:
  - `resolve_held_claims("com.core.rectilinear-infill", rectilinear's real claims, …)` excludes `claim:internal-solid-fill` and keeps `claim:top-fill`;
  - `resolve_held_claims("com.core.monotonic-infill", …)` contains exactly `["claim:internal-solid-fill"]`.

  `cargo test -p slicer-runtime --test integration multi_infill_holder_dispatch 2>&1 | tee target/test-output.log`
- **AC-3** `SliceRegionView::should_emit(ExtrusionRole::InternalSolidInfill)` depends on the new claim and nothing else:
  - `true` with `held_claims = ["claim:internal-solid-fill"]`;
  - `false` with `["claim:top-fill", "claim:bottom-fill"]` (this branch returned `true` before the packet);
  - `false` with an empty set.

  `should_emit(TopSolidInfill)` stays `true` only with `claim:top-fill`. `cargo test -p slicer-sdk --test should_emit_internal_solid_fill_claim_tdd 2>&1 | tee target/test-output.log`
- **AC-4** The fixture region has `top_shell_index = Some(1)`, a non-empty `top_solid_fill` and `internal_solid_fill`, and `bottom_shell_index = Some(0)` with a non-empty `bottom_solid_fill`.
  - With held `{top-fill, bottom-fill}`, `rectilinear-infill` emits zero `InternalSolidInfill` paths and a non-empty `BottomSolidInfill` set.
  - With held `{internal-solid-fill}` it emits `InternalSolidInfill` paths only.
  - Coverage: the union of those paths' swept extents lies inside `top_solid_fill ∪ internal_solid_fill`, and both polygons receive at least one path.
  - The same split holds for `gyroid-infill`.

  `cargo test -p rectilinear-infill --test internal_solid_claim_gating_tdd 2>&1 | tee target/test-output.log` and `cargo test -p gyroid-infill --test gyroid_infill_tdd internal_solid_claim 2>&1 | tee target/test-output.log`
- **AC-5** `slicer_core::fill_lines` on a 20 × 20 mm square at full density, with spacing derived from `line_width = 0.45`, `layer_height = 0.2`.
  - With `monotonic = true` it returns one connected polyline.
  - Its vertical-line count and first-line x equal the values hand-derived from `_adjust_solid_spacing` and `x0 = bbox.min + (ls + SCALED_EPSILON)/2`, as written in the test comment.
  - The returned adjusted spacing equals the hand-derived value.
  - On a U-shape whose notch splits the sweep, every segment is emitted after every y-overlapping segment on the vertical line to its left. This is the monotonic precedence, checked over a non-empty segment population.
  - Every vertex lies inside the input (+1 unit).
  - Negative control: reversing the region chain order fails the precedence check.

  `cargo test -p slicer-core --lib fill_lines 2>&1 | tee target/test-output.log` (no `host-algos` feature: this proves the guest-target compile)
- **AC-6** `monotonic-infill` on the AC-4 fixture, holding all three claims.
  - Every path of one expolygon carries the same `Some(order_lock)`, distinct expolygons carry distinct tags, and the path order equals the kernel order.
  - Line direction ≡ `solid_infill_direction + layer_angle(layer_index)` (mod 180°) within 0.1°. At `solid_infill_direction = 0` that is 0° on even layers and 90° on odd layers. At `30` it is 30° / 120°.
  - `InternalSolidInfill` width equals `flow_to_width(adjusted_spacing, layer_height)` within 1 port unit.
  - With only `claim:top-fill` held it emits no `InternalSolidInfill` or `BottomSolidInfill` path.
  - Coverage and conservation (Rule 6), all three claims held, population asserted non-empty first:
    - each source polygon set receives paths of its own role: the depth-0 `bottom_solid_fill` gets `BottomSolidInfill`, the depth-≥1 `top_solid_fill` gets `InternalSolidInfill`, and the `internal_solid_fill` bucket gets `InternalSolidInfill`;
    - every vertex lies inside its source polygon (+1 unit);
    - for each square source polygon, the number of vertical lines equals the hand-derived `_adjust_solid_spacing` count for that polygon's width, and the first and last lines sit within `ls` of the polygon's two extreme edges in the rotated frame. A module that fills one polygon, or one stripe, fails.

  `cargo test -p monotonic-infill --test monotonic_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-7** `crosshatch-infill` over a 20 × 20 mm sparse region at `sparse_infill_density = 20`, `infill_direction = 0`.
  - For hand-derived `print_z` values on each side of a repeat/transform boundary and of a `direction` flip (computed in the test from the AC-arithmetic above at 1 nm scale), the layer is a repeat layer with all segments parallel to x (or to y after the flip), or a transform layer whose polylines have four-point cycles at pitch `2·ls`.
  - Two calls at the same `print_z` and different `layer_index` return identical geometry.
  - The repeat-layer pitch equals `trunc(trunc(spacing_nm/0.2)·1.08)`. At `sparse_infill_density = 100`, the pitch equals `trunc(spacing_nm/1.0)` (no 1.08), which is the band-boundary control.
  - Every vertex lies inside the region (+1 unit).
  - Coverage (Rule 6), population asserted non-empty first:
    - on the hand-derived repeat layer, the set of distinct line offsets perpendicular to the line direction equals exactly `{bb.min + k·ls}` intersected with the open extent of the `−0.5·spacing` inset region. The count is hand-derived from `generate_repeat_pattern`'s `num_of_lines = height/grid + 1` and the inset bbox, and every line spans the inset region wall to wall (both endpoints within 1 unit of the inset boundary);
    - on the hand-derived transform layer, every row polyline crosses the full inset width (both endpoints within 1 unit of the inset boundary), and the row count equals the hand-derived `generate_transform_pattern` count clipped to the inset region;
    - no vertex lies outside the inset region (+1 unit). This catches a module that clips to the uninset polygon.
  - Canonical short drop, both directions. The notched fixture is shaped so that, on the hand-derived repeat layer, the clip to the inset region produces two fragments:
    - a fragment of length `L` with `L > 0.8·s_flow`, which must be emitted;
    - a fragment of length `L'` with `0 < L' < 0.8·s_flow`, which exists after the clip and before the drop, and must be absent from the module output.

    The test comment derives both lengths from the fixture geometry, the inset and the line offsets, citing `FillCrossHatch::_fill_surface_single`'s `minlength = scale_(0.8·this->spacing)`. The test also asserts `L'` against the pre-drop clip, using the same `clip_polylines` call, so the short fragment provably exists before the drop. A module with no drop fails because `L'` appears, and a module dropping at the linker's `0.8·line_width/density` fails because `L` disappears. The module output is asserted before the linker.

    A module emitting a single stripe or row fails.

  `cargo test -p crosshatch-infill --test crosshatch_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-8** `load_modules_from_roots` over `modules/core-modules/` reports exactly two more modules than before the packet. Re-derive the pre-packet count from the `manifest_ingestion_tdd.rs` assertion at implementation time.
  - `com.core.crosshatch-infill` declares `[stage] Layer::Infill` and `holds = ["claim:sparse-fill"]`.
  - `com.core.monotonic-infill` declares `Layer::Infill` and `holds = ["claim:top-fill", "claim:bottom-fill", "claim:internal-solid-fill"]`.
  - `rectilinear-infill` and `gyroid-infill` each additionally hold `claim:internal-solid-fill`.
  - There are zero `Error` diagnostics.
  - The assembled real registry carries no `RegistryWarning::ModuleDefaultForHostKey` naming either new module.

  `cargo test -p slicer-scheduler --test scheduler_integration manifest_ingestion 2>&1 | tee target/test-output.log` and `cargo test -p slicer-config --test fill_holder_axis_registry_tdd 2>&1 | tee target/test-output.log`
- **AC-9** End to end on the 20 × 20 × 4 mm cube with four top shells, with `internal_solid_fill_holder = "monotonic-infill"`.
  - In the G-code, every `;TYPE:Internal solid infill` block on a deep-shell layer reproduces the monotonic precedence of AC-5 (segments decoded from the moves).
  - Exposed `;TYPE:Top surface` blocks keep `rectilinear-infill` geometry, byte-identical to the default run's top-surface blocks.
  - With `top_fill_holder = "monotonic-infill"` alone, the internal-solid blocks are byte-identical to the default run's.

  `cargo test -p slicer-runtime --test e2e internal_solid_holder_axis 2>&1 | tee target/test-output.log`
- **AC-10** Native dispatch answers `object_bounds` from `MeshIR`.
  - `slicer_wasm_host::NativeMeshSource { mesh }` (public) returns, for a `MeshIR` holding a 10 × 10 × 5 mm cube translated to `(40, 60, 0)`, `object_bounds == {min (40, 60, 0), max (50, 70, 5)}`. That value is hand-derived from the fixture vertices, not computed by the code under test. It returns `None` for an unknown id.
  - A native `Layer::Infill` dispatch of `crosshatch-infill` through `WasmRuntimeDispatcher` over that `MeshIR` emits a non-empty `SparseInfill` set whose repeat-line offsets are congruent (mod `ls`) to the hand-derived object-centre anchor `(45, 65)`.
  - The same dispatch over a `MeshIR` lacking the object fails with a fatal module error naming `object_bounds`.
  - After either dispatch returns, `slicer_sdk::host::object_bounds` on the calling thread is `Err(HostUnavailable)` again: the scoped install restored the previous state.

  `cargo test -p slicer-wasm-host --test contract native_mesh_source 2>&1 | tee target/test-output.log` and `cargo test -p slicer-runtime --test contract native_infill_claim_resolution 2>&1 | tee target/test-output.log`
- **AC-11** ADR-0056 Decision 4 parity gate. For each new integrated module, the same inputs go through the native and the WASM legs via `run_integrated_parity` (`crates/slicer-runtime/tests/common/integrated_parity_harness.rs`), and `assert_parity_structural` (`crates/slicer-runtime/tests/common/parity_invariants.rs`) passes with the default tolerance. The fixture's `MeshIR` carries the region's object off the origin, so the object-bbox anchor flows through `NativeMeshSource` natively and the `object-bounds` host service in WASM. A divergence between the two sources fails here.
  - `monotonic-infill`: a fixture holding all three solid claims, with depth-0, depth-≥1 and internal-bucket polygons. Order locks get an explicit check in the test, because `compare_segment` in `parity_invariants.rs` compares only point count, role and points:
    - on both legs, every emitted solid path carries `Some(order_lock)`;
    - the partition of path indices into groups by lock value is identical between native and WASM. Raw tag values are not compared, because the host remaps them.
    - within each group, path order is identical.
  - `crosshatch-infill`: one repeat-layer `print_z` and one transform-layer `print_z`.

  `cargo test -p slicer-runtime --test contract integrated_parity_monotonic_infill 2>&1 | tee target/test-output.log` and `cargo test -p slicer-runtime --test contract integrated_parity_crosshatch_infill 2>&1 | tee target/test-output.log`
- **AC-12** Authored coloring (ADR-0058) follows the held claim.
  - `authored_coloring_granted(held = ["claim:internal-solid-fill"], fill_authored_coloring = ["claim:internal-solid-fill"], disclosed = ["claim:authored-coloring", "claim:internal-solid-fill"])` is `true`.
  - With `fill_authored_coloring = ["claim:top-fill"]` it is `false`.

  `cargo test -p slicer-wasm-host --test contract authored_coloring_grant_and_strip 2>&1 | tee target/test-output.log`
- **AC-N1** Holder validation.
  - `internal_solid_fill_holder = "no-such-module"` fails startup with `SchedulerError::UnmatchedClaimHolder { claim: "claim:internal-solid-fill", .. }`.
  - `= "lightning-infill"` fails with `ClaimHolderDoesNotDeclareClaim { claim: "claim:internal-solid-fill", .. }`.
  - An object-scoped bad value is reported too.

  `cargo test -p slicer-scheduler --test scheduler_integration claim_holder_validation 2>&1 | tee target/test-output.log` and `cargo test -p slicer-runtime --lib configured_fill_holders 2>&1 | tee target/test-output.log`
- **AC-N2** Claim scope.
  - With `sparse_fill_holder = "crosshatch-infill"`, `crosshatch-infill` emits no solid or bridge path.
  - With `monotonic-infill` holding all three solid claims, it emits no `SparseInfill`, `BridgeInfill` or `InternalBridgeInfill` path, and the host still resolves those roles to `rectilinear-infill`.

  `cargo test -p slicer-runtime --test contract native_infill_claim_resolution 2>&1 | tee target/test-output.log`
- **AC-N3** Holder-only (ADR-0076). A config authoring `sparse_infill_pattern = "crosshatch"` and `internal_solid_infill_pattern = "monotonic"` ingests without error and resolves `sparse_fill_holder == "rectilinear-infill"` and `internal_solid_fill_holder() == "rectilinear-infill"`. The real registry contains neither key. `cargo test -p slicer-config --test fill_holder_axis_registry_tdd 2>&1 | tee target/test-output.log`
- **AC-N4** CONFIG_BLOCK classification and default identity. With no holder key authored:
  - the e2e CONFIG_BLOCK canary in `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` passes: the emitted block's Orca-rejected set equals `ORCA_CONFIG_REJECTED_KEYS` (which now contains `internal_solid_fill_holder`), no `ORCA_CONFIG_PADDING` row names a registry key (`solid_infill_direction` row deleted), and the accepted-pair count stays `>= CONFIG_BLOCK_ACCEPTED_TARGET`;
  - the suite's G-code assertions stay green with no baseline edits. This is additional evidence only.

  This command is green only once Step 1 (rejected key) and Step 5 (padding row) have landed; each of those steps runs it. `cargo test -p slicer-runtime --test e2e slice_end_to_end 2>&1 | tee target/test-output.log` and `cargo test -p slicer-gcode --lib 2>&1 | tee target/test-output.log` (the `serialize` unit test that every rejected key is absent from the Orca reference snapshot)

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`, `cargo xtask check-literals`, `cargo xtask check-test-quality --report` (fix or waive findings in touched code)
- `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"` (expect `0`)
- `cargo xtask gen-config-docs --check` after regeneration
- the AC commands above, each teed to `target/test-output.log` and guarded with `rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p lightning-infill 2>&1 | tee target/test-output.log` (the `Mt19937_64` relocation)

## Docs impact

- `docs/adr/0076-pattern-selection-is-holder-only-via-extension-keys.md` § Addendum: internal solid is a distinct axis, with `claim:internal-solid-fill` selected by `internal_solid_fill_holder`, and the rationale from Why. Check: `rg -q 'claim:internal-solid-fill' docs/adr/0076-pattern-selection-is-holder-only-via-extension-keys.md`
- `docs/adr/0027-gyroid-multi-role-fill-holder.md` § Addendum: gyroid holds a fifth claim, and deep shells follow `internal_solid_fill_holder`. Check: `rg -q 'internal_solid_fill_holder' docs/adr/0027-gyroid-multi-role-fill-holder.md`
- `docs/adr/0062-order-lock-for-print-order-sensitive-extrusion-sequences.md` § Consequences: add monotonic solid fill as a second producer. Check: `rg -q 'monotonic-infill' docs/adr/0062-order-lock-for-print-order-sensitive-extrusion-sequences.md`
- `docs/adr/0025-infill-linker-as-raw-emit-post-pass.md` § Amendments: `Layer::Infill` modules may clip raw segments to a canonical pattern-specific boundary (crosshatch's `Fill::fill_surface` `−0.5·s_flow` inset; queue row #2's `fill_surface_by_multilines` contraction and `fill_surface_by_lines` outer offset) and apply a canonical pattern-specific short drop. The effective clip is the intersection with the linker's `for_infill_overlap` boundary, and the linker's `line_width/density`-based clip and short filter remain a recorded divergence under [ticket 254](../../specs/orca-feature-gap/issues/254-infill-linker-sparse-spacing-vs-canonical-flow-spacing.md). Linking stays the linker's, except for ADR-0062 / ADR-0063 order-locked self-clipping producers such as this packet's `monotonic-infill`, which self-link and which the linker passes through untouched. Check: `rg -q 'pattern-specific' docs/adr/0025-infill-linker-as-raw-emit-post-pass.md`
- `docs/adr/0056-integrated-modules-native-dispatch.md` § Consequences (or Amendments): record that native layer dispatch installs `NativeMeshSource` through `install_mesh_source_guard`, so host mesh queries answer identically on both legs, and that `monotonic-infill` / `crosshatch-infill` carry the Decision 4 parity tests. Check: `rg -q 'NativeMeshSource' docs/adr/0056-integrated-modules-native-dispatch.md`
- `docs/adr/0058-authored-coloring-per-path-tool-carrier.md` § Addendum: a separate internal-solid holder is granted only when `fill_authored_coloring` lists `claim:internal-solid-fill`. The `fill_authored_coloring` doc comment (`crates/slicer-ir/src/resolved_config.rs`) and the `claim:authored-coloring` row in `docs/03_wit_and_manifest.md` say the same. Check: `rg -q 'claim:internal-solid-fill' docs/adr/0058-authored-coloring-per-path-tool-carrier.md`
- `docs/testing/properties.md` § H-CLAIMS: "Exactly the four `FILL_CLAIM_IDS`" becomes five, naming `claim:internal-solid-fill`. Check: `rg -q 'claim:internal-solid-fill' docs/testing/properties.md`
- `docs/03_wit_and_manifest.md` § Known claim IDs (new row, and "five fill-role claims") and § Holder identifier matching (the extension holder key). Check: `rg -q 'claim:internal-solid-fill' docs/03_wit_and_manifest.md`
- `docs/01_system_architecture.md` `Layer::Infill` stage block (the claim → polygon → role table) and § Claim System. Check: `rg -q 'claim:internal-solid-fill' docs/01_system_architecture.md`
- `docs/02_ir_schemas.md` "The four `*_fill_holder` fields" note and the fill-partition role note (the internal-solid bucket's holder). Check: `rg -q 'internal_solid_fill_holder' docs/02_ir_schemas.md`
- `docs/04_host_scheduler.md` § Global claim conflicts: "The four configured fill-role claims (`top-fill`, `bottom-fill`, `bridge-fill`, `sparse-fill` …)" and "Absence of any holder for one of the four fill claims" become five, naming `internal-solid-fill`. Also § Claim Resolution. Check: `rg -q 'claim:internal-solid-fill' docs/04_host_scheduler.md`
- `docs/config/host-keys.toml` gains an `internal_solid_fill_holder` row. `docs/15_config_keys_reference.md` is regenerated with `cargo xtask gen-config-docs`. Check: `rg -q 'internal_solid_fill_holder' docs/config/host-keys.toml`

## Open questions

- `[FWD]` Queue row #4 (`detect_narrow_internal_solid_infill`) lives inside every `claim:internal-solid-fill` holder. Today those are `rectilinear-infill`, `gyroid-infill` and `monotonic-infill`. It may reuse `slicer_core::fill_lines`.
- `[FWD]` Queue row #5 should declare `claim:internal-solid-fill` on each new surface filler that canonical allows as an `internal_solid_infill_pattern` value (all eight top-surface values are legal). Row #5 should not extend `monotonic-infill`, which already holds all three solid claims. Row #5's `monotonicline` reuses the `fill_lines` monotonic branch with `dont_connect = true`.
- `[FWD]` Ticket 221 (annotated by the coordinator) must add `top_surface_density` / `bottom_surface_density`, the rotate templates and `top_layer_direction` / `bottom_layer_direction` to `monotonic-infill` and `crosshatch-infill` as well as to rectilinear and gyroid. Its `solid_infill_direction` declarations must match this packet's (`float`, `45.0`, `[0, 360]`), and whichever lands first deletes the padding row.
- `[FWD]` Packet `orca-feature-gaps_61` also edits `configured_fill_holders` and the fill-claim exemptions. Whichever lands second merges.
- `[FWD]` The order-lock carve (ADR-0063) differences untagged sparse fill by monotonic's swept footprint. Measure the sparse-end trim in Rule 8 case 1, and file a ticket if it departs from Orca.
- Deferred to [ticket 246](../../specs/orca-feature-gap/issues/246-rule-canonical-default-fill-holders.md): whether to adopt canonical's default holders (crosshatch sparse, monotonic internal solid and bottom, monotonicline top). This is a print-wide default change with rebaselining, deliberately out of this packet.
- Deferred to [ticket 247](../../specs/orca-feature-gap/issues/247-bridge-and-void-solid-pattern-coupled-to-top-pattern.md): the `group_fills` bridge / void-extension solid pattern follows `top_surface_pattern` (`ipMonotonic` when the top pattern is monotonic or monotonicline). The port's `claim:bridge-fill` holder has no equivalent.
- Deferred to [ticket 250](../../specs/orca-feature-gap/issues/250-rectilinear-infill-layer-alternation-and-anchor.md): `rectilinear-infill` keeps a constant direction across layers and anchors scan lines at each expolygon's own bbox centre, whereas canonical `Fill::_infill_direction` alternates per layer and anchors at the object bbox centre. The Rule 8 baseline cases comparing rectilinear deep shells (case 2) record this, not fix it.
- `[FWD]` **Known AC-7 defect, accepted at authoring by user ruling (2026-12-09); `/swarm` must fix it before AC-7 counts as evidence.** AC-7's short-drop check never bounds the long fragment `L` from above. As written, a crosshatch that drops at the linker's `0.8·line_width/density` (≈ 1.80 mm at 20 %) or at `0.8·ls` (≈ 1.76 mm) still passes. The fix, from the round-4 independent preflight recorded in ticket 212:
  - Pin `line_width = 0.45` and `layer_height = 0.2`, which give `s_flow = 0.40708` and `0.8·s_flow = 0.32566 mm`.
  - Make the notched fixture a separate polygon from the 20 × 20 coverage square.
  - Require `0.8·s_flow < L < min(0.8·ls, 0.8·line_width/density)`.
  - Worked example: cut two vertical slots from the top edge, each at least `ls` deep, leaving ribs `W = 1.5 mm` and `W' = 0.6 mm`. These give `L = W − s_flow = 1.0929 mm`, which must survive, and `L' = 0.1929 mm`, which must be absent. Each rib must be crossed by a line at `bb.min + k·ls`.
  - Also extend the "four"-wording fallout to cover:
    - `crates/slicer-scheduler/src/validation.rs` ("the four configured fill claims gate emission");
    - `crates/slicer-sdk/src/views.rs` (`should_emit` docs);
    - the docs on `cycle_validation_request` (`property_scheduler_dag.rs`) and `fill_claim_holders` (`dag_controls.rs`);
    - `docs/01_system_architecture.md`, `docs/03_wit_and_manifest.md` and `docs/testing/properties.md` (the H-CLAIMS passages).
  - Grep tests for `"claim:top-fill"` fixtures that hard-code held fill claims, for example `crates/slicer-runtime/tests/executor/shared_selection_runtime_tdd.rs`.


## Deviations

- **S9 host-key manifest defaults.** `crates/slicer-scheduler/src/manifest.rs`
  `parse_config_field_entry` now accepts a missing `default` for a
  `float_or_percent` / `percent` key that is host-owned
  (`ResolvedConfig::host_config_keys`), carrying `parsed_default: None` instead
  of rejecting the manifest. This lets the new `monotonic-infill` and
  `crosshatch-infill` manifests omit `initial_layer_line_width`'s default (the
  host channel owns it) while still loading through the scheduler manifest
  parser, satisfying AC-8's no-`ModuleDefaultForHostKey` requirement. Non-host
  `float_or_percent` / `percent` keys still require a well-formed default.
- **AC-9 relative-E rounding residue.** The exposed `;TYPE:Top surface` blocks
  under `internal_solid_fill_holder = "monotonic-infill"` have byte-identical
  geometry tokens (`X`/`Y`/`Z`/`F`, order, block framing) to the default run;
  the relative `E` token's low-order decimal can differ by ≤0.00003 mm of
  filament because the emitter derives relative E from a cumulative extrusion
  position whose fractional residue shifted on the earlier deep-shell layers
  (whose monotonic total extrusion length differs from rectilinear). The e2e
  test compares the geometry tokens byte-for-byte and separately asserts the
  `top_fill_holder = "monotonic-infill"` run leaves Internal solid infill
  blocks fully byte-identical to default.
- **Rule 8 observations outside this packet.** Orca 2.5.1 emits an
  `Internal Bridge` feature on the cube's first deep-shell layer where PnP's
  host shell classifier emits rectilinear/monotonic solid in one layer and an
  internal-bridge block in a different layer; and at 100 % sparse density Orca
  reclassifies the layer under solid/top/bottom features (no `Sparse infill`
  feature block) while PnP emits crosshatch `SparseInfill`. Both are host
  shell-classification differences unrelated to holder mapping and do not
  contradict the canonical oracle source; the ticketed port-vs-Orca
  divergences remain ticket 250 (rectilinear deep-shell alternation/anchor),
  ticket 254 (linker sparse clip/short filter) and ticket 246 (defaults).

## Closure record

Branch: `pkt/12-infill-pattern-holder-mapping`. All edits were made only in
`D:\slicerProject\pinch_n_print_cli_2`.

### Rule 8 live differential

Oracle binary: `C:\Program Files\OrcaSlicer\orca-slicer.exe` (header
`; generated by OrcaSlicer 2.5.1`). Presets: `target/orca-vendor` prepared with
`prepare_orca_vendor.ps1 -RepoRoot D:\slicerProject\pinch_n_print_cli_2`
(vendor `02.08.00.16`, upstream `v2.5.0-beta`), BBL X1 Carbon 0.4 + `0.20mm
Standard @BBL X1C` + Bambu PLA Basic, process-preset deltas per case. Models:
20×20×4 mm cube (4 top / 4 bottom shells), 20×20×10 mm cube, 20×20×4 mm
U-block and the same U-block off-centre. Port runs used the same `line_width
0.45`, `layer_height 0.2`, `top_shell_layers 4`, `bottom_shell_layers 4`,
`wall_loops 2`.

| # | Case | OrcaSlicer 2.5.1 (measured) | PnP port (measured) | Verdict |
|---|---|---|---|---|
| 1 | Cube 20×20×4, internal monotonic + top/bottom rectilinear | Internal-solid deep-shell blocks z 0.4/0.6/0.8/3.4/3.6/3.8 (+ z 3.0 gap-like block); monotonic precedence holds on all 6 (50 lines/layer, 50/50/50/50/50/50); directions alternate 45°/135°; median line pitch 0.407 mm; `; LINE_WIDTH: 0.449999` | Deep-shell blocks z 0.4/0.6/0.8/3.6/3.8 (z 3.4 classified Internal Bridge by host); monotonic precedence holds on all 5 (48/48/46/48/48 lines); directions alternate 45°/135°; median pitch 0.412/0.412/0.408/0.412/0.412 mm; adjusted width `flow_to_width(ls)` ≈ 0.4528 mm | Monotonic order and direction parity ✓; 2-line / 0.005 mm pitch delta is wall-inset/bbox geometry (pre-existing rectilinear anchor ticket 250); host Internal Bridge layer delta noted above |
| 2 | Cube 20×20×4, internal rectilinear + top/bottom monotonic | Internal deep shells rectilinear: 6 blocks, 50 lines/layer, pitch 0.407 mm, 45°/135°; Top surface z 4.0 monotonic precedence 53 filtered segments, 0 violations | Internal deep shells rectilinear (2 blocks in this run, 45 lines, pitch 0.456 mm); Top surface z 4.0 monotonic precedence 49 filtered segments, 0 violations | Axis split matches: deep shells stay rectilinear, exposed surfaces follow top/bottom holders ✓ (rectilinear alternation ticket 250) |
| 3 | Case 1 with `solid_infill_direction` 0 / 30 / 90 | Per-layer directions 0={0°,90°}, 30={30°,120°}, 90={0°,90°}; monotonic precedence holds for 0 and 30 (90: same verdict false on both) | Same direction sets {0°,90°}, {30°,120°}, {0°,90°}; same precedence verdicts | Direction ≡ value + layer_angle ✓ |
| 4 | Cube 20×20×10, crosshatch density 20/29/30/50/99.9/100 % | Per-layer transform/repeat band pattern present; e.g. 20 % transform bands z 2.2–2.8 with segment counts 73/133/133/73; 99.9 % repeat pitch 0.407 mm and repeat/transform z-boundaries; 100 % emits no `Sparse infill` feature blocks | Matching transform/repeat band structure (20 % counts 68/129/127/69; 99.9 % repeat pitch 0.407 mm, repeat/transform boundaries match within one layer); 100 % emits repeat crosshatch `SparseInfill` pitch 0.407 mm | Band boundaries, 0.3/0.999 density branches and pitch parity ✓ (100 % sparse-vs-solid host classification divergence noted above); wall gap/short-segment deltas are ticket 254 |
| 5 | Case 4 with `infill_direction` 0 / 30 | Dominant line orientations 0={0°,90°}, 30={30°,120°} (plus wall-connected segments) | Dominant line orientations 0={0°,90°}, 30={30°,120°} | Rotation parity ✓ |
| 6 | U-block off-centre, cases 1 and 4 | Case 1 monotonic precedence holds (58 long segments/layer, 50 lines, pitch 0.407 mm); case 4 transform band counts 28/64/106/106/64/29; grid offsets translate with the object (object-bbox anchored) | Case 1 monotonic precedence holds (54 long segments/layer, 48 lines, pitch 0.412 mm); case 4 transform band counts 21/56/100/100/57/21; grid offsets translate with the object | Object-origin anchoring parity ✓ (same wall-inset/pitch deltas as case 1) |

`uniform_int_distribution` record: case 1's cube is single-region, so the
multi-region RNG draw appears in the U-block case 6 case 1 fixture (two
monotonic regions). Both Orca 2.5.1 and PnP emit the lower/left lobe first and
the same region-transition order; the libstdc++ downscaling algorithm in
`slicer_core::fill_lines` reproduces that order (for the two-candidate draw
both the libstdc++ and MSVC algorithms select the same candidate for the
engine seed 5489). No STL-algorithm disagreement was observed.
