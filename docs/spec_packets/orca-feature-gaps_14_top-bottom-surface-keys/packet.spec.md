---
packet: orca-feature-gaps_14_top-bottom-surface-keys
status: implemented
---

# Six surface fillers, holder-only, plus crosshatch corner smoothing

## Goal

Ship six solid-surface holder modules: `monotonicline-infill`, `alignedrectilinear-infill`, `concentric-infill`, `hilbert-curve-infill`, `archimedean-chords-infill` and `octagram-spiral-infill`. Each holds `claim:top-fill`, `claim:bottom-fill` and `claim:internal-solid-fill`, and each is selected holder-only per ADR-0076. Make `center_of_surface_pattern` live on the three plane-path holders, `seam_gap` live on `concentric-infill`, and `sparse_infill_smooth_factor` live on packet 12's `crosshatch-infill`. Give the five fillers that compute a fill angle the `align_infill_direction_to_model` / `model_rotation_deg` reader tables, so every surface filler with an angle honours canonical's model alignment.

## Why

Ticket 212 re-authors this legacy draft as the `_14(b)` part of the 158 split. The `_14(a)` part, `top_surface_density` / `bottom_surface_density`, is direct implementation in [ticket 221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md). The legacy draft mapped `top_surface_pattern` / `bottom_surface_pattern` values onto holders inside `resolve_global_config`, which no longer exists, and validated them against a reject list. Its AC-1/2/3/N3 asserted that mapping. Ticket 158 row 14 and ADR-0076 forbid all of it, so this packet keeps none of it. The legacy draft also planned to extend packet 12's `monotonic-infill` with `claim:bottom-fill`, but packet 12 already ships it holding all three solid claims.

Canonical `top_surface_pattern` (`PrintConfig.cpp` `PrintConfigDef::init_fff_params`) offers nine values today: `monotonic`, `monotonicline`, `rectilinear`, `alignedrectilinear`, `concentric`, `spiralinset`, `hilbertcurve`, `archimedeanchords` and `octagramspiral`. `bottom_surface_pattern` and `internal_solid_infill_pattern` copy that list. The tree holds `rectilinear-infill`, and packet 12 adds `monotonic-infill`. The legacy six are the remaining values, minus `spiralinset`. Canonical added Spiral Inset after the legacy list was written (`FillSpiralInset.cpp`), so it goes to its own ticket rather than into this already-large packet ([ticket 258](../../specs/orca-feature-gap/issues/258-spiral-inset-surface-holder.md)).

The three keys ticket 165 folded into ticket 212 live or die by the same fillers:

- **`center_of_surface_pattern`.** It picks the origin of the plane-path fills on exposed surfaces.
- **`sparse_infill_smooth_factor`.** Canonical applies it only to sparse fill (`group_fills` sets `params.smooth_factor` only in the `erInternalInfill` branch), and only for the patterns in `is_smoothable_infill_pattern` (`PrintConfig.hpp`). Of the holders this packet touches, only packet 12's `crosshatch-infill` is a sparse holder. The plane-path fillers here hold no sparse claim, so smoothing for them is out of scope.
- **`separated_infills`.** It needs a per-object 3D connected-body pass that the tree lacks. It is left out (see Scope).

## Scope

- In:
  - Six new `Layer::Infill` modules, each holding the three solid claims. Each emits only into the polygons of the roles it holds, gated on `should_emit(role)` with the emitted role (packet 12's convention).
  - Three new ungated kernels in `slicer-core` (porting header per `docs/ORCASLICER_ATTRIBUTION.md`):
    - `slicer_core::corner_smoothing`, ported from `Fill/FillCornerSmoothing.{hpp,cpp}`;
    - `slicer_core::plane_path`, ported from `Fill/FillPlanePath.{hpp,cpp}`;
    - `slicer_core::shortest_path::chain_points(points: &[Point2], start_near: Option<Point2>) -> Vec<usize>`, ported from `ShortestPath.cpp` `chain_points` and its `chain_segments_greedy`. This is packet 64's signature (`orca-feature-gaps_64_narrow-internal-solid-concentric`). Whichever of packets 14 and 64 lands first creates it, and the other consumes it unchanged.
  - Consumed shared helpers, created by whichever of packets 14 and 64 lands first and consumed unchanged by the other:
    - `slicer_core::variable_width::thick_polyline_to_extrusion_paths_2`, packet 64's port of `VariableWidth.cpp`;
    - `slicer_core::variable_width::clip_end(thick: &mut ThickPolyline, distance_mm: f64)`, the port of canonical `Polyline::clip_end` applied to the per-point-width `ThickPolyline` (`crates/slicer-ir/src/slice_ir.rs`). The distance argument is **millimetres**: canonical passes `loop_clipping = scale_(seam_gap)` in canonical 1 nm units, the port passes the resolved `seam_gap` in mm, and the function converts that to the port units `ThickPolyline` stores internally. No caller passes port units or canonical nanometres. It lives beside `thick_polyline_to_extrusion_paths_2` because both are the port's per-point-width primitives, and packet 64 consumes it unchanged under the same `distance_mm` name;
    - `slicer_core::variable_width::to_thick_polyline(line: &ExtrusionLine) -> ThickPolyline`, the port of canonical `Arachne::to_thick_polyline` (`Arachne/utils/ExtrusionLine.hpp`), shared with packet 64 on the same rule;
    - the shared concentric Arachne parameter builder described in § Per-module notes.
  - Keys: `center_of_surface_pattern` (three plane-path holders), `seam_gap` (`concentric-infill`), `sparse_infill_smooth_factor` (`crosshatch-infill`), `solid_infill_direction`, declared on five of the six new modules exactly as packet 12 declares it; and the `align_infill_direction_to_model` / `model_rotation_deg` **reader tables** (no module `default`, S9) on those same five modules.
  - `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`): delete the `("seam_gap", "10%")` row, and the `("solid_infill_direction", "45")` row if packet 12 or ticket 221 has not already deleted it (S4).
  - Registration (ADR-0056), integrated parity tests, docs, and the guest rebuild.
- Out:
  - `top_surface_density` / `bottom_surface_density`. These are ticket 221. See Design notes § Density for the coordination.
  - Declaring `top_surface_pattern`, `bottom_surface_pattern` or `internal_solid_infill_pattern`, a value→holder mapping, or a reject list (ADR-0076). Their existing padding rows stay. The registry declares none of them, so S4's disjointness canary is unaffected.
  - Changing any default holder. Canonical defaults to `monotonicline` on top: [ticket 246](../../specs/orca-feature-gap/issues/246-rule-canonical-default-fill-holders.md).
  - Canonical `group_fills` coupling of bridges, and of the void-extension solid fill, to `top_surface_pattern` (`ipMonotonic` when the top pattern is `monotonicline`): [ticket 247](../../specs/orca-feature-gap/issues/247-bridge-and-void-solid-pattern-coupled-to-top-pattern.md).
  - `spiralinset` as a surface holder: [ticket 258](../../specs/orca-feature-gap/issues/258-spiral-inset-surface-holder.md).
  - `separated_infills`, and `center_of_surface_pattern = each_model` on objects made of more than one connected body. Both need canonical `PrintObject::prepare_infill`'s connected-body pass (`lslices_separated_component_bboxes`), which the tree lacks: [ticket 259](../../specs/orca-feature-gap/issues/259-connected-body-prepass-for-separated-infills.md).
  - The sparse role on the fillers canonical also allows as `sparse_infill_pattern` (`alignedrectilinear`, `concentric`, `hilbertcurve`, `archimedeanchords`, `octagramspiral`), and `sparse_infill_smooth_factor` on the other smoothable sparse patterns. Of those, `lightning-infill` exists today; Hilbert, Octagram, Concentric, Honeycomb and 3D Honeycomb arrive as sparse holders later. [Ticket 260](../../specs/orca-feature-gap/issues/260-sparse-role-holders-for-surface-fillers-and-smoothing.md).
  - `top_surface_fill_order`, `bottom_surface_fill_order` and `calib_flowrate_topinfill_special_order`, together with the host order-lock widening: queue row #6, `orca-feature-gaps_21_top-fill-order-and-calibration-order`. This packet ships only the `Default` order those keys select.
  - Concentric's polyline branch (`FillConcentric::_fill_surface_single`, `Polylines` overload). Canonical runs it only below 100 % density, and nothing in this packet can set a density below 100 % (see § Density).

## Depends on

- `orca-feature-gaps_12_infill-pattern-holder-mapping` (draft): `claim:internal-solid-fill` and `FillHolders.internal_solid`; `internal_solid_fill_holder`; `slicer_core::fill_lines::{fill_surface_by_lines, LinesParams, LinesOutput}`; the `solid_infill_direction` declaration; `crosshatch-infill`; `install_mesh_source_guard` / `NativeMeshSource`, so `object_bounds` answers natively; and the ADR-0025 amendment allowing pattern-specific clips and order-locked self-linking producers. Implementation waits for packet 12 to be `implemented`.
- `orca-feature-gaps_21_top-fill-order-and-calibration-order` Steps 1–2 (draft; the host order-lock widening). This packet emits order locks into `InfillRegion::solid_infill`, and the host neither remaps nor validates that vector today: `remap_infill_order_locks_from`, `next_global_infill_tag` and `validate_infill_order_locks` in `crates/slicer-runtime/src/layer_executor.rs` walk `sparse_infill` only. Until those steps land, local tags from two `Layer::Infill` modules in the same region can collide, and two adjacent blocks then coalesce in `coalesce_locked_candidates` (`modules/core-modules/path-optimization-default/src/lib.rs`). Packet 21 Steps 1–2 touch nothing this packet creates, and they should land first. This packet's module-level ACs do not need them. AC-14 (e2e) does.
- `orca-feature-gaps_11_infill-angle-and-multiline-keys` (draft): its `HOST_RUNTIME_KEYS` rows `align_infill_direction_to_model` and `model_rotation_deg`, its per-region readers, and `ResolvedConfig::align_infill_direction_to_model` / `ResolvedConfig::model_rotation_deg` (`crates/slicer-ir/src/resolved_config.rs`). This packet declares only reader tables and adds the angle term; AC-15 needs packet 11's host rows to author either key, so its Steps 1–4 land first. Packet 11's `fill_multiline` steps are independent of this packet. It is adding **five** surface fillers (exempting `concentric-infill`) to its reader list concurrently; neither packet edits the other's spec.
- `orca-feature-gaps_64_narrow-internal-solid-concentric` (draft; sibling, no ordering constraint). It shares six things with this packet: `slicer_core::shortest_path::chain_points`, `slicer_core::variable_width::{thick_polyline_to_extrusion_paths_2, clip_end, to_thick_polyline}`, the `seam_gap` declaration and padding-row deletion, and the concentric Arachne parameter builder `slicer_sdk::concentric_internal::concentric_arachne_params`. The rule for each is create-if-absent, else consume unchanged: whichever packet lands first creates it, the other calls it without altering its signature, field set or arithmetic, and **neither packet owns it**. `clip_end`'s second parameter is `distance_mm` in both packets. Do not edit packet 64's spec.

## Design notes

### Keys

| Key | Owner(s) | Decision point | Canonical consumer |
|---|---|---|---|
| `center_of_surface_pattern` (new; `enum`, values `each_surface` / `each_model` / `each_assembly`, default `each_surface`) | `hilbert-curve-infill`, `archimedean-chords-infill`, `octagram-spiral-infill` | Chooses the plane-path bounding box (and so the origin) for exposed top and bottom paths. | `FillPlanePath::_fill_surface_single`; `Layer::make_fills` copies it into `FillParams` only for `erTopSolidInfill` / `erBottomSurface`; `infill_bounding_box` (`Fill/Fill.cpp`) |
| `seam_gap` (new; `float_or_percent`, `base_key = "nozzle_diameter"`, default `"10%"`, `min = 0`, no `max`, `denied_scopes = ["tool"]`; byte-identical to packet 64's table, which pins the same `min = 0` and `denied_scopes = ["tool"]` — see Open questions) | `concentric-infill` | `clip_end` length of every concentric path. | `Layer::make_fills` `f->loop_clipping = scale_(seam_gap.get_abs_value(nozzle))`; `FillConcentric::_fill_surface_single` `clip_end(loop_clipping)`, ported as `slicer_core::variable_width::clip_end` |
| `sparse_infill_smooth_factor` (new; `percent`, default `"0%"`, `min = 0`, `max = 100`) | `crosshatch-infill` (packet 12) | Corner rounding of the crosshatch pattern before the clip. Read with `ConfigView::require_abs_value("sparse_infill_smooth_factor", 100.0)` — `require_float` fails on a `ConfigValue::Percent`, because `ConfigView::get_float` returns `None` for it (`crates/slicer-ir/src/slice_ir.rs`) — then `0.01·value`. | `group_fills` (`params.smooth_factor = 0.01·value` when `is_smoothable_infill_pattern`); `FillCrossHatch::_fill_surface_single` `smooth_polylines_corners` |
| `solid_infill_direction` (declaration copied from packet 12: `float`, `45.0`, `[0, 360]`) | the five new modules other than `concentric-infill` | Base angle of every solid path. | `group_fills` non-sparse branch → `calculate_infill_rotation_angle` |
| `align_infill_direction_to_model` (host-declared; reader table `bool`, **no `default`** (S9), `group = "Infill"`) | the five new modules other than `concentric-infill` | Adds `model_rotation_deg` to the resolved fill angle, last, after the base direction and before `_layer_angle` alternation. | `Layer::make_fills`: `params.angle += align_offset` with `align_offset = atan2(m(1,0), m(0,0))`, assigned outside the sparse/solid branch |
| `model_rotation_deg` (host-declared; reader table `float`, **no `default`**, `group = "Infill"`) | the same five | `0` means no rotation. | `Layer::make_fills` `PrintObject::trafo()` |

`concentric-infill` declares none of the last two. Canonical `FillConcentric::_fill_surface_single` receives `direction` but never reads it, so an alignment term would be dead code there; that is why the exemption exists and why AC-15 covers five modules, not six.

Read-only base keys, with tables copied exactly from their existing declarers so the registry reports no `TypeDisagreement`:

- `line_width`: a host key, so its tables omit `default` (S9).
- `top_surface_line_width`, `internal_solid_infill_line_width` and `initial_layer_line_width`: copy rectilinear's tables.
- `nozzle_diameter`: copy `wave-overhangs.toml`'s table, and omit `default` if it has become a host key.
- `resolution`: on the plane-path modules and `crosshatch-infill`. Copy `classic-perimeters.toml`'s table, and apply canonical's 0.001 mm floor as `ResolvedConfig::resolution` documents (`crates/slicer-ir/src/resolved_config.rs`).

No module may hardcode the nozzle (ticket 239). Width resolution follows packet 12's `monotonic-infill`:

- the exposed top uses `top_surface_line_width`;
- the exposed bottom and internal solid use `internal_solid_infill_line_width`, because canonical `group_fills` uses `frSolidInfill` for every non-top solid;
- layer 0 uses `initial_layer_line_width`;
- all of these go through `slicer_core::flow::resolve_role_width`.

Percent-typed widths and `seam_gap` arrive absolute after `slicer_config::expand_automatic_values`.

Rule 3 (dead-in-canonical) was checked per key against `src/libslic3r/` at oracle HEAD `3e1daccd`. All six keys are live: five are read by canonical `Layer::make_fills` / `group_fills` at the consumers named above, and `model_rotation_deg` is PnP-invented — the host-published operand that canonical reads from `PrintObject::trafo()` instead of from a config key (packet 11).

**CONFIG_BLOCK.** Five of the six keys are Orca-known, so none of them joins `ORCA_CONFIG_REJECTED_KEYS`. **Orca-known means declared in canonical `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); that source is the only oracle.** `docs/ORCA_CONFIG_REFERENCE.md` is a dated upstream snapshot (generated 2026-05-19), not a rejection signal: it has no row for `center_of_surface_pattern` or `sparse_infill_smooth_factor`, and canonical declares both. Absence from the snapshot is evidence that the snapshot lags, never evidence that OrcaSlicer's loader rejects the key. Step 2 therefore re-derives every key against the canonical definition, not against the snapshot. The two `serialize` unit tests that read the snapshot (`config_block_padding_rows_name_orca_loadable_keys`, `orca_config_rejected_keys_are_absent_from_the_reference`, `crates/slicer-gcode/src/serialize.rs`) judge `ORCA_CONFIG_PADDING` rows and the entries of `ORCA_CONFIG_REJECTED_KEYS`; a registry declaration of a canonical key never passes through either gate, so it cannot be "classified as rejected" by them. `model_rotation_deg` is the exception and is none of this: it is PnP-invented, host-published, and marked `omit_from_config_block = true` by packet 11, so it never reaches the block and never reaches the rejected set. `seam_gap` has a padding twin. Packet 64 declares `seam_gap` too, on its three internal-solid holders. Whichever of packets 14 and 64 lands first declares the key and deletes the `("seam_gap", "10%")` row; the other adds an identical table, asserts there is no `TypeDisagreement` (AC-1), and finds the row already gone. A percent value reaching the module (`FloatOrPercent { is_percent: true }`, `Percent` or a percent `String`) is a fatal `ModuleError` naming `seam_gap`, as packet 64 D5 specifies. A value `≤ 0` clips nothing. The `min = 0` bound is canonical's (`coFloatOrPercent`'s `def->min = 0`); packet 64 pins the same bound concurrently, so both tables are byte-identical. `solid_infill_direction` has a padding row, deleted by whichever of packet 12, ticket 221 or this packet lands first. The two alignment keys have no padding row and are host-declared, so their module tables carry no `default` (S9).

### Density (coordination with ticket 221)

This packet declares neither density key. Every module computes its spacing from a per-role density fraction obtained in one place, the module-local function `surface_density(role) -> f64`. It returns `1.0` for every role, which is canonical's value at the default `top_surface_density = bottom_surface_density = 100` and canonical's fixed `100.f` for `stInternalSolid`. Ticket 221 then needs only to add a key read inside that function.

Ticket 221's annotation must name the six modules, and it must also add:

- the top-surface `density <= 0` skip;
- the plane-path `density > 0.5` chain/connect split in `FillPlanePath::_fill_surface_single`;
- concentric's polyline branch, which canonical takes below 100 % (`params.density > 0.9999f` selects Arachne).

If ticket 221 lands first, this packet's Step 2 adds those reads to the six modules, with declarations copied exactly from ticket 221's, and an AC per module at a non-default density. Re-derive ticket 221's status at Step 2.

### `slicer_core::corner_smoothing` (ungated)

This is a port of `CornerSmoother` with its methods `enabled`, `push`, `flush`, `round_corner`, `is_on_straight_run` and `curve_coefficients`, plus `flatten_bezier`, `subdivide_bezier`, `is_bezier_flat`, `sanitize_smooth_factor`, `smooth_polyline_corners`, `smooth_polylines_corners` and `smooth_polygons_corners` (`Fill/FillCornerSmoothing.{hpp,cpp}`). It is not verbatim in one respect: canonical's `CornerFilter` parameter (`using CornerFilter = std::function<bool(const Vec2d &from, const Vec2d &to)>`, a veto on a corner's replacement curve) is omitted from the port, because no caller in this packet passes one and neither does `crosshatch-infill`; `round_corner` therefore replaces every corner it decides is roundable. Everything else is canonical's.

All arithmetic is `f64` in the caller's coordinate units, and output points round with `floor(x + 0.5)` onto the caller's integer grid. The arithmetic, written out:

- `ratio = 0.5·clamp(factor, 0, 1)`. A NaN or infinite factor counts as 0, and factor 0 is the identity (`sanitize_smooth_factor`, `CornerSmoother::enabled`).
- For a corner with unit legs `in` and `out` and leg lengths `Lin` and `Lout`:
  - the corner stays sharp when `|in × out| < EPSILON` (collinear) or `in·out < −0.9` (a hairpin);
  - otherwise `d = ratio·min(Lin, Lout)`, capped at `max_corner_distance` when that is greater than 0;
  - the replacement starts at `corner − d·in` and ends at `corner + d·out`.
- The curve is the quintic Bézier with control points `(−d,0), (−0.7d,0), (−0.4d,0), (0,0.4d), (0,0.7d), (0,d)` in the `(in, out)` basis. It is flattened by uniform de Casteljau halving (depth ≥ 1, depth < 16) until every sub-curve's control points lie within `tolerance` of its chord.
  - The deviation actually used is `tolerance` when it is finite and greater than 0, and `EPSILON` otherwise (`curve_coefficients`' `deviation`): an invalid tolerance widens the flattening criterion to canonical's `EPSILON` rather than disabling smoothing, so the port must keep that fallback instead of rejecting a non-positive or non-finite tolerance.
- A vertex that merely continues a straight leg (`in·out > 0` and `|cross| < EPSILON`) is absorbed.
- Polylines keep both ends. Polygons treat every vertex as a corner.
- `EPSILON` is canonical's `libslic3r.h` `EPSILON` (1e-4) in caller units. Callers running at the 1 nm scale (`crosshatch-infill`) keep canonical's units, so the constant needs no conversion.

### `slicer_core::plane_path` (ungated)

This ports `FillPlanePath::_fill_surface_single` (except its ordering branches), `InfillPolylineOutput`, `generate_archimedean_chords`, `hilbert_n_to_xy`, `generate_hilbert_curve` and `generate_octagram_spiral`. `InfillPolylineClipper` is **not** ported: it exists only for canonical's `align == true` branch, which is the sparse role, and no role this packet emits takes it (sparse-role plane-path holders are [ticket 260](../../specs/orca-feature-gap/issues/260-sparse-role-holders-for-surface-fillers-and-smoothing.md)); queue row #6's ordering work does not need it either. Corner smoothing is not wired into these generators: smoothing there applies only to the sparse role, which is out of scope. Generation and the output snapping `floor(x·scale_out + 0.5)` run at canonical 1 nm scale (`i64`/`f64`), because they are defined on the nanometre grid. The generated source polyline is then converted to port units (÷100, rounded) once, and the clip runs in port units on that converted polyline. Fragment interior vertices are therefore exact copies of converted source vertices, which queue row #6's `restore_source_path_order` relies on.

- **Frame.** The kernel works in canonical's object-local frame: the origin is the object's XY bbox centre, taken from `slicer_sdk::host::object_bounds` exactly as packet 12's modules take it.
  - `direction = deg2rad(solid_infill_direction) + align_offset + π/2`, where `align_offset = deg2rad(model_rotation_deg)` when `align_infill_direction_to_model` is set and `0` otherwise. Plane-path `_layer_angle` is 0, so nothing alternates (`Fill::_infill_direction`); canonical adds `align_offset` to `params.angle` before `_infill_direction` runs, so the term lands here, inside the rotation, not on the emitted points.
  - The inset expolygon is rotated by `−direction` about that origin.
  - The object bbox is `[−sx/2, sx/2] × [−sy/2, sy/2]`, as in canonical `PrintObject::bounding_box`.
- **Inset.** Canonical `Fill::fill_surface` first runs `offset_ex(surface, −0.5·spacing)` (`overlap = 0`). The rest runs per inset expolygon.
- **Bounding box selection.** Canonical sets `align = (params.extrusion_role == erInternalInfill)` (`FillPlanePath::_fill_surface_single`). `erInternalInfill` is the **sparse** role; internal solid is `erSolidInfill` (`ExtrusionEntity.hpp`; `group_fills` assigns `erSolidInfill` on the `surface.is_solid()` non-top, non-bottom arm). The holders here emit no sparse paths, so `align` is **false** for every role this packet fills (top solid, bottom surface, internal solid) and no object-bbox generation box or `InfillPolylineClipper` ever runs. `Layer::make_fills` then copies `center_of_surface_pattern` into `FillParams` only for `erTopSolidInfill` / `erBottomSurface`, so an internal-solid surface keeps `FillParams`' default `CenterOfSurfacePattern::Each_Surface` (`FillBase.hpp`) whatever the authored value is. Internal solid therefore selects the **same snug box as the `each_surface` case**, with `intersection_pl` as its only clip.

  | Case | Generation box | Clip |
  |---|---|---|
  | `center_of_surface_pattern = each_surface`, **and every internal-solid polygon** (`erSolidInfill` never sets `align`, and `FillParams` keeps the `Each_Surface` default for it) | snug: `get_extents(rotated inset).inflated(SCALED_EPSILON)`, then `.offset(scale_(spacing))` (multiline 1) | `intersection_pl` against the inset expolygon |
  | `each_model` (single body) | the object bbox rotated by `−direction` (`BoundingBox::rotated`: the bbox of the four rotated corners) | `intersection_pl` |
  | `each_assembly` | `extended_object_bounding_box()`: the object bbox merged with its xy-swapped corners `(min.y, min.x)` and `(max.y, max.x)`, then `scaled(√2)` about the origin, and **not** rotated | `intersection_pl` |

  `SCALED_EPSILON` is 100 nm canonical, which is 1 port unit. `infill_bounding_box` (`Fill/Fill.cpp`) re-centres the `each_model` box per body only for Archimedean and Octagram, and only when `lslices_separated_component_bboxes` is populated. That needs the connected-body pass, so for this packet `each_model` uses the whole-object bbox. That is exact for single-body objects and is a ticketed divergence for multi-body ones.
- **Shift.** Centred generators (Archimedean, Octagram) use `shift = bbox.center()`; Hilbert uses `shift = bbox.min`. The polygon and the bbox are translated by `−shift`.
- **Lattice.**
  - `d = scale_(spacing)·1/density` (`spacing` is the flow spacing `line_width_to_spacing(width, layer_height)`; `density = surface_density(role)`).
  - `min_x = ceil(bbox.min.x/d)`, and likewise for `min_y`, `max_x` and `max_y`.
  - `resolution' = scale_(resolution)/d`.
- **Generators.**
  - Archimedean: `r = 1 + θ/(2π)`, starting `(0,0), (1,0)`, then `θ += 2·acos(1 − resolution'/r)` while `r < rmax = √(max_x² + max_y²)·√2 + 1.5`.
  - Hilbert: `n = 0 .. sz² − 1` over the smallest power-of-two square `sz ≥ max(max_x + 1 − min_x, max_y + 1 − min_y)` (starting at 2), offset by `(min_x, min_y)`.
  - Octagram: 16 points per ring, with `r` stepping by `√2`, `rx = r/√2` and `r2 = r + rx`, and the ring's last point `(r2 + √2, −rx)`.
  - Every generated point is multiplied by `d` and snapped.
- **Clip.** Every case runs `intersection_pl` against the translated inset expolygon (`slicer_core::polygon_ops::clip_polylines`, port units), and that is the only clip: with `align` false for every role this packet fills, the generator writes through the plain `InfillPolylineOutput` (`InfillPolylineClipper` is unused and the kernel does not need it). The source polyline is clipped only when it has at least 2 points. Step 1's tests assert that `clip_polylines` preserves unclipped input vertices exactly. If it does not, stop: row #6's source-order matching depends on it.
- **Ordering (Default only).** Canonical runs `chain_polylines` at density > 0.5, and its collection is sortable (`no_sort() == false`), so the G-code planner re-chains and may reverse it. See § Linking and locks for how the port expresses this.
- **Back-transform.** Translate by `+shift`, rotate by `+direction`, and translate back from the object frame.

Exported shape:

```rust
pub enum CenterOfSurface { EachSurface, EachModel, EachAssembly }
pub enum PlanePathKind { ArchimedeanChords, HilbertCurve, OctagramSpiral }
#[derive(Debug, Clone, Copy, Default)] // Default: test literals use `..PlanePathParams::default()`
pub struct PlanePathParams {
    pub spacing_mm: f64, pub density: f64, pub direction_rad: f64,
    pub resolution_mm: f64, pub object_half_extent_nm: (i64, i64),
    pub center: CenterOfSurface,
}
pub struct PlanePathOutput { pub fragments: Vec<Vec<Point2>> } // object-local frame, port units
pub fn fill_plane_path(kind: PlanePathKind, inset: &ExPolygon, params: &PlanePathParams) -> PlanePathOutput;
```

The module, not the kernel, translates between the world frame and the object-local frame, and the module — not the kernel — decides which `CenterOfSurface` each polygon gets: it reads `center_of_surface_pattern` for the exposed top and bottom polygons only, and passes `EachSurface` for every internal-solid polygon. There is no per-role flag in `PlanePathParams`. `CenterOfSurface` defaults to `EachSurface` and `PlanePathKind` to `ArchimedeanChords` (`#[default]`). Queue row #6 adds a `source` field and the ordering branches.

### `slicer_core::shortest_path::chain_points` (ungated; shared with packet 64)

`pub fn chain_points(points: &[Point2], start_near: Option<Point2>) -> Vec<usize>` ports canonical `chain_points` (`ShortestPath.cpp`) and the `chain_segments_greedy` template it instantiates. This packet always passes `None`. Whichever of packets 14 and 64 lands first creates it, and the other consumes it unchanged. `concentric-infill` uses it to reproduce `reorder_by_shortest_traverse` (`ShortestPath.hpp`), which chains the loops by their first points. Queue row #6 adds `chain_polylines` beside it.

### Linking and locks (ADR-0025, ADR-0062, ADR-0063)

The infill linker connects every unlocked path of every role (`process_bucket_role`, `modules/core-modules/infill-linker/src/orchestrate.rs`). Only order-locked paths pass through it unchanged, and they carve their swept footprint out of untagged fill in the same region. Five of the six fillers below are never connected along the boundary on a 100 % surface — only `alignedrectilinear-infill` is — so those five must bypass the linker:

| Module | Canonical connection at 100 % | Canonical `no_sort` | Port |
|---|---|---|---|
| `monotonicline-infill` | none: `dont_connect()` because `anchor_length_max = 0` (`FillMonotonicLines::fill_surface`) | `true` | Self-linked by the `fill_lines` monotonic branch with `dont_connect = true`. One order-lock tag per inset expolygon, with paths in kernel order. |
| `alignedrectilinear-infill` | connected zig-zag (`fill_surface_by_lines` non-monotonic) | `false` | Raw unlinked 2-point segments, `order_lock: None`. The linker connects them, the ADR-0025 status quo shared with `rectilinear-infill`. |
| `concentric-infill` | none (loops) | `true` (`FillConcentric::no_sort`) | One tag per inset expolygon, in canonical `Default` order. |
| the three plane-path fillers | none (`chain_polylines` at density > 0.5) | `false` | One tag **per fragment**. The linker passes each fragment through, and the optimizer may reorder the single-path blocks. |

The plane-path choice is a recorded divergence. A single-path lock forbids reversal, whereas canonical's planner may reverse a sortable fragment. No in-tree mechanism lets a path bypass the linker and still be reversible ([ticket 261](../../specs/orca-feature-gap/issues/261-reversible-infill-linker-bypass.md)). Rule 8 case 7 measures how often canonical actually reverses one.

**Self-clipping (ADR-0063).** Each locked producer guarantees that its swept footprint lies inside the role polygon it was given:

- plane-path fragments are clipped to the `−0.5·spacing` inset;
- monotonicline lines are the `fill_lines` monotonic output; their legs terminate on the same outer offset (`−0.05·spacing`) and never past it;
- concentric Arachne beads fill the surface polygon, `offset(inset, +spacing/2)`.

AC-6, AC-8 and AC-9 assert containment of the swept footprint, not merely of the vertices.

### Per-module notes

- **`monotonicline-infill`.**
  - `angle = deg2rad(solid_infill_direction) + align_offset + layer_angle(layer_index)`, where `layer_angle(id) = (id & 1) ? π/2 : 0` and `align_offset` is the AC-15 term. `FillMonotonicLines` inherits `FillBase::_layer_angle` (`FillRectilinear` declares no override, so the alternation is `FillBase.hpp`'s `(idx & 1) ? π/2 : 0`), and canonical adds `align_offset` to `params.angle` before `_infill_direction` adds the alternation, so `align_offset` sits before `layer_angle`.
  - Call `fill_surface_by_lines` with `monotonic = true`, `dont_connect = true`, `dont_adjust = false` and density `surface_density(role)`.
  - The kernel emits each scan line as its own polyline, in monotonic precedence. Width is `flow_to_width(adjusted_spacing, h)` (`Fill::fill_surface_extrusion` `flow.with_spacing`).
- **`alignedrectilinear-infill`.** No new kernel: it calls packet 12's `slicer_core::fill_lines::fill_surface_by_lines` with `monotonic = false`, `dont_connect = true`, `dont_adjust = false` and density `surface_density(role)`, and emits the returned raw segments unlinked (`order_lock: None`).
  - `angle = deg2rad(solid_infill_direction) + align_offset` on every layer: `FillAlignedRectilinear::_layer_angle` returns 0.
  - **Span: the outer offset, `−0.05·spacing` — the same span packet 12's non-monotonic output uses, and NOT the inner offset.** `FillRectilinear::fill_surface` overrides `Fill::fill_surface`, so the `−0.5·spacing` inset of `Fill::fill_surface` never runs for this pattern. `fill_surface_by_lines` then builds `ExPolygonWithOffset(surface->expolygon, −rotate, overlap − (0.5 − 0.45)·spacing, overlap − 0.5·spacing)` with `overlap = 0`: an outer boundary at `−0.05·spacing` and an inner one at `−0.5·spacing`, and `slice_region_by_vertical_lines` classifies its intersections as `OUTER_LOW` / `OUTER_HIGH` / `INNER_LOW` / `INNER_HIGH`. Canonical's non-monotonic branch stops every leg on the outer contour — `traverse_graph_generate_polylines` ends each polyline with "take the rest of the line up to the outer contour" and asserts the terminal intersection is outer — and the multiline branch's `make_fill_lines` likewise emits `OUTER_LOW → OUTER_HIGH` only. Emitting the inner span would shorten every leg by `0.45·spacing` per side, which is the overlap `INFILL_OVERLAP_OVER_SPACING` exists to provide.
  - What differs from packet 12's sparse use of the same function is line **placement**, not span: density `1.0` makes `params.full_infill()` true, which selects `_adjust_solid_spacing` (`dont_adjust = false`) and `x0 = bounding_box_src.min.x + (line_spacing + SCALED_EPSILON)/2` on the rotated source-polygon bbox, and **skips** the `align_to_grid(bounding_box.min, …, refpt)` merge that anchors the sparse path to the object-bbox centre. Both roles' effective clip is the linker's `ExPolygonWithOffset::for_infill_overlap` at `(infill_overlap − 0.5)·spacing_mm` (`modules/core-modules/infill-linker/src/offset.rs`), intersected with the emitted span; at the default `infill_overlap = 0.45` that is a wider boundary than the module's, so the linker does not shorten it. The residual `line_width/density`-vs-flow-spacing divergence is unchanged and stays with packet 12's ADR-0025 amendment and [ticket 254](../../specs/orca-feature-gap/issues/254-infill-linker-sparse-spacing-vs-canonical-flow-spacing.md).
- **`concentric-infill`.** Ports the Arachne branch of `FillConcentric::_fill_surface_single` (`ThickPolylines` overload); canonical `Layer::make_fills` sets `use_arachne` for `ipConcentric`.
  - The input is `offset(inset, +min_spacing/2)` with `loops_count = max(bbox.x, bbox.y)/min_spacing + 1` (integer division), measured on the inset contour bbox.
  - **Shared Arachne parameters with packet 64.** Packet 64's `slicer_sdk::concentric_internal::fill_concentric_internal` ports `FillConcentricInternal::fill_surface_extrusion`, and its D4 table maps `WallToolPathsParams` onto `ArachneParams`. In canonical both fills construct `WallToolPaths(polygons, min_spacing, min_spacing, loops_count, 0, layer_height, input_params)`. They set the same `input_params` fields, with exactly one difference:

    | Field | `FillConcentric` (this packet) | `FillConcentricInternal` (packet 64) |
    |---|---|---|
    | `wall_transition_length` | `1.0·nozzle` | `0.4` mm |

    `min_bead_width = 0.85·d`, `min_feature_size = 0.25·d`, `wall_transition_angle` = 10° in radians (`10.0_f64.to_radians()`; canonical `WallToolPathsParams::wall_transition_angle` is degrees, converted by `deg2rad` at use in `WallToolPaths.cpp`), `wall_transition_filter_deviation = 0.25·d`, `wall_distribution_count = 1`, and every `WallToolPathsParams` default (`fill_outline_gaps` → `print_thin_walls = true`, and the `meshfix_*` values) are identical. So the two calls share one builder:

    `pub fn concentric_arachne_params(min_spacing_mm: f64, nozzle_mm: f64, layer_height_mm: f64, loops_count: u32, wall_transition_length_mm: f64) -> ArachneParams` in `slicer_sdk::concentric_internal`.

    It returns packet 64's D4 table with `wall_transition_length` taken from the argument, and `wall_sequence = WallSequence::InnerOuter`. Canonical `WallToolPathsParams` has no wall-sequence input, and `InnerOuter` is `ArachneParams::default()`'s value (`crates/slicer-core/src/arachne/pipeline.rs`); the builder takes no `wall_sequence` argument, so the fixed value is part of the contract and AC-8 asserts it by field name. The builder is **shared, not owned**: whichever of packets 14 and 64 lands first creates it in `slicer_sdk::concentric_internal` with exactly this signature and field set, and the other consumes it unchanged — no reordering, no extra field, no re-derived constant, and no behaviour change to `fill_concentric_internal`. If packet 64 has landed without it, this packet adds it beside `fill_concentric_internal` and re-points that function at it (packet 64's AC-4 and AC-5 stay green); if this packet lands first, packet 64 calls it. This packet passes `1.0·nozzle`; packet 64 passes `0.4`. The shared fields must never diverge.
  - From the `generate_arachne_walls` result, take only the first tuple element (canonical `getToolPaths()`, not `inner_contour`), as packet 64 D4 does.
  - Each `slicer_ir::ExtrusionLine` becomes a `slicer_ir::ThickPolyline` through the port of canonical `Arachne::to_thick_polyline` (`Arachne/utils/ExtrusionLine.hpp`): one output point per junction, carrying that junction's width. This packet lands it as `slicer_core::variable_width::to_thick_polyline(line: &ExtrusionLine) -> ThickPolyline`, beside the other per-point-width primitives; if packet 64 already ships an equivalent, consume that unchanged instead.
  - **Canonical differences from packet 64's loop handling.** These are not shared:
    - Input polygon: `FillConcentric` re-grows the `−0.5·spacing` inset by `+spacing/2`, whereas `FillConcentricInternal` uses the no-overlap expolygon as-is.
    - Seam start: `FillConcentric` starts each closed line at the point nearest the *previous path's end* (`start_at_index`, `last_pos` updated after every path, beginning at `(0,0)` in canonical object-local coordinates, which is the object bbox centre in the port). `FillConcentricInternal` keeps `last_pos = (0,0)` fixed.
    - Reorder: `FillConcentric` skips `reorder_by_shortest_traverse` under a forced fill order (queue row #6).
  - Every path is shortened by `seam_gap` through `slicer_core::variable_width::clip_end` (the port of canonical `Polyline::clip_end`, `Polyline.cpp`, applied to the per-point-width `ThickPolyline`), and paths left with fewer than 2 points are dropped, matching canonical's `is_valid()` filter. Under the `Default` order, `reorder_by_shortest_traverse` then runs, which is `chain_points(first points, None)`.
  - **Widths.** Canonical `Fill::fill_surface_extrusion` routes Arachne output through `variable_width` with `flow.with_spacing(spacing)`. The port calls `slicer_core::variable_width::thick_polyline_to_extrusion_paths_2` exactly as packet 64 D4's Widths bullet does: tolerance 0.05 mm, and each group gets width `w̄ + h·(1 − π/4)`. That includes its check that Arachne junction widths are in the spacing domain, so the conversion is applied once.
  - It needs the object bbox centre for the seam-start origin. It takes it via `object_bounds`, and `HostUnavailable` is fatal, as in packet 64.

- **Plane-path modules.** These call `fill_plane_path`. `center_of_surface_pattern` is read only for the exposed top (`top_shell_index == Some(0)`) and exposed bottom (`bottom_shell_index == Some(0)`) polygons. Internal-solid polygons pass `CenterOfSurface::EachSurface` — the same value canonical ends up with, because `Layer::make_fills` copies the key into `FillParams` only for top/bottom roles and `FillParams`' default is `CenterOfSurfacePattern::Each_Surface` — so on internal solid all three authored modes are identical and the snug box is used. All three read `solid_infill_direction` and the AC-15 `align_offset`; both enter `PlanePathParams::direction_rad`. Width is `flow_to_width(spacing, h)`.
- **Missing object.** `HostUnavailable` from `object_bounds` becomes `ModuleError::fatal(…)` with a module-local named code, as packet 12 does.

### `crosshatch-infill`: `sparse_infill_smooth_factor`

In `FillCrossHatch::_fill_surface_single`, after `pl.translate(bb.min)` and before `multiline_fill` and the clip, call `smooth_polylines_corners(polylines, 0.01·value, scale_(resolution))` at the module's 1 nm scale. There is no `max_corner_distance`. Repeat layers are straight and stay unchanged; canonical's comment says so, and AC-5 asserts it. This adds a read to packet 12's module and does not edit packet 12's spec.

**Interaction with packet 11 (`orca-feature-gaps_11_infill-angle-and-multiline-keys`).** `is_smoothable_infill_pattern(ipCrossHatch, multiline)` is true at every multiline count, and crosshatch's smoothing call takes no multiline-dependent reach, so this packet declares no `fill_multiline` on `crosshatch-infill`: packet 11 owns that read there, and it places `multiline_fill` "after the (row #5) smoothing slot". Whichever packet lands second keeps canonical's order: translate by `bb.min`, smooth, `multiline_fill`, clip, short drop. `crosshatch-infill`'s own alignment term is packet 11's too — it is one of its seven angle modules — so this packet neither declares nor tests it. What this packet does add is the same alignment term on the six surface fillers: canonical forces `multiline = 1` for every non-sparse role in `group_fills`, but `params.angle += align_offset` runs outside the sparse/solid branch, so the five angle-computing surface fillers must read `align_infill_direction_to_model` and `model_rotation_deg` (AC-15).

### Recorded divergences (Rule 4, better than canonical)

- **`group_fills` leaks `params.smooth_factor` across surfaces.** `SurfaceFillParams params` is declared once, outside the surface loop, and `smooth_factor` is assigned only in the `erInternalInfill` branch, never reset. So a solid surface processed after a smoothable sparse surface in the same layer inherits the stale factor. The port applies the factor only to the sparse role, which is canonical's stated intent ("only applies to the sparse infill patterns"). Rule 8 case 5 records whether the installed binary shows the leak.
- **Concentric's `reorder_by_shortest_traverse` spans one surface, not one expolygon.** Canonical calls it once at the end of `FillConcentric::_fill_surface_single` on the whole accumulated `thick_polylines_out`, so loops coming from every expolygon that `Fill::fill_surface`'s `offset_ex` produced for one surface are chained together. The port chains per expolygon, because each expolygon carries its own order lock (ADR-0062) and a single lock cannot span a cross-expolygon reorder. Observable only when one role polygon list holds more than one expolygon; the per-expolygon chain is still canonical's, and the lock ordering is the reason the difference exists. Rule 8 case 4 measures it; [ticket 266](../../specs/orca-feature-gap/issues/266-concentric-cross-expolygon-reorder.md) owns the decision.

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`). The plane-path kernel and crosshatch smoothing deliberately run at canonical 1 nm scale and convert only on output.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number. The oracle is `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (`src/libslic3r/` only; never the `Orca(pnp_gui)` fork). Findings below were verified at oracle HEAD `3e1daccd`.

- `Fill/Fill.cpp`:
  - `group_fills`: per-surface pattern and density selection; the `smooth_factor` assignment and its leak; `center_of_surface_pattern` copied into `SurfaceFillParams`; the solid-direction branch; the `align_offset` add (`params.angle += atan2(m(1,0), m(0,0))`) that runs for every role, outside the sparse/solid branch.
  - `Layer::make_fills`: `use_arachne` for concentric; `loop_clipping` from `seam_gap`; `center_of_surface_pattern` passed only for top/bottom roles; `set_bounding_box(infill_bounding_box(…))`; `f->angle = surface_fill.params.angle` (the value `_infill_direction` then adds `_layer_angle` to).
  - `infill_bounding_box`: per-body re-centring for Archimedean/Octagram `each_model`, and for `separated_infills`.
- `Fill/FillBase.cpp`: `Fill::fill_surface` and `fill_surface_arachne` (the `−0.5·spacing` inset), `Fill::fill_surface_extrusion` (`no_sort`, `flow.with_spacing`), `Fill::_infill_direction`, `Fill::extended_object_bounding_box`.
- `Fill/FillPlanePath.{hpp,cpp}`: everything listed under `slicer_core::plane_path`, including `_fill_surface_single`'s `align = (params.extrusion_role == erInternalInfill)` gate and `centered()` (Archimedean and Octagram are centred, Hilbert is not). Read the gate with its role enum: `erInternalInfill` is the sparse role, so `align` is false for `erTopSolidInfill`, `erBottomSurface` and `erSolidInfill` alike, and the object-bbox-plus-`InfillPolylineClipper` branch is unreachable for every role this packet emits. Cross-check `FillBase.hpp` `FillParams::center_of_surface_pattern` (default `Each_Surface`) and `Layer::make_fills`'s `is_top_or_bottom` gate on the copy.
- `Fill/FillConcentric.cpp` `FillConcentric::_fill_surface_single` (the `ThickPolylines` overload; the `Polylines` overload is out of scope); `FillConcentric.hpp` `no_sort`.
- `Fill/FillRectilinear.{hpp,cpp}`: `FillMonotonicLines::fill_surface` (`monotonic = true`, `anchor_length_max = 0`), `FillAlignedRectilinear::_layer_angle`, the `dont_connect` → `TooLong` branch of `fill_surface_by_lines`, `slice_region_by_vertical_lines` (the `OUTER_LOW` / `OUTER_HIGH` / `INNER_LOW` / `INNER_HIGH` classification and the `ExPolygonWithOffset` that sets the outer `−0.05·spacing` and inner `−0.5·spacing` boundaries), `traverse_graph_generate_polylines` (the non-monotonic branch, whose legs end on the outer contour), and `make_fill_lines` (`OUTER_LOW → OUTER_HIGH` emission for the multiline branch). `FillRectilinear::fill_surface` overrides `Fill::fill_surface`, so this family never takes the `−0.5·spacing` inset.
- `Polyline.{hpp,cpp}`: `Polyline::clip_end` (the distance walk and the interpolated terminal point that `slicer_core::variable_width::clip_end` ports). `Arachne/utils/ExtrusionLine.hpp`: `Arachne::to_thick_polyline` (one point and one width per junction).
- `Fill/FillCrossHatch.cpp` `FillCrossHatch::_fill_surface_single` (the smoothing call site); `Fill/FillCornerSmoothing.{hpp,cpp}` (all of it).
- `ShortestPath.{hpp,cpp}`: `chain_points`, `chain_segments_greedy`, `reorder_by_shortest_traverse`. `VariableWidth.cpp` `variable_width` / `thick_polyline_to_extrusion_paths_2`. `Fill/FillConcentricInternal.cpp` `FillConcentricInternal::fill_surface_extrusion`, for the shared-parameter comparison.
- `PrintConfig.cpp` `PrintConfigDef::init_fff_params`: the `top_surface_pattern` value list, `center_of_surface_pattern` (`coEnum`, three values, default `Each_Surface`), `separated_infills`, `sparse_infill_smooth_factor` (`coPercent`, `min = 0`, `max = 100`), `seam_gap` (`coFloatOrPercent`, `min = 0`, default `10%`), and `align_infill_direction_to_model` (`PrintRegionConfig` `coBool`; its rotation source is `PrintObject::trafo()`, read in `Layer::make_fills`). `model_rotation_deg` is PnP-invented (packet 11) and has no canonical key. `PrintConfig.hpp`: `is_smoothable_infill_pattern`, `CenterOfSurfacePattern`.
- `PrintObject.cpp` `PrintObject::prepare_infill`: the connected-body union-find (not ported; ticketed).

### Rule 8 plan (closure, at `/swarm` time)

Run a live differential against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, recording its version. If the installed build predates a key (`center_of_surface_pattern`, `sparse_infill_smooth_factor` and the fill orders are 2026 additions), record that and fall back to the oracle. Use presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`, script at `docs/specs/_OLD/perf-vs-orca/evidence/orca-rig-repair/prepare_orca_vendor.ps1`). The models are synthetic:

- a 20 × 20 × 4 mm cube with 4 top and 4 bottom shells;
- a 30 × 12 × 4 mm bar, whose non-square bbox makes the three `center_of_surface_pattern` origins differ;
- a 20 × 20 × 4 mm cube with a 6 × 6 mm through-hole (the annulus);
- the bar placed off bed centre.

| # | Orca CLI | PnP CLI | Compare |
|---|---|---|---|
| 1 | `--top_surface_pattern P --bottom_surface_pattern P --internal_solid_infill_pattern P` for each P of the six | `--top_fill_holder M --bottom_fill_holder M --internal_solid_fill_holder M` | Per role: path count, vertex lattice and anchor relative to the object centre, width, direction |
| 2 | case 1 with `--solid_infill_direction 0`, `30` | same | Rotation; alternation only for monotonicline |
| 3 | `archimedeanchords`, `octagramspiral`, `hilbertcurve` on the bar with `--center_of_surface_pattern each_surface`, `each_model`, `each_assembly` | `--center_of_surface_pattern …` | Spiral centre or Hilbert anchor on exposed top and bottom; internal solid unchanged across modes |
| 4 | `concentric` on the annulus with `--seam_gap 10%`, `0.2`, `0` | same | Loop count, loop order, end gap |
| 5 | `--sparse_infill_pattern crosshatch --sparse_infill_density 20% --sparse_infill_smooth_factor 0%`, `50%`, `100%` | `--sparse_fill_holder crosshatch-infill …` | Transform-layer curve deviation and vertex count; repeat layers identical; solid layers on the same layer unchanged (the leak) |
| 6 | off-centre bar, cases 1 and 3 | same | Object-frame anchoring |
| 7 | case 1 for the plane-path fillers | same | Count of fragments the Orca G-code prints reversed relative to the clip order (the per-fragment-lock divergence) |

Paste the port-vs-Orca table into the closure record. Commit no Orca output: permanent tests use hand-derived values citing the oracle function. Where the binary and the oracle source disagree, record both and file a ticket.

## Acceptance criteria

Every `cargo test` line is teed to `target/test-output.log` and guarded with `rg 'test result: ok\. [1-9]' target/test-output.log`, so a zero-test filter cannot pass. Fixture constants: `line_width = 0.45`, `layer_height = 0.2`, `nozzle_diameter = 0.4`, and so `s = line_width_to_spacing(0.45, 0.2)`. Every test comment states the frame of each positional assertion.

- **AC-1** Manifests and the registry.
  - `core_modules_directory_is_discoverable_and_all_load` (`crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs`) counts exactly six more modules than before the packet. Re-derive the pre-packet count at implementation time.
  - Each of the six declares `[stage] Layer::Infill` and `holds = ["claim:top-fill", "claim:bottom-fill", "claim:internal-solid-fill"]`, with zero `Error` diagnostics.
  - In the real registry (`assemble_registry(&decls, &HostChannels::from_live())`, following the `real_registry()` projection in `crates/slicer-config/tests/resolved_config_view_tdd.rs` that maps `real_manifest_entries()` into `Vec<ModuleDeclaration>`, or `projected_module_declarations` in `registry_census_tdd.rs`; `real_manifest_entries` is a test-local helper, not exported, so the new test file carries its own copy):
    - `center_of_surface_pattern` has `field_type == "enum"`, `values == Some(["each_surface", "each_model", "each_assembly"])` and `default == Some("each_surface")` (`RegistryEntry::default` is `Option<String>`);
    - `sparse_infill_smooth_factor` is `percent` with `default == Some("0%")`, `min == Some(0.0)`, `max == Some(100.0)`, and its seeded resolved value is `ConfigValue::Percent(0.0)` (`parse_registry_default`, `crates/slicer-config/src/resolution.rs`). This key is declared on `crosshatch-infill` at **Step 2**, not Step 6, so Step 2's verify can assert it; Step 6 adds only the read and its tests;
    - `seam_gap` is `float_or_percent` with `base_key == Some("nozzle_diameter")`, `default == Some("10%")`, `min == Some(0.0)`, `max == None`, and resolves to 0.04 mm with `nozzle_diameter = 0.4` after `expand_automatic_values`;
    - `align_infill_direction_to_model` is `bool` and `model_rotation_deg` is `float`, each with no `default` key in any module's `[config.schema]` table (read the assembled `real_manifest_entries()` tables, not the reconciled entry — `ModuleKeyMeta` has no `default` field) and no `RegistryWarning::ModuleDefaultForHostKey` naming either;
    - `solid_infill_direction` reports no `TypeDisagreement`;
    - neither `top_surface_pattern` nor `separated_infills` is declared.

  `cargo test -p slicer-scheduler --test scheduler_integration manifest_ingestion 2>&1 | tee target/test-output.log` and `cargo test -p slicer-config --test surface_filler_keys_registry_tdd 2>&1 | tee target/test-output.log`
- **AC-2** `slicer_core::corner_smoothing`, with hand-derived values written in the test comment. Coordinates are integer caller units, because output rounds to the caller's grid:
  - An open polyline `(0,0) → (10000,0) → (10000,10000)` with factor 1.0 and tolerance 10: the first and last points are unchanged, the first emitted curve point is `(5000,0)` (`d = 0.5·10000`), the last curve point is `(10000,5000)`, every curve point lies in the triangle `(5000,0), (10000,0), (10000,5000)`, and no output point equals `(10000,0)`.
  - With factor 0.5, the curve starts at `(7500,0)`.
  - With factor 0, or with `NaN`, the output equals the input.
  - A hairpin `(0,0) → (10000,0) → (0,100)` (`in·out < −0.9`) keeps `(10000,0)`.
  - `max_corner_distance = 1000` with factor 1 starts the curve at `(9000,0)`.
  - `smooth_polygons_corners` on a 10000 × 10000 square replaces all four vertices.

  `cargo test -p slicer-core --lib corner_smoothing 2>&1 | tee target/test-output.log` (no `host-algos`: this proves the guest-target compile)
- **AC-3** `slicer_core::plane_path` kernels:
  - `hilbert_n_to_xy` over `n = 0..16` visits all 16 points of the 4 × 4 lattice exactly once, with consecutive points at Manhattan distance 1. Over `n = 0..64` the same holds for 8 × 8.
  - The Archimedean generator emits `(0,0), (1,0)` first, and every later point satisfies `r = 1 + θ/(2π)` within 1e-9 with `θ` strictly increasing.
  - The octagram generator emits 16 points per ring, with ring radii increasing by `√2`. Within one ring, the first 15 vertices' directions from the ring centre are the consecutive multiples of 22.5° (`0°`, `22.5°`, … `315°`) within 1e-9; the sixteenth is the ring-closing jump described in § `slicer_core::plane_path` and does **not** lie on that grid.
  - `fill_plane_path(HilbertCurve, …)` on a 20 × 20 mm square at `direction = π/2` (that is, `solid_infill_direction = 0`) with `EachSurface` emits fragments whose vertices, except clip endpoints, lie on the lattice `shift + d·(i, j)` **within 1 unit**. Here `shift` is the hand-derived snug-bbox minimum in the rotated object frame, and `d` is the line spacing in **port units** (1 unit = 100 nm, so `d = mm_to_units(s)`), not canonical's `scale_(s)` nanometres: the kernel snaps at 1 nm and then converts each vertex by `÷100` with rounding, so a snapped `k·scale_(s)` vertex lands on `round(k·d)` and the assertion carries that 1-unit slack. Every vertex lies inside the inset (+1 unit).

  `cargo test -p slicer-core --lib plane_path 2>&1 | tee target/test-output.log`
- **AC-4** `slicer_core::shortest_path::chain_points(points, None)` on the points `[(0,0), (7,0), (7,5), (0,11)]` (mm, via `Point2::from_mm`) returns the order hand-derived from `chain_segments_greedy` (written in the test comment). The fixture's six pairwise distances are `5, 7, √74, √85, 11, √170`, all distinct: that is what makes the next clause sound. A shuffled input yields the same visiting sequence of points, because every nearest-neighbour choice is unique. Do **not** reuse the previous `[(10,0), (0,0), (20,0), (5,5)]` fixture: it contains exact ties (`(0,0)-(10,0)` and `(10,0)-(20,0)` are both 10; `(10,0)-(5,5)` and `(0,0)-(5,5)` are both √50), and `chain_segments_greedy` resolves a tie by heap insertion order — canonical pushes end points in input-index order into a queue whose comparator is strict `<` on `distance_out` (`ShortestPath.cpp` `chain_segments_greedy_constrained_reversals_`) — so a tied fixture's result is input-order-dependent and shuffle invariance is false there. With `Some((7,4))`, the first index returned is 2. If packet 64 landed first and already pins these cases, keep its test and add only the cases it lacks. `cargo test -p slicer-core --lib shortest_path 2>&1 | tee target/test-output.log`
- **AC-5** `crosshatch-infill` with `sparse_infill_density = 20`, `infill_direction = 0`, on packet 12's AC-7 20 × 20 fixture:
  - At `sparse_infill_smooth_factor = 0`, the output on a hand-derived transform layer equals the pre-packet output, point for point.
  - At `50`, that layer's output has strictly more vertices. None of the factor-0 output's interior corner vertices (non-endpoints with `|cross| ≥ EPSILON` and turn cosine ≥ −0.9) appears in it. Every new vertex lies within `0.25·min(adjacent leg lengths)` of the factor-0 path, which is `ratio·min(L)` with `ratio = 0.25`.
  - Every vertex lies inside the inset region (+1 unit).
  - The hand-derived repeat layer is identical at 0 and at 100.

  `cargo test -p crosshatch-infill --test crosshatch_infill_tdd smooth 2>&1 | tee target/test-output.log`
- **AC-6** `hilbert-curve-infill`, on a region whose object bbox is 30 × 12 mm (`MockHost::with_object_bounds`) with a 10 × 10 mm exposed-top island off-centre, and `solid_infill_direction = 0`:
  - Interior vertices lie on the lattice anchored at the hand-derived `shift`, in the rotated object frame:
    - for `each_surface`, the snug-bbox minimum;
    - for `each_model`, the rotated object bbox minimum `(−6, −15)` mm;
    - for `each_assembly`, the extended bbox minimum `(−15·√2, −15·√2)` mm.

    The test asserts the three anchors are pairwise non-congruent mod `d`, so the modes are distinguishable.
  - On an internal-solid polygon, the anchor is the **snug-bbox** minimum, identical to the `each_surface` run, under **all three** authored modes. Canonical's `align = (params.extrusion_role == erInternalInfill)` gate is the sparse role only, so `erSolidInfill` never takes the object-bbox branch; `Layer::make_fills` copies `center_of_surface_pattern` into `FillParams` only for `erTopSolidInfill` / `erBottomSurface`, so internal solid keeps `FillParams`' `Each_Surface` default. The test asserts the three modes emit the **same** fragments on the internal-solid polygon (same path count, same points), and that this shared lattice differs from the object-bbox-anchored lattice, so a regression to the object-bbox branch fails.
  - At `solid_infill_direction = 30`, every segment direction ≡ 30° or 120° (mod 180°) within 0.1°, and the `each_assembly` anchor is unchanged from the `solid_infill_direction = 0` run: `extended_object_bounding_box()` is built in the object frame and is **never** rotated, so its minimum is direction-independent, while the `each_model` anchor does move. That contrast is what makes "not rotated" observable rather than asserted by name.
  - Every path carries a distinct `Some(order_lock)`.
  - Coverage: the population is non-empty, the swept footprint (segment trapezoids plus vertex disks at path width) lies inside the role polygon (+1 unit), and the number of interior lattice vertices lies in `[(W−2s)²/d² − 4W/d, W²/d²]`, both bounds hand-computed for the island side `W` after inset.

  `cargo test -p hilbert-curve-infill --test hilbert_curve_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-7** `archimedean-chords-infill` and `octagram-spiral-infill`, on the AC-6 fixture:
  - The spiral centre, defined as the generated point nearest `shift`, is the island centre for `each_surface` and the object centre for `each_model` and `each_assembly`. Both are hand-derived in the world frame. (`extended_object_bounding_box()` is symmetric about the object origin, so its centre and the object centre coincide; the `each_assembly` *anchor* still differs, which is what AC-6 asserts.)
  - `archimedean-chords-infill` only: on the main fragment, the radius from that centre is non-decreasing along the path within `d`. This does **not** hold for `octagram-spiral-infill`: `generate_octagram_spiral` walks a 16-vertex star per ring at `r` and `r·√(2+√2)`, so its radius oscillates by a factor of ~1.85 within every ring.
  - An internal-solid polygon is centred on its **snug-box centre** under every mode, and it emits the **same** fragments as the `each_surface` run on the same polygon (same path count, same points). Canonical's `align = (params.extrusion_role == erInternalInfill)` gate is the sparse role, so `erSolidInfill` never takes the object-bbox branch, and `FillParams` keeps `Each_Surface` because `Layer::make_fills` copies the key only for top/bottom roles. This is an equality assertion on emitted geometry, not a containment restatement: it fails if the fragment set is anchored anywhere else or clipped differently.
  - Octagram vertex directions: every emitted **interior** vertex except each ring's closing vertex falls on a multiple of 22.5° from the spiral centre within 0.5°. In the shifted frame with lattice `d`, ring `k` (`k = 1, 2, …`) has `r_k = k·√2·d`, `rx_k = k·d` and `r2_k = (k·√2 + k)·d`; its closing vertex, the generator's sixteenth ring point `(r2 + r_inc, −rx)` with `r_inc = √2`, is at `((k·√2 + k + √2)·d, −k·d)`. The test excludes it by matching that hand-derived coordinate, not by tolerance. Its direction is off the 22.5° grid and only approaches 337.5° asymptotically — ring 1 is `atan(1/(1 + 2√2))` = 14.64° below the +x axis, i.e. 345.36° — so including it would make the assertion false. The other 15 directions per ring are `22.5°·i` for `i = 0 … 14` exactly: they read `atan(rx/r2)` and `atan(r2/rx)` patterns that reduce to `atan(1/(√2+1)) = 22.5°` independently of `k`. (AC-3 pins the same property on the raw generator, where the 16-vertex index is visible.)
  - Locks and coverage are as in AC-6.

  `cargo test -p archimedean-chords-infill --test archimedean_chords_infill_tdd 2>&1 | tee target/test-output.log` and `cargo test -p octagram-spiral-infill --test octagram_spiral_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-8** `concentric-infill`, on a 20 × 20 mm exposed-top square with a 6 × 6 mm hole, plus a disjoint 8 × 8 mm island whose near edge is 4 mm from the square (two expolygons in one role polygon list):
  - Every path of the square-minus-hole expolygon carries one `Some(order_lock)`, every path of the island carries another, and the two tags differ.
  - Within each expolygon, the paths are in `chain_points` order of their first points. (Cross-expolygon order is the recorded divergence in § Recorded divergences.)
  - The loop count lies in `[⌊(20 − 6)/(2s)⌋ − 1, ⌈(20 − 6)/(2s)⌉ + 1]`, hand-derived from the ring width.
  - Each closed source loop's end-to-start gap equals `seam_gap` within 1 unit, at the default (0.04 mm) and at `seam_gap = 0.2`; the trimming is `slicer_core::variable_width::clip_end`.
  - At `seam_gap = 0`, the gap is 0 (within 1 unit).
  - Swept-footprint containment in the square-minus-hole holds (+1 unit), and every point of the inset ring lies within `s` of some path.
  - Widths: every emitted path has a constant point width equal to `w̄ + h·(1 − π/4)` of its `thick_polyline_to_extrusion_paths_2` group, within 1e-4 mm (single conversion, per packet 64 D4).
  - Shared parameters: `concentric_arachne_params` returns an `ArachneParams`. With `nozzle = 0.6` (at 0.4 the two fills' `wall_transition_length` coincide, 1.0·0.4 = 0.4, and the test could not tell them apart), `concentric_arachne_params(s, 0.6, 0.2, n, 0.4)` equals packet 64's D4 table by named field, with `wall_sequence == WallSequence::InnerOuter` (the `ArachneParams::default()` value; the builder takes no `wall_sequence` argument). `concentric_arachne_params(s, 0.6, 0.2, n, 0.6)`, this packet's `1.0·nozzle`, differs from it only in `wall_transition_length`, and every other named field still compares equal.

  `cargo test -p concentric-infill --test concentric_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-9** `monotonicline-infill`, on a 20 × 20 mm square:
  - Every path has exactly 2 points.
  - The path count equals the hand-derived `_adjust_solid_spacing` line count, computed on the rotated region-polygon bbox width (`bounding_box_src`) with `x0` shifted by `(ls + SCALED_EPSILON)/2` as in AC-10.
  - Monotonic precedence holds over the U-shape from packet 12's AC-5.
  - All paths of one expolygon share one tag.
  - The swept footprint (segment trapezoids plus vertex disks at path width) lies inside the role polygon (+1 unit), because this is a locked, self-clipping producer.
  - Line direction ≡ `solid_infill_direction + layer_angle(layer)` (mod 180°): 0° on layer 0 and 90° on layer 1 at `solid_infill_direction = 0`.
  - Control, in the same test file and with no cross-crate dev-dependency: call `fill_surface_by_lines` directly on the same input with `monotonic = true` and `dont_connect = false`, and assert it emits strictly fewer polylines than the hand-derived line count, because it connects them. The module's own output must equal the `dont_connect = true` call path for path, so the control proves the flag changed the output rather than that the two fixtures differ.

  `cargo test -p monotonicline-infill --test monotonicline_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-10** `alignedrectilinear-infill`, on a 20 × 20 mm square with the object bbox centre at `(45, 65)`:
  - On layers 0, 1 and 2 every segment direction ≡ `solid_infill_direction` (30° under test).
  - Every path is a 2-point, unlocked raw segment.
  - Line positions in the rotated frame are `x0 + i·ls` (`i` integer), with `x0 = rotated_region_bbox.min.x + (ls + SCALED_EPSILON)/2` under integer division and `SCALED_EPSILON = 1` port unit, and `ls = _adjust_solid_spacing(rotated_region_bbox.size().x(), trunc(s_units))`. `params.full_infill()` is true at density 1.0, and canonical skips the `align_to_grid(refpt)` merge in that branch — so the object-bbox centre does **not** anchor these lines, only the region polygon's own rotated bbox does. The fixture's object centre at `(45, 65)` is deliberately off the region bbox centre so an implementation that anchors to the object centre fails. All values hand-derived.
  - The segment count equals the hand-derived line count.
  - Endpoints lie within 1 unit of the `fill_surface_by_lines` **outer** offset — the `ExPolygonWithOffset` outer boundary at `−(0.5 − 0.45)·s = −0.05·s` from the region polygon, i.e. `OUTER_LOW`/`OUTER_HIGH`, never the `−0.5·s` inner boundary. Here `s = line_width_to_spacing(0.45, 0.2)`: the offsets are built from `this->spacing` *before* `_adjust_solid_spacing` rewrites it, so `s` is not the adjusted `ls`. The test also asserts that a run clipped to the inner boundary would be measurably shorter, so the assertion cannot pass on the wrong span.
  - Wiring: the module's emitted paths equal, point for point, a direct `fill_surface_by_lines` call whose `LinesParams` reproduce what `run_infill` derives (the same angle and spacing, `density = 1.0`, `monotonic = false`, `dont_connect = true`, `dont_adjust = false`). That proves the module is a thin caller, not a second line generator.

  `cargo test -p alignedrectilinear-infill --test alignedrectilinear_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-11** Claim scope.
  - With every holder set to one new module M, M emits `TopSolidInfill` only from `top_solid_fill` at depth 0, `BottomSolidInfill` only from depth-0 `bottom_solid_fill`, and `InternalSolidInfill` from deeper shells and the internal bucket.
  - With M holding only `claim:internal-solid-fill`, M emits no `TopSolidInfill` or `BottomSolidInfill`.
  - No new module emits `SparseInfill`, `BridgeInfill` or `InternalBridgeInfill`.

  `cargo test -p slicer-runtime --test contract native_infill_claim_resolution 2>&1 | tee target/test-output.log`
- **AC-12** ADR-0056 Decision 4 parity, through `run_integrated_parity` and `assert_parity_structural` (`crates/slicer-runtime/tests/common/`), for each of the six modules, with the object off the origin. For locked producers, the native and WASM legs show the same partition of path indices by lock value, with identical order inside each group (packet 12's AC-11 check). `cargo test -p slicer-runtime --test contract integrated_parity_surface_fillers 2>&1 | tee target/test-output.log`
- **AC-13** Holder selection drives emission. Per new module M, `top_fill_holder = M` on the 20 × 20 × 4 mm cube produces `;TYPE:Top surface` blocks whose decoded extrusions lie inside the top layer's top-surface region (+1 unit), and which differ from the default run's top-surface blocks. The `;TYPE:Internal solid infill` blocks stay byte-identical to the default run's. That assertion assumes the internal-solid holder, its module inputs and its emitted block text are untouched by the run — the test authors no `internal_solid_fill_holder` and compares the block text, not its position in the layer — and it assumes the emitter writes each `;TYPE:` block from module output order without cross-role interleaving. If it fails, record the observed interleaving and the two blocks; do not widen or delete the assertion. `cargo test -p slicer-runtime --test e2e surface_filler_holders 2>&1 | tee target/test-output.log`
- **AC-14** The order-locked fill survives linker and optimizer, and sparse is conserved. With `top_fill_holder = "concentric-infill"`, the top surface's emitted loop sequence in G-code equals the module's emitted sequence, with no loop reversed. The `;TYPE:Sparse infill` blocks on every layer are byte-identical to the default run's. The ADR-0063 carve of the self-clipped top footprint must be a no-op on sparse fill; if it is not, stop and report rather than absorb it. Requires packet 21 Steps 1–2. `cargo test -p slicer-runtime --test e2e surface_filler_holders 2>&1 | tee target/test-output.log`
- **AC-15** Model alignment reaches the five angle-computing surface fillers. Each case runs on the module's existing AC fixture (AC-6, AC-7, AC-9, AC-10), on one layer, with the keys authored through `ConfigViewBuilder`. Four cases per module:
  - **Composition (A ≡ B).** Case A: `solid_infill_direction = 0`, `align_infill_direction_to_model = true`, `model_rotation_deg = 30` → total direction 30°. Case B: `align_infill_direction_to_model = false`, `solid_infill_direction = 30` → total direction 30°. A and B emit the same paths — same path count, same point count, every point, no tolerance — because both hand the same total to the same kernel. Case A must set `solid_infill_direction = 0` explicitly: the declaration default is 45, and leaving it in place would give 75°. A module that ignores `model_rotation_deg` lands on 0° and fails.
    - The term is added to the base angle, never to the emitted points. So the base angle each module hands its kernel is 30° on layer 0 — for `alignedrectilinear-infill` (its `_layer_angle` is 0) and for the three plane-path fillers — and 120° on `monotonicline-infill` layer 1 (30° + the `FillBase::_layer_angle` alternation of 90°). The plane-path kernel then adds its own `+ π/2` when it builds `direction_rad = deg2rad(base) + π/2`, identically in both runs, so the equality is unaffected.
  - **Gate off.** `align_infill_direction_to_model = false`, `model_rotation_deg = 30`, `solid_infill_direction = 0` is byte-identical to the same run with `model_rotation_deg = 0`. This is packet 11's AC-11 gate-off case: the bool gates the read, so the rotation value is inert when unset.
  - **Negative rotation.** `align_infill_direction_to_model = true`, `solid_infill_direction = 0`, `model_rotation_deg = −30` equals `align_infill_direction_to_model = false`, `solid_infill_direction = 330`, `model_rotation_deg = 0`. `330` is the comparison arm's base angle because `solid_infill_direction` is declared `[0, 360]` (canonical `PrintConfigDef::init_fff_params` sets `min = 0, max = 360`), so `−30` cannot be authored there; `330° ≡ −30°` mod 360. This is packet 11's AC-11 negative-rotation case, and a sign error on the added term separates the two. Equality is within 1 unit per vertex after sorting, because the two arms reach the same angle through different `f64` arguments (`−30` and `330`) and the trig is not bit-identical.
  - **Discrimination.** Case A differs from the `solid_infill_direction = 0`, alignment-off run in at least one path point or path count, so a module that reads the key and does nothing is caught. Together with Gate off this pins the read to the bool and the sign.
  - `monotonicline-infill` additionally asserts layer 1 at 120° total (the `FillBase::_layer_angle` alternation is applied after the alignment term, as canonical does), while `alignedrectilinear-infill` stays at 30° on layer 1 because `FillAlignedRectilinear::_layer_angle` returns 0.
  - `concentric-infill` is not part of this AC: canonical `FillConcentric::_fill_surface_single` never reads `direction`, so the keys would be dead there (§ Keys).

  `cargo test -p monotonicline-infill --test monotonicline_infill_tdd align 2>&1 | tee target/test-output.log`, `cargo test -p alignedrectilinear-infill --test alignedrectilinear_infill_tdd align 2>&1 | tee target/test-output.log`, `cargo test -p hilbert-curve-infill --test hilbert_curve_infill_tdd align 2>&1 | tee target/test-output.log`, `cargo test -p archimedean-chords-infill --test archimedean_chords_infill_tdd align 2>&1 | tee target/test-output.log`, `cargo test -p octagram-spiral-infill --test octagram_spiral_infill_tdd align 2>&1 | tee target/test-output.log`
- **AC-16** A missing object is fatal, not a silent fallback. All six modules need `slicer_sdk::host::object_bounds` (the two `fill_lines` fillers for the object-bbox reference point, the three plane-path fillers for the object-local frame, `concentric-infill` for the seam-start origin), and every module maps `HostUnavailable` to `ModuleError::fatal(<module-local constant>, …)`.
  - Per module, in its own `*_tdd.rs`: install `MockHost::new()` **without** `with_object_bounds` — so `object_bounds` returns `Err(HostUnavailable { service: "object_bounds", .. })` (`crates/slicer-sdk/src/host.rs`) — and run `run_infill` on that module's normal fixture (the same region polygons and config the positive ACs use, so the only difference is the host).
  - The result is an `Err(ModuleError)` with `fatal == true`, `code` equal to that module's own named `ERR_*` constant (the `u32` convention in `crates/slicer-sdk/src/error.rs`; precedent `ERR_NEGATIVE_SPACING` in `classic-perimeters`), and a `message` that names `object_bounds` so the failure is diagnosable from the log. A `fatal = false` error fails the test: under the WIT `module-error.fatal` contract the host treats a non-fatal error as a degraded success and commits nothing, which would silently drop the layer's fill.
  - The test also asserts the failure is raised **before** any path is pushed (no `push_solid_path` on the capture sink), so a module cannot emit a partial fill and then fail.
  - `hilbert-curve-infill` is the reference case; the other five carry the same assertions with their own code constant.
  - `cargo test -p monotonicline-infill --test monotonicline_infill_tdd missing_object 2>&1 | tee target/test-output.log`, and the same `missing_object` filter on `alignedrectilinear_infill_tdd`, `hilbert_curve_infill_tdd`, `archimedean_chords_infill_tdd`, `octagram_spiral_infill_tdd` and `concentric_infill_tdd`.
- **AC-N1** Holder validation.
  - `top_fill_holder = "spiralinset-infill"` fails startup with `SchedulerError::UnmatchedClaimHolder { claim: "claim:top-fill", .. }`.
  - `sparse_fill_holder = "concentric-infill"` fails with `ClaimHolderDoesNotDeclareClaim { claim: "claim:sparse-fill", .. }`.

  `cargo test -p slicer-scheduler --test scheduler_integration claim_holder_validation 2>&1 | tee target/test-output.log`
- **AC-N2** Holder-only (ADR-0076) and unknown `center_of_surface_pattern` fallback. Authoring `top_surface_pattern = "concentric"` and `bottom_surface_pattern = "hilbertcurve"` ingests without error, and resolves `top_fill_holder == "rectilinear-infill"` and `bottom_fill_holder == "rectilinear-infill"`. `validate_extension` (`crates/slicer-config/src/resolution.rs`) accepts any `String` for `enum` keys; authoring `center_of_surface_pattern = "each_part"` passes config resolution and resolves at consumption in the plane-path parser (`CenterOfSurface::from_key` / `from_config`) to the canonical default `CenterOfSurface::EachSurface`, matching in-tree enum-defaulting precedent (`wave-overhangs`). `cargo test -p slicer-config --test surface_filler_keys_registry_tdd 2>&1 | tee target/test-output.log` and `cargo test -p hilbert-curve-infill --test hilbert_curve_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-N3** CONFIG_BLOCK and default identity. With no new key or holder authored:
  - the e2e CONFIG_BLOCK canary in `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` passes: no padding row names a registry key (the `seam_gap` and `solid_infill_direction` rows are gone), the rejected set equals `ORCA_CONFIG_REJECTED_KEYS`, and the accepted-pair count stays `>= CONFIG_BLOCK_ACCEPTED_TARGET`;
  - the suite's G-code assertions stay green with no baseline edit. This is additional evidence only.

  `cargo test -p slicer-runtime --test e2e slice_end_to_end 2>&1 | tee target/test-output.log` and `cargo test -p slicer-gcode --lib 2>&1 | tee target/test-output.log`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`, `cargo xtask check-literals`, `cargo xtask check-test-quality --report` (fix or waive findings in touched code)
- `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"` (expect `0`)
- `cargo xtask gen-config-docs --check` after regeneration
- `cargo test -p slicer-core --test polygon_ops_tdd` (the `clip_polylines` identity gates Step 1 relies on) and `cargo test -p slicer-core --lib variable_width` (`clip_end`, `to_thick_polyline`, `thick_polyline_to_extrusion_paths_2`), both without `host-algos`
- the AC commands above, each teed and guarded with `rg 'test result: ok\. [1-9]' target/test-output.log`

## Docs impact

- `docs/03_wit_and_manifest.md` § Known claim IDs: name the six modules among the `claim:top-fill` / `claim:bottom-fill` / `claim:internal-solid-fill` holders. Check: `rg -q 'concentric-infill' docs/03_wit_and_manifest.md`
- `docs/01_system_architecture.md` `Layer::Infill` stage block: the surface-filler holders, and the linker-bypass rule (locked surface fills). Check: `rg -q 'archimedean-chords-infill' docs/01_system_architecture.md`
- `docs/adr/0062-order-lock-for-print-order-sensitive-extrusion-sequences.md` § Consequences: add concentric, monotonicline and the plane-path fillers as producers. Record per-fragment locking as the linker-bypass for sortable canonical fills, and its no-reversal divergence with [ticket 261](../../specs/orca-feature-gap/issues/261-reversible-infill-linker-bypass.md). Check: `rg -q 'per-fragment' docs/adr/0062-order-lock-for-print-order-sensitive-extrusion-sequences.md`
- `docs/adr/0076-pattern-selection-is-holder-only-via-extension-keys.md`: **add § Addendum** — the ADR today has only § Status, § Context, § Decision, § Consequences and § Alternatives considered. Word the addendum as an **amendment to Decision 1**, not a second decision:
  - Decision 1's prohibition reads on *pattern-axis* keys — the ones whose values name a fill algorithm (`sparse_infill_pattern`, `top_surface_pattern`, `bottom_surface_pattern`, `internal_solid_infill_pattern`, the support and fuzzy-skin pattern keys). Record that this packet's surface work stays inside it: the surface axis ships as holders, eight of canonical's nine values, with `spiralinset` on [ticket 258](../../specs/orca-feature-gap/issues/258-spiral-inset-surface-holder.md), and no surface pattern key is declared, aliased or reject-listed.
  - Record that `center_of_surface_pattern` is **not** a pattern axis, so declaring it does not breach Decision 1. Reasons, stated as the decision's scope rather than as an exception: it selects an origin mode — which bounding box a plane-path generator is centred on — inside one module family, not which algorithm runs; its values name origins (`each_surface` / `each_model` / `each_assembly`), not patterns; and it is a parameter of a holder's behaviour, exactly like the already-declared `resolution` (`classic-perimeters.toml`) or packet 12's `solid_infill_direction` — neither of which selects a fill algorithm. An "exception" framing would imply Decision 1 covers it and loses; the amendment says Decision 1 never covered this class.
  - One sentence of the amendment should state the boundary so a future reader can apply it: a key is a pattern axis iff its value selects which fill algorithm a role runs; a key that tunes a single algorithm's geometry is not.
  - Checks: `rg -q 'spiralinset' docs/adr/0076-pattern-selection-is-holder-only-via-extension-keys.md` and `rg -q 'origin mode' docs/adr/0076-pattern-selection-is-holder-only-via-extension-keys.md`.
- `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs`; never hand-edit.

## Open questions

- `[FWD]` Ticket 221 (`_14(a)`) must add the density reads named in § Density to all six modules, unless it lands first, in which case Step 2 adds them here. The orchestrator annotates ticket 221.
- `[FWD]` Packet 64's `seam_gap` table carries the same `min = 0` this packet declares (canonical `PrintConfigDef::init_fff_params` sets `coFloatOrPercent`'s `def->min = 0`). Both packets now pin the bound concurrently, so the two tables are byte-identical as written; neither packet edits the other's spec. If the two ever disagree, the assembled entry's `min` (AC-1) or the `RegistryWarning::BoundsIntersection` declarer list is where it surfaces. Both packets keep `max` absent.
- `[FWD]` Packet 11 owns the `HOST_RUNTIME_KEYS` rows and the `ResolvedConfig` accessors for `align_infill_direction_to_model` / `model_rotation_deg`; this packet only adds reader tables and the angle term (AC-15). If packet 11's field type or accessor name changes in its own fix round, this packet follows it at Step 2 and re-derives the names from `crates/slicer-ir/src/resolved_config.rs`. The orchestrator annotates packet 11.
- `[FWD]` The cross-expolygon concentric reorder divergence recorded in § Recorded divergences is [ticket 266](../../specs/orca-feature-gap/issues/266-concentric-cross-expolygon-reorder.md) (`docs/specs/orca-feature-gap/issues/266-concentric-cross-expolygon-reorder.md`), filed by ticket 212 under Authoring Rule 9. This packet does not fix it and must not widen AC-8 to hide it: AC-8 keeps both the per-expolygon `chain_points` order assertion and the per-expolygon lock-tag assertion, which is exactly the shape that makes the divergence observable instead of masked.
- `[FWD]` Ticket 214 owns `seam_gap`'s emitter consumer (`GCode::extrude_loop` clipping). Its declaration must match this packet's and packet 64's exactly (`float_or_percent`, `base_key = "nozzle_diameter"`, `"10%"`, `min = 0`, no `max`). The orchestrator annotates ticket 214.
- `[FWD]` Packet 63 (`infill-gap-fill`): canonical `Fill::_create_gap_fill` runs after every surface fill, these patterns included. Packet 63's coverage must count the locked surface paths this packet emits. Its implementer confirms that locked solid paths are included in coverage, and changes nothing in packet 63's spec.
- `[FWD]` `ArachneParams` / `run_arachne_pipeline` (`crates/slicer-core/src/arachne/pipeline.rs`) carries an honesty note that no oracle backs the composed pipeline. AC-8 bounds the loop count from both sides, and Rule 8 case 4 measures concentric against Orca. If they disagree beyond those bounds, record both and file a ticket; do not tune.
- `[FWD]` Packet 11 ordering: if packet 11 has landed before Step 6, insert the smoothing call before its `multiline_fill` call in `crosshatch-infill`. If Step 6 lands first, packet 11's implementer places `multiline_fill` after it. In either order, AC-5 runs at `fill_multiline = 1`, the default.
- Deferred, each with its filed ticket: `spiralinset` holder ([258](../../specs/orca-feature-gap/issues/258-spiral-inset-surface-holder.md)); the connected-body pass, `separated_infills` and multi-body `each_model` ([259](../../specs/orca-feature-gap/issues/259-connected-body-prepass-for-separated-infills.md)); sparse-role surface-pattern holders plus `sparse_infill_smooth_factor` on the other smoothable sparse patterns ([260](../../specs/orca-feature-gap/issues/260-sparse-role-holders-for-surface-fillers-and-smoothing.md)); a reversible linker bypass for the per-fragment lock ([261](../../specs/orca-feature-gap/issues/261-reversible-infill-linker-bypass.md)).

## Closure record

Branch: `pkt/14-top-bottom-surface-keys`. All edits were made only in
`D:\slicerProject\pinch_n_print_cli_3`.

### Rule 8 live differential

Oracle binary: `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code header
`; generated by OrcaSlicer 2.5.1 on 2026-12-28`. Presets: `target/orca-vendor`
(vendor `02.08.00.16`, upstream `v2.5.0-beta`), `BBL/machine/Bambu Lab X1 Carbon
0.4 nozzle.json`, `BBL/process/0.20mm Standard @BBL X1C.json`,
`BBL/filament/Bambu PLA Basic @BBL X1C.json`.

Models and raw analyzers stayed under `target/scratch/orca-diff-14/` (not
committed): `cube_20x20x4.stl`, `bar_step_island.stl` (30x12x4 object bbox with
an off-centre 10x10x2 top island), `annulus_20x20_hole6.stl`,
`bar_step_island_off.stl`. Orca command form:

```
"C:\Program Files\OrcaSlicer\orca-slicer.exe" --slice 0   --load-settings "<machine>;<process>" --load-filaments "<filament>"   --arrange 0 [--top-surface-pattern P --bottom-surface-pattern P
  --internal-solid-infill-pattern P] [per-case --key=value overrides]   --outputdir <dir> <model.stl>
```

Port command form:

```
target\debug\pnp_cli.exe slice --model <model.stl>   --module-dir modules/core-modules --no-default-module-paths   --config <run>/config.json --output <run>/pnp.gcode --no-progress-events
```

Both sides used `layer_height = 0.2`, `initial_layer_print_height = 0.2`,
`nozzle_diameter = 0.4`, `line_width = 0.45`, `wall_loops = 2`, `top_shell_layers
= 4`, `bottom_shell_layers = 4`; port JSON additionally carried the holder keys
and the packet keys at their canonical defaults. Metrics parse extrusion moves
with positive relative E per `; FEATURE:` (Orca) / `;TYPE:` (PnP) block;
coordinates are relative to each output's own outer-wall bbox centre (Orca CLI
translates the object -2 mm in Y and PnP centers it on the bed).

| # | Case | OrcaSlicer 2.5.1 (measured) | PnP port (measured) | Verdict |
|---|---|---|---|---|
| 1 | Cube, all three roles = each of the six patterns | monotonicline top 70 moves dirs {135 deg}, bottom 55 {45 deg}, internal 363 {45,135 deg}; alignedrectilinear top 140/bottom 107/internal 683, dominant 45 deg; concentric top 100/bottom 79/internal 508, 0/90 deg; hilbertcurve top 2114/bottom 1265/internal 9488, 45/135 deg; archimedean top 1282/bottom 937/internal 5893; octagram top 351/bottom 275/internal 1578, 0/90/135 deg. Role spans ~0.63 mm larger per side than PnP (Orca wall inset/host region) | monotonicline top 62/bottom 61/internal 303; alignedrectilinear 113/112/519; concentric 89/88/441; hilbertcurve 1953/1952/9486; archimedean 1174/1173/5752; octagram 289/288/1429; same dominant direction families per pattern; relative spans within 0.7 mm of Orca | Per-role selection, path-count order, direction families and width/inset geometry match for all six patterns; residual 0.6 mm span delta is pre-existing host wall/inset boundary (ticket 254), not the pattern kernels |
| 2 | Case 1 with `solid_infill_direction` 0, 30 (monotonicline) | dir 0: top {90 deg}, internal {0,90 deg}; dir 30: top {120 deg}, internal {30,120 deg} | identical direction sets: 0 -> {90}/{0,90}; 30 -> {120}/{30,120}; `layer_angle` alternation 90 deg present in internal blocks on both | Rotation + alternation parity OK |
| 3 | bar-step island, archimedean/octagram/hilbert with `center_of_surface_pattern` each_surface/each_model/each_assembly | Orca output is identical across all three modes for every pattern (top bbox rel `[-14.51,14.51,-5.51,5.51]`, move counts 1511/1114/1114 arch, 557/332/332 octa, 1903/1876/1867 hilbert); the installed 2.5.1 build ignores the 2026 `center_of_surface_pattern` key | PnP arch: each_surface 1196 moves vs model/assembly 868; octagram 378 vs 206/206; hilbert 1461/1453/1447; internal-solid bbox `[-13.83,13.82,-4.83,4.82]` identical across all three modes and equals each_surface | Installed binary predates the key; fallback to oracle `FillPlanePath::_fill_surface_single` + `infill_bounding_box`: AC-6/AC-7 pin the three origins and the internal-solid `Each_Surface` default |
| 4 | Annulus 20x20 with 6x6 hole, concentric, `seam_gap` 10% / 0.2 / 0 | top loops 28; median end-to-start gap 0.040 / 0.200 / 0.000 mm (max includes open transition lines; min 0.0394 / 0.1968 / 0.0) | top loops 20; median end-to-start gap 0.0400 / 0.2000 / 0.0000 mm (min 0.0396 / 0.1332 / 0.0) | Seam-gap median parity OK; PnP emits 8 fewer unique closed loops than Orca (composed in-tree Arachne pipeline honesty note, `run_arachne_pipeline`; recorded divergence candidate, not tuned) |
| 5 | Cube, crosshatch sparse density 20%, `sparse_infill_smooth_factor` 0% / 50% / 100%, direction 0 | sparse moves 807 / 935 / 368; repeat-layer sparse move counts identical across factors; top-block moves 70/70/70 and internal-solid 683/683/683 unchanged | sparse moves 752 / 1017 / 1256; repeat layers (z 1.0-2.0, 3.0-3.2) identical across factors (16 moves/layer); top-block moves 69/69/69 and internal-solid 347/347/347 unchanged | Smoothing is live on transition layers in both, repeat layers stay straight, solid layers do not inherit the factor (no leak observed on the installed binary); Orca's 100% run collapses/drops many rounded vertices (368 moves) while the port keeps 1256, recorded as a divergence candidate |
| 6 | Off-centre stepped bar, cases 1 and 3 | monotonicline top bbox rel `[-14.68,14.68,-5.68,5.68]`, 141 moves; hilbert/arch bbox rel `[-14.51,14.51,-5.51,5.51]` unchanged across each_surface/each_model | mono `[-14.05,14.05,-5.05,5.05]`, 91 moves; hilbert/arch `[-13.87,13.87,-4.87,4.87]` across modes | Object-frame anchoring translates with the object on both; origin-mode difference measured in case 3 |
| 7 | Cube, case 1 for three plane-path fillers | top-surface clipped fragments: hilbert 70, archimedean 41, octagram 88 | 61 / 37 / 73, each a separate single-path order-lock block | Fragment counts scale with the host inset boundary; per-fragment reversal count not measurable 1:1 because Orca's and PnP's top-surface boundary inset shifts the lattice phase by ~0.6 mm (host boundary ticket 254). Port locks one tag per fragment (ticket 261 owns reversible bypass) |

Recorded notes:
- `center_of_surface_pattern` and `sparse_infill_smooth_factor` are absent from
  `docs/ORCA_CONFIG_REFERENCE.md` (2026-05-19 snapshot). Step 2 re-derived both
  against canonical `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); both
  are canonical declarations, and neither joins `ORCA_CONFIG_REJECTED_KEYS`.
  Installed 2.5.1 accepted the smooth-factor CLI key (output changed) and the
  center-mode key syntactically but ignored it (output identical), so the
  center-mode behavior is verified against the oracle source.
- Rule 9 / Rule 8 deferral candidates: (a) composed Arachne pipeline concentric
  loop count 20 vs hand-derived bound upper 19 and Orca 28 (honesty note on
  `run_arachne_pipeline`, packet 64 D4 scope; not tuned); (b) Orca 2.5.1
  `sparse_infill_smooth_factor = 100%` vertex-count divergence (368 vs 1256
  moves) on the crosshatch transform layer; (c) per-fragment reversal divergence
  ticket 261 remains the recorded no-reversal divergence for plane-path fills;
  (d) cross-expolygon concentric reorder ticket 266 remains as authored.
